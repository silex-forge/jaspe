//! Zone de défilement (charte 6.9) : gouttière et barre, molette, clavier,
//! glisser de la poignée, clic dans la piste, droite-à-gauche, contenu
//! virtuel d'un milliard de lignes sans dérive, contrastes, régime établi,
//! planches.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]

mod common;

use common::{Env, center, frame, send};
use jaspe_geom::{Point, Rect};
use jaspe_testkit::assert_digest;
use jaspe_theme::{Scheme, Theme, Token, app_palette, font};
use jaspe_ui::{
    Axis, Button as Mouse, Dim, Dir, DisplayList, Input, Item, Key, Mods, PaintCx, Style, Ui,
    WidgetId,
};
use jaspe_widgets::scroll::{WIDTH, bar_rect};
use jaspe_widgets::{Button, ButtonKind, Label, STEP, ScrollArea, VirtualContent};

const W: u32 = 320;
const H: u32 = 240;
/// Hauteur d'une ligne du contenu virtuel.
const LINE: i64 = 20;
/// Un milliard de lignes.
const BILLION: i64 = 1_000_000_000;

/// Contenu virtuel : des bandes de 20 px alternées ; garde la première
/// ligne dessinée et son haut à l'écran.
struct Stripes {
    lines: i64,
    first: Option<(i64, i32)>,
}

impl VirtualContent for Stripes {
    fn height(&self) -> i64 {
        self.lines.saturating_mul(LINE)
    }

    fn paint(
        &mut self,
        _cx: &mut PaintCx<'_, '_, '_>,
        out: &mut DisplayList,
        view: Rect,
        offset: i64,
    ) {
        let first = offset / LINE;
        let mut y = view.y0() - (offset % LINE) as i32;
        self.first = Some((first, y));
        let mut line = first;
        while y < view.y1() && line < self.lines {
            let color = if line % 2 == 0 {
                Token::Champ
            } else {
                Token::Survol
            };
            out.push(Item::Rect {
                rect: Rect::from_ltrb(view.x0(), y, view.x1(), y + LINE as i32),
                color,
            });
            y += LINE as i32;
            line += 1;
        }
    }
}

/// Une zone de 200 px de haut dans la racine, `n` étiquettes de 32 px.
struct Scene<'e> {
    ui: Ui<'e, 'static>,
    area: WidgetId,
    rows: Vec<WidgetId>,
}

fn sized(ui: &mut Ui<'_, '_>, id: WidgetId, h: i32) {
    let st = Style {
        height: Dim::Px(jaspe_geom::Fixed::from_int(h)),
        width: Dim::Px(jaspe_geom::Fixed::from_int(240)),
        ..ui.style(id).unwrap()
    };
    ui.set_style(id, st).unwrap();
}

fn scene(env: &Env, dir: Dir, n: usize) -> Scene<'_> {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let area = ScrollArea::add(&mut ui, root).unwrap();
    sized(&mut ui, area, 200);
    let rows = (0..n)
        .map(|k| {
            let id = Label::add(
                &mut ui,
                area,
                &format!("Ligne {k}"),
                font::CORPS,
                Token::Texte,
            )
            .unwrap();
            let st = Style {
                height: Dim::Px(jaspe_geom::Fixed::from_int(32)),
                ..ui.style(id).unwrap()
            };
            ui.set_style(id, st).unwrap();
            id
        })
        .collect();
    ui.set_direction(dir);
    frame(&mut ui, W, H);
    Scene { ui, area, rows }
}

fn virtual_scene(env: &Env, lines: i64) -> (Ui<'_, 'static>, WidgetId) {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let area =
        ScrollArea::add_virtual(&mut ui, root, Box::new(Stripes { lines, first: None })).unwrap();
    sized(&mut ui, area, 200);
    frame(&mut ui, W, H);
    (ui, area)
}

fn offset(ui: &Ui<'_, '_>, area: WidgetId) -> i64 {
    ui.scroll(area).map_or_else(
        || ui.get::<ScrollArea>(area).unwrap().offset(),
        |s| s.offset,
    )
}

