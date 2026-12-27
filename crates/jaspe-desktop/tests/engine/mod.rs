//! Le banc d'essai du rendu accéléré : des applications qu'on commande, une
//! fausse carte, un faux moteur et l'heure. Commun à `accel` et à `shared`.
#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use crate::common::{Env, look, screen, stones};
use jaspe_desktop::{
    Client, ClientEvent, ClientRequest, DesktopTexts, DeviceEvent, EngineNews, EngineState,
    Exposure, Launched, Layout, Look, Platform, Preference, Request, Scale, Screen, Session, Setup,
    Shell, Time,
};
use jaspe_geom::{Point, Rect, Size};
use jaspe_gpu::Card;
use jaspe_gpu::engine::Engine;
use jaspe_gpu::fake::FakeCard;
use jaspe_gpu::fake_engine::FakeEngine;
use jaspe_raster::{Color, Surface};
use jaspe_theme::Theme;
use jaspe_ui::{Button, Dir};

pub const SMALL: Size = Size::new(640, 480);
/// Le contenu d'une application, reconnaissable.
pub const CONTENT: u32 = 0xFF12_3456;

/// Ce que l'application 0 ajoute au sien, pour la reconnaître.
pub const SECRET: u32 = 0x0040_0000;

/// Ce qu'une application ajoute au sien le temps de montrer un secret.
pub const FLASH: u32 = 0x0020_0000;

/// Ce que l'essai commande au bureau.
#[derive(Default)]
pub struct Orders {
    pub locked: Cell<bool>,
    pub secret: Cell<bool>,
    pub color: Cell<u32>,
    /// Une couleur en plus, pour cette application seule.
    pub tint: Cell<(usize, u32)>,
    pub accelerated: Cell<Option<bool>>,
    pub theme: Cell<Option<Theme>>,
    /// L'application 1 s'ouvre en grand : plus d'un mébioctet.
    pub large: Cell<bool>,
    /// Le réglage n'est pas lu : le bureau n'en sait rien.
    pub unread: Cell<bool>,
    pub engine: Cell<EngineState>,
    pub system: Cell<bool>,
    /// Une application ordinaire à ouvrir.
    pub wants: Cell<Option<usize>>,
    /// L'application `quits` part d'elle-même.
    pub leave: Cell<bool>,
    pub quits: Cell<usize>,
    /// Une touche fait paraître un secret, un tour durant.
    pub flashes: Cell<bool>,
    /// Elle seule porte un secret.
    pub alone: Cell<bool>,
    /// L'application 1 ne repeint que des morceaux, loin les uns des autres.
    pub quilt: Cell<bool>,
    /// Elle ne repeint que son coin du bas, au bout.
    pub corner: Cell<bool>,
    /// Les autres que l'application 1 s'ouvrent trop petites pour être
    /// partagées.
    pub tiny: Cell<bool>,
    /// Chaque état du tampon de l'application 1.
    pub states: RefCell<BTreeSet<u64>>,
}

/// Les bords d'une zone cliente, à part : ses coins sont coupés.
const EDGE: usize = 8;

/// L'empreinte d'une zone, sans ses `edge` pixels de bord.
fn print_of(pixels: impl Fn(usize, usize) -> u32, size: Size, edge: usize) -> u64 {
    let (w, h) = (size.width as usize, size.height as usize);
    let mut hash = 0xCBF2_9CE4_8422_2325_u64;
    for y in edge..h - edge {
        for x in edge..w - edge {
            hash = (hash ^ u64::from(pixels(x, y) & 0xFF_FFFF)).wrapping_mul(0x0100_0000_01B3);
        }
    }
    hash
}

pub struct Painted(Rc<Orders>, u32, usize, bool);

