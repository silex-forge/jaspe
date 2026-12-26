//! Lanceur d'applications : grille et mesures de la maquette, recherche
//! dès la première lettre, clavier, pointeur, pages, états vides, bornes
//! (nom hostile, liste trop longue, liste d'affichage), nom accessible,
//! contrastes, effets seulement déclarés, rendu incrémental, planches.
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
use jaspe_ui::display::{MAX_ITEMS, Transition};
use jaspe_ui::{
    Action, ActionKind, Axis, Button as Mouse, Dir, Input, Item, Key, Material, Mods, Reply, Ui,
    WidgetId,
};
use jaspe_widgets::{
    AppList, Launcher, LauncherTexts, MAX_APPS, MAX_COLUMNS, MAX_NAME_BYTES, MAX_PAGE_ROWS,
    MAX_QUERY_BYTES, MAX_TILES,
};
use jaspe_widgets::{ICON, TILE_HEIGHT, TILE_WIDTH, WELL};

/// Les onze pierres (nom, rôle, logo), puis des applications sans icône.
const STONES: [(&str, &str, &str); 11] = [
    ("Silex", "Système", "silex"),
    ("Basalte", "Kernel", "basalte"),
    ("Galet", "Amorceur", "galet"),
    ("Jaspe", "Interface", "jaspe"),
    ("Pyrite", "Compilateur", "pyrite"),
    ("Géode", "Applications", "geode"),
    ("Ardoise", "Fichiers", "ardoise"),
    ("Obsidienne", "Coffre", "obsidienne"),
    ("Onyx", "Cryptographie", "onyx"),
    ("Quartz", "Pilotes", "quartz"),
    ("Cornaline", "Comptes", "cornaline"),
];
const PLAIN: [&str; 7] = [
    "Terminal",
    "Réglages",
    "Éditeur de texte",
    "Calculatrice",
    "Visionneuse d'images au nom vraiment très long",
    "Horloge",
    "Journal du système",
];

#[derive(Clone)]
struct Apps(Vec<(String, String, Option<IconId>)>);

impl AppList for Apps {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn name(&self, index: usize) -> &str {
        self.0.get(index).map_or("", |a| a.0.as_str())
    }
    fn role(&self, index: usize) -> &str {
        self.0.get(index).map_or("", |a| a.1.as_str())
    }
    fn icon(&self, index: usize) -> Option<IconId> {
        self.0.get(index).and_then(|a| a.2)
    }
}

fn desk() -> Apps {
    let mut v: Vec<_> = STONES
        .iter()
        .map(|s| (s.0.to_owned(), s.1.to_owned(), Some(IconId::of(s.2))))
        .collect();
    v.extend(PLAIN.iter().map(|n| ((*n).to_owned(), String::new(), None)));
    Apps(v)
}

fn many(n: usize) -> Apps {
    Apps(
        (0..n)
            .map(|i| (format!("Application {i}"), String::new(), None))
            .collect(),
    )
}

/// Les logos des pierres pré-rendus à 64 px, comme à l'installation :
/// poids par plan et couleurs, sous l'identifiant de la pierre.
fn logos() -> &'static [(IconId, Planes, Vec<Color>)] {
    static LOGOS: std::sync::OnceLock<Vec<(IconId, Planes, Vec<Color>)>> =
        std::sync::OnceLock::new();
    LOGOS.get_or_init(|| {
        STONES
            .iter()
            .map(|s| {
                let path = format!(
                    "{}/../../design/logo/{}.svg",
                    env!("CARGO_MANIFEST_DIR"),
                    s.2
                );
                let icon = jaspe_svg_subset::parse_literal(&std::fs::read(path).unwrap()).unwrap();
                let planes = logo_planes(&icon, ICON as u32, false).unwrap();
                let colors = icon
                    .colors
                    .iter()
                    .map(|rgb| Color::from_argb(0xff00_0000 | rgb))
                    .collect();
                (IconId::of(s.2), planes, colors)
            })
            .collect()
    })
}

/// Crochet de l'appelant : dessine le logo pré-rendu d'une pierre, rien
/// pour une autre icône.
fn draw_logo(
    canvas: &mut Canvas<'_>,
    icon: IconId,
    size: IconSize,
    origin: Point,
    _line: Option<Color>,
    _palette: &AppPalette,
) {
    if let Some((_, planes, colors)) = logos().iter().find(|l| l.0 == icon) {
        draw_planes(canvas, origin, size.px(), &planes.data, colors);
    }
}

const W: u32 = 1240;
const H: u32 = 736;
/// Sous Miri, une seule rangée de sept tuiles : mettre en forme les dix-huit
/// d'un lanceur entier y coûtait la moitié de l'essai.
const SHORT: (u32, u32) = (W, 420);

fn setup(env: &Env, apps: Apps, w: u32, h: u32) -> (Ui<'_, 'static>, WidgetId) {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let l = Launcher::add(&mut ui, root, Box::new(apps), &LauncherTexts::FR).unwrap();
    let mut work = ui.default_work();
    frame(&mut ui, w, h);
    ui.set_focus(Some(l), true, &mut work).unwrap();
    frame(&mut ui, w, h);
    (ui, l)
}

fn launcher<'u>(ui: &'u Ui<'_, '_>, l: WidgetId) -> &'u Launcher {
    ui.get::<Launcher>(l).unwrap()
}

fn items(ui: &Ui<'_, '_>, l: WidgetId) -> Vec<Item> {
    ui.display_list(l).unwrap().items().to_vec()
}

fn key(ui: &mut Ui<'_, '_>, k: Key) {
    send(ui, Input::KeyDown(k, Mods::NONE));
}

