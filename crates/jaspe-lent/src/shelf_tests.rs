//! Les mémoires prêtées : ce qui est pris, refusé, peint et retiré. Un faux
//! noyau dit ce qui est projeté ; la copie est ici en Rust, pour Miri (celle
//! du produit : `fault_tests.rs`).
#![allow(clippy::cast_possible_truncation)]

use std::boxed::Box;
use std::sync::Mutex;
use std::sync::atomic::AtomicPtr;
use std::vec::Vec;

use crate::copy::Copier;
use crate::{Fault, Kernel, PAGE, SLOTS, Shelf, Stack};

/// Sous la pile, de la place pour le signal de l'hôte : une faute du relais y
/// range son contexte. Le noyau de Silex a sa propre pile.
#[repr(C, align(16))]
struct Roomy([u8; 64 << 10], Stack);

/// Une pile qui vit autant que le processus, comme celle du produit.
pub fn stack() -> &'static mut Stack {
    static KEPT: Mutex<Vec<AtomicPtr<Roomy>>> = Mutex::new(Vec::new());
    let roomy = Box::into_raw(Box::new(Roomy([0; 64 << 10], Stack::new())));
    KEPT.lock().unwrap().push(AtomicPtr::new(roomy));
    // SAFETY: neuve, jamais rendue, donnée une seule fois.
    unsafe { &mut (*roomy).1 }
}

/// Pages d'une place, garde comprise.
const SPAN: u64 = 4 * PAGE;
const PAGES: u64 = 3;

struct Plain;

// SAFETY: une écriture par pixel de `row`, à partir de `to`.
unsafe impl Copier for Plain {
    fn entry() -> u64 {
        1
    }
    unsafe fn copy(to: *mut u32, row: &[u32], _: &mut Stack) -> bool {
        for (at, pixel) in row.iter().enumerate() {
            // SAFETY: tenu par l'appelant.
            unsafe { to.wrapping_add(at).write_volatile(*pixel) };
        }
        true
    }
    fn fence() {}
}

#[repr(C, align(4096))]
#[derive(Clone)]
struct Page([u32; 1024]);

/// Un noyau : la mémoire de toutes les places existe toujours, `mapped` dit ce
/// qu'il en a projeté.
struct Fake {
    memory: Vec<Page>,
    base: u64,
    mapped: Vec<bool>,
    closed: Vec<u64>,
    relays: Vec<(u64, u64)>,
    /// Octets de la mémoire offerte.
    bytes: Option<u64>,
    most: u64,
    /// Pages retirées par appel ; `None` : il refuse.
    pace: Option<u64>,
    /// Appels de projection acceptés avant un refus.
    maps: u32,
    relays_set: bool,
    /// Il ne confirme pas le retrait du relais.
    keeps: bool,
}

impl Fake {
    fn new() -> (Self, Shelf) {
        let mut memory = vec![Page([0; 1024]); (SLOTS as u64 * SPAN / PAGE) as usize];
        let base = memory.as_mut_ptr().expose_provenance() as u64;
        // SAFETY: ces pages ne sont touchées, tant que vit l'étagère, que par
        // elle et par des lectures brutes.
        let shelf = unsafe { Shelf::new(base, SPAN, stack()) };
        let mapped = vec![false; memory.len()];
        let fake = Self {
            memory,
            base,
            mapped,
            closed: Vec::new(),
            relays: Vec::new(),
            bytes: Some(PAGES * PAGE),
            most: 2,
            pace: Some(2),
            maps: u32::MAX,
            relays_set: true,
            keeps: false,
        };
        (fake, shelf)
    }
    fn page(&self, va: u64) -> usize {
        ((va - self.base) / PAGE) as usize
    }
    fn count(&self) -> usize {
        self.mapped.iter().filter(|m| **m).count()
    }
    /// Le pixel `at` de la place `slot`.
    fn pixel(&self, slot: usize, at: usize) -> u32 {
        let at = slot * (SPAN / 4) as usize + at;
        let there = self.memory.as_ptr().expose_provenance() + at * 4;
        // SAFETY: dans `memory`, que rien n'écrit pendant cette lecture.
        unsafe { core::ptr::with_exposed_provenance::<u32>(there).read() }
    }
}