fn key(ui: &mut Ui<'_, '_>, k: Key) {
    send(ui, Input::KeyDown(k, Mods::NONE));
    frame(ui, W, H);
}

fn focus(ui: &mut Ui<'_, '_>, id: WidgetId) {
    let mut work = ui.default_work();
    ui.set_focus(Some(id), true, &mut work).unwrap();
    frame(ui, W, H);
}

/// Poignée : son élément dessiné (`Pan` dans la barre).
fn thumb(ui: &Ui<'_, '_>, area: WidgetId) -> Option<(Rect, Token)> {
    ui.display_list(area)
        .unwrap()
        .items()
        .iter()
        .find_map(|i| match *i {
            Item::Pan { rect, color, .. } => Some((rect, color)),
            _ => None,
        })
}

fn wheel(ui: &mut Ui<'_, '_>, at: Point, dy: i32) {
    send(ui, Input::Wheel { at, dx: 0, dy });
    frame(ui, W, H);
}

#[test]
fn children_leave_the_gutter_and_the_bar_shows_on_overflow() {
    let env = Env::new();
    let s = scene(&env, Dir::Ltr, 10);
    let r = s.ui.rect(s.area).unwrap();
    assert_eq!(r.height(), 200);
    let row = s.ui.rect(s.rows[0]).unwrap();
    assert_eq!(row.x0(), r.x0());
    assert!(row.x1() <= r.x1() - WIDTH, "gouttière de 12 px réservée");
    let sc = s.ui.scroll(s.area).unwrap();
    assert_eq!((sc.view, sc.content, sc.offset), (200, 320, 0));
    // Poignée au repos : 6 px `bordure_forte`, longueur proportionnelle
    // (200 × 200 / 320 = 125, moins 2 px à chaque bout).
    let (t, c) = thumb(&s.ui, s.area).unwrap();
    assert_eq!(c, Token::BordureForte);
    assert_eq!(t.width(), 6);
    assert_eq!(t.height(), 125 - 4);
    assert!(bar_rect(r, Dir::Ltr).contains_rect(&t));
    // Sans débordement : ni barre ni poignée (rien de dessiné), la
    // gouttière reste.
    let s = scene(&env, Dir::Ltr, 3);
    assert!(s.ui.display_list(s.area).unwrap().items().is_empty());
    let row = s.ui.rect(s.rows[0]).unwrap();
    assert!(row.x1() <= s.ui.rect(s.area).unwrap().x1() - WIDTH);
}

#[test]
fn the_wheel_scrolls_the_children_and_moves_the_thumb() {
    let env = Env::new();
    let mut s = scene(&env, Dir::Ltr, 10);
    let at = center(s.ui.rect(s.area).unwrap());
    let (t0, _) = thumb(&s.ui, s.area).unwrap();
    wheel(&mut s.ui, at, 60);
    assert_eq!(offset(&s.ui, s.area), 60);
    assert_eq!(s.ui.rect(s.rows[0]).unwrap().y0(), 8 - 60);
    let (t1, _) = thumb(&s.ui, s.area).unwrap();
    // 75 px de piste libre pour 120 px de défilement : 60 → 37 px.
    assert_eq!(t1.y0() - t0.y0(), 37);
    // Borné au bout.
    wheel(&mut s.ui, at, 1000);
    assert_eq!(offset(&s.ui, s.area), 120);
}

