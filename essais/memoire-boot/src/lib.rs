//! L'allocateur refuse toute demande d'au moins 1 Mio, comme un
//! `AllocatePool` UEFI à court de mémoire : `BootMenu::new` doit rendre
//! `BootError::Memory`, pas arrêter le processus (avant 0.41.5 :
//! « memory allocation of 8294400 bytes failed », code 134).
#![cfg(test)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use jaspe_boot::{BootError, BootMenu};
use jaspe_geom::Size;
use jaspe_theme::{Scheme, Theme, app_palette};

/// Refuse (pointeur nul) les demandes d'au moins [`LIMIT`] octets quand
/// [`ARMED`] ; compte les refus.
struct Stingy;

const LIMIT: usize = 1 << 20;
static ARMED: AtomicBool = AtomicBool::new(false);
static REFUSED: AtomicUsize = AtomicUsize::new(0);

fn refuses(layout: Layout) -> bool {
    if ARMED.load(Ordering::Relaxed) && layout.size() >= LIMIT {
        REFUSED.fetch_add(1, Ordering::Relaxed);
        return true;
    }
    false
}

// SAFETY: délègue à `System`, ou refuse par un pointeur nul, ce que le
// contrat de `GlobalAlloc` permet.
unsafe impl GlobalAlloc for Stingy {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if refuses(layout) {
            return std::ptr::null_mut();
        }
        // SAFETY: même contrat que l'appelant.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if refuses(layout) {
            return std::ptr::null_mut();
        }
        // SAFETY: même contrat que l'appelant.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if ARMED.load(Ordering::Relaxed) && new_size >= LIMIT {
            REFUSED.fetch_add(1, Ordering::Relaxed);
            return std::ptr::null_mut();
        }
        // SAFETY: `ptr` vient de `System` avec ce `layout`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` vient de `System` avec ce `layout`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Stingy = Stingy;

/// Variable qui fait du processus de test celui qui subit le refus.
const CHILD: &str = "ESSAI_MEMOIRE_BOOT";

/// Un seul test : l'allocateur est global, rien d'autre ne doit tourner
/// pendant qu'il refuse. Le refus est subi par un second processus (ce
/// même exécutable) : un arrêt du processus (« memory allocation failed »)
/// devient un test en échec, avec son code, au lieu de tuer le lanceur de
/// tests sans bilan.
#[test]
fn a_refused_back_buffer_is_an_error_not_an_abort() {
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "a_refused_back_buffer_is_an_error_not_an_abort"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        // La sortie du second processus n'est pas recopiée : son code dit
        // tout (134 ou SIGABRT pour une allocation qui arrête).
        assert!(
            status.status.success(),
            "le second processus s'est arrêté : {}",
            status.status
        );
        return;
    }
    let fonts = || jaspe_ui::Fonts {
        atlas: &jaspe_atlas::BOOT,
    };
    let palette = app_palette(Scheme::Galet, Theme::Dark);
    let entries = ["Silex", "Console UEFI"];
    ARMED.store(true, Ordering::Relaxed);
    // 320 × 200 : 256 000 octets, sous la limite ; le menu se construit.
    let small = BootMenu::new(fonts(), &entries, 0, 5, Size::new(320, 200), palette);
    let refused_small = REFUSED.load(Ordering::Relaxed);
    // 1 920 × 1 080 : 8 294 400 octets, refusés.
    let large = BootMenu::new(fonts(), &entries, 0, 5, Size::new(1920, 1080), palette);
    let refused_large = REFUSED.load(Ordering::Relaxed);
    ARMED.store(false, Ordering::Relaxed);
    assert!(small.is_ok(), "un petit écran ne demande rien de refusé");
    assert_eq!(refused_small, 0);
    assert!(matches!(large.err(), Some(BootError::Memory)));
    assert_eq!(refused_large, 1, "une seule demande refusée : le tampon arrière");
    // La mémoire revenue, le même écran se construit.
    assert!(BootMenu::new(fonts(), &entries, 0, 5, Size::new(1920, 1080), palette).is_ok());
}
