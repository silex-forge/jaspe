//! Barre d'onglets (charte 6.7) : mesures, onglet actif, survol, fermeture,
//! clavier, rétrécissement jusqu'à 64 px puis débordement, droite-à-gauche,
//! bornes, rendu partiel, planches.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]

mod common;

use common::{Env, center, frame, send};
use jaspe_geom::{Point, Rect, Size};
use jaspe_icons::IconSize;
use jaspe_testkit::assert_digest;
use jaspe_theme::{Theme, Token};
use jaspe_ui::{
    Action, ActionKind, Axis, Button as Mouse, Dir, Edges, Input, Item, Key, Kind, Mods, Reply,
    Space, Style, Ui, UiError, WidgetId,
};
use jaspe_widgets::{MAX_TABS, Tabs};

const W: u32 = 480;
const H: u32 = 64;

/// Interface sans marge : la barre occupe toute la largeur de la fenêtre.
fn bare(env: &Env) -> Ui<'_, 'static> {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let style = Style {
        padding: Edges::all(Space::Zero),
        ..Style::new(Kind::Stack(Axis::Vertical))
    };
    ui.set_style(root, style).unwrap();
    ui
}

fn setup<'e>(env: &'e Env, labels: &[&str], closable: bool, w: u32) -> (Ui<'e, 'static>, WidgetId) {
    let mut ui = bare(env);
    let root = ui.root();
    let t = Tabs::add(&mut ui, root, closable).unwrap();
    let mut work = ui.default_work();
    for l in labels {
        Tabs::push(&mut ui, t, l, &mut work).unwrap();
    }
    frame(&mut ui, w, H);
    (ui, t)
}

fn items(ui: &Ui<'_, '_>, t: WidgetId) -> Vec<Item> {
    ui.display_list(t).unwrap().items().to_vec()
}

fn actions(ui: &mut Ui<'_, '_>) -> Vec<ActionKind> {
    ui.drain_actions().map(|a: Action| a.kind).collect()
}

fn tab(ui: &Ui<'_, '_>, t: WidgetId, i: usize) -> Option<Rect> {
    let bar = ui.rect(t).unwrap();
    ui.get::<Tabs>(t).unwrap().tab_rect(bar, ui.direction(), i)
}

fn more(ui: &Ui<'_, '_>, t: WidgetId) -> Option<Rect> {
    let bar = ui.rect(t).unwrap();
    ui.get::<Tabs>(t).unwrap().more_rect(bar, ui.direction())
}

fn active(ui: &Ui<'_, '_>, t: WidgetId) -> usize {
    ui.get::<Tabs>(t).unwrap().active()
}

fn set_active(ui: &mut Ui<'_, '_>, t: WidgetId, i: usize) {
    ui.update::<Tabs, _>(t, |x, _| {
        x.set_active(i);
        (Reply::REPAINT, ())
    })
    .unwrap();
}

fn rects(ui: &Ui<'_, '_>, t: WidgetId, color: Token) -> Vec<Rect> {
    items(ui, t)
        .iter()
        .filter_map(|i| match *i {
            Item::Rect { rect, color: c } if c == color => Some(rect),
            _ => None,
        })
        .collect()
}

fn widths(ui: &Ui<'_, '_>, t: WidgetId, n: usize) -> Vec<i32> {
    (0..n)
        .map(|i| tab(ui, t, i).map_or(0, |r| r.width() as i32))
        .collect()
}