#[test]
fn the_keyboard_scrolls_a_focused_area() {
    let env = Env::new();
    let mut s = scene(&env, Dir::Ltr, 20);
    let max = 20 * 32 - 200;
    focus(&mut s.ui, s.area);
    key(&mut s.ui, Key::Down);
    assert_eq!(offset(&s.ui, s.area), i64::from(STEP));
    key(&mut s.ui, Key::Up);
    key(&mut s.ui, Key::Up);
    assert_eq!(offset(&s.ui, s.area), 0, "borné en haut");
    key(&mut s.ui, Key::PageDown);
    assert_eq!(offset(&s.ui, s.area), 175, "7/8 de la vue");
    key(&mut s.ui, Key::End);
    assert_eq!(offset(&s.ui, s.area), max);
    key(&mut s.ui, Key::PageUp);
    assert_eq!(offset(&s.ui, s.area), max - 175);
    key(&mut s.ui, Key::Home);
    assert_eq!(offset(&s.ui, s.area), 0);
    // Deux touches avant une image : les deux comptent.
    send(&mut s.ui, Input::KeyDown(Key::Down, Mods::NONE));
    key(&mut s.ui, Key::Down);
    assert_eq!(offset(&s.ui, s.area), 2 * i64::from(STEP));
    // Anneau de focus au clavier.
    assert!(
        s.ui.display_list(s.area)
            .unwrap()
            .items()
            .iter()
            .any(|i| matches!(
                i,
                Item::PanRing {
                    color: Token::Focus,
                    ..
                }
            ))
    );
}

#[test]
fn a_focused_child_lets_page_keys_through_but_keeps_the_arrows() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let area = ScrollArea::add(&mut ui, root).unwrap();
    sized(&mut ui, area, 200);
    let b = Button::add(&mut ui, area, "Premier", ButtonKind::Normal, false).unwrap();
    for k in 0..20 {
        Label::add(
            &mut ui,
            area,
            &format!("Ligne {k}"),
            font::CORPS,
            Token::Texte,
        )
        .unwrap();
    }
    frame(&mut ui, W, H);
    focus(&mut ui, b);
    key(&mut ui, Key::Down);
    assert_eq!(offset(&ui, area), 0, "les flèches restent à l'enfant");
    key(&mut ui, Key::PageDown);
    assert_eq!(offset(&ui, area), 175);
    assert_eq!(ui.focused(), Some(b));
}

#[test]
fn dragging_the_thumb_and_clicking_the_track() {
    let env = Env::new();
    let mut s = scene(&env, Dir::Ltr, 10);
    let (t, _) = thumb(&s.ui, s.area).unwrap();
    let x = center(t).x;
    let grab = Point::new(x, t.y0() + 10);
    send(&mut s.ui, Input::PointerMove(grab));
    frame(&mut s.ui, W, H);
    let (th, c) = thumb(&s.ui, s.area).unwrap();
    assert_eq!((th.width(), c), (8, Token::TexteDoux), "survol");
    send(&mut s.ui, Input::PointerDown(grab, Mouse::Primary));
    frame(&mut s.ui, W, H);
    assert_eq!(thumb(&s.ui, s.area).unwrap().1, Token::Encre, "saisie");
    // Toute la piste libre (75 px) : tout le défilement (120 px).
    send(&mut s.ui, Input::PointerMove(Point::new(x, grab.y + 75)));
    frame(&mut s.ui, W, H);
    assert_eq!(offset(&s.ui, s.area), 120);
    send(
        &mut s.ui,
        Input::PointerMove(Point::new(x, grab.y + 10_000)),
    );
    frame(&mut s.ui, W, H);
    assert_eq!(offset(&s.ui, s.area), 120);
    // Le pointeur sort de la barre sans lâcher : la poignée suit.
    send(&mut s.ui, Input::PointerMove(Point::new(0, grab.y)));
    frame(&mut s.ui, W, H);
    assert_eq!(offset(&s.ui, s.area), 0);
    send(
        &mut s.ui,
        Input::PointerUp(Point::new(0, grab.y), Mouse::Primary),
    );
    frame(&mut s.ui, W, H);
    assert_eq!(thumb(&s.ui, s.area).unwrap().1, Token::BordureForte);
    // Clic sous la poignée : une page.
    let r = s.ui.rect(s.area).unwrap();
    let below = Point::new(x, r.y1() - 4);
    send(&mut s.ui, Input::PointerDown(below, Mouse::Primary));
    send(&mut s.ui, Input::PointerUp(below, Mouse::Primary));
    frame(&mut s.ui, W, H);
    assert_eq!(offset(&s.ui, s.area), 120, "une page, bornée");
    // Une fenêtre qui perd le focus lâche la poignée.
    let (t, _) = thumb(&s.ui, s.area).unwrap();
    send(&mut s.ui, Input::PointerDown(center(t), Mouse::Primary));
    send(&mut s.ui, Input::Blur);
    frame(&mut s.ui, W, H);
    assert_eq!(thumb(&s.ui, s.area).unwrap().1, Token::BordureForte);
}

