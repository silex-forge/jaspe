//! Le tas du bureau est borné : quand il ne reste plus de quoi tenir
//! l'image d'une fenêtre, elle ne s'ouvre pas, ou garde sa taille ; le
//! panneau le dit et la session continue. Rien ne l'arrête.
//!
//! À part de l'espace de travail : un allocateur demande `unsafe`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicUsize, Ordering};

use jaspe_bureau::{
    DeviceEvent, FILES, Layout as Keyboard, Look, Platform, SETTINGS, Screen, Session, Setup,
    TERMINAL, Time,
};
use jaspe_desktop::{
    Client, ClientEvent, ClientRequest, FrameButton, Launched, WindowId, WindowSpec,
};
use jaspe_geom::{Rect, Scale, Size};
use jaspe_raster::{Color, Surface};
use jaspe_ui::Button;

/// Octets vivants, et le plafond au-delà duquel rien n'est plus donné.
static LIVE: AtomicUsize = AtomicUsize::new(0);
static LIMIT: AtomicUsize = AtomicUsize::new(usize::MAX);
static REFUSED: AtomicUsize = AtomicUsize::new(0);

struct Bounded;

#[global_allocator]
static ALLOCATOR: Bounded = Bounded;

// SAFETY: délègue à `System`, ou refuse par un pointeur nul, ce que le
// contrat de `GlobalAlloc` permet ; `realloc` garde sa forme par défaut.
unsafe impl GlobalAlloc for Bounded {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        if live > LIMIT.load(Ordering::Relaxed) {
            LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
            REFUSED.fetch_add(1, Ordering::Relaxed);
            return std::ptr::null_mut();
        }
        // SAFETY: même contrat que l'appelant.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: `ptr` vient de `System` avec ce `layout`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

const SCREEN: Size = Size::new(1920, 1200);
/// L'image d'une fenêtre agrandie sur cet écran, à peu près.
const WHOLE: usize = 1920 * 1200 * 4;

struct Bench {
    events: VecDeque<DeviceEvent>,
    display: Surface,
    now: u64,
    deadline: Option<u64>,
}

impl Platform for Bench {
    fn next_event(&mut self) -> Option<DeviceEvent> {
        self.events.pop_front()
    }
    fn screen(&mut self) -> &mut dyn Screen {
        &mut self.display
    }
    fn time(&mut self) -> Time {
        Time {
            now: self.now,
            day: None,
        }
    }
    fn request(&mut self, _: jaspe_bureau::Request) {}
    fn wait(&mut self, deadline: Option<u64>) -> bool {
        self.deadline = deadline;
        false
    }
}

fn desk() -> (Session<'static, 'static>, Bench) {
    let setup = Setup {
        screen: SCREEN,
        look: Look::default(),
        layout: Keyboard::Fr,
        autostart: &[],
    };
    let bench = Bench {
        events: VecDeque::new(),
        display: Surface::new(SCREEN.width, SCREEN.height, Color::from_argb(0)).unwrap(),
        now: 1_000,
        deadline: None,
    };
    (jaspe_bureau::session(setup).unwrap(), bench)
}

/// Ce que le tas peut encore donner.
fn leave(bytes: usize) {
    LIMIT.store(LIVE.load(Ordering::Relaxed) + bytes, Ordering::Relaxed);
}

fn free() -> usize {
    LIMIT.load(Ordering::Relaxed) - LIVE.load(Ordering::Relaxed)
}

/// Début, bas, Entrée.
const HOME: u8 = 0x4A;
const DOWN: u8 = 0x51;
const ENTER: u8 = 0x28;

fn tap(bench: &mut Bench, usage: u8) {
    for pressed in [true, false] {
        bench.events.push_back(DeviceEvent::Key { usage, pressed });
    }
}

/// Un clic sur le bouton qui agrandit la fenêtre `id`.
fn maximize(session: &Session<'_, '_>, bench: &mut Bench, id: WindowId) {
    let stack = session.desktop().seat().stack();
    let button = stack.button_rect(id, FrameButton::Maximize).unwrap();
    let at = session.pointer();
    bench.events.push_back(DeviceEvent::Motion {
        dx: button.x0() + 8 - at.x,
        dy: button.y0() + 8 - at.y,
    });
    for pressed in [true, false] {
        bench.events.push_back(DeviceEvent::Button {
            button: Button::Primary,
            pressed,
        });
    }
}

/// Un seul essai : le plafond est global.
#[test]
fn a_full_heap_refuses_a_window_and_the_desktop_goes_on() {
    // 1. Trop de fenêtres pour le tas : la suivante est refusée et dite.
    let (mut session, mut bench) = desk();
    session.run(&mut bench).unwrap();
    leave(40 << 20);
    let mut opened = 0;
    while session.launch(FILES).unwrap().is_some() {
        opened += 1;
        session.run(&mut bench).unwrap();
        assert!(opened < 60, "le tas ne se remplit pas");
    }
    assert!(opened >= 1);
    assert_eq!(session.windows(), opened);
    session.run(&mut bench).unwrap();
    assert!(session.short_of_memory(), "le panneau le dit");
    let left = free();
    assert!(left >= jaspe_desktop::SPARE_BYTES, "{left} octets de reste");
    // Le bureau répond toujours ; le mot part de lui-même.
    bench.now += 11_000;
    session.run(&mut bench).unwrap();
    assert!(!session.short_of_memory());

    // 2. Agrandir sans avoir la place : la fenêtre garde sa taille.
    LIMIT.store(usize::MAX, Ordering::Relaxed);
    let (mut session, mut bench) = desk();
    let id = session.launch(TERMINAL).unwrap().unwrap();
    session.run(&mut bench).unwrap();
    let rect = |s: &Session<'_, '_>| s.desktop().seat().stack().rect(id).unwrap();
    let before = rect(&session);
    leave(WHOLE - (1 << 20));
    maximize(&session, &mut bench, id);
    session.run(&mut bench).unwrap();
    assert_eq!(rect(&session), before, "la taille d'avant");
    assert!(session.short_of_memory());
    assert!(REFUSED.load(Ordering::Relaxed) > 0);
    // Elle vit toujours : la mémoire revenue, elle s'agrandit.
    LIMIT.store(usize::MAX, Ordering::Relaxed);
    maximize(&session, &mut bench, id);
    session.run(&mut bench).unwrap();
    assert!(rect(&session).width() > before.width());

    // 3. L'échelle demandée ne laisserait pas de quoi vivre : l'ancienne
    // reste, et le panneau le dit.
    session.launch(SETTINGS).unwrap().unwrap();
    for usage in [HOME, DOWN, DOWN, ENTER] {
        tap(&mut bench, usage);
    }
    bench.now += 11_000;
    session.run(&mut bench).unwrap();
    assert!(!session.short_of_memory());
    let before = rect(&session);
    leave(3 << 20);
    tap(&mut bench, DOWN);
    tap(&mut bench, DOWN);
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 2);
    assert_eq!(session.desktop().scale().factor(), 1);
    assert_eq!(rect(&session), before);
    assert!(session.short_of_memory());
    // Rien n'est à l'essai : Entrée, qui garderait l'échelle, n'enregistre
    // rien, et un écran de plus tard ne la prend pas.
    tap(&mut bench, ENTER);
    session.run(&mut bench).unwrap();
    LIMIT.store(usize::MAX, Ordering::Relaxed);
    bench.now += 11_000;
    session.run(&mut bench).unwrap();
    session.resize(SCREEN).unwrap();
    assert_eq!(session.desktop().scale().factor(), 1, "pas enregistrée");

