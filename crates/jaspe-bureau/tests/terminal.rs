//! L'application « Terminal » dans le bureau entier : ce que les touches
//! envoient au programme, la taille qu'il apprend, la sélection et le
//! presse-papiers, la molette ; et la grille dessinée au pixel près, sur
//! un écran de 1360 × 768 et sur un écran de 2560 × 1600 à l'échelle 2.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Bench, find_key, pnm, setup_for};
use jaspe_bureau::terminal::{GridSize, MemoryJournal, TermSession};
use jaspe_bureau::{Scale, Services, TERMINAL};
use jaspe_desktop::FrameButton;
use jaspe_geom::{Point, Rect, Size};
use jaspe_testkit::assert_digest;
use jaspe_theme::{Scheme, Theme, Token, app_palette, terminal_palette};

const CTRL: u8 = 0xE0;
const SHIFT: u8 = 0xE1;
const ALT: u8 = 0xE2;
const ENTER: u8 = 0x28;
const BACKSPACE: u8 = 0x2A;
const UP: u8 = 0x52;
const LEFT: u8 = 0x50;
/// Touche morte de l'accent circonflexe (AZERTY).
const CIRCUMFLEX: u8 = 0x2F;

/// Ce que le programme d'essai a vu, partagé avec l'essai.
#[derive(Default)]
struct Seen {
    written: Vec<u8>,
    sizes: Vec<GridSize>,
    /// Ce qu'il écrira au prochain tour.
    output: Vec<u8>,
    ended: bool,
}

/// Programme d'essai : écrit ce qu'on lui donne, garde ce qu'il reçoit.
struct Script(Rc<RefCell<Seen>>);

impl TermSession for Script {
    fn read(&mut self, out: &mut [u8]) -> usize {
        let mut seen = self.0.borrow_mut();
        let n = out.len().min(seen.output.len());
        for (to, b) in out.iter_mut().zip(seen.output.drain(..n)) {
            *to = b;
        }
        n
    }
    fn write(&mut self, bytes: &[u8]) {
        self.0.borrow_mut().written.extend_from_slice(bytes);
    }
    fn resize(&mut self, size: GridSize) {
        self.0.borrow_mut().sizes.push(size);
    }
    fn ended(&self) -> bool {
        self.0.borrow().ended
    }
}

/// Un bureau sur `screen` à l'échelle `scale`, « Terminal » ouvert devant
/// le programme d'essai qui écrira d'abord `first`.
fn terminal(
    screen: Size,
    scale: u8,
    theme: Theme,
    first: &[u8],
) -> (
    jaspe_bureau::Session<'static, 'static>,
    Bench,
    Rc<RefCell<Seen>>,
) {
    let seen = Rc::new(RefCell::new(Seen {
        output: first.to_vec(),
        ..Seen::default()
    }));
    let shared = Rc::clone(&seen);
    let services = Services {
        terminal: Some(Box::new(move || {
            Some(Box::new(Script(Rc::clone(&shared))) as Box<dyn TermSession>)
        })),
        ..Services::default()
    };
    let mut setup = setup_for(screen, theme);
    setup.look.scale = Scale::new(scale);
    setup.autostart = &[TERMINAL];
    let session = jaspe_bureau::session_with(setup, services).unwrap();
    assert_eq!(session.windows(), 1);
    let bench = Bench::dense(screen, Scale::new(scale));
    (session, bench, seen)
}

/// Zone cliente de la seule fenêtre, en unités.
fn client(session: &jaspe_bureau::Session<'static, 'static>) -> Rect {
    let stack = session.desktop().seat().stack();
    stack.client_rect(stack.order()[0]).unwrap()
}

/// Pixel de l'écran au milieu de la cellule (`col`, `row`).
fn cell_pixel(
    session: &jaspe_bureau::Session<'static, 'static>,
    bench: &Bench,
    scale: u8,
    col: i32,
    row: i32,
) -> u32 {
    let k = i32::from(scale);
    let c = client(session);
    let x = (c.x0() + 8 + col * 8) * k + 4 * k;
    let y = (c.y0() + 8 + row * 20) * k + 10 * k;
    bench.display.pixel(x, y).unwrap() & 0x00FF_FFFF
}

