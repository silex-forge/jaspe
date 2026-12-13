//! La session : pilotes d'un côté (événements bruts, écran), applications
//! de l'autre (clientes dans le même processus), le bureau entre les deux.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Env, SCREEN, look, screen, stones};
use jaspe_desktop::{
    Client, ClientEvent, DesktopTexts, DeviceEvent, Launched, Layout, Look, Mode, Platform, Screen,
    Session, Setup, Shell,
};
use jaspe_geom::{Point, Rect, Size};
use jaspe_raster::{Color, Surface};
use jaspe_theme::{Theme, Token, app_palette};
use jaspe_ui::{Button, Dir, Input};

type Log = Rc<RefCell<Vec<(usize, ClientEvent)>>>;

/// Application témoin : note ce qu'elle reçoit, peint sa zone d'une
/// couleur qui change à chaque caractère tapé.
struct Probe {
    app: usize,
    log: Log,
    typed: u32,
}

impl Client for Probe {
    fn event(&mut self, event: ClientEvent, buffer: &mut Surface, _look: Look) -> Rect {
        self.log.borrow_mut().push((self.app, event));
        match event {
            ClientEvent::Resized(_) => {}
            ClientEvent::Input(Input::Text(_)) => self.typed += 1,
            _ => return Rect::EMPTY,
        }
        let all = buffer.bounds();
        buffer
            .canvas()
            .fill_rect(all, Color::from_argb(0xFF10_2030 + self.typed));
        all
    }
}

struct Probes {
    log: Log,
    refuse: Option<usize>,
}

impl Shell for Probes {
    fn launch(&mut self, app: usize) -> Option<Launched> {
        (self.refuse != Some(app)).then(|| Launched {
            app: format!("App {app}"),
            title: String::new(),
            icon: None,
            size: Size::new(300, 200),
            min: Size::new(120, 80),
            client: Box::new(Probe {
                app,
                log: Rc::clone(&self.log),
                typed: 0,
            }),
        })
    }
}

fn session<'e>(env: &'e Env, log: &Log) -> Session<'e, 'static> {
    Session::new(
        env.fonts(),
        env.atlas.clone(),
        Setup {
            screen: SCREEN,
            look: look(Theme::Light, Dir::Ltr),
            layout: Layout::Us,
        },
        Box::new(stones()),
        Box::new(Probes {
            log: Rc::clone(log),
            refuse: Some(1),
        }),
        &DesktopTexts::FR,
    )
    .unwrap()
}

fn tap(s: &mut Session<'_, '_>, usage: u8) {
    for pressed in [true, false] {
        s.feed(DeviceEvent::Key { usage, pressed }).unwrap();
    }
}

fn point_at(s: &mut Session<'_, '_>, p: Point) {
    let at = s.pointer();
    s.feed(DeviceEvent::Motion {
        dx: p.x - at.x,
        dy: p.y - at.y,
    })
    .unwrap();
    assert_eq!(s.pointer(), p);
}

fn click(s: &mut Session<'_, '_>, p: Point) {
    point_at(s, p);
    for pressed in [true, false] {
        s.feed(DeviceEvent::Button {
            button: Button::Primary,
            pressed,
        })
        .unwrap();
    }
}

