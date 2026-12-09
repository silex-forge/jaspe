//! Lectures gros-boutistes vérifiées : tout accès hors des données rend
//! `None`, jamais de panique.

#![expect(
    clippy::arithmetic_side_effects,
    reason = "recherche dichotomique : lo < hi ≤ n, donc lo + (hi − lo) / 2 et mid + 1 ≤ n"
)]

pub fn sub(d: &[u8], off: usize, len: usize) -> Option<&[u8]> {
    d.get(off..off.checked_add(len)?)
}

pub fn u8_at(d: &[u8], off: usize) -> Option<u8> {
    d.get(off).copied()
}

pub fn u16_at(d: &[u8], off: usize) -> Option<u16> {
    let b: [u8; 2] = sub(d, off, 2)?.try_into().ok()?;
    Some(u16::from_be_bytes(b))
}

pub fn i16_at(d: &[u8], off: usize) -> Option<i16> {
    let b: [u8; 2] = sub(d, off, 2)?.try_into().ok()?;
    Some(i16::from_be_bytes(b))
}

pub fn u32_at(d: &[u8], off: usize) -> Option<u32> {
    let b: [u8; 4] = sub(d, off, 4)?.try_into().ok()?;
    Some(u32::from_be_bytes(b))
}

/// Décalage 16 bits relatif à `base`.
pub fn off16(d: &[u8], base: usize, at: usize) -> Option<usize> {
    base.checked_add(usize::from(u16_at(d, at)?))
}

/// Recherche dichotomique exacte parmi `count` enregistrements ordonnés
/// par la clé que rend `key` (une clé illisible arrête la recherche).
pub fn bsearch(count: usize, target: u32, key: impl Fn(usize) -> Option<u32>) -> Option<usize> {
    let (mut lo, mut hi) = (0usize, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let k = key(mid)?;
        if k == target {
            return Some(mid);
        }
        if k < target {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    None
}
