//! Le bureau entier, des événements bruts des pilotes à l'écran.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod common;

use common::{Bench, SCREEN, pnm, setup};
use jaspe_bureau::{Platform, Screen};
use jaspe_geom::Point;
use jaspe_testkit::assert_digest;
use jaspe_theme::Theme;

/// Lancer deux applications au clavier, ranger une fenêtre à la souris,
/// écrire deux notes : l'écran des pilotes montre le bureau complet.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1280 × 720, polices et atlas entiers ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (jaspe-desktop) parcourt la même composition et tests/input.rs la même traduction"
)]
fn the_whole_desktop_runs_from_raw_events_to_the_screen() {
    for (theme, suffix) in [(Theme::Light, "clair"), (Theme::Dark, "sombre")] {
        let mut bench = Bench::new();
        bench.scene();
        let mut session = jaspe_bureau::session(setup(theme)).unwrap();
        session.run(&mut bench).unwrap();
        assert_eq!(bench.waits, 1);
        assert!(bench.events.is_empty());
        assert_eq!(session.windows(), 2);
        assert_eq!(session.pointer(), Point::new(700, 260));
        assert_eq!(bench.screen().size(), SCREEN);
        // Rien de la couleur d'attente de l'écran ne reste.
        assert!(bench.display.data().iter().all(|p| *p != 0xFF00_FF00));
        assert_digest(&format!("bureau_complet_{suffix}"), &pnm(&bench.display));
        // L'écran suivi est l'image d'une recomposition entière.
        let mut whole = Bench::new();
        session.desktop_mut().damage_all();
        session.render(whole.screen()).unwrap();
        assert!(whole.display.data() == bench.display.data());
    }
}

/// `run` assemble tout seul la session et rend la main quand les pilotes
/// s'arrêtent.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (jaspe-desktop) parcourt la même composition"
)]
fn run_returns_when_the_drivers_stop() {
    let mut bench = Bench::new();
    bench.tap(0xE3);
    jaspe_bureau::run(&mut bench, setup(Theme::Light)).unwrap();
    assert_eq!(bench.waits, 1);
    assert!(bench.display.data().iter().all(|p| *p != 0xFF00_FF00));
}

/// Écran écrit comme un pilote de tampon de balayage l'écrira : il ne
/// connaît que l'interface publique (`pixel_row`), des rangées plus larges
/// que l'image, et ne touche que la zone présentée.
struct Scanout {
    size: jaspe_geom::Size,
    stride: usize,
    memory: Vec<u32>,
    presented: u64,
}

impl Screen for Scanout {
    fn size(&self) -> jaspe_geom::Size {
        self.size
    }
    fn present(&mut self, frame: &jaspe_raster::Pixels<'_>, rects: &[jaspe_geom::Rect]) {
        assert_eq!(
            (frame.width(), frame.height()),
            (self.size.width, self.size.height)
        );
        assert!(!rects.is_empty());
        for rect in rects {
            assert!(!rect.is_empty() && frame.bounds().contains_rect(rect));
            for y in rect.y0()..rect.y1() {
                let row = frame.pixel_row(y as u32).unwrap();
                let (x0, x1) = (rect.x0() as usize, rect.x1() as usize);
                let at = y as usize * self.stride;
                self.memory[at + x0..at + x1].copy_from_slice(&row[x0..x1]);
            }
            self.presented += rect.area();
        }
    }
}

struct Wired {
    bench: Bench,
    scanout: Scanout,
}