#[test]
fn the_bar_follows_the_charter_measures() {
    let env = Env::new();
    let (ui, t) = setup(&env, &["Un", "Journal du système", "Trois"], false, W);
    let bar = ui.rect(t).unwrap();
    assert_eq!(
        (bar.width(), bar.height()),
        (W, 32),
        "32 px, toute la largeur"
    );
    // Fond `systeme`, filet `bordure` de 1 px en bas.
    assert_eq!(
        items(&ui, t)[..2],
        [
            Item::Rect {
                rect: bar,
                color: Token::Systeme,
            },
            Item::Rect {
                rect: Rect::from_ltrb(bar.x0(), bar.y1() - 1, bar.x1(), bar.y1()),
                color: Token::Bordure,
            },
        ]
    );
    // Les onglets se suivent depuis le début ; un libellé court donne le
    // minimum de 64 px, un long sa largeur (marges de 12 px, filet de 1 px).
    let w = widths(&ui, t, 3);
    assert_eq!(w[0], 64, "minimum");
    assert!(w[1] > 64 && w[1] <= 240, "{w:?}");
    let first = tab(&ui, t, 0).unwrap();
    let second = tab(&ui, t, 1).unwrap();
    assert_eq!(
        (first.x0(), first.y0(), first.y1()),
        (0, bar.y0(), bar.y1())
    );
    assert_eq!(second.x0(), first.x1());
    // Actif (le premier) : fond `surface` sur toute la hauteur, filet du bas
    // couvert, arête `encre` de 2 px en haut ; séparateur `bordure` côté fin.
    let body = Rect::from_ltrb(first.x0(), first.y0(), first.x1() - 1, first.y1());
    assert_eq!(rects(&ui, t, Token::Surface), [body]);
    assert_eq!(
        rects(&ui, t, Token::Encre),
        [Rect::from_ltrb(
            body.x0(),
            body.y0(),
            body.x1(),
            body.y0() + 2
        )]
    );
    let seps: Vec<Rect> = rects(&ui, t, Token::Bordure)[1..].to_vec();
    assert_eq!(seps.len(), 3, "un séparateur par onglet");
    assert_eq!(
        seps[0],
        Rect::from_ltrb(first.x1() - 1, first.y0(), first.x1(), first.y1())
    );
    assert_eq!(
        seps[1],
        Rect::from_ltrb(second.x1() - 1, second.y0(), second.x1(), second.y1() - 1),
        "sous un onglet inactif, le filet du bas reste"
    );
    // Textes : l'actif en 600 `texte`, les autres en 400 `texte_doux`.
    let inks: Vec<Token> = items(&ui, t)
        .iter()
        .filter_map(|i| match *i {
            Item::Text { color, .. } => Some(color),
            _ => None,
        })
        .collect();
    assert_eq!(inks, [Token::Texte, Token::TexteDoux, Token::TexteDoux]);
    let mut tree = String::new();
    ui.write_tree(&mut tree).unwrap();
    assert!(tree.contains("tabs \"Un\""), "{tree}");
}

