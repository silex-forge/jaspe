//! La session : pilotes d'un côté (événements bruts, écran), applications
//! de l'autre (clientes dans le même processus), le bureau entre les deux.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use common::{Env, SCREEN, look, screen, stones};
use jaspe_desktop::{
    Client, ClientEvent, ClientRequest, DesktopTexts, Device, DeviceEvent, FrameButton, Launched,
    Layout, Look, Mode, Platform, REPEAT_DELAY_MS, REPEAT_INTERVAL_MS, Request, Screen, Session,
    Setup, Shell, Time,
};
use jaspe_geom::{Point, Rect, Size};
use jaspe_gpu::Card;
use jaspe_gpu::fake::FakeCard;
use jaspe_raster::{Color, Surface};
use jaspe_theme::{Theme, Token, app_palette};
use jaspe_ui::{Button, Dir, Input};
use jaspe_wipe::witness;

type Log = Rc<RefCell<Vec<(usize, ClientEvent)>>>;

std::thread_local! {
    /// Les avis de verrouillage reçus par les sondes : (application, verrouillé).
    static LOCKS: RefCell<Vec<(usize, bool)>> = const { RefCell::new(Vec::new()) };
}

std::thread_local! {
    /// Ce que le poste de la sonde dit du volume à la prochaine question.
    static VOLUME: RefCell<Option<bool>> = const { RefCell::new(None) };
    /// Ce que le poste a su, dans l'ordre : questions urgentes (« ? »), avis
    /// du bureau (« locked »), ouvertures de fenêtre (« launch n »).
    static CLOSED: Cell<bool> = const { Cell::new(false) };
    /// Le poste n'a rien à verrouiller, et le dit.
    static NOTHING: Cell<bool> = const { Cell::new(false) };
    static TRACE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn trace() -> Vec<String> {
    TRACE.with(|t| std::mem::take(&mut *t.borrow_mut()))
}

fn locks() -> Vec<(usize, bool)> {
    LOCKS.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

/// Application témoin : note ce qu'elle reçoit, peint sa zone d'une
/// couleur qui change à chaque caractère tapé.
struct Probe {
    app: usize,
    log: Log,
    typed: u32,
    /// Ce que la sonde demande au bureau : lancer une application (un
    /// chiffre saisi), fermer sa fenêtre (« x »), changer son titre (« t »).
    ask: Option<ClientRequest>,
    /// La sonde refuse qu'on la ferme (« h » bascule).
    hold: bool,
    /// Un secret se tape (« k » bascule).
    secret: bool,
}

impl Client for Probe {
    fn exposure(&self) -> jaspe_desktop::Exposure {
        jaspe_desktop::Exposure::Shareable
    }
    fn event(&mut self, event: ClientEvent, buffer: &mut Surface, _look: Look) -> Rect {
        self.log.borrow_mut().push((self.app, event));
        match event {
            ClientEvent::Resized(_) => {}
            ClientEvent::Input(Input::Text(c)) => {
                self.typed += 1;
                self.ask = match c {
                    'x' => Some(ClientRequest::Close),
                    't' => Some(ClientRequest::Title(String::from("Un document"))),
                    'p' => Some(ClientRequest::PowerOff),
                    'l' => Some(ClientRequest::VolumeLocked(true)),
                    'u' => Some(ClientRequest::VolumeLocked(false)),
                    'h' => {
                        self.hold = !self.hold;
                        None
                    }
                    'k' => {
                        self.secret = !self.secret;
                        None
                    }
                    _ => c.to_digit(10).map(|d| ClientRequest::Launch(d as usize)),
                };
            }
            _ => return Rect::EMPTY,
        }
        let all = buffer.bounds();
        buffer
            .canvas()
            .fill_rect(all, Color::from_argb(0xFF10_2030 + self.typed));
        all
    }

    fn request(&mut self) -> Option<ClientRequest> {
        self.ask.take()
    }

    fn volume_locked(&mut self, locked: bool, buffer: &mut Surface, _look: Look) -> Rect {
        LOCKS.with(|l| l.borrow_mut().push((self.app, locked)));
        let all = buffer.bounds();
        buffer
            .canvas()
            .fill_rect(all, Color::from_argb(0xFF00_0000));
        all
    }

    fn shows_volume(&self) -> bool {
        self.app == 0
    }

    fn may_close(&mut self) -> bool {
        !self.hold
    }

    fn typing_secret(&self) -> bool {
        self.secret
    }

    /// Autant de caractères tapés, autant d'aides demandées.
    fn help_variant(&self) -> u8 {
        self.typed as u8
    }
}

struct Probes {
    log: Log,
    refuse: Option<usize>,
    /// Application à instance unique.
    single: Option<usize>,
    /// Confirmation d'arrêt : ce rang est la surface du système que le
    /// bouton d'alimentation ouvre.
    power: Option<usize>,
}

impl Shell for Probes {
    fn launch(&mut self, app: usize) -> Option<Launched> {
        TRACE.with(|t| t.borrow_mut().push(format!("launch {app}")));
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
                ask: None,
                hold: false,
                secret: false,
            }),
        })
    }

    fn single(&self, app: usize) -> bool {
        self.single == Some(app)
    }

    fn volume_locked(&mut self, urgent: bool) -> Option<bool> {
        if urgent {
            TRACE.with(|t| t.borrow_mut().push(String::from("?")));
        }
        VOLUME.with(|v| v.borrow_mut().take())
    }

    /// Ferme pour de bon seulement si l'essai l'a prévu, et demande alors
    /// l'application 0.
    fn lock(&mut self) -> Option<usize> {
        TRACE.with(|t| t.borrow_mut().push(String::from("lock")));
        (CLOSED.with(Cell::get) || NOTHING.with(Cell::get)).then_some(0)
    }

    fn closed(&self) -> bool {
        CLOSED.with(Cell::get)
    }

    fn volume_notice(&mut self, locked: bool) {
        TRACE.with(|t| t.borrow_mut().push(format!("notice {locked}")));
    }

    fn system(&self, app: usize) -> bool {
        self.power == Some(app)
    }

    fn power_dialog(&self) -> Option<usize> {
        self.power
    }

    fn is_help(&self, app: usize) -> bool {
        app == 9
    }

    /// L'application 5 peut dire que le volume se ferme.
    fn may_lock(&self, from: Option<usize>) -> bool {
        from.is_some_and(|f| f == 5 || self.system(f))
    }

    /// L'application 4 a une aide, la 9, et une autre après un caractère, la
    /// 8 ; après trois, elle se trompe et nomme la surface du système. Les
    /// applications 5 et 6 n'en ont pas.
    fn help(&self, app: usize, variant: u8) -> Option<usize> {
        (app == 4).then_some(match variant {
            1 => 8,
            3 => 2,
            _ => 9,
        })
    }
}

fn session<'e>(env: &'e Env, log: &Log) -> Session<'e, 'static> {
    session_with(env, log, &[])
}

fn session_with<'e>(env: &'e Env, log: &Log, autostart: &'static [usize]) -> Session<'e, 'static> {
    session_of(env, log, autostart, Some(1), None)
}

fn session_of<'e>(
    env: &'e Env,
    log: &Log,
    autostart: &'static [usize],
    refuse: Option<usize>,
    single: Option<usize>,
) -> Session<'e, 'static> {
    session_at(env, log, autostart, refuse, single, None)
}