#[test]
fn right_to_left_puts_the_bar_and_the_gutter_on_the_left() {
    let env = Env::new();
    let mut s = scene(&env, Dir::Rtl, 10);
    let r = s.ui.rect(s.area).unwrap();
    let (t, _) = thumb(&s.ui, s.area).unwrap();
    assert!(
        t.x1() <= r.x0() + WIDTH,
        "barre à gauche : {t:?} dans {r:?}"
    );
    let row = s.ui.rect(s.rows[0]).unwrap();
    assert!(row.x0() >= r.x0() + WIDTH);
    // La barre se saisit à gauche.
    let grab = center(t);
    send(&mut s.ui, Input::PointerDown(grab, Mouse::Primary));
    send(
        &mut s.ui,
        Input::PointerMove(Point::new(grab.x, grab.y + 75)),
    );
    frame(&mut s.ui, W, H);
    assert_eq!(offset(&s.ui, s.area), 120);
}

#[test]
fn a_billion_virtual_lines_scroll_without_drift() {
    let env = Env::new();
    let (mut ui, area) = virtual_scene(&env, BILLION);
    let max = BILLION * LINE - 200;
    focus(&mut ui, area);
    key(&mut ui, Key::End);
    assert_eq!(offset(&ui, area), max);
    let first = |ui: &Ui<'_, '_>| {
        ui.get::<ScrollArea>(area)
            .unwrap()
            .content::<Stripes>()
            .unwrap()
            .first
            .unwrap()
    };
    // Dernière ligne exactement au bas de la vue.
    let r = ui.rect(area).unwrap();
    let (line, top) = first(&ui);
    assert_eq!(line, (max / LINE));
    assert_eq!(i64::from(r.y1() - top), (BILLION - line) * LINE);
    // Aller et retour d'un nombre de pages : au pixel près, au même point.
    for _ in 0..7 {
        key(&mut ui, Key::PageUp);
    }
    assert_eq!(offset(&ui, area), max - 7 * 175);
    for _ in 0..7 {
        key(&mut ui, Key::PageDown);
    }
    assert_eq!(offset(&ui, area), max);
    key(&mut ui, Key::Up);
    assert_eq!(offset(&ui, area), max - i64::from(STEP));
    // Au milieu, ligne et décalage sans arrondi.
    let mid = BILLION / 2 * LINE + 7;
    ScrollArea::scroll_to(&mut ui, area, mid).unwrap();
    frame(&mut ui, W, H);
    assert_eq!(offset(&ui, area), mid);
    assert_eq!(first(&ui), (BILLION / 2, r.y0() - 7));
    // La poignée garde sa longueur minimale et se glisse d'un bout à
    // l'autre ; revenir au même point donne le même décalage.
    let (t, _) = thumb(&ui, area).unwrap();
    assert_eq!(t.height(), 24 - 4);
    let grab = center(t);
    send(&mut ui, Input::PointerDown(grab, Mouse::Primary));
    send(&mut ui, Input::PointerMove(Point::new(grab.x, r.y1() + 50)));
    frame(&mut ui, W, H);
    assert_eq!(offset(&ui, area), max);
    send(&mut ui, Input::PointerMove(Point::new(grab.x, r.y0() - 50)));
    frame(&mut ui, W, H);
    assert_eq!(offset(&ui, area), 0);
    send(&mut ui, Input::PointerMove(Point::new(grab.x, grab.y + 30)));
    frame(&mut ui, W, H);
    let there = offset(&ui, area);
    send(&mut ui, Input::PointerMove(Point::new(grab.x, grab.y - 40)));
    send(&mut ui, Input::PointerMove(Point::new(grab.x, grab.y + 30)));
    frame(&mut ui, W, H);
    assert_eq!(offset(&ui, area), there);
    send(&mut ui, Input::PointerUp(grab, Mouse::Primary));
    // La molette, au bout, passe à la zone englobante (ignorée ici).
    key(&mut ui, Key::Home);
    let at = center(r);
    wheel(&mut ui, at, -40);
    assert_eq!(offset(&ui, area), 0);
    wheel(&mut ui, at, 25);
    assert_eq!(offset(&ui, area), 25);
}

