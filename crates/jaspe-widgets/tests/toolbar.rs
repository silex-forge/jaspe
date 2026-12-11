//! Barre d'outils (`.outils` de `design/mockups/fichiers.html`) : mesures,
//! un seul arrêt de tabulation parcouru aux flèches, états des boutons
//! d'outil, droite-à-gauche, contrastes, régime établi, planches.
#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]

mod common;

use common::{Env, center, frame, send};
use jaspe_geom::Rect;
use jaspe_testkit::assert_digest;
use jaspe_theme::{Scheme, Theme, Token, app_palette};
use jaspe_ui::{
    ActionKind, Axis, Button as Mouse, Dir, Input, Item, Key, Mods, Role, Ui, Widget, WidgetId,
};
use jaspe_widgets::{Button, ButtonKind, Separator, Toolbar};

const W: u32 = 640;
const H: u32 = 120;

/// La barre de `fichiers.html` : Précédent, Suivant (inactif), Dossier
/// parent, séparateur, espace, puis « Nouveau dossier » et « Plus
/// d'actions » au bout ; un bouton après la barre.
struct Bar<'e> {
    ui: Ui<'e, 'static>,
    bar: WidgetId,
    back: WidgetId,
    next: WidgetId,
    up: WidgetId,
    sep: WidgetId,
    new: WidgetId,
    more: WidgetId,
    after: WidgetId,
}

fn bar(env: &Env, dir: Dir) -> Bar<'_> {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let bar = Toolbar::add(&mut ui, root).unwrap();
    let back = Toolbar::add_directional_tool(&mut ui, bar, "left", "right", "Précédent").unwrap();
    let next = Toolbar::add_directional_tool(&mut ui, bar, "right", "left", "Suivant").unwrap();
    let up = Toolbar::add_tool(&mut ui, bar, "up", "Dossier parent").unwrap();
    let sep = Separator::add(&mut ui, bar).unwrap();
    Toolbar::add_space(&mut ui, bar).unwrap();
    let new = Button::add(&mut ui, bar, "Nouveau dossier", ButtonKind::Normal, false).unwrap();
    let more = Toolbar::add_tool(&mut ui, bar, "more", "Plus d'actions").unwrap();
    let after = Button::add(&mut ui, root, "Après", ButtonKind::Normal, false).unwrap();
    ui.set_disabled(next, true).unwrap();
    ui.set_direction(dir);
    frame(&mut ui, W, H);
    Bar {
        ui,
        bar,
        back,
        next,
        up,
        sep,
        new,
        more,
        after,
    }
}

fn key(ui: &mut Ui<'_, '_>, k: Key) -> Option<WidgetId> {
    send(ui, Input::KeyDown(k, Mods::NONE));
    frame(ui, W, H);
    ui.focused()
}

fn items(ui: &Ui<'_, '_>, id: WidgetId) -> Vec<Item> {
    ui.display_list(id).unwrap().items().to_vec()
}

#[test]
fn the_bar_follows_the_mockup_measures() {
    let env = Env::new();
    let b = bar(&env, Dir::Ltr);
    let r = b.ui.rect(b.bar).unwrap();
    // Pleine largeur (dans la marge de 8 px de la racine), 44 px.
    assert_eq!((r.width(), r.height()), (W - 16, 44));
    let at = |id| b.ui.rect(id).unwrap();
    // Marge de 8 px, boutons de 32 px centrés, écart de 4 px.
    assert_eq!(
        at(b.back),
        Rect::from_ltrb(r.x0() + 8, r.y0() + 6, r.x0() + 40, r.y0() + 38)
    );
    assert_eq!(at(b.next).x0(), r.x0() + 44);
    assert_eq!(at(b.up).x0(), r.x0() + 80);
    // Séparateur : filet de 1 × 20, 4 px de marge de chaque côté, après
    // l'écart.
    let sep = at(b.sep);
    assert_eq!((sep.width(), sep.height()), (9, 20));
    assert_eq!(sep.x0(), r.x0() + 112 + 4);
    assert_eq!(sep.y0(), r.y0() + 12);
    let s = Rect::from_ltrb(sep.x0() + 4, sep.y0(), sep.x0() + 5, sep.y1());
    // L'espace pousse la fin au bout, dans la marge de 8 px.
    assert_eq!(at(b.more).x1(), r.x1() - 8);
    assert_eq!(at(b.new).x1(), at(b.more).x0() - 4);
    // Fond `surface`, filet `bordure` de 1 px en bas.
    let list = items(&b.ui, b.bar);
    assert!(list.contains(&Item::Rect {
        rect: r,
        color: Token::Surface
    }));
    assert!(list.contains(&Item::Rect {
        rect: Rect::from_ltrb(r.x0(), r.y1() - 1, r.x1(), r.y1()),
        color: Token::Bordure
    }));
    assert!(items(&b.ui, b.sep).contains(&Item::Rect {
        rect: s,
        color: Token::Bordure
    }));
    // Arbre sémantique : la barre, ses boutons nommés, le séparateur.
    let mut tree = String::new();
    b.ui.write_tree(&mut tree).unwrap();
    assert!(tree.contains("toolbar"), "{tree}");
    assert!(tree.contains("button \"Dossier parent\""), "{tree}");
    assert!(tree.contains("separator"), "{tree}");
    assert_eq!(b.ui.get::<Toolbar>(b.bar).unwrap().role(), Role::ToolBar);
}

