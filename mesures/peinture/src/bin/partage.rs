//! `cargo run --release -p jaspe-mesure-peinture --bin partage` : une image
//! **entière** d'une fenêtre agrandie (l'historique d'un terminal, un cran de
//! molette), dessinée par la carte : ses pixels copiés, puis peints en place.
//!
//! Compté : du cran de molette à l'image du moteur montrée, attentes du bureau
//! comprises, et les pixels présentés par le chemin du processeur entre-temps.
//! Dans les deux cas, le processeur compose la fenêtre et en écrit les pixels.
//! Le moteur est ici un simulacre : il recopie le transfert comme Opale le
//! fait, accepte les zones dites sans les lire, dessine en un temps nul, et ne
//! compte ni les appels du noyau ni la carte. Les durées réelles se mesurent sur Silex.
#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use jaspe_bureau::terminal::{GridSize, TermSession};
use jaspe_bureau::{DeviceEvent, Layout, Look, Services, Session, Setup, TERMINAL, Time};
use jaspe_desktop::{EngineNews, FrameButton, Platform, Request, Screen};
use jaspe_geom::{Point, Rect, Size};
use jaspe_gpu::engine::{
    BlobFault, Engine, Joined, Mapping, OP_CLOSE, OP_DAMAGE, OP_DRAW, OP_FORGET, OP_KEEP, OP_OPEN,
    OP_SHARE, OP_SURFACE, OP_UNSHARE, OP_UPDATE, OP_WIPE, STATUS_OK, STATUS_PENDING, Shared,
    Unreachable, pack, unpack,
};
use jaspe_gpu::{CAP_CURSOR, CAP_SCANOUT, Card, Fault, Offer};
use jaspe_mesure_peinture::SCREENS;
use jaspe_raster::{Color, Surface};
use jaspe_reglages::silex::{ACCELERATION, DESKTOP_SCHEMA};
use jaspe_reglages::{Client, Local, Service, Settings, Store, Value};
use jaspe_theme::{Scheme, Theme};
use jaspe_ui::{Button, Dir};

/// Images mesurées par mode, après autant de tours d'installation.
const IMAGES: usize = 60;
const WARM: Duration = Duration::from_millis(1500);
/// Mots du transfert, comme sur Silex.
const ROOM: usize = 256 << 10;
/// Octets de surfaces que le moteur dit avoir encore.
const LEFT: u64 = 200 << 20;

/// Un programme qui a rempli l'historique.
struct Journal(Vec<u8>);

impl TermSession for Journal {
    fn read(&mut self, out: &mut [u8]) -> usize {
        let n = out.len().min(self.0.len());
        for (to, from) in out.iter_mut().zip(self.0.drain(..n)) {
            *to = from;
        }
        n
    }
    fn write(&mut self, _: &[u8]) {}
    fn resize(&mut self, _: GridSize) {}
    fn ended(&self) -> bool {
        false
    }
}

/// Le moteur : des surfaces et des copies, rien d'autre.
struct Still {
    shares: bool,
    transfer: Vec<u32>,
    surfaces: BTreeMap<u64, (Size, Vec<u32>)>,
    lent: BTreeMap<u32, Vec<u32>>,
    outcome: [u64; 4],
    generation: u64,
    calls: u32,
}

const fn low(word: u64) -> u32 {
    (word & 0xFFFF_FFFF) as u32
}

