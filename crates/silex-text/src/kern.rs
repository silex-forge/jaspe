//! Crénage : table `kern` (format 0, horizontal) et GPOS minimal
//! (fonction `kern`, recherches de type 2 « ajustement de paire », formats
//! 1 et 2, éventuellement sous une extension de type 9). Seule l'avance
//! horizontale du premier glyphe est lue ; les autres valeurs (placements,
//! tables de périphérique, variations) sont ignorées.

use alloc::vec::Vec;

use crate::read::{bsearch, off16, sub, u16_at, u32_at};

/// Bornes de la lecture du GPOS : recherches et sous-tables gardées.
const MAX_LOOKUPS: usize = 64;
const MAX_SUBTABLES: usize = 512;

#[derive(Clone, Debug, Default)]
pub struct Kerning<'a> {
    gpos: &'a [u8],
    /// Sous-tables de paires (décalages dans `gpos`), groupées par
    /// recherche : dans une recherche, la première qui s'applique gagne.
    lookups: Vec<Vec<usize>>,
    /// Paires de la table `kern` (6 octets chacune), si pas de GPOS.
    pairs: &'a [u8],
}

impl<'a> Kerning<'a> {
    pub fn new(gpos: Option<&'a [u8]>, kern: Option<&'a [u8]>) -> Self {
        let mut k = Self::default();
        if let Some(g) = gpos {
            k.gpos = g;
            k.lookups = gpos_lookups(g).unwrap_or_default();
        }
        if k.lookups.is_empty() {
            k.pairs = kern.and_then(kern_pairs).unwrap_or_default();
        }
        k
    }

    /// Ajustement d'avance entre `l` et `r`, en unités de la police.
    pub fn get(&self, l: u16, r: u16) -> i32 {
        if !self.lookups.is_empty() {
            return self
                .lookups
                .iter()
                .filter_map(|subs| subs.iter().find_map(|&s| pair_pos(self.gpos, s, l, r)))
                .fold(0i32, i32::saturating_add);
        }
        let key = (u32::from(l) << 16) | u32::from(r);
        bsearch(self.pairs.len() / 6, key, |i| u32_at(self.pairs, i * 6))
            .and_then(|i| u16_at(self.pairs, i * 6 + 4))
            .map_or(0, |v| i32::from(v.cast_signed()))
    }
}

/// Paires de la première sous-table `kern` de format 0 horizontale.
fn kern_pairs(k: &[u8]) -> Option<&[u8]> {
    if u16_at(k, 0)? != 0 {
        return None;
    }
    let n = usize::from(u16_at(k, 2)?);
    let mut at = 4usize;
    for _ in 0..n.min(16) {
        let len = usize::from(u16_at(k, at + 2)?);
        let coverage = u16_at(k, at + 4)?;
        // Format 0, horizontal, ni minimum ni perpendiculaire.
        if coverage >> 8 == 0 && coverage & 0x7 == 1 {
            let count = usize::from(u16_at(k, at + 6)?);
            return sub(k, at + 14, count * 6);
        }
        if len < 6 {
            return None;
        }
        at = at.checked_add(len)?;
    }
    None
}

/// Recherches de la fonction `kern` (tous systèmes d'écriture confondus),
/// triées, sans doublon, chacune réduite à ses sous-tables de paires.
fn gpos_lookups(g: &[u8]) -> Option<Vec<Vec<usize>>> {
    if u16_at(g, 0)? != 1 {
        return None;
    }
    let features = off16(g, 0, 6)?;
    let lookups = off16(g, 0, 8)?;
    let mut indices: Vec<u16> = Vec::new();
    let nf = usize::from(u16_at(g, features)?);
    for i in 0..nf {
        let rec = features + 2 + i * 6;
        if sub(g, rec, 4)? != b"kern" {
            continue;
        }
        let f = off16(g, features, rec + 4)?;
        let n = usize::from(u16_at(g, f + 2)?);
        for j in 0..n {
            if indices.len() >= MAX_LOOKUPS {
                break;
            }
            indices.push(u16_at(g, f + 4 + 2 * j)?);
        }
    }
    indices.sort_unstable();
    indices.dedup();
    let count = u16_at(g, lookups)?;
    let mut out = Vec::new();
    let mut total = 0usize;
    for idx in indices {
        if idx >= count {
            return None;
        }
        let l = off16(g, lookups, lookups + 2 + 2 * usize::from(idx))?;
        let kind = u16_at(g, l)?;
        let n = usize::from(u16_at(g, l + 4)?);
        let mut subs = Vec::new();
        for j in 0..n {
            if total >= MAX_SUBTABLES {
                break;
            }
            let mut s = off16(g, l, l + 6 + 2 * j)?;
            let mut t = kind;
            if t == 9 {
                // Extension : format 1, type réel, décalage 32 bits.
                if u16_at(g, s)? != 1 {
                    return None;
                }
                t = u16_at(g, s + 2)?;
                s = s.checked_add(usize::try_from(u32_at(g, s + 4)?).ok()?)?;
            }
            if t == 2 {
                subs.push(s);
                total += 1;
            }
        }
        if !subs.is_empty() {
            out.push(subs);
        }
    }
    Some(out)
}

