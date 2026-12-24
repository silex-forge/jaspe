//! Sélecteur d'applications (Alt-Tab) : bandeau et mesures de la maquette,
//! ordre d'usage récent, clavier, pointeur, rangée trop longue, états vides,
//! bornes (nom et titre hostiles, trop de fenêtres), aperçus rognés, nom
//! accessible, contrastes, effets seulement déclarés, rendu incrémental,
//! planches.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]

mod common;

use common::{Env, center, frame, send};
use jaspe_geom::{Point, Rect, Size};
use jaspe_icons::{IconId, IconSize, Planes, draw_planes, logo_planes};
use jaspe_raster::{Canvas, Color};
use jaspe_testkit::{Rng, assert_digest};
use jaspe_theme::AppPalette;
use jaspe_theme::{EffectPrefs, Effects, Scheme, Theme, Token, app_palette};
use jaspe_ui::display::{ImageId, MAX_ITEMS, Pose, Transition};
use jaspe_ui::{
    Action, ActionKind, Axis, Button as Mouse, Dir, Input, Item, Key, Material, Mods, Reply, Ui,
    WidgetId,
};
use jaspe_widgets::{
    CASE_HEIGHT, CASE_WIDTH, MAX_CASES, MAX_NAME_BYTES, MAX_TITLE_BYTES, MAX_WINDOWS, PREVIEW,
    Switcher, SwitcherTexts, WindowList,
};

/// Une fenêtre : nom, titre, logo, aperçu.
type Win = (String, String, Option<IconId>, Option<ImageId>);

#[derive(Clone)]
struct Wins(Vec<Win>);

impl WindowList for Wins {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn name(&self, index: usize) -> &str {
        self.0.get(index).map_or("", |w| w.0.as_str())
    }
    fn title(&self, index: usize) -> &str {
        self.0.get(index).map_or("", |w| w.1.as_str())
    }
    fn icon(&self, index: usize) -> Option<IconId> {
        self.0.get(index).and_then(|w| w.2)
    }
    fn preview(&self, index: usize) -> Option<ImageId> {
        self.0.get(index).and_then(|w| w.3)
    }
}

const LOGOS: [&str; 5] = ["ardoise", "galet", "geode", "cornaline", "pyrite"];
/// Aperçu d'une fenêtre claire, d'un terminal sombre.
const PAPER: ImageId = ImageId(1);
const TERMINAL: ImageId = ImageId(2);
/// Aperçus d'essai : l'un remplit sa zone, l'autre déborde de 50 px.
const EXACT: ImageId = ImageId(98);
const GREEDY: ImageId = ImageId(99);

/// Les cinq fenêtres de la maquette, de la plus récente à la plus ancienne.
fn desk() -> Wins {
    let w = |name: &str, title: &str, logo: &str, preview: Option<ImageId>| {
        (
            name.to_owned(),
            title.to_owned(),
            Some(IconId::of(logo)),
            preview,
        )
    };
    Wins(vec![
        w("Fichiers", "Fichiers — Documents", "ardoise", Some(PAPER)),
        w(
            "Terminal",
            "Terminal — dev@silex : ~/src/jaspe",
            "galet",
            Some(TERMINAL),
        ),
        w(
            "Applications",
            "Applications — Mises à jour",
            "geode",
            Some(PAPER),
        ),
        w("Réglages", "Réglages — Accessibilité", "cornaline", None),
        w(
            "Éditeur de texte au nom très long",
            "Éditeur — charte.md",
            "pyrite",
            Some(PAPER),
        ),
    ])
}

fn many(n: usize) -> Wins {
    Wins(
        (0..n)
            .map(|i| {
                (
                    format!("Fenêtre {i}"),
                    format!("Fenêtre {i} — document"),
                    None,
                    None,
                )
            })
            .collect(),
    )
}

/// Un logo pré-rendu : pierre, côté, poids par plan, couleurs.
type Logo = (IconId, u32, Planes, Vec<Color>);

/// Logos pré-rendus à 32 et 64 px, comme à l'installation.
fn logos() -> &'static [Logo] {
    static RENDERED: std::sync::OnceLock<Vec<Logo>> = std::sync::OnceLock::new();
    RENDERED.get_or_init(|| {
        let mut out = Vec::new();
        for name in LOGOS {
            let path = format!(
                "{}/../../design/logo/{name}.svg",
                env!("CARGO_MANIFEST_DIR")
            );
            let icon = jaspe_svg_subset::parse_literal(&std::fs::read(path).unwrap()).unwrap();
            for side in [32, 64] {
                let planes = logo_planes(&icon, side, false).unwrap();
                let colors = icon
                    .colors
                    .iter()
                    .map(|rgb| Color::from_argb(0xff00_0000 | rgb))
                    .collect();
                out.push((IconId::of(name), side, planes, colors));
            }
        }
        out
    })
}

fn draw_logo(
    canvas: &mut Canvas<'_>,
    icon: IconId,
    size: IconSize,
    origin: Point,
    _line: Option<Color>,
    _palette: &AppPalette,
) {
    if let Some((_, _, planes, colors)) = logos().iter().find(|l| l.0 == icon && l.1 == size.px()) {
        draw_planes(canvas, origin, size.px(), &planes.data, colors);
    }
}