fn rgb(c: jaspe_theme::Rgb) -> u32 {
    (u32::from(c.r()) << 16) | (u32::from(c.g()) << 8) | u32::from(c.b())
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, police entière ; sur l'hôte ; sous Miri, les essais de terminal::keys parcourent les mêmes encodages"
)]
fn keys_reach_the_program_as_xterm_sends_them() {
    let (mut session, mut bench, seen) = terminal(Size::new(1360, 768), 1, Theme::Dark, b"$ ");
    bench.type_text("été @{");
    bench.tap(CIRCUMFLEX);
    bench.type_text("e");
    bench.tap(ENTER);
    bench.tap(BACKSPACE);
    bench.tap(UP);
    bench.chord(&[CTRL], find_key('c').unwrap().0);
    bench.chord(&[CTRL], LEFT);
    bench.chord(&[ALT], find_key('b').unwrap().0);
    session.run(&mut bench).unwrap();
    let seen = seen.borrow();
    assert_eq!(
        String::from_utf8_lossy(&seen.written),
        "été @{ê\r\x7f\x1b[A\x03\x1b[1;5D\x1bb"
    );
    // À l'ouverture, le programme apprend 80 × 24.
    assert_eq!(seen.sizes.first(), Some(&GridSize { cols: 80, rows: 24 }));
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768 ; sur l'hôte ; sous Miri, metrics_follow_the_scale vérifie le calcul de la grille"
)]
fn the_program_learns_each_new_size() {
    let (mut session, mut bench, seen) = terminal(Size::new(1360, 768), 1, Theme::Dark, b"");
    session.run(&mut bench).unwrap();
    let stack = session.desktop().seat().stack();
    let id = stack.order()[0];
    let button = stack.button_rect(id, FrameButton::Maximize).unwrap();
    let at = Point::new(button.x0() + 4, button.y0() + 4);
    bench.point_at(at);
    bench.button(true);
    bench.button(false);
    session.run(&mut bench).unwrap();
    let c = client(&session);
    let expected = GridSize {
        // 8 unités à gauche ; à droite, 4 et la barre de défilement (12).
        cols: ((c.width() - 24) / 8) as u16,
        rows: ((c.height() - 16) / 20) as u16,
    };
    assert!(expected.cols > 80 && expected.rows > 24, "{expected:?}");
    assert_eq!(seen.borrow().sizes.last(), Some(&expected));
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768 ; sur l'hôte ; sous Miri, selection_text_joins_wrapped_lines_and_trims parcourt la sélection"
)]
fn a_dragged_selection_is_copied_and_pasted_back() {
    let (mut session, mut bench, seen) = terminal(
        Size::new(1360, 768),
        1,
        Theme::Dark,
        b"premiere ligne\r\nseconde\r\n$ ",
    );
    session.run(&mut bench).unwrap();
    let c = client(&session);
    // De « ligne » (colonne 9 de la ligne 0) à « sec » (colonne 2 de la
    // ligne 1).
    let at = |col: i32, row: i32| Point::new(c.x0() + 8 + col * 8 + 4, c.y0() + 8 + row * 20 + 10);
    bench.drag(at(9, 0), at(2, 1));
    bench.chord(&[CTRL, SHIFT], find_key('c').unwrap().0);
    bench.chord(&[CTRL, SHIFT], find_key('v').unwrap().0);
    session.run(&mut bench).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&seen.borrow().written),
        "ligne\rsec"
    );
}