// SAFETY: toutes les pages existent et s'écrivent ; la copie d'essai ne se sert
// pas du relais.
unsafe impl Kernel for Fake {
    fn bytes(&mut self, _: u64) -> Option<u64> {
        self.bytes
    }
    fn map(&mut self, _: u64, va: u64, _: u64, count: u64) -> bool {
        assert!(count <= self.most);
        if self.maps == 0 {
            return false;
        }
        self.maps -= 1;
        for page in 0..count {
            let page = self.page(va + page * PAGE);
            assert!(!self.mapped[page], "place reprise encore projetée");
            self.mapped[page] = true;
        }
        true
    }
    fn unmap(&mut self, va: u64, count: u64) -> Option<u64> {
        let pace = self.pace?;
        for page in 0..count.min(pace) {
            let page = self.page(va + page * PAGE);
            self.mapped[page] = false;
        }
        // Un menteur dit plus que demandé.
        Some(if pace > 100 { pace } else { count.min(pace) })
    }
    fn close(&mut self, handle: u64) {
        self.closed.push(handle);
    }
    fn relay(&mut self, entry: u64, stack: u64) -> bool {
        self.relays.push((entry, stack));
        self.relays_set && !(self.keeps && entry == 0)
    }
    fn most(&self) -> u64 {
        self.most
    }
}

#[test]
fn a_memory_is_taken_painted_and_given_back() {
    let (mut k, mut shelf) = Fake::new();
    assert_eq!(shelf.take(&mut k, 7, 70, PAGES * PAGE), Ok(()));
    assert_eq!(shelf.take(&mut k, 8, 80, PAGE), Ok(()));
    assert_eq!((k.count(), k.closed.len()), (4, 0));
    // Deux rangées de trois pixels, au pixel 5, un pas de 16 pixels.
    let pixels = [1, 2, 3, 4, 5, 6];
    shelf
        .paint_by::<Plain>(&mut k, 8, (20, 64), 3, &pixels)
        .unwrap();
    let row = |from: usize| [0, 1, 2, 3].map(|x| k.pixel(1, from + x));
    assert_eq!((row(5), row(21)), ([1, 2, 3, 0], [4, 5, 6, 0]));
    assert_eq!(k.pixel(0, 5), 0, "l'autre surface n'a rien reçu");
    // Le relais est posé, puis retiré.
    assert_eq!((k.relays.len(), k.relays[1]), (2, (0, 0)));
    assert!(k.relays[0].0 != 0 && k.relays[0].1.is_multiple_of(16));
    assert!(shelf.drop(&mut k, 7) && shelf.drop(&mut k, 7));
    assert_eq!((k.count(), k.closed.as_slice()), (1, &[70][..]));
    assert!(shelf.clear(&mut k));
    assert_eq!((k.count(), k.closed.as_slice()), (0, &[70, 80][..]));
    let late = shelf.paint_by::<Plain>(&mut k, 8, (0, 64), 3, &pixels);
    assert_eq!(late, Err(Fault::Unknown));
}

/// Tout refus ferme la poignée et ne laisse rien de projeté.
#[test]
fn a_refused_memory_leaves_nothing() {
    type Spoil = fn(&mut Fake);
    let cases: [(Spoil, u64); 6] = [
        // Ce n'est pas une mémoire ; elle est trop petite.
        (|k| k.bytes = None, PAGE),
        (|k| k.bytes = Some(PAGE), 2 * PAGE),
        // Rien, pas des pages entières, plus que la place et sa garde.
        (|_| (), 0),
        (|_| (), PAGE + 4),
        (|k| k.bytes = Some(u64::MAX), SPAN),
        // Refusée au second appel : le premier est défait.
        (|k| k.maps = 1, PAGES * PAGE),
    ];
    for (rank, (set, bytes)) in cases.into_iter().enumerate() {
        let (mut k, mut shelf) = Fake::new();
        set(&mut k);
        assert_eq!(
            shelf.take(&mut k, 7, 70, bytes),
            Err(Fault::Refused),
            "cas {rank}"
        );
        assert_eq!((k.count(), k.closed.as_slice()), (0, &[70][..]), "{rank}");
        // La place sert encore.
        (k.maps, k.bytes) = (u32::MAX, Some(PAGE));
        assert_eq!(shelf.take(&mut k, 7, 71, PAGE), Ok(()));
        // Une surface n'a qu'une mémoire.
        assert_eq!(shelf.take(&mut k, 7, 72, PAGE), Err(Fault::Refused));
        assert_eq!(k.closed, [70, 72]);
    }
}

#[test]
fn places_are_bounded() {
    let (mut k, mut shelf) = Fake::new();
    for number in 1..=SLOTS as u32 {
        assert_eq!(shelf.take(&mut k, number, number.into(), PAGE), Ok(()));
    }
    assert_eq!(shelf.take(&mut k, 99, 99, PAGE), Err(Fault::Refused));
    assert_eq!(k.closed, [99]);
}