fn type_text(ui: &mut Ui<'_, '_>, s: &str) {
    for c in s.chars() {
        send(ui, Input::Text(c));
    }
}

fn actions(ui: &mut Ui<'_, '_>) -> Vec<ActionKind> {
    ui.drain_actions().map(|a: Action| a.kind).collect()
}

/// Textes dessinés, dans l'ordre de la liste.
fn drawn(ui: &Ui<'_, '_>, l: WidgetId) -> Vec<String> {
    items(ui, l)
        .iter()
        .filter_map(|i| match i {
            Item::Text { text, .. } => {
                Some(String::from_utf8_lossy(ui.texts().get(*text).unwrap()).into_owned())
            }
            _ => None,
        })
        .collect()
}

/// Puits `champ` des tuiles, dans l'ordre du dessin.
fn wells(ui: &Ui<'_, '_>, l: WidgetId) -> Vec<Rect> {
    items(ui, l)
        .iter()
        .filter_map(|i| match *i {
            Item::Pan {
                rect,
                color: Token::Champ,
                pan: 4,
            } => Some(rect),
            _ => None,
        })
        .collect()
}

fn tile_of(well: Rect) -> Rect {
    Rect::from_origin_size(
        Point::new(well.x0() - (TILE_WIDTH - WELL) / 2, well.y0() - 8),
        Size::new(TILE_WIDTH as u32, TILE_HEIGHT as u32),
    )
}