fn session_at<'e>(
    env: &'e Env,
    log: &Log,
    autostart: &'static [usize],
    refuse: Option<usize>,
    single: Option<usize>,
    power: Option<usize>,
) -> Session<'e, 'static> {
    Session::new(
        env.fonts(),
        env.atlas.clone(),
        Setup {
            screen: SCREEN,
            look: look(Theme::Light, Dir::Ltr),
            layout: Layout::Us,
            autostart,
        },
        Box::new(stones()),
        Box::new(Probes {
            log: Rc::clone(log),
            refuse,
            single,
            power,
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
    /// Ce que l'horloge des pilotes dit à chaque tour.
    time: Time,
    /// Échéances reçues par `wait`.
    deadlines: Vec<Option<u64>>,
    /// Tours avant l'arrêt.
    turns: u32,
    /// Demandes reçues du bureau.
    requests: Vec<Request>,
    /// Taille que l'écran prend pendant la prochaine attente.
    next_display: Option<Size>,
    /// La carte graphique, s'il y en a une.
    card: Option<FakeCard>,
    /// Un écran du micrologiciel mis de côté par le script.
    firmware: Option<Surface>,
    /// Joué à chaque attente, avec son rang (depuis 1).
    script: fn(&mut Bench, u32),
}

impl Bench {
    fn new(events: Vec<DeviceEvent>) -> Self {
        Self {
            events,
            display: screen(SCREEN),
            waits: 0,
            time: Time::default(),
            deadlines: Vec::new(),
            turns: 1,
            requests: Vec::new(),
            next_display: None,
            card: None,
            firmware: None,
            script: |_, _| {},
        }
    }
}

impl Platform for Bench {
    fn next_event(&mut self) -> Option<DeviceEvent> {
        (!self.events.is_empty()).then(|| self.events.remove(0))
    }
    fn screen(&mut self) -> &mut dyn Screen {
        &mut self.display
    }
    fn time(&mut self) -> Time {
        self.time
    }
    fn sends_releases(&self) -> bool {
        true
    }
    fn request(&mut self, request: Request) {
        self.requests.push(request);
    }
    fn card(&mut self) -> Option<&mut dyn Card> {
        self.card.as_mut().map(|card| card as &mut dyn Card)
    }
    fn wait(&mut self, deadline: Option<u64>) -> bool {
        self.waits += 1;
        self.deadlines.push(deadline);
        let script = self.script;
        script(self, self.waits);
        if let Some(size) = self.next_display.take() {
            self.display = screen(size);
        }
        // Le temps passe jusqu'à l'échéance.
        if let Some(at) = deadline {
            let waited = at - self.time.now;
            self.time.now = at;
            if let Some(day) = self.time.day {
                self.time.day = Some((day + (waited / 1000) as u32) % 86_400);
            }
        }
        self.waits < self.turns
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
    let mut bench = Bench::new(vec![
        key(0xE3, true),
        key(0xE3, false),
        key(0x28, true),
        key(0x28, false),
        DeviceEvent::Motion { dx: 30, dy: 40 },
    ]);
    // `wait` rend `false` : les pilotes s'arrêtent, la boucle rend la main.
    s.run(&mut bench).unwrap();
    assert_eq!(bench.waits, 1);
    // Sans heure connue, le bureau n'a aucune échéance.
    assert_eq!(bench.deadlines, [None]);
    assert!(bench.events.is_empty());
    assert_eq!(s.windows(), 1);
    assert_eq!(s.pointer(), Point::new(670, 400));
    assert!(full(&mut s).data() == bench.display.data());
}

/// J-3 : des applications ouvertes dès le démarrage, dans l'ordre demandé ;
/// la dernière est devant et reçoit le clavier. Un lancement refusé
/// n'ouvre rien et n'arrête pas le bureau.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn applications_open_at_startup() {
    let env = Env::new();
    let log = Log::default();
    // Le rang 1 est refusé par le lanceur d'essai.
    let mut s = session_with(&env, &log, &[2, 1, 0]);
    assert_eq!(s.windows(), 2);
    assert_eq!(s.desktop().seat().mode(), Mode::Normal);
    let first: Vec<usize> = log
        .borrow()
        .iter()
        .filter(|e| matches!(e.1, ClientEvent::Resized(_)))
        .map(|e| e.0)
        .collect();
    assert_eq!(first, [2, 0]);
    tap(&mut s, 0x04);
    assert!(
        log.borrow()
            .contains(&(0, ClientEvent::Input(Input::Text('a'))))
    );
    // La première image les montre déjà.
    let mut bench = Bench::new(Vec::new());
    s.run(&mut bench).unwrap();
    assert!(full(&mut s).data() == bench.display.data());
}

/// J-3 : une application se lance aussi de l'extérieur, sans le lanceur.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn an_application_is_launched_from_outside() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    let id = s.launch(3).unwrap().expect("lancée");
    assert_eq!(s.windows(), 1);
    assert_eq!(s.desktop().seat().stack().focused(), Some(id));
    assert_eq!(log.borrow()[0].0, 3);
    // Refusée par le lanceur : rien ne s'ouvre, ce n'est pas une erreur.
    assert_eq!(s.launch(1).unwrap(), None);
    assert_eq!(s.windows(), 1);
    // Lancée pendant que le lanceur est ouvert : il se ferme.
    tap(&mut s, 0xE3);
    assert_eq!(s.desktop().seat().mode(), Mode::Launcher);
    s.launch(0).unwrap().expect("lancée");
    assert_eq!(s.desktop().seat().mode(), Mode::Normal);
    assert_eq!(s.windows(), 2);
}

/// J-1 : `wait` reçoit l'échéance du bureau — la prochaine minute de
/// l'horloge quand les pilotes connaissent l'heure.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn wait_gets_the_deadline_of_the_next_minute() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    let mut bench = Bench::new(Vec::new());
    // 12 h 34 min 50 s, à l'instant 1 000 ms.
    bench.time = Time {
        now: 1_000,
        day: Some(12 * 3600 + 34 * 60 + 50),
    };
    bench.turns = 3;
    s.run(&mut bench).unwrap();
    // Dix secondes jusqu'à 12 h 35, puis une minute entière à chaque fois.
    assert_eq!(bench.deadlines, [Some(11_000), Some(71_000), Some(131_000)]);
    assert_eq!(s.clock(), Some((12, 36)));
    // Une heure aberrante (au-delà de minuit) est ramenée dans la journée.
    assert_eq!(
        s.tick(Time {
            now: u64::MAX - 5,
            day: Some(u32::MAX),
        })
        .unwrap(),
        Some(u64::MAX)
    );
    // Sans heure : ni horloge ni échéance.
    assert_eq!(s.tick(Time { now: 5, day: None }).unwrap(), None);
    assert_eq!(s.clock(), None);
}

/// Le bouton d'arrêt du panneau : la demande arrive aux pilotes, une fois.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_power_button_reaches_the_platform() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    // Du milieu de l'écran (640, 360) au bouton d'arrêt, en bas du rail.
    let mut bench = Bench::new(vec![
        DeviceEvent::Motion {
            dx: 28 - 640,
            dy: (720 - 8 - 20) - 360,
        },
        DeviceEvent::Button {
            button: Button::Primary,
            pressed: true,
        },
        DeviceEvent::Button {
            button: Button::Primary,
            pressed: false,
        },
    ]);
    bench.turns = 2;
    s.run(&mut bench).unwrap();
    assert_eq!(bench.requests, [Request::PowerOff]);
    // Qui conduit la session lui-même lit les demandes.
    click(&mut s, Point::new(28, 720 - 8 - 20));
    assert_eq!(s.take_requests().collect::<Vec<_>>(), [Request::PowerOff]);
    assert_eq!(s.take_requests().count(), 0);
}

/// Les pilotes annoncent un périphérique absent : le bureau le montre ; un
/// clavier qui s'en va relâche tout, comme `KeyboardLost`.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_drivers_announce_missing_devices() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    let presence = |device, present| DeviceEvent::Presence { device, present };
    assert!(s.desktop().present(Device::Pointer) && s.desktop().present(Device::Keyboard));
    s.feed(presence(Device::Pointer, false)).unwrap();
    assert!(!s.desktop().present(Device::Pointer));
    assert!(s.desktop().present(Device::Keyboard));
    // Alt tenu, Tab : le sélecteur est ouvert ; le clavier disparaît, le
    // sélecteur se ferme et Alt n'est plus tenu.
    s.launch(0).unwrap();
    s.launch(2).unwrap();
    s.feed(DeviceEvent::Key {
        usage: 0xE2,
        pressed: true,
    })
    .unwrap();
    tap(&mut s, 0x2B);
    assert_eq!(s.desktop().seat().mode(), Mode::Switcher);
    s.feed(presence(Device::Keyboard, false)).unwrap();
    assert!(!s.desktop().present(Device::Keyboard));
    assert_eq!(s.desktop().seat().mode(), Mode::Normal);
    s.feed(presence(Device::Keyboard, true)).unwrap();
    assert!(s.desktop().present(Device::Keyboard));
    tap(&mut s, 0x2B);
    assert_eq!(
        s.desktop().seat().mode(),
        Mode::Normal,
        "Alt n'est plus tenu"
    );
    // L'heure des pilotes arrive au panneau.
    s.tick(Time {
        now: 0,
        day: Some(7 * 3600 + 8 * 60),
    })
    .unwrap();
    assert_eq!(s.clock(), Some((7, 8)));
    assert_eq!(s.desktop().clock(), Some((7, 8)));
}

/// Une touche tenue répète : `wait` reçoit l'échéance de la répétition, et
/// chaque réveil tape le caractère une fois de plus.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_held_key_repeats_after_a_delay (tests/input.rs) parcourt le même automate"
)]
fn a_held_key_repeats_through_the_loop() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_with(&env, &log, &[0]);
    let mut bench = Bench::new(vec![DeviceEvent::Key {
        usage: 0x04,
        pressed: true,
    }]);
    bench.time.now = 100;
    bench.turns = 4;
    s.run(&mut bench).unwrap();
    assert_eq!(
        bench.deadlines,
        [
            Some(100 + REPEAT_DELAY_MS),
            Some(100 + REPEAT_DELAY_MS + REPEAT_INTERVAL_MS),
            Some(100 + REPEAT_DELAY_MS + 2 * REPEAT_INTERVAL_MS),
            Some(100 + REPEAT_DELAY_MS + 3 * REPEAT_INTERVAL_MS),
        ]
    );
    let typed = |log: &Log| {
        log.borrow()
            .iter()
            .filter(|e| e.1 == ClientEvent::Input(Input::Text('a')))
            .count()
    };
    // L'appui, puis une répétition à chacun des trois réveils suivants.
    assert_eq!(typed(&log), 4);
    // Avec l'heure : la plus proche des deux échéances.
    bench.time.day = Some(12 * 3600 + 59);
    bench.waits = 0;
    bench.turns = 1;
    bench.deadlines.clear();
    s.run(&mut bench).unwrap();
    assert_eq!(
        bench.deadlines,
        [Some(100 + REPEAT_DELAY_MS + 4 * REPEAT_INTERVAL_MS)]
    );
    // La touche relâchée : seule reste la minute.
    bench.events.push(DeviceEvent::Key {
        usage: 0x04,
        pressed: false,
    });
    bench.waits = 0;
    bench.deadlines.clear();
    let before = bench.time.now;
    s.run(&mut bench).unwrap();
    assert_eq!(
        bench.time.now,
        before + 1_000,
        "12 h 00 min 59 s : une seconde"
    );
}