impl Painted {
    pub fn color(&self) -> u32 {
        let (app, tint) = self.0.tint.get();
        self.0.color.get() + if app == self.2 { tint } else { 0 }
    }
    pub fn paint(&mut self, buffer: &mut Surface) -> Rect {
        let all = buffer.bounds();
        self.1 = self.color();
        let color = if self.0.locked.get() {
            0xFF00_0000
        } else {
            CONTENT.wrapping_add(self.1)
                + if self.2 == 0 { SECRET } else { 0 }
                + if self.3 { FLASH } else { 0 }
        };
        let quilted = self.0.quilt.get() && self.2 == 1;
        let part = match (quilted, self.1 % 4) {
            (false, _) | (true, 0) => all,
            (_, 1) => Rect::from_ltrb(all.x0(), all.y0(), all.x1(), all.y0() + 40),
            (_, 2) => Rect::from_ltrb(all.x0(), all.y1() - 40, all.x1(), all.y1()),
            _ => Rect::from_ltrb(all.x0() + 90, all.y0() + 90, all.x0() + 97, all.y0() + 95),
        };
        let part = if self.0.corner.get() && self.2 == 1 {
            Rect::from_ltrb(all.x1() - 4, all.y1() - 4, all.x1(), all.y1())
        } else {
            part
        };
        buffer.canvas().fill_rect(part, Color::from_argb(color));
        if self.2 == 1 {
            let (size, data) = (all.size(), buffer.data());
            let at = |x: usize, y: usize| data[y * size.width as usize + x];
            self.0.states.borrow_mut().insert(print_of(at, size, EDGE));
        }
        part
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

pub struct Post(Rc<Orders>);

impl Shell for Post {
    fn launch(&mut self, app: usize) -> Option<Launched> {
        Some(Launched {
            app: format!("App {app}"),
            title: String::from("Un document"),
            icon: None,
            size: if app == 1 && self.0.large.get() {
                Size::new(1000, 600)
            } else if app != 1 && self.0.tiny.get() {
                Size::new(200, 150)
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

pub type Script<'s> = Box<dyn FnMut(&mut Bench<'_>, u32) + 's>;

pub struct Bench<'s> {
    pub events: Vec<DeviceEvent>,
    pub firmware: Surface,
    pub card: FakeCard,
    pub engine: Option<FakeEngine>,
    pub now: u64,
    pub waits: u32,
    pub turns: u32,
    /// Temps passé avec un écran entièrement noir, au plus d'un trait.
    /// L'écran a déjà montré quelque chose.
    pub lit: bool,
    pub black: u64,
    pub blackest: u64,
    pub script: Option<Script<'s>>,
    /// À suivre : l'âge de ce que l'écran montre de l'application 1.
    pub watch: Option<Rc<Orders>>,
    pub turned: u64,
    pub stale: Option<u64>,
    pub stalest: u64,
    pub news: Vec<EngineNews>,
    /// L'écran à la fin du dernier tour, avant tout ce que fait la sortie.
    pub last: Vec<u32>,
    /// Et les surfaces alors partagées.
    pub sharing: usize,
    /// À suivre : la zone cliente de l'application 1, à l'écran.
    pub client: Option<(Rc<Orders>, Rect)>,
    /// Images du moteur qui n'étaient aucun de ses états, et toutes.
    pub mixed: (u32, u32),
    /// L'écran entier à la fin de chaque tour, en une empreinte, et si le
    /// moteur le montre.
    pub frames: Vec<(u64, bool)>,
    /// Le verrouillage est demandé au bout de tant de peintures en place, donc
    /// au milieu de l'une d'elles.
    pub lock_at: Option<(u32, Rc<Orders>)>,
}

impl<'s> Bench<'s> {
    pub fn new(size: Size, turns: u32) -> Self {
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
            last: Vec::new(),
            sharing: 0,
            client: None,
            mixed: (0, 0),
            frames: Vec::new(),
            lock_at: None,
        }
    }
    /// Un transfert de `room` mots.
    pub fn room(mut self, room: usize) -> Self {
        let engine = FakeEngine::new(room);
        self.card = FakeCard::new(self.card_size()).with_engine(engine.offers());
        self.engine = Some(engine);
        self
    }
    fn card_size(&self) -> Option<Size> {
        Some(Screen::size(&self.firmware))
    }
    /// Ce que l'écran montre de l'application 1 est-il un de ses états,
    /// entier ?
    fn check_client(&mut self) {
        let Some((orders, at)) = self.client.as_ref().filter(|_| self.card.shows_engine()) else {
            return;
        };
        let width = Screen::size(&self.firmware).width as usize;
        let from = at.y0() as usize * width + at.x0() as usize;
        let screen = self.card.screen();
        let shown = print_of(|x, y| screen[from + y * width + x], at.size(), EDGE);
        self.mixed.0 += u32::from(!orders.states.borrow().contains(&shown));
        self.mixed.1 += 1;
    }
    pub fn watch(mut self, orders: &Rc<Orders>) -> Self {
        self.watch = Some(Rc::clone(orders));
        self
    }
    pub fn script(mut self, script: impl FnMut(&mut Bench<'_>, u32) + 's) -> Self {
        self.script = Some(Box::new(script));
        self
    }
    pub fn engine(&mut self) -> &mut FakeEngine {
        self.engine.as_mut().unwrap()
    }
    pub fn trace(&self) -> Vec<u64> {
        self.engine
            .as_ref()
            .unwrap()
            .offers()
            .borrow()
            .trace
            .clone()
    }
    /// L'heure, appels au moteur compris.
    pub fn clock(&self) -> u64 {
        self.now + self.card_clock()
    }
    pub fn card_clock(&self) -> u64 {
        self.engine
            .as_ref()
            .map_or(0, |e| e.offers().borrow().clock)
    }
    /// La couleur que l'application 1 doit montrer est-elle à l'écran ?
    pub fn is_current(&self, orders: &Orders) -> bool {
        let want = CONTENT.wrapping_add(orders.color.get()) << 8;
        self.card.screen().iter().any(|p| p << 8 == want)
    }
    pub fn key(&mut self, usage: u8) {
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
        let now = self.clock();
        let paints = self.engine.as_ref().map_or(0, FakeEngine::paints);
        if let Some((_, orders)) = self.lock_at.take_if(|(at, _)| paints >= *at) {
            orders.locked.set(true);
        }
        Time { now, day: None }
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
        self.check_client();
        self.last = self.card.screen().to_vec();
        let whole = Screen::size(&self.firmware);
        let print = print_of(|x, y| self.last[y * whole.width as usize + x], whole, 0);
        self.frames.push((print, self.card.shows_engine()));
        self.sharing = self.engine.as_ref().map_or(0, |e| e.shared().0);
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

pub fn session<'e>(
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
pub fn by_the_processor(s: &mut Session<'_, '_>, size: Size) -> Surface {
    let mut out = screen(size);
    s.desktop_mut().damage_all();
    s.render(&mut out).unwrap();
    out
}

pub fn assert_true_image(bench: &Bench<'_>, s: &mut Session<'_, '_>, size: Size, what: &str) {
    let want = by_the_processor(s, size);
    let (shown, want) = (&bench.last, want.data());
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
pub fn drag_out(s: &mut Session<'_, '_>) {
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