#[test]
fn the_grid_follows_the_mockup_measures() {
    let env = Env::new();
    let (ui, l) = setup(&env, desk(), W, H);
    let r = ui.rect(l).unwrap();
    assert_eq!((r.width(), r.height()), (W - 16, H - 16), "plein cadre");
    let w = wells(&ui, l);
    // 1 224 px de large : sept colonnes ; 720 de haut : trois rangées.
    assert_eq!(w.len(), 18, "toutes les applications sur une page");
    let first = w[0];
    assert_eq!((first.width(), first.height()), (WELL as u32, WELL as u32));
    let grid_x = r.x0() + (r.width() as i32 - 7 * TILE_WIDTH) / 2;
    assert_eq!(first.x0(), grid_x + (TILE_WIDTH - WELL) / 2);
    assert_eq!(first.y0(), r.y0() + 32 + 40 + 24 + 8, "champ, écart, marge");
    assert_eq!(w[1].x0() - first.x0(), TILE_WIDTH);
    assert_eq!(
        w[7].y0() - first.y0(),
        TILE_HEIGHT,
        "huitième tuile : rangée 2"
    );
    assert_eq!(w[7].x0(), first.x0());
    // L'icône de 64 px est centrée dans son puits.
    let images: Vec<Rect> = items(&ui, l)
        .iter()
        .filter_map(|i| match *i {
            Item::Icon {
                origin,
                size: size @ IconSize::S64,
                ..
            } => Some(Rect::from_origin_size(
                origin,
                Size::new(size.px(), size.px()),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(images.len(), 11, "une image par pierre, aucune sans icône");
    assert_eq!(images[0], first.inset((WELL - ICON) / 2));
    // Sans icône : l'initiale du nom, en majuscule.
    let texts = drawn(&ui, l);
    assert!(texts.contains(&"T".to_owned()) && texts.contains(&"É".to_owned()));
    // Nom puis rôle sous chaque pierre.
    let silex = texts.iter().position(|t| t == "Silex").unwrap();
    assert_eq!(texts[silex + 1], "Système");
    assert_eq!(ui.display_list(l).unwrap().dropped(), 0);
}

#[test]
fn the_grid_mirrors_in_right_to_left() {
    let env = Env::new();
    let (mut ui, l) = setup(&env, desk(), W, H);
    let ltr = wells(&ui, l);
    ui.set_direction(Dir::Rtl);
    frame(&mut ui, W, H);
    let rtl = wells(&ui, l);
    let r = ui.rect(l).unwrap();
    assert_eq!(
        rtl[0].x1(),
        r.x0() + r.x1() - ltr[0].x0(),
        "miroir de la première"
    );
    assert_eq!(
        rtl[0].x0() - rtl[1].x0(),
        TILE_WIDTH,
        "la deuxième est à gauche"
    );
    // La flèche gauche avance, la droite recule.
    key(&mut ui, Key::Left);
    frame(&mut ui, W, H);
    assert_eq!(launcher(&ui, l).chosen(), Some(1));
    key(&mut ui, Key::Right);
    assert_eq!(launcher(&ui, l).chosen(), Some(0));
}

#[test]
#[cfg_attr(
    miri,
    ignore = "110 s sous Miri (chaque recherche remet en forme la page) ; sur l'hôte ; sous Miri, escape_clears_the_search_then_dismisses"
)]
fn typing_filters_from_the_first_letter_without_case_or_accents() {
    let env = Env::new();
    let (mut ui, l) = setup(&env, desk(), W, H);
    type_text(&mut ui, "G");
    frame(&mut ui, W, H);
    assert_eq!(launcher(&ui, l).query(), "G");
    // Dès la première lettre : tout ce qui contient un g, nom ou rôle.
    let g: Vec<String> = desk()
        .0
        .iter()
        .filter(|a| {
            let t = format!("{} {}", a.0, a.1).to_lowercase();
            t.contains('g')
        })
        .map(|a| a.0.clone())
        .collect();
    assert_eq!(launcher(&ui, l).shown(), g.len());
    type_text(&mut ui, "e");
    frame(&mut ui, W, H);
    // « Ge » : Géode malgré l'accent et la casse, Réglages, la visionneuse
    // d'images, Horloge.
    let names: Vec<String> = drawn(&ui, l);
    for expected in ["Géode", "Réglages"] {
        assert!(
            names.iter().any(|n| n == expected),
            "{expected} : {names:?}"
        );
    }
    assert_eq!(launcher(&ui, l).shown(), 4);
    assert_eq!(
        launcher(&ui, l).chosen(),
        Some(5),
        "curseur au premier résultat"
    );
    // Le rôle se cherche aussi.
    send(&mut ui, Input::KeyDown(Key::Escape, Mods::NONE));
    type_text(&mut ui, "kern");
    assert_eq!(launcher(&ui, l).shown(), 1);
    assert_eq!(launcher(&ui, l).chosen(), Some(1), "Basalte, par son rôle");
    // Retour arrière : un caractère entier, accent compris.
    send(&mut ui, Input::KeyDown(Key::Escape, Mods::NONE));
    type_text(&mut ui, "gé");
    key(&mut ui, Key::Backspace);
    assert_eq!(launcher(&ui, l).query(), "g");
    // Une espace en tête n'est pas une recherche.
    key(&mut ui, Key::Backspace);
    type_text(&mut ui, " ");
    assert_eq!(launcher(&ui, l).query(), "");
    assert_eq!(launcher(&ui, l).shown(), 18);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "121 s sous Miri ; sur l'hôte ; sous Miri, escape_clears_the_search_then_dismisses"
)]
fn the_query_is_bounded() {
    let env = Env::new();
    let (mut ui, l) = setup(&env, desk(), W, H);
    for _ in 0..1000 {
        send(&mut ui, Input::Text('é'));
    }
    let q = launcher(&ui, l).query().to_owned();
    assert_eq!(q.len(), MAX_QUERY_BYTES, "borne atteinte, jamais dépassée");
    assert!(
        q.chars().all(|c| c == 'é'),
        "coupée sur un caractère entier"
    );
    send(&mut ui, Input::Text('\u{7}'));
    assert_eq!(launcher(&ui, l).query(), q, "caractère de contrôle ignoré");
}

#[test]
fn escape_clears_the_search_then_dismisses() {
    let env = Env::new();
    let (w, h) = if cfg!(miri) { SHORT } else { (W, H) };
    let (mut ui, l) = setup(&env, desk(), w, h);
    type_text(&mut ui, "zzz");
    assert_eq!(launcher(&ui, l).shown(), 0);
    key(&mut ui, Key::Escape);
    assert_eq!(launcher(&ui, l).query(), "");
    assert_eq!(launcher(&ui, l).shown(), 18);
    assert!(
        actions(&mut ui).is_empty(),
        "le premier Échap efface seulement"
    );
    key(&mut ui, Key::Escape);
    assert_eq!(actions(&mut ui), [ActionKind::Dismissed]);
}

#[test]
fn arrows_tab_home_end_move_the_cursor() {
    let env = Env::new();
    let (mut ui, l) = setup(&env, desk(), W, H);
    let at = |ui: &Ui<'_, '_>| launcher(ui, l).chosen().unwrap();
    assert_eq!(at(&ui), 0);
    key(&mut ui, Key::Right);
    key(&mut ui, Key::Right);
    assert_eq!(at(&ui), 2);
    key(&mut ui, Key::Down);
    assert_eq!(at(&ui), 9, "une rangée de sept plus bas");
    key(&mut ui, Key::Down);
    assert_eq!(at(&ui), 16);
    key(&mut ui, Key::Down);
    assert_eq!(at(&ui), 16, "dernière rangée : la flèche bas ne bouge plus");
    key(&mut ui, Key::Up);
    key(&mut ui, Key::Left);
    assert_eq!(at(&ui), 8);
    // Sous une rangée incomplète : la dernière tuile.
    key(&mut ui, Key::Home);
    for _ in 0..6 {
        key(&mut ui, Key::Right);
    }
    key(&mut ui, Key::Down);
    key(&mut ui, Key::Down);
    assert_eq!(
        at(&ui),
        17,
        "colonne 7, rangée 3 absente : la dernière tuile"
    );
    key(&mut ui, Key::Right);
    assert_eq!(at(&ui), 17, "les flèches ne bouclent pas");
    key(&mut ui, Key::Home);
    key(&mut ui, Key::Left);
    key(&mut ui, Key::Up);
    assert_eq!(at(&ui), 0);
    key(&mut ui, Key::End);
    assert_eq!(at(&ui), 17);
    // Tab parcourt et boucle : le focus ne quitte pas le lanceur.
    key(&mut ui, Key::Tab);
    assert_eq!(at(&ui), 0);
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::SHIFT));
    assert_eq!(at(&ui), 17);
    assert_eq!(ui.focused(), Some(l));
    // Un raccourci (Ctrl, Alt, touche système) n'est pas pour lui.
    send(&mut ui, Input::KeyDown(Key::Home, Mods::CTRL));
    assert_eq!(at(&ui), 17);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "98 s sous Miri, trop près du plafond ; sur l'hôte ; sous Miri, a_click_on_the_background_dismisses_but_not_in_the_search_field"
)]
fn enter_and_click_launch_the_chosen_application() {
    let env = Env::new();
    let (mut ui, l) = setup(&env, desk(), W, H);
    key(&mut ui, Key::Right);
    key(&mut ui, Key::Enter);
    assert_eq!(actions(&mut ui), [ActionKind::Selected(1)]);
    // Avec une recherche, l'action porte le rang dans le modèle.
    type_text(&mut ui, "quartz");
    frame(&mut ui, W, H);
    key(&mut ui, Key::Enter);
    assert_eq!(actions(&mut ui), [ActionKind::Selected(9)]);
    key(&mut ui, Key::Escape);
    frame(&mut ui, W, H);
    // Clic sur la tuile de Galet : curseur à la pression, lancée au
    // relâchement sur la même tuile.
    let w = wells(&ui, l);
    let p = center(w[2]);
    send(&mut ui, Input::PointerMove(p));
    send(&mut ui, Input::PointerDown(p, Mouse::Primary));
    assert_eq!(launcher(&ui, l).chosen(), Some(2));
    assert!(actions(&mut ui).is_empty());
    send(&mut ui, Input::PointerUp(p, Mouse::Primary));
    assert_eq!(actions(&mut ui), [ActionKind::Selected(2)]);
    // Relâché sur une autre tuile : rien n'est lancé.
    send(&mut ui, Input::PointerDown(p, Mouse::Primary));
    send(&mut ui, Input::PointerUp(center(w[3]), Mouse::Primary));
    assert!(actions(&mut ui).is_empty());
    // Sans application montrée, Entrée ne lance rien.
    type_text(&mut ui, "zzz");
    key(&mut ui, Key::Enter);
    assert!(actions(&mut ui).is_empty());
}

