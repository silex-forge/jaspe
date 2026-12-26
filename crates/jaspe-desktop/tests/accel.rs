//! Le rendu accéléré et son repli : la même image que le processeur, jamais
//! d'écran noir ni figé quand le moteur fait défaut, et rien des
//! applications chez lui dès que le bureau est verrouillé ou qu'un secret
//! est à l'écran.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::{Env, look, screen, stones};
use jaspe_desktop::{
    Client, ClientEvent, ClientRequest, DesktopTexts, DeviceEvent, EngineFault, EngineNews,
    EngineState, Exposure, FrameButton, Launched, Layout, Look, Platform, Preference, Request,
    Scale, Screen, Session, Setup, Shell, Time,
};
use jaspe_geom::{Point, Rect, Size};
use jaspe_gpu::Card;
use jaspe_gpu::engine::{
    Engine, OP_CLOSE, OP_DRAW, OP_FORGET, OP_KEEP, OP_OPEN, OP_SCENE, OP_SURFACE, OP_TRANSFER,
    OP_UPDATE, OP_WIPE, Residue,
};
use jaspe_gpu::fake::FakeCard;
use jaspe_gpu::fake_engine::{FakeEngine, PRESENTED, SHOWN, Trouble};
use jaspe_raster::{Color, Surface};
use jaspe_theme::Theme;
use jaspe_ui::{Button, Dir};

const SMALL: Size = Size::new(640, 480);
/// Le contenu d'une application, reconnaissable.
const CONTENT: u32 = 0xFF12_3456;

/// Ce que l'application 0 ajoute au sien, pour la reconnaître.
const SECRET: u32 = 0x0040_0000;

/// Ce qu'une application ajoute au sien le temps de montrer un secret.
const FLASH: u32 = 0x0020_0000;

/// Ce que l'essai commande au bureau.
#[derive(Default)]
struct Orders {
    locked: Cell<bool>,
    secret: Cell<bool>,
    color: Cell<u32>,
    /// Une couleur en plus, pour cette application seule.
    tint: Cell<(usize, u32)>,
    accelerated: Cell<Option<bool>>,
    theme: Cell<Option<Theme>>,
    /// L'application 1 s'ouvre en grand : plus d'un mébioctet.
    large: Cell<bool>,
    /// Le réglage n'est pas lu : le bureau n'en sait rien.
    unread: Cell<bool>,
    engine: Cell<EngineState>,
    system: Cell<bool>,
    /// Une application ordinaire à ouvrir.
    wants: Cell<Option<usize>>,
    /// L'application `quits` part d'elle-même.
    leave: Cell<bool>,
    quits: Cell<usize>,
    /// Une touche fait paraître un secret, un tour durant.
    flashes: Cell<bool>,
    /// Elle seule porte un secret.
    alone: Cell<bool>,
}

struct Painted(Rc<Orders>, u32, usize, bool);

impl Painted {
    fn color(&self) -> u32 {
        let (app, tint) = self.0.tint.get();
        self.0.color.get() + if app == self.2 { tint } else { 0 }
    }
    fn paint(&mut self, buffer: &mut Surface) -> Rect {
        let all = buffer.bounds();
        self.1 = self.color();
        let color = if self.0.locked.get() {
            0xFF00_0000
        } else {
            CONTENT.wrapping_add(self.1)
                + if self.2 == 0 { SECRET } else { 0 }
                + if self.3 { FLASH } else { 0 }
        };
        buffer.canvas().fill_rect(all, Color::from_argb(color));
        all
    }
}

impl Client for Painted {
    fn event(&mut self, event: ClientEvent, buffer: &mut Surface, _: Look) -> Rect {
        match event {
            ClientEvent::Resized(_) => self.paint(buffer),
            // Une touche montre un secret ; il s'efface au tour suivant.
            ClientEvent::Input(_) if self.0.flashes.get() => {
                self.3 = true;
                self.paint(buffer)
            }
            _ => Rect::EMPTY,
        }
    }
    fn poll(&mut self, buffer: &mut Surface, _: Look) -> Rect {
        if !self.3 && self.1 == self.color() {
            Rect::EMPTY
        } else {
            self.3 = false;
            self.paint(buffer)
        }
    }
    fn volume_locked(&mut self, _: bool, buffer: &mut Surface, _: Look) -> Rect {
        self.paint(buffer)
    }
    fn exposure(&self) -> Exposure {
        if self.3 || self.0.secret.get() && (self.2 == 0 || !self.0.alone.get()) {
            Exposure::Protected
        } else {
            Exposure::Shareable
        }
    }
    fn request(&mut self) -> Option<ClientRequest> {
        (self.2 == self.0.quits.get() && self.0.leave.take()).then_some(ClientRequest::Close)
    }
}

struct Post(Rc<Orders>);

impl Shell for Post {
    fn launch(&mut self, app: usize) -> Option<Launched> {
        Some(Launched {
            app: format!("App {app}"),
            title: String::from("Un document"),
            icon: None,
            size: if app == 1 && self.0.large.get() {
                Size::new(1000, 600)
            } else {
                Size::new(300, 200)
            },
            min: Size::new(120, 80),
            client: Box::new(Painted(Rc::clone(&self.0), 0, app, false)),
        })
    }
    fn system(&self, app: usize) -> bool {
        app == 5
    }
    fn wanted(&mut self) -> Option<usize> {
        let system = self.0.system.take().then_some(5);
        system.or_else(|| self.0.wants.take())
    }
    fn volume_locked(&mut self, _: bool) -> Option<bool> {
        Some(self.0.locked.get())
    }
    fn closed(&self) -> bool {
        self.0.locked.get()
    }
    fn engine(&mut self, state: EngineState) {
        self.0.engine.set(state);
    }
    fn preferences(&mut self, out: &mut Vec<Preference>) {
        out.extend(self.0.accelerated.take().map(Preference::Accelerated));
        out.extend(self.0.theme.take().map(Preference::Theme));
    }
}

type Script<'s> = Box<dyn FnMut(&mut Bench<'_>, u32) + 's>;

struct Bench<'s> {
    events: Vec<DeviceEvent>,
    firmware: Surface,
    card: FakeCard,
    engine: Option<FakeEngine>,
    now: u64,
    waits: u32,
    turns: u32,
    /// Temps passé avec un écran entièrement noir, au plus d'un trait.
    /// L'écran a déjà montré quelque chose.
    lit: bool,
    black: u64,
    blackest: u64,
    script: Option<Script<'s>>,
    /// À suivre : l'âge de ce que l'écran montre de l'application 1.
    watch: Option<Rc<Orders>>,
    turned: u64,
    stale: Option<u64>,
    stalest: u64,
    news: Vec<EngineNews>,
}

impl<'s> Bench<'s> {
    fn new(size: Size, turns: u32) -> Self {
        // Un transfert plus petit que l'écran : les couches se découpent.
        let engine = FakeEngine::new(64 * 1024);
        Self {
            events: Vec::new(),
            firmware: screen(size),
            card: FakeCard::new(Some(size)).with_engine(engine.offers()),
            engine: Some(engine),
            now: 0,
            waits: 0,
            turns,
            lit: false,
            black: 0,
            blackest: 0,
            script: None,
            watch: None,
            turned: 0,
            stale: None,
            stalest: 0,
            news: Vec::new(),
        }
    }
    fn watch(mut self, orders: &Rc<Orders>) -> Self {
        self.watch = Some(Rc::clone(orders));
        self
    }
    fn script(mut self, script: impl FnMut(&mut Bench<'_>, u32) + 's) -> Self {
        self.script = Some(Box::new(script));
        self
    }
    fn engine(&mut self) -> &mut FakeEngine {
        self.engine.as_mut().unwrap()
    }
    fn trace(&self) -> Vec<u64> {
        self.engine
            .as_ref()
            .unwrap()
            .offers()
            .borrow()
            .trace
            .clone()
    }
    /// L'heure, appels au moteur compris.
    fn clock(&self) -> u64 {
        self.now + self.card_clock()
    }
    fn card_clock(&self) -> u64 {
        self.engine
            .as_ref()
            .map_or(0, |e| e.offers().borrow().clock)
    }
    /// La couleur que l'application 1 doit montrer est-elle à l'écran ?
    fn is_current(&self, orders: &Orders) -> bool {
        let want = CONTENT.wrapping_add(orders.color.get()) << 8;
        self.card.screen().iter().any(|p| p << 8 == want)
    }
    fn key(&mut self, usage: u8) {
        for pressed in [true, false] {
            self.events.push(DeviceEvent::Key { usage, pressed });
        }
    }
}

impl Platform for Bench<'_> {
    fn next_event(&mut self) -> Option<DeviceEvent> {
        (!self.events.is_empty()).then(|| self.events.remove(0))
    }
    fn screen(&mut self) -> &mut dyn Screen {
        &mut self.firmware
    }
    fn time(&mut self) -> Time {
        Time {
            now: self.clock(),
            day: None,
        }
    }
    fn wait(&mut self, deadline: Option<u64>) -> bool {
        self.waits += 1;
        // Avant que l'essai ne change quoi que ce soit : ce tour a vu ceci.
        // L'âge court du début du tour qui a vu le changement jusqu'à la
        // présentation, appels au moteur et au pilote compris.
        let current = (self.watch.as_ref()).is_none_or(|o| self.is_current(o));
        if !current || self.stale.is_some() {
            let from = *self.stale.get_or_insert(self.turned);
            self.stalest = self.stalest.max(self.clock() - from);
        } else if self.watch.is_some() {
            self.stalest = self.stalest.max(self.clock() - self.turned);
        }
        if current {
            self.stale = None;
        }
        if let Some(mut script) = self.script.take() {
            script(self, self.waits);
            self.script = Some(script);
        }
        self.card.follow_engine();
        let next = deadline
            .unwrap_or(0)
            .saturating_sub(self.card_clock())
            .max(self.now + 1);
        let dark = self.card.screen().iter().all(|p| p << 8 == 0);
        self.lit |= !dark;
        if self.lit && dark {
            self.black += next - self.now;
            self.blackest = self.blackest.max(self.black);
        } else {
            self.black = 0;
        }
        self.now = next;
        if let Some(e) = &self.engine {
            e.offers().borrow_mut().now = next;
        }
        self.turned = self.clock();
        self.waits < self.turns
    }
    fn request(&mut self, _: Request) {}
    fn card(&mut self) -> Option<&mut dyn Card> {
        Some(&mut self.card)
    }
    fn engine(&mut self) -> Option<&mut dyn Engine> {
        self.engine.as_mut().map(|e| e as &mut dyn Engine)
    }
    fn engine_news(&mut self, news: EngineNews) {
        self.news.push(news);
    }
}

fn session<'e>(
    env: &'e Env,
    orders: &Rc<Orders>,
    size: Size,
    scale: Option<Scale>,
) -> Session<'e, 'static> {
    let mut look = look(Theme::Light, Dir::Ltr);
    look.scale = scale;
    if !orders.unread.get() {
        orders.accelerated.set(Some(true));
    }
    Session::new(
        env.fonts(),
        env.atlas.clone(),
        Setup {
            screen: size,
            look,
            layout: Layout::Us,
            autostart: &[0, 1],
        },
        Box::new(stones()),
        Box::new(Post(Rc::clone(orders))),
        &DesktopTexts::FR,
    )
    .unwrap()
}

/// L'écran entier, par le processeur.
fn by_the_processor(s: &mut Session<'_, '_>, size: Size) -> Surface {
    let mut out = screen(size);
    s.desktop_mut().damage_all();
    s.render(&mut out).unwrap();
    out
}

fn assert_true_image(bench: &Bench<'_>, s: &mut Session<'_, '_>, size: Size, what: &str) {
    let want = by_the_processor(s, size);
    let (shown, want) = (bench.card.screen(), want.data());
    let opaque = |p: u32| p | 0xFF00_0000;
    // Hors du bureau, les pixels que l'échelle laisse : une fenêtre qui
    // déborde y continue chez le moteur, le processeur y met le fond.
    let factor = u32::from(s.desktop().scale().factor());
    let inside = |i: usize| {
        let (x, y) = (i as u32 % size.width, i as u32 / size.width);
        x < size.width / factor * factor && y < size.height / factor * factor
    };
    let pairs = shown.iter().zip(want).enumerate();
    let wrong = pairs
        .filter(|(i, (a, b))| {
            opaque(**a) != opaque(**b)
                && (inside(*i) || !(what.contains("cas 6") || what.contains("cas 7")))
        })
        .map(|(i, _)| i)
        .next();
    if let Some(at) = wrong {
        let width = size.width as usize;
        panic!(
            "{what} : pixel ({}, {}) : {:08X} au lieu de {:08X}",
            at % width,
            at / width,
            shown[at],
            want[at]
        );
    }
}