fn full(s: &mut Session<'_, '_>) -> Surface {
    let mut whole = screen(SCREEN);
    s.desktop_mut().damage_all();
    s.render(&mut whole).unwrap();
    whole
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition et tests/input.rs la même traduction des entrées"
)]
fn the_silex_key_launches_an_application_that_gets_the_keyboard() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    // Touche Silex, « sil », Entrée : la première pierre est lancée.
    tap(&mut s, 0xE3);
    assert_eq!(s.desktop().seat().mode(), Mode::Launcher);
    for usage in [0x16, 0x0C, 0x0F] {
        tap(&mut s, usage);
    }
    tap(&mut s, 0x28);
    assert_eq!(s.desktop().seat().mode(), Mode::Normal);
    let w = s.desktop().seat().stack().focused().expect("une fenêtre");
    assert_eq!(s.windows(), 1);
    // L'application dessine d'abord, puis apprend qu'elle a le clavier ;
    // rien de ce qui a été tapé dans le lanceur ne lui est parvenu.
    let client = s.desktop().seat().stack().client_rect(w).unwrap();
    assert_eq!(
        log.borrow().as_slice(),
        [
            (0, ClientEvent::Resized(client.size())),
            (0, ClientEvent::Focused)
        ]
    );
    let mut display = screen(SCREEN);
    s.render(&mut display).unwrap();
    let mid = Point::new(client.x0() + 150, client.y0() + 100);
    assert_eq!(display.pixel(mid.x, mid.y), Some(0xFF10_2030));
    // Ce qui est tapé ensuite est pour elle, et ce qu'elle redessine
    // arrive à l'écran sans abîmer plus que sa zone.
    tap(&mut s, 0x04);
    assert!(
        log.borrow()
            .contains(&(0, ClientEvent::Input(Input::Text('a'))))
    );
    let stats = s.render(&mut display).unwrap();
    assert_eq!(display.pixel(mid.x, mid.y), Some(0xFF10_2031));
    assert_eq!(stats.pixels, client.area());
    // Une fenêtre redimensionnée : l'application redessine à la nouvelle
    // taille (ici par le bouton Agrandir).
    let max = s
        .desktop()
        .seat()
        .stack()
        .button_rect(w, jaspe_desktop::FrameButton::Maximize)
        .unwrap();
    click(&mut s, Point::new(max.x0() + 4, max.y0() + 4));
    let grown = s.desktop().seat().stack().client_rect(w).unwrap();
    assert!(grown.area() > client.area());
    assert!(
        log.borrow()
            .contains(&(0, ClientEvent::Resized(grown.size())))
    );
    s.render(&mut display).unwrap();
    assert_eq!(
        display.pixel(grown.x1() - 20, grown.y1() - 20),
        Some(0xFF10_2031)
    );
    assert!(full(&mut s).data() == display.data());
    // Le bouton Fermer : la fenêtre et son application disparaissent.
    let close = s
        .desktop()
        .seat()
        .stack()
        .button_rect(w, jaspe_desktop::FrameButton::Close)
        .unwrap();
    click(&mut s, Point::new(close.x0() + 4, close.y0() + 4));
    assert_eq!(s.windows(), 0);
    assert_eq!(s.desktop().seat().stack().len(), 0);
    s.render(&mut display).unwrap();
    assert!(full(&mut s).data() == display.data());
    // Un lancement refusé par la coquille n'ouvre rien.
    tap(&mut s, 0xE3);
    for usage in [0x05, 0x04, 0x16] {
        tap(&mut s, usage); // « bas » : Basalte, rang 1
    }
    tap(&mut s, 0x28);
    assert_eq!(s.windows(), 0);
    assert_eq!(s.desktop().seat().mode(), Mode::Normal);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_pointer_is_drawn_last_and_moves_cheaply() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    let mut display = screen(SCREEN);
    s.render(&mut display).unwrap();
    let l = look(Theme::Light, Dir::Ltr);
    let ink = Color::from_argb(app_palette(l.scheme, l.theme).get(Token::Texte).argb()).argb();
    let tip = s.pointer();
    assert_eq!(tip, Point::new(640, 360));
    // La pointe du curseur est au point visé, cernée pour se lire partout.
    assert_eq!(display.pixel(tip.x, tip.y), Some(ink));
    point_at(&mut s, Point::new(700, 500));
    let stats = s.render(&mut display).unwrap();
    assert!(stats.pixels <= 2 * 16 * 24, "{stats:?}");
    assert_eq!(display.pixel(700, 500), Some(ink));
    assert_ne!(display.pixel(tip.x, tip.y), Some(ink));
    assert!(full(&mut s).data() == display.data());
    // Au bord de l'écran, le curseur est rogné, jamais hors du tampon.
    point_at(&mut s, Point::new(1279, 719));
    s.render(&mut display).unwrap();
    assert_eq!(display.pixel(1279, 719), Some(ink));
    assert!(full(&mut s).data() == display.data());
}

/// Pilotes de l'essai : une file d'événements et un écran en mémoire.
struct Bench {
    events: Vec<DeviceEvent>,
    display: Surface,
    waits: u32,
}

impl Platform for Bench {
    fn next_event(&mut self) -> Option<DeviceEvent> {
        (!self.events.is_empty()).then(|| self.events.remove(0))
    }
    fn screen(&mut self) -> &mut dyn Screen {
        &mut self.display
    }
    fn wait(&mut self) -> bool {
        self.waits += 1;
        false
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_loop_drains_the_drivers_renders_once_and_waits() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    let key = |usage, pressed| DeviceEvent::Key { usage, pressed };
    let mut bench = Bench {
        events: vec![
            key(0xE3, true),
            key(0xE3, false),
            key(0x28, true),
            key(0x28, false),
            DeviceEvent::Motion { dx: 30, dy: 40 },
        ],
        display: screen(SCREEN),
        waits: 0,
    };
    // `wait` rend `false` : les pilotes s'arrêtent, la boucle rend la main.
    s.run(&mut bench).unwrap();
    assert_eq!(bench.waits, 1);
    assert!(bench.events.is_empty());
    assert_eq!(s.windows(), 1);
    assert_eq!(s.pointer(), Point::new(670, 400));
    assert!(full(&mut s).data() == bench.display.data());
}
