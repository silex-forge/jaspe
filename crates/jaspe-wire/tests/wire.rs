//! Le protocole d'affichage sur l'hôte : le codage, puis une application
//! et un compositeur reliés par un faux transport (un appel synchrone de
//! quatre mots, une mémoire partagée, un signal).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::RefCell;
use std::rc::Rc;

use jaspe_geom::{Point, Rect, Scale, Size};
use jaspe_raster::{Color, Surface};
use jaspe_theme::{Scheme, Theme};
use jaspe_ui::{Button, Dir, Input, Key, Mods};
use jaspe_wire::{
    App, Config, Event, Lost, MAX_QUEUE, MAX_SIDE, Port, Remote, Request, SharedRead, SharedWrite,
    Status, Step, Transport, VERSION, Window, WireError, Words,
};

fn config(width: u32, height: u32, scale: u8) -> Config {
    Config {
        size: Size::new(width, height),
        scale: Scale::new(scale).unwrap(),
        scheme: Scheme::DEFAULT,
        theme: Theme::Dark,
        dir: Dir::Ltr,
    }
}

fn inputs() -> Vec<Input> {
    let mut all = vec![
        Input::PointerMove(Point::new(-3, 70_000)),
        Input::PointerDown(Point::new(1, 2), Button::Primary),
        Input::PointerDown(Point::new(1, 2), Button::Middle),
        Input::PointerUp(Point::new(i32::MIN, i32::MAX), Button::Secondary),
        Input::PointerLeave,
        Input::Wheel {
            at: Point::new(5, 6),
            dx: -120,
            dy: 3200,
        },
        Input::KeyDown(Key::Char('é'), Mods::NONE),
        Input::KeyDown(
            Key::Char('\u{10FFFF}'),
            Mods {
                shift: true,
                ctrl: true,
                alt: true,
                logo: true,
                repeat: true,
            },
        ),
        Input::Text('ß'),
        Input::Text('\0'),
        Input::Blur,
    ];
    for key in [
        Key::Tab,
        Key::Enter,
        Key::Space,
        Key::Escape,
        Key::Left,
        Key::Right,
        Key::Up,
        Key::Down,
        Key::Home,
        Key::End,
        Key::PageUp,
        Key::PageDown,
        Key::Backspace,
        Key::Delete,
    ] {
        all.push(Input::KeyDown(key, Mods::CTRL));
    }
    all
}

/// Tout ce qui se code se décode à l'identique, et les codes sont tous
/// différents.
#[test]
fn every_message_survives_the_wire() {
    let requests = [
        Request::Hello { version: VERSION },
        Request::Hello { version: 255 },
        Request::Attach {
            size: Size::new(MAX_SIDE, 1),
        },
        Request::Attach {
            size: Size::new(0, 0),
        },
        Request::Commit {
            rect: Rect::from_ltrb(-5, 0, 800, 600),
        },
        Request::NextEvent,
        Request::Bye,
    ];
    let mut seen: Vec<Words> = Vec::new();
    for r in requests {
        let words = r.encode();
        assert_eq!(Request::decode(words), Some(r));
        assert!(!seen.contains(&words));
        seen.push(words);
    }
    let mut events = vec![Event::Focused, Event::CloseRequested];
    for theme in Theme::ALL {
        for scheme in Scheme::ALL {
            for (dir, scale) in [(Dir::Ltr, 1), (Dir::Rtl, 3)] {
                events.push(Event::Configure(Config {
                    scheme,
                    theme,
                    dir,
                    ..config(1440, 900, scale)
                }));
            }
        }
    }
    events.extend(inputs().into_iter().map(Event::Input));
    let mut seen: Vec<[u64; 3]> = Vec::new();
    for e in events {
        let words = e.encode();
        assert_eq!(Event::decode(words), Some(e), "{e:?}");
        assert!(!seen.contains(&words), "{e:?}");
        seen.push(words);
    }
    for n in 0..8 {
        let status = Status::from_number(n).unwrap();
        assert_eq!(status.number(), n);
        assert_eq!(
            Status::of(status.reply([1, 2, 3])),
            Some((status, [1, 2, 3]))
        );
    }
    assert_eq!(Status::from_number(8), None);
    assert_eq!(Status::of([0x100, 0, 0, 0]), None);
}