/// Une application à instance unique, relancée, ne s'ouvre pas deux fois :
/// sa fenêtre revient devant et reprend le clavier — du lanceur comme de
/// l'extérieur, réduite ou non. Les autres s'ouvrent autant de fois qu'on
/// les lance ; une fois fermée, l'application unique se relance.
#[test]
#[cfg_attr(
    miri,
    ignore = "session entière avec lanceur, polices et atlas entiers ; sur l'hôte ; sous Miri, tests/stack.rs couvre la fenêtre ramenée devant (focus)"
)]
fn a_single_instance_application_comes_back_instead_of_opening_twice() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_of(&env, &log, &[0, 2], None, Some(0));
    assert_eq!(s.windows(), 2);
    let order = s.desktop().seat().stack().order().to_vec();
    let (first, other) = (order[0], order[1]);
    assert_eq!(s.desktop().seat().stack().focused(), Some(other));
    let resized = |log: &Log, app: usize| {
        log.borrow()
            .iter()
            .filter(|e| e.0 == app && matches!(e.1, ClientEvent::Resized(_)))
            .count()
    };
    assert_eq!((resized(&log, 0), resized(&log, 2)), (1, 1));
    // De l'extérieur : la fenêtre ouverte revient, rien ne s'ouvre.
    assert_eq!(s.launch(0).unwrap(), Some(first));
    assert_eq!(s.windows(), 2);
    assert_eq!(s.desktop().seat().stack().order(), [other, first]);
    assert_eq!(s.desktop().seat().stack().focused(), Some(first));
    assert_eq!(resized(&log, 0), 1, "pas de seconde instance");
    assert_eq!(log.borrow().last(), Some(&(0, ClientEvent::Focused)));
    // Réduite (Silex + R), puis choisie dans le lanceur : elle reparaît.
    s.feed(DeviceEvent::Key {
        usage: 0xE3,
        pressed: true,
    })
    .unwrap();
    tap(&mut s, 0x15);
    s.feed(DeviceEvent::Key {
        usage: 0xE3,
        pressed: false,
    })
    .unwrap();
    assert!(s.desktop().seat().stack().is_minimized(first));
    assert_eq!(s.desktop().seat().mode(), Mode::Normal);
    tap(&mut s, 0xE3);
    assert_eq!(s.desktop().seat().mode(), Mode::Launcher);
    for usage in [0x16, 0x0C, 0x0F] {
        tap(&mut s, usage);
    }
    tap(&mut s, 0x28);
    assert_eq!(
        s.desktop().seat().mode(),
        Mode::Normal,
        "le lanceur se ferme"
    );
    assert_eq!(s.windows(), 2);
    assert!(!s.desktop().seat().stack().is_minimized(first));
    assert_eq!(s.desktop().seat().stack().focused(), Some(first));
    assert_eq!(resized(&log, 0), 1);
    // Le lanceur ouvert se ferme aussi quand on la relance de l'extérieur.
    tap(&mut s, 0xE3);
    assert_eq!(s.desktop().seat().mode(), Mode::Launcher);
    assert_eq!(s.launch(0).unwrap(), Some(first));
    assert_eq!(s.desktop().seat().mode(), Mode::Normal);
    // Une application ordinaire s'ouvre autant de fois qu'on la lance.
    let third = s.launch(2).unwrap().expect("seconde fenêtre");
    assert!(third != other && third != first);
    assert_eq!((s.windows(), resized(&log, 2)), (3, 2));
    // Fermée, l'application unique se relance pour de bon.
    assert_eq!(s.launch(0).unwrap(), Some(first));
    let close = s
        .desktop()
        .seat()
        .stack()
        .button_rect(first, jaspe_desktop::FrameButton::Close)
        .unwrap();
    click(&mut s, Point::new(close.x0() + 4, close.y0() + 4));
    assert_eq!(s.windows(), 2);
    let again = s.launch(0).unwrap().expect("relancée");
    assert_ne!(again, first);
    assert_eq!((s.windows(), resized(&log, 0)), (3, 2));
    // Une fenêtre ouverte sans passer par le lanceur n'est l'instance
    // d'aucune application du lanceur : elle n'empêche rien.
    let mut s = session_of(&env, &log, &[], None, Some(0));
    let lone = s.open(
        Probes {
            log: Rc::clone(&log),
            refuse: None,
            single: None,
            power: None,
        }
        .launch(0)
        .unwrap(),
    );
    let launched = s.launch(0).unwrap().expect("première instance");
    assert_ne!(Ok(launched), lone);
    assert_eq!(s.windows(), 2);
    assert_eq!(s.launch(0).unwrap(), Some(launched));
    assert_eq!(s.windows(), 2);
}

/// Une application qui dessine son tampon neuf sans le dire (zone rendue
/// vide) est montrée quand même : un tampon neuf est à montrer en entier.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn a_new_buffer_is_shown_whatever_the_application_says() {
    struct Quiet;
    impl Client for Quiet {
        fn exposure(&self) -> jaspe_desktop::Exposure {
            jaspe_desktop::Exposure::Shareable
        }
        fn event(&mut self, event: ClientEvent, buffer: &mut Surface, _look: Look) -> Rect {
            if matches!(event, ClientEvent::Resized(_)) {
                let all = buffer.bounds();
                buffer
                    .canvas()
                    .fill_rect(all, Color::from_argb(0xFFAB_CDEF));
            }
            Rect::EMPTY
        }
    }
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    let mut shown = screen(SCREEN);
    s.render(&mut shown).unwrap();
    s.open(Launched {
        app: String::from("Muette"),
        title: String::new(),
        icon: None,
        size: Size::new(200, 100),
        min: Size::new(100, 50),
        client: Box::new(Quiet),
    })
    .unwrap();
    // Sans tout abîmer : seuls les dégâts annoncés sont rendus.
    s.render(&mut shown).unwrap();
    let seen = shown.data().iter().filter(|p| **p == 0xFFAB_CDEF).count();
    assert!(seen > 150 * 80, "{seen} pixels de l'application à l'écran");
}

/// L'écran des pilotes change de taille en cours de route — un bandeau
/// posé au démarrage rend ses lignes, la résolution change : la boucle le
/// voit au tour suivant, le bureau prend la nouvelle taille et l'écran
/// neuf est peint en entier. Tant que la taille ne bouge pas, rien n'est
/// refait.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition, pas le changement de taille en cours de route"
)]
fn the_loop_follows_a_screen_that_changes_size() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    let mut bench = Bench::new(Vec::new());
    bench.turns = 3;
    let taller = Size::new(SCREEN.width, SCREEN.height + 64);
    bench.next_display = Some(taller);
    s.run(&mut bench).unwrap();
    assert_eq!(bench.waits, 3);
    assert_eq!(s.desktop().device(), taller);
    assert_eq!(s.desktop().screen(), taller, "échelle 1 : autant d'unités");
    let mut whole = screen(taller);
    s.desktop_mut().damage_all();
    s.render(&mut whole).unwrap();
    assert!(
        whole.data() == bench.display.data(),
        "écran neuf peint en entier"
    );
    // Même taille au tour suivant : aucun dégât, rien n'est présenté.
    let mut quiet = Bench::new(Vec::new());
    quiet.display = screen(taller);
    let blank = screen(taller);
    s.run(&mut quiet).unwrap();
    assert!(quiet.display.data() == blank.data(), "rien à redessiner");
}

/// Une application demande au bureau d'en lancer une autre (l'explorateur
/// ouvre un texte dans « Notes ») : la fenêtre s'ouvre devant, comme
/// depuis le lanceur ; une instance unique revient au lieu de s'ouvrir
/// deux fois ; une application que le lanceur refuse n'ouvre rien.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn an_application_asks_the_desktop_to_launch_another() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_of(&env, &log, &[0], Some(1), Some(2));
    let resized = |log: &Log, app: usize| {
        log.borrow()
            .iter()
            .filter(|(a, e)| *a == app && matches!(e, ClientEvent::Resized(_)))
            .count()
    };
    assert_eq!(s.windows(), 1);
    // « 2 » saisi dans l'application 0 : elle demande l'application 2.
    tap(&mut s, 0x1F);
    assert_eq!((s.windows(), resized(&log, 2)), (2, 1));
    // La nouvelle fenêtre a le clavier : « 9 » y est saisi, elle demande
    // l'application 9.
    tap(&mut s, 0x26);
    assert_eq!((s.windows(), resized(&log, 9)), (3, 1));
    // L'application 9 demande la 2, à instance unique : elle revient.
    tap(&mut s, 0x1F);
    assert_eq!((s.windows(), resized(&log, 2)), (3, 1));
    // Revenue devant, c'est elle qui reçoit « 1 » ; le lanceur refuse
    // l'application 1 : rien ne s'ouvre.
    let typed_in_2 = |log: &Log| {
        log.borrow()
            .iter()
            .filter(|(a, e)| *a == 2 && matches!(e, ClientEvent::Input(Input::Text(_))))
            .count()
    };
    tap(&mut s, 0x1E);
    // (« 9 » puis « 1 » : deux caractères reçus par l'application 2.)
    assert_eq!((s.windows(), typed_in_2(&log)), (3, 2));
}