#[test]
fn a_click_on_the_background_dismisses_but_not_in_the_search_field() {
    let env = Env::new();
    let (mut ui, l) = setup(&env, desk(), W, H);
    let r = ui.rect(l).unwrap();
    let field = Point::new(r.x0() + r.width() as i32 / 2, r.y0() + 32 + 20);
    send(&mut ui, Input::PointerDown(field, Mouse::Primary));
    send(&mut ui, Input::PointerUp(field, Mouse::Primary));
    assert!(
        actions(&mut ui).is_empty(),
        "le champ de recherche ne ferme pas"
    );
    let empty = Point::new(r.x0() + 6, r.y1() - 80);
    send(&mut ui, Input::PointerDown(empty, Mouse::Primary));
    send(&mut ui, Input::PointerUp(empty, Mouse::Primary));
    assert_eq!(actions(&mut ui), [ActionKind::Dismissed]);
    // Une pression sur le fond relâchée sur une tuile ne fait rien.
    let tile = center(wells(&ui, l)[0]);
    send(&mut ui, Input::PointerDown(empty, Mouse::Primary));
    send(&mut ui, Input::PointerUp(tile, Mouse::Primary));
    assert!(actions(&mut ui).is_empty());
}

fn marks(ui: &Ui<'_, '_>, l: WidgetId) -> Vec<(Rect, Token)> {
    items(ui, l)
        .iter()
        .filter_map(|i| match *i {
            Item::Rect { rect, color } if rect.width() == 8 && rect.height() == 8 => {
                Some((rect, color))
            }
            _ => None,
        })
        .collect()
}

/// Moins d'une rangée de tuiles se centre ; le pied dit alors les touches, et
/// la page quand il y en a plusieurs.
#[test]
fn a_short_row_is_centered_above_the_keys() {
    let env = Env::new();
    let (mut ui, l) = setup(
        &env,
        Apps(vec![("Notes".into(), "Texte".into(), None); 3]),
        SHORT.0,
        SHORT.1,
    );
    let tiles: Vec<Rect> = wells(&ui, l).into_iter().map(tile_of).collect();
    assert_eq!(tiles.len(), 3);
    let (first, last) = (tiles[0], tiles[2]);
    assert_eq!(first.x0(), W as i32 - last.x1(), "{tiles:?}");
    let help = |ui: &Ui<'_, '_>| drawn(ui, l).iter().any(|t| t.contains("Entrée : ouvrir"));
    assert!(help(&ui));
    type_text(&mut ui, "zzzz");
    frame(&mut ui, SHORT.0, SHORT.1);
    assert!(!help(&ui), "rien à ouvrir");
}