/// Un message hors du format est refusé : opération inconnue, bits
/// réservés, taille démesurée, rectangle à l'envers, caractère qui n'en
/// est pas un, touche, bouton, échelle ou sens inconnus.
#[test]
fn malformed_messages_are_refused() {
    for bad in [
        [0, 0, 0, 0],
        [6, 0, 0, 0],
        [1 | (1 << 16), 0, 0, 0],
        [1, 1, 0, 0],
        [1, 0, 0, 1],
        [2 | (1 << 8), 1, 0, 0],
        [2, u64::from(MAX_SIDE + 1), 0, 0],
        [2, u64::from(MAX_SIDE + 1) << 32, 0, 0],
        [2, 1, 1, 0],
        [3, 5, 4, 0],
        [3, 5 << 32, 4 << 32, 0],
        [3, 0, 0, 1],
        [4, 1, 0, 0],
        [4 | (1 << 8), 0, 0, 0],
        [5, 0, 1, 0],
    ] {
        assert_eq!(Request::decode(bad), None, "{bad:x?}");
    }
    let input = |kind: u64, button: u64, mods: u64, key: u64| {
        2 | (kind << 8) | (button << 16) | (mods << 24) | (key << 32)
    };
    for bad in [
        [0, 0, 0],
        [5, 0, 0],
        [3, 1, 0],
        [4, 0, 1],
        [3 | (1 << 8), 0, 0],
        // Configuration : échelle nulle, thème, sens ou schéma inconnus,
        // taille démesurée, bits réservés.
        [1, 0, 1],
        [1, 1 | (9 << 8), 1],
        [1, 1 | (2 << 16), 1],
        [1, 1 | (200 << 24), 1],
        [1, 1, u64::from(MAX_SIDE + 1)],
        [1, 1 | (1 << 32), 1],
        [1 | (1 << 8), 1, 1],
        // Entrées.
        [input(0, 0, 0, 0), 0, 0],
        [input(9, 0, 0, 0), 0, 0],
        [input(1, 1, 0, 0), 0, 0],
        [input(1, 0, 0, 0), 0, 1],
        [input(2, 3, 0, 0), 0, 0],
        [input(4, 0, 0, 0), 1, 0],
        [input(6, 0, 0, 0), 0, 0],
        [input(6, 0, 0, 16), 0, 0],
        [input(6, 0, 32, 1), 0, 0],
        [input(6, 0, 0, 1), 1, 0],
        [input(6, 0, 0, 15), 0xD800, 0],
        [input(6, 0, 0, 15), 1 << 32, 0],
        [input(7, 0, 0, 0), 0x11_0000, 0],
        [input(7, 0, 1, 0), 65, 0],
        [input(8, 0, 0, 0), 1, 0],
        [input(1, 0, 0, 0) | (1 << 48), 0, 0],
    ] {
        assert_eq!(Event::decode(bad), None, "{bad:x?}");
    }
}

/// Mémoire partagée du faux : la même des deux côtés.
#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Vec<u32>>>);

impl SharedWrite for Shared {
    fn write(&mut self, first: usize, pixels: &[u32]) -> bool {
        let mut all = self.0.borrow_mut();
        let Some(to) = first
            .checked_add(pixels.len())
            .and_then(|end| all.get_mut(first..end))
        else {
            return false;
        };
        to.copy_from_slice(pixels);
        true
    }
}

impl SharedRead for Shared {
    fn len(&self) -> usize {
        self.0.borrow().len()
    }
    fn read(&self, first: usize, out: &mut [u32]) -> bool {
        let all = self.0.borrow();
        let Some(from) = first
            .checked_add(out.len())
            .and_then(|end| all.get(first..end))
        else {
            return false;
        };
        out.copy_from_slice(from);
        true
    }
}