/// Crochet de l'appelant : l'image fixe d'une fenêtre (ici, un fond, une
/// barre de titre et trois lignes), qu'il garde et dessine lui-même.
fn draw_preview(canvas: &mut Canvas<'_>, image: ImageId, rect: Rect) {
    let c = Color::from_argb;
    let (ground, bar, line) = match image {
        PAPER => (c(0xffe9_e4dc), c(0xffc9_c2b8), c(0xffb0_a89d)),
        TERMINAL => (c(0xff1b_1a19), c(0xff2e_2c2a), c(0xff5e_8f96)),
        EXACT => {
            canvas.fill_rect(rect, c(0xff80_4020));
            return;
        }
        GREEDY => {
            canvas.fill_rect(rect.inset(-50), c(0xff80_4020));
            return;
        }
        _ => return,
    };
    canvas.fill_rect(rect, ground);
    canvas.fill_rect(
        Rect::from_ltrb(rect.x0(), rect.y0(), rect.x1(), rect.y0() + 10),
        bar,
    );
    for k in 0..3 {
        let y = rect.y0() + 22 + k * 12;
        canvas.fill_rect(
            Rect::from_ltrb(rect.x0() + 8, y, rect.x1() - 40 - k * 24, y + 4),
            line,
        );
    }
}

const W: u32 = 1240;
const H: u32 = 736;
/// Bandeau des cinq fenêtres : 5 × 176 + 2 × 16 sur 16 + 160 + 8 + 24 + 12.
const BAND: (i32, i32) = (912, 220);

fn setup(env: &Env, wins: Wins, w: u32, h: u32) -> (Ui<'_, 'static>, WidgetId) {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let s = Switcher::add(&mut ui, root, Box::new(wins), &SwitcherTexts::FR).unwrap();
    ui.set_icon_draw(draw_logo);
    ui.set_image_draw(draw_preview);
    let mut work = ui.default_work();
    frame(&mut ui, w, h);
    ui.set_focus(Some(s), true, &mut work).unwrap();
    frame(&mut ui, w, h);
    (ui, s)
}

fn switcher<'u>(ui: &'u Ui<'_, '_>, s: WidgetId) -> &'u Switcher {
    ui.get::<Switcher>(s).unwrap()
}

fn chosen(ui: &Ui<'_, '_>, s: WidgetId) -> Option<usize> {
    switcher(ui, s).chosen()
}

fn items(ui: &Ui<'_, '_>, s: WidgetId) -> Vec<Item> {
    ui.display_list(s).unwrap().items().to_vec()
}

fn key(ui: &mut Ui<'_, '_>, k: Key) {
    send(ui, Input::KeyDown(k, Mods::NONE));
}

fn key_with(ui: &mut Ui<'_, '_>, k: Key, mods: Mods) {
    send(ui, Input::KeyDown(k, mods));
}

fn click(ui: &mut Ui<'_, '_>, at: Point) {
    send(ui, Input::PointerDown(at, Mouse::Primary));
    send(ui, Input::PointerUp(at, Mouse::Primary));
}

fn actions(ui: &mut Ui<'_, '_>) -> Vec<ActionKind> {
    ui.drain_actions().map(|a: Action| a.kind).collect()
}

fn drawn(ui: &Ui<'_, '_>, s: WidgetId) -> Vec<String> {
    items(ui, s)
        .iter()
        .filter_map(|i| match i {
            Item::Text { text, .. } => {
                Some(String::from_utf8_lossy(ui.texts().get(*text).unwrap()).into_owned())
            }
            _ => None,
        })
        .collect()
}

/// Puits des aperçus, dans l'ordre du dessin.
fn wells(ui: &Ui<'_, '_>, s: WidgetId) -> Vec<Rect> {
    items(ui, s)
        .iter()
        .filter_map(|i| match *i {
            Item::Rect {
                rect,
                color: Token::Champ,
            } if rect.width() == PREVIEW.0.unsigned_abs() => Some(rect),
            _ => None,
        })
        .collect()
}

fn case_of(well: Rect) -> Rect {
    Rect::from_origin_size(
        Point::new(well.x0() - 8, well.y0() - 8),
        Size::new(CASE_WIDTH as u32, CASE_HEIGHT as u32),
    )
}

fn band(ui: &Ui<'_, '_>, s: WidgetId) -> Rect {
    items(ui, s)
        .iter()
        .find_map(|i| match *i {
            Item::Pan {
                rect,
                color: Token::Eleve,
                pan: 4,
            } => Some(rect),
            _ => None,
        })
        .unwrap()
}

fn tree(ui: &Ui<'_, '_>) -> String {
    let mut s = String::new();
    ui.write_tree(&mut s).unwrap();
    s
}

const ALT: Mods = Mods {
    alt: true,
    ..Mods::NONE
};
const ALT_SHIFT: Mods = Mods {
    alt: true,
    shift: true,
    ..Mods::NONE
};