#[test]
fn click_and_arrows_choose_a_tab() {
    let env = Env::new();
    let (mut ui, t) = setup(&env, &["Un", "Deux", "Trois"], false, W);
    let at = center(tab(&ui, t, 1).unwrap());
    send(&mut ui, Input::PointerDown(at, Mouse::Primary));
    assert!(actions(&mut ui).is_empty(), "rien à l'appui");
    send(&mut ui, Input::PointerUp(at, Mouse::Primary));
    assert_eq!(actions(&mut ui), [ActionKind::Selected(1)]);
    assert_eq!(active(&ui, t), 1);
    // L'onglet déjà actif ne signale rien.
    send(&mut ui, Input::PointerDown(at, Mouse::Primary));
    send(&mut ui, Input::PointerUp(at, Mouse::Primary));
    assert!(actions(&mut ui).is_empty());
    // Hors des onglets (place libre de la barre) : rien.
    let free = Point::new(W as i32 - 4, 16);
    send(&mut ui, Input::PointerDown(free, Mouse::Primary));
    send(&mut ui, Input::PointerUp(free, Mouse::Primary));
    assert!(actions(&mut ui).is_empty());
    assert_eq!(active(&ui, t), 1);
    // Clavier : un seul arrêt de tabulation, flèches sans boucle, Début, Fin.
    let mut work = ui.default_work();
    ui.set_focus(Some(t), true, &mut work).unwrap();
    let key = |ui: &mut Ui<'_, '_>, k: Key| send(ui, Input::KeyDown(k, Mods::NONE));
    key(&mut ui, Key::Right);
    assert_eq!(actions(&mut ui), [ActionKind::Selected(2)]);
    key(&mut ui, Key::Right);
    assert!(actions(&mut ui).is_empty(), "pas de boucle");
    assert_eq!(active(&ui, t), 2);
    key(&mut ui, Key::Home);
    assert_eq!(actions(&mut ui), [ActionKind::Selected(0)]);
    key(&mut ui, Key::Left);
    assert!(actions(&mut ui).is_empty());
    key(&mut ui, Key::End);
    assert_eq!(actions(&mut ui), [ActionKind::Selected(2)]);
    // Un raccourci d'application (Ctrl+flèche) n'est pas pour la barre.
    send(&mut ui, Input::KeyDown(Key::Left, Mods::CTRL));
    assert!(actions(&mut ui).is_empty());
    assert_eq!(active(&ui, t), 2);
    // Droite-à-gauche : la flèche gauche va vers la fin.
    ui.set_direction(Dir::Rtl);
    frame(&mut ui, W, H);
    key(&mut ui, Key::Right);
    assert_eq!(actions(&mut ui), [ActionKind::Selected(1)]);
    key(&mut ui, Key::Left);
    assert_eq!(actions(&mut ui), [ActionKind::Selected(2)]);
}

#[test]
fn right_to_left_mirrors_the_bar() {
    let env = Env::new();
    let (mut ui, t) = setup(&env, &["Un", "Deux"], true, W);
    let ltr = [tab(&ui, t, 0).unwrap(), tab(&ui, t, 1).unwrap()];
    ui.set_direction(Dir::Rtl);
    frame(&mut ui, W, H);
    let rtl = [tab(&ui, t, 0).unwrap(), tab(&ui, t, 1).unwrap()];
    let w = W as i32;
    for k in 0..2 {
        assert_eq!(
            (rtl[k].x0(), rtl[k].x1()),
            (w - ltr[k].x1(), w - ltr[k].x0()),
            "onglet {k}"
        );
    }
    // Séparateur côté fin : à gauche de l'onglet.
    let first = rtl[0];
    assert!(rects(&ui, t, Token::Bordure).contains(&Rect::from_ltrb(
        first.x0(),
        first.y0(),
        first.x0() + 1,
        first.y1()
    )));
    // La croix aussi passe côté fin.
    let close = ui
        .get::<Tabs>(t)
        .unwrap()
        .close_rect(ui.rect(t).unwrap(), Dir::Rtl, 0)
        .unwrap();
    assert_eq!(close.x0(), first.x0() + 1 + 4);
}