/// Le fil du faux : une demande, sa réponse, les signaux comptés.
#[derive(Default)]
struct Wire {
    request: Option<(Words, Option<Shared>)>,
    reply: Option<Words>,
    signals: u32,
}

struct CompositorEnd(Rc<RefCell<Wire>>);

impl Port for CompositorEnd {
    type Memory = Shared;
    fn receive(&mut self) -> Option<(Words, Option<Shared>)> {
        self.0.borrow_mut().request.take()
    }
    fn reply(&mut self, words: Words) {
        self.0.borrow_mut().reply = Some(words);
    }
    fn signal(&mut self) {
        self.0.borrow_mut().signals += 1;
    }
}

/// Le compositeur du faux : une fenêtre et son tampon.
struct Host {
    window: Window<CompositorEnd>,
    buffer: Surface,
    shown: Vec<Rect>,
}

impl Host {
    fn serve(&mut self) {
        let shown = self.window.serve(&mut self.buffer);
        if !shown.is_empty() {
            self.shown.push(shown);
        }
    }

    /// La fenêtre change : tampon neuf, comme le fait le bureau.
    fn resize(&mut self, config: Config) {
        self.buffer = Surface::scaled(config.size, config.scale, FILL).unwrap();
        self.window.configure(config);
    }
}

const FILL: Color = Color::from_argb(0xFF11_1111);

struct AppEnd {
    wire: Rc<RefCell<Wire>>,
    host: Rc<RefCell<Host>>,
    waits: u32,
}

impl Transport for AppEnd {
    type Memory = Shared;
    fn share(&mut self, pixels: usize) -> Result<Shared, Lost> {
        Ok(Shared(Rc::new(RefCell::new(vec![0; pixels]))))
    }
    fn call(&mut self, words: Words, memory: Option<&Shared>) -> Result<Words, Lost> {
        self.wire.borrow_mut().request = Some((words, memory.cloned()));
        // L'appel est synchrone : le compositeur sert avant le retour.
        self.host.borrow_mut().serve();
        self.wire.borrow_mut().reply.take().ok_or(Lost)
    }
    fn wait(&mut self) -> Result<(), Lost> {
        self.waits += 1;
        Err(Lost)
    }
}

fn pair(c: Config) -> (Rc<RefCell<Host>>, AppEnd) {
    let wire = Rc::new(RefCell::new(Wire::default()));
    let host = Rc::new(RefCell::new(Host {
        window: Window::new(CompositorEnd(wire.clone()), c),
        buffer: Surface::scaled(c.size, c.scale, FILL).unwrap(),
        shown: Vec::new(),
    }));
    let end = AppEnd {
        wire,
        host: host.clone(),
        waits: 0,
    };
    (host, end)
}

/// Appel brut d'une application qui ne suit pas la bibliothèque.
fn raw(end: &mut AppEnd, words: Words, memory: Option<&Shared>) -> Status {
    Status::of(end.call(words, memory).unwrap()).unwrap().0
}

/// Application d'essai : un fond à la configuration, un carré de dix
/// unités à chaque caractère saisi.
#[derive(Default)]
struct Paint {
    seen: Vec<Event>,
}

const BACK: u32 = 0xFF20_4060;
const SQUARE: u32 = 0x8033_CC99;

impl App for Paint {
    fn event(&mut self, event: Event, buffer: &mut Surface) -> Rect {
        self.seen.push(event);
        match event {
            Event::Configure(c) => {
                let all = Rect::from_origin_size(Point::ORIGIN, c.size);
                buffer.canvas().fill_rect(all, Color::from_argb(BACK));
                all
            }
            Event::Input(Input::Text(_)) => {
                let square = Rect::from_ltrb(5, 5, 15, 15);
                // Par le canevas, qui multiplie par l'échelle de la surface.
                buffer
                    .canvas()
                    .fill_rect(square, Color::from_argb(SQUARE | 0xFF00_0000));
                square
            }
            _ => Rect::EMPTY,
        }
    }
}