#[test]
#[cfg_attr(
    miri,
    ignore = "103 s sous Miri, trop près du plafond ; sur l'hôte ; sous Miri, enter_validates_and_escape_cancels et a_click_validates_a_case_and_dismisses_outside_the_band"
)]
fn the_band_follows_the_mockup_measures() {
    let env = Env::new();
    let (ui, s) = setup(&env, desk(), W, H);
    let list = items(&ui, s);
    let b = band(&ui, s);
    assert_eq!(
        (b.width() as i32, b.height() as i32),
        BAND,
        "cinq cases de 176 × 160, marges de 16, titre de 24, pied de 12"
    );
    // Centré dans l'écran.
    assert_eq!(b.x0(), (W as i32 - BAND.0) / 2);
    assert_eq!(b.y0(), (H as i32 - BAND.1) / 2);
    // Strate de 2 px sous le bandeau, filet de 1 px autour.
    assert!(list.iter().any(|i| matches!(
        *i,
        Item::Strate { rect, pan: 4, offset: 2 } if rect == b
    )));
    assert!(list.iter().any(|i| matches!(
        *i,
        Item::PanRing { rect, width: 1, color: Token::BordureForte, .. } if rect == b
    )));
    // Cinq aperçus de 160 × 100, à 16 + 8 px du bord, au pas de 176.
    let w = wells(&ui, s);
    assert_eq!(w.len(), 5);
    for (k, well) in w.iter().enumerate() {
        assert_eq!((well.width(), well.height()), (160, 100));
        assert_eq!(well.x0(), b.x0() + 24 + 176 * k as i32);
        assert_eq!(well.y0(), b.y0() + 24);
    }
    // À l'ouverture, le curseur est sur la fenêtre d'avant : fond de
    // sélection et anneau de focus de 2 px sur sa case, et sur elle seule.
    assert_eq!(chosen(&ui, s), Some(1));
    let rings: Vec<Rect> = list
        .iter()
        .filter_map(|i| match *i {
            Item::PanRing {
                rect,
                width: 2,
                color: Token::Focus,
                ..
            } => Some(rect),
            _ => None,
        })
        .collect();
    assert_eq!(rings, [case_of(w[1])]);
    assert!(list.iter().any(|i| matches!(
        *i,
        Item::Pan { rect, color: Token::Selection, .. } if rect == case_of(w[1])
    )));
    // Quatre aperçus en image, leur icône en pastille de 32 px ; la
    // fenêtre sans aperçu montre son icône de 64 px au centre du puits.
    let images: Vec<(Rect, ImageId)> = list
        .iter()
        .filter_map(|i| match *i {
            Item::Image { rect, image } => Some((rect, image)),
            _ => None,
        })
        .collect();
    assert_eq!(
        images,
        [
            (w[0], PAPER),
            (w[1], TERMINAL),
            (w[2], PAPER),
            (w[4], PAPER)
        ]
    );
    let icons: Vec<(Point, IconSize)> = list
        .iter()
        .filter_map(|i| match *i {
            Item::Icon { origin, size, .. } => Some((origin, size)),
            _ => None,
        })
        .collect();
    assert_eq!(icons.len(), 5);
    assert_eq!(
        icons[0],
        (Point::new(w[0].x0() + 4, w[0].y1() - 36), IconSize::S32)
    );
    assert_eq!(
        icons[3],
        (Point::new(w[3].x0() + 48, w[3].y0() + 18), IconSize::S64)
    );
    // Les noms dans l'ordre, puis le titre de la fenêtre choisie.
    assert_eq!(
        drawn(&ui, s),
        [
            "Fichiers",
            "Terminal",
            "Applications",
            "Réglages",
            "Éditeur de texte au nom très long",
            "Terminal — dev@silex : ~/src/jaspe"
        ]
    );
    // Un nom trop long est élidé dans sa case, jamais sur la voisine.
    let long = list
        .iter()
        .filter_map(|i| match *i {
            Item::Text { origin, width, .. } => Some((origin, width)),
            _ => None,
        })
        .nth(4)
        .unwrap();
    assert!(long.0.x >= w[4].x0() && long.1.unwrap().ceil() <= 160);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "118 s sous Miri ; sur l'hôte ; sous Miri, enter_validates_and_escape_cancels et a_click_validates_a_case_and_dismisses_outside_the_band"
)]
fn the_band_mirrors_in_right_to_left() {
    let env = Env::new();
    let (mut ui, s) = setup(&env, desk(), W, H);
    let ltr = wells(&ui, s);
    ui.set_direction(Dir::Rtl);
    frame(&mut ui, W, H);
    let rtl = wells(&ui, s);
    let mirrored: Vec<Rect> = ltr.iter().rev().copied().collect();
    assert_eq!(rtl, mirrored, "la première fenêtre est à droite");
    // Les flèches suivent le sens de lecture.
    key(&mut ui, Key::Left);
    assert_eq!(chosen(&ui, s), Some(2));
    key(&mut ui, Key::Right);
    assert_eq!(chosen(&ui, s), Some(1));
    // La pastille passe au coin du début : à droite.
    frame(&mut ui, W, H);
    let badge = items(&ui, s)
        .iter()
        .find_map(|i| match *i {
            Item::Icon {
                origin,
                size: IconSize::S32,
                ..
            } => Some(origin),
            _ => None,
        })
        .unwrap();
    assert_eq!(badge.x, rtl[0].x1() - 36);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "126 s sous Miri ; sur l'hôte ; sous Miri, enter_validates_and_escape_cancels et a_click_validates_a_case_and_dismisses_outside_the_band"
)]
fn tab_cycles_in_recent_order_and_wraps() {
    let env = Env::new();
    let (mut ui, s) = setup(&env, desk(), W, H);
    assert_eq!(chosen(&ui, s), Some(1), "la fenêtre d'avant");
    // Alt tenu, Tab avance ; au bout, retour à la première.
    for expected in [2, 3, 4, 0, 1] {
        key_with(&mut ui, Key::Tab, ALT);
        assert_eq!(chosen(&ui, s), Some(expected));
    }
    // Maj+Tab recule, en boucle aussi.
    for expected in [0, 4, 3] {
        key_with(&mut ui, Key::Tab, ALT_SHIFT);
        assert_eq!(chosen(&ui, s), Some(expected));
    }
    // Sans Alt (le compositeur peut livrer Tab seul) : pareil.
    key(&mut ui, Key::Tab);
    assert_eq!(chosen(&ui, s), Some(4));
    // Flèches, Début, Fin.
    key(&mut ui, Key::Right);
    assert_eq!(chosen(&ui, s), Some(0), "la flèche boucle comme Tab");
    key(&mut ui, Key::Left);
    assert_eq!(chosen(&ui, s), Some(4));
    key(&mut ui, Key::Home);
    assert_eq!(chosen(&ui, s), Some(0));
    key(&mut ui, Key::End);
    assert_eq!(chosen(&ui, s), Some(4));
    // Ctrl et Super appartiennent à d'autres raccourcis.
    for mods in [
        Mods {
            ctrl: true,
            ..Mods::NONE
        },
        Mods {
            logo: true,
            ..Mods::NONE
        },
    ] {
        key_with(&mut ui, Key::Tab, mods);
        assert_eq!(chosen(&ui, s), Some(4));
    }
    // Le focus ne sort pas du sélecteur : Tab est à lui.
    assert_eq!(ui.focused(), Some(s));
    // Le compositeur, qui seul voit Alt-Tab, pilote aussi par l'API.
    ui.update::<Switcher, _>(s, |x, _| {
        x.next();
        (Reply::REPAINT, ())
    })
    .unwrap();
    assert_eq!(chosen(&ui, s), Some(0));
    ui.update::<Switcher, _>(s, |x, _| {
        x.previous();
        (Reply::REPAINT, ())
    })
    .unwrap();
    assert_eq!(chosen(&ui, s), Some(4));
    // Le titre suit le curseur.
    frame(&mut ui, W, H);
    assert_eq!(drawn(&ui, s).last().unwrap(), "Éditeur — charte.md");
    assert!(actions(&mut ui).is_empty(), "se déplacer ne valide rien");
}

