//! Témoin des effacements (essais seulement, fonctionnalité `witness`) :
//! ce que chaque effacement a vu dans le tampon avant de le mettre à zéro.
//! Le témoin garde en mémoire ce que les essais effacent, secrets d'essai
//! compris : il n'existe que dans les essais (voir `compile_error!` de la
//! crate). Un témoin par fil, pour que les essais concurrents ne se mélangent pas.

extern crate std;

use std::cell::RefCell;
use std::vec::Vec;

#[derive(Default)]
struct Log {
    seen: Vec<Vec<u8>>,
    /// Octets de chaque effacement de valeurs simples, dans l'ordre.
    pods: Vec<usize>,
}

std::thread_local! {
    static LOG: RefCell<Log> = RefCell::new(Log::default());
}

pub(crate) fn record(bytes: &[u8]) {
    LOG.with(|l| l.borrow_mut().seen.push(bytes.to_vec()));
}

pub(crate) fn pod(bytes: usize) {
    LOG.with(|l| l.borrow_mut().pods.push(bytes));
}

/// Remet le témoin à zéro (début d'un essai).
pub fn reset() {
    LOG.with(|l| *l.borrow_mut() = Log::default());
}

/// Combien d'effacements ont vu `motif` dans leur tampon.
#[must_use]
pub fn count(motif: &[u8]) -> usize {
    LOG.with(|l| {
        l.borrow()
            .seen
            .iter()
            .filter(|b| !motif.is_empty() && b.windows(motif.len()).any(|w| w == motif))
            .count()
    })
}

/// Effacements de vecteurs de valeurs simples (mises en forme, pixels).
#[must_use]
pub fn pods() -> usize {
    LOG.with(|l| l.borrow().pods.len())
}

/// Combien d'effacements de valeurs simples portaient exactement `bytes`
/// octets : de quoi rattacher un effacement à son tampon (taille connue).
#[must_use]
pub fn pods_of(bytes: usize) -> usize {
    LOG.with(|l| l.borrow().pods.iter().filter(|b| **b == bytes).count())
}

/// Les tailles (en octets) des effacements de valeurs simples, dans l'ordre.
#[must_use]
pub fn pod_sizes() -> alloc::vec::Vec<usize> {
    LOG.with(|l| l.borrow().pods.clone())
}
