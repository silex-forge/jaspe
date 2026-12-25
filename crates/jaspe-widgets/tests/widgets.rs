//! Widgets : comportement (souris, clavier, états), tailles et cibles de
//! la charte, dessin par état, planches de référence dans les deux thèmes.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::{Env, center, frame, send, snap_row};
use jaspe_geom::{Point, Rect};
use jaspe_testkit::assert_digest;
use jaspe_theme::{Theme, Token, font};
use jaspe_ui::{
    ActionKind, Axis, Button as Mouse, Dir, Input, Item, Key, Kind, Mods, Style, Ui, WidgetId,
};
use jaspe_widgets::{
    Button, ButtonKind, ButtonShape, CheckBox, Label, SLIDER_WIDTH, Slider, Switch,
};

fn items(ui: &Ui<'_, '_>, id: WidgetId) -> Vec<Item> {
    ui.display_list(id).unwrap().items().to_vec()
}

fn fill(ui: &Ui<'_, '_>, id: WidgetId) -> Token {
    match items(ui, id)[0] {
        Item::Pan { color, .. } => color,
        ref other => panic!("pas de fond : {other:?}"),
    }
}

fn has_ring(ui: &Ui<'_, '_>, id: WidgetId, token: Token) -> bool {
    items(ui, id)
        .iter()
        .any(|i| matches!(i, Item::PanRing { width: 2, color, .. } if *color == token))
}

#[test]
fn button_activates_by_click_space_and_enter() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Horizontal);
    let root = ui.root();
    let b = Button::add(&mut ui, root, "Ouvrir", ButtonKind::Normal, false).unwrap();
    let other = Button::add(&mut ui, root, "Fermer", ButtonKind::Normal, false).unwrap();
    frame(&mut ui, 300, 48);
    let c = center(ui.rect(b).unwrap());
    send(&mut ui, Input::PointerMove(c));
    send(&mut ui, Input::PointerDown(c, Mouse::Primary));
    send(&mut ui, Input::PointerUp(c, Mouse::Primary));
    send(&mut ui, Input::KeyDown(Key::Space, Mods::NONE));
    send(&mut ui, Input::KeyDown(Key::Enter, Mods::NONE));
    send(&mut ui, Input::KeyDown(Key::Escape, Mods::NONE));
    // Relâché hors du bouton : rien (on peut se raviser en glissant).
    send(&mut ui, Input::PointerDown(c, Mouse::Primary));
    send(&mut ui, Input::PointerMove(Point::new(c.x, c.y + 100)));
    send(
        &mut ui,
        Input::PointerUp(Point::new(c.x, c.y + 100), Mouse::Primary),
    );
    let acts: Vec<_> = ui.drain_actions().collect();
    assert_eq!(acts.len(), 3);
    assert!(
        acts.iter()
            .all(|a| a.id == b && a.kind == ActionKind::Activated)
    );
    // Inactif : ni clic ni clavier.
    ui.set_disabled(other, true).unwrap();
    frame(&mut ui, 300, 48);
    let c = center(ui.rect(other).unwrap());
    send(&mut ui, Input::PointerMove(c));
    send(&mut ui, Input::PointerDown(c, Mouse::Primary));
    send(&mut ui, Input::PointerUp(c, Mouse::Primary));
    assert_eq!(ui.drain_actions().count(), 0);
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
    assert_eq!(ui.focused(), Some(b), "le bouton inactif est sauté");
}