/// Le bouton d'arrêt, en bas du rail (écran de 1280 × 720).
const POWER: Point = Point::new(28, 720 - 8 - 20);

/// Une application peut retenir sa fenêtre : le bouton Fermer le lui
/// demande ([`ClientEvent::CloseRequested`], puis `may_close`), et la
/// fenêtre reste tant qu'elle refuse ; elle la ferme elle-même plus tard
/// ([`ClientRequest::Close`]). Le bouton d'arrêt demande à toutes : un
/// seul refus retient l'arrêt, ramène devant la fenêtre qui refuse et
/// ne ferme aucune des autres.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn a_window_closes_only_when_its_application_agrees() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_of(&env, &log, &[0], Some(1), None);
    let asked = |log: &Log, app: usize| {
        log.borrow()
            .iter()
            .filter(|(a, e)| *a == app && *e == ClientEvent::CloseRequested)
            .count()
    };
    let close = |s: &mut Session<'_, '_>| {
        let w = s.desktop().seat().stack().focused().unwrap();
        let close = s
            .desktop()
            .seat()
            .stack()
            .button_rect(w, jaspe_desktop::FrameButton::Close)
            .unwrap();
        click(s, Point::new(close.x0() + 4, close.y0() + 4));
    };
    // « h » : l'application 0 retient sa fenêtre.
    tap(&mut s, 0x0B);
    close(&mut s);
    assert_eq!((s.windows(), asked(&log, 0)), (1, 1), "retenue");
    // « x » : elle la ferme d'elle-même.
    tap(&mut s, 0x1B);
    assert_eq!(s.windows(), 0, "fermée à sa demande");

    // Arrêt : l'application 0 retient, la 5 lancée par-dessus accepte.
    let mut s = session_of(&env, &log, &[0], Some(1), None);
    log.borrow_mut().clear();
    tap(&mut s, 0x0B);
    tap(&mut s, 0x22);
    assert_eq!(s.windows(), 2);
    click(&mut s, POWER);
    assert_eq!(s.take_requests().count(), 0, "arrêt retenu");
    assert_eq!(
        (asked(&log, 0), asked(&log, 5)),
        (1, 1),
        "toutes consultées"
    );
    assert_eq!(s.windows(), 2, "aucune fermée");
    // La fenêtre qui refuse est revenue devant : « h » lui arrive, elle
    // ne retient plus, et l'arrêt passe.
    tap(&mut s, 0x0B);
    click(&mut s, POWER);
    assert_eq!(s.take_requests().collect::<Vec<_>>(), [Request::PowerOff]);
    assert_eq!(s.windows(), 2, "l'arrêt ne ferme pas les fenêtres");
    // Sans refus, le bouton Fermer ferme comme avant.
    close(&mut s);
    assert_eq!(s.windows(), 1);
}

/// Une application change le titre de sa fenêtre
/// ([`ClientRequest::Title`]) : la barre de titre le montre.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, incremental_renders_equal_full_renders_under_random_input (tests/desktop.rs) change des titres"
)]
fn an_application_retitles_its_window() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_of(&env, &log, &[0], Some(1), None);
    let before = full(&mut s);
    // « t » : « Un document ». La couleur de la zone cliente change aussi
    // (un caractère tapé) : on compare la barre de titre seule.
    tap(&mut s, 0x17);
    let after = full(&mut s);
    let w = s.desktop().seat().stack().focused().unwrap();
    let bar = s
        .desktop()
        .seat()
        .stack()
        .button_rect(w, jaspe_desktop::FrameButton::Close)
        .unwrap();
    let differs = (0..bar.x0())
        .any(|x| (bar.y0()..bar.y1()).any(|y| before.pixel(x, y) != after.pixel(x, y)));
    assert!(differs, "le titre a changé dans la barre");
}

/// Le bureau entier rendu maintenant, à la taille `size`, sans toucher à
/// ce qu'il garde abîmé.
fn whole_at(s: &mut Session<'_, '_>, size: Size) -> Surface {
    let mut whole = screen(size);
    s.desktop_mut().damage_all();
    s.render(&mut whole).unwrap();
    whole
}

/// Une carte graphique qui répond : le bureau y compose dès le premier
/// tour, au pixel ce qu'il aurait présenté à l'écran du micrologiciel ;
/// le curseur est matériel (la flèche du bureau, à la pointe du
/// pointeur) ; l'écran du micrologiciel n'est plus écrit ; le battement
/// borne l'attente.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, jaspe-gpu (tests/output.rs) parcourt la conduite de la carte et tests/curseur.rs Desktop::pointer"
)]
fn the_desktop_moves_to_the_card_with_a_hardware_cursor() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    let mut bench = Bench::new(vec![DeviceEvent::Motion { dx: 30, dy: 40 }]);
    bench.card = Some(FakeCard::new(Some(SCREEN)));
    bench.turns = 2;
    s.run(&mut bench).unwrap();
    let card = bench.card.as_ref().unwrap();
    assert_eq!(card.calls().acquire, 1);
    assert!(
        card.screen() == whole_at(&mut s, SCREEN).data(),
        "même image, sans curseur dessiné"
    );
    assert!(
        bench.display.data() == screen(SCREEN).data(),
        "micrologiciel laissé"
    );
    assert_eq!(card.cursor_at(), s.desktop().pointer());
    assert!(card.cursor() == s.desktop().cursor_image().as_slice());
    assert_eq!(card.calls().shapes, 1, "la forme, une fois");
    assert!(
        bench.deadlines.iter().all(|d| d.is_some()),
        "le battement borne chaque attente"
    );
}

/// Une image, une présentation : quel que soit le nombre de zones refaites
/// (le bouton-logo quitté et l'heure, aux deux bouts du panneau, puis le lanceur), la carte
/// n'est appelée qu'une fois par tour.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, jaspe-gpu (tests/output.rs) parcourt la conduite de la carte et tests/curseur.rs Desktop::pointer"
)]
fn the_card_is_called_once_per_image() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    let mut bench = Bench::new(vec![DeviceEvent::Motion { dx: -610, dy: -330 }]);
    bench.card = Some(FakeCard::new(Some(SCREEN)));
    bench.time.day = Some(43_199);
    bench.turns = 5;
    bench.script = |bench, wait| {
        let presents = bench.card.as_ref().unwrap().calls().presents;
        assert!(presents <= wait, "{presents} présentations en {wait} tours");
        bench.time.day = Some(43_199 + 60 * wait);
        bench.events = match wait {
            1 => vec![DeviceEvent::Motion { dx: 400, dy: 100 }],
            2 => [true, false]
                .map(|pressed| DeviceEvent::Key {
                    usage: 0xE3,
                    pressed,
                })
                .to_vec(),
            _ => Vec::new(),
        };
    };
    s.run(&mut bench).unwrap();
    let card = bench.card.as_ref().unwrap();
    assert!(card.calls().presents >= 3, "{:?}", card.calls());
    assert!(card.screen() == whole_at(&mut s, SCREEN).data());
}

/// Sans carte (le pilote répond « rien »), le bureau présente à l'écran
/// du micrologiciel, curseur dessiné, comme avant.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, jaspe-gpu (tests/output.rs) parcourt la carte absente"
)]
fn without_a_card_the_desktop_stays_on_the_firmware_screen() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    let mut bench = Bench::new(Vec::new());
    bench.card = Some(FakeCard::new(None));
    s.run(&mut bench).unwrap();
    assert!(bench.display.data() == full(&mut s).data());
    assert_eq!(bench.card.as_ref().unwrap().calls().acquire, 0);
}