impl Platform for Wired {
    fn next_event(&mut self) -> Option<jaspe_bureau::DeviceEvent> {
        self.bench.next_event()
    }
    fn screen(&mut self) -> &mut dyn Screen {
        &mut self.scanout
    }
    fn time(&mut self) -> jaspe_bureau::Time {
        jaspe_bureau::Time::default()
    }
    fn request(&mut self, _request: jaspe_bureau::Request) {}
    fn wait(&mut self, _deadline: Option<u64>) -> bool {
        false
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, pixels_can_be_read_row_by_row (jaspe-raster) lit les mêmes rangées"
)]
fn a_scanout_driver_needs_only_the_public_interface() {
    const STRIDE: usize = 1344;
    let mut reference = Bench::new();
    reference.scene();
    let mut session = jaspe_bureau::session(setup(Theme::Light)).unwrap();
    session.run(&mut reference).unwrap();

    let mut bench = Bench::new();
    bench.scene();
    let mut wired = Wired {
        bench,
        scanout: Scanout {
            size: SCREEN,
            stride: STRIDE,
            memory: vec![0xDEAD_BEEF; STRIDE * SCREEN.height as usize],
            presented: 0,
        },
    };
    jaspe_bureau::run(&mut wired, setup(Theme::Light)).unwrap();
    assert_eq!(
        wired.scanout.presented,
        u64::from(SCREEN.width) * u64::from(SCREEN.height)
    );
    for y in 0..SCREEN.height as usize {
        let row = &wired.scanout.memory[y * STRIDE..(y + 1) * STRIDE];
        let (image, margin) = row.split_at(SCREEN.width as usize);
        let want = &reference.display.data()[y * SCREEN.width as usize..][..SCREEN.width as usize];
        assert!(image == want, "rangée {y}");
        assert!(margin.iter().all(|p| *p == 0xDEAD_BEEF), "marge {y}");
    }
}

/// J-3 : « À propos » ouvert dès la première image, sans passer par le
/// lanceur ; « Notes » lancé ensuite de l'extérieur.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (jaspe-desktop) parcourt la même composition"
)]
fn the_desktop_starts_with_applications_open() {
    let mut start = setup(Theme::Light);
    start.autostart = &[jaspe_bureau::ABOUT];
    let mut session = jaspe_bureau::session(start).unwrap();
    assert_eq!(session.windows(), 1);
    assert!(session.launch(jaspe_bureau::NOTES).unwrap().is_some());
    assert_eq!(session.windows(), 2);
    assert_eq!(session.launch(99).unwrap(), None);
    // Le même bureau que par le lanceur, au clavier.
    let mut typed = Bench::new();
    typed.tap(0xE3);
    typed.type_text("pro");
    typed.tap(0x28);
    typed.tap(0xE3);
    typed.type_text("notes");
    typed.tap(0x28);
    let mut by_hand = jaspe_bureau::session(setup(Theme::Light)).unwrap();
    by_hand.run(&mut typed).unwrap();
    let mut direct = Bench::new();
    session.run(&mut direct).unwrap();
    assert!(direct.display.data() == typed.display.data());
}

/// Vu sur un portable : « À propos », ouverte au démarrage puis relancée
/// du lanceur, s'ouvrait deux fois. Elle se déclare à instance unique : la
/// relancer ramène sa fenêtre devant. « Notes » ouvre une fenêtre par
/// lancement.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet, polices et atlas entiers ; sur l'hôte ; sous Miri, tests/stack.rs de jaspe-desktop couvre la fenêtre ramenée devant"
)]
fn about_opens_once_and_notes_as_often_as_asked() {
    let launch = |bench: &mut Bench, name: &str| {
        bench.tap(0xE3);
        bench.type_text(name);
        bench.tap(0x28);
    };
    let mut setup = setup(Theme::Dark);
    setup.autostart = &[jaspe_bureau::ABOUT, jaspe_bureau::NOTES];
    let mut session = jaspe_bureau::session(setup).unwrap();
    let about = session.desktop().seat().stack().order()[0];
    assert_eq!(session.windows(), 2);
    let mut bench = Bench::new();
    launch(&mut bench, "pro");
    session.run(&mut bench).unwrap();
    assert_eq!(
        session.windows(),
        2,
        "« À propos » ne s'ouvre pas deux fois"
    );
    let stack = session.desktop().seat().stack();
    assert_eq!(stack.order().last(), Some(&about), "elle revient devant");
    assert_eq!(stack.focused(), Some(about));
    launch(&mut bench, "notes");
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 3, "« Notes » s'ouvre de nouveau");
    assert_eq!(session.launch(jaspe_bureau::ABOUT).unwrap(), Some(about));
    assert_eq!(session.windows(), 3);
}