#[test]
#[cfg_attr(
    miri,
    ignore = "151 s sous Miri (cent applications, quatre pages mises en forme) ; sur l'hôte ; sous Miri, arrows_tab_home_end_move_the_cursor"
)]
fn pages_turn_with_keys_wheel_and_marks() {
    let env = Env::new();
    // 50 applications, 21 par page : trois pages.
    let (mut ui, l) = setup(&env, many(50), W, H);
    let at = |ui: &Ui<'_, '_>| launcher(ui, l).chosen().unwrap();
    assert_eq!(wells(&ui, l).len(), 21);
    let m = marks(&ui, l);
    assert_eq!(m.len(), 3);
    assert_eq!(
        m.iter().map(|m| m.1).collect::<Vec<_>>(),
        [Token::Encre, Token::BordureForte, Token::BordureForte]
    );
    assert!(drawn(&ui, l).contains(&"Page 1 sur 3".to_owned()));
    key(&mut ui, Key::PageDown);
    frame(&mut ui, W, H);
    assert_eq!(at(&ui), 21);
    assert!(drawn(&ui, l).contains(&"Page 2 sur 3".to_owned()));
    assert_eq!(
        drawn(&ui, l)
            .iter()
            .filter(|t| t.starts_with("Application"))
            .count(),
        21
    );
    key(&mut ui, Key::PageDown);
    key(&mut ui, Key::PageDown);
    frame(&mut ui, W, H);
    assert_eq!(at(&ui), 49, "borné à la dernière");
    assert_eq!(wells(&ui, l).len(), 8, "dernière page : huit tuiles");
    key(&mut ui, Key::PageUp);
    assert_eq!(at(&ui), 28);
    // La flèche droite au bout d'une page passe à la suivante.
    key(&mut ui, Key::Home);
    for _ in 0..21 {
        key(&mut ui, Key::Right);
    }
    frame(&mut ui, W, H);
    assert_eq!(at(&ui), 21);
    assert!(drawn(&ui, l).contains(&"Page 2 sur 3".to_owned()));
    // Molette : une page par 120 px, cumulés ; rien après la dernière.
    let p = center(ui.rect(l).unwrap());
    let wheel = |ui: &mut Ui<'_, '_>, dy: i32| send(ui, Input::Wheel { at: p, dx: 0, dy });
    key(&mut ui, Key::Home);
    wheel(&mut ui, 60);
    assert_eq!(at(&ui), 0, "moins d'un cran : rien");
    wheel(&mut ui, 60);
    assert_eq!(at(&ui), 21);
    wheel(&mut ui, 120);
    assert_eq!(at(&ui), 42);
    wheel(&mut ui, 120);
    assert_eq!(at(&ui), 42, "pas de page après la dernière");
    wheel(&mut ui, -120);
    assert_eq!(at(&ui), 21);
    // Clic sur la troisième marque.
    frame(&mut ui, W, H);
    let third = center(marks(&ui, l)[2].0);
    send(&mut ui, Input::PointerDown(third, Mouse::Primary));
    send(&mut ui, Input::PointerUp(third, Mouse::Primary));
    assert_eq!(at(&ui), 42);
    assert!(
        actions(&mut ui).is_empty(),
        "une marque ne ferme pas le lanceur"
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "112 s sous Miri ; sur l'hôte ; sous Miri, the_accessible_name_is_the_chosen_tile_with_its_role"
)]
fn empty_and_no_result_states_say_what_to_do() {
    let env = Env::new();
    let (mut ui, l) = setup(&env, Apps(Vec::new()), W, H);
    let t = drawn(&ui, l);
    assert_eq!(
        t,
        [
            "Rechercher une application",
            "Aucune application",
            "Les applications que vous installerez apparaîtront ici."
        ]
    );
    assert!(wells(&ui, l).is_empty());
    key(&mut ui, Key::Enter);
    key(&mut ui, Key::Down);
    assert!(actions(&mut ui).is_empty());
    let (mut ui, l) = setup(&env, desk(), W, H);
    type_text(&mut ui, "zzz");
    frame(&mut ui, W, H);
    assert_eq!(
        drawn(&ui, l),
        [
            "zzz",
            "Aucun résultat pour « zzz »",
            "Vérifiez l'orthographe, ou effacez la recherche avec Échap."
        ]
    );
}

#[test]
fn the_accessible_name_is_the_chosen_tile_with_its_role() {
    let env = Env::new();
    let (w, h) = if cfg!(miri) { SHORT } else { (W, H) };
    let (mut ui, _) = setup(&env, desk(), w, h);
    let tree = |ui: &Ui<'_, '_>| {
        let mut s = String::new();
        ui.write_tree(&mut s).unwrap();
        s
    };
    assert!(
        tree(&ui).contains("ui-tree:   grid \"Silex, Système\" enabled focused"),
        "{}",
        tree(&ui)
    );
    key(&mut ui, Key::Right);
    frame(&mut ui, w, h);
    assert!(tree(&ui).contains("grid \"Basalte, Kernel\""));
    key(&mut ui, Key::End);
    frame(&mut ui, w, h);
    assert!(
        tree(&ui).contains("grid \"Journal du système\""),
        "sans rôle : le nom seul"
    );
    type_text(&mut ui, "zzz");
    frame(&mut ui, w, h);
    assert!(
        tree(&ui).contains("grid \"Applications\""),
        "aucune tuile : le lanceur"
    );
}

#[test]
fn focus_is_visible_on_the_chosen_tile_only_from_the_keyboard() {
    let env = Env::new();
    let (w, h) = if cfg!(miri) { SHORT } else { (W, H) };
    let (mut ui, l) = setup(&env, desk(), w, h);
    let ring = |ui: &Ui<'_, '_>| {
        items(ui, l).iter().find_map(|i| match *i {
            Item::PanRing {
                rect,
                color: Token::Focus,
                width: 2,
                ..
            } => Some(rect),
            _ => None,
        })
    };
    let wl = wells(&ui, l);
    assert_eq!(ring(&ui), Some(tile_of(wl[0])), "focus au clavier : anneau");
    let chosen = |ui: &Ui<'_, '_>| {
        items(ui, l).iter().find_map(|i| match *i {
            Item::Pan {
                rect,
                color: Token::Selection,
                ..
            } => Some(rect),
            _ => None,
        })
    };
    assert_eq!(chosen(&ui), Some(tile_of(wl[0])));
    // Au pointeur : survol sur une autre tuile, pas d'anneau après le clic.
    send(&mut ui, Input::PointerMove(center(wl[4])));
    frame(&mut ui, w, h);
    assert!(items(&ui, l).contains(&Item::Pan {
        rect: tile_of(wl[4]),
        pan: 4,
        color: Token::Survol
    }));
    send(&mut ui, Input::PointerDown(center(wl[4]), Mouse::Primary));
    frame(&mut ui, w, h);
    assert_eq!(chosen(&ui), Some(tile_of(wl[4])));
    assert_eq!(ring(&ui), None, "focus au pointeur : pas d'anneau");
}