/// Le pilote meurt à la deuxième présentation : le bureau revient à
/// l'écran du micrologiciel et y redessine tout, curseur compris ; le
/// pilote relancé, il reprend la carte, y recompose tout et remontre le
/// curseur.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/output.rs) parcourt la mort et la relance du pilote"
)]
fn a_dead_driver_sends_the_desktop_back_to_the_firmware_until_it_returns() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    let mut bench = Bench::new(Vec::new());
    let mut card = FakeCard::new(Some(SCREEN));
    card.die_at_present(2);
    bench.card = Some(card);
    bench.turns = 6;
    bench.script = |bench, wait| match wait {
        // Le lanceur s'ouvre : quelque chose à présenter, et le pilote
        // meurt en le présentant.
        1 => bench.events.extend([
            DeviceEvent::Key {
                usage: 0xE3,
                pressed: true,
            },
            DeviceEvent::Key {
                usage: 0xE3,
                pressed: false,
            },
        ]),
        // Relancé aussitôt, comme le fait `init` : le micrologiciel a
        // quand même une image entière avant que la carte soit reprise.
        2 => bench.card.as_mut().unwrap().restart(),
        3 => {
            let mut drawn = Surface::new(1, 1, Color::from_argb(0)).unwrap();
            core::mem::swap(&mut drawn, &mut bench.display);
            bench.next_display = Some(SCREEN);
            // Ce que le micrologiciel montre pendant que le pilote est mort.
            bench.firmware = Some(drawn);
        }
        _ => {}
    };
    s.run(&mut bench).unwrap();
    let firmware = bench.firmware.take().expect("écran du micrologiciel gardé");
    let card = bench.card.as_ref().unwrap();
    assert_eq!(card.calls().acquire, 2, "carte reprise une fois");
    assert_eq!(card.calls().shapes, 2, "curseur remontré");
    assert_eq!(card.cursor_at(), s.desktop().pointer());
    let now = whole_at(&mut s, SCREEN);
    assert!(card.screen() == now.data(), "tout recomposé sur la carte");
    s.desktop_mut().set_cursor(true);
    let drawn = whole_at(&mut s, SCREEN);
    assert!(
        firmware.data() == drawn.data(),
        "le micrologiciel a tout, curseur dessiné"
    );
}

/// La carte change de définition : le bureau la suit sans redémarrer,
/// recomposé à l'échelle de la nouvelle taille (× 2 à 2560 de large).
#[test]
#[cfg_attr(
    miri,
    ignore = "rend un écran de 2560 × 1600 ; sur l'hôte ; sous Miri, jaspe-gpu (tests/output.rs) parcourt la définition changée"
)]
fn the_desktop_follows_a_card_that_changes_definition() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    let mut bench = Bench::new(Vec::new());
    bench.card = Some(FakeCard::new(Some(SCREEN)));
    bench.turns = 3;
    bench.script = |bench, wait| {
        if wait == 1 {
            bench
                .card
                .as_mut()
                .unwrap()
                .set_mode(Some(Size::new(2560, 1600)));
        }
    };
    s.run(&mut bench).unwrap();
    let large = Size::new(2560, 1600);
    assert_eq!(s.desktop().device(), large);
    assert_eq!(s.desktop().scale().factor(), 2);
    let card = bench.card.as_ref().unwrap();
    assert_eq!(card.calls().acquire, 2);
    assert!(card.screen() == whole_at(&mut s, large).data());
    assert_eq!(card.calls().shapes, 2, "curseur redonné à l'échelle 2");
    assert!(card.cursor() == s.desktop().cursor_image().as_slice());
}

/// Le bouton d'arrêt demande confirmation : il ouvre la surface du système
/// que le shell désigne, et seule elle peut demander l'arrêt ; une
/// application ordinaire qui le demande n'est pas écoutée.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_power_button_asks_first_and_only_the_system_surface_can_confirm() {
    let env = Env::new();
    let log = Log::default();
    let make = |power: Option<usize>| {
        Session::new(
            env.fonts(),
            env.atlas.clone(),
            Setup {
                screen: SCREEN,
                look: look(Theme::Light, Dir::Ltr),
                layout: Layout::Us,
                autostart: &[],
            },
            Box::new(stones()),
            Box::new(Probes {
                log: Rc::clone(&log),
                refuse: None,
                single: None,
                power,
            }),
            &DesktopTexts::FR,
        )
        .unwrap()
    };
    let mut s = make(Some(2));
    // Une application ordinaire demande l'arrêt : sans effet.
    s.launch(0).unwrap();
    tap(&mut s, 0x13);
    assert_eq!(s.take_requests().count(), 0, "une application n'éteint pas");
    // Le bouton n'éteint pas : il ouvre la confirmation, au centre.
    click(&mut s, POWER);
    assert_eq!(s.take_requests().count(), 0, "rien avant la confirmation");
    assert_eq!(s.windows(), 2);
    let dialog = s.desktop().seat().stack().focused().unwrap();
    assert!(
        s.desktop().seat().stack().is_fixed(dialog),
        "surface du système"
    );
    // La confirmation seule demande l'arrêt.
    tap(&mut s, 0x13);
    assert_eq!(s.take_requests().collect::<Vec<_>>(), [Request::PowerOff]);
    // Sans confirmation prévue par le shell, le bouton éteint d'un clic.
    let mut s = make(None);
    click(&mut s, POWER);
    assert_eq!(s.take_requests().collect::<Vec<_>>(), [Request::PowerOff]);
}

/// Le « ? » de la barre de titre ouvre l'aide de l'application, comme
/// Silex + H ; une application sans aide n'a pas de bouton, une surface du
/// système non plus.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, the_help_button_is_only_there_when_asked (tests/seat.rs) parcourt le bouton et la touche"
)]
fn the_question_mark_opens_the_help_of_the_application() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session(&env, &log);
    let helped = |s: &Session<'_, '_>| {
        let stack = s.desktop().seat().stack();
        stack.button_rect(stack.focused().unwrap(), FrameButton::Help)
    };
    trace();
    s.launch(4).unwrap();
    let mark = helped(&s).expect("un « ? »");
    let plain = full(&mut s);
    click(&mut s, Point::new(mark.x0() + 10, mark.y0() + 10));
    assert!(trace().contains(&String::from("launch 9")));
    assert_eq!(s.windows(), 2);
    assert_eq!(helped(&s), None, "l'aide n'a pas d'aide");
    // Au clavier, depuis la fenêtre 4 revenue devant.
    s.launch(4).unwrap();
    trace();
    for (usage, pressed) in [(0xE3, true), (0x0B, true), (0x0B, false), (0xE3, false)] {
        s.feed(DeviceEvent::Key { usage, pressed }).unwrap();
    }
    assert!(trace().contains(&String::from("launch 9")));
    // La fenêtre dit elle-même quelle aide lui convient.
    s.launch(4).unwrap();
    tap(&mut s, 0x04);
    for (usage, pressed) in [(0xE3, true), (0x0B, true), (0x0B, false), (0xE3, false)] {
        s.feed(DeviceEvent::Key { usage, pressed }).unwrap();
    }
    assert!(trace().contains(&String::from("launch 8")));
    // Jamais une surface du système, même si le shell la nomme.
    let mut odd = session_at(&env, &log, &[], None, None, Some(2));
    odd.launch(4).unwrap();
    for _ in 0..3 {
        tap(&mut odd, 0x04);
    }
    trace();
    for (usage, pressed) in [(0xE3, true), (0x0B, true), (0x0B, false), (0xE3, false)] {
        odd.feed(DeviceEvent::Key { usage, pressed }).unwrap();
    }
    assert!(trace().iter().all(|t| !t.starts_with("launch")));
    // Le « ? » est dessiné : sans lui, la barre de titre est unie.
    let mut other = session(&env, &log);
    other.launch(5).unwrap();
    assert_eq!(helped(&other), None);
    let without = full(&mut other);
    let strip = |b: &Surface| -> Vec<_> {
        (mark.x0()..mark.x1())
            .map(|x| b.pixel(x, mark.y0() + 14))
            .collect()
    };
    assert_ne!(strip(&plain), strip(&without));
}

/// Ni le « ? » ni Silex + H n'ouvrent rien pendant qu'un secret se tape, ni
/// tant qu'une surface du système (l'écran de verrouillage) est là : le
/// clavier reste où il est.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, the_help_button_is_only_there_when_asked (tests/seat.rs) parcourt le bouton et la touche"
)]
fn the_help_never_takes_the_keyboard_from_a_secret() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_at(&env, &log, &[], None, None, Some(2));
    let id = s.launch(4).unwrap().unwrap();
    let ask = |s: &mut Session<'_, '_>| {
        let mark = s
            .desktop()
            .seat()
            .stack()
            .button_rect(id, FrameButton::Help);
        let mark = mark.expect("un « ? »");
        let focused = s.desktop().seat().stack().focused();
        trace();
        for (usage, pressed) in [(0xE3, true), (0x0B, true), (0x0B, false), (0xE3, false)] {
            s.feed(DeviceEvent::Key { usage, pressed }).unwrap();
        }
        click(s, Point::new(mark.x0() + 10, mark.y0() + 10));
        let kept = s.desktop().seat().stack().focused() == focused;
        (kept, trace().contains(&String::from("launch 9")))
    };
    tap(&mut s, 0x0E); // « k » : un secret se tape
    assert_eq!(ask(&mut s), (true, false), "pendant un secret");
    tap(&mut s, 0x0E);
    // L'aide déjà ouverte ne revient pas devant non plus.
    assert_eq!(ask(&mut s), (false, true), "le secret fini");
    s.launch(4).unwrap();
    s.launch(2).unwrap();
    assert!(s.desktop().seat().guarded());
    let windows = s.windows();
    assert_eq!(ask(&mut s), (true, false), "sous une surface du système");
    assert_eq!(s.windows(), windows);
}