#[test]
fn enter_validates_and_escape_cancels() {
    let env = Env::new();
    let (mut ui, s) = setup(&env, desk(), W, H);
    key(&mut ui, Key::Tab);
    key(&mut ui, Key::Enter);
    assert_eq!(actions(&mut ui), [ActionKind::Selected(2)]);
    key_with(&mut ui, Key::Escape, ALT);
    assert_eq!(actions(&mut ui), [ActionKind::Dismissed]);
    // Annuler ne déplace pas le curseur : l'appelant ferme, rien d'autre.
    assert_eq!(chosen(&ui, s), Some(2));
}

#[test]
fn a_click_validates_a_case_and_dismisses_outside_the_band() {
    let env = Env::new();
    let (mut ui, s) = setup(&env, desk(), W, H);
    let w = wells(&ui, s);
    click(&mut ui, center(w[3]));
    assert_eq!(actions(&mut ui), [ActionKind::Selected(3)]);
    assert_eq!(chosen(&ui, s), Some(3));
    // Dans le bandeau mais hors d'une case (le titre) : rien.
    let b = band(&ui, s);
    click(&mut ui, Point::new(b.x0() + 20, b.y1() - 14));
    assert!(actions(&mut ui).is_empty());
    // Hors du bandeau : annuler.
    click(&mut ui, Point::new(b.x0() - 30, b.y0() - 30));
    assert_eq!(actions(&mut ui), [ActionKind::Dismissed]);
    // Pressé sur une case, relâché ailleurs : rien n'est validé.
    send(&mut ui, Input::PointerDown(center(w[0]), Mouse::Primary));
    send(&mut ui, Input::PointerUp(center(w[2]), Mouse::Primary));
    assert!(actions(&mut ui).is_empty());
    assert_eq!(chosen(&ui, s), Some(0), "le curseur a suivi l'appui");
}