/// Traîne la fenêtre du dessus par sa barre, jusque hors de l'écran.
fn drag_out(s: &mut Session<'_, '_>) {
    let id = s.desktop().seat().stack().focused().unwrap();
    let rect = |s: &Session<'_, '_>| s.desktop().seat().stack().rect(id).unwrap();
    let bar = rect(s);
    let to = |s: &mut Session<'_, '_>, x: i32, y: i32| {
        let at = s.pointer();
        let (dx, dy) = (x - at.x, y - at.y);
        s.feed(DeviceEvent::Motion { dx, dy }).unwrap();
    };
    let press = |s: &mut Session<'_, '_>, pressed| {
        let button = Button::Primary;
        s.feed(DeviceEvent::Button { button, pressed }).unwrap();
    };
    to(s, bar.x0() + 100, bar.y0() + 12);
    press(s, true);
    let screen = Rect::from_origin_size(Point::ORIGIN, s.desktop().screen());
    to(s, screen.x1() - 60, screen.y1() - 40);
    press(s, false);
    assert!(!screen.contains_rect(&rect(s)), "rien ne déborde");
}

/// Le moteur donne au pixel l'image du processeur : fenêtres, lanceur,
/// sélecteur (et un contenu qui change dessous), contenu changé, puis
/// transparent (une application ne perce pas l'écran), fenêtre traînée hors
/// de l'écran ; échelle 2 sur un écran impair.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn the_engine_shows_the_image_of_the_processor() {
    let env = Env::new();
    for (size, scale) in [(SMALL, 1), (Size::new(1281, 961), 2)] {
        // Rien, puis la touche Silex (lanceur), puis Alt + Tab tenus.
        for case in 0..8 {
            let orders = Rc::new(Orders::default());
            let mut s = session(&env, &orders, size, Scale::new(scale));
            if case >= 6 {
                drag_out(&mut s);
            }
            let held = Rc::clone(&orders);
            let mut bench = Bench::new(size, 20).script(move |b, wait| match (case, wait) {
                (1, 4) => b.key(0xE3),
                // Alt reste tenu ; Tab relâché ne se répète pas.
                (2 | 4 | 7, 4) => {
                    let keys = [(0xE2, true), (0x2B, true), (0x2B, false)];
                    b.events
                        .extend(keys.map(|(usage, pressed)| DeviceEvent::Key { usage, pressed }));
                }
                (3, 4) | (4 | 7, 7) => held.color.set(7),
                // L'octet d'opacité passe à zéro.
                (5, 4) => held.color.set(0x0100_0000),
                _ => {}
            });
            s.run(&mut bench).unwrap();
            assert!(bench.card.shows_engine(), "cas {case}, échelle {scale}");
            assert_eq!(bench.blackest, 0);
            assert_true_image(&bench, &mut s, size, &format!("cas {case} × {scale}"));
            assert_eq!(orders.engine.get(), EngineState::Ready);
        }
    }
}

/// Immobile, le bureau ne redessine rien et garde sa séance ; un contenu
/// changé ne renvoie que sa zone.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn an_idle_desktop_only_keeps_its_session() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let mut bench = Bench::new(SMALL, 250);
    s.run(&mut bench).unwrap();
    assert!(bench.now > 60_000);
    let engine = bench.engine();
    assert_eq!((engine.asked(OP_OPEN), engine.asked(OP_DRAW)), (1, 1));
    assert!(engine.asked(OP_KEEP) >= 5, "{}", engine.asked(OP_KEEP));
    let before = engine.asked(OP_SURFACE);
    bench.turns += 6;
    let change = Rc::clone(&orders);
    change.color.set(3);
    // La boucle est passée par l'arrêt : une autre séance.
    s.run(&mut bench).unwrap();
    assert_eq!(bench.engine().asked(OP_OPEN), 2);
    assert!(bench.engine().asked(OP_SURFACE) > before);
    assert!(bench.card.shows_engine());
    assert_true_image(&bench, &mut s, SMALL, "après un changement");
}

/// Chaque défaut du moteur, à chaque demande : le bureau reste juste, sans
/// noir de plus d'un battement ni image figée, et finit sur la vraie image.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn whatever_the_engine_does_the_desktop_goes_on() {
    let env = Env::new();
    let image = |generation: u64, resource: u64| [0, resource | generation << 32, 0, 0];
    let ops = [
        OP_OPEN,
        OP_TRANSFER,
        OP_SURFACE,
        OP_UPDATE,
        OP_SCENE,
        OP_DRAW,
    ];
    let troubles = [
        Trouble::Die,
        Trouble::Mute,
        Trouble::Slow(3),
        Trouble::Slow(500),
        Trouble::Refuse(1, 7),
        Trouble::Refuse(1, 0),
        Trouble::Refuse(2, 0),
        Trouble::Refuse(3, 0),
        Trouble::Refuse(3, 3),
        Trouble::Cut,
        Trouble::Refuse(5, 0),
        // Le même refus, venu avec l'issue d'une demande prise.
        Trouble::Lie([1, 7, 0, 0]),
        Trouble::Lie([1, 0, 0, 0]),
        Trouble::Lie([3, 0, 0, 0]),
        // Il ment : états inconnus, image d'une ressource jamais offerte,
        // d'une génération nulle ou déjà vue, « rien de neuf ».
        Trouble::Lie([99; 4]),
        Trouble::Lie(image(9, 77)),
        Trouble::Lie(image(0, 41)),
        Trouble::Lie(image(1, 41)),
        Trouble::Lie([0; 4]),
        // Des mots hors de leurs bornes.
        Trouble::Lie([0, 1 << 40, 8 << 20, 64 | 64 << 32]),
        Trouble::Lie([0, 0, 0, 7]),
        // Plus de place qu'annoncé ; occupé, dit avec l'issue.
        Trouble::Lie([0, 200 << 20, 0, 0]),
        Trouble::Lie([5, 0, 0, 0]),
    ];
    for op in ops {
        for trouble in troubles {
            for nth in [1, 2] {
                let what = format!("demande {op}, la {nth}, {trouble:?}");
                let orders = Rc::new(Orders::default());
                let mut s = session(&env, &orders, SMALL, None);
                let change = Rc::clone(&orders);
                let mut bench = Bench::new(SMALL, 90).watch(&orders).script(move |_, wait| {
                    if wait % 20 == 0 {
                        change.color.set(wait);
                    }
                });
                bench.engine().trouble(op, nth, trouble);
                s.run(&mut bench).unwrap();
                if trouble == Trouble::Refuse(5, 0) {
                    // Occupé : rien n'a changé, la même demande est refaite.
                    let opened = 1 + u32::from(op == OP_OPEN && nth == 1);
                    assert_eq!(bench.engine().asked(OP_OPEN), opened, "{what}");
                    assert!(bench.card.shows_engine(), "{what}");
                }
                if op == OP_SURFACE
                    && matches!(trouble, Trouble::Refuse(1, 7) | Trouble::Lie([1, 7, ..]))
                {
                    // Plus de place, dit tout de suite ou avec l'issue : la
                    // séance reste.
                    assert_eq!(bench.engine().asked(OP_OPEN), 1, "{what}");
                }
                // Un moteur qui dit avoir copié, ou pris la scène, et ne l'a
                // pas fait : rien ne le montre au bureau, même s'il affiche du noir. Tout autre défaut
                // laisse l'écran juste, 250 ms de retard au plus.
                let blind = matches!(op, OP_UPDATE | OP_SCENE) && trouble == Trouble::Lie([0; 4]);
                if !blind {
                    assert!(bench.blackest <= 250, "{what} : noir {} ms", bench.blackest);
                    assert!(
                        bench.stalest <= 250,
                        "{what} : {} ms de retard",
                        bench.stalest
                    );
                    assert_true_image(&bench, &mut s, SMALL, &what);
                }
            }
        }
    }
}

/// Mort au repos : 250 ms de noir au plus, puis le processeur pour de bon.
/// Cinq échecs sans avoir rien reçu : plus d'essai.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn an_engine_dead_at_rest_is_noticed_at_the_next_beat() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let mut bench = Bench::new(SMALL, 40).script(|b, wait| {
        if wait == 10 {
            assert!(b.card.shows_engine());
            b.engine().die();
        }
    });
    s.run(&mut bench).unwrap();
    assert!((1..=250).contains(&bench.blackest), "{}", bench.blackest);
    // Il avait du contenu : rien ne dit ce qu'il en reste.
    assert_eq!(orders.engine.get(), EngineState::Condemned);
    assert_true_image(&bench, &mut s, SMALL, "mort au repos");
    // Il meurt à chaque ouverture.
    let mut s = session(&env, &orders, SMALL, None);
    let mut bench = Bench::new(SMALL, 3000).script(|b, _| {
        b.engine().restart();
        b.engine().trouble(OP_OPEN, 1, Trouble::Die);
    });
    bench.engine().trouble(OP_OPEN, 1, Trouble::Die);
    s.run(&mut bench).unwrap();
    assert!(bench.now > 400_000);
    assert_eq!(bench.engine().asked(OP_OPEN), 5);
    assert_true_image(&bench, &mut s, SMALL, "abandonné");
    // C'est dit : cinq fois, puis l'abandon.
    let dead = EngineNews::Failed(EngineFault::Unreachable);
    assert_eq!(
        bench.news,
        [dead, dead, dead, dead, dead, EngineNews::GivenUp]
    );
    assert_eq!(orders.engine.get(), EngineState::GivenUp);
    // La mort sue de la plateforme : le noir ne dure pas jusqu'au battement.
    let mut s = session(&env, &orders, SMALL, None);
    let mut bench = Bench::new(SMALL, 20).script(|b, wait| {
        if wait == 10 {
            b.engine().tell_death();
            b.engine().die();
            b.events.push(DeviceEvent::Motion { dx: 1, dy: 0 });
        }
        if wait == 11 {
            assert!(!b.card.shows_engine());
        }
    });
    s.run(&mut bench).unwrap();
    assert_true_image(&bench, &mut s, SMALL, "mort sue");
}

/// Verrouillé, ou un secret à l'écran : le moteur oublie **avant** la
/// première image du processeur, ne tient plus rien, et ne reçoit plus un
/// pixel ; déverrouillé, il reprend.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn nothing_is_entrusted_while_locked_or_secret() {
    let env = Env::new();
    // Verrou, champ secret, surface du système ; moteur sain, lent, muet.
    for cause in 0..3 {
        for trouble in [None, Some(Trouble::Slow(20)), Some(Trouble::Mute)] {
            let what = format!("cause {cause}, {trouble:?}");
            let orders = Rc::new(Orders::default());
            let mut s = session(&env, &orders, SMALL, None);
            let o = Rc::clone(&orders);
            let mark = Rc::new(Cell::new(0));
            let marked = Rc::clone(&mark);
            let mut bench = Bench::new(SMALL, 60).script(move |b, wait| match wait {
                9 => {
                    assert!(b.card.shows_engine());
                    assert!(b.engine().received(CONTENT));
                    // Une image est en cours quand le secret paraît.
                    if let Some(trouble) = trouble {
                        b.engine().trouble(OP_DRAW, 1, trouble);
                    }
                    o.color.set(1);
                }
                10 => {
                    marked.set(b.trace().len());
                    b.engine().forget_received();
                    match cause {
                        0 => o.locked.set(true),
                        1 => o.secret.set(true),
                        _ => o.system.set(true),
                    }
                    o.color.set(2);
                }
                11 => {
                    // Au tour même : l'image du processeur est à l'écran.
                    assert!(!b.card.shows_engine());
                }
                _ => {}
            });
            s.run(&mut bench).unwrap();
            let after = bench.trace().split_off(mark.get());
            assert!(!after.contains(&SHOWN), "{what} : une image ressort");
            let presented = after.iter().position(|e| *e == PRESENTED);
            if trouble != Some(Trouble::Mute) {
                let wiped = after.iter().position(|e| *e == OP_WIPE);
                assert!(wiped.is_some() && wiped < presented, "{what} : {after:?}");
                assert!(bench.engine().is_blank(), "{what}");
            }
            for op in [OP_TRANSFER, OP_SURFACE, OP_UPDATE, OP_SCENE, OP_DRAW] {
                assert!(!after.contains(&op), "{what} : demande {op}");
            }
            for color in 0..3 {
                for own in [0, SECRET] {
                    assert!(!bench.engine().received(CONTENT + color + own), "{what}");
                }
            }
            assert_eq!(bench.blackest, 0, "{what}");
            assert_true_image(&bench, &mut s, SMALL, &what);
        }
    }
    // Ouvert de nouveau : une autre séance.
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = Bench::new(SMALL, 40).script(move |_, wait| match wait {
        10 => o.locked.set(true),
        20 => o.locked.set(false),
        _ => {}
    });
    s.run(&mut bench).unwrap();
    assert!(bench.card.shows_engine());
    assert_eq!(bench.engine().asked(OP_OPEN), 2);
    assert_true_image(&bench, &mut s, SMALL, "déverrouillé");
}

