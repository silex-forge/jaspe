//! Champ de saisie : édition, curseur visuel, sélection, bidirectionnel,
//! presse-papiers, bornes, défilement, dessin par état.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(clippy::cast_possible_truncation)]

mod common;

use common::{Env, center, frame};
use jaspe_geom::Point;
use jaspe_testkit::Rng;
use jaspe_theme::Token;
use jaspe_ui::{
    ActionKind, Axis, Button as Mouse, Clipboard, Dir, Input, Item, Key, MemoryClipboard, Mods, Ui,
    WidgetId,
};
use jaspe_widgets::{MAX_FIELD_BYTES, TextField};

fn setup<'e>(env: &'e Env, value: &str) -> (Ui<'e, 'static>, WidgetId) {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let f = TextField::add(
        &mut ui,
        root,
        "Nom du dossier",
        "Par exemple : Factures 2026",
        value,
    )
    .unwrap();
    frame(&mut ui, 300, 60);
    let mut work = ui.default_work();
    ui.set_focus(Some(f), true, &mut work).unwrap();
    frame(&mut ui, 300, 60);
    (ui, f)
}

fn send(ui: &mut Ui<'_, '_>, clip: &mut MemoryClipboard, input: Input) {
    let mut work = ui.default_work();
    ui.dispatch(input, clip, &mut work).unwrap();
}

fn key(ui: &mut Ui<'_, '_>, clip: &mut MemoryClipboard, k: Key, mods: Mods) {
    send(ui, clip, Input::KeyDown(k, mods));
}

fn typed(ui: &mut Ui<'_, '_>, clip: &mut MemoryClipboard, s: &str) {
    for c in s.chars() {
        send(ui, clip, Input::Text(c));
    }
}

fn value(ui: &Ui<'_, '_>, f: WidgetId) -> String {
    let t = ui.get::<TextField>(f).unwrap().text();
    String::from_utf8(ui.texts().get(t).unwrap().to_vec()).unwrap()
}

fn field<'u>(ui: &'u Ui<'_, '_>, f: WidgetId) -> &'u TextField {
    ui.get::<TextField>(f).unwrap()
}

fn carets(ui: &Ui<'_, '_>, f: WidgetId) -> Vec<i32> {
    ui.display_list(f)
        .unwrap()
        .items()
        .iter()
        .filter_map(|i| match i {
            Item::Rect {
                rect,
                color: Token::Texte,
            } if rect.width() == 1 => Some(rect.x0()),
            _ => None,
        })
        .collect()
}

const CTRL: Mods = Mods::CTRL;

#[test]
fn typing_editing_and_clusters() {
    let env = Env::new();
    let (mut ui, f) = setup(&env, "");
    let mut clip = MemoryClipboard::default();
    typed(&mut ui, &mut clip, "Factures");
    assert_eq!(value(&ui, f), "Factures");
    key(&mut ui, &mut clip, Key::Home, Mods::NONE);
    typed(&mut ui, &mut clip, "Le\u{301}s ");
    assert_eq!(value(&ui, f), "Le\u{301}s Factures");
    // Effacer : la lettre et sa marque partent ensemble.
    key(&mut ui, &mut clip, Key::Left, Mods::NONE);
    key(&mut ui, &mut clip, Key::Left, Mods::NONE);
    key(&mut ui, &mut clip, Key::Backspace, Mods::NONE);
    assert_eq!(value(&ui, f), "Ls Factures");
    key(&mut ui, &mut clip, Key::Delete, Mods::NONE);
    assert_eq!(value(&ui, f), "L Factures");
    // Contrôles ignorés ; Entrée soumet.
    send(&mut ui, &mut clip, Input::Text('\n'));
    key(&mut ui, &mut clip, Key::Enter, Mods::NONE);
    assert_eq!(value(&ui, f), "L Factures");
    let acts: Vec<_> = ui.drain_actions().map(|a| a.kind).collect();
    assert_eq!(acts.last(), Some(&ActionKind::Submitted));
    assert_eq!(
        acts.iter().filter(|k| **k == ActionKind::Changed).count(),
        8 + 5 + 2
    );
    // Effacer au bord : rien.
    key(&mut ui, &mut clip, Key::Home, Mods::NONE);
    key(&mut ui, &mut clip, Key::Backspace, Mods::NONE);
    assert_eq!(value(&ui, f), "L Factures");
    assert_eq!(ui.drain_actions().count(), 0);
}

