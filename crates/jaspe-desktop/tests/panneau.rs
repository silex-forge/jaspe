//! Le bas du panneau : horloge, périphériques absents, bouton d'arrêt.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod common;

use common::{Env, STONES, click, look, pnm, screen};
use jaspe_desktop::{Desktop, DesktopEvent, Device, FrameButton, Look, RawInput, WindowSpec};
use jaspe_geom::{Point, Rect, Size};
use jaspe_icons::IconId;
use jaspe_raster::{Color, Surface};
use jaspe_testkit::assert_digest;
use jaspe_theme::{Theme, Token, app_palette};
use jaspe_ui::{Button, Dir};

const SMALL: Size = Size::new(800, 600);
/// Le rail du panneau, filet compris.
const PANEL: Rect = Rect::from_ltrb(0, 0, 56, 600);
/// Centre du bouton d'arrêt : 40 px au-dessus de la marge basse de 8 px.
const POWER: Point = Point::new(28, 600 - 8 - 20);

fn light() -> Look {
    look(Theme::Light, Dir::Ltr)
}

fn token(l: Look, t: Token) -> u32 {
    Color::from_argb(app_palette(l.scheme, l.theme).get(t).argb()).argb()
}

fn full(d: &mut Desktop<'_, '_>) -> Surface {
    let mut s = screen(d.seat().screen());
    d.damage_all();
    d.render(&mut s).unwrap();
    s
}

fn open(d: &mut Desktop<'_, '_>, n: usize) {
    for (name, _, icon) in STONES.iter().cycle().take(n) {
        d.open_window(&WindowSpec {
            app: name,
            title: "",
            icon: Some(IconId::of(icon)),
            size: Size::new(300, 200),
            min: Size::new(240, 120),
        })
        .unwrap();
    }
}

