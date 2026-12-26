//! Ce qu'une fenêtre « Terminal » a montré ne reste pas en mémoire : un
//! allocateur témoin cherche un caractère reconnaissable dans chaque bloc
//! rendu, puis dans chaque bloc encore vivant. Il voit donc les copies
//! qu'aucun essai de comportement ne voit : ligne qui grandit, instantané du
//! dessin, repli à une autre largeur, ligne chassée de l'historique.
//!
//! À part de l'espace de travail : un allocateur demande `unsafe`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use jaspe_bureau::Look;
use jaspe_bureau::terminal::{GridSize, TermSession, Terminal};
use jaspe_desktop::{Client, ClientEvent};
use jaspe_geom::{Point, Size};
use jaspe_raster::{Color, Surface};
use jaspe_ui::{Button, Clipboard, Input, Key, MemoryClipboard, Mods};

/// Le caractère cherché (usage privé : rien d'autre ne l'emploie), tel
/// qu'une cellule le range, puis tel que le programme l'écrit.
const MARK: char = '\u{10F0AB}';
const IN_CELL: [u8; 4] = (MARK as u32).to_le_bytes();
const IN_TEXT: [u8; 4] = [0xF4, 0x8F, 0x82, 0xAB];

static ARMED: AtomicBool = AtomicBool::new(false);
/// Blocs rendus avec le caractère dedans.
static LEAKED: AtomicUsize = AtomicUsize::new(0);

/// Octets vivants, et leur plus haut depuis la dernière remise.
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

std::thread_local! {
    /// Octets pris moins rendus par ce fil, et leur plus haut : le lanceur
    /// d'essais alloue sur le sien, une ligne d'un essai fini suffirait à
    /// fausser une mesure à l'octet.
    static MINE: std::cell::Cell<(isize, isize)> = const { std::cell::Cell::new((0, 0)) };
}

/// Compte `bytes` au fil courant (rien si ce fil s'achève).
fn count(bytes: isize) {
    let _ = MINE.try_with(|m| {
        let (live, peak) = m.get();
        m.set((live + bytes, peak.max(live + bytes)));
    });
}

/// Blocs vivants demandés depuis que le témoin est armé : adresse et taille,
/// table ouverte (0 : jamais pris, 1 : libéré).
const SLOTS: usize = 1 << 16;
static ADDRESS: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];
static BYTES: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];

struct Witness;

#[global_allocator]
static ALLOCATOR: Witness = Witness;

fn slots(ptr: usize) -> impl Iterator<Item = usize> {
    let first = (ptr >> 4).wrapping_mul(0x9E37_79B9) % SLOTS;
    (0..SLOTS).map(move |i| (first + i) % SLOTS)
}

/// Le bloc contient-il le caractère ?
///
/// # Safety
/// `ptr` désigne `len` octets vivants et initialisés (l'allocateur les rend
/// toujours à zéro).
unsafe fn holds_mark(ptr: *const u8, len: usize) -> bool {
    let mut last = [0u8; 4];
    (0..len).any(|i| {
        // SAFETY: `i < len`, par contrat de l'appelant.
        let byte = unsafe { ptr.add(i).read_volatile() };
        last = [last[1], last[2], last[3], byte];
        last == IN_CELL || last == IN_TEXT
    })
}