#[test]
fn selection_and_clipboard() {
    let env = Env::new();
    let (mut ui, f) = setup(&env, "Factures 2026");
    let mut clip = MemoryClipboard::default();
    for _ in 0..4 {
        key(&mut ui, &mut clip, Key::Left, Mods::SHIFT);
    }
    assert_eq!(field(&ui, f).selection(), 9..13);
    key(&mut ui, &mut clip, Key::Char('c'), CTRL);
    assert_eq!(clip.text, b"2026");
    key(&mut ui, &mut clip, Key::Char('x'), CTRL);
    assert_eq!(value(&ui, f), "Factures ");
    clip.write(b"mars\r\n2027\xFF\xFE");
    key(&mut ui, &mut clip, Key::Char('v'), CTRL);
    assert_eq!(
        value(&ui, f),
        "Factures mars  2027",
        "contrôles en espaces, octets invalides coupés"
    );
    key(&mut ui, &mut clip, Key::Char('a'), CTRL);
    assert_eq!(field(&ui, f).selection(), 0..value(&ui, f).len());
    // Une flèche sans Maj replie la sélection sur son bord.
    key(&mut ui, &mut clip, Key::Left, Mods::NONE);
    assert_eq!(field(&ui, f).selection(), 0..0);
    assert_eq!(field(&ui, f).caret(), 0);
    // Sélection dessinée derrière le texte, curseur caché.
    key(&mut ui, &mut clip, Key::End, Mods::SHIFT);
    frame(&mut ui, 300, 60);
    let items = ui.display_list(f).unwrap().items();
    let sel = items
        .iter()
        .position(|i| {
            matches!(
                i,
                Item::Rect {
                    color: Token::Selection,
                    ..
                }
            )
        })
        .unwrap();
    let text = items
        .iter()
        .position(|i| matches!(i, Item::Text { .. }))
        .unwrap();
    assert!(sel < text);
    assert!(carets(&ui, f).is_empty());
}

#[test]
fn pointer_places_and_drags_the_caret() {
    let env = Env::new();
    let (mut ui, f) = setup(&env, "abcdefgh");
    let mut clip = MemoryClipboard::default();
    let r = ui.rect(f).unwrap();
    let y = center(r).y;
    let start = Point::new(r.x0() + 10, y);
    send(&mut ui, &mut clip, Input::PointerMove(start));
    send(
        &mut ui,
        &mut clip,
        Input::PointerDown(start, Mouse::Primary),
    );
    assert_eq!(field(&ui, f).caret(), 0);
    // Glisser au-delà du bord : la sélection va jusqu'au bout.
    send(
        &mut ui,
        &mut clip,
        Input::PointerMove(Point::new(r.x1() + 40, y)),
    );
    send(
        &mut ui,
        &mut clip,
        Input::PointerUp(Point::new(r.x1() + 40, y), Mouse::Primary),
    );
    assert_eq!(field(&ui, f).selection(), 0..8);
    // Un clic au milieu du texte : entre deux lettres.
    frame(&mut ui, 300, 60);
    let mid = Point::new(r.x0() + 10 + 25, y);
    send(&mut ui, &mut clip, Input::PointerDown(mid, Mouse::Primary));
    send(&mut ui, &mut clip, Input::PointerUp(mid, Mouse::Primary));
    let c = field(&ui, f).caret();
    assert!((1..8).contains(&c), "{c}");
    frame(&mut ui, 300, 60);
    let x = carets(&ui, f)[0];
    assert!(
        (x - mid.x).abs() <= 6,
        "curseur près du clic : {x} vs {}",
        mid.x
    );
}