/// Sans curseur matériel, réglage coupé, ou bureau verrouillé d'emblée :
/// aucune séance. Coupé en route, la séance est fermée.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn the_engine_is_left_alone_when_it_must_not_serve() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let mut bench = Bench::new(SMALL, 8);
    let offers = bench.engine().offers();
    bench.card = FakeCard::new(Some(SMALL))
        .without_cursor()
        .with_engine(offers);
    s.run(&mut bench).unwrap();
    assert_eq!(bench.engine().asked(OP_OPEN), 0);
    let orders = Rc::new(Orders::default());
    orders.locked.set(true);
    let mut s = session(&env, &orders, SMALL, None);
    let mut bench = Bench::new(SMALL, 8);
    s.run(&mut bench).unwrap();
    assert_eq!(bench.engine().asked(OP_OPEN), 0);
    let orders = Rc::new(Orders::default());
    let o = Rc::clone(&orders);
    let mut s = session(&env, &orders, SMALL, None);
    let mut bench = Bench::new(SMALL, 20).script(move |b, wait| {
        if wait == 10 {
            assert!(b.card.shows_engine());
            o.accelerated.set(Some(false));
        }
    });
    s.run(&mut bench).unwrap();
    assert!(!bench.card.shows_engine());
    assert!(bench.trace().contains(&OP_CLOSE));
    assert_eq!(bench.blackest, 0);
    assert_true_image(&bench, &mut s, SMALL, "coupé");
}

/// Une carte trop petite pour les surfaces : le processeur, et la séance
/// n'est pas rouverte pour autant ; un écran qui change de taille, si.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_full_card_and_a_new_screen_size_are_survived() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let mut bench = Bench::new(SMALL, 30);
    bench
        .engine()
        .limit(SMALL.width as usize * SMALL.height as usize);
    s.run(&mut bench).unwrap();
    assert!(!bench.card.shows_engine());
    assert_eq!(bench.engine().asked(OP_OPEN), 1);
    assert_true_image(&bench, &mut s, SMALL, "carte pleine");
    let large = Size::new(800, 600);
    let mut s = session(&env, &orders, SMALL, None);
    let mut bench = Bench::new(SMALL, 60).script(move |b, wait| {
        if wait == 10 {
            b.card.set_mode(Some(large));
        }
    });
    s.run(&mut bench).unwrap();
    assert_eq!(s.desktop().device(), large);
    assert!(bench.card.shows_engine());
    assert_true_image(&bench, &mut s, large, "nouvelle taille");
}

/// « Rien de neuf » alors que Jaspe vient de confier une couleur neuve, puis
/// plus rien ne bouge : la couleur est à l'écran dans le tour même.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn nothing_new_is_not_believed_after_a_change() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = Bench::new(SMALL, 40).script(move |b, wait| {
        if wait == 10 {
            assert!(b.card.shows_engine() && b.is_current(&o));
            b.engine().trouble(OP_DRAW, 1, Trouble::Lie([0; 4]));
            o.color.set(5);
        }
        if wait == 11 {
            assert!(b.is_current(&o), "l'ancienne couleur reste à l'écran");
        }
    });
    s.run(&mut bench).unwrap();
    assert!(bench.is_current(&orders), "figé");
    assert_true_image(&bench, &mut s, SMALL, "rien de neuf");
}

/// Un moteur qui répond toujours, mais lentement, un pilote lent aussi : une
/// couleur neuve est à l'écran 250 ms après, que le moteur l'ait finie juste à
/// temps ou non, et un tour du bureau reste court.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_slow_engine_that_always_answers_does_not_hold_the_screen() {
    let env = Env::new();
    let mut kept = 0;
    for room in [1024, 64 * 1024] {
        for (pace, cost) in [(1, 0), (5, 0), (5, 20), (9, 5), (11, 20), (16, 20)] {
            let what = format!("{room} mots, {pace} et {cost} ms");
            let orders = Rc::new(Orders::default());
            let mut s = session(&env, &orders, SMALL, None);
            let o = Rc::clone(&orders);
            let mut bench = Bench::new(SMALL, 300);
            let engine = FakeEngine::new(room);
            bench.card = FakeCard::new(Some(SMALL)).with_engine(engine.offers());
            bench.engine = Some(engine);
            let seen = Rc::new(Cell::new(0));
            let shown = Rc::clone(&seen);
            let mut bench = bench.watch(&orders).script(move |b, wait| {
                if wait == 10 {
                    // L'image du moteur est à l'écran ; une seule couleur
                    // change, tout ralentit.
                    assert!(b.card.shows_engine() && b.is_current(&o));
                    b.engine().pace(pace);
                    b.engine().offers().borrow_mut().show_cost = cost;
                    shown.set(b.trace().len());
                    o.color.set(5);
                }
            });
            s.run(&mut bench).unwrap();
            assert!(bench.stalest <= 250, "{what} : {} ms", bench.stalest);
            let after = bench.trace().split_off(seen.get());
            let next = after.iter().find(|e| [PRESENTED, SHOWN].contains(e));
            kept += u32::from(next == Some(&SHOWN));
            assert_true_image(&bench, &mut s, SMALL, &what);
        }
    }
    assert!(kept > 0, "le moteur a eu le temps, parfois");
}

/// L'échéance passée, le processeur présente son image sans un appel de plus
/// au moteur : l'oubli est demandé après.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_late_image_is_replaced_before_the_engine_hears_of_it() {
    let env = Env::new();
    for trouble in [
        Trouble::Slow(500),
        Trouble::Mute,
        Trouble::Refuse(3, 0),
        Trouble::Lie([0; 4]),
        Trouble::Lie([99; 4]),
    ] {
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let o = Rc::clone(&orders);
        let mark = Rc::new(Cell::new(0));
        let marked = Rc::clone(&mark);
        let mut bench = Bench::new(SMALL, 120).script(move |b, wait| {
            if wait == 10 {
                marked.set(b.trace().len());
                b.engine().trouble(OP_DRAW, 1, trouble);
                o.color.set(1);
            }
        });
        s.run(&mut bench).unwrap();
        let after = bench.trace().split_off(mark.get());
        let drawn = after.iter().position(|e| *e == OP_DRAW).unwrap();
        // Une réponse impossible condamne : l'arrêt, donc l'oubli d'abord.
        let wants: &[u64] = if matches!(trouble, Trouble::Lie(_)) {
            &[OP_WIPE, PRESENTED]
        } else {
            &[PRESENTED]
        };
        let next = &after[drawn + 1..];
        assert!(next.starts_with(wants), "{trouble:?} : {after:?}");
    }
}

/// Un secret paraît, le sélecteur s'ouvre dans la même rafale d'événements,
/// puis le secret s'efface : l'aperçu pris entre les deux ne sort pas, ni
/// tant que le sélecteur est ouvert, ni après.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_preview_of_a_passing_secret_stays() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = Bench::new(SMALL, 40).script(move |b, wait| match wait {
        10 => {
            assert!(b.card.shows_engine());
            o.flashes.set(true);
            b.key(0x04);
            b.events.extend([0xE2, 0x2B].map(|usage| DeviceEvent::Key {
                usage,
                pressed: true,
            }));
        }
        11 => o.flashes.set(false),
        25 => {
            assert!(!b.card.shows_engine(), "l'aperçu est chez le moteur");
            b.events.extend([0x2B, 0xE2].map(|usage| DeviceEvent::Key {
                usage,
                pressed: false,
            }));
        }
        _ => {}
    });
    s.run(&mut bench).unwrap();
    for own in [0, SECRET] {
        assert!(!bench.engine().received(CONTENT + own + FLASH), "sorti");
    }
    assert!(bench.card.shows_engine(), "le sélecteur fermé, il reprend");
    assert_true_image(&bench, &mut s, SMALL, "secret passager");
}

/// Un secret, le sélecteur ouvert dessus, puis la fenêtre part d'elle-même :
/// son aperçu ne sort pas.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_preview_outlives_no_secret_window() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    orders.secret.set(true);
    orders.alone.set(true);
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = Bench::new(SMALL, 40).script(move |b, wait| match wait {
        4 => b.events.extend([0xE2, 0x2B].map(|usage| DeviceEvent::Key {
            usage,
            pressed: true,
        })),
        8 => o.leave.set(true),
        _ => {}
    });
    s.run(&mut bench).unwrap();
    assert_eq!(s.windows(), 1);
    assert!(
        !bench.engine().received(CONTENT + SECRET),
        "l'aperçu est sorti"
    );
    // La fenêtre partie, son aperçu et son titre aussi : plus rien à cacher.
    assert!(bench.card.shows_engine());
    assert_true_image(&bench, &mut s, SMALL, "aperçu");
}

/// Verrouillé pendant qu'une image se prépare : un appel avant l'image du
/// processeur, la fermeture au plus après elle. L'oubli refusé, incohérent ou
/// sans réponse est dit, et plus rien n'est confié à ce moteur.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn the_lock_never_waits_for_the_engine() {
    let env = Env::new();
    for trouble in [
        Trouble::Mute,
        Trouble::Refuse(1, 1),
        Trouble::Refuse(3, 2),
        Trouble::Lie([0, 1, 0, 0]),
    ] {
        let what = format!("{trouble:?}");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let o = Rc::clone(&orders);
        let from = Cell::new((0, 0));
        let mut bench = Bench::new(SMALL, 4000).script(move |b, wait| match wait {
            10 => {
                assert!(b.card.shows_engine());
                b.engine().trouble(OP_DRAW, 1, Trouble::Slow(50));
                o.color.set(1);
            }
            11 => {
                assert!(b.card.shows_engine(), "une image se prépare");
                b.engine().trouble(OP_WIPE, 1, trouble);
                b.engine().pace(40);
                o.locked.set(true);
                o.color.set(2);
                from.set((b.trace().len(), b.card_clock()));
            }
            12 => {
                assert!(!b.card.shows_engine());
                let after = b.trace().split_off(from.get().0);
                assert_eq!(after[..2], [OP_WIPE, PRESENTED], "{after:?}");
                assert!(matches!(after[2..], [] | [OP_CLOSE]), "{after:?}");
                assert!(b.card_clock() - from.get().1 <= 80, "deux appels au plus");
                b.engine().pace(0);
            }
            3000 => o.locked.set(false),
            _ => {}
        });
        s.run(&mut bench).unwrap();
        assert!(bench.now > 60_000, "{what} : bien après les reprises");
        let why = match trouble {
            Trouble::Mute => EngineFault::Late,
            Trouble::Refuse(3, _) => EngineFault::Device(Residue::Output),
            Trouble::Refuse(..) => EngineFault::Refused,
            _ => EngineFault::Lied,
        };
        let told = bench.news.contains(&EngineNews::Condemned(why));
        assert!(told, "{what} : {:?}", bench.news);
        assert_eq!(bench.news.len(), 1, "{what} : {:?}", bench.news);
        assert_eq!(orders.engine.get(), EngineState::Condemned, "{what}");
        assert_eq!(
            bench.engine().asked(OP_OPEN),
            1,
            "{what} : rien de plus confié"
        );
        assert_eq!(bench.blackest, 0);
        assert_true_image(&bench, &mut s, SMALL, &what);
    }
}

