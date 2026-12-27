//! Le partage avec la carte graphique, devant chaque surface protégée du
//! bureau complet : phrase, clé de secours, protection, sécurité, arrêt. Le
//! moteur sait partager et le réglage est mis : rien ne lui est pourtant
//! demandé, pas même pour la fenêtre ordinaire d'à côté.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Bench, setup_for};
use jaspe_bureau::fake::{MemoryFiles, MemoryKeys, SAMPLE_RECOVERY};
use jaspe_bureau::{Services, Session};
use jaspe_desktop::{DeviceEvent, EngineNews, Platform, Request, Screen, Time};
use jaspe_geom::Size;
use jaspe_gpu::Card;
use jaspe_gpu::engine::{Engine, OP_SHARE, OP_SURFACE};
use jaspe_gpu::fake::FakeCard;
use jaspe_gpu::fake_engine::FakeEngine;
use jaspe_reglages::silex::{ACCELERATION, DESKTOP_SCHEMA};
use jaspe_reglages::{Client, Local, Service, Settings, Store, Value};
use jaspe_reseau::fake::SimNetwork;
use jaspe_theme::Theme;

const TAB: u8 = 0x2B;
const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const SPACE: u8 = 0x2C;
const PHRASE: &str = "pierre à feu";
const SCREEN: Size = Size::new(1360, 768);
/// Rang du dialogue « Sécurité », interne au bureau.
const SECURITY: usize = jaspe_bureau::UNLOCK + 2;

type Desk = Session<'static, 'static>;

type Act = fn(&mut Bench);

/// Les pilotes d'essai, une carte et un moteur qui sait partager.
struct Accelerated<'b> {
    bench: &'b mut Bench,
    card: FakeCard,
    engine: FakeEngine,
    turns: u32,
    news: Vec<EngineNews>,
    /// À ce tour, ces événements.
    at: Option<(usize, Act)>,
    /// À la fin de chaque tour : surfaces partagées, projections, et si le
    /// moteur a l'écran.
    seen: Vec<(usize, usize, bool)>,
}

impl<'b> Accelerated<'b> {
    fn new(bench: &'b mut Bench) -> Self {
        let mut engine = FakeEngine::new(256 * 1024);
        engine.sharing();
        Self {
            bench,
            card: FakeCard::new(Some(SCREEN)).with_engine(engine.offers()),
            engine,
            turns: 40,
            news: Vec::new(),
            at: None,
            seen: Vec::new(),
        }
    }
}

impl Platform for Accelerated<'_> {
    fn next_event(&mut self) -> Option<DeviceEvent> {
        self.bench.next_event()
    }
    fn screen(&mut self) -> &mut dyn Screen {
        self.bench.screen()
    }
    fn time(&mut self) -> Time {
        self.bench.time()
    }
    fn request(&mut self, request: Request) {
        self.bench.request(request);
    }
    fn wait(&mut self, _: Option<u64>) -> bool {
        self.bench.time.now += 50;
        self.engine.offers().borrow_mut().now = self.bench.time.now;
        self.card.follow_engine();
        let (shared, _) = self.engine.shared();
        let seen = (shared, self.engine.mapped(), self.card.shows_engine());
        self.seen.push(seen);
        if let Some((_, act)) = self.at.filter(|(turn, _)| *turn == self.seen.len()) {
            act(self.bench);
        }
        self.turns -= 1;
        self.turns > 0
    }
    fn card(&mut self) -> Option<&mut dyn Card> {
        Some(&mut self.card)
    }
    fn engine(&mut self) -> Option<&mut dyn Engine> {
        Some(&mut self.engine)
    }
    fn engine_news(&mut self, news: EngineNews) {
        self.news.push(news);
    }
}

/// Un bureau qui a choisi le dessin par la carte, et Notes ouverte.
fn desk(keys: MemoryKeys) -> (Desk, Bench) {
    desk_with(keys, &[jaspe_bureau::NOTES])
}

fn desk_with(keys: MemoryKeys, apps: &'static [usize]) -> (Desk, Bench) {
    let store = Store::new(&[&DESKTOP_SCHEMA]).unwrap();
    let service = Rc::new(RefCell::new(Service::new(store, None)));
    let mut client = Client::new(Local::new(service, DESKTOP_SCHEMA.owner));
    client.set(ACCELERATION, &Value::Bool(true)).unwrap();
    let settings: Rc<RefCell<dyn Settings>> = Rc::new(RefCell::new(client));
    let mut setup = setup_for(SCREEN, Theme::Dark);
    setup.autostart = apps;
    let services = Services {
        keys: Some(Rc::new(RefCell::new(keys))),
        settings: Some(settings),
        files: Some(Rc::new(RefCell::new(MemoryFiles::sample()))),
        network: Some(Rc::new(RefCell::new(SimNetwork::new()))),
        ..Services::default()
    };
    let session = jaspe_bureau::session_with(setup, services).unwrap();
    (session, Bench::sized(SCREEN))
}