#[test]
fn the_cross_shows_on_the_active_or_hovered_tab_and_asks_to_close() {
    let env = Env::new();
    let (mut ui, t) = setup(&env, &["Un", "Deux", "Trois"], true, W);
    let crosses = |ui: &Ui<'_, '_>| -> Vec<(Point, Option<Token>)> {
        items(ui, t)
            .iter()
            .filter_map(|i| match *i {
                Item::Icon {
                    origin,
                    size: IconSize::S16,
                    line,
                    ..
                } => Some((origin, line)),
                _ => None,
            })
            .collect()
    };
    let bar = ui.rect(t).unwrap();
    let close = |ui: &Ui<'_, '_>, i: usize| {
        ui.get::<Tabs>(t)
            .unwrap()
            .close_rect(bar, Dir::Ltr, i)
            .unwrap()
    };
    // Au repos : seule la croix de l'onglet actif, cible de 24 px à 4 px du
    // filet, icône de 16 centrée, en `texte_doux`.
    let c0 = close(&ui, 0);
    let t0 = tab(&ui, t, 0).unwrap();
    assert_eq!((c0.width(), c0.height()), (24, 24));
    assert_eq!((c0.x1(), c0.y0()), (t0.x1() - 1 - 4, t0.y0() + 4));
    assert_eq!(
        crosses(&ui),
        [(Point::new(c0.x0() + 4, c0.y0() + 4), Some(Token::TexteDoux))]
    );
    // Survol d'un autre onglet : sa croix paraît ; sur la croix, elle passe
    // en `texte`.
    let t1 = tab(&ui, t, 1).unwrap();
    send(&mut ui, Input::PointerMove(Point::new(t1.x0() + 6, 16)));
    frame(&mut ui, W, H);
    assert_eq!(crosses(&ui).len(), 2);
    assert_eq!(
        rects(&ui, t, Token::Survol),
        [Rect::from_ltrb(t1.x0(), t1.y0(), t1.x1() - 1, t1.y1() - 1)]
    );
    let c1 = close(&ui, 1);
    send(&mut ui, Input::PointerMove(center(c1)));
    frame(&mut ui, W, H);
    assert_eq!(crosses(&ui)[1].1, Some(Token::Texte));
    // Un clic sur la croix demande la fermeture, sans choisir l'onglet.
    send(&mut ui, Input::PointerDown(center(c1), Mouse::Primary));
    send(&mut ui, Input::PointerUp(center(c1), Mouse::Primary));
    assert_eq!(actions(&mut ui), [ActionKind::CloseRequested(1)]);
    assert_eq!(active(&ui, t), 0);
    assert_eq!(ui.get::<Tabs>(t).unwrap().len(), 3, "l'appelant décide");
    // L'appelant retire l'onglet : les suivants reculent, l'actif reste.
    set_active(&mut ui, t, 2);
    Tabs::remove_tab(&mut ui, t, 1).unwrap();
    frame(&mut ui, W, H);
    assert_eq!((ui.get::<Tabs>(t).unwrap().len(), active(&ui, t)), (2, 1));
    // Retirer l'actif : le suivant prend sa place, ou le dernier.
    Tabs::remove_tab(&mut ui, t, 1).unwrap();
    assert_eq!((ui.get::<Tabs>(t).unwrap().len(), active(&ui, t)), (1, 0));
    assert_eq!(
        Tabs::remove_tab(&mut ui, t, 5),
        Err(UiError::UnknownWidget),
        "rang inconnu"
    );
    Tabs::remove_tab(&mut ui, t, 0).unwrap();
    frame(&mut ui, W, H);
    assert!(ui.get::<Tabs>(t).unwrap().is_empty());
    assert_eq!(items(&ui, t).len(), 2, "barre vide : fond et filet");
    // Sans fermeture : aucune croix, aucune cible.
    let (ui, t) = setup(&env, &["Un", "Deux"], false, W);
    assert!(crosses(&ui).is_empty());
    assert!(
        ui.get::<Tabs>(t)
            .unwrap()
            .close_rect(ui.rect(t).unwrap(), Dir::Ltr, 0)
            .is_none()
    );
}

/// Chaque mise en page de quatre longs libellés coûte cher sous Miri : le
/// cas est coupé en trois essais (large et moyen, très étroit, libellé
/// démesuré), qui couvrent ensemble exactement ce que couvrait un seul.
#[test]
fn tabs_shrink_to_the_minimum_and_the_active_one_keeps_its_label() {
    let env = Env::new();
    let long = "Journal du noyau de Silex";
    let labels = [long, long, long, long];
    // Large : chacun sa largeur naturelle.
    let (ui, t) = setup(&env, &labels, false, 1200);
    let natural = widths(&ui, t, 4);
    assert!(natural.iter().all(|&w| w == natural[1]), "{natural:?}");
    assert!(more(&ui, t).is_none());
    // L'actif est en 600 : au moins aussi large que les autres.
    let (ui, t) = setup(&env, &labels, false, 600);
    let w = widths(&ui, t, 4);
    assert!(w.iter().sum::<i32>() <= 600, "{w:?}");
    assert!(
        w[0] >= natural[0].min(240),
        "l'actif garde son libellé : {w:?}"
    );
    assert!(w[1] < natural[1] && w[1] >= 64, "{w:?}");
    assert_eq!((w[1], w[2]), (w[2], w[3]), "les autres partagent le reste");
    assert!(more(&ui, t).is_none(), "tout tient encore");
}