#[test]
fn arrows_move_visually_in_mixed_text() {
    let env = Env::new();
    // Hébreu au milieu d'un texte latin : à l'écran, « abc », puis les
    // lettres hébraïques de droite à gauche, puis « xyz ».
    let (mut ui, f) = setup(&env, "abc \u{5D0}\u{5D1}\u{5D2} xyz");
    let mut clip = MemoryClipboard::default();
    key(&mut ui, &mut clip, Key::Home, Mods::NONE);
    frame(&mut ui, 300, 60);
    let mut x = carets(&ui, f)[0];
    let r0 = x;
    let mut indices = vec![field(&ui, f).caret()];
    for _ in 0..16 {
        key(&mut ui, &mut clip, Key::Right, Mods::NONE);
        frame(&mut ui, 300, 60);
        indices.push(field(&ui, f).caret());
        // La flèche droite avance toujours vers la droite de l'écran : un
        // des traits dessinés (deux aux frontières de sens) n'est pas plus
        // à gauche que la position d'avant (à une frontière, deux octets
        // partagent une place à l'écran).
        let next = carets(&ui, f).into_iter().filter(|&c| c >= x).min();
        match next {
            Some(n) => x = n,
            None => assert_eq!(field(&ui, f).caret(), value(&ui, f).len(), "{indices:?}"),
        }
    }
    assert!(x > r0 + 60, "le curseur a traversé le texte : {x}");
    // ... alors que l'ordre logique recule dans l'hébreu.
    assert!(indices.windows(2).any(|w| w[1] < w[0]), "{indices:?}");
    assert_eq!(*indices.last().unwrap(), value(&ui, f).len());
    // Aller puis retour.
    for _ in 0..16 {
        key(&mut ui, &mut clip, Key::Left, Mods::NONE);
    }
    assert_eq!(field(&ui, f).caret(), 0);
}

#[test]
fn rtl_text_starts_at_the_end_of_the_box() {
    let env = Env::new();
    let (mut ui, f) = setup(&env, "\u{5E9}\u{5DC}\u{5D5}\u{5DD}");
    frame(&mut ui, 300, 60);
    let r = ui.rect(f).unwrap();
    let origin = ui
        .display_list(f)
        .unwrap()
        .items()
        .iter()
        .find_map(|i| match i {
            Item::Text { origin, .. } => Some(origin.x),
            _ => None,
        })
        .unwrap();
    assert!(
        origin > center(r).x,
        "texte hébreu collé à droite : {origin}"
    );
    // Curseur à la fin logique = au bout gauche du texte.
    assert!(carets(&ui, f)[0] < r.x1() - 10);
    assert!(carets(&ui, f)[0] >= origin - 1);
    // Interface de droite à gauche, champ vide : l'indice à droite.
    let (mut ui, f) = setup(&env, "");
    ui.set_direction(Dir::Rtl);
    frame(&mut ui, 300, 60);
    let r = ui.rect(f).unwrap();
    let c = carets(&ui, f)[0];
    assert!(
        c > center(r).x,
        "curseur d'un champ vide au début (à droite) : {c}"
    );
}

#[test]
fn long_text_scrolls_to_keep_the_caret_visible() {
    let env = Env::new();
    // Sous Miri, un texte deux fois plus court, qui déborde encore.
    let (mut ui, f) = setup(&env, &"mot ".repeat(if cfg!(miri) { 20 } else { 40 }));
    let mut clip = MemoryClipboard::default();
    let r = ui.rect(f).unwrap();
    let inside = |x: i32| x >= r.x0() + 10 && x < r.x1() - 10;
    frame(&mut ui, 300, 60);
    assert!(inside(carets(&ui, f)[0]), "fin visible");
    key(&mut ui, &mut clip, Key::Home, Mods::NONE);
    frame(&mut ui, 300, 60);
    assert_eq!(carets(&ui, f)[0], r.x0() + 10, "début visible");
    for _ in 0..if cfg!(miri) { 45 } else { 60 } {
        key(&mut ui, &mut clip, Key::Right, Mods::NONE);
        frame(&mut ui, 300, 60);
        assert!(inside(carets(&ui, f)[0]));
    }
    // Le texte est coupé au cadre intérieur.
    let items = ui.display_list(f).unwrap().items();
    assert!(
        items.iter().any(
            |i| matches!(i, Item::PushClip(c) if c.x0() == r.x0() + 10 && c.x1() == r.x1() - 10)
        )
    );
}