#[test]
#[cfg_attr(
    miri,
    ignore = "non mesuré sous Miri (mesure interrompue pour laisser la porte seule), plus lourd que les tests voisins à plus de 100 s ; sur l'hôte ; sous Miri, enter_validates_and_escape_cancels et a_click_validates_a_case_and_dismisses_outside_the_band"
)]
fn a_long_row_follows_the_cursor_and_says_what_remains() {
    let env = Env::new();
    let (mut ui, s) = setup(&env, many(12), W, H);
    // 1 240 px : six cases et « 6 autres ».
    assert_eq!(wells(&ui, s).len(), 6);
    // Sans icône, chaque case montre l'initiale : on ne garde que les noms.
    let drawn = |ui: &Ui<'_, '_>, s| -> Vec<String> {
        drawn(ui, s).into_iter().filter(|t| t != "F").collect()
    };
    let texts = drawn(&ui, s);
    assert_eq!(texts[0], "Fenêtre 0");
    assert_eq!(texts[5], "Fenêtre 5");
    assert_eq!(texts[6], "6 autres");
    assert_eq!(texts[7], "Fenêtre 1 — document");
    let b = band(&ui, s);
    assert_eq!(b.width() as i32, 6 * 176 + 80 + 32);
    assert!(b.x0() >= 24 && b.x1() <= W as i32 - 24);
    // Le curseur avance : la rangée le garde en vue.
    for _ in 0..5 {
        key(&mut ui, Key::Tab);
    }
    frame(&mut ui, W, H);
    assert_eq!(drawn(&ui, s)[0], "Fenêtre 1");
    assert_eq!(drawn(&ui, s)[5], "Fenêtre 6");
    key(&mut ui, Key::End);
    frame(&mut ui, W, H);
    assert_eq!(drawn(&ui, s)[0], "Fenêtre 6");
    assert_eq!(drawn(&ui, s)[5], "Fenêtre 11");
    // Un clic vise la fenêtre montrée, pas la case.
    let w = wells(&ui, s);
    click(&mut ui, center(w[2]));
    assert_eq!(actions(&mut ui), [ActionKind::Selected(8)]);
    // Retour au début : la rangée revient avec le curseur.
    key(&mut ui, Key::Home);
    frame(&mut ui, W, H);
    assert_eq!(drawn(&ui, s)[0], "Fenêtre 0");
    key(&mut ui, Key::End);
    frame(&mut ui, W, H);
    // Écran étroit : une case, même trop large pour lui (elle est rognée) ;
    // jamais de débordement de la liste.
    for (width, cases) in [(420, 1), (200, 1)] {
        frame(&mut ui, width, 300);
        assert_eq!(wells(&ui, s).len(), cases, "{width} px");
        assert_eq!(ui.display_list(s).unwrap().dropped(), 0);
        key(&mut ui, Key::Tab);
        frame(&mut ui, width, 300);
        assert!(drawn(&ui, s).last().unwrap().ends_with("— document"));
    }
    // Jamais plus de MAX_CASES cases, si large que soit l'écran.
    let (ui, s) = setup(&env, many(40), 4000, 400);
    assert_eq!(wells(&ui, s).len(), MAX_CASES);
    assert!(items(&ui, s).len() < MAX_ITEMS);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "106 s sous Miri (trois interfaces) ; sur l'hôte ; sous Miri, enter_validates_and_escape_cancels et a_click_validates_a_case_and_dismisses_outside_the_band"
)]
fn no_window_and_a_single_window_are_said_plainly() {
    let env = Env::new();
    let (mut ui, s) = setup(&env, Wins(Vec::new()), W, H);
    assert_eq!(chosen(&ui, s), None);
    assert_eq!(drawn(&ui, s), ["Aucune fenêtre ouverte"]);
    assert!(wells(&ui, s).is_empty());
    // Le bandeau se réduit à sa phrase, centré.
    let b = band(&ui, s);
    assert_eq!((b.width(), b.height()), (352, 52));
    assert_eq!(b.x0(), (W as i32 - 352) / 2);
    for k in [Key::Tab, Key::Enter, Key::Left, Key::End] {
        key(&mut ui, k);
    }
    assert!(actions(&mut ui).is_empty(), "rien à valider");
    key(&mut ui, Key::Escape);
    assert_eq!(actions(&mut ui), [ActionKind::Dismissed]);
    assert!(tree(&ui).contains("list \"Fenêtres\""), "{}", tree(&ui));
    // Une seule fenêtre : elle est choisie, Tab y reste.
    let (mut ui, s) = setup(&env, Wins(desk().0[..1].to_vec()), W, H);
    assert_eq!(chosen(&ui, s), Some(0));
    key(&mut ui, Key::Tab);
    assert_eq!(chosen(&ui, s), Some(0));
    key(&mut ui, Key::Enter);
    assert_eq!(actions(&mut ui), [ActionKind::Selected(0)]);
    // Une fenêtre sans titre montre son nom ; sans icône, son initiale.
    let (ui, s) = setup(
        &env,
        Wins(vec![("écrin".to_owned(), String::new(), None, None)]),
        W,
        H,
    );
    assert_eq!(drawn(&ui, s), ["É", "écrin", "écrin"]);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "118 s sous Miri ; sur l'hôte ; sous Miri, enter_validates_and_escape_cancels et a_click_validates_a_case_and_dismisses_outside_the_band"
)]
fn a_new_list_starts_again_from_the_previous_window() {
    let env = Env::new();
    let (mut ui, s) = setup(&env, desk(), W, H);
    key(&mut ui, Key::End);
    ui.update::<Switcher, _>(s, |x, _| {
        x.set_model(Box::new(many(3)));
        (Reply::REPAINT, ())
    })
    .unwrap();
    frame(&mut ui, W, H);
    assert_eq!(chosen(&ui, s), Some(1));
    assert_eq!(
        drawn(&ui, s),
        [
            "F",
            "Fenêtre 0",
            "F",
            "Fenêtre 1",
            "F",
            "Fenêtre 2",
            "Fenêtre 1 — document"
        ]
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "non mesuré sous Miri (mesure interrompue), tests voisins à plus de 100 s ; sur l'hôte ; sous Miri, enter_validates_and_escape_cancels et a_click_validates_a_case_and_dismisses_outside_the_band"
)]
fn the_accessible_name_is_the_chosen_window_title() {
    let env = Env::new();
    let (mut ui, _) = setup(&env, desk(), W, H);
    assert!(
        tree(&ui)
            .contains("ui-tree:   list \"Terminal — dev@silex : ~/src/jaspe\" enabled focused"),
        "{}",
        tree(&ui)
    );
    key(&mut ui, Key::Tab);
    frame(&mut ui, W, H);
    assert!(tree(&ui).contains("list \"Applications — Mises à jour\""));
}