#[test]
fn button_states_follow_the_charter() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Horizontal);
    let root = ui.root();
    let b = Button::add(&mut ui, root, "Ouvrir", ButtonKind::Normal, false).unwrap();
    let p = Button::add(&mut ui, root, "Enregistrer", ButtonKind::Primary, false).unwrap();
    frame(&mut ui, 400, 48);
    assert_eq!(fill(&ui, b), Token::Champ);
    let c = center(ui.rect(b).unwrap());
    send(&mut ui, Input::PointerMove(c));
    frame(&mut ui, 400, 48);
    assert_eq!(fill(&ui, b), Token::Survol);
    send(&mut ui, Input::PointerDown(c, Mouse::Primary));
    frame(&mut ui, 400, 48);
    assert!(
        items(&ui, b).iter().any(|i| matches!(
            i,
            Item::PanRing {
                width: 1,
                color: Token::TexteDoux,
                ..
            }
        )),
        "pressé : contour texte_doux"
    );
    assert!(
        !has_ring(&ui, b, Token::Focus),
        "focus au pointeur : pas d'anneau"
    );
    send(&mut ui, Input::PointerUp(c, Mouse::Primary));
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
    frame(&mut ui, 400, 48);
    assert_eq!(ui.focused(), Some(p));
    assert_eq!(fill(&ui, p), Token::Accent);
    assert!(
        has_ring(&ui, p, Token::SurAccent),
        "principal : anneau sur_accent"
    );
    ui.set_disabled(b, true).unwrap();
    frame(&mut ui, 400, 48);
    assert!(items(&ui, b).iter().any(|i| matches!(
        i,
        Item::PanRing {
            width: 1,
            color: Token::Bordure,
            ..
        }
    )));
    assert!(items(&ui, b).iter().any(|i| matches!(
        i,
        Item::Text {
            color: Token::TexteInactif,
            ..
        }
    )));
}

#[test]
fn button_sizes_and_targets_follow_the_charter() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Horizontal);
    let root = ui.root();
    let short = Button::add(&mut ui, root, "OK", ButtonKind::Normal, false).unwrap();
    let compact = Button::add(&mut ui, root, "x", ButtonKind::Normal, true).unwrap();
    let long = Button::add(
        &mut ui,
        root,
        &"Réinitialiser ".repeat(20),
        ButtonKind::Destructive,
        false,
    )
    .unwrap();
    frame(&mut ui, 1200, 48);
    let r = ui.rect(short).unwrap();
    assert_eq!((r.width(), r.height()), (64, 32), "au moins 64 px de large");
    let r = ui.rect(compact).unwrap();
    assert_eq!(r.height(), 24);
    assert!(r.width() >= 24, "cible de 24 px au moins");
    let r = ui.rect(long).unwrap();
    assert_eq!(r.width(), 320, "au plus 320 px de large");
    let text = items(&ui, long)
        .into_iter()
        .find_map(|i| match i {
            Item::Text { origin, width, .. } => Some((origin, width)),
            _ => None,
        })
        .unwrap();
    assert!(text.1.is_some(), "texte élidé à la largeur");
    assert!(text.0.x >= r.x0() + 12);
}