/// Le secret se tape dans une fenêtre, le « ? » cliqué est celui d'une autre :
/// ni aide, ni clavier perdu, et la suite de la phrase va au même endroit.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, the_help_button_is_only_there_when_asked (tests/seat.rs) parcourt le bouton et la touche"
)]
fn the_question_mark_of_another_window_waits_for_the_secret() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_at(&env, &log, &[], None, None, None);
    let helped = s.launch(4).unwrap().unwrap();
    let typing = s.launch(5).unwrap().unwrap();
    let mark = s
        .desktop()
        .seat()
        .stack()
        .button_rect(helped, FrameButton::Help)
        .expect("un « ? »");
    let at = Point::new(mark.x0() + 10, mark.y0() + 10);
    let focused = |s: &Session<'_, '_>| s.desktop().seat().stack().focused();
    tap(&mut s, 0x0E); // « k » : un secret se tape dans la fenêtre 5
    trace();
    click(&mut s, at);
    assert_eq!(focused(&s), Some(typing), "le clavier reste");
    assert!(trace().iter().all(|t| !t.starts_with("launch")));
    log.borrow_mut().clear();
    tap(&mut s, 0x04);
    assert!(
        log.borrow()
            .iter()
            .any(|(app, e)| *app == 5 && matches!(e, ClientEvent::Input(Input::Text(_)))),
        "la suite de la phrase"
    );
    // Le secret fini, le même clic ouvre l'aide.
    tap(&mut s, 0x0E);
    click(&mut s, at);
    assert!(trace().contains(&String::from("launch 9")));
}

/// Une aide demandée par un autre chemin que le « ? » (une application, le
/// lanceur, l'hôte) attend elle aussi la fin du secret : ni neuve, ni déjà
/// ouverte, elle ne prend le clavier.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, the_help_button_is_only_there_when_asked (tests/seat.rs) parcourt le bouton et la touche"
)]
fn no_way_to_a_help_window_takes_the_keyboard_from_a_secret() {
    for open_before in [false, true] {
        let env = Env::new();
        let log = Log::default();
        let mut s = session_at(&env, &log, &[], None, Some(9), Some(2));
        if open_before {
            s.launch(9).unwrap().unwrap();
        }
        let typing = s.launch(5).unwrap().unwrap();
        let windows = s.windows();
        let focused = |s: &Session<'_, '_>| s.desktop().seat().stack().focused();
        tap(&mut s, 0x0E); // « k » : un secret se tape
        trace();
        assert_eq!(s.launch(9), Ok(None), "l'hôte, le lanceur");
        tap(&mut s, 0x26); // « 9 » : une application la demande
        assert_eq!((focused(&s), s.windows()), (Some(typing), windows));
        assert!(trace().iter().all(|t| !t.starts_with("launch")));
        // Une application ordinaire s'ouvre toujours.
        assert!(s.launch(6).unwrap().is_some());
        s.launch(5).unwrap();
        s.launch(2).unwrap();
        assert_eq!(s.launch(9), Ok(None), "ni devant le système");
    }
}

/// Une application que le shell nomme peut dire que le volume se ferme,
/// jamais qu'il s'ouvre.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn a_named_application_may_lock_but_never_unlock() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_at(&env, &log, &[], None, None, Some(2));
    s.launch(5).unwrap();
    locks();
    tap(&mut s, 0x0F); // « l »
    assert_eq!(locks(), [(5, true)]);
    tap(&mut s, 0x18); // « u »
    assert_eq!(locks(), []);
}

/// Le poste n'a rien à verrouiller et ouvre de quoi le dire : les vues
/// restent, d'où que vienne la demande.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn a_lock_with_nothing_to_lock_empties_no_view() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_at(&env, &log, &[], None, None, Some(2));
    s.launch(5).unwrap();
    locks();
    trace();
    NOTHING.with(|n| n.set(true));
    tap(&mut s, 0x0F); // « l »
    NOTHING.with(|n| n.set(false));
    assert_eq!(locks(), []);
    assert!(trace().contains(&String::from("launch 0")), "il le dit");
}

/// Une application ordinaire ne peut pas faire surgir une surface du
/// système (la demande de phrase, par exemple) : seule une surface du
/// système, ou une application que le shell nomme, le peut.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn an_ordinary_application_cannot_launch_a_system_surface() {
    let env = Env::new();
    let log = Log::default();
    let mut s = Session::new(
        env.fonts(),
        env.atlas.clone(),
        Setup {
            screen: SCREEN,
            look: look(Theme::Light, Dir::Ltr),
            layout: Layout::Us,
            autostart: &[],
        },
        Box::new(stones()),
        Box::new(Probes {
            log: Rc::clone(&log),
            refuse: None,
            single: None,
            power: Some(2),
        }),
        &DesktopTexts::FR,
    )
    .unwrap();
    s.launch(0).unwrap();
    assert_eq!(s.windows(), 1);
    // « 2 » : l'application demande le rang 2, qui est une surface du système.
    tap(&mut s, 0x1F);
    assert_eq!(
        s.windows(),
        1,
        "refusé : une application n'ouvre pas le système"
    );
    // Une application ordinaire peut en lancer une autre.
    tap(&mut s, 0x1E);
    assert_eq!(s.windows(), 2);
}

/// Le bureau dit à chaque application que le volume se verrouille (ou
/// s'ouvre) : chacune reçoit l'avis, redessine son tampon, et sa zone est
/// montrée. Seule une surface du système peut le demander depuis une
/// application ; une application ordinaire n'est pas écoutée.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_volume_lock_reaches_every_application_and_only_the_system_may_ask_for_it() {
    let env = Env::new();
    let log = Log::default();
    let mut s = Session::new(
        env.fonts(),
        env.atlas.clone(),
        Setup {
            screen: SCREEN,
            look: look(Theme::Light, Dir::Ltr),
            layout: Layout::Us,
            autostart: &[],
        },
        Box::new(stones()),
        Box::new(Probes {
            log: Rc::clone(&log),
            refuse: None,
            single: None,
            power: Some(2),
        }),
        &DesktopTexts::FR,
    )
    .unwrap();
    let first = s.launch(0).unwrap().unwrap();
    s.launch(3).unwrap();
    locks();
    // L'assemblage le dit directement.
    s.volume_locked(true).unwrap();
    let mut seen = locks();
    seen.sort_unstable();
    assert_eq!(seen, [(0, true), (3, true)]);
    let buffer = s.desktop_mut().buffer(first).unwrap();
    assert_eq!(buffer.pixel(5, 5), Some(0xFF00_0000), "tampon redessiné");
    s.volume_locked(false).unwrap();
    assert_eq!(locks().len(), 2);
    // Une application ordinaire le demande : sans effet.
    tap(&mut s, 0x0F); // « l »
    assert!(locks().is_empty(), "une application ne verrouille pas");
    // La surface du système (ici la confirmation d'arrêt) le peut.
    click(&mut s, POWER);
    tap(&mut s, 0x0F);
    let mut seen = locks();
    seen.sort_unstable();
    assert!(
        seen.iter().all(|(_, on)| *on) && seen.len() >= 2,
        "{seen:?}"
    );
    tap(&mut s, 0x18); // « u »
    assert!(locks().iter().all(|(_, on)| !*on));
}

/// Silex + L verrouille quoi qu'il y ait à l'écran : aucune fenêtre, une
/// surface du système devant, le lanceur, le sélecteur. Un poste sans rien à
/// fermer ne vide rien ; tant que le poste tient le volume fermé, rien ne
/// rouvre les vues.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_lock_shortcut_works_over_anything() {
    let env = Env::new();
    let log = Log::default();
    let press = |s: &mut Session<'_, 'static>| {
        for (usage, pressed) in [(0xE3, true), (0x0F, true), (0x0F, false), (0xE3, false)] {
            s.feed(DeviceEvent::Key { usage, pressed }).unwrap();
        }
    };
    let mut s = session_with_prompt(&env, &log);
    trace();
    press(&mut s);
    assert_eq!(trace(), ["lock"], "sans fenêtre, rien à fermer");
    for scene in 0..4 {
        CLOSED.with(|c| c.set(false));
        let mut s = session_with_prompt(&env, &log);
        s.launch(3).unwrap();
        match scene {
            // La surface du système tient le clavier.
            1 => assert!(s.launch(2).unwrap().is_some()),
            // Le lanceur.
            2 => tap(&mut s, 0xE3),
            // Le sélecteur, Alt tenu.
            3 => {
                let (usage, pressed) = (0xE2, true);
                s.feed(DeviceEvent::Key { usage, pressed }).unwrap();
                tap(&mut s, 0x2B);
            }
            _ => {}
        }
        CLOSED.with(|c| c.set(true));
        trace();
        locks();
        press(&mut s);
        assert_eq!(trace().first().unwrap(), "lock", "scène {scene}");
        let told = locks();
        assert!(told.contains(&(3, true)), "scène {scene} : {told:?}");
        assert!(told.contains(&(0, true)), "la phrase s'ouvre fermée");
        // L'hôte et l'observation disent « ouvert » : démentis.
        s.volume_locked(false).unwrap();
        VOLUME.with(|v| *v.borrow_mut() = Some(false));
        s.tick(Time::default()).unwrap();
        assert!(locks().is_empty(), "rien ne rouvre");
    }
    CLOSED.with(|c| c.set(false));
}