// SAFETY: délègue à `System` ; ne fait que lire les blocs, et tenir une table
// d'atomiques qui n'alloue pas. `realloc` garde sa forme par défaut (bloc
// neuf, copie, ancien rendu) : l'ancien passe donc par `dealloc`.
unsafe impl GlobalAlloc for Witness {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: même contrat que l'appelant.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(live, Ordering::Relaxed);
        count(layout.size() as isize);
        if ARMED.load(Ordering::Relaxed) && !ptr.is_null() {
            for i in slots(ptr as usize) {
                let free = ADDRESS[i].load(Ordering::Relaxed);
                if free <= 1
                    && ADDRESS[i]
                        .compare_exchange(free, ptr as usize, Ordering::Relaxed, Ordering::Relaxed)
                        .is_ok()
                {
                    BYTES[i].store(layout.size(), Ordering::Relaxed);
                    break;
                }
            }
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if ARMED.load(Ordering::Relaxed) {
            // SAFETY: le bloc est encore à l'appelant, de cette taille.
            if unsafe { holds_mark(ptr, layout.size()) } {
                LEAKED.fetch_add(1, Ordering::Relaxed);
            }
            for i in slots(ptr as usize) {
                match ADDRESS[i].load(Ordering::Relaxed) {
                    0 => break,
                    a if a == ptr as usize => {
                        ADDRESS[i].store(1, Ordering::Relaxed);
                        break;
                    }
                    _ => {}
                }
            }
        }
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        count(-(layout.size() as isize));
        // SAFETY: `ptr` vient de `System` avec ce `layout`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

/// Un essai à la fois : le témoin est unique.
static ONE: Mutex<()> = Mutex::new(());

/// Joue `f` témoin armé ; rend ce qu'il rend et les blocs rendus avec le
/// caractère dedans.
fn watched<T>(f: impl FnOnce() -> T) -> (T, usize) {
    for a in &ADDRESS {
        a.store(0, Ordering::Relaxed);
    }
    LEAKED.store(0, Ordering::Relaxed);
    ARMED.store(true, Ordering::Relaxed);
    let out = f();
    ARMED.store(false, Ordering::Relaxed);
    (out, LEAKED.load(Ordering::Relaxed))
}

/// Blocs vivants qui contiennent le caractère.
fn alive() -> usize {
    (0..SLOTS)
        .filter(|&i| {
            let ptr = ADDRESS[i].load(Ordering::Relaxed);
            // SAFETY: bloc encore vivant de la table (un seul fil le tient),
            // de la taille notée à sa demande.
            ptr > 1 && unsafe { holds_mark(ptr as *const u8, BYTES[i].load(Ordering::Relaxed)) }
        })
        .count()
}

/// Programme qui écrit `0`, puis plus rien.
struct Says(&'static [u8]);

impl TermSession for Says {
    fn read(&mut self, out: &mut [u8]) -> usize {
        let (now, later) = self.0.split_at(out.len().min(self.0.len()));
        out[..now.len()].copy_from_slice(now);
        self.0 = later;
        now.len()
    }
    fn write(&mut self, _: &[u8]) {}
    fn resize(&mut self, _: GridSize) {}
    fn ended(&self) -> bool {
        false
    }
}

/// Trois mille lignes qui portent toutes le caractère : seul, long (repli),
/// avec un accent combinant, à côté d'un caractère large, puis l'écran
/// alternatif, et un retour à l'écran principal.
fn output() -> &'static [u8] {
    let mut out = String::new();
    for i in 0..3000 {
        match i % 4 {
            0 => out.push_str(&format!("{i} {MARK}\r\n")),
            1 => out.push_str(&format!("{}\r\n", MARK.to_string().repeat(130))),
            2 => out.push_str(&format!("e\u{301}{MARK}\u{301}\u{302} fin\r\n")),
            _ => out.push_str(&format!("漢{MARK}字 \x1b[31m{MARK}\x1b[m\r\n")),
        }
    }
    out.push_str(&format!(
        "\x1b[?1049h{MARK} plein écran\x1b[2;5H{MARK}\x1b[?1049l"
    ));
    // Titre de la fenêtre, puis presse-papiers demandé par le programme
    // (OSC 52, ignoré) : base64 de « 4 octets du caractère ».
    out.push_str(&format!("\x1b]0;titre {MARK}\x07\x1b]52;c;9I+Cqw==\x07"));
    out.push_str(&format!("{MARK}\x1b[4D\x1b[2@\x1b[P{MARK}"));
    String::leak(out).as_bytes()
}

struct Window {
    terminal: Terminal,
    buffer: Surface,
    clipboard: Rc<RefCell<MemoryClipboard>>,
}

impl Window {
    fn open(size: Size) -> Self {
        let clipboard = Rc::new(RefCell::new(MemoryClipboard::default()));
        let mut w = Self {
            terminal: Terminal::new(Box::new(Says(SAID.with(|s| *s))), clipboard.clone()).unwrap(),
            buffer: Surface::new(size.width, size.height, Color::from_argb(0)).unwrap(),
            clipboard,
        };
        w.resize(size);
        w
    }

    fn resize(&mut self, size: Size) {
        self.buffer = Surface::new(size.width, size.height, Color::from_argb(0)).unwrap();
        self.event(ClientEvent::Resized(size));
        for _ in 0..40 {
            self.terminal.poll(&mut self.buffer, Look::default());
        }
    }

    fn event(&mut self, event: ClientEvent) {
        self.terminal
            .event(event, &mut self.buffer, Look::default());
    }

    /// Ce qu'un utilisateur fait : remonte, élargit, rétrécit, redescend.
    fn live(&mut self) {
        let mods = Mods {
            shift: true,
            ..Mods::NONE
        };
        self.event(ClientEvent::Input(Input::KeyDown(Key::PageUp, mods)));
        self.resize(Size::new(1200, 700));
        self.resize(Size::new(300, 200));
        self.event(ClientEvent::Input(Input::KeyDown(Key::Home, mods)));
        self.resize(Size::new(664, 496));
        self.event(ClientEvent::Input(Input::KeyDown(Key::End, mods)));
        // Choisir tout l'écran et le copier.
        let button = Button::Primary;
        for input in [
            Input::PointerDown(Point::new(10, 10), button),
            Input::PointerMove(Point::new(600, 480)),
            Input::PointerUp(Point::new(600, 480), button),
            Input::KeyDown(Key::Char('c'), Mods { ctrl: true, ..mods }),
        ] {
            self.event(ClientEvent::Input(input));
        }
        assert!(!self.clipboard.borrow().text.is_empty());
        // Ce que fait le poste au verrouillage.
        self.clipboard.borrow_mut().forget_volume();
    }
}

thread_local! {
    /// Demandée avant d'armer le témoin : ce que le programme d'essai tient
    /// ne compte pas.
    static SAID: &'static [u8] = output();
}

#[test]
fn a_closed_window_leaves_nothing_of_its_history() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    SAID.with(|s| assert!(!s.is_empty()));
    let (lines, leaked) = watched(|| {
        let mut w = Window::open(Size::new(664, 496));
        w.live();
        assert!(alive() > 100, "le témoin voit l'historique");
        w.terminal.term().scrollback().len()
    });
    assert!(lines > 500, "{lines} lignes en historique");
    assert_eq!(leaked, 0, "blocs rendus sans être effacés");
    assert_eq!(alive(), 0);
}

#[test]
fn locking_leaves_nothing_of_the_history_of_an_open_window() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    SAID.with(|s| assert!(!s.is_empty()));
    let (w, leaked) = watched(|| {
        let mut w = Window::open(Size::new(664, 496));
        w.live();
        w.terminal
            .volume_locked(true, &mut w.buffer, Look::default());
        w
    });
    assert_eq!(leaked, 0, "blocs rendus sans être effacés");
    assert_eq!(alive(), 0, "blocs encore vivants");
    assert!(w.terminal.term().scrollback().is_empty());
}

