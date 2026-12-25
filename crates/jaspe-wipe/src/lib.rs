//! Effacement des secrets de Jaspe (phrases, clés de secours, leurs
//! copies de mise en forme).
//!
//! Une seule fonction écrit en volatile ([`zero`]) ; toutes les autres
//! passent par elle. Les écritures volatiles puis la barrière du
//! compilateur empêchent de les retirer comme inutiles, même si le tampon
//! n'est plus lu ensuite (même forme que `ardoise_proto::wipe`, sans
//! dépendre d'Ardoise). `no_std` + `alloc`.
#![cfg_attr(not(feature = "witness"), no_std)]
#![allow(unsafe_code)]

extern crate alloc;

// Le témoin garde chaque tampon effacé dans un `thread_local` : jamais dans
// une construction livrée. Une compilation sans assertions de débogage (donc
// `--release`) hors essais de cette crate qui l'active (par unification des
// dev-dependencies, `cargo build --release --all-targets`) échoue ici.
#[cfg(all(feature = "witness", not(any(test, debug_assertions))))]
compile_error!(
    "la fonctionnalité `witness` (essais seulement) garde les secrets effacés en mémoire : \
     elle ne se compile pas sans debug_assertions (pas de `--release --all-targets`)"
);

#[cfg(feature = "witness")]
pub mod witness;

use alloc::vec::Vec;
use core::sync::atomic::{Ordering, compiler_fence};