#[test]
fn length_is_bounded() {
    let env = Env::new();
    let big = "é".repeat(MAX_FIELD_BYTES);
    let (mut ui, f) = setup(&env, &big);
    assert_eq!(value(&ui, f).len(), MAX_FIELD_BYTES);
    let mut clip = MemoryClipboard::default();
    typed(&mut ui, &mut clip, "z");
    assert_eq!(value(&ui, f).len(), MAX_FIELD_BYTES, "plein : rien n'entre");
    key(&mut ui, &mut clip, Key::Backspace, Mods::NONE);
    // Un caractère de 2 octets ne se coupe jamais en deux.
    clip.write("ééé".as_bytes());
    key(&mut ui, &mut clip, Key::Char('v'), CTRL);
    let v = value(&ui, f);
    assert_eq!(v.len(), MAX_FIELD_BYTES);
}

#[test]
fn states_follow_the_charter() {
    let env = Env::new();
    let (mut ui, f) = setup(&env, "");
    let has =
        |ui: &Ui<'_, '_>, w: u8, c: Token| {
            ui.display_list(f).unwrap().items().iter().any(
                |i| matches!(i, Item::PanRing { width, color, .. } if *width == w && *color == c),
            )
        };
    assert!(has(&ui, 2, Token::Focus), "focus : anneau");
    assert_eq!(carets(&ui, f).len(), 1, "focus : curseur");
    assert!(
        ui.display_list(f).unwrap().items().iter().any(|i| matches!(
            i,
            Item::Text {
                color: Token::TexteDoux,
                ..
            }
        )),
        "indice"
    );
    ui.update::<TextField, _>(f, |t, _| {
        t.set_error(true);
        (jaspe_ui::Reply::REPAINT, ())
    })
    .unwrap();
    frame(&mut ui, 300, 60);
    assert!(
        has(&ui, 2, Token::Danger) && !has(&ui, 2, Token::Focus),
        "erreur : contour danger"
    );
    ui.set_disabled(f, true).unwrap();
    frame(&mut ui, 300, 60);
    let items = ui.display_list(f).unwrap().items();
    assert!(matches!(
        items[0],
        Item::Pan {
            color: Token::Surface,
            ..
        }
    ));
    assert!(carets(&ui, f).is_empty());
    let mut s = String::new();
    ui.write_tree(&mut s).unwrap();
    assert!(s.contains("textfield \"Nom du dossier\" disabled"), "{s}");
}

#[test]
fn random_editing_never_panics_and_stays_valid() {
    let env = Env::new();
    let (mut ui, f) = setup(&env, "ab\u{5D0}\u{301}c");
    let mut clip = MemoryClipboard::default();
    let mut rng = Rng::from_env(0xF1E1_D001);
    let keys = [
        Key::Left,
        Key::Right,
        Key::Home,
        Key::End,
        Key::Backspace,
        Key::Delete,
        Key::Char('a'),
        Key::Char('c'),
        Key::Char('x'),
        Key::Char('v'),
    ];
    let chars = [
        'a',
        'é',
        '\u{301}',
        '\u{5D0}',
        '\u{627}',
        ' ',
        '\u{202E}',
        '1',
        '\u{1F600}',
    ];
    let r = ui.rect(f).unwrap();
    for _ in 0..if cfg!(miri) { 40 } else { 2_000 } {
        match rng.below(5) {
            0 => {
                let k = keys[rng.below(keys.len() as u64) as usize];
                let mods = Mods {
                    shift: rng.coin(),
                    ctrl: rng.coin(),
                    ..Mods::NONE
                };
                key(&mut ui, &mut clip, k, mods);
            }
            1 => {
                let x = rng.range_i32(r.x0() - 20, r.x1() + 20);
                let p = Point::new(x, center(r).y);
                let input = match rng.below(3) {
                    0 => Input::PointerDown(p, Mouse::Primary),
                    1 => Input::PointerMove(p),
                    _ => Input::PointerUp(p, Mouse::Primary),
                };
                send(&mut ui, &mut clip, input);
            }
            2 => {
                frame(&mut ui, 300, 60);
            }
            _ => send(
                &mut ui,
                &mut clip,
                Input::Text(chars[rng.below(chars.len() as u64) as usize]),
            ),
        }
        let v = value(&ui, f);
        let t = field(&ui, f);
        assert!(
            v.is_char_boundary(t.caret()) && t.selection().end <= v.len(),
            "{v:?} {:?}",
            t.selection()
        );
    }
}