#[test]
fn button_shapes_follow_the_charter() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Horizontal);
    let root = ui.root();
    let plain = Button::add(&mut ui, root, "Copier le lien", ButtonKind::Normal, false).unwrap();
    let with_icon = Button::build(
        &mut ui,
        root,
        "Copier le lien",
        ButtonKind::Normal,
        ButtonShape::Normal,
        Some("copy"),
    )
    .unwrap();
    let only = Button::build(
        &mut ui,
        root,
        "Rechercher",
        ButtonKind::Normal,
        ButtonShape::Icon,
        Some("search"),
    )
    .unwrap();
    let small = Button::build(
        &mut ui,
        root,
        "Actualiser",
        ButtonKind::Normal,
        ButtonShape::CompactIcon,
        Some("refresh"),
    )
    .unwrap();
    let flat = Button::build(
        &mut ui,
        root,
        "Remonter",
        ButtonKind::Flat,
        ButtonShape::Icon,
        Some("up"),
    )
    .unwrap();
    frame(&mut ui, 600, 48);
    // Barre d'outils : ni fond ni contour au repos, `survol` au survol.
    assert!(
        !items(&ui, flat)
            .iter()
            .any(|i| matches!(i, Item::Pan { .. } | Item::PanRing { .. }))
    );
    let c = center(ui.rect(flat).unwrap());
    send(&mut ui, Input::PointerMove(c));
    frame(&mut ui, 600, 48);
    assert_eq!(fill(&ui, flat), Token::Survol);
    assert!(
        !items(&ui, flat)
            .iter()
            .any(|i| matches!(i, Item::PanRing { .. }))
    );
    send(&mut ui, Input::PointerLeave);
    frame(&mut ui, 600, 48);
    let (p, i) = (ui.rect(plain).unwrap(), ui.rect(with_icon).unwrap());
    // À l'arrondi des bords près.
    assert!(
        i.width().abs_diff(p.width() + 24) <= 1,
        "icône de 16 et écart de 8 en plus : {p:?} {i:?}"
    );
    let l = items(&ui, with_icon);
    let icon_x = l
        .iter()
        .find_map(|it| match it {
            Item::Icon { origin, .. } => Some(origin.x),
            _ => None,
        })
        .unwrap();
    let text_x = l
        .iter()
        .find_map(|it| match it {
            Item::Text { origin, .. } => Some(origin.x),
            _ => None,
        })
        .unwrap();
    assert!(icon_x + 16 + 8 <= text_x, "icône au début, puis le texte");
    let r = ui.rect(only).unwrap();
    assert_eq!((r.width(), r.height()), (32, 32));
    assert!(
        !items(&ui, only)
            .iter()
            .any(|it| matches!(it, Item::Text { .. })),
        "icône seule : pas de texte"
    );
    let r = ui.rect(small).unwrap();
    assert_eq!((r.width(), r.height()), (24, 24), "la cible minimale");
    let mut tree = String::new();
    ui.write_tree(&mut tree).unwrap();
    assert!(
        tree.contains("button \"Rechercher\""),
        "le libellé nomme le bouton à icône seule : {tree}"
    );
    // Droite-à-gauche : l'icône passe après le texte (à droite).
    ui.set_direction(Dir::Rtl);
    frame(&mut ui, 600, 48);
    let l = items(&ui, with_icon);
    let icon_x = l
        .iter()
        .find_map(|it| match it {
            Item::Icon { origin, .. } => Some(origin.x),
            _ => None,
        })
        .unwrap();
    let text_x = l
        .iter()
        .find_map(|it| match it {
            Item::Text { origin, .. } => Some(origin.x),
            _ => None,
        })
        .unwrap();
    assert!(text_x < icon_x);
}

#[test]
fn large_button_fills_the_width_and_wraps() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let short = Button::build(
        &mut ui,
        root,
        "Tant que l'application est ouverte",
        ButtonKind::Normal,
        ButtonShape::Large,
        None,
    )
    .unwrap();
    let long = Button::build(
        &mut ui,
        root,
        &"Toujours, même après un redémarrage ".repeat(4),
        ButtonKind::Normal,
        ButtonShape::Large,
        None,
    )
    .unwrap();
    frame(&mut ui, 400, 400);
    let r = ui.rect(short).unwrap();
    assert_eq!(r.width(), 400 - 16, "pleine largeur");
    assert_eq!(r.height(), 40);
    let r = ui.rect(long).unwrap();
    assert!(r.height() > 40, "le texte long passe à la ligne : {r:?}");
    let lines = items(&ui, long)
        .iter()
        .find_map(|it| match it {
            Item::Text { lines, .. } => Some(*lines),
            _ => None,
        })
        .unwrap();
    assert_eq!(lines, 0, "sans limite de lignes");
}