/// Après une copie sans issue, le moteur meurt pendant l'oubli : la
/// condamnation.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_death_while_forgetting_condemns() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = Bench::new(SMALL, 1000).script(move |b, wait| {
        if wait == 10 {
            b.engine().trouble(OP_UPDATE, 1, Trouble::Slow(5000));
            o.color.set(1);
        }
        if wait > 10 && b.engine().asked(OP_WIPE) == 1 {
            b.engine().tell_death();
            b.engine().die();
        }
    });
    s.run(&mut bench).unwrap();
    let why = EngineFault::Unreachable;
    // L'image d'abord, puis la demande, ont passé leur borne.
    let late = EngineNews::Failed(EngineFault::Late);
    let news = [late, late, EngineNews::Condemned(why)];
    assert_eq!(bench.news, news);
    assert_true_image(&bench, &mut s, SMALL, "mort en oubliant");
}

/// Un tour qui s'achève juste après une image du moteur la garde : le
/// processeur ne recompose pas pour rien.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_turn_that_ends_on_an_image_keeps_it() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mark = Rc::new(Cell::new(0));
    let marked = Rc::clone(&mark);
    let mut bench = Bench::new(SMALL, 40).script(move |b, wait| {
        if wait == 10 {
            b.engine().offers().borrow_mut().show_cost = 20;
            marked.set(b.trace().len());
            o.color.set(1);
        }
    });
    s.run(&mut bench).unwrap();
    let after = bench.trace().split_off(mark.get());
    assert!(
        after.contains(&SHOWN) && !after.contains(&PRESENTED),
        "{after:?}"
    );
    assert_true_image(&bench, &mut s, SMALL, "gardée");
}

/// Un contenu changé dans une fenêtre réduite, puis restaurée : le moteur
/// l'a.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn what_changes_in_a_minimized_window_is_not_lost() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let click = |b: &mut Bench<'_>| {
        for pressed in [true, false] {
            let button = Button::Primary;
            b.events.push(DeviceEvent::Button { button, pressed });
        }
    };
    let stack = s.desktop().seat().stack();
    let id = stack.focused().unwrap();
    let frame = stack.button_rect(id, FrameButton::Minimize).unwrap();
    // Son bouton du panneau : le second, sous le logo et l'indicateur.
    let button = Point::new(28, 152);
    let away = (button.x - frame.x0() - 16, button.y - frame.y0() - 14);
    let from = s.pointer();
    let (dx, dy) = (frame.x0() + 16 - from.x, frame.y0() + 14 - from.y);
    s.feed(DeviceEvent::Motion { dx, dy }).unwrap();
    let o = Rc::clone(&orders);
    let mut bench = Bench::new(SMALL, 60).script(move |b, wait| match wait {
        // Le moteur tarde : l'écran n'est pas décrit de nouveau avant la fin
        // de son image, et la fenêtre n'y est jamais absente.
        10 => {
            assert!(b.card.shows_engine());
            b.engine().trouble(OP_DRAW, 1, Trouble::Slow(8));
            o.color.set(1);
        }
        11 => {
            click(b);
            o.color.set(5);
        }
        12 => {
            let (dx, dy) = away;
            b.events.push(DeviceEvent::Motion { dx, dy });
            click(b);
        }
        _ => {}
    });
    s.run(&mut bench).unwrap();
    assert!(!s.desktop().seat().stack().is_minimized(id));
    assert!(bench.card.shows_engine());
    assert_true_image(&bench, &mut s, SMALL, "restaurée");
}

/// Coupé puis remis dans la même session : le moteur reprend. Une fenêtre
/// fermée rend sa surface. Tant que le réglage n'est pas lu, rien.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn the_setting_goes_off_and_on_and_a_closed_window_frees_its_surface() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = Bench::new(SMALL, 60).script(move |b, wait| match wait {
        10 => o.accelerated.set(Some(false)),
        20 => {
            assert!(!b.card.shows_engine() && b.engine().is_blank());
            o.accelerated.set(Some(true));
        }
        30 => {
            assert!(b.card.shows_engine());
            assert_eq!(b.engine().asked(OP_OPEN), 2);
            // Le fond, le panneau, deux fenêtres.
            assert_eq!(b.engine().surfaces(), 4);
            o.leave.set(true);
        }
        59 => assert_eq!(b.engine().surfaces(), 3),
        _ => {}
    });
    s.run(&mut bench).unwrap();
    assert_true_image(&bench, &mut s, SMALL, "remis");
    orders.unread.set(true);
    let mut s = session(&env, &orders, SMALL, None);
    let mut bench = Bench::new(SMALL, 10);
    s.run(&mut bench).unwrap();
    assert_eq!(bench.engine().asked(OP_OPEN), 0);
}

/// L'appel échoue pendant l'oubli et le moteur survit : rien ne prouve qu'il a
/// oublié. C'est dit, et rien n'est plus confié, réglage coupé puis remis ou
/// moteur relancé.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_failed_call_is_not_a_proof_of_death() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = Bench::new(SMALL, 500).script(move |b, wait| match wait {
        10 => {
            assert!(b.card.shows_engine());
            b.engine().trouble(OP_WIPE, 1, Trouble::Cut);
            o.locked.set(true);
        }
        20 => o.locked.set(false),
        300 => o.accelerated.set(Some(false)),
        320 => o.accelerated.set(Some(true)),
        400 => b.engine().restart(),
        _ => {}
    });
    s.run(&mut bench).unwrap();
    let why = EngineFault::Unreachable;
    assert_eq!(bench.news, [EngineNews::Condemned(why)]);
    assert_eq!(orders.engine.get(), EngineState::Condemned);
    assert_eq!(bench.engine().asked(OP_OPEN), 1);
    assert_true_image(&bench, &mut s, SMALL, "relancé");
}

/// Verrouillé à chaque moment d'une ouverture : ce qui n'est pas parti est
/// abandonné sans être envoyé, et le tour du verrou fait deux appels au plus.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn the_lock_drops_an_opening() {
    let env = Env::new();
    for op in [OP_OPEN, OP_TRANSFER] {
        for trouble in [
            Trouble::Slow(1),
            Trouble::Slow(50),
            Trouble::Refuse(5, 0),
            Trouble::Lie([99; 4]),
            Trouble::Mute,
            Trouble::Cut,
        ] {
            for at in 1..8 {
                let what = format!("demande {op}, {trouble:?}, tour {at}");
                let orders = Rc::new(Orders::default());
                let mut s = session(&env, &orders, SMALL, None);
                let o = Rc::clone(&orders);
                let (from, seen) = (Cell::new(0), Cell::new(0));
                let said = what.clone();
                let mut bench = Bench::new(SMALL, 20).script(move |b, wait| {
                    if wait == at {
                        o.locked.set(true);
                        seen.set(b.trace().len());
                    }
                    if wait == at + 1 {
                        let sent = b.trace().split_off(seen.get());
                        for op in [OP_OPEN, OP_TRANSFER] {
                            assert!(!sent.contains(&op), "{said} : {sent:?}");
                        }
                        let calls = b.engine().offers().borrow().calls - from.get();
                        assert!(calls <= 2, "{said} : {calls} appels");
                    }
                    if wait >= at {
                        from.set(b.engine().offers().borrow().calls);
                    }
                });
                bench.engine().trouble(op, 1, trouble);
                s.run(&mut bench).unwrap();
                assert!(!bench.card.shows_engine(), "{what}");
                assert_true_image(&bench, &mut s, SMALL, &what);
            }
        }
    }
}

/// Un moteur mort, et su mort, ne réveille plus le bureau hors du battement.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_dead_engine_does_not_keep_the_desktop_awake() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let from = Rc::new(Cell::new(0));
    let at = Rc::clone(&from);
    let mut bench = Bench::new(SMALL, 60).script(move |b, wait| match wait {
        10 => {
            b.engine().tell_death();
            b.engine().die();
        }
        40 => at.set(b.now),
        _ => {}
    });
    s.run(&mut bench).unwrap();
    assert!(
        bench.now - from.get() >= 19 * 250,
        "{}",
        bench.now - from.get()
    );
}

/// Une présentation commencée à temps et finie après l'échéance ne l'annule
/// pas : l'image est manquée, et comptée.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_presentation_that_ends_late_is_a_missed_image() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = Bench::new(SMALL, 30).script(move |b, wait| {
        if wait == 10 {
            b.engine().offers().borrow_mut().show_cost = 230;
            o.color.set(1);
        }
        if wait == 11 {
            b.engine().offers().borrow_mut().show_cost = 0;
        }
    });
    s.run(&mut bench).unwrap();
    assert_eq!(bench.news, [EngineNews::Failed(EngineFault::Late)]);
    assert_true_image(&bench, &mut s, SMALL, "présentée en retard");
}

/// La plateforme ne montre plus le moteur, puis le même processus revient :
/// son absence ne prouvait rien, il ne sert plus.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_missing_engine_is_not_a_dead_one() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let mut hidden = None;
    let mut bench = Bench::new(SMALL, 200).script(move |b, wait| match wait {
        10 => {
            assert!(b.card.shows_engine());
            hidden = b.engine.take();
        }
        20 => b.engine = hidden.take(),
        _ => {}
    });
    s.run(&mut bench).unwrap();
    let why = EngineNews::Condemned(EngineFault::Unreachable);
    assert_eq!(bench.news.last(), Some(&why));
    assert_eq!(bench.engine().asked(OP_OPEN), 1);
    assert_eq!(orders.engine.get(), EngineState::Condemned);
    assert_true_image(&bench, &mut s, SMALL, "caché puis revenu");
}

/// Fermer n'efface rien chez la carte : du contenu confié, le moteur l'oublie
/// d'abord, et la séance n'est fermée qu'une fois l'oubli confirmé.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_session_is_wiped_before_it_is_closed() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let o = Rc::clone(&orders);
    let mut s = session(&env, &orders, SMALL, None);
    let mark = Rc::new(Cell::new(0));
    let marked = Rc::clone(&mark);
    let mut bench = Bench::new(SMALL, 60).script(move |b, wait| {
        if wait == 10 {
            assert!(b.card.shows_engine());
            marked.set(b.trace().len());
            o.accelerated.set(Some(false));
        }
    });
    s.run(&mut bench).unwrap();
    let mut after = bench.trace().split_off(mark.get());
    after.retain(|e| *e != PRESENTED);
    assert_eq!(after, [OP_WIPE, OP_CLOSE]);
    assert!(bench.news.is_empty() && bench.engine().is_blank());
}

/// La carte refuse et la séance finit : une autre s'ouvre plus tard. Mais si ce
/// qu'elle dit laisser est impossible à cette demande, ou si
/// le transfert est peut-être encore projeté chez lui, ce moteur ne sert plus.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn what_a_device_refusal_leaves_decides_of_the_engine() {
    let env = Env::new();
    for (op, left) in [OP_TRANSFER, OP_DRAW]
        .into_iter()
        .flat_map(|op| (0..=5).map(move |left| (op, left)))
    {
        let what = format!("demande {op}, reste {left}");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let mut bench = Bench::new(SMALL, 700);
        bench.engine().trouble(op, 1, Trouble::Refuse(3, left));
        s.run(&mut bench).unwrap();
        assert!(bench.now > 1500, "{what}");
        // Impossible à cette demande : une réponse qui condamne aussi.
        let again = left < 2 || op == OP_DRAW && [2, 4].contains(&left);
        assert_eq!(
            bench.engine().asked(OP_OPEN),
            1 + u32::from(again),
            "{what}"
        );
        assert_eq!(bench.card.shows_engine(), again, "{what}");
        let want = if again {
            EngineState::Ready
        } else {
            EngineState::Condemned
        };
        assert_eq!(orders.engine.get(), want, "{what}");
        assert_true_image(&bench, &mut s, SMALL, &what);
    }
}

/// Condamnée, l'accélération l'est pour toute la vie de la session : une boucle
/// relancée, un réglage coupé puis remis ou un moteur relancé n'y changent
/// rien.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_condemnation_outlives_the_loop() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = Bench::new(SMALL, 20).script(move |b, wait| {
        if wait == 10 {
            assert!(b.card.shows_engine());
            b.engine().trouble(OP_WIPE, 1, Trouble::Refuse(3, 1));
            o.locked.set(true);
        }
    });
    s.run(&mut bench).unwrap();
    orders.locked.set(false);
    let o = Rc::clone(&orders);
    bench.waits = 0;
    bench.turns = 400;
    let mut bench = bench.script(move |b, wait| match wait {
        100 => o.accelerated.set(Some(false)),
        110 => o.accelerated.set(Some(true)),
        200 => b.engine().restart(),
        _ => {}
    });
    s.run(&mut bench).unwrap();
    assert_eq!(bench.engine().asked(OP_OPEN), 1);
    assert!(!bench.card.shows_engine());
    assert_true_image(&bench, &mut s, SMALL, "condamnée");
}