#[test]
fn right_to_left_mirrors_the_bar() {
    let env = Env::new();
    let b = bar(&env, Dir::Rtl);
    let r = b.ui.rect(b.bar).unwrap();
    let at = |id| b.ui.rect(id).unwrap();
    assert_eq!(at(b.back).x1(), r.x1() - 8);
    assert_eq!(at(b.next).x1(), r.x1() - 44);
    assert_eq!(at(b.more).x0(), r.x0() + 8);
    // Les flèches de sens s'inversent : « Précédent » pointe vers la
    // droite, la flèche « haut » ne change pas.
    let icon = |id| {
        items(&b.ui, id).iter().find_map(|i| match i {
            Item::Icon { icon, .. } => Some(*icon),
            _ => None,
        })
    };
    let ltr = bar(&env, Dir::Ltr);
    let icon_ltr = |id| {
        items(&ltr.ui, id).iter().find_map(|i| match i {
            Item::Icon { icon, .. } => Some(*icon),
            _ => None,
        })
    };
    assert_eq!(icon(b.back), icon_ltr(ltr.next));
    assert_eq!(icon(b.next), icon_ltr(ltr.back));
    assert_ne!(icon(b.back), icon_ltr(ltr.back));
    assert_eq!(icon(b.up), icon_ltr(ltr.up));
    // Le filet reste en bas, sur toute la largeur.
    assert!(items(&b.ui, b.bar).contains(&Item::Rect {
        rect: Rect::from_ltrb(r.x0(), r.y1() - 1, r.x1(), r.y1()),
        color: Token::Bordure
    }));
}

#[test]
fn the_bar_is_one_tab_stop_walked_by_the_arrows() {
    let env = Env::new();
    for dir in [Dir::Ltr, Dir::Rtl] {
        let mut b = bar(&env, dir);
        let (fwd, bwd) = match dir {
            Dir::Ltr => (Key::Right, Key::Left),
            Dir::Rtl => (Key::Left, Key::Right),
        };
        assert_eq!(key(&mut b.ui, Key::Tab), Some(b.back));
        assert!(b.ui.state(b.back).unwrap().focus_visible);
        assert_eq!(
            key(&mut b.ui, fwd),
            Some(b.up),
            "{dir:?} : l'inactif est sauté"
        );
        assert_eq!(
            key(&mut b.ui, fwd),
            Some(b.new),
            "{dir:?} : séparateur sauté"
        );
        assert_eq!(key(&mut b.ui, fwd), Some(b.more));
        assert_eq!(
            key(&mut b.ui, fwd),
            Some(b.more),
            "{dir:?} : pas de bouclage"
        );
        assert_eq!(key(&mut b.ui, Key::Home), Some(b.back));
        assert_eq!(key(&mut b.ui, Key::End), Some(b.more));
        assert_eq!(key(&mut b.ui, bwd), Some(b.new));
        assert_eq!(
            key(&mut b.ui, Key::Tab),
            Some(b.after),
            "{dir:?} : un seul arrêt"
        );
        send(&mut b.ui, Input::KeyDown(Key::Tab, Mods::SHIFT));
        assert_eq!(b.ui.focused(), Some(b.new), "{dir:?} : membre retenu");
        // Entrée active le bouton focalisé.
        b.ui.drain_actions().for_each(drop);
        send(&mut b.ui, Input::KeyDown(Key::Enter, Mods::NONE));
        let got: Vec<_> = b.ui.drain_actions().collect();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].id, got[0].kind), (b.new, ActionKind::Activated));
    }
}