fn count(s: &Surface, argb: u32) -> usize {
    s.data().iter().filter(|p| **p == argb).count()
}

/// De bout en bout : l'application salue, attache sa surface, dessine ;
/// le tampon de la fenêtre montre ce qu'elle a dessiné, une zone abîmée à
/// la fois ; elle suit un changement de taille et d'échelle, puis la
/// fermeture.
#[test]
fn an_application_draws_in_its_window_through_the_protocol() {
    let first = config(60, 40, 1);
    let (host, end) = pair(first);
    let mut remote = Remote::connect(end, Paint::default()).unwrap();
    assert_eq!(remote.config(), first);
    assert_eq!(remote.app().seen, [Event::Configure(first)]);
    {
        let h = host.borrow();
        assert_eq!(count(&h.buffer, BACK), 60 * 40, "toute la fenêtre");
        assert_eq!(h.shown, [Rect::from_ltrb(0, 0, 60, 40)]);
    }
    // Rien n'attend.
    assert_eq!(remote.step(), Ok(Step::Idle));
    // Un caractère : un carré, et lui seul est montré.
    host.borrow_mut()
        .window
        .push(Event::Input(Input::Text('a')));
    assert_eq!(remote.step(), Ok(Step::Handled));
    {
        let h = host.borrow();
        assert_eq!(count(&h.buffer, 0xFF33_CC99), 100);
        assert_eq!(count(&h.buffer, BACK), 60 * 40 - 100);
        assert_eq!(h.shown.last(), Some(&Rect::from_ltrb(5, 5, 15, 15)));
    }
    // Le focus ne fait rien dessiner : rien n'est validé.
    let shown = host.borrow().shown.len();
    host.borrow_mut().window.push(Event::Focused);
    assert_eq!(remote.step(), Ok(Step::Handled));
    assert_eq!(host.borrow().shown.len(), shown);
    // La fenêtre grandit et passe à l'échelle 2 : surface neuve, tout
    // redessiné, en pixels.
    let second = config(80, 50, 2);
    host.borrow_mut().resize(second);
    assert_eq!(count(&host.borrow().buffer, BACK), 0);
    assert_eq!(remote.step(), Ok(Step::Handled));
    assert_eq!(remote.config(), second);
    {
        let h = host.borrow();
        assert_eq!(count(&h.buffer, BACK), 160 * 100);
        assert_eq!(h.shown.last(), Some(&Rect::from_ltrb(0, 0, 80, 50)));
    }
    host.borrow_mut()
        .window
        .push(Event::Input(Input::Text('b')));
    assert_eq!(remote.step(), Ok(Step::Handled));
    {
        let h = host.borrow();
        assert_eq!(
            count(&h.buffer, 0xFF33_CC99),
            400,
            "dix unités, vingt pixels"
        );
        assert_eq!(h.shown.last(), Some(&Rect::from_ltrb(5, 5, 15, 15)));
    }
    // Fermeture demandée : l'application la voit, s'en va, la fenêtre le
    // sait.
    host.borrow_mut().window.push(Event::CloseRequested);
    assert!(!host.borrow().window.closed());
    assert_eq!(remote.step(), Ok(Step::Closed));
    assert!(host.borrow().window.closed());
    assert_eq!(remote.app().seen.last(), Some(&Event::CloseRequested));
    assert_eq!(remote.step(), Ok(Step::Closed));
}

/// `run` tourne jusqu'à la fermeture et attend quand rien ne vient.
#[test]
fn run_waits_when_idle_and_stops_when_closed() {
    let (host, end) = pair(config(20, 10, 1));
    let remote = Remote::connect(end, Paint::default()).unwrap();
    host.borrow_mut().window.push(Event::Focused);
    host.borrow_mut().window.push(Event::CloseRequested);
    assert_eq!(remote.run(), Ok(()));
    let (host, end) = pair(config(20, 10, 1));
    let remote = Remote::connect(end, Paint::default()).unwrap();
    host.borrow_mut().window.push(Event::Focused);
    // Le faux refuse d'attendre : `run` s'arrête sur le lien perdu, après
    // avoir vidé la file.
    assert_eq!(remote.run(), Err(WireError::Lost));
    assert_eq!(host.borrow().window.queued(), 0);
}

