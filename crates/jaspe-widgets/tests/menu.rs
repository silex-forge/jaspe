//! Menu et menu contextuel (`.menu` de `design/mockups/composants.html` et
//! `fichiers.html`) : mesures, groupe clavier vertical qui boucle,
//! sous-menus, fermeture (choix, Échap, clic dehors, Tab), focus rendu,
//! droite-à-gauche, contrastes, régime établi, planches.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]

mod common;

use common::{Env, center, frame, send};
use jaspe_geom::{Point, Rect};
use jaspe_testkit::assert_digest;
use jaspe_theme::{Scheme, Theme, Token, app_palette};
use jaspe_ui::{
    ActionKind, Axis, Button as Mouse, Dir, Input, Item, Key, Mods, Placement, Role, Ui, Widget,
    WidgetId,
};
use jaspe_widgets::{Button, ButtonKind, ItemKind, Menu, MenuItem};

const W: u32 = 640;
const H: u32 = 420;

/// Un bouton « Fichier » qui ouvre le menu de `fichiers.html`, et un
/// bouton « Après » à côté.
struct Scene<'e> {
    ui: Ui<'e, 'static>,
    file: WidgetId,
    after: WidgetId,
}

/// Le menu ouvert : Ouvrir (Entrée), Ouvrir avec (sous-menu), séparateur,
/// Couper, Copier, Coller (inactif), séparateur, Supprimer (destructif).
struct Open {
    menu: WidgetId,
    open: WidgetId,
    with: WidgetId,
    sep: WidgetId,
    cut: WidgetId,
    copy: WidgetId,
    paste: WidgetId,
    delete: WidgetId,
}

fn scene(env: &Env, dir: Dir) -> Scene<'_> {
    let mut ui = env.ui(Axis::Horizontal);
    let root = ui.root();
    let file = Button::add(&mut ui, root, "Fichier", ButtonKind::Normal, false).unwrap();
    let after = Button::add(&mut ui, root, "Après", ButtonKind::Normal, false).unwrap();
    ui.set_direction(dir);
    frame(&mut ui, W, H);
    Scene { ui, file, after }
}

fn fill(ui: &mut Ui<'_, '_>, menu: WidgetId) -> Open {
    let add =
        |ui: &mut Ui<'_, '_>, icon, label, sc| Menu::add_item(ui, menu, icon, label, sc).unwrap();
    let open = add(ui, Some("folder-open"), "Ouvrir", Some("Entrée"));
    let with = Menu::add_submenu(ui, menu, None, "Ouvrir avec").unwrap();
    let sep = Menu::add_separator(ui, menu).unwrap();
    let cut = add(ui, Some("copy"), "Couper", Some("Ctrl+X"));
    let copy = add(ui, Some("copy"), "Copier", Some("Ctrl+C"));
    let paste = add(ui, Some("copy"), "Coller", Some("Ctrl+V"));
    Menu::add_separator(ui, menu).unwrap();
    let delete = add(ui, Some("delete"), "Supprimer 3 éléments…", Some("Suppr"));
    ui.update::<MenuItem, _>(delete, |m, _| {
        m.set_kind(ItemKind::Destructive);
        (jaspe_ui::Reply::REPAINT, ())
    })
    .unwrap();
    ui.set_disabled(paste, true).unwrap();
    Open {
        menu,
        open,
        with,
        sep,
        cut,
        copy,
        paste,
        delete,
    }
}

/// Ouvre le menu sous « Fichier » (au clavier : anneau sur le premier).
fn open(s: &mut Scene<'_>, keyboard: bool) -> Open {
    let menu = Menu::open(&mut s.ui, s.file, Placement::Below).unwrap();
    let o = fill(&mut s.ui, menu);
    let mut work = s.ui.default_work();
    Menu::focus_first(&mut s.ui, menu, keyboard, &mut work).unwrap();
    frame(&mut s.ui, W, H);
    o
}

fn key(ui: &mut Ui<'_, '_>, k: Key) -> Option<WidgetId> {
    send(ui, Input::KeyDown(k, Mods::NONE));
    frame(ui, W, H);
    ui.focused()
}

fn items(ui: &Ui<'_, '_>, id: WidgetId) -> Vec<Item> {
    ui.display_list(id).unwrap().items().to_vec()
}