    a_larger_scale_keeps_every_window_usable();
    a_window_and_its_image_have_one_size();
    a_refusal_shows_in_the_same_turn();
}

/// Empreinte de l'écran : une copie ne tiendrait pas dans le tas.
fn pixels(bench: &Bench) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    bench.display.data().hash(&mut hasher);
    hasher.finish()
}

/// La zone cliente de `id`, qui doit être celle de son image.
fn client(session: &mut Session<'_, '_>, id: WindowId) -> Size {
    let image = session.desktop_mut().buffer(id).unwrap().logical_size();
    let stack = session.desktop().seat().stack();
    assert_eq!(stack.client_rect(id).unwrap().size(), image);
    image
}

/// À toute place, l'échelle est refusée, ou chaque fenêtre garde au moins sa
/// taille minimale et un dialogue du système la sienne.
fn a_larger_scale_keeps_every_window_usable() {
    let (small, dialog) = (Size::new(300, 200), Size::new(460, 336));
    let (mut refused, mut shrunk, mut whole) = (0, 0, 0);
    for room in (1..40).map(|i| i << 20) {
        let (mut session, _bench) = desk();
        let spec = |size, min| WindowSpec {
            app: "Essai",
            title: "",
            icon: None,
            size,
            min,
        };
        let desktop = session.desktop_mut();
        let large = Size::new(900, 540);
        let ids = [
            desktop.open_window(&spec(large, small)).unwrap(),
            desktop.open_window(&spec(large, small)).unwrap(),
            desktop.open_system_window(&spec(dialog, dialog)).unwrap(),
        ];
        leave(room);
        let look = Look {
            scale: Scale::new(2),
            ..desktop.look()
        };
        desktop.set_look(look).unwrap();
        let sizes = ids.map(|id| client(&mut session, id));
        // Relire ne change plus rien.
        assert_eq!(sizes, ids.map(|id| client(&mut session, id)));
        let factor = session.desktop().scale().factor();
        LIMIT.store(usize::MAX, Ordering::Relaxed);
        assert_eq!(sizes[2], dialog, "{room}");
        for s in &sizes[..2] {
            assert!(
                s.width >= small.width && s.height >= small.height,
                "{room} : {s:?}"
            );
        }
        match (factor, sizes[0].width.min(sizes[1].width) < 890) {
            (1, _) => refused += 1,
            (_, true) => shrunk += 1,
            _ => whole += 1,
        }
    }
    println!("échelle : {refused} refusées, {shrunk} rétrécies, {whole} entières");
    assert!(refused > 0 && shrunk > 0 && whole > 0);
}