/// La fenêtre change pendant que l'application dessine pour l'ancienne
/// taille : rien de périmé n'est montré, et la configuration suivante
/// remet tout d'aplomb.
#[test]
fn a_stale_surface_is_never_shown() {
    let (host, mut end) = pair(config(30, 20, 1));
    assert_eq!(
        raw(&mut end, Request::Hello { version: VERSION }.encode(), None),
        Status::Ok
    );
    let memory = end.share(30 * 20).unwrap();
    let attach = Request::Attach {
        size: Size::new(30, 20),
    };
    assert_eq!(raw(&mut end, attach.encode(), Some(&memory)), Status::Ok);
    memory.0.borrow_mut().fill(0xFFAA_0000);
    host.borrow_mut().resize(config(40, 20, 1));
    let commit = Request::Commit {
        rect: Rect::from_ltrb(0, 0, 30, 20),
    };
    assert_eq!(raw(&mut end, commit.encode(), None), Status::NoSurface);
    assert_eq!(
        raw(&mut end, attach.encode(), Some(&memory)),
        Status::BadSize
    );
    assert_eq!(count(&host.borrow().buffer, 0xFFAA_0000), 0);
    assert!(host.borrow().shown.is_empty());
    // L'événement de configuration attend ; une surface à la bonne taille
    // est acceptée.
    let (status, payload) =
        Status::of(end.call(Request::NextEvent.encode(), None).unwrap()).unwrap();
    assert_eq!(status, Status::Ok);
    assert_eq!(
        Event::decode(payload),
        Some(Event::Configure(config(40, 20, 1)))
    );
    let memory = end.share(40 * 20).unwrap();
    memory.0.borrow_mut().fill(0x00BB_0000);
    let attach = Request::Attach {
        size: Size::new(40, 20),
    };
    assert_eq!(raw(&mut end, attach.encode(), Some(&memory)), Status::Ok);
    // Un rectangle qui déborde est rogné à la surface ; l'alpha de
    // l'application est ignoré.
    let commit = Request::Commit {
        rect: Rect::from_ltrb(-10, 10, 500, 500),
    };
    assert_eq!(raw(&mut end, commit.encode(), None), Status::Ok);
    assert_eq!(count(&host.borrow().buffer, 0xFFBB_0000), 40 * 10);
    assert_eq!(host.borrow().shown, [Rect::from_ltrb(0, 10, 40, 20)]);
}

/// Une application qui ne suit pas les règles est refusée à chaque pas,
/// sans que la fenêtre en souffre.
#[test]
fn a_hostile_application_is_refused() {
    let (host, mut end) = pair(config(30, 20, 2));
    let memory = end.share(60 * 40).unwrap();
    let attach = Request::Attach {
        size: Size::new(60, 40),
    };
    // Avant de saluer : rien n'est servi.
    for words in [
        attach.encode(),
        Request::NextEvent.encode(),
        Request::Bye.encode(),
    ] {
        assert_eq!(raw(&mut end, words, Some(&memory)), Status::BadRequest);
    }
    assert!(!host.borrow().window.closed());
    assert_eq!(raw(&mut end, [0xFF, 0, 0, 0], None), Status::BadRequest);
    assert_eq!(
        raw(
            &mut end,
            Request::Hello {
                version: VERSION + 1
            }
            .encode(),
            None
        ),
        Status::BadVersion
    );
    assert_eq!(
        raw(&mut end, Request::NextEvent.encode(), None),
        Status::BadRequest
    );
    assert_eq!(
        raw(&mut end, Request::Hello { version: VERSION }.encode(), None),
        Status::Ok
    );
    // Sans mémoire, avec une mémoire trop petite, à la mauvaise taille.
    assert_eq!(raw(&mut end, attach.encode(), None), Status::BadMemory);
    let small = end.share(60 * 40 - 1).unwrap();
    assert_eq!(
        raw(&mut end, attach.encode(), Some(&small)),
        Status::BadMemory
    );
    let other = Request::Attach {
        size: Size::new(30, 20),
    };
    assert_eq!(
        raw(&mut end, other.encode(), Some(&memory)),
        Status::BadSize
    );
    let commit = Request::Commit {
        rect: Rect::from_ltrb(0, 0, 60, 40),
    };
    assert_eq!(raw(&mut end, commit.encode(), None), Status::NoSurface);
    // Une mémoire qui rétrécit après avoir été acceptée : la copie
    // s'arrête, la demande est refusée.
    assert_eq!(raw(&mut end, attach.encode(), Some(&memory)), Status::Ok);
    memory.0.borrow_mut().truncate(100);
    assert_eq!(raw(&mut end, commit.encode(), None), Status::BadMemory);
    assert!(host.borrow().shown.is_empty());
    // Partie : tout est refusé ensuite.
    assert_eq!(raw(&mut end, Request::Bye.encode(), None), Status::Ok);
    assert!(host.borrow().window.closed());
    assert_eq!(
        raw(&mut end, Request::Hello { version: VERSION }.encode(), None),
        Status::Closed
    );
    assert_eq!(raw(&mut end, commit.encode(), None), Status::Closed);
}