#[test]
fn a_virtual_content_leaves_the_bar_on_the_left_in_right_to_left() {
    let env = Env::new();
    let (mut ui, area) = virtual_scene(&env, 50);
    ui.set_direction(Dir::Rtl);
    frame(&mut ui, W, H);
    let r = ui.rect(area).unwrap();
    let first = ui
        .display_list(area)
        .unwrap()
        .items()
        .iter()
        .find_map(|i| match *i {
            Item::Rect { rect, .. } => Some(rect),
            _ => None,
        })
        .unwrap();
    assert_eq!((first.x0(), first.x1()), (r.x0() + WIDTH, r.x1()));
    let (t, _) = thumb(&ui, area).unwrap();
    assert!(t.x1() <= r.x0() + WIDTH);
    // De gauche à droite, la vue s'arrête à la barre.
    ui.set_direction(Dir::Ltr);
    frame(&mut ui, W, H);
    let r = ui.rect(area).unwrap();
    let first = ui
        .display_list(area)
        .unwrap()
        .items()
        .iter()
        .find_map(|i| match *i {
            Item::Rect { rect, .. } => Some(rect),
            _ => None,
        })
        .unwrap();
    assert_eq!((first.x0(), first.x1()), (r.x0(), r.x1() - WIDTH));
}

