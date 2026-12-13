//! Le bureau et ses deux applications sur des écrans de toutes tailles, du
//! plus petit mode rencontré sur une machine d'essai (800 × 600) à
//! 1920 × 1080.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod common;

use common::{Bench, View, dense_setup, pnm, small_setup};
use jaspe_geom::Size;
use jaspe_testkit::assert_digest;
use jaspe_theme::Theme;

const SCREENS: [Size; 3] = [
    Size::new(800, 600),
    Size::new(1024, 768),
    Size::new(1920, 1080),
];

/// Les vues gardées en images de référence.
const VIEWS: [View; 3] = [View::Desktop, View::Launcher, View::About];

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur des écrans jusqu'à 1920 × 1080, polices et atlas entiers ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (jaspe-desktop) parcourt la même composition"
)]
fn the_desktop_fits_every_screen() {
    for screen in SCREENS {
        for (theme, suffix) in [(Theme::Light, "clair"), (Theme::Dark, "sombre")] {
            for view in VIEWS {
                let name = View::ALL.iter().find(|v| v.0 == view).unwrap().1;
                let mut bench = Bench::sized(screen);
                bench.small_scene(view);
                let mut session = jaspe_bureau::session(small_setup(screen, theme)).unwrap();
                session.run(&mut bench).unwrap();
                assert_eq!(session.windows(), 2);
                // Chaque fenêtre est entière dans la zone des fenêtres, à
                // la taille que son application a demandée.
                let stack = session.desktop().seat().stack();
                let mut sizes = Vec::new();
                for id in stack.order() {
                    let rect = stack.rect(*id).unwrap();
                    assert!(stack.area().contains_rect(&rect), "{rect:?} sur {screen:?}");
                    let size = stack.client_rect(*id).unwrap().size();
                    sizes.push((size.width, size.height));
                }
                sizes.sort_unstable();
                assert_eq!(sizes, [(400, 200), (420, 360)], "{screen:?}");
                assert_eq!(session.desktop().panel_hidden(), 0);
                assert!(bench.display.data().iter().all(|p| *p != 0xFF00_FF00));
                assert_digest(
                    &format!("ecran_{}x{}_{name}_{suffix}", screen.width, screen.height),
                    &pnm(&bench.display),
                );
            }
        }
    }
}

/// Écrans denses : taille en pixels, échelle choisie par la plateforme
/// (`None` : déduite de la hauteur), échelle appliquée.
const DENSE: [(Size, Option<u8>, u8); 3] = [
    (Size::new(1920, 1200), Some(2), 2),
    (Size::new(2880, 1800), None, 2),
    (Size::new(2880, 1800), Some(3), 3),
];

/// Vues gardées en images de référence sur les écrans denses.
const DENSE_VIEWS: [(View, Theme, &str); 4] = [
    (View::Desktop, Theme::Dark, "bureau_sombre"),
    (View::Launcher, Theme::Dark, "lanceur_sombre"),
    (View::Switcher, Theme::Dark, "selecteur_sombre"),
    (View::Desktop, Theme::Light, "bureau_clair"),
];

/// Sur un écran dense, tout est multiplié par une échelle entière : la
/// police, les icônes, le panneau, les barres de titre, le lanceur, le
/// curseur. Le bureau garde alors la place d'un écran ordinaire (960 × 600
/// à 1440 × 900 unités) et les applications la taille qu'elles demandent.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet jusqu'à 2880 × 1800, polices et atlas entiers ; sur l'hôte ; sous Miri, the_band_left_by_the_scale_is_painted_and_presented (jaspe-desktop) compose un bureau à l'échelle"
)]
fn the_desktop_scales_on_dense_screens() {
    for (screen, asked, k) in DENSE {
        let asked = asked.map(|k| jaspe_bureau::Scale::new(k).unwrap());
        for (view, theme, name) in DENSE_VIEWS {
            let mut bench = Bench::dense(screen, asked);
            bench.small_scene(view);
            let mut session = jaspe_bureau::session(dense_setup(screen, theme, asked)).unwrap();
            session.run(&mut bench).unwrap();
            assert_eq!(session.desktop().scale().factor(), k, "{screen:?}");
            let unit = u32::from(k);
            assert_eq!(
                session.desktop().screen(),
                Size::new(screen.width / unit, screen.height / unit)
            );
            assert_eq!(session.windows(), 2);
            let stack = session.desktop().seat().stack();
            let mut sizes = Vec::new();
            for id in stack.order() {
                let rect = stack.rect(*id).unwrap();
                assert!(stack.area().contains_rect(&rect), "{rect:?} sur {screen:?}");
                let size = stack.client_rect(*id).unwrap().size();
                sizes.push((size.width, size.height));
            }
            sizes.sort_unstable();
            assert_eq!(sizes, [(400, 200), (420, 360)], "{screen:?}");
            assert_eq!(session.desktop().panel_hidden(), 0);
            assert!(bench.display.data().iter().all(|p| *p != 0xFF00_FF00));
            assert_digest(
                &format!("ecran_{}x{}_x{k}_{name}", screen.width, screen.height),
                &pnm(&bench.display),
            );
        }
    }
}
