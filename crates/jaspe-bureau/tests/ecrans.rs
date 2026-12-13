//! Le bureau et ses deux applications sur des écrans de toutes tailles, du
//! plus petit mode rencontré sur une machine d'essai (800 × 600) à
//! 1920 × 1080.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod common;

use common::{Bench, View, pnm, small_setup};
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