/// Tas presque plein, même échelle, fenêtre agrandie : plus large et moins
/// haute, elle ne garde pas une image plus haute que son cadre.
fn a_window_and_its_image_have_one_size() {
    let (mut session, mut bench) = desk();
    let id = session.launch(FILES).unwrap().unwrap();
    session.run(&mut bench).unwrap();
    session.desktop_mut().resize(Size::new(800, 1000)).unwrap();
    maximize(&session, &mut bench, id);
    while let Some(event) = bench.events.pop_front() {
        session.feed(event).unwrap();
    }
    let tall = client(&mut session, id);
    assert!(tall.width > 700 && tall.height > 900, "agrandie : {tall:?}");
    leave(1 << 20);
    session.desktop_mut().resize(Size::new(1100, 700)).unwrap();
    let kept = client(&mut session, id);
    assert!(kept.width <= tall.width && kept.height < 700, "{kept:?}");
    LIMIT.store(usize::MAX, Ordering::Relaxed);
}

/// Une application qui en demande une autre pendant que le bureau relève
/// les fenêtres, après le tour qui lit l'heure.
struct Asks(bool);

impl Client for Asks {
    fn exposure(&self) -> jaspe_desktop::Exposure {
        jaspe_desktop::Exposure::Shareable
    }
    fn event(&mut self, _: ClientEvent, _: &mut Surface, _: Look) -> Rect {
        Rect::EMPTY
    }
    fn poll(&mut self, _: &mut Surface, _: Look) -> Rect {
        self.0 = true;
        Rect::EMPTY
    }
    fn request(&mut self) -> Option<ClientRequest> {
        core::mem::take(&mut self.0).then_some(ClientRequest::Launch(FILES))
    }
}

/// Le refus se voit dans l'image du tour même, et l'attente qui suit finit
/// quand le mot doit partir : rien d'autre ne réveille ce bureau.
fn a_refusal_shows_in_the_same_turn() {
    let (mut session, mut bench) = desk();
    let asks = Launched {
        app: "Essai".into(),
        title: String::new(),
        icon: None,
        size: Size::new(300, 200),
        min: Size::new(120, 80),
        client: Box::new(Asks(false)),
    };
    session.open(asks).unwrap();
    leave(4 << 20);
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 1, "refusée");
    assert!(session.short_of_memory());
    assert_eq!(bench.deadline, Some(bench.now + 10_000));
    let shown = pixels(&bench);
    session.desktop_mut().damage_all();
    session.desktop_mut().render(&mut bench.display).unwrap();
    assert!(shown == pixels(&bench), "le mot était déjà à l'écran");
    LIMIT.store(usize::MAX, Ordering::Relaxed);
}
