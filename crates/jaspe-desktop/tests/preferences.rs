//! Les préférences du bureau : le [`Shell`] dit ce que les réglages ont
//! changé, la session l'applique tout de suite, sans redémarrage.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Env, SCREEN, look, stones};
use jaspe_desktop::{
    Client, ClientEvent, DesktopTexts, DeviceEvent, Launched, Layout, Look, Mode, Preference,
    Scale, Session, Setup, Shell, Time,
};
use jaspe_geom::{Rect, Size};
use jaspe_raster::Surface;
use jaspe_theme::{Scheme, Theme};
use jaspe_ui::Dir;

type Queue = Rc<RefCell<Vec<Preference>>>;
type Seen = Rc<RefCell<Vec<(ClientEvent, Look)>>>;

/// Application témoin : note chaque événement et l'apparence qu'il porte.
struct Witness(Seen);

impl Client for Witness {
    fn exposure(&self) -> jaspe_desktop::Exposure {
        jaspe_desktop::Exposure::Shareable
    }
    fn event(&mut self, event: ClientEvent, buffer: &mut Surface, look: Look) -> Rect {
        self.0.borrow_mut().push((event, look));
        buffer.bounds()
    }
}

/// Shell dont les préférences viennent d'une file que l'essai remplit.
struct Prefs {
    queue: Queue,
    seen: Seen,
}

impl Shell for Prefs {
    fn launch(&mut self, _app: usize) -> Option<Launched> {
        Some(Launched {
            app: String::from("Témoin"),
            title: String::new(),
            icon: None,
            size: Size::new(300, 200),
            min: Size::new(120, 80),
            client: Box::new(Witness(Rc::clone(&self.seen))),
        })
    }

    fn preferences(&mut self, out: &mut Vec<Preference>) {
        out.append(&mut self.queue.borrow_mut());
    }
}

fn session<'e>(
    env: &'e Env,
    queue: &Queue,
    seen: &Seen,
    autostart: &'static [usize],
) -> Session<'e, 'static> {
    Session::new(
        env.fonts(),
        env.atlas.clone(),
        Setup {
            screen: SCREEN,
            look: look(Theme::Dark, Dir::Ltr),
            layout: Layout::Us,
            autostart,
        },
        Box::new(stones()),
        Box::new(Prefs {
            queue: Rc::clone(queue),
            seen: Rc::clone(seen),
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

/// Ce que le Shell dit avant le démarrage s'applique avant la première
/// fenêtre : elle naît déjà sous la bonne apparence.
#[test]
#[cfg_attr(
    miri,
    ignore = "session complète sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, prefs.rs de jaspe-bureau parcourt le suivi des réglages"
)]
fn preferences_known_at_startup_apply_before_the_first_window() {
    let env = Env::new();
    let (queue, seen) = (Queue::default(), Seen::default());
    queue.borrow_mut().extend([
        Preference::Theme(Theme::Light),
        Preference::Scheme(Scheme::Quartz),
    ]);
    let s = session(&env, &queue, &seen, &[0]);
    let look = s.desktop().look();
    assert_eq!((look.theme, look.scheme), (Theme::Light, Scheme::Quartz));
    let first = seen.borrow()[0];
    assert!(matches!(first.0, ClientEvent::Resized(_)));
    assert_eq!(first.1.theme, Theme::Light);
}

/// Un thème changé en cours de route : le bureau le prend au tour
/// suivant, et chaque fenêtre redessine tout sous la nouvelle palette.
#[test]
#[cfg_attr(
    miri,
    ignore = "session complète sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, prefs.rs de jaspe-bureau parcourt le suivi des réglages"
)]
fn a_changed_theme_is_applied_at_once_and_every_window_redraws() {
    let env = Env::new();
    let (queue, seen) = (Queue::default(), Seen::default());
    let mut s = session(&env, &queue, &seen, &[0]);
    let w = s.desktop().seat().stack().focused().unwrap();
    let size = s.desktop().seat().stack().client_rect(w).unwrap().size();
    seen.borrow_mut().clear();
    queue.borrow_mut().push(Preference::Theme(Theme::Light));
    s.poll().unwrap();
    assert_eq!(s.desktop().look().theme, Theme::Light);
    let seen = seen.borrow();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(seen[0].0, ClientEvent::Resized(size));
    assert_eq!(seen[0].1.theme, Theme::Light);
}

