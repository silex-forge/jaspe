//! Outils de test maison, réservés aux tests de Jaspe (jamais
//! embarqués dans Silex) :
//! - un générateur pseudo-aléatoire déterministe (SplitMix64), dont la
//!   graine s'affiche en cas d'échec et se rejoue par `JASPE_SEED` ;
//! - la somme FNV-1a 64 ;
//! - des images PGM/PPM en texte (P2/P3), lisibles et relisibles dans un
//!   diff, et la comparaison à des images de référence (`JASPE_BLESS=1`
//!   les régénère).
//!
//! Aucune dépendance tierce : la boîte à outils n'en a pas, ses tests non plus.

mod pnm;
mod reference;
mod rng;

pub use pnm::{Pnm, PnmError, PnmKind};
pub use reference::{assert_digest, assert_reference, assert_reference_rows, reference_dir};
pub use rng::Rng;

/// Somme FNV-1a 64 bits d'une suite d'octets.
#[must_use]
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::fnv1a64;

    #[test]
    fn fnv1a64_matches_published_vectors() {
        // Vecteurs de la spécification FNV (Fowler, Noll, Vo).
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
    }
}