/// Chaque séquence efface à elle seule ce qu'elle retire : `ESC c` tout,
/// `ESC [ 3 J` l'historique.
#[test]
fn each_erase_sequence_wipes_the_history() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let marked = String::leak(format!("{MARK}\r\n").repeat(500)).as_bytes();
    for erase in [&b"\x1bc"[..], b"\x1b[2J\x1b[3J"] {
        let (term, leaked) = watched(|| {
            let mut term = jaspe_vt::Term::new(80, 24, 2000);
            term.input(marked);
            term.input(erase);
            term
        });
        assert!(term.scrollback().is_empty());
        assert_eq!((leaked, alive()), (0, 0), "{erase:?}");
        drop(term);
    }
}

/// Un terminal ne demande jamais plus que [`jaspe_vt::Term::peak_bytes`], tout
/// compris (écrans, historiques, tampons), même en changeant de largeur :
/// lignes courtes ou sans fin, élargies ou rétrécies, combinants sur chaque
/// cellule des deux écrans et de l'historique.
#[test]
fn a_change_of_width_has_a_bounded_peak() {
    const HISTORY: usize = jaspe_bureau::terminal::HISTORY_BYTES;
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let short = "court\r\n".repeat(3000);
    let endless = "x".repeat(400_000);
    let accents = "e\u{301}漢".repeat(100_000);
    let dense = format!("e{}", "\u{301}".repeat(40)).repeat(320 * 160);
    let both = format!("{dense}\x1b[?1049h{dense}");
    let links: String = (0..11_000)
        .map(|i| format!("\x1b]8;;https://{i}/{}\x1b\\{i}", "u".repeat(2000)))
        .collect();
    let named: String = (0..11_000)
        .map(|i| format!("\x1b]8;id={i}{};h\x1b\\x", "n".repeat(4000)))
        .collect();
    let small: String = (0..70_000)
        .map(|i| format!("\x1b]8;;h{i}\x1b\\x"))
        .collect();
    let noisy: String = (0..40_000)
        .map(|i| {
            format!(
                "\x1b]0;{i}{}\x07\x1b[c\x07\x1b[?1h\x1b[?1l",
                "t".repeat(i % 3000)
            )
        })
        .collect();
    for (name, said, (from, rows), (to, then)) in [
        ("courtes, élargies", &short, (80, 24), (320, 24)),
        ("interminable, élargie", &endless, (80, 24), (320, 24)),
        ("interminable, rétrécie", &endless, (320, 24), (80, 24)),
        ("accents et larges", &accents, (80, 24), (200, 24)),
        ("courtes, rétrécies", &short, (320, 24), (20, 24)),
        ("denses, 80 × 24", &both, (80, 24), (100, 24)),
        ("denses, rétrécies", &both, (320, 160), (200, 160)),
        ("denses, élargies", &both, (200, 160), (320, 160)),
        (
            "un combinant par ligne",
            &"e\u{301}\r\n".repeat(3000),
            (80, 24),
            (320, 24),
        ),
        ("de haut en large", &both, (76, 1091), (2726, 30)),
        ("de large en haut", &both, (2726, 30), (76, 1091)),
        (
            "vide, de haut en large",
            &String::new(),
            (76, 1091),
            (2726, 30),
        ),
        ("adresses longues", &links, (80, 24), (81, 24)),
        ("noms de lien longs", &named, (80, 24), (81, 24)),
        ("liens nombreux", &small, (80, 24), (81, 24)),
        ("titres, demandes, sonneries", &noisy, (80, 24), (81, 24)),
    ] {
        let start = LIVE.load(Ordering::Relaxed);
        PEAK.store(start, Ordering::Relaxed);
        let mut term = jaspe_vt::Term::new(from, rows, 2000);
        term.limit_scrollback_bytes(HISTORY);
        for part in said
            .as_bytes()
            .chunks(jaspe_bureau::terminal::READ_PER_TURN)
        {
            term.input(part);
        }
        term.resize(to, then);
        let peak = PEAK.load(Ordering::Relaxed) - start;
        let bound = jaspe_vt::Term::peak_bytes(from, rows, 2000, HISTORY)
            .max(jaspe_vt::Term::peak_bytes(to, then, 2000, HISTORY));
        println!("{name} : pic {peak} o gardés sous {bound}");
        assert!(term.scrollback().bytes() <= HISTORY);
        assert!(peak <= bound, "{name} : pic {peak} o, borne {bound}");
    }
}

