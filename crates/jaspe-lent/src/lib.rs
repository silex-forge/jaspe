//! Peindre dans une mémoire prêtée par le moteur de rendu.
//!
//! Le moteur (Opale) prête au bureau les tampons d'une surface partagée. Il est
//! **moins fiable que le bureau**, et peut reprendre cette mémoire à tout
//! instant : y écrire devient alors une faute de page, qui tuerait le bureau.
//! [`Shelf`] tient ces mémoires, une par surface :
//!
//! - une poignée reçue est jugée (une mémoire, assez grande), projetée, et
//!   **fermée quoi qu'il arrive** ;
//! - une projection refusée en route est défaite ; une place dont le retrait
//!   n'est pas confirmé **ne ressert pas** tant qu'il ne l'est pas ;
//! - on n'y écrit que par [`Shelf::paint`], dont la copie rend
//!   [`Fault::Reclaimed`] au lieu de mourir. On n'y lit jamais ;
//! - si le noyau ne confirme pas le retrait du relais de faute, on n'y peint
//!   **plus jamais** ([`Fault::Relay`]).
//!
//! Le noyau est derrière [`Kernel`] : rien ici ne dépend de Silex. Tout le
//! `unsafe` de cette voie est dans le module `copy`, que rien n'atteint du
//! dehors, et dans [`Shelf::new`], [`Shelf::paint`].
//!
//! La copie gardée vient d'Opale 0.14.0 (`silex/memoire/src/pretee.rs`, MIT OR
//! Apache-2.0, même auteur), dont c'est le modèle à recopier.
#![cfg_attr(not(test), no_std)]

mod copy;
#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod fault_tests;
#[cfg(test)]
mod shelf_tests;

use copy::{Copier, Guarded};

pub use copy::Stack;

/// Octets d'une page.
pub const PAGE: u64 = 4096;
/// Mémoires tenues à la fois, au plus.
pub const SLOTS: usize = 16;

/// Ce que l'appelant offre du noyau.
///
/// # Safety
///
/// [`Kernel::map`] ne rend vrai que si ces pages sont projetées à cette
/// adresse, en écriture, et le restent jusqu'à [`Kernel::unmap`] ou à la
/// reprise par leur auteur. [`Kernel::unmap`] ne compte que des pages qui ne
/// sont plus projetées. [`Kernel::relay`] ne rend vrai que si la prochaine
/// faute de ce fil le fera reprendre à cette entrée, sur cette pile, avec
/// l'adresse fautive dans `rdi` et l'instruction dans `rsi`.
pub unsafe trait Kernel {
    /// Octets de la mémoire que désigne `handle` ; `None` : ce n'en est pas une.
    fn bytes(&mut self, handle: u64) -> Option<u64>;
    /// Projette `count` pages de `handle`, depuis la page `first`, à `va`, en
    /// écriture et reprenable. Refusé, il ne reste rien de cet appel.
    fn map(&mut self, handle: u64, va: u64, first: u64, count: u64) -> bool;
    /// Retire au plus `count` pages à `va` ; combien l'ont été, `None` : refusé.
    fn unmap(&mut self, va: u64, count: u64) -> Option<u64>;
    /// Ferme `handle`. Reprise par son auteur, elle est déjà morte.
    fn close(&mut self, handle: u64);
    /// Pose le relais de faute de ce fil, ou le retire (`0, 0`). Faux : rien
    /// n'est confirmé.
    fn relay(&mut self, entry: u64, stack: u64) -> bool;
    /// Pages qu'un appel de [`Kernel::map`] peut prendre, au plus.
    fn most(&self) -> u64;
}

/// Pourquoi rien, ou pas tout, n'est peint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Cette mémoire ne convient pas, ou le noyau ne la projette pas.
    Refused,
    /// Elle n'a pas pu être projetée en entier, et le retrait de ce qui l'était
    /// n'est pas confirmé.
    Left,
    /// Aucune mémoire n'est tenue pour cette surface. Rien n'est écrit.
    Unknown,
    /// La zone n'y tient pas, ou des pixels manquent. Rien n'est écrit.
    Bounds,
    /// Le noyau n'a pas posé le relais, et rien n'est écrit ; ou il n'a pas
    /// confirmé son retrait, et plus rien ne le sera.
    Relay,
    /// La mémoire a été reprise : sa projection est à retirer.
    Reclaimed,
}