fn luminance(c: jaspe_theme::Rgb) -> f64 {
    let lin = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

fn contrast(a: jaspe_theme::Rgb, b: jaspe_theme::Rgb) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// Chaque couple employé par le lanceur, dans les douze palettes : textes
/// à 4,5:1, composants et focus à 3:1 (WCAG 1.4.3 et 1.4.11).
#[test]
fn launcher_contrasts_hold_in_every_palette() {
    let pairs = [
        (Token::Texte, Token::Systeme, 4.5),
        (Token::Texte, Token::Selection, 4.5),
        (Token::Texte, Token::Survol, 4.5),
        (Token::Texte, Token::Champ, 4.5),
        (Token::TexteDoux, Token::Systeme, 4.5),
        (Token::TexteDoux, Token::Selection, 4.5),
        (Token::TexteDoux, Token::Survol, 4.5),
        (Token::TexteDoux, Token::Champ, 4.5),
        (Token::Focus, Token::Selection, 3.0),
        (Token::Focus, Token::Systeme, 3.0),
        (Token::Encre, Token::Systeme, 3.0),
        (Token::Encre, Token::Champ, 3.0),
        (Token::BordureForte, Token::Systeme, 3.0),
    ];
    let mut failures = Vec::new();
    for scheme in Scheme::ALL {
        for theme in Theme::ALL {
            let p = app_palette(scheme, theme);
            for (fg, bg, min) in pairs {
                let c = contrast(p.get(fg), p.get(bg));
                if c < min {
                    failures.push(format!(
                        "{scheme:?} {theme:?} : {fg:?} sur {bg:?} = {c:.2}:1"
                    ));
                }
            }
            // Le puits se détache du fond et de la tuile choisie.
            assert_ne!(p.get(Token::Champ), p.get(Token::Systeme));
            assert_ne!(p.get(Token::Champ), p.get(Token::Selection));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Un nom d'un mégaoctet coûte exactement ce que coûtent ses 96 premiers
/// octets : même liste d'affichage, même travail.
#[test]
#[cfg_attr(
    miri,
    ignore = "580 s sous Miri (noms de 1 Mio, écrans entiers) ; sur l'hôte ; sous Miri, applications_beyond_the_cap_are_not_taken"
)]
fn a_hostile_megabyte_name_costs_a_fixed_budget() {
    let env = Env::new();
    let head = "é".repeat(MAX_NAME_BYTES / 2);
    let huge = format!("{head}{}", "x".repeat(1 << 20));
    let run = |name: &str| {
        let apps = Apps(vec![(name.to_owned(), name.to_owned(), None); 30]);
        let mut ui = env.ui(Axis::Vertical);
        let root = ui.root();
        let l = Launcher::add(&mut ui, root, Box::new(apps), &LauncherTexts::FR).unwrap();
        let mut work = ui.default_work();
        ui.frame(Size::new(W, H), &mut work).unwrap();
        let spent = work.spent();
        let bytes: usize = items(&ui, l)
            .iter()
            .filter_map(|i| match i {
                Item::Text { text, .. } => ui.texts().get(*text).map(<[u8]>::len),
                _ => None,
            })
            .max()
            .unwrap();
        (spent, bytes, items(&ui, l).len())
    };
    let (spent, bytes, n) = run(&huge);
    assert_eq!(bytes, MAX_NAME_BYTES, "le texte gardé est borné");
    assert_eq!((spent, bytes, n), run(&head), "même coût que le nom court");
    // La recherche ne lit que le début : la fin du nom n'est jamais trouvée.
    let (mut ui, l) = setup(&env, Apps(vec![(huge.clone(), String::new(), None)]), W, H);
    type_text(&mut ui, "xx");
    assert_eq!(launcher(&ui, l).shown(), 0);
    // Les chaînes du lanceur sont bornées aussi.
    let texts = LauncherTexts {
        search: &huge,
        ..LauncherTexts::FR
    };
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let l = Launcher::add(&mut ui, root, Box::new(Apps(Vec::new())), &texts).unwrap();
    frame(&mut ui, W, H);
    assert!(drawn(&ui, l)[0].len() <= 256);
}

#[test]
fn applications_beyond_the_cap_are_not_taken() {
    let env = Env::new();
    // Sous Miri, une application de trop suffit à dépasser la borne.
    let extra = if cfg!(miri) { 1 } else { 500 };
    let (mut ui, l) = setup(&env, many(MAX_APPS + extra), W, H);
    assert_eq!(launcher(&ui, l).shown(), MAX_APPS);
    key(&mut ui, Key::End);
    assert_eq!(launcher(&ui, l).chosen(), Some(MAX_APPS - 1));
    frame(&mut ui, W, H);
    // Plus de neuf pages : pas de marques, le libellé dit la page.
    assert!(marks(&ui, l).is_empty());
    assert!(
        drawn(&ui, l)
            .iter()
            .any(|t| t.starts_with("Page 196 sur 196"))
    );
}

/// À toute taille, la liste d'affichage tient dans sa borne et une page
/// ne dépasse pas sept colonnes sur quatre rangées.
#[test]
#[cfg_attr(
    miri,
    ignore = "94 s sous Miri, trop près du plafond ; sur l'hôte ; sous Miri, applications_beyond_the_cap_are_not_taken"
)]
fn the_display_list_never_overflows() {
    let env = Env::new();
    let mut apps = desk();
    // Le pire : chaque tuile a un rôle, pas d'icône (initiale en plus).
    apps.0 = (0..200)
        .map(|i| (format!("Application {i}"), format!("Rôle {i}"), None))
        .collect();
    let (mut ui, l) = setup(&env, apps, W, H);
    let sizes: &[(u32, u32)] = if cfg!(miri) {
        &[(1, 1), (400, 300)]
    } else {
        &[
            (1, 1),
            (17, 400),
            (200, 200),
            (400, 300),
            (800, 600),
            (1280, 720),
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
            (8000, 100),
            (100, 8000),
        ]
    };
    for &(w, h) in sizes {
        frame(&mut ui, w, h);
        let list = ui.display_list(l).unwrap();
        assert_eq!(list.dropped(), 0, "{w}×{h}");
        assert!(list.items().len() <= MAX_ITEMS);
        let tiles = wells(&ui, l).len();
        assert!(
            tiles <= MAX_TILES && MAX_TILES == MAX_COLUMNS * MAX_PAGE_ROWS,
            "{w}×{h} : {tiles}"
        );
        let r = ui.rect(l).unwrap();
        for well in wells(&ui, l) {
            let t = tile_of(well);
            assert!(
                t.x0() >= r.x0() && t.x1() <= r.x1() && t.y1() <= r.y1(),
                "{w}×{h} : tuile hors du lanceur"
            );
        }
    }
    frame(&mut ui, 3840, 2160);
    assert_eq!(
        wells(&ui, l).len(),
        MAX_TILES,
        "4K : une page pleine, 7 × 4"
    );
}