/// Octets demandés au tas pendant `f` : au plus haut, et ce qui en reste.
fn heap_of<T>(f: impl FnOnce() -> T) -> (T, usize, usize) {
    let start = MINE.get().0;
    MINE.set((start, start));
    let out = f();
    let (live, peak) = MINE.get();
    let since = |at: isize| usize::try_from(at - start).unwrap_or(0);
    (out, since(peak), since(live))
}

/// Ce qu'une ligne dit peser ([`jaspe_vt::Line::bytes`]) couvre ce qu'elle
/// tient du tas, table des combinants comprise, à tout remplissage : posés
/// dans l'ordre, à rebours, en désordre, puis à moitié retirés.
#[test]
fn a_line_weighs_no_more_than_it_says() {
    use jaspe_vt::{Cell, Line};
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let orders: [fn(usize, usize) -> usize; 3] =
        [|i, _| i, |i, n| n - 1 - i, |i, n| (i * 7919) % n];
    let mut worst = 0;
    for cols in [1, 2, 11, 12, 13, 80, 626, 4096] {
        for order in orders {
            for (keep, name) in [
                (1, "pleine"),
                (2, "une sur deux"),
                (7, "une sur sept"),
                (usize::MAX, "vidée"),
            ] {
                let (line, _, held) = heap_of(|| {
                    let mut l = Line::new(cols);
                    for i in 0..cols {
                        for _ in 0..8 {
                            l.push_zerowidth(order(i, cols), '\u{301}');
                        }
                    }
                    for col in (0..cols).filter(|c| c % keep != 0 || keep > cols) {
                        l.set(col, Cell::default());
                    }
                    l
                });
                let said = line.bytes() - size_of::<Line>();
                assert!(keep != usize::MAX || said == cols * size_of::<Cell>());
                worst = worst.max(held * 100 / said);
                assert!(held <= said, "{cols}, {name} : {held} o, {said} dits");
                let (copy, _, held) = heap_of(|| line.clone());
                assert!(held <= copy.bytes() - size_of::<Line>(), "{cols}, copie");
            }
        }
    }
    println!("ligne : pic {worst} % de ce qu'elle dit, au pire");
}