impl Engine for Still {
    fn send(&mut self, words: [u64; 4], _: Joined) -> Result<Option<[u64; 4]>, Unreachable> {
        self.calls += 1;
        let [op, a, b, _] = words;
        let number = u64::from(low(a));
        self.outcome = [STATUS_OK, 0, 0, 0];
        match op {
            OP_KEEP | OP_DAMAGE => return Ok(Some(self.outcome)),
            OP_OPEN => {
                let screen = u64::from(low(a)) * u64::from(low(b)) * 4;
                self.outcome = [STATUS_OK, 256 << 20, screen.max(8 << 20), 64 | 64 << 32];
            }
            OP_SURFACE => {
                let size = Size::new(low(b), low(b >> 32));
                let count = size.width as usize * size.height as usize;
                self.surfaces.insert(number, (size, vec![0; count]));
                self.outcome[1] = LEFT;
            }
            OP_SHARE => {
                let size = self.surfaces.get(&number).map(|s| s.0);
                let words = size.and_then(Shared::of).map_or([0; 3], |s| s.words());
                self.outcome = [STATUS_OK, words[0], words[1], words[2]];
            }
            OP_UPDATE => {
                let zone = unpack(b);
                if let Some((size, pixels)) = self.surfaces.get_mut(&number) {
                    let side = |v: i32| usize::try_from(v).unwrap_or(0);
                    let width = zone.width() as usize;
                    let rows = pixels.chunks_exact_mut(size.width as usize);
                    let from = self.transfer.chunks_exact(width);
                    for (to, from) in rows
                        .skip(side(zone.y0()))
                        .zip(from.take(zone.height() as usize))
                    {
                        to[side(zone.x0())..][..width].copy_from_slice(from);
                    }
                }
            }
            OP_FORGET => {
                self.surfaces.remove(&number);
                self.outcome[1] = LEFT;
            }
            OP_DRAW => {
                self.generation += 1;
                let whole = pack(Rect::from_ltrb(0, 0, 1, 1));
                let name = (41 + self.generation % 2) | self.generation << 32;
                self.outcome = [STATUS_OK, name, whole, 1];
            }
            OP_WIPE | OP_CLOSE => {
                self.surfaces.clear();
                self.outcome[1] = if op == OP_WIPE {
                    self.generation + 1
                } else {
                    0
                };
            }
            _ => self.outcome[1] = if op == OP_UNSHARE { LEFT } else { 0 },
        }
        Ok(Some([STATUS_PENDING, 0, 0, 0]))
    }
    fn outcome(&mut self) -> Result<Option<[u64; 4]>, Unreachable> {
        self.calls += 1;
        Ok(Some(self.outcome))
    }
    fn room(&self) -> usize {
        ROOM
    }
    fn write(&mut self, at: usize, words: &[u32]) {
        self.transfer[at..at + words.len()].copy_from_slice(words);
    }
    fn wipe(&mut self) {
        self.transfer.fill(0);
    }
    fn shares(&self) -> bool {
        self.shares
    }
    fn map(&mut self, number: u32, bytes: u64) -> Mapping {
        let words = usize::try_from(bytes / 4).unwrap_or(0);
        self.lent.insert(number, vec![0; words]);
        Mapping::Done
    }
    fn paint(&mut self, number: u32, at: u64, stride: u32, width: usize, pixels: &[u32]) -> bool {
        let Some(memory) = self.lent.get_mut(&number) else {
            return false;
        };
        let at = usize::try_from(at / 4).unwrap_or(0);
        let rows = memory[at..].chunks_mut(stride as usize / 4);
        for (to, from) in rows.zip(pixels.chunks_exact(width)) {
            to[..width].copy_from_slice(from);
        }
        true
    }
    fn unmap(&mut self, number: Option<u32>) -> bool {
        match number {
            Some(number) => {
                self.lent.remove(&number);
            }
            None => self.lent.clear(),
        }
        true
    }
}

/// La carte : l'image du processeur, et l'heure où celle du moteur paraît.
struct Panel {
    size: Size,
    image: Vec<u32>,
    shown: Option<Instant>,
    /// Pixels du processeur montrés.
    drawn: u64,
}

impl Card for Panel {
    fn hello(&mut self) -> Result<Offer, Fault> {
        Ok(Offer {
            size: self.size,
            caps: CAP_SCANOUT | CAP_CURSOR,
            generation: 1,
        })
    }
    fn acquire(&mut self) -> Result<Offer, Fault> {
        self.hello()
    }
    fn release(&mut self) {}
    fn write(&mut self, x: u32, y: u32, pixels: &[u32]) {
        let at = y as usize * self.size.width as usize + x as usize;
        self.image[at..at + pixels.len()].copy_from_slice(pixels);
    }
    fn present(&mut self, rects: &[Rect]) -> Result<(), Fault> {
        self.drawn += rects.iter().map(Rect::area).sum::<u64>();
        Ok(())
    }
    fn show_blob(&mut self, _: u32, rects: &[Rect]) -> Result<(), BlobFault> {
        // Le battement ne montre qu'un pixel.
        if rects.iter().all(|r| r.area() != 1) {
            self.shown = Some(Instant::now());
        }
        Ok(())
    }
    fn cursor_shape(&mut self, _: &[u32], _: Point) -> Result<(), Fault> {
        Ok(())
    }
    fn cursor_move(&mut self, _: Point) -> Result<(), Fault> {
        Ok(())
    }
    fn cursor_hide(&mut self) -> Result<(), Fault> {
        Ok(())
    }
}

struct Machine {
    start: Instant,
    events: Vec<DeviceEvent>,
    firmware: Surface,
    card: Panel,
    engine: Still,
    asked: Option<Instant>,
    took: Vec<Duration>,
    calls: u32,
    turn: i32,
    news: Vec<EngineNews>,
}