#[test]
fn the_active_tab_is_bounded_to_sixty_percent_of_a_very_narrow_bar() {
    let env = Env::new();
    let long = "Journal du noyau de Silex";
    let labels = [long, long, long, long];
    let (ui, t) = setup(&env, &labels, false, 300);
    let w = widths(&ui, t, 4);
    assert_eq!(w[0], 180, "60 % de 300 : {w:?}");
}

#[test]
fn a_label_longer_than_240_px_never_exceeds_240() {
    let env = Env::new();
    let huge = "Un libellé d'onglet vraiment beaucoup trop long pour tenir en entier";
    let (ui, t) = setup(&env, &[huge, huge], false, 1200);
    assert_eq!(widths(&ui, t, 2), [240, 240]);
}

#[test]
fn too_many_tabs_overflow_into_a_menu() {
    let env = Env::new();
    // Sous Miri, huit onglets : ils débordent encore, et chaque onglet
    // ajouté y coûtait plusieurs secondes de mise en page.
    let n = if cfg!(miri) { 8 } else { 12 };
    let names: Vec<String> = (0..n).map(|i| format!("Session {i}")).collect();
    let labels: Vec<&str> = names.iter().map(String::as_str).collect();
    let (mut ui, t) = setup(&env, &labels, false, 400);
    // 8 ou 12 onglets à 64 px ne tiennent pas dans 400 : bouton de débordement de
    // 32 px côté fin, et autant d'onglets que la place en laisse.
    let m = more(&ui, t).expect("bouton de débordement");
    assert_eq!((m.x0(), m.x1(), m.width()), (368, 400, 32));
    let shown: Vec<usize> = (0..n).filter(|&i| tab(&ui, t, i).is_some()).collect();
    assert!(shown.len() >= 4 && shown.len() < n, "{shown:?}");
    assert_eq!(shown[0], 0);
    let last = tab(&ui, t, *shown.last().unwrap()).unwrap();
    assert!(last.x1() <= m.x0(), "aucun onglet sous le bouton");
    assert!(
        shown[1..]
            .iter()
            .all(|&i| tab(&ui, t, i).unwrap().width() == 64)
    );
    // Choisir un onglet caché le montre, par le plus court déplacement.
    set_active(&mut ui, t, n - 1);
    frame(&mut ui, 400, H);
    let shown: Vec<usize> = (0..n).filter(|&i| tab(&ui, t, i).is_some()).collect();
    assert_eq!(*shown.last().unwrap(), n - 1, "{shown:?}");
    assert!(!shown.contains(&0));
    set_active(&mut ui, t, shown[0] - 1);
    frame(&mut ui, 400, H);
    let again: Vec<usize> = (0..n).filter(|&i| tab(&ui, t, i).is_some()).collect();
    assert_eq!(again[0], shown[0] - 1, "{again:?}");
    // Le bouton signale `Activated` ; le menu liste les onglets cachés dans
    // leur ordre, et rend le rang de l'élément choisi.
    send(&mut ui, Input::PointerDown(center(m), Mouse::Primary));
    send(&mut ui, Input::PointerUp(center(m), Mouse::Primary));
    assert_eq!(actions(&mut ui), [ActionKind::Activated]);
    let mut work = ui.default_work();
    let over = Tabs::open_overflow(&mut ui, t, true, &mut work).unwrap();
    let entries: Vec<WidgetId> = ui.children(over.menu()).collect();
    let hidden: Vec<usize> = (0..n).filter(|i| !again.contains(i)).collect();
    assert_eq!(entries.len(), hidden.len());
    assert_eq!(
        entries
            .iter()
            .map(|&e| over.tab(e).unwrap())
            .collect::<Vec<_>>(),
        hidden
    );
    assert_eq!(over.tab(t), None);
    frame(&mut ui, 400, H);
    let mut tree = String::new();
    ui.write_tree(&mut tree).unwrap();
    assert!(
        tree.contains(&format!("menuitem \"Session {}\"", hidden[0])),
        "{tree}"
    );
    // Sans débordement : pas de menu.
    let (mut ui, t) = setup(&env, &["Un"], false, 400);
    let mut work = ui.default_work();
    assert_eq!(
        Tabs::open_overflow(&mut ui, t, false, &mut work).err(),
        Some(UiError::UnknownWidget)
    );
}