/// Les effets sont déclarés, jamais exécutés : mêmes pixels avec ou sans.
#[test]
fn effects_are_declared_and_never_change_a_pixel() {
    let env = Env::new();
    // Sous Miri, un petit lanceur : chaque rendu entier y coûte au pixel.
    let (w, h) = if cfg!(miri) { (200, 140) } else { (W, H) };
    let (mut ui, l) = setup(&env, desk(), w, h);
    assert_eq!(
        launcher(&ui, l).appear(),
        Transition::NONE,
        "sans effets posés"
    );
    assert_eq!(launcher(&ui, l).hover_tilt(), 0);
    let mut plain = env.renderer(w, h, Theme::Dark);
    plain.draw_all(&ui);
    let before = items(&ui, l);
    let set = |ui: &mut Ui<'_, '_>, prefs: Option<EffectPrefs>| {
        ui.update::<Launcher, _>(l, |x, _| {
            x.set_effects(prefs.map(|p| Effects::derive(Theme::Dark, p)));
            (Reply::REPAINT, ())
        })
        .unwrap();
    };
    set(&mut ui, Some(EffectPrefs::default()));
    frame(&mut ui, w, h);
    let declared = items(&ui, l)
        .iter()
        .filter(|i| matches!(i, Item::Effect { .. }))
        .count();
    assert_eq!(declared, 1, "la liste porte un effet déclaré");
    let a = launcher(&ui, l).appear();
    assert!(a.duration_ms > 0 && a.duration_ms <= 250, "sobre et rapide");
    assert!(a.stagger_ms > 0 && a.from.opacity == 0 && a.from.scale < 1000);
    assert!(
        a.from.tilt < 0 && a.from.depth > 0,
        "surgit du fond, incliné"
    );
    assert_eq!(a.to, jaspe_ui::display::Pose::REST);
    assert_eq!(a.backdrop, Some(Material::Frost));
    let d = launcher(&ui, l).disappear();
    assert_eq!((d.from, d.to, d.stagger_ms), (a.to, a.from, 0));
    assert!(launcher(&ui, l).hover_tilt() > 0 && launcher(&ui, l).hover_tilt() <= 3);
    let with = items(&ui, l);
    assert!(matches!(
        with[1],
        Item::Effect {
            opacity: 255,
            elevation: 0,
            material: Some(Material::Frost),
            ..
        }
    ));
    assert_eq!(with.len(), before.len() + 1);
    let mut fx = env.renderer(w, h, Theme::Dark);
    fx.draw_all(&ui);
    assert!(
        fx.screen.data() == plain.screen.data(),
        "le rendu sur processeur ignore l'effet"
    );
    // « Réduire les animations » : plus de transition, le matériau reste.
    set(
        &mut ui,
        Some(EffectPrefs {
            reduce_motion: true,
            ..EffectPrefs::default()
        }),
    );
    frame(&mut ui, w, h);
    let a = launcher(&ui, l).appear();
    assert_eq!(
        (a.duration_ms, a.stagger_ms, a.from, a.to),
        (0, 0, a.to, jaspe_ui::display::Pose::REST)
    );
    assert_eq!(a.backdrop, Some(Material::Frost));
    assert_eq!(launcher(&ui, l).hover_tilt(), 0);
    // « Réduire la transparence » : plus de matériau, la transition reste.
    set(
        &mut ui,
        Some(EffectPrefs {
            reduce_transparency: true,
            ..EffectPrefs::default()
        }),
    );
    let stats = frame(&mut ui, w, h);
    assert_eq!(stats.effects, 0);
    assert_eq!(items(&ui, l), before, "liste identique à celle sans effets");
    let a = launcher(&ui, l).appear();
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
    assert_eq!(launcher(&ui, l).appear(), Transition::NONE);
}

fn with_logos<'e>(env: &'e Env, apps: Apps, w: u32, h: u32) -> (Ui<'e, 'static>, WidgetId) {
    let (mut ui, l) = setup(env, apps, w, h);
    ui.set_icon_draw(draw_logo);
    frame(&mut ui, w, h);
    (ui, l)
}