#[test]
fn checkbox_toggles_and_reports_its_state() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let c = CheckBox::add(&mut ui, root, "Supprimer aussi les données", false).unwrap();
    frame(&mut ui, 400, 100);
    let r = ui.rect(c).unwrap();
    assert!(r.height() >= 32 && r.width() >= 24);
    // Un clic sur le libellé coche : toute la rangée est la cible.
    let on_label = Point::new(r.x1() - 20, r.y0() + 16);
    send(&mut ui, Input::PointerMove(on_label));
    send(&mut ui, Input::PointerDown(on_label, Mouse::Primary));
    send(&mut ui, Input::PointerUp(on_label, Mouse::Primary));
    send(&mut ui, Input::KeyDown(Key::Space, Mods::NONE));
    send(&mut ui, Input::KeyDown(Key::Space, Mods::NONE));
    let acts: Vec<_> = ui.drain_actions().map(|a| a.kind).collect();
    assert_eq!(
        acts,
        [
            ActionKind::Toggled(true),
            ActionKind::Toggled(false),
            ActionKind::Toggled(true)
        ]
    );
    assert!(ui.get::<CheckBox>(c).unwrap().is_checked());
    frame(&mut ui, 400, 100);
    let l = items(&ui, c);
    assert!(
        matches!(
            l[0],
            Item::Pan {
                color: Token::Encre,
                ..
            }
        ),
        "cochée : boîte encre"
    );
    assert!(
        l.iter().any(|i| matches!(
            i,
            Item::Icon {
                line: Some(Token::Champ),
                ..
            }
        )),
        "coche au trait champ"
    );
    let mut s = String::new();
    ui.write_tree(&mut s).unwrap();
    assert!(
        s.contains("checkbox \"Supprimer aussi les données\" enabled checked focused"),
        "{s}"
    );
    // Droite-à-gauche : la boîte passe à la fin physique (à droite).
    ui.set_direction(Dir::Rtl);
    frame(&mut ui, 400, 100);
    let r = ui.rect(c).unwrap();
    let Item::Pan { rect: boite, .. } = items(&ui, c)[0] else {
        panic!()
    };
    assert_eq!(boite.x1(), r.x1());
}

#[test]
fn switch_chooses_by_pointer_and_visual_arrows() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Horizontal);
    let root = ui.root();
    let mut work = ui.default_work();
    let s = Switch::add(&mut ui, root, "Arrêté", "En marche", false, &mut work).unwrap();
    frame(&mut ui, 400, 48);
    let r = ui.rect(s).unwrap();
    assert_eq!(r.height(), 32);
    // Clic sur « En marche » (à droite en gauche-à-droite).
    let right = Point::new(r.x1() - 10, r.y0() + 16);
    send(&mut ui, Input::PointerMove(right));
    send(&mut ui, Input::PointerDown(right, Mouse::Primary));
    send(&mut ui, Input::PointerUp(right, Mouse::Primary));
    assert!(ui.get::<Switch>(s).unwrap().is_on());
    let st = frame(&mut ui, 400, 48);
    assert!(!st.laid_out, "choisir ne change pas la taille");
    assert_eq!(ui.rect(s), Some(r));
    send(&mut ui, Input::KeyDown(Key::Left, Mods::NONE));
    assert!(!ui.get::<Switch>(s).unwrap().is_on());
    // En droite-à-gauche, « En marche » est à gauche : flèche gauche.
    ui.set_direction(Dir::Rtl);
    frame(&mut ui, 400, 48);
    send(&mut ui, Input::KeyDown(Key::Left, Mods::NONE));
    assert!(ui.get::<Switch>(s).unwrap().is_on());
    send(&mut ui, Input::KeyDown(Key::Space, Mods::NONE));
    assert!(!ui.get::<Switch>(s).unwrap().is_on());
    let acts: Vec<_> = ui.drain_actions().map(|a| a.kind).collect();
    assert_eq!(
        acts,
        [
            ActionKind::Toggled(true),
            ActionKind::Toggled(false),
            ActionKind::Toggled(true),
            ActionKind::Toggled(false)
        ]
    );
}