/// La même apparence redite ne fait rien redessiner.
#[test]
#[cfg_attr(
    miri,
    ignore = "session complète sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, prefs.rs de jaspe-bureau parcourt le suivi des réglages"
)]
fn the_same_look_said_again_redraws_nothing() {
    let env = Env::new();
    let (queue, seen) = (Queue::default(), Seen::default());
    let mut s = session(&env, &queue, &seen, &[0]);
    seen.borrow_mut().clear();
    queue.borrow_mut().push(Preference::Theme(Theme::Dark));
    s.poll().unwrap();
    assert!(seen.borrow().is_empty());
}

/// L'échelle choisie remplace celle que l'écran donnait.
#[test]
#[cfg_attr(
    miri,
    ignore = "recompose un bureau de 1280 × 720 deux fois ; sur l'hôte ; sous Miri, tests/echelle.rs parcourt le changement d'échelle"
)]
fn a_chosen_scale_replaces_the_one_from_the_screen() {
    let env = Env::new();
    let (queue, seen) = (Queue::default(), Seen::default());
    let mut s = session(&env, &queue, &seen, &[]);
    s.resize(Size::new(1920, 1080)).unwrap();
    assert_eq!(s.desktop().scale(), Scale::ONE);
    queue.borrow_mut().push(Preference::Scale(Scale::new(2)));
    s.poll().unwrap();
    assert_eq!(s.desktop().scale().factor(), 2);
    queue.borrow_mut().push(Preference::Scale(None));
    s.poll().unwrap();
    assert_eq!(s.desktop().scale(), Scale::ONE);
}

/// La disposition du clavier change ce qu'une touche écrit.
#[test]
#[cfg_attr(
    miri,
    ignore = "session complète sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, prefs.rs de jaspe-bureau parcourt le suivi des réglages"
)]
fn the_keyboard_layout_changes_what_a_key_writes() {
    let env = Env::new();
    let (queue, seen) = (Queue::default(), Seen::default());
    let mut s = session(&env, &queue, &seen, &[0]);
    seen.borrow_mut().clear();
    // Touche 0x14 : « q » en QWERTY, « a » en AZERTY.
    tap(&mut s, 0x14);
    queue.borrow_mut().push(Preference::Layout(Layout::Fr));
    s.poll().unwrap();
    tap(&mut s, 0x14);
    let typed: Vec<char> = seen
        .borrow()
        .iter()
        .filter_map(|e| match e.0 {
            ClientEvent::Input(jaspe_ui::Input::Text(c)) => Some(c),
            _ => None,
        })
        .collect();
    assert_eq!(typed, ['q', 'a']);
}

/// L'heure du panneau se masque et revient.
#[test]
#[cfg_attr(
    miri,
    ignore = "session complète sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, prefs.rs de jaspe-bureau parcourt le suivi des réglages"
)]
fn the_panel_clock_hides_and_comes_back() {
    let env = Env::new();
    let (queue, seen) = (Queue::default(), Seen::default());
    let mut s = session(&env, &queue, &seen, &[]);
    let noon = Time {
        now: 0,
        day: Some(12 * 3600 + 34 * 60),
    };
    s.tick(noon).unwrap();
    assert_eq!(s.clock(), Some((12, 34)));
    queue.borrow_mut().push(Preference::Clock(false));
    s.poll().unwrap();
    assert_eq!(s.clock(), None);
    s.tick(noon).unwrap();
    assert_eq!(s.clock(), None, "l'heure reste masquée");
    queue.borrow_mut().push(Preference::Clock(true));
    s.poll().unwrap();
    s.tick(noon).unwrap();
    assert_eq!(s.clock(), Some((12, 34)));
}

/// La touche Silex peut ne plus ouvrir le lanceur ; le bouton-logo, si.
#[test]
#[cfg_attr(
    miri,
    ignore = "session complète sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, prefs.rs de jaspe-bureau parcourt le suivi des réglages"
)]
fn the_silex_key_may_stop_opening_the_launcher() {
    let env = Env::new();
    let (queue, seen) = (Queue::default(), Seen::default());
    let mut s = session(&env, &queue, &seen, &[]);
    queue.borrow_mut().push(Preference::LauncherKey(false));
    s.poll().unwrap();
    tap(&mut s, 0xE3);
    assert_eq!(s.desktop().seat().mode(), Mode::Normal);
    queue.borrow_mut().push(Preference::LauncherKey(true));
    s.poll().unwrap();
    tap(&mut s, 0xE3);
    assert_eq!(s.desktop().seat().mode(), Mode::Launcher);
}