/// Planche des états du champ, à comparer à `design/mockups/composants.html`.
fn planche(env: &Env, theme: jaspe_theme::Theme) -> jaspe_testkit::Pnm {
    use common::Script::{Disable, Error, SelectAll, Tab};
    let cases: [(&str, Vec<common::Script>); 6] = [
        ("", vec![]),
        ("Factures 2026", vec![]),
        ("Factures 2026", vec![Tab]),
        ("Factures 2026", vec![SelectAll]),
        ("Factures/2026", vec![Error]),
        ("Factures 2026", vec![Disable]),
    ];
    let shots: Vec<Vec<common::Shot>> = cases
        .iter()
        .map(|(v, script)| {
            let build = |ui: &mut Ui<'_, 'static>, p| {
                TextField::add(ui, p, "Nom du dossier", "Par exemple : Factures 2026", v).unwrap()
            };
            vec![env.snap(theme, &build, script)]
        })
        .collect();
    common::snap_row(&shots, theme)
}

#[test]
#[cfg_attr(
    miri,
    ignore = "planches : rendu entier trop lent sous Miri, couvert par les autres tests"
)]
fn field_sheets_match_their_digest() {
    let env = Env::new();
    jaspe_testkit::assert_digest(
        "widgets_champs_galet_sombre",
        &planche(&env, jaspe_theme::Theme::Dark),
    );
    jaspe_testkit::assert_digest(
        "widgets_champs_galet_clair",
        &planche(&env, jaspe_theme::Theme::Light),
    );
}

/// I6 (preuve P3 de la relecture 2) : la fenêtre perd le focus pendant un
/// glisser ; le bouton est relâché ailleurs. Le survol qui suit ne
/// sélectionne rien (`PointerCancel` a clos le glisser), de même après la
/// désactivation du champ.
#[test]
fn hover_after_a_cancelled_press_does_not_drag() {
    let env = Env::new();
    let mut clip = MemoryClipboard::default();
    for cancel in [Input::Blur, Input::PointerLeave] {
        let (mut ui, f) = setup(&env, "abcdefghijklmnop");
        let r = ui.rect(f).unwrap();
        let start = Point::new(r.x0() + 14, center(r).y);
        send(&mut ui, &mut clip, Input::PointerMove(start));
        send(
            &mut ui,
            &mut clip,
            Input::PointerDown(start, Mouse::Primary),
        );
        let sel0 = ui.get::<TextField>(f).unwrap().selection();
        if cancel == Input::PointerLeave {
            // Désactivé puis réactivé pendant la pression.
            ui.set_disabled(f, true).unwrap();
            frame(&mut ui, 300, 60);
            ui.set_disabled(f, false).unwrap();
        } else {
            send(&mut ui, &mut clip, cancel);
        }
        assert_eq!(ui.captured(), None);
        let far = Point::new(r.x0() + 120, center(r).y);
        send(&mut ui, &mut clip, Input::PointerMove(far));
        let sel1 = ui.get::<TextField>(f).unwrap().selection();
        assert_eq!(sel1, sel0, "{cancel:?} : le survol a sélectionné");
    }
}

/// Presse-papiers d'essai au contenu virtuel de `len` octets (« a » répété) :
/// rien n'est alloué en proportion ; garde la plus grande borne demandée.
/// `hostile` : passe outre la borne (jusqu'à [`OVER`] octets de plus).
struct Huge {
    len: usize,
    asked: usize,
    hostile: bool,
}