/// Taille d'un enregistrement de valeurs.
fn value_size(format: u16) -> usize {
    // Les bits réservés (0xFF00) sont nuls dans une police valide.
    2 * format.count_ones() as usize
}

/// Avance horizontale d'un enregistrement de valeurs (0 si absente).
fn x_advance(g: &[u8], format: u16, at: usize) -> Option<i32> {
    if format & 0x0004 == 0 {
        return Some(0);
    }
    let skip = 2 * (format & 0x0003).count_ones() as usize;
    Some(i32::from(u16_at(g, at + skip)?.cast_signed()))
}

/// Index de couverture de `glyph` (formats 1 et 2).
fn coverage(g: &[u8], at: usize, glyph: u16) -> Option<usize> {
    let n = usize::from(u16_at(g, at + 2)?);
    match u16_at(g, at)? {
        1 => bsearch(n, u32::from(glyph), |i| {
            u16_at(g, at + 4 + 2 * i).map(u32::from)
        }),
        2 => {
            let i = range(g, at + 4, n, glyph)?;
            let rec = at + 4 + 6 * i;
            let start = u16_at(g, rec)?;
            let first = usize::from(u16_at(g, rec + 4)?);
            first.checked_add(usize::from(glyph - start))
        }
        _ => None,
    }
}

/// Plage (début, fin, valeur ; 6 octets) qui contient `glyph`.
fn range(g: &[u8], at: usize, n: usize, glyph: u16) -> Option<usize> {
    let (mut lo, mut hi) = (0usize, n);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if u16_at(g, at + 6 * mid + 2)? < glyph {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    (lo < n && u16_at(g, at + 6 * lo)? <= glyph).then_some(lo)
}

/// Classe de `glyph` (0 par défaut).
fn class(g: &[u8], at: usize, glyph: u16) -> Option<u16> {
    match u16_at(g, at)? {
        1 => {
            let start = u16_at(g, at + 2)?;
            let n = u16_at(g, at + 4)?;
            match glyph.checked_sub(start) {
                Some(i) if i < n => u16_at(g, at + 6 + 2 * usize::from(i)),
                _ => Some(0),
            }
        }
        2 => {
            let n = usize::from(u16_at(g, at + 2)?);
            Some(match range(g, at + 4, n, glyph) {
                Some(i) => u16_at(g, at + 4 + 6 * i + 4)?,
                None => 0,
            })
        }
        _ => None,
    }
}

/// Ajustement d'une sous-table de paires si elle s'applique à (l, r).
fn pair_pos(g: &[u8], s: usize, l: u16, r: u16) -> Option<i32> {
    let cov = off16(g, s, s + 2)?;
    let (vf1, vf2) = (u16_at(g, s + 4)?, u16_at(g, s + 6)?);
    let idx = coverage(g, cov, l)?;
    let (size1, size2) = (value_size(vf1), value_size(vf2));
    match u16_at(g, s)? {
        1 => {
            let n = usize::from(u16_at(g, s + 8)?);
            if idx >= n {
                return None;
            }
            let set = off16(g, s, s + 10 + 2 * idx)?;
            let count = usize::from(u16_at(g, set)?);
            let rec = 2 + size1 + size2;
            let i = bsearch(count, u32::from(r), |i| {
                u16_at(g, set + 2 + i * rec).map(u32::from)
            })?;
            x_advance(g, vf1, set + 2 + i * rec + 2)
        }
        2 => {
            let c1 = usize::from(class(g, off16(g, s, s + 8)?, l)?);
            let c2 = usize::from(class(g, off16(g, s, s + 10)?, r)?);
            let (n1, n2) = (
                usize::from(u16_at(g, s + 12)?),
                usize::from(u16_at(g, s + 14)?),
            );
            if c1 >= n1 || c2 >= n2 {
                return None;
            }
            x_advance(g, vf1, s + 16 + (c1 * n2 + c2) * (size1 + size2))
        }
        _ => None,
    }
}