fn turns(s: &mut Desk, bench: &mut Bench) {
    for _ in 0..4 {
        bench.time.now += 300;
        s.run(bench).unwrap();
    }
}

fn tabs(bench: &mut Bench, count: usize) {
    for _ in 0..count {
        bench.tap(TAB);
    }
}

/// Une première protection, jusqu'à la clé à noter.
fn protect(s: &mut Desk, bench: &mut Bench) {
    bench.type_text(PHRASE);
    bench.tap(ENTER);
    bench.type_text(PHRASE);
    tabs(bench, 1);
    bench.tap(SPACE);
    tabs(bench, 1);
    bench.tap(ENTER);
    turns(s, bench);
}

type Case = (&'static str, fn() -> MemoryKeys, fn(&mut Desk, &mut Bench));

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur 1360 × 768 ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt le refus de partager une surface protégée"
)]
fn no_protected_surface_is_ever_shared() {
    let locked = || MemoryKeys::locked(PHRASE, SAMPLE_RECOVERY);
    let opened = || MemoryKeys::unlocked(PHRASE, SAMPLE_RECOVERY);
    let cases: [Case; 8] = [
        ("la phrase", locked, |_, _| ()),
        ("la phrase tapée, montrée", locked, |_, b| {
            b.type_text(PHRASE);
            tabs(b, 1);
            b.tap(SPACE);
        }),
        ("la clé de secours demandée", locked, |s, b| {
            tabs(b, 4);
            b.tap(ENTER);
            turns(s, b);
        }),
        ("remis à plus tard, volume fermé", locked, |_, b| {
            b.tap(ESCAPE);
        }),
        ("la première protection", MemoryKeys::clear, |_, _| ()),
        ("la clé à noter", MemoryKeys::clear, protect),
        ("la phrase à changer", opened, |s, _| {
            s.launch(SECURITY).unwrap().unwrap();
        }),
        ("l'arrêt demandé", opened, |_, b| {
            b.chord(&[0xE3, 0xE1], 0x04)
        }),
    ];
    for (what, keys, reach) in cases {
        let (mut s, mut bench) = desk(keys());
        turns(&mut s, &mut bench);
        reach(&mut s, &mut bench);
        turns(&mut s, &mut bench);
        let shut = what.contains("volume fermé");
        assert_eq!(s.windows() > 1, !shut, "{what} : fenêtres");
        let mut on = Accelerated::new(&mut bench);
        s.run(&mut on).unwrap();
        let engine = &on.engine;
        assert_eq!(engine.asked(OP_SHARE), 0, "{what}");
        assert_eq!(engine.asked(OP_SURFACE), 0, "{what} : rien n'est confié");
        assert_eq!((engine.mapped(), engine.shared()), (0, (0, 0)), "{what}");
    }
}

/// Une fenêtre est partagée ; puis quelque chose de protégé paraît, **la même
/// boucle, la même plateforme, le même moteur** : une surface du système, ou
/// cette fenêtre elle-même, quand « Réglages » demande la phrase du Wi-Fi. Dès
/// ce tour, plus de projection et l'écran au processeur ; au suivant, tout est
/// oublié. Rien n'est repartagé tant que cela dure.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur 1360 × 768 ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt le refus de partager une surface protégée"
)]
fn what_becomes_protected_takes_back_what_was_shared() {
    let cases: [(&str, &[usize], Act); 3] = [
        ("l'arrêt demandé", &[jaspe_bureau::NOTES], |b| {
            b.chord(&[0xE3, 0xE1], 0x04)
        }),
        ("le verrouillage", &[jaspe_bureau::NOTES], |b| {
            b.chord(&[0xE3], 0x0F)
        }),
        ("la phrase du Wi-Fi", &[jaspe_bureau::SETTINGS], |b| {
            b.tap(ENTER)
        }),
    ];
    for (what, apps, protect) in cases {
        let keys = MemoryKeys::unlocked(PHRASE, SAMPLE_RECOVERY);
        let (mut s, mut bench) = desk_with(keys, apps);
        turns(&mut s, &mut bench);
        if apps == [jaspe_bureau::SETTINGS] {
            // Réseau, puis la liste ; Entrée y demandera la phrase.
            for key in [0x4A, 0x51, ENTER] {
                bench.tap(key);
            }
            turns(&mut s, &mut bench);
        }
        let mut on = Accelerated::new(&mut bench);
        on.turns = 80;
        on.at = Some((40, protect));
        s.run(&mut on).unwrap();
        let shared: Vec<usize> = on.seen.iter().map(|seen| seen.0).collect();
        assert!(shared[30..40].iter().all(|n| *n > 0), "{what} : {shared:?}");
        let (_, mapped, by_engine) = on.seen[40];
        assert_eq!((mapped, by_engine), (0, false), "{what} : dès ce tour");
        assert!(
            on.seen[41..].iter().all(|seen| *seen == (0, 0, false)),
            "{what} : {:?}",
            on.seen
        );
        assert_eq!(on.news, [], "{what}");
    }
}