/// Un retrait que le noyau ne confirme pas : la place ne ressert pas, on le
/// dit, et on réessaie.
#[test]
fn a_place_not_confirmed_empty_is_not_used_again() {
    // Refus, appel qui n'avance pas, noyau qui dit plus que demandé.
    for pace in [None, Some(0), Some(1000)] {
        let (mut k, mut shelf) = Fake::new();
        assert_eq!(shelf.take(&mut k, 1, 10, PAGES * PAGE), Ok(()));
        k.pace = pace;
        assert!(!shelf.drop(&mut k, 1), "{pace:?}");
        assert_eq!(k.closed, [10]);
        assert!(!shelf.clear(&mut k));
        let gone = shelf.paint_by::<Plain>(&mut k, 1, (0, 4), 1, &[9]);
        assert_eq!(gone, Err(Fault::Unknown));
        // Toutes les autres places servent, pas celle-là.
        for number in 2..=SLOTS as u32 {
            assert_eq!(shelf.take(&mut k, number, 20, PAGE), Ok(()));
        }
        assert_eq!(shelf.take(&mut k, 99, 99, PAGE), Err(Fault::Refused));
        k.pace = Some(1);
        assert!(shelf.clear(&mut k));
        assert_eq!(k.count(), 0);
        assert_eq!(shelf.take(&mut k, 99, 99, PAGE), Ok(()));
    }
}

#[test]
fn what_does_not_fit_writes_nothing_and_asks_for_no_relay() {
    let (mut k, mut shelf) = Fake::new();
    assert_eq!(shelf.take(&mut k, 1, 10, PAGE), Ok(()));
    let pixels = [7_u32; 2048];
    for (place, width, count) in [
        ((0, 64), 0, 4),
        ((0, 64), 4, 0),
        ((0, 64), 4, 6),
        ((0, 12), 4, 4),
        ((2, 64), 4, 4),
        ((0, 66), 4, 4),
        ((PAGE, 64), 1, 1),
        ((PAGE - 4, 64), 2, 2),
        ((0, PAGE), 1, 2),
        ((0, 4096), 1024, 2048),
        ((u64::MAX - 3, 64), 1, 1),
        ((0, u64::MAX - 3), 1, 3),
        ((0, 64), usize::MAX, 4),
    ] {
        let refused = shelf.paint_by::<Plain>(&mut k, 1, place, width, &pixels[..count]);
        assert_eq!(refused, Err(Fault::Bounds), "{place:?} {width} {count}");
    }
    assert!(k.relays.is_empty());
    k.relays_set = false;
    let refused = shelf.paint_by::<Plain>(&mut k, 1, (0, 4096), 1024, &pixels[..1024]);
    assert_eq!(refused, Err(Fault::Relay));
    assert!((0..1024).all(|at| k.pixel(0, at) == 0));
    // La dernière rangée, elle, tient.
    k.relays_set = true;
    shelf
        .paint_by::<Plain>(&mut k, 1, (PAGE - 8, 64), 2, &pixels[..2])
        .unwrap();
    assert_eq!(k.pixel(0, 1023), 7);
}

/// Le relais peut-être resté : la peinture n'est pas dite faite, et il n'y en a
/// plus d'autre, même si le noyau se reprend. Rendre, lui, marche toujours.
#[test]
fn a_relay_that_may_have_stayed_ends_all_painting() {
    let (mut k, mut shelf) = Fake::new();
    assert_eq!(shelf.take(&mut k, 1, 10, PAGE), Ok(()));
    assert_eq!(shelf.take(&mut k, 2, 20, PAGE), Ok(()));
    k.keeps = true;
    let painted = shelf.paint_by::<Plain>(&mut k, 1, (0, 64), 1, &[7]);
    assert_eq!(painted, Err(Fault::Relay));
    k.keeps = false;
    let relays = k.relays.len();
    for number in [1, 2] {
        let again = shelf.paint_by::<Plain>(&mut k, number, (64, 64), 1, &[8]);
        assert_eq!(again, Err(Fault::Relay));
    }
    assert_eq!(
        (k.relays.len(), k.pixel(0, 16), k.pixel(1, 16)),
        (relays, 0, 0)
    );
    assert!(shelf.clear(&mut k));
    assert_eq!(k.count(), 0);
}

/// Arrêtée en route, une projection dont le retrait n'est pas confirmé se dit
/// tout de suite, et à chaque retrait général jusqu'à ce qu'il le soit.
#[test]
fn a_projection_left_halfway_is_told_at_once() {
    let (mut k, mut shelf) = Fake::new();
    (k.maps, k.pace) = (1, None);
    assert_eq!(shelf.take(&mut k, 7, 70, PAGES * PAGE), Err(Fault::Left));
    assert_eq!(k.closed, [70]);
    assert_eq!(
        shelf.paint_by::<Plain>(&mut k, 7, (0, 4), 1, &[9]),
        Err(Fault::Unknown)
    );
    assert!(!shelf.clear(&mut k));
    k.pace = Some(1);
    assert!(shelf.clear(&mut k));
    assert_eq!(k.count(), 0);
}