/// Toute perte du droit d'accélérer suit le même ordre, seule ou en même temps
/// que le verrou : l'oubli demandé, puis l'image du processeur, puis la
/// fermeture.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn every_stop_forgets_presents_then_closes() {
    let env = Env::new();
    let bigger = Size::new(800, 480);
    for cause in 1..8_u8 {
        let has = |bit: u8| cause & bit != 0;
        let (locks, off, grows) = (has(1), has(2), has(4));
        let what = format!("verrou {locks}, réglage {off}, taille {grows}");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let o = Rc::clone(&orders);
        let mark = Rc::new(Cell::new(0));
        let marked = Rc::clone(&mark);
        let mut bench = Bench::new(SMALL, 30).script(move |b, wait| {
            if wait == 10 {
                assert!(b.card.shows_engine());
                marked.set(b.trace().len());
                if locks {
                    o.locked.set(true);
                }
                if off {
                    o.accelerated.set(Some(false));
                }
                if grows {
                    b.card.set_mode(Some(bigger));
                }
                o.color.set(1);
            }
        });
        s.run(&mut bench).unwrap();
        let mut after = bench.trace().split_off(mark.get());
        after.truncate(1 + after.iter().position(|e| *e == OP_CLOSE).expect(&what));
        after.dedup();
        assert_eq!(after, [OP_WIPE, PRESENTED, OP_CLOSE], "{what}");
        assert!(bench.news.is_empty(), "{what} : {:?}", bench.news);
    }
}

/// L'issue de la fermeture est lue : un transfert peut-être encore projeté
/// condamne ; un oubli confirmé après son échéance aussi.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_doubt_at_the_very_end_condemns_too() {
    let env = Env::new();
    for (op, trouble) in [
        (OP_CLOSE, Trouble::Refuse(3, 3)),
        (OP_CLOSE, Trouble::Lie([3, 3, 0, 0])),
        (OP_WIPE, Trouble::Slow(400)),
    ] {
        let what = format!("{op}, {trouble:?}");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let o = Rc::clone(&orders);
        let mut bench = Bench::new(SMALL, 3000).script(move |b, wait| {
            if wait == 10 {
                b.engine().trouble(op, 1, trouble);
                if op == OP_WIPE {
                    // La dernière relance part avant l'échéance, revient après.
                    b.engine().pace(13);
                }
                o.locked.set(true);
            }
            if wait == 2000 {
                b.engine().pace(0);
                o.locked.set(false);
            }
        });
        s.run(&mut bench).unwrap();
        assert_eq!(bench.engine().asked(OP_OPEN), 1, "{what}");
        assert!(!bench.card.shows_engine(), "{what}");
    }
}

/// Une réponse impossible condamne, même lue bien après l'échéance de l'image :
/// elle est jugée avant l'heure.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn an_impossible_answer_condemns_however_late() {
    let env = Env::new();
    let zone = 1 << 48 | 1 << 32;
    for (op, words) in [
        // Génération nulle, périmée, puis « rien de neuf » alors que tout l'est.
        (OP_DRAW, [0, 100, zone, 0]),
        (OP_DRAW, [0, 1 << 32 | 100, zone, 0]),
        (OP_DRAW, [0; 4]),
        // Il reste plus que ce qui a été annoncé.
        (OP_SURFACE, [0, 256 << 20, 0, 0]),
    ] {
        let what = format!("{op}, {words:?}");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let o = Rc::clone(&orders);
        let from = if op == OP_SURFACE { 1 } else { 10 };
        let seen = Cell::new(None);
        // Un appel par moitié de tour ; l'issue du mensonge vient trop tard.
        let mut bench = Bench::new(SMALL, 600).script(move |b, wait| {
            if wait == from {
                seen.set(Some(b.engine().asked(op)));
                b.engine().pace(9);
                b.engine().trouble(op, 1, Trouble::Lie(words));
                o.color.set(1);
            } else if let Some(before) = seen.get().filter(|_| wait > from) {
                let asked = b.engine().asked(op) > before;
                b.engine().pace(if asked { 250 } else { 9 });
                if asked {
                    seen.set(None);
                }
            } else {
                b.engine().pace(0);
            }
        });
        s.run(&mut bench).unwrap();
        let why = EngineNews::Condemned(EngineFault::Lied);
        assert_eq!(bench.news, [why], "{what}");
        assert_eq!(orders.engine.get(), EngineState::Condemned, "{what}");
        assert_eq!(bench.engine().asked(OP_OPEN), 1, "{what}");
    }
}

/// La boucle qui finit passe par l'arrêt : verrouiller et présenter ensuite,
/// sans elle, vient après l'oubli demandé. La suivante ferme et rouvre.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn leaving_the_loop_forgets_first() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let mut bench = Bench::new(SMALL, 20);
    s.run(&mut bench).unwrap();
    assert!(bench.card.shows_engine());
    assert_eq!(bench.trace().last(), Some(&OP_WIPE));
    orders.locked.set(true);
    s.volume_locked(true).unwrap();
    s.render(&mut screen(SMALL)).unwrap();
    // Déverrouillé avant que la boucle reprenne.
    orders.locked.set(false);
    s.volume_locked(false).unwrap();
    bench.turns += 60;
    s.run(&mut bench).unwrap();
    assert_eq!(bench.engine().asked(OP_CLOSE), 1);
    assert_eq!(bench.engine().asked(OP_OPEN), 2);
    assert!(bench.news.is_empty(), "{:?}", bench.news);
    assert!(bench.card.shows_engine(), "servi de nouveau");
    // Le bureau n'a pas tourné pendant une minute : l'oubli confirmé
    // entre-temps se lit à la reprise, et n'est pas en retard.
    bench.now += 60_000;
    bench.turns += 60;
    s.run(&mut bench).unwrap();
    assert!(bench.news.is_empty(), "{:?}", bench.news);
    assert_eq!(bench.engine().asked(OP_OPEN), 3);
    // Condamné en sortant : le poste le sait aussitôt, sans autre tour.
    bench.engine().trouble(OP_WIPE, 1, Trouble::Cut);
    bench.turns += 20;
    s.run(&mut bench).unwrap();
    assert_eq!(orders.engine.get(), EngineState::Condemned);
}

/// Mort en cours de tour, relancé avant le suivant : la disparition compte.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn an_engine_that_comes_back_at_once_was_still_lost() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = Bench::new(SMALL, 200).script(move |b, wait| {
        if wait == 10 {
            b.engine().trouble(OP_DRAW, 1, Trouble::Die);
            o.color.set(1);
        }
        if wait > 10 && !b.engine().is_alive() {
            b.engine().restart();
        }
    });
    s.run(&mut bench).unwrap();
    let lost = EngineFault::Unreachable;
    let news = [EngineNews::Failed(lost), EngineNews::Condemned(lost)];
    assert_eq!(bench.news, news);
    assert_eq!(bench.engine().asked(OP_OPEN), 1);
}

/// La carte refuse de rouvrir : le processeur dessine, c'est dit sans deviner
/// pourquoi, et rien n'est condamné.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_card_that_opens_no_more_is_said_and_not_condemned() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = Bench::new(SMALL, 3000).script(move |b, wait| match wait {
        10 => {
            assert!(b.card.shows_engine());
            o.locked.set(true);
        }
        20 => o.locked.set(false),
        11.. => b.engine().trouble(OP_OPEN, 1, Trouble::Refuse(3, 0)),
        _ => {}
    });
    s.run(&mut bench).unwrap();
    let no = EngineNews::Failed(EngineFault::Device(Residue::Unsaid));
    assert_eq!(bench.news, [no, no, no, no, no, EngineNews::GivenUp]);
    assert_eq!(orders.engine.get(), EngineState::Unopened);
    assert_true_image(&bench, &mut s, SMALL, "pas rouverte");
}

/// Au cinquième échec, c'est un arrêt comme les autres : l'oubli avant
/// l'image.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn the_last_failure_is_a_stop() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mark = Rc::new(Cell::new(0));
    let marked = Rc::clone(&mark);
    let mut bench = Bench::new(SMALL, 4000).script(move |b, wait| {
        if b.card.shows_engine() && b.news.len() < 5 {
            marked.set(b.trace().len());
            b.engine().trouble(OP_DRAW, 1, Trouble::Refuse(1, 1));
            o.color.set(wait);
        }
    });
    s.run(&mut bench).unwrap();
    assert_eq!(bench.news.last(), Some(&EngineNews::GivenUp));
    let after = bench.trace().split_off(mark.get());
    let drawn = after.iter().position(|e| *e == OP_DRAW).unwrap();
    let mut end = after[drawn + 1..].to_vec();
    end.truncate(1 + end.iter().position(|e| *e == OP_CLOSE).unwrap());
    end.dedup();
    assert_eq!(end, [OP_WIPE, PRESENTED, OP_CLOSE], "{after:?}");
}

/// Un appel au moteur, tel que mesuré au pire sous Silex.
const CALL: u64 = 23;
/// Millisecondes par Mio copié, et ce qu'il faut en 640 × 480 pour attendre
/// autant qu'en 3840 × 2160.
const COPY: u64 = 25;
const COPY_4K: u64 = COPY * 27;

/// Les heures où ces demandes sont parties.
fn sent_at(bench: &Bench<'_>, op: u64) -> Vec<u64> {
    let offers = bench.engine.as_ref().unwrap().offers();
    let sent = &offers.borrow().sent;
    let these = sent.iter().filter(|(o, _)| *o == op);
    these.map(|(_, at)| *at).collect()
}

/// Les durées mesurées avec le vrai moteur : `size`, millisecondes par Mio.
fn slow_bench<'s>(size: Size, turns: u32, room: usize, copy: u64) -> Bench<'s> {
    let mut bench = Bench::new(size, turns);
    let mut engine = FakeEngine::new(room);
    engine.pace(CALL);
    engine.work(copy, 20);
    bench.card = FakeCard::new(Some(size)).with_engine(engine.offers());
    bench.engine = Some(engine);
    bench
}

fn count(trace: &[u64], op: u64) -> usize {
    trace.iter().filter(|e| **e == op).count()
}

/// Durées réelles : le premier remplissage dure des secondes, le processeur
/// dessine pendant ce temps ce que les applications changent, puis l'image du
/// moteur paraît. Ni échec, ni oubli, ni surface refaite.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_long_fill_ends_in_an_image() {
    let env = Env::new();
    for (size, room, copy) in [
        (Size::new(1360, 768), 1024 * 1024, COPY),
        (SMALL, 64 * 1024, COPY_4K),
    ] {
        let what = format!("{size:?}, {copy} ms par Mio");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, size, None);
        let o = Rc::clone(&orders);
        let first = Rc::new(Cell::new(0));
        let seen = Rc::clone(&first);
        let mut bench = slow_bench(size, 400, room, copy)
            .watch(&orders)
            .script(move |b, wait| {
                if b.card.shows_engine() {
                    if seen.get() == 0 {
                        seen.set(b.clock());
                    }
                } else if wait % 5 == 0 && wait < 40 {
                    // Une application change pendant le remplissage.
                    o.color.set(wait);
                }
            });
        s.run(&mut bench).unwrap();
        let first = first.get();
        assert!(first > 300 && first < 10_000, "{what} : {first} ms");
        // Un changement survenu pendant une image attend la suivante : deux
        // échéances, et leurs derniers appels.
        assert!(bench.stalest <= 500, "{what} : {} ms", bench.stalest);
        assert_eq!(bench.news, [], "{what}");
        assert!(bench.card.shows_engine(), "{what}");
        assert_eq!(bench.engine().asked(OP_SURFACE), 4, "{what}");
        assert_eq!(bench.engine().asked(OP_WIPE), 1, "{what} : la fin seule");
        assert_eq!(bench.blackest, 0);
        assert_true_image(&bench, &mut s, size, &what);
    }
}