/// Pixels du panneau autres que son fond et son filet, entre deux rangées.
fn inked(image: &Surface, l: Look, rows: std::ops::Range<i32>) -> usize {
    let (fond, filet) = (token(l, Token::Systeme), token(l, Token::Bordure));
    rows.flat_map(|y| (0..56).map(move |x| (x, y)))
        .filter(|(x, y)| {
            let p = image.pixel(*x, *y).unwrap();
            p != fond && p != filet
        })
        .count()
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 800 × 600 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_panel_shows_the_clock_the_missing_devices_and_the_power_button() {
    let env = Env::new();
    for (theme, suffix) in [(Theme::Light, "clair"), (Theme::Dark, "sombre")] {
        let mut d = env.desktop(SMALL, look(theme, Dir::Ltr));
        open(&mut d, 2);
        d.set_clock(Some((9, 5))).unwrap();
        d.set_present(Device::Pointer, false).unwrap();
        d.set_present(Device::Keyboard, false).unwrap();
        assert!(!d.present(Device::Pointer) && !d.present(Device::Keyboard));
        assert_digest(&format!("panneau_etats_{suffix}"), &pnm(&full(&mut d)));
        // Le bas du panneau quand tout va bien : le bouton d'arrêt seul.
        d.set_clock(None).unwrap();
        d.set_present(Device::Pointer, true).unwrap();
        d.set_present(Device::Keyboard, true).unwrap();
        assert_digest(&format!("panneau_repos_{suffix}"), &pnm(&full(&mut d)));
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 800 × 600 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_clock_redraws_only_itself() {
    let env = Env::new();
    let l = light();
    let mut d = env.desktop(SMALL, l);
    let mut display = screen(SMALL);
    d.render(&mut display).unwrap();
    // Sans heure : rien entre les boutons et le bouton d'arrêt.
    assert_eq!(inked(&display, l, 100..540), 0);
    d.set_clock(Some((12, 34))).unwrap();
    let stats = d.render(&mut display).unwrap();
    assert!(stats.pixels > 0 && stats.pixels <= 56 * 60, "{stats:?}");
    assert!(inked(&display, l, 480..548) > 0, "l'heure est écrite");
    let before = display.clone();
    // La même minute : rien n'est redessiné.
    d.set_clock(Some((12, 34))).unwrap();
    assert_eq!(d.render(&mut display).unwrap().rects, 0);
    // La minute suivante : le panneau seul, et pas tout le panneau.
    d.set_clock(Some((12, 35))).unwrap();
    let stats = d.render(&mut display).unwrap();
    assert!(stats.pixels > 0 && stats.pixels <= 56 * 60, "{stats:?}");
    assert!(display.data() != before.data());
    for y in 0..600 {
        for x in 56..800 {
            assert_eq!(display.pixel(x, y), before.pixel(x, y), "({x}, {y})");
        }
    }
    assert!(full(&mut d).data() == display.data());
    // Une heure impossible n'est pas écrite.
    d.set_clock(Some((24, 0))).unwrap();
    d.render(&mut display).unwrap();
    assert_eq!(inked(&display, l, 100..540), 0);
    d.set_clock(Some((23, 60))).unwrap();
    d.render(&mut display).unwrap();
    assert_eq!(inked(&display, l, 100..540), 0);
    d.set_clock(Some((23, 59))).unwrap();
    d.render(&mut display).unwrap();
    assert!(inked(&display, l, 480..548) > 0);
    // Plus d'heure : la place est rendue au fond.
    d.set_clock(None).unwrap();
    d.render(&mut display).unwrap();
    assert_eq!(inked(&display, l, 100..540), 0);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 800 × 600 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn a_missing_pointer_is_said_and_its_cursor_is_not_drawn() {
    let env = Env::new();
    let l = light();
    let mut d = env.desktop(SMALL, l);
    d.set_cursor(true);
    let tip = Point::new(400, 300);
    d.handle(RawInput::PointerMove(tip)).unwrap();
    let ink = token(l, Token::Texte);
    let mut display = screen(SMALL);
    d.render(&mut display).unwrap();
    assert_eq!(display.pixel(tip.x, tip.y), Some(ink));
    assert_eq!(inked(&display, l, 100..540), 0);
    assert!(d.present(Device::Pointer));
    d.set_present(Device::Pointer, false).unwrap();
    d.render(&mut display).unwrap();
    assert_ne!(display.pixel(tip.x, tip.y), Some(ink), "curseur effacé");
    assert!(
        inked(&display, l, 480..548) > 0,
        "« sans souris » est écrit"
    );
    assert!(full(&mut d).data() == display.data());
    // Le dire deux fois ne redessine rien.
    d.set_present(Device::Pointer, false).unwrap();
    assert_eq!(d.render(&mut display).unwrap().rects, 0);
    // La souris revient : le curseur aussi, le bandeau s'en va.
    d.set_present(Device::Pointer, true).unwrap();
    d.render(&mut display).unwrap();
    assert_eq!(display.pixel(tip.x, tip.y), Some(ink));
    assert_eq!(inked(&display, l, 100..540), 0);
    // Le clavier manque : dit aussi, le curseur reste.
    d.set_present(Device::Keyboard, false).unwrap();
    d.render(&mut display).unwrap();
    assert!(
        inked(&display, l, 480..548) > 0,
        "« sans clavier » est écrit"
    );
    assert_eq!(display.pixel(tip.x, tip.y), Some(ink));
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 800 × 600 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_power_button_asks_to_power_off() {
    let env = Env::new();
    let mut d = env.desktop(SMALL, light());
    open(&mut d, 1);
    d.drain().for_each(drop);
    // Ailleurs dans le panneau : rien.
    click(&mut d, Point::new(28, 300));
    assert!(!d.drain().any(|e| e == DesktopEvent::PowerOff));
    click(&mut d, POWER);
    let asked: Vec<DesktopEvent> = d.drain().filter(|e| *e == DesktopEvent::PowerOff).collect();
    assert_eq!(asked, [DesktopEvent::PowerOff]);
    // Le bouton est dessiné : une icône au trait dans son puits.
    let image = full(&mut d);
    assert!(inked(&image, light(), 552..592) > 0);
    assert!(PANEL.contains(POWER));
}

/// Le bas du panneau prend sa place aux boutons des fenêtres, jamais
/// l'inverse : plus il porte d'états, plus de boutons sont comptés.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 800 × 600 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_footer_takes_its_room_from_the_window_buttons() {
    let env = Env::new();
    let mut d = env.desktop(SMALL, light());
    open(&mut d, 14);
    let bare = d.panel_hidden();
    assert!(bare > 0);
    d.set_clock(Some((12, 34))).unwrap();
    let clocked = d.panel_hidden();
    assert!(clocked > bare, "{clocked} > {bare}");
    d.set_present(Device::Pointer, false).unwrap();
    d.set_present(Device::Keyboard, false).unwrap();
    let loaded = d.panel_hidden();
    assert!(loaded > clocked && loaded < 14, "{loaded}");
    assert_digest("panneau_charge_clair", &pnm(&full(&mut d)));
    d.set_clock(None).unwrap();
    d.set_present(Device::Pointer, true).unwrap();
    d.set_present(Device::Keyboard, true).unwrap();
    assert_eq!(d.panel_hidden(), bare);
}

/// Rangées de l'indicateur de confiance, sous le bouton-logo.
const TRUST: std::ops::Range<i32> = 52..84;

/// L'indicateur de confiance dit qui reçoit le clavier, en négatif pour le
/// système seulement. Une application agrandie, poussée contre le panneau ou
/// qui se nomme comme lui n'en change pas un pixel.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 800 × 600 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_trust_indicator_says_who_has_the_keyboard_and_no_application_reaches_it() {
    let env = Env::new();
    let l = light();
    let strip = |image: &Surface| -> Vec<u32> {
        TRUST
            .flat_map(|y| (0..56).map(move |x| (x, y)))
            .map(|(x, y)| image.pixel(x, y).unwrap())
            .collect()
    };
    let filled =
        |p: &[u32]| p.iter().filter(|c| **c == token(l, Token::Texte)).count() * 2 > p.len();
    let spec = |app| WindowSpec {
        app,
        title: "",
        icon: None,
        size: Size::new(300, 200),
        min: Size::new(240, 120),
    };
    let mut d = env.desktop(SMALL, l);
    let nobody = strip(&full(&mut d));
    let a = d.open_window(&spec("Notes")).unwrap();
    let notes = strip(&full(&mut d));
    assert!(notes != nobody && !filled(&notes));
    // Tout son tampon d'une couleur, agrandie puis poussée sur le panneau.
    let paint = |d: &mut Desktop<'_, '_>| {
        let buffer = d.buffer(a).unwrap();
        let all = buffer.bounds();
        buffer
            .canvas()
            .fill_rect(all, Color::from_argb(token(l, Token::Texte)));
        d.damage_client(a, all);
    };
    let bar = d.seat().stack().rect(a).unwrap().origin();
    let bar = Point::new(bar.x + 100, bar.y + 18);
    d.handle(RawInput::PointerDown(bar, Button::Primary))
        .unwrap();
    d.handle(RawInput::PointerMove(Point::new(60, 20))).unwrap();
    d.handle(RawInput::PointerUp(Point::new(60, 20), Button::Primary))
        .unwrap();
    assert!(d.seat().stack().rect(a).unwrap().x0() < 0, "sur le panneau");
    paint(&mut d);
    assert!(strip(&full(&mut d)) == notes, "poussée");
    let maximize = d
        .seat()
        .stack()
        .button_rect(a, FrameButton::Maximize)
        .unwrap();
    click(&mut d, Point::new(maximize.x0() + 5, maximize.y0() + 5));
    assert!(d.seat().stack().is_maximized(a));
    paint(&mut d);
    assert!(strip(&full(&mut d)) == notes, "agrandie");
    // Le système : en négatif, et une application du même nom ne l'est pas.
    let s = d.open_system_window(&spec("Silex")).unwrap();
    let mut display = full(&mut d);
    let system = strip(&display);
    assert!(filled(&system));
    d.close_window(s).unwrap();
    d.render(&mut display).unwrap();
    assert!(strip(&display) == notes, "rendu suivi");
    d.open_window(&spec("Système")).unwrap();
    assert!(!filled(&strip(&full(&mut d))));
    // Un nom trop long s'abrège par la fin : son début se lit.
    let long = [
        "Une application interminable",
        "Une application au nom long",
    ]
    .map(|app| {
        d.open_window(&spec(app)).unwrap();
        strip(&full(&mut d))
    });
    assert!(!filled(&long[0]) && long[0] != notes);
    assert!(long[0] == long[1], "le même début, le même abrégé");
}