#[test]
fn a_short_virtual_content_has_no_bar() {
    let env = Env::new();
    let (mut ui, area) = virtual_scene(&env, 5);
    assert_eq!(thumb(&ui, area), None);
    focus(&mut ui, area);
    key(&mut ui, Key::End);
    assert_eq!(offset(&ui, area), 0);
    // Le contenu grandit : la barre apparaît.
    ui.update::<ScrollArea, _>(area, |a, _| {
        a.content_mut::<Stripes>().unwrap().lines = 50;
        (jaspe_ui::Reply::REPAINT, ())
    })
    .unwrap();
    frame(&mut ui, W, H);
    assert!(thumb(&ui, area).is_some());
    key(&mut ui, Key::End);
    assert_eq!(offset(&ui, area), 50 * LINE - 200);
    // Il rétrécit : le décalage est ramené au nouveau bout.
    ui.update::<ScrollArea, _>(area, |a, _| {
        a.content_mut::<Stripes>().unwrap().lines = 12;
        (jaspe_ui::Reply::REPAINT, ())
    })
    .unwrap();
    frame(&mut ui, W, H);
    assert_eq!(offset(&ui, area), 12 * LINE - 200);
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

/// Contrastes calculés dans les douze palettes : poignée survolée et
/// saisie à 3:1 sur la piste `champ` (composant d'interface, WCAG 1.4.11) ;
/// au repos, distincte de la piste ; anneau de focus à 3:1 sur `surface`.
#[test]
fn scroll_area_contrasts_hold_in_every_palette() {
    let mut failures = Vec::new();
    for scheme in Scheme::ALL {
        for theme in Theme::ALL {
            let p = app_palette(scheme, theme);
            for fg in [Token::TexteDoux, Token::Encre] {
                let c = contrast(p.get(fg), p.get(Token::Champ));
                if c < 3.0 {
                    failures.push(format!(
                        "{scheme:?} {theme:?} : {fg:?} sur champ = {c:.2}:1"
                    ));
                }
            }
            let c = contrast(p.get(Token::Focus), p.get(Token::Surface));
            if c < 3.0 {
                failures.push(format!("{scheme:?} {theme:?} : focus = {c:.2}:1"));
            }
            assert_ne!(p.get(Token::BordureForte), p.get(Token::Champ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_steady_scroll_area_does_not_allocate_and_repaints_only_what_moves() {
    let env = Env::new();
    let mut s = scene(&env, Dir::Ltr, 10);
    let (mut vui, varea) = virtual_scene(&env, BILLION);
    let mut rd = env.renderer(W, H, Theme::Dark);
    let mut vrd = env.renderer(W, H, Theme::Light);
    if !cfg!(miri) {
        rd.draw(&mut s.ui);
        vrd.draw(&mut vui);
    }
    focus(&mut s.ui, s.area);
    focus(&mut vui, varea);
    let at = center(s.ui.rect(s.area).unwrap());
    let cycle = |ui: &mut Ui<'_, '_>, rd: &mut common::Renderer, area: WidgetId| {
        let (t, _) = thumb(ui, area).unwrap();
        for input in [
            Input::KeyDown(Key::Down, Mods::NONE),
            Input::Wheel { at, dx: 0, dy: 30 },
            Input::PointerMove(center(t)),
            Input::PointerDown(center(t), Mouse::Primary),
            Input::PointerMove(Point::new(center(t).x, center(t).y + 20)),
            Input::PointerUp(center(t), Mouse::Primary),
            Input::PointerLeave,
            Input::KeyDown(Key::Home, Mods::NONE),
        ] {
            send(ui, input);
            frame(ui, W, H);
            if !cfg!(miri) {
                rd.draw(ui);
            }
        }
    };
    cycle(&mut s.ui, &mut rd, s.area);
    cycle(&mut vui, &mut vrd, varea);
    let (before, vbefore) = (s.ui.allocations(), vui.allocations());
    for _ in 0..if cfg!(miri) { 1 } else { 5 } {
        cycle(&mut s.ui, &mut rd, s.area);
        cycle(&mut vui, &mut vrd, varea);
    }
    assert_eq!(s.ui.allocations(), before, "aucune allocation (enfants)");
    assert_eq!(vui.allocations(), vbefore, "aucune allocation (virtuel)");
    // Survoler la poignée ne redessine que la zone.
    let (t, _) = thumb(&s.ui, s.area).unwrap();
    send(&mut s.ui, Input::PointerMove(center(t)));
    assert_eq!(frame(&mut s.ui, W, H).painted, 1);
    if !cfg!(miri) {
        rd.draw(&mut s.ui);
        assert!(rd.equals_full(&s.ui), "rendu partiel = rendu entier");
        assert!(
            vrd.equals_full(&vui),
            "rendu partiel = rendu entier (virtuel)"
        );
    }
}

/// Planche : au repos, poignée survolée, saisie, focus au clavier, en
/// droite-à-gauche, et un milliard de lignes virtuelles au milieu.
fn planche(env: &Env, theme: Theme) -> jaspe_testkit::Pnm {
    let shot = |dir: Dir, act: &dyn Fn(&mut Ui<'_, 'static>, WidgetId)| {
        let mut s = scene(env, dir, 10);
        act(&mut s.ui, s.area);
        frame(&mut s.ui, W, H);
        let mut rd = env.renderer(W, H, theme);
        rd.draw_all(&s.ui);
        common::Shot::crop(&rd, s.ui.rect(s.area).unwrap())
    };
    let hover = |ui: &mut Ui<'_, 'static>, area: WidgetId| {
        let (t, _) = thumb(ui, area).unwrap();
        send(ui, Input::PointerMove(center(t)));
    };
    let grab = |ui: &mut Ui<'_, 'static>, area: WidgetId| {
        let (t, _) = thumb(ui, area).unwrap();
        send(ui, Input::PointerDown(center(t), Mouse::Primary));
        send(
            ui,
            Input::PointerMove(Point::new(center(t).x, center(t).y + 40)),
        );
    };
    let keyboard = |ui: &mut Ui<'_, 'static>, area: WidgetId| {
        focus(ui, area);
        send(ui, Input::KeyDown(Key::End, Mods::NONE));
    };
    let virt = {
        let (mut ui, area) = virtual_scene(env, BILLION);
        ScrollArea::scroll_to(&mut ui, area, BILLION / 2 * LINE + 7).unwrap();
        frame(&mut ui, W, H);
        let mut rd = env.renderer(W, H, theme);
        rd.draw_all(&ui);
        common::Shot::crop(&rd, ui.rect(area).unwrap())
    };
    let rows = vec![
        vec![
            shot(Dir::Ltr, &|_, _| {}),
            shot(Dir::Ltr, &hover),
            shot(Dir::Ltr, &grab),
        ],
        vec![shot(Dir::Ltr, &keyboard), shot(Dir::Rtl, &hover), virt],
    ];
    common::snap_row(&rows, theme)
}

#[test]
#[cfg_attr(
    miri,
    ignore = "planches : rendu entier trop lent sous Miri ; dessin de la zone par les autres tests"
)]
fn scroll_area_sheets_match_their_digest() {
    let env = Env::new();
    assert_digest(
        "zone_defilement_planche_sombre",
        &planche(&env, Theme::Dark),
    );
    assert_digest(
        "zone_defilement_planche_clair",
        &planche(&env, Theme::Light),
    );
}

#[test]
fn the_wheel_passes_to_the_outer_area_at_the_end_of_the_inner_one() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let outer = ScrollArea::add(&mut ui, root).unwrap();
    sized(&mut ui, outer, 200);
    let inner = ScrollArea::add_virtual(
        &mut ui,
        outer,
        Box::new(Stripes {
            lines: 20,
            first: None,
        }),
    )
    .unwrap();
    sized(&mut ui, inner, 100);
    for k in 0..10 {
        Label::add(
            &mut ui,
            outer,
            &format!("Ligne {k}"),
            font::CORPS,
            Token::Texte,
        )
        .unwrap();
    }
    frame(&mut ui, W, H);
    let at = center(ui.rect(inner).unwrap());
    // Le contenu intérieur défile d'abord, jusqu'à son bout (300 px).
    wheel(&mut ui, at, 250);
    assert_eq!((offset(&ui, inner), offset(&ui, outer)), (250, 0));
    wheel(&mut ui, at, 250);
    assert_eq!((offset(&ui, inner), offset(&ui, outer)), (300, 0));
    // Au bout : la zone englobante prend la molette.
    wheel(&mut ui, at, 30);
    assert_eq!((offset(&ui, inner), offset(&ui, outer)), (300, 30));
}

/// Une page qui tient en entier n'est pas un arrêt de tabulation ; dès
/// qu'elle déborde, elle le redevient.
#[test]
fn an_area_without_overflow_is_not_a_tab_stop() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let area = ScrollArea::add(&mut ui, root).unwrap();
    let button = Button::add(&mut ui, root, "Suite", ButtonKind::Normal, false).unwrap();
    let fill = |ui: &mut Ui<'_, '_>, count: usize| {
        for _ in 0..count {
            Label::add(ui, area, "Ligne", font::CORPS, Token::Texte).unwrap();
        }
        frame(ui, W, H);
        let mut work = ui.default_work();
        ui.set_focus(None, false, &mut work).unwrap();
        send(ui, Input::KeyDown(Key::Tab, Mods::NONE));
        ui.focused()
    };
    assert_eq!(fill(&mut ui, 2), Some(button));
    assert_eq!(fill(&mut ui, 40), Some(area));
}