#[test]
#[cfg_attr(
    miri,
    ignore = "530 s sous Miri même réduit à six pas ; sur l'hôte, 400 pas ; sous Miri, effects_are_declared_and_never_change_a_pixel"
)]
fn partial_renders_equal_full_renders() {
    let env = Env::new();
    // Sous Miri, une fenêtre d'une tuile : les mêmes chemins, peu de pixels.
    let sizes: [(u32, u32); 2] = if cfg!(miri) {
        [(230, 330), (390, 330)]
    } else {
        [(W, H), (700, 560)]
    };
    let (mut w, mut h) = sizes[0];
    let (mut ui, l) = with_logos(&env, desk(), w, h);
    let mut r = env.renderer(W, H, Theme::Light);
    r.draw_all(&ui);
    let mut rng = Rng::from_env(0x1a0c_e001);
    for step in 0..if cfg!(miri) { 6 } else { 400 } {
        let rect = ui.rect(l).unwrap();
        let p = Point::new(
            rng.range_i32(rect.x0() - 10, rect.x1() + 10),
            rng.range_i32(rect.y0() - 10, rect.y1() + 10),
        );
        let input = match rng.below(12) {
            0 | 1 => Input::PointerMove(p),
            2 => Input::PointerDown(p, Mouse::Primary),
            3 => Input::PointerUp(p, Mouse::Primary),
            4 => Input::Wheel {
                at: p,
                dx: 0,
                dy: rng.range_i32(-200, 200),
            },
            5 | 6 => Input::KeyDown(
                [
                    Key::Up,
                    Key::Down,
                    Key::Left,
                    Key::Right,
                    Key::PageDown,
                    Key::PageUp,
                    Key::Home,
                    Key::End,
                    Key::Tab,
                    Key::Enter,
                ][rng.below(10) as usize],
                Mods::NONE,
            ),
            7 | 8 => Input::Text(['g', 'e', 'é', 'a', 'z', ' ', 'R'][rng.below(7) as usize]),
            9 => Input::KeyDown(Key::Backspace, Mods::NONE),
            10 => Input::KeyDown(Key::Escape, Mods::NONE),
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
        // Un Échap sur une recherche vide demande la fermeture : l'appelant
        // l'a vue, le lanceur reste (il n'y a pas d'état à garder).
        let _ = actions(&mut ui);
        if ui.focused() != Some(l) {
            let mut work = ui.default_work();
            ui.set_focus(Some(l), true, &mut work).unwrap();
        }
        frame(&mut ui, w, h);
        r.draw(&mut ui);
        if !cfg!(miri) && step % 50 == 49 {
            assert_eq!(r.diff_whole(&ui, Size::new(w, h)), 0, "pas {step}");
        }
        assert_eq!(ui.display_list(l).unwrap().dropped(), 0);
    }
    assert_eq!(
        r.diff_whole(&ui, Size::new(w, h)),
        0,
        "rendu partiel = rendu entier"
    );
}

#[test]
fn a_steady_launcher_does_not_allocate() {
    let env = Env::new();
    let (w, h) = if cfg!(miri) { (390, 500) } else { (W, H) };
    let (mut ui, l) = setup(&env, desk(), w, h);
    let wells = wells(&ui, l);
    let round = |ui: &mut Ui<'_, '_>| {
        for well in wells.iter().take(if cfg!(miri) { 2 } else { 12 }) {
            send(ui, Input::PointerMove(center(*well)));
            frame(ui, w, h);
        }
        // Sous Miri, la fenêtre ne porte que quatre tuiles : Fin et Début
        // changeraient de page, donc de textes à mettre en forme.
        let keys: &[Key] = if cfg!(miri) {
            &[Key::Right, Key::Down, Key::Left, Key::Up]
        } else {
            &[
                Key::Right,
                Key::Down,
                Key::Left,
                Key::Up,
                Key::End,
                Key::Home,
            ]
        };
        for &k in keys {
            send(ui, Input::KeyDown(k, Mods::NONE));
            frame(ui, w, h);
        }
        send(ui, Input::PointerLeave);
        frame(ui, w, h);
    };
    round(&mut ui);
    round(&mut ui);
    let a = ui.allocations();
    for _ in 0..if cfg!(miri) { 1 } else { 5 } {
        round(&mut ui);
    }
    assert_eq!(ui.allocations(), a, "régime établi sans allocation");
}

/// Planche : la grille (curseur, focus, survol), une recherche, aucun
/// résultat, aucune application.
fn planche(env: &Env, theme: Theme) -> jaspe_testkit::Pnm {
    let (w, h) = (W, 600);
    let shot = |apps: Apps, script: &dyn Fn(&mut Ui<'_, 'static>, WidgetId)| {
        let (mut ui, l) = with_logos(env, apps, w, h);
        script(&mut ui, l);
        frame(&mut ui, w, h);
        let mut rd = env.renderer(w, h, theme);
        rd.draw_all(&ui);
        common::Shot::crop(&rd, ui.rect(l).unwrap())
    };
    let grid = shot(desk(), &|ui, l| {
        for _ in 0..3 {
            key(ui, Key::Right);
        }
        frame(ui, w, h);
        let w = wells(ui, l);
        send(ui, Input::PointerMove(center(w[9])));
    });
    let search = shot(desk(), &|ui, _| type_text(ui, "ge"));
    let none = shot(desk(), &|ui, _| type_text(ui, "zzz"));
    let empty = shot(Apps(Vec::new()), &|_, _| {});
    let pages = shot(many(50), &|ui, _| key(ui, Key::PageDown));
    common::snap_row(
        &[
            vec![grid],
            vec![search],
            vec![none],
            vec![empty],
            vec![pages],
        ],
        theme,
    )
}

#[test]
#[cfg_attr(
    miri,
    ignore = "planches : cinq écrans entiers par thème, trop lent sous Miri ; sous Miri, the_grid_follows_the_mockup_measures et effects_are_declared_and_never_change_a_pixel"
)]
fn launcher_sheets_match_their_digest() {
    let env = Env::new();
    assert_digest("lanceur_planche_sombre", &planche(&env, Theme::Dark));
    assert_digest("lanceur_planche_clair", &planche(&env, Theme::Light));
}