#[test]
fn tabs_and_labels_are_bounded() {
    let env = Env::new();
    let (mut ui, t) = setup(&env, &[], false, W);
    let mut work = ui.default_work();
    for i in 0..MAX_TABS {
        work = ui.default_work();
        assert_eq!(Tabs::push(&mut ui, t, "x", &mut work), Ok(i));
    }
    let texts = ui.texts().bytes();
    assert_eq!(
        Tabs::push(&mut ui, t, "de trop", &mut work),
        Err(UiError::TooManyWidgets)
    );
    assert_eq!(ui.texts().bytes(), texts, "aucun texte laissé derrière");
    assert_eq!(ui.get::<Tabs>(t).unwrap().len(), MAX_TABS);
    // Un libellé hostile est coupé à la borne des noms, sur un caractère.
    let (mut ui, t) = setup(&env, &[], false, W);
    let mut work = ui.default_work();
    let hostile = "é".repeat(100_000);
    Tabs::push(&mut ui, t, &hostile, &mut work).unwrap();
    frame(&mut ui, W, H);
    assert_eq!(widths(&ui, t, 1), [240]);
    assert!(ui.texts().bytes() < 4096, "{}", ui.texts().bytes());
    // Un rang actif hors bornes est ramené au dernier.
    set_active(&mut ui, t, 99);
    assert_eq!(active(&ui, t), 0);
    // Retirer la barre rend ses textes.
    assert!(ui.texts().bytes() > 0);
    ui.remove(t).unwrap();
    assert_eq!(ui.texts().bytes(), 0);
}

#[test]
fn focus_ring_and_disabled_state() {
    let env = Env::new();
    let (mut ui, t) = setup(&env, &["Un", "Deux"], true, W);
    let ring = |ui: &Ui<'_, '_>| -> Vec<(Rect, u8, Token)> {
        items(ui, t)
            .iter()
            .filter_map(|i| match *i {
                Item::PanRing {
                    rect, width, color, ..
                } => Some((rect, width, color)),
                _ => None,
            })
            .collect()
    };
    assert!(ring(&ui).is_empty());
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
    frame(&mut ui, W, H);
    assert_eq!(ui.focused(), Some(t));
    let a = tab(&ui, t, 0).unwrap();
    assert_eq!(
        ring(&ui),
        [(
            Rect::from_ltrb(a.x0(), a.y0(), a.x1() - 1, a.y1()),
            2,
            Token::Focus
        )],
        "anneau de 2 px dans l'onglet actif"
    );
    ui.set_disabled(t, true).unwrap();
    frame(&mut ui, W, H);
    let inks: Vec<Token> = items(&ui, t)
        .iter()
        .filter_map(|i| match *i {
            Item::Text { color, .. } => Some(color),
            _ => None,
        })
        .collect();
    assert_eq!(inks, [Token::TexteInactif, Token::TexteInactif]);
    assert!(rects(&ui, t, Token::Encre).is_empty(), "plus d'arête");
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rend neuf écrans entiers, non mesuré sous Miri ; sur l'hôte ; sous Miri, click_and_arrows_choose_a_tab et the_cross_shows_on_the_active_or_hovered_tab_and_asks_to_close parcourent les mêmes chemins"
)]
fn partial_renders_equal_full_renders() {
    let env = Env::new();
    let names: Vec<String> = (0..9).map(|i| format!("Session {i}")).collect();
    let labels: Vec<&str> = names.iter().map(String::as_str).collect();
    let (mut ui, t) = setup(&env, &labels, true, W);
    let mut rd = env.renderer(W, H, Theme::Light);
    rd.draw_all(&ui);
    let at = |ui: &Ui<'_, '_>, i: usize| center(tab(ui, t, i).unwrap());
    let script: [&dyn Fn(&mut Ui<'_, 'static>); 8] = [
        &|ui| send(ui, Input::PointerMove(at(ui, 1))),
        &|ui| send(ui, Input::PointerDown(at(ui, 1), Mouse::Primary)),
        &|ui| send(ui, Input::PointerUp(at(ui, 1), Mouse::Primary)),
        &|ui| send(ui, Input::KeyDown(Key::Tab, Mods::NONE)),
        &|ui| send(ui, Input::KeyDown(Key::End, Mods::NONE)),
        &|ui| send(ui, Input::PointerLeave),
        &|ui| Tabs::remove_tab(ui, t, 8).unwrap(),
        &|ui| send(ui, Input::KeyDown(Key::Home, Mods::NONE)),
    ];
    for (k, step) in script.iter().enumerate() {
        step(&mut ui);
        let _ = actions(&mut ui);
        frame(&mut ui, W, H);
        rd.draw(&mut ui);
        assert_eq!(rd.diff_whole(&ui, Size::new(W, H)), 0, "pas {k}");
    }
}