/// À toute résolution et à toute échelle demandée, le bureau garde au moins
/// son plus petit écran, aucune fenêtre n'en sort, et chaque application
/// connaît la taille de la sienne.
#[test]
#[cfg_attr(
    miri,
    ignore = "session complète sur des écrans jusqu'à 1920 × 1200 ; sur l'hôte ; sous Miri, no_window_leaves_a_smaller_area (tests/stack.rs) parcourt le calcul"
)]
fn no_window_leaves_the_screen_at_any_scale() {
    let env = Env::new();
    let small = [Size::new(800, 600), Size::new(1024, 768)];
    for screen in [small[0], small[1], Size::new(1920, 1200)] {
        let (queue, seen) = (Queue::default(), Seen::default());
        let mut s = session(&env, &queue, &seen, &[0, 0, 0]);
        s.resize(screen).unwrap();
        for wanted in [Some(1), Some(2), Some(3), None] {
            let scale = wanted.and_then(Scale::new);
            queue.borrow_mut().push(Preference::Scale(scale));
            s.poll().unwrap();
            let desktop = s.desktop();
            let units = desktop.screen();
            assert!(units.width >= 640 && units.height >= 400, "{units:?}");
            if small.contains(&screen) {
                assert_eq!(desktop.scale(), Scale::ONE, "ramenée à 100 %");
            }
            let stack = desktop.seat().stack();
            assert_eq!(stack.area().x1(), i32::try_from(units.width).unwrap());
            for id in stack.order() {
                assert!(stack.area().contains_rect(&stack.rect(*id).unwrap()));
            }
        }
    }
}

/// L'échelle demandée reste demandée : un écran trop petit la ramène, un
/// plus grand la rend. Une fenêtre que l'écran rétrécit l'apprend.
#[test]
#[cfg_attr(
    miri,
    ignore = "session complète sur des écrans jusqu'à 1920 × 1200 ; sur l'hôte ; sous Miri, no_window_leaves_a_smaller_area (tests/stack.rs) parcourt le calcul"
)]
fn a_scale_too_big_for_a_screen_comes_back_on_a_larger_one() {
    let env = Env::new();
    let (queue, seen) = (Queue::default(), Seen::default());
    let mut s = session(&env, &queue, &seen, &[0]);
    queue.borrow_mut().push(Preference::Scale(Scale::new(2)));
    s.poll().unwrap();
    assert_eq!(s.desktop().scale().factor(), 1, "1280 × 720 : 640 × 360");
    s.resize(Size::new(1920, 1200)).unwrap();
    assert_eq!(s.desktop().scale().factor(), 2);
    s.resize(Size::new(800, 600)).unwrap();
    assert_eq!(s.desktop().scale().factor(), 1);
    // À échelle égale, seul ce qui change de taille est redessiné.
    seen.borrow_mut().clear();
    s.resize(Size::new(1024, 768)).unwrap();
    assert!(seen.borrow().is_empty(), "elle y tenait déjà");
    s.resize(Size::new(300, 200)).unwrap();
    let w = s.desktop().seat().stack().order()[0];
    let size = s.desktop().seat().stack().client_rect(w).unwrap().size();
    assert_eq!(seen.borrow().last().unwrap().0, ClientEvent::Resized(size));
    assert!(size.width < 300);
}

/// Les réglages de la souris valent dès l'événement suivant.
#[test]
#[cfg_attr(
    miri,
    ignore = "session complète sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, tests/input.rs parcourt chaque réglage"
)]
fn the_mouse_settings_apply_to_the_next_event() {
    let env = Env::new();
    let (queue, seen) = (Queue::default(), Seen::default());
    let mut s = session(&env, &queue, &seen, &[]);
    let at = s.pointer();
    queue.borrow_mut().extend([
        Preference::PointerSpeed(200),
        Preference::PointerAcceleration(false),
        Preference::NaturalScroll(true),
        Preference::ScrollLines(1),
        Preference::LeftHanded(true),
    ]);
    s.poll().unwrap();
    s.feed(DeviceEvent::Motion { dx: 10, dy: -5 }).unwrap();
    assert_eq!((s.pointer().x, s.pointer().y), (at.x + 20, at.y - 10));
}