/// Une image manquée va au processeur, et le moteur garde ce qu'il a : pas
/// d'oubli, pas une surface de refaite, et la suivante est juste.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_missed_image_keeps_what_is_entrusted() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let missed = Rc::new(Cell::new(false));
    let away = Rc::clone(&missed);
    let mut bench = Bench::new(SMALL, 200)
        .watch(&orders)
        .script(move |b, wait| match wait {
            10 => {
                assert!(b.card.shows_engine());
                b.engine().work(0, 600);
                o.color.set(1);
            }
            11.. if !b.card.shows_engine() && !away.get() => {
                away.set(true);
                b.engine().work(0, 0);
                // Changé pendant le repos : à ne pas perdre.
                o.color.set(2);
            }
            _ => {}
        });
    s.run(&mut bench).unwrap();
    assert!(missed.get(), "le processeur a pris cette image");
    assert_eq!(bench.news, [EngineNews::Failed(EngineFault::Late)]);
    assert!(bench.stalest <= 250, "{} ms", bench.stalest);
    assert_eq!(bench.engine().asked(OP_WIPE), 1, "la fin seule");
    assert_eq!(bench.engine().asked(OP_OPEN), 1);
    assert_eq!(bench.engine().asked(OP_SURFACE), 4);
    assert!(bench.card.shows_engine(), "le moteur reprend");
    assert_eq!(orders.engine.get(), EngineState::Ready);
    assert_true_image(&bench, &mut s, SMALL, "manquée");
}

/// Verrou, secret, surface du système ou réglage coupé pendant un
/// remplissage : ce qui est déjà parti est un contenu confié. L'oubli avant
/// l'image, puis plus rien ne part.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_partial_fill_is_entrusted_content() {
    let env = Env::new();
    for cause in 0..4 {
        for wanted in [1, 3, 6] {
            let what = format!("cause {cause}, copie {wanted}");
            let orders = Rc::new(Orders::default());
            let mut s = session(&env, &orders, SMALL, None);
            let o = Rc::clone(&orders);
            let mark = Rc::new(Cell::new(0));
            let marked = Rc::clone(&mark);
            let mut bench = slow_bench(SMALL, 120, 64 * 1024, COPY_4K).script(move |b, _| {
                if marked.get() == 0 && b.engine().asked(OP_UPDATE) == wanted {
                    assert!(!b.card.shows_engine());
                    marked.set(b.trace().len());
                    b.engine().forget_received();
                    match cause {
                        0 => o.locked.set(true),
                        1 => o.secret.set(true),
                        2 => o.system.set(true),
                        _ => o.accelerated.set(Some(false)),
                    }
                    o.color.set(2);
                }
            });
            s.run(&mut bench).unwrap();
            assert!(mark.get() > 0, "{what}");
            let after = bench.trace().split_off(mark.get());
            assert_eq!(after[..2], [OP_WIPE, PRESENTED], "{what} : {after:?}");
            for op in [OP_TRANSFER, OP_SURFACE, OP_UPDATE, OP_SCENE, OP_DRAW, SHOWN] {
                assert!(!after.contains(&op), "{what} : demande {op}");
            }
            assert_eq!(count(&after, OP_CLOSE), 1, "{what}");
            assert!(bench.engine().is_blank(), "{what}");
            for color in 0..3 {
                for own in [0, SECRET] {
                    assert!(!bench.engine().received(CONTENT + color + own), "{what}");
                }
            }
            assert_true_image(&bench, &mut s, SMALL, &what);
        }
    }
}

/// Mort, ou réponse impossible, pendant un remplissage : condamné, comme avec
/// une scène entière.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_doubt_during_a_fill_condemns() {
    let env = Env::new();
    for (trouble, why) in [
        (Trouble::Die, EngineFault::Unreachable),
        (Trouble::Lie([99; 4]), EngineFault::Lied),
        (Trouble::Refuse(3, 3), EngineFault::Device(Residue::Mapped)),
    ] {
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let mut bench = slow_bench(SMALL, 200, 64 * 1024, COPY_4K);
        bench.engine().trouble(OP_UPDATE, 3, trouble);
        s.run(&mut bench).unwrap();
        let told = bench.news.contains(&EngineNews::Condemned(why));
        assert!(told, "{trouble:?} : {:?}", bench.news);
        assert_eq!(bench.engine().asked(OP_UPDATE), 3, "{trouble:?}");
        assert_eq!(count(&bench.trace(), SHOWN), 0);
        assert_eq!(orders.engine.get(), EngineState::Condemned);
        assert_true_image(&bench, &mut s, SMALL, "condamné");
    }
}

/// Un remplissage sans fin a une borne : trente secondes, puis c'est un échec,
/// dit, et le processeur n'a jamais cessé de dessiner.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_fill_has_a_hard_bound() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let when = Rc::new(Cell::new(0));
    let failed = Rc::clone(&when);
    let began = Rc::new(Cell::new(0));
    let start = Rc::clone(&began);
    // Chaque copie tient sa borne (1,9 s) ; leur somme, non.
    let mut bench = slow_bench(SMALL, 20_000, 16 * 1024, 1900 * 16)
        .watch(&orders)
        .script(move |b, wait| {
            if start.get() == 0 && b.engine().asked(OP_SURFACE) > 0 {
                start.set(b.turned);
            }
            if !b.news.is_empty() && failed.get() == 0 {
                failed.set(b.clock());
                b.turns = wait + 5;
            } else if wait % 50 == 0 {
                o.color.set(wait);
            }
        });
    s.run(&mut bench).unwrap();
    // Trente secondes depuis la première demande, et l'appel en cours.
    let took = when.get() - began.get();
    assert!(
        (30_000 - CALL..=30_000 + CALL + 4).contains(&took),
        "{took} ms"
    );
    assert_eq!(bench.news, [EngineNews::Failed(EngineFault::Late)]);
    assert_eq!(orders.engine.get(), EngineState::Faulty);
    assert_eq!(count(&bench.trace(), SHOWN), 0);
    assert!(bench.stalest <= 250, "{} ms", bench.stalest);
    assert_true_image(&bench, &mut s, SMALL, "trop long");
}

/// En séance : le lanceur, une fenêtre neuve, une autre agrandie, puis
/// réduite et rendue. Le processeur les montre aussitôt, le moteur garde le
/// reste et reprend l'écran.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_new_or_resized_window_is_filled_behind_the_processor() {
    let env = Env::new();
    for case in 0..4 {
        let what = format!("cas {case}");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let id = s.desktop().seat().stack().focused().unwrap();
        let at = s
            .desktop()
            .seat()
            .stack()
            .button_rect(id, FrameButton::Maximize);
        let (at, from) = (at.unwrap(), s.pointer());
        let (dx, dy) = (at.x0() + 16 - from.x, at.y0() + 14 - from.y);
        s.feed(DeviceEvent::Motion { dx, dy }).unwrap();
        let mark = Rc::new(Cell::new((0, 0)));
        let marked = Rc::clone(&mark);
        let held = Rc::new(Cell::new(0));
        let holds = Rc::clone(&held);
        let mut bench = slow_bench(SMALL, 900, 64 * 1024, COPY * 4)
            .watch(&orders)
            .script(move |b, wait| {
                let click = |b: &mut Bench<'_>| {
                    for pressed in [true, false] {
                        let button = Button::Primary;
                        b.events.push(DeviceEvent::Button { button, pressed });
                    }
                };
                match wait {
                    300 => {
                        assert!(b.card.shows_engine());
                        marked.set((b.trace().len(), b.engine().asked(OP_SURFACE)));
                        match case {
                            // Le lanceur, aussitôt refermé : rien n'en reste.
                            0 | 1 => b.key(0xE3),
                            _ => click(b),
                        }
                    }
                    301 => {
                        // Au tour même, ou au suivant : le processeur.
                        assert!(!b.card.shows_engine(), "l'écran attend");
                        if case == 0 {
                            b.key(0xE3);
                        }
                    }
                    303 if case == 1 => b.key(0x28),
                    899 => holds.set(b.engine().surfaces()),
                    // Rendue à sa taille en plein remplissage.
                    303 if case == 3 => click(b),
                    _ => {}
                }
            });
        s.run(&mut bench).unwrap();
        let after = bench.trace().split_off(mark.get().0);
        assert_eq!(bench.news, [], "{what}");
        assert_eq!(count(&after, OP_WIPE), 1, "{what} : la fin seule");
        let made = bench.engine().asked(OP_SURFACE) - mark.get().1;
        assert!((1..=6).contains(&made), "{what} : {made} surfaces");
        assert!(bench.stalest <= 250, "{what} : {} ms", bench.stalest);
        assert!(bench.card.shows_engine(), "{what}");
        let windows = s.desktop().seat().stack().len();
        assert_eq!(held.get(), 2 + windows, "{what}");
        assert_true_image(&bench, &mut s, SMALL, &what);
    }
}

/// Un petit changement ne rend pas l'écran au processeur, même avec des appels
/// lents : l'ombre des fenêtres ne clignote pas.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_small_change_stays_with_the_engine() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mark = Rc::new(Cell::new(0));
    let marked = Rc::clone(&mark);
    let mut bench = slow_bench(SMALL, 500, 1024 * 1024, COPY)
        .watch(&orders)
        .script(move |b, wait| {
            if wait == 200 {
                assert!(b.card.shows_engine());
                marked.set(b.trace().len());
            }
            if wait >= 200 && wait % 40 == 0 {
                o.color.set(wait);
            }
        });
    bench.engine().pace(8);
    s.run(&mut bench).unwrap();
    let after = bench.trace().split_off(mark.get());
    assert!(count(&after, SHOWN) >= 7, "{after:?}");
    assert_eq!(count(&after, PRESENTED), 0, "{after:?}");
    assert!(bench.stalest <= 250, "{} ms", bench.stalest);
    assert_eq!(bench.news, []);
    assert_true_image(&bench, &mut s, SMALL, "petit changement");
}

/// Une couche peinte dans un état passager, revenue au premier avant d'être
/// décrite de nouveau : elle est refaite.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_layer_painted_in_a_passing_state_is_made_again() {
    let env = Env::new();
    for (from, back) in [(1, 3), (2, 8), (4, 12), (8, 20)] {
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let o = Rc::clone(&orders);
        // Le thème change, puis revient, pendant que le fond se copie.
        let mut bench = slow_bench(SMALL, 400, 16 * 1024, COPY).script(move |b, _| {
            let done = b.engine().asked(OP_UPDATE);
            if done == from {
                o.theme.set(Some(Theme::Dark));
            } else if done == back {
                o.theme.set(Some(Theme::Light));
            }
        });
        s.run(&mut bench).unwrap();
        assert!(bench.card.shows_engine());
        assert_eq!(bench.news, []);
        assert_true_image(&bench, &mut s, SMALL, &format!("copies {from} à {back}"));
    }
}

/// Pendant tout un remplissage, appels de 23 ms compris, chaque tour est au
/// processeur : ce qui a changé est à l'écran au tour même.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn every_turn_of_a_fill_is_the_processor_s() {
    let env = Env::new();
    for (pace, copy) in [(1, COPY_4K), (9, COPY), (CALL, COPY), (CALL, COPY_4K)] {
        let what = format!("appels de {pace} ms, {copy} ms par Mio");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let o = Rc::clone(&orders);
        let turns = Rc::new(Cell::new(0));
        let filled = Rc::clone(&turns);
        let before = Cell::new(0);
        let told = what.clone();
        let mut bench = slow_bench(SMALL, 120, 16 * 1024, copy).script(move |b, wait| {
            let trace = b.trace();
            if b.engine().asked(OP_SURFACE) > 0 && b.engine().asked(OP_SCENE) == 0 {
                filled.set(filled.get() + 1);
                let news = &trace[before.get()..];
                assert!(news.contains(&PRESENTED), "{told}, tour {wait} : {news:?}");
                assert!(b.is_current(&o), "{told}, tour {wait}");
            }
            before.set(trace.len());
            o.color.set(wait);
        });
        bench.engine().pace(pace);
        s.run(&mut bench).unwrap();
        assert!(turns.get() >= 20, "{what} : {} tours", turns.get());
    }
}