fn current(ui: &Ui<'_, '_>, id: WidgetId) -> bool {
    items(ui, id).iter().any(|i| {
        matches!(
            i,
            Item::Rect {
                color: Token::Selection,
                ..
            }
        )
    })
}

fn actions(ui: &mut Ui<'_, '_>) -> Vec<(WidgetId, ActionKind)> {
    ui.drain_actions().map(|a| (a.id, a.kind)).collect()
}

#[test]
fn the_menu_follows_the_mockup_measures() {
    let env = Env::new();
    let mut s = scene(&env, Dir::Ltr);
    let o = open(&mut s, true);
    let b = s.ui.rect(s.file).unwrap();
    let m = s.ui.rect(o.menu).unwrap();
    // Sous le bouton, aligné à son début ; entre 200 et 360 px.
    assert_eq!((m.x0(), m.y0()), (b.x0(), b.y1()));
    assert!((200..=360).contains(&m.width()), "{m:?}");
    // 4 px en haut et en bas, éléments de 32 px, séparateurs de 9 px, sur
    // toute la largeur.
    let at = |id| s.ui.rect(id).unwrap();
    assert_eq!(
        at(o.open),
        Rect::from_ltrb(m.x0(), m.y0() + 4, m.x1(), m.y0() + 36)
    );
    assert_eq!(at(o.with).y0(), m.y0() + 36);
    assert_eq!((at(o.sep).y0(), at(o.sep).height()), (m.y0() + 68, 9));
    assert_eq!(at(o.cut).y0(), m.y0() + 77);
    assert_eq!(at(o.delete).y1(), m.y1() - 4);
    assert_eq!(m.height(), 4 + 6 * 32 + 2 * 9 + 4);
    // Surface flottante : strate de 2 px, pan de 4 px `eleve`, contour.
    let list = items(&s.ui, o.menu);
    assert!(list.contains(&Item::Strate {
        rect: m,
        pan: 4,
        offset: 2
    }));
    assert!(list.contains(&Item::Pan {
        rect: m,
        pan: 4,
        color: Token::Eleve
    }));
    assert!(list.iter().any(|i| matches!(
        i,
        Item::PanRing {
            color: Token::BordureForte,
            ..
        }
    )));
    // Élément courant : `selection`, liseré `encre` de 3 px au début.
    let r = at(o.open);
    let first = items(&s.ui, o.open);
    assert!(first.contains(&Item::Rect {
        rect: r,
        color: Token::Selection
    }));
    assert!(first.contains(&Item::Rect {
        rect: Rect::from_ltrb(r.x0(), r.y0(), r.x0() + 3, r.y1()),
        color: Token::Encre
    }));
    // Icône de 16 px à 12 px du bord, centrée.
    assert!(first.iter().any(|i| matches!(
        i,
        Item::Icon { origin, line: Some(Token::Texte), .. }
            if *origin == Point::new(r.x0() + 12, r.y0() + 8)
    )));
    // Raccourci en `texte_doux` au bout ; destructif en `danger` ; inactif
    // en `texte_inactif` ; séparateur d'un filet `bordure`.
    let texts = |id| {
        items(&s.ui, id)
            .iter()
            .filter_map(|i| match i {
                Item::Text { color, .. } => Some(*color),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(texts(o.cut), vec![Token::TexteDoux, Token::Texte]);
    assert_eq!(texts(o.delete), vec![Token::Danger, Token::Danger]);
    assert_eq!(
        texts(o.paste),
        vec![Token::TexteInactif, Token::TexteInactif]
    );
    let sep = at(o.sep);
    assert_eq!(
        items(&s.ui, o.sep),
        vec![Item::Rect {
            rect: Rect::from_ltrb(sep.x0(), sep.y0() + 4, sep.x1(), sep.y0() + 5),
            color: Token::Bordure
        }]
    );
    // Sous-menu : chevron `texte_doux` au bout, à 12 px.
    assert!(items(&s.ui, o.with).iter().any(|i| matches!(
        i,
        Item::Icon { origin, line: Some(Token::TexteDoux), .. }
            if origin.x == at(o.with).x1() - 12 - 16
    )));
    // Arbre sémantique.
    let mut tree = String::new();
    s.ui.write_tree(&mut tree).unwrap();
    assert!(tree.contains("menu"), "{tree}");
    assert!(tree.contains("menuitem \"Couper\""), "{tree}");
    assert_eq!(s.ui.get::<Menu>(o.menu).unwrap().role(), Role::Menu);
    assert_eq!(s.ui.layers().collect::<Vec<_>>(), vec![o.menu]);
}

/// Un libellé trop long est élidé entre l'icône (12 + 16 + 10 px) et le
/// chevron (10 + 16 + 12 px) d'un menu à sa largeur maximale (360 px) : il
/// ne passe jamais sous le chevron.
#[test]
fn a_long_label_is_elided_before_the_chevron() {
    let env = Env::new();
    let mut s = scene(&env, Dir::Ltr);
    let menu = Menu::open(&mut s.ui, s.file, Placement::Below).unwrap();
    let long = "Ouvrir avec une application choisie dans la liste complète des applications";
    let item = Menu::add_submenu(&mut s.ui, menu, None, long).unwrap();
    frame(&mut s.ui, W, H);
    assert_eq!(s.ui.rect(menu).unwrap().width(), 360);
    let w = s.ui.rect(item).unwrap().width() as i32;
    assert!(items(&s.ui, item).iter().any(|i| matches!(
        i,
        Item::Text { width: Some(tw), .. } if *tw == jaspe_geom::Fixed::from_int(w - 38 - 38)
    )));
}

#[test]
fn the_keyboard_walks_the_items_and_wraps() {
    let env = Env::new();
    let mut s = scene(&env, Dir::Ltr);
    let o = open(&mut s, true);
    assert_eq!(s.ui.focused(), Some(o.open));
    assert_eq!(key(&mut s.ui, Key::Down), Some(o.with));
    assert_eq!(key(&mut s.ui, Key::Down), Some(o.cut), "séparateur sauté");
    assert_eq!(key(&mut s.ui, Key::Down), Some(o.copy));
    assert_eq!(key(&mut s.ui, Key::Down), Some(o.delete), "inactif sauté");
    assert_eq!(key(&mut s.ui, Key::Down), Some(o.open), "bouclage");
    assert_eq!(key(&mut s.ui, Key::Up), Some(o.delete), "bouclage arrière");
    assert_eq!(key(&mut s.ui, Key::Home), Some(o.open));
    assert_eq!(key(&mut s.ui, Key::End), Some(o.delete));
    // Un seul élément courant à la fois.
    let all = [o.open, o.with, o.cut, o.copy, o.paste, o.delete];
    let shown: Vec<_> = all.iter().filter(|&&i| current(&s.ui, i)).collect();
    assert_eq!(shown, vec![&o.delete]);
}

#[test]
fn choosing_an_item_closes_the_menu_and_gives_the_focus_back() {
    let env = Env::new();
    for how in 0..3 {
        let mut s = scene(&env, Dir::Ltr);
        s.ui.set_focus(Some(s.file), true, &mut s.ui.default_work())
            .unwrap();
        let o = open(&mut s, true);
        key(&mut s.ui, Key::Down);
        key(&mut s.ui, Key::Down);
        actions(&mut s.ui);
        match how {
            0 => {
                key(&mut s.ui, Key::Enter);
            }
            1 => {
                key(&mut s.ui, Key::Space);
            }
            _ => {
                let c = center(s.ui.rect(o.copy).unwrap());
                send(&mut s.ui, Input::PointerMove(c));
                send(&mut s.ui, Input::PointerDown(c, Mouse::Primary));
                send(&mut s.ui, Input::PointerUp(c, Mouse::Primary));
                frame(&mut s.ui, W, H);
            }
        }
        let want = if how == 2 { o.copy } else { o.cut };
        assert_eq!(
            actions(&mut s.ui),
            vec![(want, ActionKind::Activated), (o.menu, ActionKind::Closed)],
            "{how}"
        );
        assert_eq!(s.ui.layers().count(), 0);
        assert!(s.ui.get::<MenuItem>(want).is_none(), "retiré");
        assert_eq!(s.ui.focused(), Some(s.file), "{how} : focus rendu");
    }
}

#[test]
fn escape_tab_and_a_click_outside_close_the_menu() {
    let env = Env::new();
    // Échap : le menu seul se ferme, le focus revient à l'ouvreur.
    let mut s = scene(&env, Dir::Ltr);
    s.ui.set_focus(Some(s.file), true, &mut s.ui.default_work())
        .unwrap();
    let o = open(&mut s, true);
    assert_eq!(key(&mut s.ui, Key::Escape), Some(s.file));
    assert_eq!(actions(&mut s.ui), vec![(o.menu, ActionKind::Closed)]);
    // Tab : fermé, sans quitter le menu pour l'élément suivant.
    let o = open(&mut s, true);
    key(&mut s.ui, Key::Tab);
    assert_eq!(s.ui.layers().count(), 0);
    assert_eq!(actions(&mut s.ui), vec![(o.menu, ActionKind::Closed)]);
    // Clic dehors : fermé, et le clic n'atteint pas « Après ».
    let o = open(&mut s, false);
    let c = center(s.ui.rect(s.after).unwrap());
    send(&mut s.ui, Input::PointerMove(c));
    send(&mut s.ui, Input::PointerDown(c, Mouse::Primary));
    send(&mut s.ui, Input::PointerUp(c, Mouse::Primary));
    frame(&mut s.ui, W, H);
    assert_eq!(actions(&mut s.ui), vec![(o.menu, ActionKind::Closed)]);
    assert_eq!(s.ui.layers().count(), 0);
}

#[test]
fn submenus_open_after_their_item_and_close_alone() {
    let env = Env::new();
    // Sous Miri, le sens droite-à-gauche seul, le miroir : l'autre sens y
    // doublait le coût, et les autres essais du menu le parcourent.
    let dirs: &[Dir] = if cfg!(miri) {
        &[Dir::Rtl]
    } else {
        &[Dir::Ltr, Dir::Rtl]
    };
    for &dir in dirs {
        let (fwd, bwd) = match dir {
            Dir::Ltr => (Key::Right, Key::Left),
            Dir::Rtl => (Key::Left, Key::Right),
        };
        let mut s = scene(&env, dir);
        let o = open(&mut s, true);
        // La flèche de fin sur un élément ordinaire ne fait rien, celle
        // du début non plus dans le premier menu.
        key(&mut s.ui, fwd);
        assert_eq!(key(&mut s.ui, bwd), Some(o.open));
        assert_eq!(actions(&mut s.ui), vec![]);
        assert_eq!(s.ui.layers().count(), 1);
        assert_eq!(key(&mut s.ui, Key::Down), Some(o.with));
        key(&mut s.ui, fwd);
        assert_eq!(
            actions(&mut s.ui),
            vec![(o.with, ActionKind::Activated)],
            "{dir:?}"
        );
        assert_eq!(s.ui.layers().count(), 1, "rien de fermé");
        // L'application ouvre le sous-menu.
        let mut work = s.ui.default_work();
        let sub = Menu::open_submenu(&mut s.ui, o.with, &mut work).unwrap();
        let text = Menu::add_item(&mut s.ui, sub, None, "Éditeur de texte", None).unwrap();
        let view = Menu::add_item(&mut s.ui, sub, None, "Visionneuse", None).unwrap();
        Menu::focus_first(&mut s.ui, sub, true, &mut work).unwrap();
        frame(&mut s.ui, W, H);
        let (it, m) = (s.ui.rect(o.with).unwrap(), s.ui.rect(sub).unwrap());
        match dir {
            Dir::Ltr => assert_eq!(m.x0(), it.x1(), "après l'élément"),
            Dir::Rtl => assert_eq!(m.x1(), it.x0(), "avant, en miroir"),
        }
        assert_eq!(m.y0(), it.y0());
        assert_eq!(s.ui.focused(), Some(text));
        assert_eq!(key(&mut s.ui, Key::Down), Some(view));
        assert_eq!(key(&mut s.ui, Key::Down), Some(text), "bouclage");
        // Le parent n'a plus d'élément courant : un seul dans l'écran.
        assert!(!current(&s.ui, o.with));
        // Flèche de début : le sous-menu seul se ferme.
        assert_eq!(key(&mut s.ui, bwd), Some(o.with), "{dir:?}");
        assert_eq!(s.ui.layers().collect::<Vec<_>>(), vec![o.menu]);
        assert_eq!(actions(&mut s.ui), vec![(sub, ActionKind::Closed)]);
        // Rouvert puis choisi : tout se ferme.
        let sub = Menu::open_submenu(&mut s.ui, o.with, &mut work).unwrap();
        let text = Menu::add_item(&mut s.ui, sub, None, "Éditeur de texte", None).unwrap();
        Menu::focus_first(&mut s.ui, sub, true, &mut work).unwrap();
        frame(&mut s.ui, W, H);
        key(&mut s.ui, Key::Enter);
        let got = actions(&mut s.ui);
        assert_eq!(got.first(), Some(&(text, ActionKind::Activated)));
        assert_eq!(s.ui.layers().count(), 0, "{dir:?} : {got:?}");
        // Rouvrir le sous-menu d'un autre élément ferme celui qui est
        // au-dessus : jamais deux sous-menus frères.
        let o = open(&mut s, true);
        let a = Menu::open_submenu(&mut s.ui, o.with, &mut work).unwrap();
        Menu::add_item(&mut s.ui, a, None, "Un", None).unwrap();
        let b = Menu::open_submenu(&mut s.ui, o.with, &mut work).unwrap();
        Menu::add_item(&mut s.ui, b, None, "Deux", None).unwrap();
        frame(&mut s.ui, W, H);
        assert_eq!(s.ui.layers().collect::<Vec<_>>(), vec![o.menu, b]);
    }
}

#[test]
fn right_to_left_mirrors_the_items() {
    let env = Env::new();
    let mut s = scene(&env, Dir::Rtl);
    let o = open(&mut s, true);
    let b = s.ui.rect(s.file).unwrap();
    let m = s.ui.rect(o.menu).unwrap();
    assert_eq!(
        (m.x1(), m.y0()),
        (b.x1(), b.y1()),
        "aligné au début (droite)"
    );
    let r = s.ui.rect(o.open).unwrap();
    let list = items(&s.ui, o.open);
    assert!(list.contains(&Item::Rect {
        rect: Rect::from_ltrb(r.x1() - 3, r.y0(), r.x1(), r.y1()),
        color: Token::Encre
    }));
    assert!(list.iter().any(|i| matches!(
        i,
        Item::Icon { origin, .. } if origin.x == r.x1() - 12 - 16
    )));
    // Le chevron du sous-menu pointe vers la gauche, au bout (à gauche).
    let w = s.ui.rect(o.with).unwrap();
    let ltr = {
        let mut l = scene(&env, Dir::Ltr);
        let lo = open(&mut l, true);
        items(&l.ui, lo.with)
    };
    let chevron = |list: &[Item]| {
        list.iter().find_map(|i| match i {
            Item::Icon { icon, origin, .. } => Some((*icon, origin.x)),
            _ => None,
        })
    };
    let (rtl_icon, x) = chevron(&items(&s.ui, o.with)).unwrap();
    assert_eq!(x, w.x0() + 12);
    assert_ne!(Some(rtl_icon), chevron(&ltr).map(|c| c.0));
}

#[test]
fn a_context_menu_opens_at_the_point_and_stays_in_the_window() {
    let env = Env::new();
    let mut s = scene(&env, Dir::Ltr);
    let p = Point::new(300, 100);
    let menu = Menu::context(&mut s.ui, p).unwrap();
    fill(&mut s.ui, menu);
    frame(&mut s.ui, W, H);
    let m = s.ui.rect(menu).unwrap();
    assert_eq!((m.x0(), m.y0()), (p.x, p.y));
    // Près du coin bas droit : retourné au-dessus du point, poussé dans la
    // fenêtre.
    let mut work = s.ui.default_work();
    s.ui.close_layer(menu, &mut work).unwrap();
    let p = Point::new(W as i32 - 20, H as i32 - 20);
    let menu = Menu::context(&mut s.ui, p).unwrap();
    fill(&mut s.ui, menu);
    frame(&mut s.ui, W, H);
    let m = s.ui.rect(menu).unwrap();
    assert_eq!(m.y1(), p.y, "au-dessus du point");
    assert_eq!(m.x1(), W as i32, "poussé dans la fenêtre");
}

#[test]
fn the_pointer_moves_the_current_item() {
    let env = Env::new();
    let mut s = scene(&env, Dir::Ltr);
    // Ouvert à la souris : aucun élément courant avant le survol.
    let o = open(&mut s, false);
    let all = [o.open, o.with, o.cut, o.copy, o.paste, o.delete];
    let shown = |ui: &Ui<'_, '_>| -> Vec<WidgetId> {
        all.iter().copied().filter(|&i| current(ui, i)).collect()
    };
    assert_eq!(shown(&s.ui), vec![]);
    let c = center(s.ui.rect(o.cut).unwrap());
    send(&mut s.ui, Input::PointerMove(c));
    frame(&mut s.ui, W, H);
    assert_eq!(shown(&s.ui), vec![o.cut]);
    assert_eq!(s.ui.focused(), Some(o.cut), "le focus suit le pointeur");
    // Le clavier reprend la main depuis l'élément survolé.
    assert_eq!(key(&mut s.ui, Key::Down), Some(o.copy));
    assert_eq!(shown(&s.ui), vec![o.copy]);
    // L'inactif survolé n'est jamais courant.
    let c = center(s.ui.rect(o.paste).unwrap());
    send(&mut s.ui, Input::PointerMove(c));
    frame(&mut s.ui, W, H);
    assert!(!shown(&s.ui).contains(&o.paste));
    let p = center(s.ui.rect(o.paste).unwrap());
    send(&mut s.ui, Input::PointerDown(p, Mouse::Primary));
    send(&mut s.ui, Input::PointerUp(p, Mouse::Primary));
    frame(&mut s.ui, W, H);
    assert_eq!(actions(&mut s.ui), vec![], "inactif : rien");
    assert_eq!(s.ui.layers().count(), 1);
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

/// Contrastes calculés dans les douze palettes : textes et icônes
/// (libellé, raccourci, destructif) à 4,5:1 sur `eleve` et sur
/// `selection` ; liseré `encre` de l'élément courant à 3:1 sur les deux
/// (il porte seul l'indication si `selection` est proche de `eleve`) ;
/// contour de la surface distinct du fond.
#[test]
fn menu_contrasts_hold_in_every_palette() {
    let mut failures = Vec::new();
    for scheme in Scheme::ALL {
        for theme in Theme::ALL {
            let p = app_palette(scheme, theme);
            for bg in [Token::Eleve, Token::Selection] {
                for fg in [Token::Texte, Token::TexteDoux, Token::Danger] {
                    let c = contrast(p.get(fg), p.get(bg));
                    if c < 4.5 {
                        failures.push(format!(
                            "{scheme:?} {theme:?} : {fg:?} sur {bg:?} = {c:.2}:1"
                        ));
                    }
                }
                let c = contrast(p.get(Token::Encre), p.get(bg));
                if c < 3.0 {
                    failures.push(format!(
                        "{scheme:?} {theme:?} : liseré sur {bg:?} = {c:.2}:1"
                    ));
                }
            }
            assert_ne!(p.get(Token::Bordure), p.get(Token::Eleve));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_steady_menu_does_not_allocate_and_repaints_only_what_changed() {
    let env = Env::new();
    let mut s = scene(&env, Dir::Ltr);
    let o = open(&mut s, true);
    let mut rd = env.renderer(W, H, Theme::Dark);
    if !cfg!(miri) {
        rd.draw(&mut s.ui);
    }
    // Sous Miri, un seul élément parcourt le même code (287 s sinon).
    let ids: &[_] = if cfg!(miri) {
        &[o.cut]
    } else {
        &[o.cut, o.copy, o.delete]
    };
    let cycle = |s: &mut Scene<'_>, rd: &mut common::Renderer| {
        for &id in ids {
            let c = center(s.ui.rect(id).unwrap());
            for input in [
                Input::PointerMove(c),
                Input::KeyDown(Key::Down, Mods::NONE),
                Input::KeyDown(Key::Up, Mods::NONE),
                Input::PointerLeave,
            ] {
                send(&mut s.ui, input);
                let st = frame(&mut s.ui, W, H);
                // Deux éléments au plus : celui qui perd et celui qui
                // gagne ; jamais la surface.
                assert!(st.painted <= 2, "{input:?} : {} widgets", st.painted);
                if !cfg!(miri) {
                    rd.draw(&mut s.ui);
                }
            }
        }
        s.ui.drain_actions().for_each(drop);
    };
    cycle(&mut s, &mut rd);
    let before = s.ui.allocations();
    for _ in 0..if cfg!(miri) { 1 } else { 10 } {
        cycle(&mut s, &mut rd);
    }
    assert_eq!(
        s.ui.allocations(),
        before,
        "aucune allocation en régime établi"
    );
    // Sous Miri, le rendu (hors de la question des allocations) est sauté :
    // le générateur de `incremental.rs` le couvre.
    if !cfg!(miri) {
        assert!(rd.equals_full(&s.ui), "rendu partiel = rendu entier");
    }
}

/// Planche : menu ouvert au clavier (premier courant), survolé sur
/// Couper, avec un sous-menu, et en droite-à-gauche ; à comparer à
/// `design/mockups/fichiers.html` (`.menu-ctx`).
fn planche(env: &Env, theme: Theme) -> jaspe_testkit::Pnm {
    let shot = |dir: Dir, act: &dyn Fn(&mut Scene<'_>, &Open)| {
        let mut s = scene(env, dir);
        let o = open(&mut s, true);
        act(&mut s, &o);
        frame(&mut s.ui, W, H);
        let mut rd = env.renderer(W, H, theme);
        rd.draw_all(&s.ui);
        let r =
            s.ui.layers()
                .filter_map(|l| s.ui.rect(l))
                .fold(s.ui.rect(s.file).unwrap(), |a, b| a.union(&b));
        common::Shot::crop(&rd, r)
    };
    let hover = |s: &mut Scene<'_>, o: &Open| {
        let c = center(s.ui.rect(o.cut).unwrap());
        send(&mut s.ui, Input::PointerMove(c));
    };
    let sub = |s: &mut Scene<'_>, o: &Open| {
        let mut work = s.ui.default_work();
        let m = Menu::open_submenu(&mut s.ui, o.with, &mut work).unwrap();
        Menu::add_item(&mut s.ui, m, Some("notepad"), "Éditeur de texte", None).unwrap();
        Menu::add_item(&mut s.ui, m, Some("picture"), "Visionneuse", None).unwrap();
        Menu::focus_first(&mut s.ui, m, true, &mut work).unwrap();
    };
    let rows = vec![
        vec![shot(Dir::Ltr, &|_, _| {}), shot(Dir::Ltr, &hover)],
        vec![shot(Dir::Ltr, &sub), shot(Dir::Rtl, &sub)],
    ];
    common::snap_row(&rows, theme)
}

#[test]
#[cfg_attr(
    miri,
    ignore = "planches : rendu entier trop lent sous Miri ; dessin des éléments par the_menu_follows_the_mockup_measures"
)]
fn menu_sheets_match_their_digest() {
    let env = Env::new();
    assert_digest("menu_planche_sombre", &planche(&env, Theme::Dark));
    assert_digest("menu_planche_clair", &planche(&env, Theme::Light));
}

/// Effets réservés sur la couche d'un menu : le rendu actuel les ignore
/// (repli opaque), l'image est la même au pixel ; sans eux, aucun passage
/// n'en compte.
#[test]
fn reserved_effects_leave_the_menu_pixels_unchanged() {
    let env = Env::new();
    let shot = |fx: Option<jaspe_ui::LayerEffects>| {
        let mut s = scene(&env, Dir::Ltr);
        let o = open(&mut s, true);
        if let Some(fx) = fx {
            s.ui.set_layer_effects(o.menu, fx).unwrap();
        }
        let st = frame(&mut s.ui, W, H);
        assert_eq!(st.effects, u32::from(fx.is_some()));
        // Sous Miri, la comparaison des pixels (deux rendus entiers) est sautée.
        if cfg!(miri) {
            return Vec::new();
        }
        let mut rd = env.renderer(W, H, Theme::Dark);
        rd.draw_all(&s.ui);
        common::Shot::crop(&rd, s.ui.rect(o.menu).unwrap()).px
    };
    let fx = jaspe_ui::LayerEffects {
        opacity: 230,
        elevation: 2,
        material: Some(jaspe_ui::Material::Frost),
    };
    assert_eq!(shot(None), shot(Some(fx)));
}
