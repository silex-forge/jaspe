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
/// capacité), puis le vide.
pub fn wipe(bytes: &mut Vec<u8>) {
    zero(bytes);
    bytes.clear();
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

    #[test]
    fn wipe_pod_empties_a_vector_of_plain_values() {
        let mut v: Vec<(u32, u16)> = (0..8).map(|i| (i, 9)).collect();
        wipe_pod(&mut v);
        assert!(v.is_empty());
        let mut none: Vec<u64> = Vec::new();
        wipe_pod(&mut none);
    }
}