/// Une fenêtre se ferme pendant un remplissage, qu'il dure ou se répète :
/// l'arrêt, au tour même, puis un remplissage neuf sans elle.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_window_closed_during_a_fill_stops_it() {
    let env = Env::new();
    let size = Size::new(1360, 768);
    for case in 0..2 {
        let what = format!("cas {case}");
        let orders = Rc::new(Orders::default());
        orders.large.set(true);
        let mut s = session(&env, &orders, size, None);
        let o = Rc::clone(&orders);
        let mark = Rc::new(Cell::new(0));
        let marked = Rc::clone(&mark);
        let mut calm = 0;
        let mut bench = slow_bench(size, 420, 256 * 1024, COPY).script(move |b, wait| {
            if marked.get() == 0 {
                calm = if b.card.shows_engine() {
                    calm + 1
                } else {
                    calm
                };
                if calm > 0 {
                    calm += 1;
                    o.color.set(wait);
                }
                let now = match case {
                    0 => calm > 12,
                    _ => calm > 33,
                };
                if now && !b.card.shows_engine() {
                    o.leave.set(true);
                    marked.set(b.trace().len());
                }
            } else {
                assert!(wait > 0);
                b.engine().forget_received();
            }
        });
        s.run(&mut bench).unwrap();
        assert!(mark.get() > 0, "{what}");
        let after = bench.trace().split_off(mark.get());
        assert_eq!(after[..2], [OP_WIPE, PRESENTED], "{what} : {after:?}");
        assert!(after.contains(&OP_CLOSE), "{what}");
        assert_eq!(bench.engine().asked(OP_OPEN), 2, "{what} : repris");
        assert!(bench.card.shows_engine(), "{what}");
        assert_eq!(bench.news, [], "{what}");
        assert_true_image(&bench, &mut s, size, &what);
    }
}

/// Tout est confié. Vingt fenêtres s'ouvrent, puis se ferment une à une, au
/// repos, pendant une image, ou l'une juste après l'autre : toujours la carte,
/// aucun arrêt.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn twenty_windows_close_without_a_stop() {
    let env = Env::new();
    for case in 0..3 {
        let what = format!("cas {case}");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let o = Rc::clone(&orders);
        let (mut opened, mut closed, mut step, mut calm) = (0, 0, 0, 0);
        let done = Rc::new(Cell::new(0));
        let count_closed = Rc::clone(&done);
        let mut bench = slow_bench(SMALL, 4000, 256 * 1024, 1).script(move |b, wait| {
            calm = if b.card.shows_engine() { calm + 1 } else { 0 };
            if step == 1 {
                // La première application, par le lanceur.
                b.key(0x28);
                step = 0;
                calm = 0;
            } else if opened < 20 {
                if calm > 3 {
                    b.key(0xE3);
                    step = 1;
                    opened += 1;
                }
            } else if closed < 20 {
                if case == 1 {
                    // Une image est toujours en route.
                    o.tint.set((1, wait % 2));
                }
                if calm > 3 || (case == 2 && closed % 2 == 1) {
                    o.leave.set(true);
                    closed += 1;
                    calm = 0;
                }
            } else if calm > 10 {
                count_closed.set(closed);
                b.turns = wait;
            }
        });
        s.run(&mut bench).unwrap();
        assert_eq!(done.get(), 20, "{what}");
        assert_eq!(bench.news, [], "{what}");
        assert_eq!(bench.engine().asked(OP_OPEN), 1, "{what}");
        // Celui de la fin de la boucle.
        assert_eq!(count(&bench.trace(), OP_WIPE), 1, "{what}");
        assert!(bench.card.shows_engine(), "{what}");
        assert_true_image(&bench, &mut s, SMALL, &what);
    }
}

/// Une image manquée, puis le repos : tout est confié. Une fenêtre fermée
/// alors est oubliée sans attendre la fin du repos, et sans arrêt.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_window_closed_during_a_rest_is_forgotten() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mark = Rc::new(Cell::new((0, 0)));
    let marked = Rc::clone(&mark);
    let gone_early = Rc::new(Cell::new(false));
    let forgotten = Rc::clone(&gone_early);
    let mut bench = slow_bench(SMALL, 700, 256 * 1024, COPY).script(move |b, wait| {
        let (at, since) = marked.get();
        if at > 0 {
            if b.clock() < since + 900 {
                assert!(!b.card.shows_engine(), "le repos est tenu");
                let engine = b.engine();
                let held = [0, 1].iter().any(|c| engine.holds(CONTENT + c + SECRET));
                forgotten.set(forgotten.get() || !held);
            }
            return;
        }
        if !b.news.is_empty() {
            let engine = b.engine();
            assert!([0, 1].iter().any(|c| engine.holds(CONTENT + c + SECRET)));
            b.engine().work(COPY, 20);
            marked.set((b.trace().len(), b.clock()));
            o.leave.set(true);
        } else if wait > 100 && b.card.shows_engine() {
            b.engine().work(COPY, 700);
            o.color.set(1);
        }
    });
    s.run(&mut bench).unwrap();
    let after = bench.trace().split_off(mark.get().0);
    let gone = after.iter().position(|e| *e == OP_FORGET).unwrap();
    assert!(!after[..gone].contains(&OP_UPDATE), "{after:?}");
    assert!(!after[..gone].contains(&SHOWN), "{after:?}");
    assert!(gone_early.get(), "oubliée pendant le repos");
    assert_eq!(count(&bench.trace(), OP_WIPE), 1, "celui de la fin");
    assert_eq!(bench.news, [EngineNews::Failed(EngineFault::Late)]);
    assert!(bench.card.shows_engine());
    assert_true_image(&bench, &mut s, SMALL, "repos");
}

/// Pendant une image, une petite copie est préparée et le moteur occupé ; la
/// fenêtre se ferme : la copie ne part pas, et rien ne s'arrête.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_small_copy_for_a_closed_window_never_leaves() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let ready = Rc::new(Cell::new(0));
    let state = Rc::clone(&ready);
    let mut left = false;
    let mut bench = slow_bench(SMALL, 200, 256 * 1024, 1).script(move |b, wait| {
        let fresh = CONTENT + 7 + SECRET;
        match state.get() {
            0 if wait > 60 && b.card.shows_engine() => {
                state.set(b.engine().asked(OP_UPDATE));
                // Occupé : la copie est préparée, pas prise.
                b.engine().trouble(OP_UPDATE, 1, Trouble::Refuse(5, 0));
                o.tint.set((0, 7));
            }
            0 => {}
            before => {
                if b.engine().asked(OP_UPDATE) == before + 1 && !left {
                    // L'image est en route : la carte garde l'écran.
                    assert!(b.card.shows_engine());
                    left = true;
                    o.leave.set(true);
                }
                assert!(!b.engine().holds(fresh), "partie quand même");
            }
        }
    });
    s.run(&mut bench).unwrap();
    assert!(ready.get() > 0);
    assert_eq!(count(&bench.trace(), OP_WIPE), 1, "celui de la fin");
    assert_eq!(bench.news, []);
    assert!(bench.card.shows_engine());
    assert_true_image(&bench, &mut s, SMALL, "petite copie");
}

/// Une copie préparée, que le moteur n'a pas prise, pour une fenêtre fermée
/// depuis : elle ne part pas.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_copy_prepared_for_a_closed_window_never_leaves() {
    let env = Env::new();
    // De la première copie de ses pixels à la dernière.
    let mut tried = 0;
    for nth in 1..=14 {
        let what = format!("copie {nth}");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let o = Rc::clone(&orders);
        let mark = Rc::new(Cell::new(0));
        let marked = Rc::clone(&mark);
        let mut bench = slow_bench(SMALL, 200, 64 * 1024, COPY).script(move |b, _| {
            let there = b.engine().received(CONTENT + SECRET);
            if marked.get() == 0 && there && b.engine().asked(OP_UPDATE) == nth {
                // Occupé : la copie est dans le transfert, pas chez lui.
                assert_eq!(b.trace().last(), Some(&OP_UPDATE));
                marked.set(b.trace().len());
                o.leave.set(true);
            }
        });
        bench
            .engine()
            .trouble(OP_UPDATE, nth, Trouble::Refuse(5, 0));
        s.run(&mut bench).unwrap();
        if mark.get() == 0 {
            // Rien d'elle n'a encore été peint.
            continue;
        }
        tried += 1;
        let after = bench.trace().split_off(mark.get());
        assert_eq!(after[..2], [OP_WIPE, PRESENTED], "{what} : {after:?}");
        assert!(bench.card.shows_engine(), "{what}");
        assert_eq!(bench.news, [], "{what}");
        assert_true_image(&bench, &mut s, SMALL, &what);
    }
    assert!(tried > 1, "{tried}");
}

/// Le sélecteur ouvert porte toutes les fenêtres et leurs aperçus. L'une se
/// ferme, moteur au repos ou en plein remplissage : ses pixels quittent le
/// moteur avant toute autre copie, même si l'autre change sans cesse.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_closed_window_leaves_the_switcher_too() {
    let env = Env::new();
    // Sélecteur montré ; sélecteur qui se copie ; pas de sélecteur.
    for case in 0..3 {
        let what = format!("cas {case}");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let o = Rc::clone(&orders);
        let mark = Rc::new(Cell::new((0, 0)));
        let marked = Rc::clone(&mark);
        let opened = Cell::new(0);
        let told = what.clone();
        let mut bench = slow_bench(SMALL, 500, 64 * 1024, COPY).script(move |b, wait| {
            let mine = CONTENT + SECRET;
            let (_, at) = marked.get();
            if opened.get() == 0 && b.card.shows_engine() {
                opened.set(b.engine().asked(OP_UPDATE).max(1));
                if case < 2 {
                    for (usage, pressed) in [(0xE2, true), (0x2B, true), (0x2B, false)] {
                        b.events.push(DeviceEvent::Key { usage, pressed });
                    }
                }
            } else if at == 0 && opened.get() > 0 {
                let ready = match case {
                    0 => b.card.shows_engine() && b.engine().asked(OP_SURFACE) == 5,
                    1 => b.engine().asked(OP_UPDATE) >= opened.get() + 3,
                    _ => b.card.shows_engine(),
                };
                if ready {
                    assert!(b.engine().holds(mine), "{told}");
                    marked.set((b.trace().len(), wait));
                    o.leave.set(true);
                }
            } else if at > 0 {
                if wait < at + 60 {
                    o.color.set(wait - at);
                }
                // Quelques demandes, une par tour ou presque.
                assert!(wait < at + 12 || !b.engine().holds(mine), "{told} : gardée");
            }
        });
        s.run(&mut bench).unwrap();
        let (from, _) = mark.get();
        assert!(from > 0, "{what}");
        let after = bench.trace().split_off(from);
        let copy = after.iter().position(|e| *e == OP_UPDATE);
        let gone = (after.iter()).position(|e| [OP_FORGET, OP_WIPE].contains(e));
        assert!(gone.is_some() && gone < copy, "{what} : {after:?}");
        assert_eq!(bench.news, [], "{what}");
        assert!(bench.card.shows_engine(), "{what}");
        assert_true_image(&bench, &mut s, SMALL, &what);
    }
}

/// Des fenêtres qui se ferment, ou se protègent, sans laisser finir un remplissage :
/// seize arrêts, puis le processeur garde l'écran, et c'est dit. Rien n'est
/// condamné : le réglage coupé puis remis, le moteur reprend.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn fills_cut_short_have_a_bound() {
    let env = Env::new();
    for protect in [false, true] {
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let o = Rc::clone(&orders);
        let end = Rc::new(Cell::new(0));
        let ended = Rc::clone(&end);
        let (mut opened, mut step) = (0, 3);
        let mut bench = slow_bench(SMALL, 6000, 64 * 1024, COPY_4K).script(move |b, wait| {
            if ended.get() > 0 {
                match wait - ended.get() {
                    100 => {
                        assert_eq!(o.engine.get(), EngineState::GivenUp);
                        assert_eq!(b.engine().asked(OP_OPEN), 17);
                        b.engine().work(0, 0);
                        b.engine().pace(0);
                        o.accelerated.set(Some(false));
                    }
                    110 => o.accelerated.set(Some(true)),
                    200 => b.turns = wait,
                    _ => {}
                }
                return;
            }
            if !b.news.is_empty() {
                ended.set(wait);
                o.secret.set(false);
            } else if step < 3 {
                step += 1;
                if protect {
                    o.secret.set(false);
                } else {
                    // La première application revient, par le lanceur.
                    b.key(if step == 2 { 0xE3 } else { 0x28 });
                }
            } else if b.engine().asked(OP_OPEN) > opened && b.engine().holds(CONTENT + SECRET) {
                opened = b.engine().asked(OP_OPEN);
                step = 1;
                let sign = if protect { &o.secret } else { &o.leave };
                sign.set(true);
            }
        });
        s.run(&mut bench).unwrap();
        assert!(end.get() > 0, "protégée : {protect}");
        assert_eq!(bench.news, [EngineNews::GivenUp]);
        assert!(bench.card.shows_engine(), "le réglage remis");
        assert_true_image(&bench, &mut s, SMALL, &format!("protégée : {protect}"));
    }
}