/// La file est bornée : les déplacements du pointeur se fondent, les
/// entrées en trop sont perdues et comptées, le focus, la fermeture et la
/// configuration entrent toujours.
#[test]
fn the_queue_is_bounded_and_keeps_what_matters() {
    let (host, mut end) = pair(config(30, 20, 1));
    let mut h = host.borrow_mut();
    // Avant le salut, la configuration n'est pas mise en file : la réponse
    // au salut la porte.
    h.window.configure(config(32, 20, 1));
    assert_eq!(h.window.queued(), 0);
    drop(h);
    let reply = end
        .call(Request::Hello { version: VERSION }.encode(), None)
        .unwrap();
    let (_, [look, size, _]) = Status::of(reply).unwrap();
    assert_eq!(
        Event::decode([1, look, size]),
        Some(Event::Configure(config(32, 20, 1)))
    );
    let mut h = host.borrow_mut();
    let signals = || end.wire.borrow().signals;
    let before = signals();
    for x in 0..10 {
        h.window
            .push(Event::Input(Input::PointerMove(Point::new(x, 0))));
    }
    assert_eq!(h.window.queued(), 1, "un seul déplacement");
    assert_eq!(signals(), before + 1);
    h.window.push(Event::Focused);
    h.window.push(Event::Focused);
    assert_eq!(h.window.queued(), 2);
    for i in 0..(u32::try_from(MAX_QUEUE).unwrap() + 6) {
        h.window.push(Event::Input(Input::Text(
            char::from_u32(65 + i % 20).unwrap(),
        )));
    }
    assert_eq!((h.window.queued(), h.window.lost()), (MAX_QUEUE, 8));
    // File pleine : ce qui compte entre quand même.
    h.window.push(Event::CloseRequested);
    h.window.push(Event::CloseRequested);
    h.window.configure(config(40, 30, 1));
    h.window.configure(config(50, 30, 1));
    assert_eq!(h.window.queued(), MAX_QUEUE + 2);
    drop(h);
    let mut events = Vec::new();
    loop {
        let (status, payload) =
            Status::of(end.call(Request::NextEvent.encode(), None).unwrap()).unwrap();
        if status == Status::Empty {
            break;
        }
        events.push(Event::decode(payload).unwrap());
    }
    assert_eq!(events.len(), MAX_QUEUE + 2);
    assert_eq!(
        events[0],
        Event::Input(Input::PointerMove(Point::new(9, 0)))
    );
    assert_eq!(events[1], Event::Focused);
    assert_eq!(
        &events[MAX_QUEUE..],
        [Event::CloseRequested, Event::Configure(config(50, 30, 1))]
    );
}