/// Le verrouillage part de l'état du volume que le poste observe, jamais
/// d'une fenêtre : sans aucune demande d'une application, au tour suivant ;
/// et avant toute tentative d'ouvrir une fenêtre, même une tentative perdue
/// (application refusée) — le poste est interrogé d'abord, les vues sont
/// prévenues, puis seulement la fenêtre s'ouvre.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_lock_comes_from_the_volume_state_and_precedes_any_window() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_of(&env, &log, &[], Some(1), None);
    s.launch(0).unwrap();
    locks();
    trace();
    // Rien ne se passe sans changement du poste.
    s.tick(Time::default()).unwrap();
    assert!(locks().is_empty());
    // Le poste voit le volume se fermer : au tour suivant, sans fenêtre de
    // phrase ni demande d'une application.
    VOLUME.with(|v| *v.borrow_mut() = Some(true));
    s.tick(Time::default()).unwrap();
    assert_eq!(locks(), [(0, true)]);
    // Le même état ne le redit pas.
    VOLUME.with(|v| *v.borrow_mut() = Some(true));
    s.tick(Time::default()).unwrap();
    assert!(locks().is_empty(), "idempotent");
    VOLUME.with(|v| *v.borrow_mut() = Some(false));
    s.tick(Time::default()).unwrap();
    assert_eq!(locks(), [(0, false)]);

    // Avant une ouverture de fenêtre, même perdue (application 1 refusée) :
    // le poste est interrogé d'abord et l'avis part avant le lancement.
    trace();
    VOLUME.with(|v| *v.borrow_mut() = Some(true));
    assert_eq!(s.launch(1).unwrap(), None, "lancement refusé");
    let t = trace();
    let ask = t.iter().position(|e| e == "?").unwrap();
    let told = t.iter().position(|e| e == "notice true").unwrap();
    let launch = t.iter().position(|e| e == "launch 1").unwrap();
    assert!(ask < told && told < launch, "{t:?}");
    assert_eq!(locks(), [(0, true)], "les vues sont déjà vides");
}

/// Une fenêtre ouverte sur un volume fermé le sait tout de suite ; au
/// déverrouillage elle reçoit l'avis comme les autres.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn a_window_opened_on_a_locked_volume_knows_it() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_of(&env, &log, &[], Some(1), None);
    s.volume_locked(true).unwrap();
    locks();
    s.launch(0).unwrap();
    assert_eq!(locks(), [(0, true)], "avertie à l'ouverture");
    s.volume_locked(false).unwrap();
    assert_eq!(locks(), [(0, false)]);
}

/// Au verrouillage, la session efface elle-même, dans le même tour, le
/// titre des fenêtres qui montrent le volume (« liste.txt (modifié) » est un
/// contenu du volume) : sans attendre que le client le demande ; le titre de
/// l'application qui ne montre rien reste.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_session_wipes_the_titles_of_windows_that_show_the_volume() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_of(&env, &log, &[], Some(1), None);
    let shows = s.launch(0).unwrap().unwrap();
    let other = s.launch(3).unwrap().unwrap();
    // Un titre de document dans chacune.
    for w in [shows, other] {
        s.desktop_mut().set_title(w, "liste.txt (modifié)").unwrap();
    }
    witness::reset();
    s.volume_locked(true).unwrap();
    assert_eq!(s.title(shows), Some(""), "titre neutre dans le même tour");
    assert_eq!(s.title(other), Some("liste.txt (modifié)"));
    assert!(
        witness::count(b"liste.txt (modifi") >= 1,
        "l'ancien titre est mis à zéro, pas seulement remplacé"
    );
}

/// Le sélecteur ouvert au verrouillage : ses aperçus (pixels du contenu) et
/// ses titres sont refaits dans le même tour depuis les tampons effacés ;
/// fermé, il ne garde aucun aperçu.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn an_open_switcher_is_redrawn_from_the_wiped_buffers_at_the_lock() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_of(&env, &log, &[], Some(1), None);
    let shows = s.launch(0).unwrap().unwrap();
    s.launch(3).unwrap();
    s.desktop_mut()
        .set_title(shows, "carnet-secret.txt")
        .unwrap();
    // Un caractère tapé : la sonde peint sa zone d'une couleur reconnaissable.
    tap(&mut s, 0x04);
    let painted = 0xFF10_2030 + 1;
    // Alt+Tab : le sélecteur s'ouvre, avec les aperçus.
    s.feed(DeviceEvent::Key {
        usage: 0xE2,
        pressed: true,
    })
    .unwrap();
    tap(&mut s, 0x2B);
    assert_eq!(s.desktop().seat().mode(), Mode::Switcher);
    let mut screen = screen(SCREEN);
    s.render(&mut screen).unwrap();
    assert!(
        screen.data().contains(&painted),
        "le détecteur voit l'aperçu"
    );
    witness::reset();
    s.volume_locked(true).unwrap();
    assert_eq!(
        s.desktop().seat().mode(),
        Mode::Switcher,
        "le sélecteur reste ouvert"
    );
    s.render(&mut screen).unwrap();
    assert!(
        screen.data().iter().all(|p| *p != painted),
        "plus un pixel de l'ancien contenu dans l'aperçu"
    );
    assert!(
        witness::count(b"carnet-secret.txt") >= 1,
        "le titre de la liste du sélecteur est effacé"
    );
}

/// Le sélecteur fermé ne garde ni aperçu ni titre de sa dernière ouverture :
/// ses textes (nom, titre, nom accessible) sont mis à zéro à la fermeture.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn a_closed_switcher_keeps_no_title_of_its_last_opening() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_of(&env, &log, &[], Some(1), None);
    let shows = s.launch(0).unwrap().unwrap();
    s.launch(3).unwrap();
    s.desktop_mut()
        .set_title(shows, "carnet-secret.txt")
        .unwrap();
    s.feed(DeviceEvent::Key {
        usage: 0xE2,
        pressed: true,
    })
    .unwrap();
    tap(&mut s, 0x2B);
    assert_eq!(s.desktop().seat().mode(), Mode::Switcher);
    let mut screen = screen(SCREEN);
    s.render(&mut screen).unwrap();
    // Alt relâché : le sélecteur se ferme.
    witness::reset();
    s.feed(DeviceEvent::Key {
        usage: 0xE2,
        pressed: false,
    })
    .unwrap();
    s.render(&mut screen).unwrap();
    assert_ne!(s.desktop().seat().mode(), Mode::Switcher);
    assert!(
        witness::count(b"carnet-secret.txt") >= 1,
        "les textes du sélecteur sont mis à zéro à la fermeture"
    );
}

/// Session où l'application 2 est une surface du système.
fn session_with_prompt<'e>(env: &'e Env, log: &Log) -> Session<'e, 'static> {
    session_with_prompt_on(env, log, SCREEN)
}

/// [`session_with_prompt`] sur un écran de taille `screen`.
fn session_with_prompt_on<'e>(env: &'e Env, log: &Log, screen: Size) -> Session<'e, 'static> {
    Session::new(
        env.fonts(),
        env.atlas.clone(),
        Setup {
            screen,
            look: look(Theme::Light, Dir::Ltr),
            layout: Layout::Fr,
            autostart: &[],
        },
        Box::new(stones()),
        Box::new(Probes {
            log: Rc::clone(log),
            refuse: None,
            single: None,
            power: Some(2),
        }),
        &DesktopTexts::FR,
    )
    .unwrap()
}

/// Ce que l'application `app` a reçu du clavier, le journal vidé.
fn keys_of(log: &Log, app: usize) -> Vec<Input> {
    log.borrow_mut()
        .drain(..)
        .filter_map(|(a, e)| match e {
            ClientEvent::Input(i @ (Input::Text(_) | Input::KeyDown(..))) if a == app => Some(i),
            _ => None,
        })
        .collect()
}

fn press(s: &mut Session<'_, '_>, usage: u8, pressed: bool) {
    s.feed(DeviceEvent::Key { usage, pressed }).unwrap();
}