/// Le cache de glyphes tient son budget dans le tas, même rempli des plus
/// petits glyphes : ce sont ses arbres qui pèsent, pas ses images.
#[test]
fn the_glyph_cache_holds_its_budget() {
    use jaspe_geom::Fixed;
    use jaspe_text::{Font, GlyphCache, GlyphId};
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    const MONO: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono[wght].ttf");
    const BUDGET: usize = 512 << 10;
    let font = Font::parse(MONO).unwrap();
    for size in [4, 9, 24] {
        let (cache, _, held) = heap_of(|| {
            let mut cache = GlyphCache::new(BUDGET);
            for i in 0..12_000 {
                let g = GlyphId((i % font.glyph_count()) as u16);
                let _ = cache.glyph(i as u32 % 2, &font, g, Fixed::from_int(size), 0);
            }
            cache
        });
        println!(
            "glyphes de {size} : pic {held} o tenus, {} entrées",
            cache.len()
        );
        assert!(cache.used_bytes() > BUDGET * 9 / 10, "rempli");
        assert!(held <= BUDGET, "{size} : {held} o");
    }
}

/// Chaque terme de [`jaspe_vt::Term::peak_bytes`] poussé à son maximum, les
/// autres petits : aucun ne se cache dans la place d'un autre.
#[test]
fn each_term_of_the_bound_holds_alone() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let marks = "\u{301}".repeat(8);
    let dense = |n: usize| format!("e{marks}").repeat(n);
    let (small, lines) = (16 << 10, 50);
    let rows = |n: usize| "\r\n".repeat(n);
    for (name, said, lines, history, (from, r0), shapes) in [
        // Trois écrans, sans historique.
        (
            "écrans",
            format!("{0}\x1b[?1049h{0}\x1b[?1049l", dense(200 * 100)),
            0,
            0,
            (200, 100),
            [(199, 100), (101, 100), (200, 100)],
        ),
        // L'historique, dans une petite fenêtre.
        (
            "historique",
            dense(80 * 700),
            2000,
            3 << 20,
            (80, 2),
            [(79, 2), (41, 2), (80, 2)],
        ),
        // L'anneau : des lignes si étroites que leurs places comptent.
        (
            "anneau",
            rows(9000),
            4000,
            300 << 10,
            (1, 1),
            [(2, 1), (1, 1), (2, 1)],
        ),
        (
            "rangées",
            rows(9000),
            0,
            0,
            (1, 4096),
            [(2, 4096), (1, 4096), (2, 4095)],
        ),
        // Une ligne logique sans fin : le passage, et rien d'autre.
        (
            "passage étroit",
            dense(5000),
            lines,
            small,
            (40, 2),
            [(39, 2), (40, 2), (7, 2)],
        ),
        (
            "passage large",
            dense(4 * 4096),
            4,
            2 << 20,
            (4096, 1),
            [(4095, 1), (1000, 1), (4096, 1)],
        ),
        // Les réponses que personne ne lit.
        (
            "réponses",
            "\x1b[c".repeat(30_000),
            lines,
            small,
            (10, 2),
            [(9, 2), (10, 2), (9, 2)],
        ),
        // Les liens, courts puis longs.
        (
            "liens courts",
            (0..20_000).map(|i| format!("\x1b]8;;{i}\x07x")).collect(),
            lines,
            small,
            (10, 2),
            [(9, 2), (10, 2), (9, 2)],
        ),
        (
            "liens longs",
            (0..3000)
                .map(|i| format!("\x1b]8;id={i};{}\x07x", "u".repeat(2000)))
                .collect(),
            lines,
            small,
            (10, 2),
            [(9, 2), (10, 2), (9, 2)],
        ),
        // Tout ce qu'une séquence demande au pire, la table des liens pleine
        // et compactée, titres et presse-papiers d'octets hors d'UTF-8.
        (
            "liens et textes",
            {
                let bad = "\u{1}".repeat(4000);
                let texts = format!("\x1b]0;{bad}\x07\x1b]52;c;{}\x07", "////".repeat(1000));
                let links = |n: usize, id: &str| -> String {
                    (0..n)
                        .map(|i| format!("\x1b]8;id={id};{i}\x07\r"))
                        .collect()
                };
                // La dernière adresse trouve la table pleine : elle la compacte.
                texts.repeat(2) + &links(13_400, "") + &links(10, &bad)
            },
            0,
            0,
            (1, 1),
            [(1, 1), (1, 1), (1, 1)],
        ),
        // Titre, presse-papiers, chaînes trop longues.
        (
            "petites choses",
            format!(
                "\x1b]0;{}\x07\x1b]52;c;{}\x07",
                "t".repeat(9000),
                "QUJD".repeat(2000)
            )
            .repeat(20),
            lines,
            small,
            (10, 2),
            [(9, 2), (10, 2), (9, 2)],
        ),
    ] {
        let bound = shapes
            .iter()
            .chain([&(from, r0)])
            .map(|&(c, r)| jaspe_vt::Term::peak_bytes(c, r, lines, history))
            .max()
            .unwrap();
        // Ce que ce cas ne touche pas : la table des liens, les réponses.
        let unused = usize::from(!name.starts_with("liens")) * jaspe_vt::LinkTable::MAX_BYTES
            + usize::from(name != "réponses") * 3 * jaspe_vt::Outbox::MAX_RESPONSES;
        // U+0001, qu'une chaîne OSC ne garde pas, vaut ici un octet hors d'UTF-8.
        let said: Vec<u8> = (said.bytes())
            .map(|b| if b == 1 { 0xFF } else { b })
            .collect();
        let (_, peak, _) = heap_of(|| {
            let mut t = jaspe_vt::Term::new(from, r0, lines);
            t.limit_scrollback_bytes(history);
            t.input(&said);
            for (c, r) in shapes {
                t.resize(c, r);
            }
            t
        });
        println!("{name} : pic {peak} o sous {}", bound - unused);
        assert!(peak <= bound - unused, "{name} : {peak} o");
    }
}