#[test]
fn a_form_is_fully_keyboard_navigable() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    Label::add(&mut ui, root, "Serveur SSH", font::CORPS_FORT, Token::Texte).unwrap();
    let mut work = ui.default_work();
    let sw = Switch::add(&mut ui, root, "Arrêté", "En marche", false, &mut work).unwrap();
    let cb = CheckBox::add(&mut ui, root, "Démarrer avec la session", false).unwrap();
    let row = ui
        .add(
            root,
            Style::new(Kind::Stack(Axis::Horizontal)),
            jaspe_ui::Group::default(),
        )
        .unwrap();
    let cancel = Button::add(&mut ui, row, "Annuler", ButtonKind::Normal, false).unwrap();
    let ok = Button::add(&mut ui, row, "Appliquer", ButtonKind::Primary, false).unwrap();
    frame(&mut ui, 400, 300);
    let mut order = vec![];
    for _ in 0..4 {
        send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
        order.push(ui.focused().unwrap());
    }
    assert_eq!(order, [sw, cb, cancel, ok]);
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::SHIFT));
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::SHIFT));
    send(&mut ui, Input::KeyDown(Key::Space, Mods::NONE));
    assert!(ui.get::<CheckBox>(cb).unwrap().is_checked());
    for id in [sw, cb, cancel, ok] {
        let r = ui.rect(id).unwrap();
        assert!(
            r.width() >= 24 && r.height() >= 24,
            "cible trop petite : {r:?}"
        );
    }
}

#[test]
fn steady_state_widgets_do_not_allocate() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Horizontal);
    let root = ui.root();
    let mut work = ui.default_work();
    let ids = [
        Button::add(&mut ui, root, "Ouvrir", ButtonKind::Normal, false).unwrap(),
        Button::add(&mut ui, root, "Appliquer", ButtonKind::Primary, false).unwrap(),
        CheckBox::add(&mut ui, root, "Cochée", true).unwrap(),
        Switch::add(&mut ui, root, "Arrêté", "En marche", true, &mut work).unwrap(),
    ];
    let mut r = env.renderer(600, 48, Theme::Dark);
    // Sous Miri, le bouton principal et l'interrupteur seulement (les deux
    // autres font les mêmes chemins : liste recopiée, texte gardé).
    let cycle = |ui: &mut Ui<'_, '_>, r: &mut common::Renderer| {
        for &id in &ids {
            let p = center(ui.rect(id).unwrap_or(Rect::EMPTY));
            for input in [
                Input::PointerMove(p),
                Input::KeyDown(Key::Tab, Mods::NONE),
                Input::PointerLeave,
            ] {
                send(ui, input);
                frame(ui, 600, 48);
                // Sous Miri, les dégâts s'accumulent et se dessinent une
                // fois à la fin (même rendu partiel, moins de pixels).
                if !cfg!(miri) {
                    r.draw(ui);
                }
            }
        }
    };
    frame(&mut ui, 600, 48);
    cycle(&mut ui, &mut r);
    let before = ui.allocations();
    for _ in 0..if cfg!(miri) { 1 } else { 20 } {
        cycle(&mut ui, &mut r);
    }
    assert_eq!(
        ui.allocations(),
        before,
        "aucune allocation en régime établi"
    );
    r.draw(&mut ui);
    assert!(r.equals_full(&ui), "rendu partiel = rendu entier");
}