/// Met `bytes` à zéro sans que le compilateur puisse retirer l'écriture,
/// même si `bytes` n'est plus lu ensuite.
pub fn zero(bytes: &mut [u8]) {
    #[cfg(feature = "witness")]
    witness::record(bytes);
    for byte in bytes.iter_mut() {
        // SAFETY: `byte` vient d'une référence exclusive vivante, donc
        // valide, alignée et initialisée pour un `u8`.
        unsafe { core::ptr::write_volatile(byte, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

/// Met à zéro des mots de 32 bits (pixels d'un tampon d'image), sans que
/// l'écriture soit retirée.
pub fn zero_words(words: &mut [u32]) {
    #[cfg(feature = "witness")]
    witness::pod(words.len().saturating_mul(4));
    for word in words.iter_mut() {
        // SAFETY: référence exclusive vivante sur un `u32` initialisé.
        unsafe { core::ptr::write_volatile(word, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

/// Met à zéro tout ce que le vecteur a pu contenir (sa longueur, pas sa
/// capacité), puis le vide. Ce qui a été écrit puis laissé derrière la longueur
/// (un retour arrière) se met à zéro par [`zero_spare`], là où le texte est
/// raccourci : effacer toute la capacité à chaque remplacement n'apporterait
/// rien de plus, alourdirait le binaire de démarrage (dont le plafond est
/// tenu à l'octet près) et doublerait, sous Miri, le coût des essais de mise en
/// page.
pub fn wipe(bytes: &mut Vec<u8>) {
    zero(bytes);
    bytes.clear();
}

/// Met à zéro le reste de la capacité du vecteur (au-delà de sa longueur) :
/// la fin qu'un texte plus court ou un retour arrière a laissée.
pub fn zero_spare(bytes: &mut Vec<u8>) {
    for spare in bytes.spare_capacity_mut() {
        // SAFETY: `spare` pointe dans l'allocation du vecteur, qui la possède
        // et est emprunté exclusivement ; écrire un `u8` dans de la mémoire
        // possédée (même non initialisée) est toujours valide.
        unsafe { core::ptr::write_volatile(spare.as_mut_ptr(), 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

/// [`wipe`] puis [`zero_spare`] : tout ce que le vecteur a pu contenir, longueur
/// et capacité, est mis à zéro, puis il est vidé. Pour les copies de travail
/// qui sortent de leur usage (collage, ancien bloc d'une saisie).
pub fn wipe_all(bytes: &mut Vec<u8>) {
    wipe(bytes);
    zero_spare(bytes);
}

/// Réserve la place de `additional` octets de plus. Si elle manque, le
/// contenu passe dans un bloc neuf (au moins deux fois plus grand) et l'ancien
/// est mis à zéro avant d'être libéré : une saisie qui grandit ne laisse pas
/// son début dans le tas rendu. Sans besoin, rien ne bouge.
pub fn reserve(bytes: &mut Vec<u8>, additional: usize) {
    if bytes.capacity().saturating_sub(bytes.len()) >= additional {
        return;
    }
    let want = bytes
        .len()
        .saturating_add(additional)
        .max(bytes.capacity().saturating_mul(2));
    let mut grown = Vec::with_capacity(want);
    grown.extend_from_slice(bytes);
    wipe_all(bytes);
    core::mem::swap(bytes, &mut grown);
}

/// Comme [`wipe`] pour un vecteur de valeurs simples (glyphes mis en forme,
/// niveaux) : leurs octets sont mis à zéro, puis le vecteur est vidé. Les
/// éléments sont `Copy` : aucune destruction n'est sautée, et le zéro n'est
/// jamais relu comme un `T`.
pub fn wipe_pod<T: Copy>(values: &mut Vec<T>) {
    let bytes = values.len().saturating_mul(core::mem::size_of::<T>());
    #[cfg(feature = "witness")]
    witness::pod(bytes);
    // Plus aucun `T` vivant : la zone n'est plus qu'une suite d'octets.
    values.clear();
    for i in 0..bytes {
        // SAFETY: `i < len × size_of::<T>()` octets de l'allocation du
        // vecteur, qui les possède encore (`clear` ne rend pas la mémoire) ;
        // écrire un `u8` dans de la mémoire possédée est toujours valide.
        unsafe { core::ptr::write_volatile(values.as_mut_ptr().cast::<u8>().add(i), 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

/// Remet chaque valeur à sa valeur par défaut sans que l'écriture puisse
/// être retirée : pour des valeurs qui restent en place (les cellules d'une
/// ligne de terminal) avant de lâcher ou de raccourcir leur tampon. Une
/// écriture par valeur, pas par octet : un historique entier passe par là.
pub fn overwrite<T: Copy + Default>(values: &mut [T]) {
    #[cfg(feature = "witness")]
    witness::pod(core::mem::size_of_val(values));
    for value in values.iter_mut() {
        // SAFETY: référence exclusive vivante sur un `T` initialisé ; `T` est
        // `Copy`, aucune destruction n'est sautée.
        unsafe { core::ptr::write_volatile(value, T::default()) };
    }
    compiler_fence(Ordering::SeqCst);
}

/// Le motif `needle` est-il encore dans la queue de `bytes`, entre sa
/// longueur et `high` ? C'est la zone qu'un `wipe` laisse derrière lui : mise
/// à zéro, donc vide de tout motif si l'effacement a eu lieu. Pour les essais
/// seulement : `high` doit être une borne **déjà initialisée** (la plus grande
/// longueur atteinte depuis la dernière allocation du vecteur).
#[cfg(feature = "witness")]
#[must_use]
pub fn stale_contains(bytes: &Vec<u8>, high: usize, needle: &[u8]) -> bool {
    let end = high.min(bytes.capacity());
    let from = bytes.len();
    if needle.is_empty() || end <= from {
        return false;
    }
    // SAFETY: `[len, high)` a été écrit (donc initialisé) depuis l'allocation
    // courante du vecteur, par contrat de l'appelant ; `end ≤ capacity`.
    let tail = unsafe { core::slice::from_raw_parts(bytes.as_ptr().add(from), end - from) };
    tail.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn zero_clears_every_byte() {
        let mut b = *b"phrase-secrete";
        zero(&mut b);
        assert_eq!(b, [0; 14]);
    }

    #[test]
    fn wipe_zeroes_what_the_vector_held_in_place_and_empties_it() {
        witness::reset();
        let mut v = b"MOTIF-DISTINCTIF".to_vec();
        let (ptr, cap) = (v.as_ptr(), v.capacity());
        wipe(&mut v);
        assert!(v.is_empty());
        assert_eq!((v.as_ptr(), v.capacity()), (ptr, cap), "même zone");
        assert_eq!(
            witness::count(b"MOTIF-DISTINCTIF"),
            1,
            "vu avant la mise à zéro"
        );
        // Les octets de la zone sont bien à zéro : relus comme des octets.
        let zone = v.spare_capacity_mut();
        assert!(zone.iter().take(16).all(|b| {
            // SAFETY: les 16 premiers octets ont été écrits (initialisés) puis mis à zéro.
            unsafe { b.assume_init() == 0 }
        }));
    }

    /// `zero_spare` met à zéro la fin laissée derrière la longueur par un retour
    /// arrière (`truncate`), que `wipe` (la longueur seulement) ne couvre pas.
    #[test]
    fn zero_spare_zeroes_the_tail_left_beyond_the_length() {
        let mut v = b"ABCDEFGH".to_vec();
        v.truncate(2);
        zero_spare(&mut v);
        let zone = v.spare_capacity_mut();
        assert_eq!(zone.len(), 6, "les six octets derrière la longueur");
        assert!(zone.iter().all(|b| {
            // SAFETY: ces octets ont été écrits (initialisés) puis mis à zéro.
            unsafe { b.assume_init() == 0 }
        }));
    }

    /// Grandir par `reserve` copie vers un bloc neuf et met l'ancien à zéro
    /// avant de le libérer ; sans besoin, rien ne bouge.
    #[test]
    fn reserve_wipes_the_old_block_when_it_has_to_grow() {
        witness::reset();
        let mut w: Vec<u8> = Vec::with_capacity(16);
        w.extend_from_slice(b"DEBUT-SECRET");
        let at = w.as_ptr();
        reserve(&mut w, 2);
        assert_eq!(w.as_ptr(), at, "assez de place : aucun déplacement");
        assert_eq!(witness::count(b"DEBUT-SECRET"), 0);
        reserve(&mut w, 100);
        assert_eq!(w, b"DEBUT-SECRET", "contenu gardé");
        assert!(w.capacity() >= 112);
        assert_eq!(witness::count(b"DEBUT-SECRET"), 1, "ancien bloc effacé");
    }

    #[test]
    fn wipe_pod_empties_a_vector_of_plain_values() {
        let mut v: Vec<(u32, u16)> = (0..8).map(|i| (i, 9)).collect();
        wipe_pod(&mut v);
        assert!(v.is_empty());
        let mut none: Vec<u64> = Vec::new();
        wipe_pod(&mut none);
    }

    /// Des valeurs qui restent en place (les cellules d'une ligne de
    /// terminal) reprennent leur valeur par défaut, et le témoin le voit.
    #[test]
    fn overwrite_puts_default_values_in_place() {
        witness::reset();
        let mut v = [(7u32, 'a'); 3];
        overwrite(&mut v);
        assert_eq!(v, [(0, '\0'); 3]);
        assert_eq!(witness::pods_of(24), 1);
    }
}
