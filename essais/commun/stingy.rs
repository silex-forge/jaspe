//! Allocateur global qui refuse (pointeur nul) les demandes d'au moins
//! [`LIMIT`] octets quand [`ARMED`], et compte les refus. Partagé par les
//! essais de `essais/` (`#[path]`) ; du code `unsafe`, interdit dans
//! l'espace de travail de Jaspe.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Refuse (pointeur nul) les demandes d'au moins [`LIMIT`] octets quand
/// [`ARMED`] ; compte les refus.
pub struct Stingy;

/// Seuil du refus, en octets (1 Mio au départ).
pub static LIMIT: AtomicUsize = AtomicUsize::new(1 << 20);
/// Le refus est en vigueur.
pub static ARMED: AtomicBool = AtomicBool::new(false);
/// Demandes refusées.
pub static REFUSED: AtomicUsize = AtomicUsize::new(0);

fn refuses(layout: Layout) -> bool {
    if ARMED.load(Ordering::Relaxed) && layout.size() >= LIMIT.load(Ordering::Relaxed) {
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
        if ARMED.load(Ordering::Relaxed) && new_size >= LIMIT.load(Ordering::Relaxed) {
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