/// Planche : repos, survol d'un inactif, focus au clavier, débordement,
/// droite-à-gauche, inactive.
fn planche(env: &Env, theme: Theme) -> jaspe_testkit::Pnm {
    let shot = |labels: &[&str], w: u32, script: &dyn Fn(&mut Ui<'_, 'static>, WidgetId)| {
        let (mut ui, t) = setup(env, labels, true, w);
        script(&mut ui, t);
        frame(&mut ui, w, H);
        let mut rd = env.renderer(w, H, theme);
        rd.draw_all(&ui);
        common::Shot::crop(&rd, ui.rect(t).unwrap().inset(4))
    };
    let three = ["Terminal", "Journal du système", "ssh silex"];
    let names: Vec<String> = (0..12).map(|i| format!("Session {i}")).collect();
    let many: Vec<&str> = names.iter().map(String::as_str).collect();
    let rest = shot(&three, 440, &|_, _| {});
    let hover = shot(&three, 440, &|ui, t| {
        let r = tab(ui, t, 1).unwrap();
        send(ui, Input::PointerMove(Point::new(r.x0() + 8, 16)));
    });
    let focus = shot(&three, 440, &|ui, t| {
        set_active(ui, t, 1);
        send(ui, Input::KeyDown(Key::Tab, Mods::NONE));
    });
    let overflow = shot(&many, 440, &|ui, t| set_active(ui, t, 3));
    let rtl = shot(&three, 440, &|ui, _| ui.set_direction(Dir::Rtl));
    let disabled = shot(&three, 440, &|ui, t| ui.set_disabled(t, true).unwrap());
    common::snap_row(
        &[
            vec![rest],
            vec![hover],
            vec![focus],
            vec![overflow],
            vec![rtl],
            vec![disabled],
        ],
        theme,
    )
}

#[test]
#[cfg_attr(
    miri,
    ignore = "planches : rend douze écrans entiers, non mesuré sous Miri ; sur l'hôte ; sous Miri, the_bar_follows_the_charter_measures et too_many_tabs_overflow_into_a_menu parcourent les mêmes chemins"
)]
fn tab_sheets_match_their_digest() {
    let env = Env::new();
    assert_digest("onglets_planche_sombre", &planche(&env, Theme::Dark));
    assert_digest("onglets_planche_clair", &planche(&env, Theme::Light));
}
