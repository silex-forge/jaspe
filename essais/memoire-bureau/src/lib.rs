//! L'allocateur refuse toute demande d'au moins 16 Mio : un écran dont
//! l'image ne peut pas être allouée doit donner une erreur de
//! `jaspe_bureau::session`, pas l'arrêt du processus (avant 0.53.1 :
//! « memory allocation of 48000000 bytes failed »).
#![cfg(test)]

use std::sync::atomic::Ordering;

use jaspe_bureau::{BureauError, Layout as Keys, Look, Setup};
use jaspe_desktop::DesktopError;
use jaspe_geom::Size;
use jaspe_raster::{CanvasError, Color, Surface};

#[path = "../../commun/stingy.rs"]
mod stingy;
use stingy::{ARMED, LIMIT, REFUSED, Stingy};

#[global_allocator]
static ALLOCATOR: Stingy = Stingy;

/// Variable qui fait du processus de test celui qui subit le refus.
const CHILD: &str = "ESSAI_MEMOIRE_BUREAU";

/// Le bureau de Silex (manque J-6 de l'assemblage) : un écran dont l'image
/// ne peut pas être allouée rend une erreur — l'hôte peut alors réduire
/// l'écran et réessayer —, au lieu d'arrêter le processus.
#[test]
fn a_refused_desktop_image_is_an_error_not_an_abort() {
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "a_refused_desktop_image_is_an_error_not_an_abort",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            status.status.success(),
            "le second processus s'est arrêté : {}",
            status.status
        );
        return;
    }
    let setup = |width, height| Setup {
        screen: Size::new(width, height),
        look: Look::default(),
        layout: Keys::Fr,
        autostart: &[],
    };
    LIMIT.store(16 << 20, Ordering::Relaxed);
    ARMED.store(true, Ordering::Relaxed);
    // 1 280 × 720 : 3,7 Mio, sous la limite.
    let small = jaspe_bureau::session(setup(1280, 720)).map(drop);
    let refused_small = REFUSED.load(Ordering::Relaxed);
    // 4 000 × 3 000 : 48 Mo, refusés.
    let large = jaspe_bureau::session(setup(4000, 3000)).map(drop);
    // Une surface seule, de même.
    let surface = Surface::new(4000, 3000, Color::from_argb(0)).map(drop);
    ARMED.store(false, Ordering::Relaxed);
    assert_eq!(small.map_err(|_| ()), Ok(()));
    assert_eq!(refused_small, 0);
    assert!(matches!(
        large,
        Err(BureauError::Desktop(DesktopError::Canvas(
            CanvasError::Memory
        )))
    ));
    assert_eq!(surface, Err(CanvasError::Memory));
    // La mémoire revenue, le même écran se construit.
    assert!(jaspe_bureau::session(setup(4000, 3000)).is_ok());
}