/// Ce qu'un presse-papiers hostile rend au-delà de la borne : 64 Kio, et
/// 1 Kio sous Miri, où relire 64 Kio octet par octet prenait cent secondes.
const OVER: usize = if cfg!(miri) { 1_024 } else { 65_536 };

impl Clipboard for Huge {
    fn write(&mut self, _text: &[u8]) {}
    fn read(&mut self, out: &mut Vec<u8>, max: usize) -> Result<(), jaspe_ui::ClipboardError> {
        self.asked = self.asked.max(max);
        out.clear();
        let n = if self.hostile {
            self.len.min(max + OVER)
        } else {
            self.len.min(max)
        };
        out.resize(n, b'a');
        if n < self.len {
            Err(jaspe_ui::ClipboardError::TooLarge { len: self.len })
        } else {
            Ok(())
        }
    }
}

/// I5 (preuve P5 de la relecture 2) : un collage de 64 Mio n'est jamais
/// lu en entier ; le champ ne demande que sa borne, garde le début du
/// texte, et ne retient pas plus de mémoire que sa borne, même face à un
/// presse-papiers qui passe outre.
#[test]
fn huge_paste_reads_only_the_field_bound() {
    let env = Env::new();
    // Sous Miri, un champ borné à 64 octets : le collage de 64 Mio la
    // dépasse toujours, le presse-papiers hostile aussi (de 1 Kio).
    let bound = if cfg!(miri) { 64 } else { MAX_FIELD_BYTES };
    for hostile in [false, true] {
        let (mut ui, f) = setup(&env, "");
        if bound != MAX_FIELD_BYTES {
            ui.update::<TextField, _>(f, |t, _| {
                t.set_max(bound);
                (jaspe_ui::Reply::HANDLED, ())
            })
            .unwrap();
        }
        let mut clip = Huge {
            len: 64 << 20,
            asked: 0,
            hostile,
        };
        let mut work = ui.default_work();
        ui.dispatch(
            Input::KeyDown(Key::Char('v'), Mods::CTRL),
            &mut clip,
            &mut work,
        )
        .unwrap();
        assert_eq!(clip.asked, bound, "borne demandée");
        assert_eq!(value(&ui, f).len(), bound);
        let kept = ui.get::<TextField>(f).unwrap().retained();
        assert!(kept <= bound, "{hostile} : {kept}");
    }
    // Refusé : rien ne change.
    let (mut ui, f) = setup(&env, "abc");
    let mut work = ui.default_work();
    ui.dispatch(
        Input::KeyDown(Key::Char('v'), Mods::CTRL),
        &mut jaspe_ui::NoClipboard,
        &mut work,
    )
    .unwrap();
    assert_eq!(value(&ui, f), "abc");
}

/// M1 (preuve P4 de la relecture 2) : un champ d'une ligne ne garde aucun
/// séparateur qui ouvrirait une ligne (classe B d'UAX 9, U+2028) ni
/// contrôle C1 : au collage, ils deviennent une espace ; à la frappe, les
/// contrôles sont ignorés et U+2028, U+2029 deviennent une espace. La
/// suite du texte reste sur la ligne, visible.
#[test]
fn line_separators_become_spaces_in_a_single_line_field() {
    let env = Env::new();
    let seps = [
        "\u{2029}", "\u{85}", "\u{2028}", "\u{1c}", "\u{1e}", "\n", "\r", "\u{9b}",
    ];
    // Sous Miri, un séparateur de paragraphe et un contrôle C1.
    let n = if cfg!(miri) { 2 } else { seps.len() };
    for sep in seps.into_iter().take(n) {
        for paste in [false, true] {
            let (mut ui, f) = setup(&env, "");
            let mut clip = MemoryClipboard::default();
            let s = format!("abc{sep}visible?");
            if paste {
                clip.write(s.as_bytes());
                key(&mut ui, &mut clip, Key::Char('v'), Mods::CTRL);
            } else {
                typed(&mut ui, &mut clip, &s);
            }
            let control = sep.chars().all(char::is_control);
            let want = if control && !paste {
                "abcvisible?"
            } else {
                "abc visible?"
            };
            assert_eq!(value(&ui, f), want, "{sep:?}, collé : {paste}");
            frame(&mut ui, 300, 60);
            let t = ui.get::<TextField>(f).unwrap().text();
            let p = ui.texts().cached(t, None, 1).unwrap();
            assert_eq!(p.lines().len(), 1);
        }
    }
}