/// Planche des boutons, cases et interrupteurs dans tous leurs états, à
/// comparer à `design/mockups/composants.html` (écarts : README des
/// captures).
fn planche(env: &Env, theme: Theme) -> jaspe_testkit::Pnm {
    use common::Script::{Disable, Down, Hover, Tab};
    let normal = |k: ButtonKind| {
        move |ui: &mut Ui<'_, '_>, p| Button::add(ui, p, "Ouvrir", k, false).unwrap()
    };
    let rows: Vec<Vec<common::Cell<'_>>> = vec![
        vec![
            (Box::new(normal(ButtonKind::Normal)), vec![]),
            (Box::new(normal(ButtonKind::Normal)), vec![Hover]),
            (Box::new(normal(ButtonKind::Normal)), vec![Down]),
            (Box::new(normal(ButtonKind::Normal)), vec![Tab]),
            (Box::new(normal(ButtonKind::Normal)), vec![Disable]),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::add(ui, p, "Fermer", ButtonKind::Normal, true).unwrap()
                }),
                vec![],
            ),
        ],
        vec![
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::add(ui, p, "Enregistrer", ButtonKind::Primary, false).unwrap()
                }),
                vec![],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::add(ui, p, "Enregistrer", ButtonKind::Primary, false).unwrap()
                }),
                vec![Hover],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::add(ui, p, "Enregistrer", ButtonKind::Primary, false).unwrap()
                }),
                vec![Tab],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::add(ui, p, "Supprimer", ButtonKind::Danger, false).unwrap()
                }),
                vec![],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::add(ui, p, "Réinitialiser…", ButtonKind::Destructive, false).unwrap()
                }),
                vec![],
            ),
        ],
        vec![
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::build(
                        ui,
                        p,
                        "Copier",
                        ButtonKind::Normal,
                        ButtonShape::Normal,
                        Some("copy"),
                    )
                    .unwrap()
                }),
                vec![],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::build(
                        ui,
                        p,
                        "Réinitialiser…",
                        ButtonKind::Destructive,
                        ButtonShape::Normal,
                        Some("undo"),
                    )
                    .unwrap()
                }),
                vec![],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::build(
                        ui,
                        p,
                        "Rechercher",
                        ButtonKind::Normal,
                        ButtonShape::Icon,
                        Some("search"),
                    )
                    .unwrap()
                }),
                vec![],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::build(
                        ui,
                        p,
                        "Actualiser",
                        ButtonKind::Normal,
                        ButtonShape::CompactIcon,
                        Some("refresh"),
                    )
                    .unwrap()
                }),
                vec![Tab],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::add(
                        ui,
                        p,
                        "Ouvrir notes-de-reunion-du-comité-de-pilotage.txt",
                        ButtonKind::Normal,
                        false,
                    )
                    .unwrap()
                }),
                vec![],
            ),
        ],
        vec![
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::build(
                        ui,
                        p,
                        "Précédent",
                        ButtonKind::Flat,
                        ButtonShape::Icon,
                        Some("left"),
                    )
                    .unwrap()
                }),
                vec![],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::build(
                        ui,
                        p,
                        "Remonter",
                        ButtonKind::Flat,
                        ButtonShape::Icon,
                        Some("up"),
                    )
                    .unwrap()
                }),
                vec![Hover],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::build(
                        ui,
                        p,
                        "Actualiser",
                        ButtonKind::Flat,
                        ButtonShape::Icon,
                        Some("refresh"),
                    )
                    .unwrap()
                }),
                vec![Tab],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::build(
                        ui,
                        p,
                        "Suivant",
                        ButtonKind::Flat,
                        ButtonShape::Icon,
                        Some("right"),
                    )
                    .unwrap()
                }),
                vec![Disable],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    Button::build(
                        ui,
                        p,
                        "Tant que l'application est ouverte",
                        ButtonKind::Normal,
                        ButtonShape::Large,
                        None,
                    )
                    .unwrap()
                }),
                vec![],
            ),
        ],
        vec![
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| CheckBox::add(ui, p, "Repos", false).unwrap()),
                vec![],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| CheckBox::add(ui, p, "Cochée", true).unwrap()),
                vec![],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| CheckBox::add(ui, p, "Focus", false).unwrap()),
                vec![Tab],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| CheckBox::add(ui, p, "Inactive", false).unwrap()),
                vec![Disable],
            ),
        ],
        vec![
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    let mut w = ui.default_work();
                    Switch::add(ui, p, "Arrêté", "En marche", false, &mut w).unwrap()
                }),
                vec![],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    let mut w = ui.default_work();
                    Switch::add(ui, p, "Arrêté", "En marche", true, &mut w).unwrap()
                }),
                vec![Tab],
            ),
            (
                Box::new(|ui: &mut Ui<'_, '_>, p| {
                    let mut w = ui.default_work();
                    Switch::add(ui, p, "Arrêté", "En marche", false, &mut w).unwrap()
                }),
                vec![common::Script::HoverEnd],
            ),
        ],
    ];
    let shots: Vec<Vec<_>> = rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|(build, script)| env.snap(theme, build.as_ref(), script))
                .collect()
        })
        .collect();
    snap_row(&shots, theme)
}