#[test]
fn switcher_contrasts_hold_in_every_palette() {
    fn lin(c: u32) -> f64 {
        let v = f64::from(c) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }
    fn lum(argb: u32) -> f64 {
        0.2126 * lin((argb >> 16) & 0xff)
            + 0.7152 * lin((argb >> 8) & 0xff)
            + 0.0722 * lin(argb & 0xff)
    }
    fn contrast(a: u32, b: u32) -> f64 {
        let (hi, lo) = if lum(a) > lum(b) {
            (lum(a), lum(b))
        } else {
            (lum(b), lum(a))
        };
        (hi + 0.05) / (lo + 0.05)
    }
    // Ce que le sélecteur pose : noms sur le bandeau et sur la case
    // choisie, titre sur le bandeau, « 3 autres » sur le bandeau, initiale
    // sur le puits, anneau de focus sur la sélection et à côté du bandeau,
    // filet du bandeau.
    let pairs = [
        (Token::Texte, Token::Eleve, 4.5),
        (Token::Texte, Token::Selection, 4.5),
        (Token::TexteDoux, Token::Eleve, 4.5),
        (Token::TexteDoux, Token::Champ, 4.5),
        (Token::Focus, Token::Selection, 3.0),
        (Token::Focus, Token::Eleve, 3.0),
        (Token::BordureForte, Token::Eleve, 3.0),
    ];
    let mut failures = Vec::new();
    for scheme in Scheme::ALL {
        for theme in Theme::ALL {
            let p = app_palette(scheme, theme);
            for (fg, bg, min) in pairs {
                let c = contrast(p.get(fg).argb(), p.get(bg).argb());
                if c < min {
                    failures.push(format!(
                        "{scheme:?} {theme:?} : {fg:?} sur {bg:?} = {c:.2}:1"
                    ));
                }
            }
            // Le puits se détache de la case choisie ; du bandeau, par son
            // filet (en clair, `champ` et `eleve` sont le même blanc).
            assert_ne!(p.get(Token::Bordure), p.get(Token::Eleve));
            assert_ne!(p.get(Token::Champ), p.get(Token::Selection));
            assert_ne!(p.get(Token::Selection), p.get(Token::Eleve));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[cfg_attr(
    miri,
    ignore = "noms et titres de 1 Mio, écrans entiers : le test jumeau du lanceur prend 580 s sous Miri ; sur l'hôte ; sous Miri, enter_validates_and_escape_cancels et a_click_validates_a_case_and_dismisses_outside_the_band"
)]
fn hostile_megabyte_names_and_titles_cost_a_fixed_budget() {
    let env = Env::new();
    let name = "é".repeat(MAX_NAME_BYTES / 2);
    let title = "à".repeat(MAX_TITLE_BYTES / 2);
    let tail = "x".repeat(1 << 20);
    let run = |name: &str, title: &str| {
        let wins = Wins(vec![(name.to_owned(), title.to_owned(), None, None); 6]);
        let mut ui = env.ui(Axis::Vertical);
        let root = ui.root();
        let s = Switcher::add(&mut ui, root, Box::new(wins), &SwitcherTexts::FR).unwrap();
        let mut work = ui.default_work();
        ui.frame(Size::new(W, H), &mut work).unwrap();
        let bytes: Vec<usize> = items(&ui, s)
            .iter()
            .filter_map(|i| match i {
                Item::Text { text, .. } => ui.texts().get(*text).map(<[u8]>::len),
                _ => None,
            })
            .collect();
        (work.spent(), bytes, items(&ui, s).len())
    };
    let hostile = run(&format!("{name}{tail}"), &format!("{title}{tail}"));
    assert_eq!(hostile.1.iter().max(), Some(&MAX_TITLE_BYTES));
    assert_eq!(hostile.1[1], MAX_NAME_BYTES, "le nom gardé est borné");
    assert_eq!(
        hostile,
        run(&name, &title),
        "même coût que les textes courts"
    );
    // Les chaînes du sélecteur sont bornées aussi.
    let texts = SwitcherTexts {
        empty: &tail,
        ..SwitcherTexts::FR
    };
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let s = Switcher::add(&mut ui, root, Box::new(Wins(Vec::new())), &texts).unwrap();
    frame(&mut ui, W, H);
    assert!(drawn(&ui, s)[0].len() <= 256);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "non mesuré sous Miri (mesure interrompue), 564 fenêtres ; sur l'hôte ; sous Miri, enter_validates_and_escape_cancels et a_click_validates_a_case_and_dismisses_outside_the_band"
)]
fn windows_beyond_the_cap_are_not_taken() {
    let env = Env::new();
    let (mut ui, s) = setup(&env, many(MAX_WINDOWS + 500), W, H);
    assert_eq!(switcher(&ui, s).len(), MAX_WINDOWS);
    key(&mut ui, Key::End);
    assert_eq!(chosen(&ui, s), Some(MAX_WINDOWS - 1));
    key(&mut ui, Key::Tab);
    assert_eq!(
        chosen(&ui, s),
        Some(0),
        "la boucle ignore les fenêtres en trop"
    );
    frame(&mut ui, W, H);
    assert_eq!(ui.display_list(s).unwrap().dropped(), 0);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "non mesuré sous Miri (mesure interrompue), cinq rendus entiers ; sur l'hôte ; sous Miri, enter_validates_and_escape_cancels et a_click_validates_a_case_and_dismisses_outside_the_band"
)]
fn a_preview_cannot_draw_outside_its_well() {
    let env = Env::new();
    let (w, h) = if cfg!(miri) { (260, 260) } else { (W, H) };
    let shot = |image: Option<ImageId>| {
        let wins = Wins(vec![("Essai".to_owned(), String::new(), None, image)]);
        let (ui, _) = setup(&env, wins, w, h);
        let mut rd = env.renderer(w, h, Theme::Dark);
        rd.draw_all(&ui);
        rd
    };
    let exact = shot(Some(EXACT));
    let greedy = shot(Some(GREEDY));
    assert!(
        exact.screen.data() == greedy.screen.data(),
        "une image qui déborde est rognée à sa zone"
    );
    // L'image est bien dessinée (le puits change), par le crochet seul.
    let none = shot(None);
    assert!(exact.screen.data() != none.screen.data());
    let wins = Wins(vec![("Essai".to_owned(), String::new(), None, Some(EXACT))]);
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    Switcher::add(&mut ui, root, Box::new(wins), &SwitcherTexts::FR).unwrap();
    frame(&mut ui, w, h);
    let mut bare = env.renderer(w, h, Theme::Dark);
    bare.draw_all(&ui);
    let wins = Wins(vec![(
        "Essai".to_owned(),
        String::new(),
        None,
        Some(GREEDY),
    )]);
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    Switcher::add(&mut ui, root, Box::new(wins), &SwitcherTexts::FR).unwrap();
    frame(&mut ui, w, h);
    let mut other = env.renderer(w, h, Theme::Dark);
    other.draw_all(&ui);
    assert!(
        bare.screen.data() == other.screen.data(),
        "sans crochet, une image ne dessine rien"
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "non mesuré sous Miri (mesure interrompue), deux rendus entiers ; sur l'hôte ; sous Miri, enter_validates_and_escape_cancels et a_click_validates_a_case_and_dismisses_outside_the_band"
)]
fn effects_are_declared_and_never_change_a_pixel() {
    let env = Env::new();
    let (w, h) = if cfg!(miri) { (260, 260) } else { (W, H) };
    let wins = if cfg!(miri) {
        Wins(desk().0[..1].to_vec())
    } else {
        desk()
    };
    let (mut ui, s) = setup(&env, wins, w, h);
    assert_eq!(
        switcher(&ui, s).appear(),
        Transition::NONE,
        "sans effets posés"
    );
    assert_eq!(switcher(&ui, s).glide(), 0);
    let mut plain = env.renderer(w, h, Theme::Dark);
    plain.draw_all(&ui);
    let before = items(&ui, s);
    let set = |ui: &mut Ui<'_, '_>, prefs: Option<EffectPrefs>| {
        ui.update::<Switcher, _>(s, |x, _| {
            x.set_effects(prefs.map(|p| Effects::derive(Theme::Dark, p)));
            (Reply::REPAINT, ())
        })
        .unwrap();
    };
    set(&mut ui, Some(EffectPrefs::default()));
    frame(&mut ui, w, h);
    let a = switcher(&ui, s).appear();
    assert!(a.duration_ms > 0 && a.duration_ms <= 250, "sobre et rapide");
    assert_eq!(a.stagger_ms, 0, "le bandeau se pose d'un bloc");
    assert!(a.from.opacity == 0 && a.from.scale < 1000 && a.from.scale >= 900);
    assert_eq!((a.from.tilt, a.from.depth), (0, 0));
    assert_eq!(a.to, Pose::REST);
    assert_eq!(a.backdrop, Some(Material::Frost));
    assert!(switcher(&ui, s).glide() > 0 && switcher(&ui, s).glide() <= 250);
    let with = items(&ui, s);
    assert_eq!(with.len(), before.len() + 1);
    let b = band(&ui, s);
    assert!(
        matches!(
            with[0],
            Item::Effect {
                rect,
                opacity: 255,
                elevation,
                material: Some(Material::Frost),
            } if rect == b && elevation > 0
        ),
        "{:?}",
        with[0]
    );
    assert_eq!(with[1..], before[..]);
    let mut fx = env.renderer(w, h, Theme::Dark);
    fx.draw_all(&ui);
    assert!(
        fx.screen.data() == plain.screen.data(),
        "le rendu sur processeur ignore l'effet"
    );
    // « Réduire les animations » : plus de transition ni de glissement.
    set(
        &mut ui,
        Some(EffectPrefs {
            reduce_motion: true,
            ..EffectPrefs::default()
        }),
    );
    frame(&mut ui, w, h);
    let a = switcher(&ui, s).appear();
    assert_eq!((a.duration_ms, a.from), (0, Pose::REST));
    assert_eq!(a.backdrop, Some(Material::Frost));
    assert_eq!(switcher(&ui, s).glide(), 0);
    // « Réduire la transparence » : plus de matériau, la liste d'avant.
    set(
        &mut ui,
        Some(EffectPrefs {
            reduce_transparency: true,
            ..EffectPrefs::default()
        }),
    );
    frame(&mut ui, w, h);
    assert_eq!(items(&ui, s), before);
    let a = switcher(&ui, s).appear();
    assert!(a.backdrop.is_none() && a.duration_ms > 0);
    // Les deux : rien n'est déclaré.
    set(
        &mut ui,
        Some(EffectPrefs {
            reduce_transparency: true,
            reduce_motion: true,
        }),
    );
    frame(&mut ui, w, h);
    assert_eq!(switcher(&ui, s).appear(), Transition::NONE);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "le test jumeau du lanceur prend 530 s sous Miri même réduit à six pas ; sur l'hôte, 400 pas ; sous Miri, enter_validates_and_escape_cancels et a_click_validates_a_case_and_dismisses_outside_the_band"
)]
fn partial_renders_equal_full_renders() {
    let env = Env::new();
    // Sous Miri, une ou deux cases : les mêmes chemins, peu de pixels.
    let sizes: [(u32, u32); 2] = if cfg!(miri) {
        [(260, 250), (440, 250)]
    } else {
        [(W, H), (700, 400)]
    };
    let (mut w, mut h) = sizes[0];
    let (mut ui, s) = setup(&env, desk(), w, h);
    let mut r = env.renderer(W, H, Theme::Light);
    r.draw_all(&ui);
    let mut rng = Rng::from_env(0xa17_7ab);
    for step in 0..if cfg!(miri) { 6 } else { 400 } {
        let rect = ui.rect(s).unwrap();
        let p = Point::new(
            rng.range_i32(rect.x0() - 10, rect.x1() + 10),
            rng.range_i32(rect.y0() - 10, rect.y1() + 10),
        );
        let input = match rng.below(10) {
            0 => Input::PointerMove(p),
            1 => Input::PointerDown(p, Mouse::Primary),
            2 => Input::PointerUp(p, Mouse::Primary),
            3..=5 => Input::KeyDown(Key::Tab, if rng.below(3) == 0 { ALT_SHIFT } else { ALT }),
            6 | 7 => Input::KeyDown(
                [
                    Key::Left,
                    Key::Right,
                    Key::Home,
                    Key::End,
                    Key::Enter,
                    Key::Escape,
                ][rng.below(6) as usize],
                Mods::NONE,
            ),
            8 => Input::Wheel {
                at: p,
                dx: 0,
                dy: 120,
            },
            _ => Input::PointerLeave,
        };
        send(&mut ui, input);
        if rng.below(40) == 0 {
            (w, h) = sizes[rng.below(2) as usize];
        }
        if rng.below(60) == 0 {
            let dir = if ui.direction() == Dir::Ltr {
                Dir::Rtl
            } else {
                Dir::Ltr
            };
            ui.set_direction(dir);
        }
        if rng.below(50) == 0 {
            let n = rng.below(14) as usize;
            ui.update::<Switcher, _>(s, |x, _| {
                x.set_model(Box::new(if n < 6 {
                    Wins(desk().0[..n.min(5)].to_vec())
                } else {
                    many(n)
                }));
                (Reply::REPAINT, ())
            })
            .unwrap();
        }
        let _ = actions(&mut ui);
        if ui.focused() != Some(s) {
            let mut work = ui.default_work();
            ui.set_focus(Some(s), true, &mut work).unwrap();
        }
        frame(&mut ui, w, h);
        r.draw(&mut ui);
        if !cfg!(miri) && step % 50 == 49 {
            assert_eq!(r.diff_whole(&ui, Size::new(w, h)), 0, "pas {step}");
        }
        assert_eq!(ui.display_list(s).unwrap().dropped(), 0);
    }
    assert_eq!(
        r.diff_whole(&ui, Size::new(w, h)),
        0,
        "rendu partiel = rendu entier"
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "non mesuré sous Miri (mesure interrompue), cinquante images rendues ; sur l'hôte ; sous Miri, enter_validates_and_escape_cancels et a_click_validates_a_case_and_dismisses_outside_the_band"
)]
fn a_steady_switcher_does_not_allocate() {
    let env = Env::new();
    let (w, h) = (W, H);
    // Cinq fenêtres dans la rangée : aucune case ne change de fenêtre.
    let (mut ui, s) = setup(&env, desk(), w, h);
    let mut rd = env.renderer(w, h, Theme::Dark);
    let mut round = |ui: &mut Ui<'_, 'static>| {
        for _ in 0..5 {
            key_with(ui, Key::Tab, ALT);
            frame(ui, w, h);
            rd.draw(ui);
        }
        for _ in 0..5 {
            key_with(ui, Key::Tab, ALT_SHIFT);
            frame(ui, w, h);
            rd.draw(ui);
        }
    };
    // Un tour complet met en forme chaque nom et chaque titre une fois.
    round(&mut ui);
    let a = ui.allocations();
    for _ in 0..if cfg!(miri) { 1 } else { 5 } {
        round(&mut ui);
    }
    assert_eq!(ui.allocations(), a, "régime établi sans allocation");
    assert_eq!(chosen(&ui, s), Some(1));
}