impl Platform for Machine {
    fn next_event(&mut self) -> Option<DeviceEvent> {
        (!self.events.is_empty()).then(|| self.events.remove(0))
    }
    fn screen(&mut self) -> &mut dyn Screen {
        &mut self.firmware
    }
    fn time(&mut self) -> Time {
        let now = u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX);
        Time { now, day: None }
    }
    fn wait(&mut self, deadline: Option<u64>) -> bool {
        if self.start.elapsed() < WARM {
            // Le remplissage, puis le partage, qui attend le repos.
            std::thread::sleep(Duration::from_millis(1));
            return true;
        }
        if let (Some(asked), Some(shown)) = (self.asked, self.card.shown) {
            self.took.push(shown.duration_since(asked));
            self.asked = None;
        }
        if self.asked.is_none() {
            if self.took.len() == IMAGES {
                return false;
            }
            if self.took.is_empty() {
                (self.calls, self.card.drawn) = (self.engine.calls, 0);
            }
            // Aller et retour dans l'historique.
            let dy = if self.turn / 30 % 2 == 0 { -1 } else { 1 };
            self.turn += 1;
            self.events.push(DeviceEvent::Wheel { dx: 0, dy });
            self.card.shown = None;
            self.asked = Some(Instant::now());
            return true;
        }
        assert!(
            self.asked
                .is_none_or(|at| at.elapsed() < Duration::from_secs(3)),
            "aucune image : tour {}, {} appels, {:?}, {} px",
            self.turn,
            self.engine.calls,
            self.news,
            self.card.drawn
        );
        let now = self.time().now;
        if let Some(left) = deadline.and_then(|at| at.checked_sub(now)) {
            std::thread::sleep(Duration::from_millis(left));
        }
        true
    }
    fn request(&mut self, _: Request) {}
    fn engine_news(&mut self, news: EngineNews) {
        self.news.push(news);
    }
    fn card(&mut self) -> Option<&mut dyn Card> {
        Some(&mut self.card)
    }
    fn engine(&mut self) -> Option<&mut dyn Engine> {
        Some(&mut self.engine)
    }
}

fn desk(screen: Size) -> Session<'static, 'static> {
    let store = Store::new(&[&DESKTOP_SCHEMA]).expect("schéma");
    let service = Rc::new(RefCell::new(Service::new(store, None)));
    let mut client = Client::new(Local::new(service, DESKTOP_SCHEMA.owner));
    let on = Value::Bool(true);
    client.set(ACCELERATION, &on).expect("réglage");
    let settings: Rc<RefCell<dyn Settings>> = Rc::new(RefCell::new(client));
    let text: String = (0..900)
        .map(|n| {
            format!(
                "\x1b[3{}mjournal\x1b[0m {n:05} : une ligne de texte ordinaire\r\n",
                n % 7 + 1
            )
        })
        .collect();
    let services = Services {
        settings: Some(settings),
        terminal: Some(Box::new(move || {
            Some(Box::new(Journal(text.clone().into_bytes())) as Box<dyn TermSession>)
        })),
        ..Services::default()
    };
    let setup = Setup {
        screen,
        look: Look {
            scheme: Scheme::DEFAULT,
            theme: Theme::Dark,
            dir: Dir::Ltr,
            scale: None,
        },
        layout: Layout::Fr,
        autostart: &[TERMINAL],
    };
    let mut s = jaspe_bureau::session_with(setup, services).expect("session du bureau");
    let stack = s.desktop().seat().stack();
    let id = stack.focused().expect("terminal");
    let at = stack
        .button_rect(id, FrameButton::Maximize)
        .expect("bouton");
    let from = s.pointer();
    let (dx, dy) = (at.x0() + 16 - from.x, at.y0() + 14 - from.y);
    let button = Button::Primary;
    for event in [
        DeviceEvent::Motion { dx, dy },
        DeviceEvent::Button {
            button,
            pressed: true,
        },
        DeviceEvent::Button {
            button,
            pressed: false,
        },
        DeviceEvent::Motion { dx: -300, dy: 200 },
    ] {
        s.feed(event).expect("événement");
    }
    s
}

fn main() {
    for screen in SCREENS {
        println!("{} × {}", screen.width, screen.height);
        for (shares, name) in [(false, "copiée"), (true, "peinte en place")] {
            let blank =
                || Surface::new(screen.width, screen.height, Color::rgb(0, 0, 0)).expect("écran");
            let mut desk = desk(screen);
            let mut machine = Machine {
                start: Instant::now(),
                events: Vec::new(),
                firmware: blank(),
                card: Panel {
                    size: screen,
                    image: blank().data().to_vec(),
                    shown: None,
                    drawn: 0,
                },
                engine: Still {
                    shares,
                    transfer: vec![0; ROOM],
                    surfaces: BTreeMap::new(),
                    lent: BTreeMap::new(),
                    outcome: [0; 4],
                    generation: 0,
                    calls: 0,
                },
                asked: None,
                took: Vec::new(),
                calls: 0,
                turn: 0,
                news: Vec::new(),
            };
            let ended = desk.run(&mut machine);
            ended.expect("bureau");
            let mut took = core::mem::take(&mut machine.took);
            took.sort_unstable();
            println!(
                "  {name:<16} {:>8.2} ms  {:>8.2} ms  {:>3} appels  {:>9} px présentés par le processeur",
                took[IMAGES / 2].as_secs_f64() * 1e3,
                took[IMAGES * 9 / 10].as_secs_f64() * 1e3,
                (machine.engine.calls - machine.calls) as usize / IMAGES,
                machine.card.drawn / IMAGES as u64,
            );
        }
    }
}