#[test]
#[cfg_attr(
    miri,
    ignore = "planches : rendu entier trop lent sous Miri, couvert par les autres tests"
)]
fn planches_match_their_digest() {
    let env = Env::new();
    assert_digest("widgets_planche_galet_sombre", &planche(&env, Theme::Dark));
    assert_digest("widgets_planche_galet_clair", &planche(&env, Theme::Light));
}

/// M8 : Espace et Entrée n'activent un bouton, une case ou l'interrupteur
/// que sans Ctrl, Alt ni touche système (Ctrl+Entrée est un raccourci de
/// l'application) ; Maj ne compte pas.
#[test]
fn activation_keys_ignore_shortcut_modifiers() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let b = Button::add(&mut ui, root, "Ouvrir", ButtonKind::Normal, false).unwrap();
    let c = CheckBox::add(&mut ui, root, "Masqués", false).unwrap();
    let mut work = ui.default_work();
    let s = Switch::add(&mut ui, root, "Arrêté", "En marche", false, &mut work).unwrap();
    frame(&mut ui, 300, 200);
    let shortcut = [
        Mods::CTRL,
        Mods {
            alt: true,
            ..Mods::NONE
        },
        Mods {
            logo: true,
            ..Mods::NONE
        },
    ];
    for id in [b, c, s] {
        let mut work = ui.default_work();
        ui.set_focus(Some(id), true, &mut work).unwrap();
        for m in shortcut {
            send(&mut ui, Input::KeyDown(Key::Space, m));
            send(&mut ui, Input::KeyDown(Key::Enter, m));
        }
        assert_eq!(ui.drain_actions().count(), 0, "{id:?}");
        send(&mut ui, Input::KeyDown(Key::Space, Mods::SHIFT));
        assert_eq!(ui.drain_actions().count(), 1, "{id:?} : Maj+Espace");
    }
}