/// Une place : un intervalle d'adresses de taille fixe.
#[derive(Clone, Copy, Debug)]
enum Slot {
    Free,
    /// La mémoire de la surface `number`.
    Held {
        number: u32,
        handle: u64,
        bytes: u64,
    },
    /// Son retrait n'est pas confirmé : elle ne ressert pas.
    Stuck {
        bytes: u64,
    },
}

/// Les mémoires prêtées, chacune à sa place.
#[derive(Debug)]
pub struct Shelf {
    base: u64,
    span: u64,
    slots: [Slot; SLOTS],
    stack: &'static mut Stack,
    /// Un relais est peut-être resté : on ne peint plus.
    left: bool,
}

impl Shelf {
    /// Des places de `span` octets à partir de `base`. Une mémoire en laisse au
    /// moins une page libre : la garde. `stack` sert de pile au relais de faute.
    ///
    /// # Safety
    ///
    /// Les [`SLOTS`]` * span` octets à partir de `base` ne servent à rien
    /// d'autre tant que vit cette valeur : aucune référence de Rust n'en
    /// désigne un seul. `base` et `span` sont des multiples de [`PAGE`].
    #[must_use]
    pub const unsafe fn new(base: u64, span: u64, stack: &'static mut Stack) -> Self {
        Self {
            base,
            span,
            slots: [Slot::Free; SLOTS],
            stack,
            left: false,
        }
    }

    fn va(&self, rank: usize) -> u64 {
        let step = (rank as u64).saturating_mul(self.span);
        self.base.saturating_add(step)
    }

    fn rank(&self, wanted: u32) -> Option<usize> {
        let held = |s: &Slot| matches!(s, Slot::Held { number, .. } if *number == wanted);
        self.slots.iter().position(held)
    }

    /// Prend la mémoire `handle` pour la surface `number` et en projette
    /// `bytes` octets. Une erreur : la poignée est fermée.
    ///
    /// # Errors
    /// [`Fault::Refused`], rien n'est projeté ; [`Fault::Left`].
    pub fn take(
        &mut self,
        kernel: &mut impl Kernel,
        number: u32,
        handle: u64,
        bytes: u64,
    ) -> Result<(), Fault> {
        let free = self.slots.iter().position(|s| matches!(s, Slot::Free));
        let good = bytes != 0
            && bytes.is_multiple_of(PAGE)
            && bytes < self.span
            && self.rank(number).is_none()
            && kernel.bytes(handle).is_some_and(|held| held >= bytes);
        let Some(rank) = free.filter(|_| good) else {
            kernel.close(handle);
            return Err(Fault::Refused);
        };
        let (va, pages) = (self.va(rank), bytes / PAGE);
        let mut done = 0;
        while done < pages {
            let count = pages.saturating_sub(done).min(kernel.most().max(1));
            let at = va.saturating_add(done.saturating_mul(PAGE));
            if !kernel.map(handle, at, done, count) {
                self.slots[rank] = clear(kernel, va, done.saturating_mul(PAGE));
                kernel.close(handle);
                return Err(match self.slots[rank] {
                    Slot::Stuck { .. } => Fault::Left,
                    Slot::Free | Slot::Held { .. } => Fault::Refused,
                });
            }
            done = done.saturating_add(count);
        }
        self.slots[rank] = Slot::Held {
            number,
            handle,
            bytes,
        };
        Ok(())
    }

    /// Peint des rangées de `width` pixels, bout à bout dans `pixels`, à
    /// partir de l'octet `at`, chacune `stride` octets après la précédente.
    /// Fini, tout est en mémoire : la carte peut lire. Le relais de faute que
    /// ce fil aurait déjà est perdu.
    ///
    /// # Errors
    /// [`Fault`].
    pub fn paint(
        &mut self,
        kernel: &mut impl Kernel,
        number: u32,
        place: (u64, u64),
        width: usize,
        pixels: &[u32],
    ) -> Result<(), Fault> {
        self.paint_by::<Guarded>(kernel, number, place, width, pixels)
    }