/// Un champ ordinaire ne laisse pas de copie de la saisie : quand le texte
/// grandit, l'ancien bloc est mis à zéro avant d'être libéré ; un retour
/// arrière ne laisse pas la fin effacée derrière la longueur.
#[test]
fn typing_leaves_no_copy_in_freed_blocks_or_beyond_the_length() {
    let env = Env::new();
    let (mut ui, f) = setup(&env, "");
    let mut clip = MemoryClipboard::default();
    jaspe_wipe::witness::reset();
    typed(
        &mut ui,
        &mut clip,
        "XYZ-debut-de-la-saisie-qui-grandit-jusqu'a-plusieurs-blocs",
    );
    assert!(
        jaspe_wipe::witness::count(b"XYZ-debut") >= 1,
        "un ancien bloc est mis à zéro quand le texte grandit"
    );
    let mut more = String::new();
    more.push_str("FIN-SECRETE");
    typed(&mut ui, &mut clip, &more);
    assert_eq!(
        ui.texts_mut().residue(b"FIN-SECRETE"),
        1,
        "le détecteur voit"
    );
    for _ in 0..more.len() {
        key(&mut ui, &mut clip, Key::Backspace, Mods::default());
    }
    assert_eq!(ui.texts_mut().residue(b"FIN-SECRETE"), 0, "fin effacée");
    assert_eq!(ui.texts_mut().residue(b"SECRETE"), 0);
    let _ = value(&ui, f);
}

/// Un texte collé depuis un presse-papiers marqué « du volume » garde la
/// marque dans le champ qui le reçoit : copié de nouveau depuis ce champ, il
/// reste marqué (et sera effacé au verrouillage). Un champ qui n'a rien reçu
/// du volume copie sans marque.
#[test]
fn a_paste_from_the_volume_keeps_its_mark_when_copied_again() {
    let env = Env::new();
    let (mut ui, f) = setup(&env, "");
    let mut clip = MemoryClipboard::default();
    clip.write_from_volume(b"nom-de-fichier.txt");
    key(&mut ui, &mut clip, Key::Char('v'), CTRL);
    assert_eq!(value(&ui, f), "nom-de-fichier.txt");
    key(&mut ui, &mut clip, Key::Char('a'), CTRL);
    key(&mut ui, &mut clip, Key::Char('c'), CTRL);
    clip.forget_volume();
    assert!(clip.text.is_empty(), "la copie du champ était marquée");
    // Vidé, le champ n'a plus rien du volume : une saisie ordinaire copiée
    // n'est pas marquée.
    key(&mut ui, &mut clip, Key::Char('a'), CTRL);
    key(&mut ui, &mut clip, Key::Backspace, Mods::NONE);
    typed(&mut ui, &mut clip, "ordinaire");
    key(&mut ui, &mut clip, Key::Char('a'), CTRL);
    key(&mut ui, &mut clip, Key::Char('c'), CTRL);
    clip.forget_volume();
    assert_eq!(clip.text, b"ordinaire");
}

/// Le tampon de collage ne garde pas la fin du texte collé derrière sa
/// longueur : `flatten` remplace chaque séparateur de trois octets par une
/// espace, ce qui raccourcit le tampon sans rien mettre à zéro.
#[test]
fn the_paste_buffer_keeps_no_tail_of_what_was_pasted() {
    let env = Env::new();
    let (mut ui, f) = setup(&env, "");
    let mut clip = MemoryClipboard::default();
    clip.write("ABC\u{2028}DEF\u{2028}GHIJKLMNOPQ".as_bytes());
    key(&mut ui, &mut clip, Key::Char('v'), CTRL);
    assert_eq!(value(&ui, f), "ABC DEF GHIJKLMNOPQ");
    assert!(
        !field(&ui, f).paste_residue(b"NOPQ"),
        "rien du texte collé derrière la longueur du tampon"
    );
}