/// Une fenêtre entière ne demande jamais plus que
/// [`jaspe_bureau::terminal::WINDOW_BYTES`], image de la fenêtre à part :
/// moteur, ce que le dessin retient, glyphes et tampon de lecture, les deux
/// écrans et l'historique pleins de combinants, liens et titres compris,
/// dessinés, puis redécoupés. Les fenêtres démesurées, jusqu'à la plus
/// grande image que [`Surface`] accepte et d'une forme à l'autre, montrent
/// que le code borne la grille au lieu de compter sur la taille de l'écran.
#[test]
fn a_whole_window_has_a_bounded_peak() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let look = Look::default();
    let marks = "\u{301}".repeat(8);
    for (name, from, to) in [
        ("626 × 140", Size::new(5030, 2816), Size::new(4000, 2816)),
        ("élargie", Size::new(4000, 2816), Size::new(5030, 2816)),
        ("démesurée", Size::new(9000, 5000), Size::new(5000, 9000)),
        (
            "haute puis large",
            Size::new(480, 16_384),
            Size::new(16_384, 480),
        ),
        (
            "large puis haute",
            Size::new(16_384, 480),
            Size::new(480, 16_384),
        ),
        (
            "la plus large",
            Size::new(16_384, 2000),
            Size::new(480, 480),
        ),
    ] {
        let mut first = Surface::new(from.width, from.height, Color::from_argb(0)).unwrap();
        let mut second = Surface::new(to.width, to.height, Color::from_argb(0)).unwrap();
        // De quoi remplir l'écran, et 3 Mio d'historique au-dessus.
        let cells = (from.width / 8 * (from.height / 20)) as usize + 40_000;
        // Des lettres de toutes sortes : le cache de glyphes se remplit aussi.
        let dense: String = (0..cells)
            .flat_map(|i| {
                [char::from(b'!' + (i % 94) as u8)]
                    .into_iter()
                    .chain(marks.chars())
            })
            .collect();
        let links: String = (0..4000)
            .map(|i| {
                format!(
                    "\x1b]8;;{i}{}\x1b\\\x1b]0;{i}{}\x07",
                    "u".repeat(2000),
                    "t".repeat(2000)
                )
            })
            .collect();
        let said = format!("{dense}{links}\x1b]8;;\x07\x1b[?1049h{dense}").leak();
        let clipboard = Rc::new(RefCell::new(MemoryClipboard::default()));
        let start = LIVE.load(Ordering::Relaxed);
        PEAK.store(start, Ordering::Relaxed);
        let mut t = Terminal::new(Box::new(Says(said.as_bytes())), clipboard).unwrap();
        t.event(ClientEvent::Resized(from), &mut first, look);
        // Titres et liens ne redessinent rien : un nombre de tours, pas la zone
        // rendue, dit que tout est lu.
        for _ in 0..=said.len() / jaspe_bureau::terminal::READ_PER_TURN {
            t.poll(&mut first, look);
        }
        let kept = t.term().scrollback().bytes();
        assert!(
            kept > (3 << 20) - (1 << 19),
            "{name} : historique de {kept} o"
        );
        t.event(ClientEvent::Resized(to), &mut second, look);
        t.event(ClientEvent::Resized(from), &mut first, look);
        let peak = PEAK.load(Ordering::Relaxed) - start;
        let bound = jaspe_bureau::terminal::WINDOW_BYTES;
        println!("{name} : {:?}, pic {peak} o gardés sous {bound}", t.grid());
        assert!(peak <= bound, "{name} : pic {peak} o, borne {bound}");
    }
}
