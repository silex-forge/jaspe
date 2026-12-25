//! Le tas du bureau est borné : quand il ne reste plus de quoi tenir
//! l'image d'une fenêtre, elle ne s'ouvre pas, ou garde sa taille ; le
//! panneau le dit et la session continue. Rien ne l'arrête.
//!
//! À part de l'espace de travail : un allocateur demande `unsafe`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};

use jaspe_bureau::{
    DeviceEvent, FILES, Layout as Keyboard, Look, Platform, SETTINGS, Screen, Session, Setup,
    TERMINAL, Time,
};
use jaspe_desktop::{FrameButton, WindowId};
use jaspe_geom::Size;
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
    fn wait(&mut self, _deadline: Option<u64>) -> bool {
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

    // 3. L'échelle change et l'image à cette échelle ne tient plus : plus
    // petite, mais là.
    session.launch(SETTINGS).unwrap().unwrap();
    for usage in [HOME, DOWN, DOWN, ENTER] {
        tap(&mut bench, usage);
    }
    session.run(&mut bench).unwrap();
    leave(3 << 20);
    tap(&mut bench, DOWN);
    tap(&mut bench, DOWN);
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 2);
    assert_eq!(session.desktop().scale().factor(), 2, "200 %, à l'essai");
    assert!(session.short_of_memory());
    LIMIT.store(usize::MAX, Ordering::Relaxed);
}