#[test]
fn tool_states_follow_the_charter() {
    let env = Env::new();
    let mut b = bar(&env, Dir::Ltr);
    let fill = |ui: &Ui<'_, '_>, id| {
        items(ui, id).iter().find_map(|i| match i {
            Item::Pan { color, .. } => Some(*color),
            _ => None,
        })
    };
    let ring = |ui: &Ui<'_, '_>, id, w: u8| {
        items(ui, id).iter().find_map(|i| match i {
            Item::PanRing { width, color, .. } if *width == w => Some(*color),
            _ => None,
        })
    };
    let ink = |ui: &Ui<'_, '_>, id| {
        items(ui, id).iter().find_map(|i| match i {
            Item::Icon { line, .. } => *line,
            _ => None,
        })
    };
    // Repos : ni fond ni contour, icône `texte`.
    assert_eq!(fill(&b.ui, b.up), None);
    assert_eq!(ring(&b.ui, b.up, 1), None);
    assert_eq!(ink(&b.ui, b.up), Some(Token::Texte));
    // Survol : `survol`.
    let c = center(b.ui.rect(b.up).unwrap());
    send(&mut b.ui, Input::PointerMove(c));
    frame(&mut b.ui, W, H);
    assert_eq!(fill(&b.ui, b.up), Some(Token::Survol));
    assert_eq!(ring(&b.ui, b.up, 1), None);
    // Appui : `survol` et contour `texte_doux` de 1 px.
    send(&mut b.ui, Input::PointerDown(c, Mouse::Primary));
    frame(&mut b.ui, W, H);
    assert_eq!(fill(&b.ui, b.up), Some(Token::Survol));
    assert_eq!(ring(&b.ui, b.up, 1), Some(Token::TexteDoux));
    send(&mut b.ui, Input::PointerUp(c, Mouse::Primary));
    frame(&mut b.ui, W, H);
    let got: Vec<_> = b.ui.drain_actions().collect();
    assert_eq!(got.len(), 1, "relâché dedans : activé");
    assert_eq!(got[0].id, b.up);
    // Le clic focalise sans anneau ; l'anneau vient du clavier.
    assert_eq!(b.ui.focused(), Some(b.up));
    assert_eq!(ring(&b.ui, b.up, 2), None);
    send(&mut b.ui, Input::KeyDown(Key::Left, Mods::NONE));
    send(&mut b.ui, Input::KeyDown(Key::Right, Mods::NONE));
    frame(&mut b.ui, W, H);
    assert_eq!(ring(&b.ui, b.up, 2), Some(Token::Focus));
    // Inactif : icône `texte_inactif`, ni survol ni clic.
    assert_eq!(ink(&b.ui, b.next), Some(Token::TexteInactif));
    let n = center(b.ui.rect(b.next).unwrap());
    send(&mut b.ui, Input::PointerMove(n));
    send(&mut b.ui, Input::PointerDown(n, Mouse::Primary));
    send(&mut b.ui, Input::PointerUp(n, Mouse::Primary));
    frame(&mut b.ui, W, H);
    assert_eq!(fill(&b.ui, b.next), None);
    assert_eq!(b.ui.drain_actions().count(), 0);
    // Barre inactive : tous ses membres le sont.
    b.ui.set_disabled(b.bar, true).unwrap();
    frame(&mut b.ui, W, H);
    for id in [b.back, b.up, b.more] {
        assert_eq!(ink(&b.ui, id), Some(Token::TexteInactif));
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

/// Contrastes calculés dans les douze palettes : icône (comme un texte,
/// 4,5:1) sur la barre au repos et au survol, anneau de focus et contour
/// d'appui (3:1) sur le survol et la barre, séparateur visible (3:1 n'est
/// pas exigé d'un filet décoratif : il sépare des groupes que l'écart
/// sépare déjà ; on vérifie seulement qu'il diffère du fond).
#[test]
fn toolbar_contrasts_hold_in_every_palette() {
    for scheme in Scheme::ALL {
        for theme in Theme::ALL {
            let p = app_palette(scheme, theme);
            for bg in [Token::Surface, Token::Survol] {
                let c = contrast(p.get(Token::Texte), p.get(bg));
                assert!(
                    c >= 4.5,
                    "{scheme:?} {theme:?} : icône sur {bg:?} = {c:.2}:1"
                );
                for ring in [Token::Focus, Token::TexteDoux] {
                    let c = contrast(p.get(ring), p.get(bg));
                    assert!(
                        c >= 3.0,
                        "{scheme:?} {theme:?} : {ring:?} sur {bg:?} = {c:.2}:1"
                    );
                }
            }
            assert_ne!(p.get(Token::Bordure), p.get(Token::Surface));
        }
    }
}

#[test]
fn a_steady_bar_does_not_allocate_and_repaints_only_what_changed() {
    let env = Env::new();
    let mut b = bar(&env, Dir::Ltr);
    let mut rd = env.renderer(W, H, Theme::Dark);
    rd.draw(&mut b.ui);
    let tools = [b.back, b.up, b.more];
    let cycle = |b: &mut Bar<'_>, rd: &mut common::Renderer| {
        for &id in &tools {
            let c = center(b.ui.rect(id).unwrap());
            for input in [
                Input::PointerMove(c),
                Input::PointerDown(c, Mouse::Primary),
                Input::PointerUp(c, Mouse::Primary),
                Input::KeyDown(Key::Right, Mods::NONE),
                Input::PointerLeave,
            ] {
                send(&mut b.ui, input);
                let st = frame(&mut b.ui, W, H);
                // Seuls les boutons touchés sont redessinés : jamais la
                // barre, jamais plus de deux membres par geste.
                assert!(st.painted <= 2, "{input:?} : {} widgets", st.painted);
                rd.draw(&mut b.ui);
            }
        }
        b.ui.drain_actions().for_each(drop);
    };
    cycle(&mut b, &mut rd);
    let before = b.ui.allocations();
    for _ in 0..if cfg!(miri) { 1 } else { 10 } {
        cycle(&mut b, &mut rd);
    }
    assert_eq!(
        b.ui.allocations(),
        before,
        "aucune allocation en régime établi"
    );
    assert!(rd.equals_full(&b.ui), "rendu partiel = rendu entier");
}

/// Planche : barre au repos, outil survolé, appuyé, focalisé au clavier,
/// barre inactive, et la même en droite-à-gauche ; à comparer à
/// `design/mockups/fichiers.html` (`.outils`).
fn planche(env: &Env, theme: Theme) -> jaspe_testkit::Pnm {
    let shot = |dir: Dir, act: &dyn Fn(&mut Bar<'_>)| {
        let mut b = bar(env, dir);
        act(&mut b);
        frame(&mut b.ui, W, H);
        let mut rd = env.renderer(W, H, theme);
        rd.draw_all(&b.ui);
        common::Shot::crop(&rd, b.ui.rect(b.bar).unwrap())
    };
    let hover = |b: &mut Bar<'_>| {
        let c = center(b.ui.rect(b.up).unwrap());
        send(&mut b.ui, Input::PointerMove(c));
    };
    let press = |b: &mut Bar<'_>| {
        let c = center(b.ui.rect(b.back).unwrap());
        send(&mut b.ui, Input::PointerMove(c));
        send(&mut b.ui, Input::PointerDown(c, Mouse::Primary));
    };
    let focus = |b: &mut Bar<'_>| {
        send(&mut b.ui, Input::KeyDown(Key::Tab, Mods::NONE));
        send(&mut b.ui, Input::KeyDown(Key::End, Mods::NONE));
    };
    let off = |b: &mut Bar<'_>| b.ui.set_disabled(b.bar, true).unwrap();
    let rows = vec![
        vec![shot(Dir::Ltr, &|_| {})],
        vec![shot(Dir::Ltr, &hover)],
        vec![shot(Dir::Ltr, &press)],
        vec![shot(Dir::Ltr, &focus)],
        vec![shot(Dir::Ltr, &off)],
        vec![shot(Dir::Rtl, &focus)],
    ];
    common::snap_row(&rows, theme)
}

#[test]
#[cfg_attr(
    miri,
    ignore = "planches : rendu entier trop lent sous Miri ; dessin des membres par tool_states_follow_the_charter"
)]
fn toolbar_sheets_match_their_digest() {
    let env = Env::new();
    assert_digest("toolbar_planche_sombre", &planche(&env, Theme::Dark));
    assert_digest("toolbar_planche_clair", &planche(&env, Theme::Light));
}