/// Planche : les cinq fenêtres de la maquette, une rangée trop longue,
/// aucune fenêtre.
fn planche(env: &Env, theme: Theme) -> jaspe_testkit::Pnm {
    let (w, h) = (W, 300);
    let shot = |wins: Wins, script: &dyn Fn(&mut Ui<'_, 'static>)| {
        let (mut ui, s) = setup(env, wins, w, h);
        script(&mut ui);
        frame(&mut ui, w, h);
        let mut rd = env.renderer(w, h, theme);
        rd.draw_all(&ui);
        common::Shot::crop(&rd, ui.rect(s).unwrap())
    };
    let five = shot(desk(), &|_| {});
    let long = shot(many(12), &|ui| {
        for _ in 0..7 {
            key(ui, Key::Tab);
        }
    });
    let mut mixed = desk().0;
    mixed.extend(desk().0);
    let rtl = shot(Wins(mixed), &|ui| {
        ui.set_direction(Dir::Rtl);
        key(ui, Key::Tab);
    });
    let empty = shot(Wins(Vec::new()), &|_| {});
    common::snap_row(&[vec![five], vec![long], vec![rtl], vec![empty]], theme)
}

#[test]
#[cfg_attr(
    miri,
    ignore = "planches : quatre écrans entiers par thème, trop lent sous Miri ; sous Miri, enter_validates_and_escape_cancels et a_click_validates_a_case_and_dismisses_outside_the_band"
)]
fn switcher_sheets_match_their_digest() {
    let env = Env::new();
    assert_digest("selecteur_planche_sombre", &planche(&env, Theme::Dark));
    assert_digest("selecteur_planche_clair", &planche(&env, Theme::Light));
}

/// Un sélecteur oublié ne garde ni le nom, ni le titre, ni l'initiale de sa
/// dernière ouverture : ni dans le texte vivant du magasin, ni derrière sa
/// longueur (le magasin garde la trace des octets déjà écrits).
#[test]
fn a_forgotten_switcher_keeps_no_name_title_or_initial_in_the_store() {
    let env = Env::new();
    let wins = Wins(vec![
        (
            "zorglub-nom".to_owned(),
            "carnet-secret.txt".to_owned(),
            None,
            None,
        ),
        ("autre".to_owned(), "autre-titre".to_owned(), None, None),
    ]);
    let (mut ui, s) = setup(&env, wins, 1360, 768);
    for needle in [&b"carnet-secret"[..], b"zorglub-nom", b"autre-titre"] {
        assert!(ui.texts().residue(needle) >= 1, "montré avant l'oubli");
    }
    ui.update::<Switcher, _>(s, |sw, texts| {
        sw.forget(texts);
        (Reply::default(), ())
    })
    .unwrap();
    for needle in [&b"carnet-secret"[..], b"zorglub-nom", b"autre-titre"] {
        assert_eq!(ui.texts().residue(needle), 0, "oublié");
    }
}