/// Un remplissage qui aboutit efface le compte : vingt arrêts, un entre deux
/// images, n'ôtent rien.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_finished_fill_clears_the_count() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let (mut cuts, mut copied) = (0, 0);
    let mut bench = slow_bench(SMALL, 4000, 64 * 1024, COPY).script(move |b, wait| {
        if o.secret.get() {
            o.secret.set(false);
        } else if b.card.shows_engine() {
            // Verrouiller fait un remplissage neuf, sans compter.
            copied = b.engine().asked(OP_UPDATE);
            o.locked.set(true);
            if cuts == 20 {
                o.locked.set(false);
                b.turns = wait;
            }
        } else if o.locked.get() {
            o.locked.set(false);
        } else if copied > 0 && b.engine().asked(OP_UPDATE) > copied + 1 {
            copied = 0;
            cuts += 1;
            o.secret.set(true);
        }
    });
    s.run(&mut bench).unwrap();
    assert!(bench.engine().asked(OP_OPEN) > 40);
    assert_eq!(bench.news, []);
    assert!(bench.card.shows_engine());
}

/// Sélecteur ouvert, une fenêtre s'ouvre pendant que sa surface se remplit, y
/// est peinte, puis se ferme : ses pixels ne partent pas s'ils sont encore
/// ici, et tout est oublié s'ils sont partis.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_window_born_during_a_fill_leaves_with_its_pixels() {
    let env = Env::new();
    const BORN: u32 = CONTENT + 9;
    // La tranche refusée, occupé ; puis acceptée.
    for refused in [true, false] {
        let what = format!("refusée : {refused}");
        let orders = Rc::new(Orders::default());
        orders.quits.set(3);
        orders.tint.set((3, 9));
        let mut s = session(&env, &orders, Size::new(1360, 768), None);
        let o = Rc::clone(&orders);
        let step = Rc::new(Cell::new(0));
        let at = Rc::clone(&step);
        let mark = Rc::new(Cell::new(0));
        let marked = Rc::clone(&mark);
        let mut copied = 0;
        let told = what.clone();
        let mut bench =
            slow_bench(Size::new(1360, 768), 500, 64 * 1024, COPY).script(move |b, _| {
                let copies = b.engine().asked(OP_UPDATE);
                match at.get() {
                    0 if b.card.shows_engine() => {
                        for (usage, pressed) in [(0xE2, true), (0x2B, true), (0x2B, false)] {
                            b.events.push(DeviceEvent::Key { usage, pressed });
                        }
                        copied = copies;
                        at.set(1);
                    }
                    1 if copies > copied => {
                        o.wants.set(Some(3));
                        copied = copies;
                        at.set(2);
                    }
                    2 if refused => {
                        // Une demande sur deux est refusée : les pixels de la
                        // fenêtre sont dans le transfert, pas chez le moteur.
                        let odd = (copies - copied) % 2 == 1;
                        if odd && b.engine().received(BORN) && !b.engine().holds(BORN) {
                            assert_eq!(b.trace().last(), Some(&OP_UPDATE));
                            marked.set(b.trace().len());
                            o.leave.set(true);
                            at.set(3);
                        } else if !odd {
                            b.engine().trouble(OP_UPDATE, 1, Trouble::Refuse(5, 0));
                        }
                    }
                    2 if b.engine().holds(BORN) => {
                        marked.set(b.trace().len());
                        o.leave.set(true);
                        at.set(3);
                    }
                    3 => assert!(!b.engine().holds(BORN), "{told} : gardée"),
                    _ => {}
                }
            });
        s.run(&mut bench).unwrap();
        assert_eq!(step.get(), 3, "{what}");
        let after = bench.trace().split_off(mark.get());
        assert_eq!(after[..2], [OP_WIPE, PRESENTED], "{what} : {after:?}");
        assert_eq!(bench.news, [], "{what}");
        assert!(bench.card.shows_engine(), "{what}");
        assert_true_image(&bench, &mut s, Size::new(1360, 768), &what);
    }
}

/// Un remplissage auquel il manque des copies (une fenêtre d'une autre taille
/// depuis) n'a pas abouti : il n'efface pas le compte des arrêts.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_fill_with_holes_does_not_clear_the_count() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let id = s.desktop().seat().stack().focused().unwrap();
    // Le même bouton, à deux places : fenêtre libre, fenêtre agrandie.
    let click = |at: Point| {
        let button = Button::Primary;
        let go = |x, y| DeviceEvent::Motion { dx: x, dy: y };
        let press = |pressed| DeviceEvent::Button { button, pressed };
        [go(-9999, -9999), go(at.x, at.y), press(true), press(false)]
    };
    let mut places = Vec::new();
    for _ in 0..2 {
        let stack = s.desktop().seat().stack();
        let at = stack.button_rect(id, FrameButton::Maximize).unwrap();
        places.push(Point::new(at.x0() + 16, at.y0() + 14));
        for event in click(places[places.len() - 1]) {
            s.feed(event).unwrap();
        }
    }
    assert_ne!(places[0], places[1]);
    let o = Rc::clone(&orders);
    let (mut opened, mut copied, mut forgot) = (0_u32, 0, 0);
    let mut bench = slow_bench(SMALL, 9000, 64 * 1024, COPY).script(move |b, wait| {
        let now = [OP_OPEN, OP_UPDATE, OP_FORGET].map(|op| b.engine().asked(op));
        if !b.news.is_empty() || now[0] > 20 {
            b.turns = wait;
        } else if o.secret.get() {
            o.secret.set(false);
        } else if now[0] > opened && now[1] > copied {
            // Le premier remplissage est parti : la fenêtre change de taille.
            assert!(!b.card.shows_engine());
            opened = now[0];
            forgot = now[2];
            b.events.extend(click(places[(opened as usize + 1) % 2]));
        } else if now[0] == opened && now[2] > forgot {
            // Le second commence par oublier l'ancienne surface.
            copied = now[1];
            forgot = u32::MAX;
            o.secret.set(true);
        }
    });
    s.run(&mut bench).unwrap();
    assert_eq!(bench.news, [EngineNews::GivenUp]);
    assert_eq!(bench.engine().asked(OP_OPEN), 17);
}

/// Le signe de vie suit la règle des autres demandes : ni relancé après deux
/// secondes, ni accepté s'il répond trop tard.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_sign_of_life_has_its_two_seconds() {
    let env = Env::new();
    for pace in (985..1000).chain([2100]) {
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let mut bench = Bench::new(SMALL, 200).script(move |b, wait| {
            if b.card.shows_engine() {
                b.engine().pace(pace);
                // Un tour prend du temps, hors appels aussi.
                b.now += 5;
            }
            if !b.news.is_empty() {
                b.turns = wait;
            }
        });
        // Toujours occupé ; ou une bonne réponse, trop tard.
        if pace < 1000 {
            bench.engine().busy(OP_KEEP);
        }
        s.run(&mut bench).unwrap();
        let sent = sent_at(&bench, OP_KEEP);
        assert!(
            sent.iter().all(|at| at - sent[0] < 2000),
            "{pace} : {sent:?}"
        );
        assert_eq!(
            bench.news[..],
            [EngineNews::Failed(EngineFault::Late)],
            "{pace}"
        );
    }
}

/// Une demande passée ses deux secondes n'est pas envoyée une fois de plus.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn an_expired_request_is_not_sent_again() {
    let env = Env::new();
    // Occupé à chaque fois, la demande est répétée : la dernière réponse arrive
    // un peu avant les deux secondes, ou un peu après.
    for pace in 985..1000 {
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let mut bench = Bench::new(SMALL, 40).script(move |b, wait| {
            if b.engine().asked(OP_UPDATE) > 0 {
                b.engine().pace(pace);
            }
            if !b.news.is_empty() {
                b.turns = wait;
            }
        });
        bench.engine().busy(OP_UPDATE);
        s.run(&mut bench).unwrap();
        let sent = sent_at(&bench, OP_UPDATE);
        assert!(sent.len() > 2, "{pace} : {sent:?}");
        assert!(
            sent.iter().all(|at| at - sent[0] < 2000),
            "{pace} : {sent:?}"
        );
        assert_eq!(bench.news[0], EngineNews::Failed(EngineFault::Late));
    }
}

/// Une image commencée juste avant les trente secondes, et finie après, est un
/// échec comme le remplissage qu'elle termine.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn an_image_past_the_bound_is_a_failure() {
    let env = Env::new();
    let mut crossed = 0;
    for calm in (29_500..30_000).step_by(50) {
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let o = Rc::clone(&orders);
        let since = Cell::new(0);
        let shown = Rc::new(Cell::new(0));
        let when = Rc::clone(&shown);
        let mut bench = slow_bench(SMALL, 4000, 64 * 1024, COPY).script(move |b, wait| {
            if since.get() == 0 && b.engine().asked(OP_SURFACE) > 0 {
                since.set(b.turned);
            }
            let past = b.clock() - since.get();
            if when.get() == 0 && b.trace().contains(&SHOWN) {
                when.set(past);
                b.turns = wait + 5;
            }
            // Rien ne finit tant que tout change à chaque tour.
            if past < calm {
                o.color.set(wait);
            }
        });
        // Un dessin lent, mais dans l'échéance d'une image.
        bench.engine().work(COPY, 90);
        s.run(&mut bench).unwrap();
        // À temps, ou un échec : jamais après la borne sans le dire.
        let trace = bench.trace();
        let first = trace.iter().position(|e| *e == OP_WIPE).unwrap();
        if shown.get() <= 30_000 + CALL {
            assert_eq!(bench.news, [], "{calm}, {} ms", shown.get());
        } else {
            let late = EngineNews::Failed(EngineFault::Late);
            assert_eq!(bench.news, [late], "{calm}, {} ms", shown.get());
            crossed += count(&trace[..first], OP_DRAW);
        }
    }
    assert!(crossed > 0, "aucune image n'a passé la borne");
}

/// Un dessin que le moteur a pris trop tard n'est pas demandé deux fois.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_late_pending_is_not_asked_again() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mark = Rc::new(Cell::new(0));
    let marked = Rc::clone(&mark);
    let mut bench = Bench::new(SMALL, 400).script(move |b, wait| {
        if wait == 10 {
            assert!(b.card.shows_engine());
            // Le dessin part avant l'échéance, et l'appel rend la main après.
            b.engine().trouble(OP_DRAW, 1, Trouble::Hold(210));
            marked.set(b.trace().len());
            o.color.set(1);
        }
    });
    s.run(&mut bench).unwrap();
    assert_eq!(bench.news, [EngineNews::Failed(EngineFault::Late)]);
    let after = bench.trace().split_off(mark.get());
    // Celui-là, et un neuf après le repos.
    assert_eq!(count(&after, OP_DRAW), 2, "{after:?}");
    assert_eq!(count(&after, OP_WIPE), 1, "la fin seule : {after:?}");
}

/// Un contenu qui change sans cesse plus vite que la copie : aucune image du
/// moteur ne vient. Trente secondes sont un échec ; au cinquième, l'abandon est
/// dit. Le processeur, lui, n'a jamais cessé de dessiner.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_content_faster_than_its_copies_ends_in_a_said_failure() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = slow_bench(SMALL, 20_000, 64 * 1024, COPY_4K)
        .watch(&orders)
        .script(move |b, wait| {
            if b.news.len() < 6 {
                o.color.set(wait);
            } else {
                b.turns = b.turns.min(wait + 5);
            }
        });
    s.run(&mut bench).unwrap();
    let late = EngineNews::Failed(EngineFault::Late);
    let given_up = EngineNews::GivenUp;
    assert_eq!(bench.news, [late, late, late, late, late, given_up]);
    assert_eq!(orders.engine.get(), EngineState::GivenUp);
    assert!(bench.clock() > 150_000);
    assert!(bench.stalest <= 250, "{} ms", bench.stalest);
    assert_true_image(&bench, &mut s, SMALL, "abandonné");
}