/// Une touche tenue pendant la saisie d'un secret n'arrive jamais à
/// l'application qui reprend le clavier : ni par la répétition du bureau, ni
/// par celle du clavier, ni par une touche morte ; relâchée puis reprise,
/// elle compte à nouveau. De même dans l'autre sens.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier ; sur l'hôte ; sous Miri, a_held_key_says_nothing_to_the_next_receiver (tests/input.rs)"
)]
fn a_key_held_in_a_prompt_never_reaches_the_next_application() {
    let env = Env::new();
    for self_repeating in [false, true] {
        let log = Log::default();
        let mut s = session_with_prompt(&env, &log);
        let at = |now| Time { now, day: None };
        s.launch(0).unwrap();
        press(&mut s, 0x05, true);
        let prompt = s.launch(2).unwrap().unwrap();
        // Tenue dans l'application : rien pour l'invite.
        let _ = keys_of(&log, 2);
        s.tick(at(0)).unwrap();
        s.tick(at(10_000)).unwrap();
        press(&mut s, 0x05, true);
        assert_eq!(keys_of(&log, 2), [], "vers l'invite");
        press(&mut s, 0x05, false);
        // Une touche morte, puis une lettre tenue ; fermée à la souris.
        press(&mut s, 0x07, true);
        if self_repeating {
            press(&mut s, 0x07, true);
        }
        s.tick(at(20_000)).unwrap();
        press(&mut s, 0x2F, true);
        assert!(!keys_of(&log, 2).is_empty());
        let close = s
            .desktop()
            .seat()
            .stack()
            .button_rect(prompt, jaspe_desktop::FrameButton::Close)
            .unwrap();
        click(&mut s, Point::new(close.x0() + 5, close.y0() + 5));
        assert_eq!(s.windows(), 1, "l'invite est fermée");
        let _ = keys_of(&log, 0);
        for now in [30_000, 40_000, 50_000] {
            assert_eq!(s.tick(at(now)).unwrap(), None, "rien ne répète");
            press(&mut s, 0x07, true);
            press(&mut s, 0x2F, true);
        }
        assert_eq!(keys_of(&log, 0), [], "vers l'application");
        press(&mut s, 0x07, false);
        press(&mut s, 0x2F, false);
        // Un « e » (0x08) : ni « ê », ni rien d'autre.
        tap(&mut s, 0x08);
        tap(&mut s, 0x07);
        let texts: Vec<Input> = keys_of(&log, 0)
            .into_iter()
            .filter(|i| matches!(i, Input::Text(_)))
            .collect();
        assert_eq!(texts, [Input::Text('e'), Input::Text('d')]);
    }
}

/// Une petite session entière, de l'événement du pilote à l'application :
/// l'invite prend le clavier et le pointeur à l'application, le bureau ne
/// montre rien par-dessus elle, et une touche tenue ne la quitte pas.
/// Assez léger pour Miri : aucun rendu, un écran minuscule.
#[test]
fn a_small_session_hands_everything_to_a_prompt_and_back() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_with_prompt_on(&env, &log, Size::new(300, 200));
    s.launch(0).unwrap();
    tap(&mut s, 0x05);
    assert!(keys_of(&log, 0).contains(&Input::Text('b')));
    press(&mut s, 0x05, true);
    let prompt = s.launch(2).unwrap().unwrap();
    let _ = keys_of(&log, 2);
    // Répétée par le clavier, puis la touche Silex : rien ne passe.
    press(&mut s, 0x05, true);
    tap(&mut s, 0xE3);
    assert_eq!(s.desktop().seat().mode(), Mode::Normal);
    assert_eq!(keys_of(&log, 2), []);
    // Ce qui se tape est à l'invite, et à elle seule.
    press(&mut s, 0x07, true);
    let all: Vec<usize> = log
        .borrow()
        .iter()
        .filter(|(_, e)| matches!(e, ClientEvent::Input(Input::Text('d'))))
        .map(|(app, _)| *app)
        .collect();
    assert_eq!(all, [2]);
    s.desktop_mut().close_window(prompt).unwrap();
    log.borrow_mut().clear();
    press(&mut s, 0x07, true);
    assert_eq!(keys_of(&log, 0), [], "la touche tenue ne suit pas");
    tap(&mut s, 0x08);
    assert!(keys_of(&log, 0).contains(&Input::Text('e')));
}

/// Une lettre tenue ne passe pas à la recherche du lanceur, ni du lanceur à
/// l'application qui reprend le clavier ; Entrée tenue ne valide pas le
/// sélecteur. Relâchées puis reprises, elles comptent.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier ; sur l'hôte ; sous Miri, a_held_key_says_nothing_to_the_next_receiver (tests/input.rs)"
)]
fn a_held_key_follows_neither_into_the_launcher_nor_out_of_it() {
    let env = Env::new();
    let log = Log::default();
    let mut s = session_with_prompt(&env, &log);
    // Un tour de boucle : la plateforme déclare ses relâchements.
    s.run(&mut Bench::new(Vec::new())).unwrap();
    let at = |now| Time { now, day: None };
    s.launch(0).unwrap();
    press(&mut s, 0x05, true);
    s.tick(at(0)).unwrap();
    tap(&mut s, 0xE3);
    assert_eq!(s.desktop().seat().mode(), Mode::Launcher);
    let empty = full(&mut s);
    for now in [10_000, 20_000, 30_000] {
        assert_eq!(s.tick(at(now)).unwrap(), None, "rien ne répète");
        press(&mut s, 0x05, true);
    }
    assert!(full(&mut s).data() == empty.data(), "vers la recherche");
    press(&mut s, 0x05, false);
    press(&mut s, 0x05, true);
    assert!(full(&mut s).data() != empty.data(), "reprise, elle compte");
    // Le lanceur fermé, l'application ne la reçoit pas non plus.
    tap(&mut s, 0xE3);
    assert_eq!(s.desktop().seat().mode(), Mode::Normal);
    log.borrow_mut().clear();
    press(&mut s, 0x05, true);
    s.tick(at(40_000)).unwrap();
    assert_eq!(keys_of(&log, 0), [], "vers l'application");
    press(&mut s, 0x05, false);
    // Le sélecteur : Entrée tenue d'avant ne le valide pas.
    press(&mut s, 0x28, true);
    press(&mut s, 0xE2, true);
    tap(&mut s, 0x2B);
    assert_eq!(s.desktop().seat().mode(), Mode::Switcher);
    press(&mut s, 0x28, true);
    assert_eq!(s.desktop().seat().mode(), Mode::Switcher, "Entrée tenue");
}

/// Le sélecteur et le lanceur, de bout en bout, sur une plateforme qui dit
/// ses relâchements : ouvrir l'un ou l'autre rend muettes les touches tenues,
/// jamais Alt ni Silex. Alt tenu, chaque appui de Tab avance, Tab tenu non,
/// et le relâchement d'Alt valide.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier ; sur l'hôte ; sous Miri, a_held_key_says_nothing_to_the_next_receiver (tests/input.rs) et les essais des raccourcis globaux (jaspe-ui)"
)]
fn the_switcher_and_the_launcher_answer_their_keys_end_to_end() {
    const ALT: u8 = 0xE2;
    const TAB: u8 = 0x2B;
    const SILEX: u8 = 0xE3;
    const ESCAPE: u8 = 0x29;
    let env = Env::new();
    let log = Log::default();
    let mut s = session_with_prompt(&env, &log);
    s.run(&mut Bench::new(Vec::new())).unwrap();
    let [first, second, third] = [0, 3, 4].map(|app| s.launch(app).unwrap().unwrap());
    let mut now = 0;
    // Le temps passe entre deux événements, comme en vrai.
    let mut feed = |s: &mut Session<'_, '_>, usage, pressed| {
        press(s, usage, pressed);
        now += 1_000;
        s.tick(Time { now, day: None }).unwrap();
    };
    let state = |s: &Session<'_, '_>| (s.desktop().seat().mode(), focused(s));
    fn focused(s: &Session<'_, '_>) -> Option<jaspe_desktop::WindowId> {
        s.desktop().seat().stack().focused()
    }
    assert_eq!(state(&s), (Mode::Normal, Some(third)));
    // Combien d'appuis de Tab, Alt tenu, et la fenêtre validée.
    for (presses, held, chosen) in [(1, 0, second), (2, 0, first), (1, 5, first)] {
        feed(&mut s, ALT, true);
        for _ in 0..presses {
            feed(&mut s, TAB, true);
            assert_eq!(s.desktop().seat().mode(), Mode::Switcher);
            // Tenu : le clavier répète l'appui, rien n'avance.
            for _ in 0..held {
                feed(&mut s, TAB, true);
            }
            feed(&mut s, TAB, false);
            assert_eq!(s.desktop().seat().mode(), Mode::Switcher, "Alt tient");
        }
        feed(&mut s, ALT, false);
        assert_eq!(state(&s), (Mode::Normal, Some(chosen)), "{presses}, {held}");
        // Sur la troisième de nouveau, la deuxième derrière elle.
        for window in [first, second, third] {
            s.desktop_mut().focus_window(window).unwrap();
        }
        if held == 0 && presses == 2 {
            // Pour le tour suivant, la première est derrière la troisième.
            for window in [second, first, third] {
                s.desktop_mut().focus_window(window).unwrap();
            }
        }
    }
    // Échap abandonne le sélecteur ; Alt relâché ensuite ne valide rien.
    feed(&mut s, ALT, true);
    feed(&mut s, TAB, true);
    feed(&mut s, TAB, false);
    feed(&mut s, ESCAPE, true);
    feed(&mut s, ESCAPE, false);
    feed(&mut s, ALT, false);
    assert_eq!(state(&s), (Mode::Normal, Some(third)), "abandonné");
    // Silex seul ouvre et ferme ; Échap ferme.
    for close in [SILEX, ESCAPE] {
        feed(&mut s, SILEX, true);
        feed(&mut s, SILEX, false);
        assert_eq!(s.desktop().seat().mode(), Mode::Launcher);
        feed(&mut s, close, true);
        feed(&mut s, close, false);
        assert_eq!(state(&s), (Mode::Normal, Some(third)));
    }
    // L'application, elle, reçoit toujours ce qu'on tape.
    log.borrow_mut().clear();
    feed(&mut s, 0x05, true);
    assert!(keys_of(&log, 4).contains(&Input::Text('b')));
}