/// La sortie de l'essai de rendu : invite et `ls` en couleurs, barres des
/// 256 couleurs et des couleurs vraies, attributs, filets, caractères
/// larges (sans glyphe dans JetBrains Mono : des boîtes).
fn sample() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(
        "\x1b]0;essai@silex: ~\x07\x1b[1;32messai@silex\x1b[0m:\x1b[1;34m~\x1b[0m$ ls --color\r\n\x1b[1;34mdocuments\x1b[0m  \x1b[1;32mlancer.sh\x1b[0m  notes.txt\r\n".as_bytes(),
    );
    for n in 16..=87u16 {
        out.extend_from_slice(format!("\x1b[48;5;{n}m ").as_bytes());
    }
    out.extend_from_slice(b"\x1b[0m\r\n");
    for i in 0..72u16 {
        let r = (i * 255 / 71) as u8;
        out.extend_from_slice(format!("\x1b[48;2;{r};64;{}m ", 255 - r).as_bytes());
    }
    out.extend_from_slice(b"\x1b[0m\r\n");
    for n in 0..16u16 {
        out.extend_from_slice(format!("\x1b[38;5;{n}m\u{2588}\u{2588}\x1b[0m").as_bytes());
    }
    out.extend_from_slice(
        "\r\n\x1b[1mgras\x1b[0m \x1b[2matténué\x1b[0m \x1b[4msouligné\x1b[0m \x1b[7minverse\x1b[0m \x1b[9mbarré\x1b[0m \x1b[48;5;196m rouge \x1b[0m\r\n┌────────┐\r\n│ boîte  │\r\n└────────┘\r\n漢字, é, ß, Ω, ж, 😀\r\n$ ".as_bytes(),
    );
    out
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur des écrans de 1360 × 768 et 2560 × 1600, comparé à des images ; sur l'hôte ; sous Miri, colors_of_the_256_palette et les essais de jaspe-vt couvrent couleurs et grille"
)]
fn the_grid_is_drawn_to_the_pixel_on_both_screens() {
    for (screen, scale, theme, name) in [
        (
            Size::new(1360, 768),
            1,
            Theme::Dark,
            "terminal_1360x768_sombre",
        ),
        (
            Size::new(1360, 768),
            1,
            Theme::Light,
            "terminal_1360x768_clair",
        ),
        (
            Size::new(2560, 1600),
            2,
            Theme::Dark,
            "terminal_2560x1600_sombre",
        ),
    ] {
        let (mut session, mut bench, _) = terminal(screen, scale, theme, &sample());
        session.run(&mut bench).unwrap();
        let palette = terminal_palette(theme);
        let accent = rgb(app_palette(Scheme::DEFAULT, theme).get(Token::AccentBord));
        // Fond de la grille, au pixel près, hors du texte.
        assert_eq!(
            cell_pixel(&session, &bench, scale, 79, 23),
            rgb(palette.background),
            "{name}"
        );
        // Couleur 196 du cube (rouge pur), fond de « rouge ».
        assert_eq!(
            cell_pixel(&session, &bench, scale, 38, 5),
            0xFF_0000,
            "{name}"
        );
        // Première case de la barre des 256 couleurs : 16, noir du cube.
        assert_eq!(
            cell_pixel(&session, &bench, scale, 0, 2),
            0x00_0000,
            "{name}"
        );
        // Couleur vraie : rouge 0, vert 64, bleu 255.
        assert_eq!(
            cell_pixel(&session, &bench, scale, 0, 3),
            0x00_40FF,
            "{name}"
        );
        // Seize couleurs du thème, en pavés pleins (U+2588) : la couleur 1.
        assert_eq!(
            cell_pixel(&session, &bench, scale, 2, 4),
            rgb(palette.ansi[1]),
            "{name}"
        );
        // Curseur en pavé, couleur d'accent, après « $ ».
        assert_eq!(cell_pixel(&session, &bench, scale, 2, 10), accent, "{name}");
        assert_digest(name, &pnm(&bench.display));
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, comparé à une image ; sur l'hôte ; sous Miri, les essais de jaspe-vt parcourent l'historique"
)]
fn the_wheel_scrolls_back_into_history() {
    let mut out = Vec::new();
    for i in 0..60 {
        out.extend_from_slice(format!("ligne {i}\r\n").as_bytes());
    }
    let (mut session, mut bench, seen) = terminal(Size::new(1360, 768), 1, Theme::Dark, &out);
    session.run(&mut bench).unwrap();
    let c = client(&session);
    bench.point_at(Point::new(c.x0() + 100, c.y0() + 100));
    // Un cran vers le haut : trois lignes ; puis une frappe ramène l'écran
    // vivant.
    bench
        .events
        .push_back(jaspe_bureau::DeviceEvent::Wheel { dx: 0, dy: -1 });
    session.run(&mut bench).unwrap();
    assert_digest("terminal_historique", &pnm(&bench.display));
    // 61 lignes, 24 rangées : 37 en historique, la vue commence à 34.
    // La barre de défilement est là, dans la marge de droite.
    let background = rgb(terminal_palette(Theme::Dark).background);
    let lane = (c.y0()..c.y1())
        .filter(|y| bench.display.pixel(c.x1() - 5, *y).unwrap() & 0x00FF_FFFF != background);
    assert!(lane.count() > 20, "pas de barre de défilement");
    bench.type_text("x");
    session.run(&mut bench).unwrap();
    assert_eq!(seen.borrow().written, b"x");
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768 ; sur l'hôte ; sous Miri, les essais de terminal::session parcourent l'écho et le journal"
)]
fn the_end_of_the_program_is_said_and_the_journal_can_be_read() {
    let (mut session, mut bench, seen) =
        terminal(Size::new(1360, 768), 1, Theme::Dark, b"au revoir");
    seen.borrow_mut().ended = true;
    session.run(&mut bench).unwrap();
    // Plus rien n'est envoyé à un programme fini.
    bench.type_text("x");
    session.run(&mut bench).unwrap();
    assert!(seen.borrow().written.is_empty());
    assert_digest("terminal_fini", &pnm(&bench.display));

    // Sans programme, le journal de la plateforme.
    let journal = MemoryJournal::new();
    journal.push_line("basalte : 4 cœurs");
    journal.push_line("reseau : bail 10.0.2.15/24");
    let reader = journal.clone();
    let services = Services {
        journal: Some(Box::new(move || Box::new(reader.clone()))),
        ..Services::default()
    };
    let mut setup = setup_for(Size::new(1360, 768), Theme::Dark);
    setup.autostart = &[TERMINAL];
    let mut session = jaspe_bureau::session_with(setup, services).unwrap();
    let mut bench = Bench::sized(Size::new(1360, 768));
    session.run(&mut bench).unwrap();
    assert_digest("terminal_journal", &pnm(&bench.display));
}