    /// [`Shelf::paint`], par une autre copie : pour les essais.
    ///
    /// # Errors
    /// [`Fault`].
    fn paint_by<C: Copier>(
        &mut self,
        kernel: &mut impl Kernel,
        number: u32,
        (at, stride): (u64, u64),
        width: usize,
        pixels: &[u32],
    ) -> Result<(), Fault> {
        let rank = self.rank(number).ok_or(Fault::Unknown)?;
        let Slot::Held { bytes, .. } = self.slots[rank] else {
            return Err(Fault::Unknown);
        };
        let line = (width as u64).checked_mul(4).ok_or(Fault::Bounds)?;
        let whole = width != 0 && !pixels.is_empty() && pixels.len().is_multiple_of(width);
        let placed = at.is_multiple_of(4) && stride.is_multiple_of(4) && stride >= line;
        if !whole || !placed {
            return Err(Fault::Bounds);
        }
        let last = (pixels.len() / width) as u64 - 1;
        let end = stride
            .checked_mul(last)
            .and_then(|b| b.checked_add(line))
            .and_then(|b| b.checked_add(at));
        if end.is_none_or(|end| end > bytes) {
            return Err(Fault::Bounds);
        }
        if self.left {
            return Err(Fault::Relay);
        }
        let va = self.va(rank);
        self.stack.arm(va, va.saturating_add(bytes));
        if !kernel.relay(C::entry(), self.stack.top()) {
            self.stack.rest();
            return Err(Fault::Relay);
        }
        let mut to = va.saturating_add(at);
        for row in pixels.chunks_exact(width) {
            let there = usize::try_from(to).unwrap_or(0);
            let there = core::ptr::with_exposed_provenance_mut::<u32>(there);
            // SAFETY: la rangée tient dans cette projection, jugée ci-dessus ;
            // `Kernel` la dit inscriptible, `Shelf::new` que rien d'autre ne
            // la désigne. Le relais vient d'être posé pour cette pile.
            if !unsafe { C::copy(there, row, self.stack) } {
                // Le noyau l'a retiré en s'en servant.
                self.stack.rest();
                return Err(Fault::Reclaimed);
            }
            to = to.saturating_add(stride);
        }
        C::fence();
        self.stack.rest();
        // Resté, il n'agirait qu'une fois, et arrêterait le processus comme
        // sans lui : sa pile vit toujours, et n'a plus rien à rattraper.
        self.left = !kernel.relay(0, 0);
        if self.left { Err(Fault::Relay) } else { Ok(()) }
    }

    /// Retire la mémoire de la surface `number`. Faux : le noyau ne l'a pas
    /// confirmé. Aucune n'est tenue : il n'y a rien à retirer.
    pub fn drop(&mut self, kernel: &mut impl Kernel, number: u32) -> bool {
        self.rank(number)
            .is_none_or(|rank| self.empty(kernel, rank))
    }

    /// Les retire toutes, et réessaie celles qui n'ont pas pu l'être. Vrai :
    /// plus rien n'est projeté.
    pub fn clear(&mut self, kernel: &mut impl Kernel) -> bool {
        let mut all = true;
        for rank in 0..SLOTS {
            // Chacune, même après un refus.
            all &= self.empty(kernel, rank);
        }
        all
    }

    fn empty(&mut self, kernel: &mut impl Kernel, rank: usize) -> bool {
        let (bytes, handle) = match self.slots[rank] {
            Slot::Free => return true,
            Slot::Held { bytes, handle, .. } => (bytes, Some(handle)),
            Slot::Stuck { bytes } => (bytes, None),
        };
        self.slots[rank] = clear(kernel, self.va(rank), bytes);
        if let Some(handle) = handle {
            kernel.close(handle);
        }
        matches!(self.slots[rank], Slot::Free)
    }
}

/// Retire `bytes` octets à `va`, en boucle : un appel du noyau peut n'en
/// traiter qu'une partie. Un refus, un appel qui n'avance pas ou qui dit plus
/// que demandé : la place reste prise.
fn clear(kernel: &mut impl Kernel, va: u64, bytes: u64) -> Slot {
    let mut done = 0;
    while done < bytes {
        let left = (bytes - done) / PAGE;
        match kernel.unmap(va.saturating_add(done), left) {
            Some(count @ 1..) if count <= left => done += count * PAGE,
            _ => return Slot::Stuck { bytes },
        }
    }
    Slot::Free
}