/// Luminance relative de WCAG 2.
fn luminance(c: jaspe_theme::Rgb) -> f64 {
    let lin = |v: u8| {
        let x = f64::from(v) / 255.0;
        if x <= 0.040_45 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

fn contrast(a: jaspe_theme::Rgb, b: jaspe_theme::Rgb) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// M5 : l'anneau de focus de chaque sorte de bouton se voit sur son fond
/// (3:1 au moins, WCAG 1.4.11), dans les douze palettes. La maquette
/// donne `focus` au bouton danger : 1,03:1 à 1,49:1 sur `danger`, invisible ;
/// le bouton danger prend `sur_danger` comme le principal prend
/// `sur_accent` (écart listé dans `design/captures/widgets/README.md`).
#[test]
fn focus_ring_is_visible_on_every_button_kind_and_palette() {
    use jaspe_theme::{Scheme, Theme as T, app_palette};
    let env = Env::new();
    let mut ui = env.ui(Axis::Horizontal);
    let root = ui.root();
    let kinds = [
        ButtonKind::Normal,
        ButtonKind::Primary,
        ButtonKind::Danger,
        ButtonKind::Destructive,
        ButtonKind::Flat,
    ];
    let ids: Vec<_> = kinds
        .iter()
        .map(|&k| Button::add(&mut ui, root, "Supprimer", k, false).unwrap())
        .collect();
    frame(&mut ui, 900, 48);
    for (&id, kind) in ids.iter().zip(kinds) {
        let mut work = ui.default_work();
        ui.set_focus(Some(id), true, &mut work).unwrap();
        frame(&mut ui, 900, 48);
        let list = items(&ui, id);
        let ring = list
            .iter()
            .find_map(|i| match i {
                Item::PanRing {
                    width: 2, color, ..
                } => Some(*color),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{kind:?} : pas d'anneau"));
        // Fond sous l'anneau : le premier aplat du bouton, ou la surface
        // pour un bouton sans fond au repos.
        let fill = list
            .iter()
            .find_map(|i| match i {
                Item::Pan { color, .. } => Some(*color),
                _ => None,
            })
            .unwrap_or(Token::Surface);
        for scheme in Scheme::ALL {
            for theme in T::ALL {
                let p = app_palette(scheme, theme);
                let c = contrast(p.get(ring), p.get(fill));
                assert!(
                    c >= 3.0,
                    "{kind:?} {scheme:?} {theme:?} : anneau {ring:?} sur {fill:?} = {c:.2}:1"
                );
            }
        }
    }
}

/// Le curseur : chaque pas traversé est signalé pendant le glissement, la
/// valeur ne sort jamais des bornes, et le clavier fait tout.
#[test]
fn slider_reports_each_step_while_dragged_and_by_keyboard() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Horizontal);
    let root = ui.root();
    let s = Slider::add(&mut ui, root, "Vitesse", (50, 300), 25, 100).unwrap();
    frame(&mut ui, 400, 48);
    let r = ui.rect(s).unwrap();
    assert_eq!((r.width() as i32, r.height()), (SLIDER_WIDTH, 32));
    let value = |ui: &Ui<'_, '_>| ui.get::<Slider>(s).unwrap().value();
    let y = r.y0() + 16;
    assert_eq!(value(&ui), 100);
    // Presser la poignée ne change rien ; glisser loin à droite, le plus.
    let thumb = r.x0() + 184 * 2 / 10 + 8;
    send(&mut ui, Input::PointerMove(Point::new(thumb, y)));
    send(
        &mut ui,
        Input::PointerDown(Point::new(thumb, y), Mouse::Primary),
    );
    assert_eq!(ui.drain_actions().count(), 0);
    for x in thumb..=r.x1() + 500 {
        send(&mut ui, Input::PointerMove(Point::new(x, y + 90)));
    }
    let seen: Vec<_> = ui.drain_actions().map(|a| a.kind).collect();
    let steps: Vec<_> = (5..=12).map(|k| ActionKind::Valued(k * 25)).collect();
    assert_eq!(seen, steps, "chaque pas une fois, bouton tenu");
    send(
        &mut ui,
        Input::PointerUp(Point::new(r.x1() + 500, y), Mouse::Primary),
    );
    send(&mut ui, Input::PointerMove(Point::new(r.x0(), y)));
    assert_eq!(value(&ui), 300, "relâché : le survol ne règle rien");
    let press = |ui: &mut Ui<'_, '_>, key| {
        send(ui, Input::KeyDown(key, Mods::NONE));
        value(ui)
    };
    assert_eq!(press(&mut ui, Key::Right), 300);
    assert_eq!(press(&mut ui, Key::Left), 275);
    assert_eq!(press(&mut ui, Key::Down), 250);
    assert_eq!(press(&mut ui, Key::Up), 275);
    assert_eq!(press(&mut ui, Key::PageDown), 250);
    assert_eq!(press(&mut ui, Key::PageUp), 275);
    assert_eq!(press(&mut ui, Key::Home), 50);
    assert_eq!(press(&mut ui, Key::Left), 50);
    assert_eq!(press(&mut ui, Key::End), 300);
    // En droite-à-gauche, tout est en miroir.
    ui.set_direction(Dir::Rtl);
    let st = frame(&mut ui, 400, 48);
    assert!(!st.laid_out);
    assert_eq!(press(&mut ui, Key::Right), 275);
    let r = ui.rect(s).unwrap();
    let right = Point::new(r.x1() - 2, y);
    send(&mut ui, Input::PointerDown(right, Mouse::Primary));
    assert_eq!(value(&ui), 50);
}

/// Bornes serrées ou fautives : ni panique ni valeur hors d'elles.
#[test]
fn slider_survives_odd_ranges() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    for (range, step, value, want) in [
        ((5, 5), 1, 9, 5),
        ((9, 1), 0, 4, 9),
        ((1, 10), 1, i64::MAX, 10),
        ((1, 10), 4, 10, 9),
    ] {
        let s = Slider::add(&mut ui, root, "x", range, step, value).unwrap();
        assert_eq!(ui.get::<Slider>(s).unwrap().value(), want);
        frame(&mut ui, 400, 200);
        let p = center(ui.rect(s).unwrap());
        send(&mut ui, Input::PointerDown(p, Mouse::Primary));
        send(&mut ui, Input::PointerUp(p, Mouse::Primary));
    }
}
