//! Table `cmap` : caractère → glyphe, formats 4 (plan de base) et 12
//! (tout Unicode). En-têtes vérifiés à l'ouverture, chaque lecture bornée.

#![expect(
    clippy::arithmetic_side_effects,
    reason = "décalages formés de valeurs lues sur 16 ou 32 bits (quelques termes, < 2³⁶) : sans débordement sur une cible de 64 bits (vérifié dans lib.rs) ; soustractions gardées par la comparaison qui précède ; lecture hors table = None"
)]

use crate::read::{sub, u16_at, u32_at};

/// Nombre maximal de segments ou de groupes lus.
const MAX_GROUPS: usize = 1 << 16;

#[derive(Clone, Copy, Debug)]
pub enum Cmap<'a> {
    /// Sous-table de format 4 et son nombre de segments.
    Format4(&'a [u8], usize),
    /// Groupes de format 12 (12 octets chacun).
    Format12(&'a [u8]),
}

impl<'a> Cmap<'a> {
    /// Choisit la meilleure sous-table Unicode : format 12 d'abord, puis
    /// format 4.
    pub fn parse(cmap: &'a [u8]) -> Option<Self> {
        let n = usize::from(u16_at(cmap, 2)?);
        let mut best: Option<Self> = None;
        for i in 0..n.min(64) {
            let rec = 4 + i * 8;
            let (platform, encoding) = (u16_at(cmap, rec)?, u16_at(cmap, rec + 2)?);
            let unicode = matches!((platform, encoding), (0, _) | (3, 1 | 10));
            if !unicode {
                continue;
            }
            let off = usize::try_from(u32_at(cmap, rec + 4)?).ok()?;
            match u16_at(cmap, off) {
                Some(12) => {
                    if let Some(t) = Self::format12(cmap, off) {
                        return Some(t);
                    }
                }
                Some(4) if best.is_none() => best = Self::format4(cmap, off),
                _ => {}
            }
        }
        best
    }

    fn format4(cmap: &'a [u8], off: usize) -> Option<Self> {
        // La longueur déclarée (16 bits) est fausse dans certaines polices
        // dont la sous-table dépasse 64 Kio : on prend le reste de la table,
        // chaque lecture restant bornée.
        let t = cmap.get(off..)?;
        let seg2 = usize::from(u16_at(t, 6)?);
        if seg2 == 0 || seg2 % 2 != 0 {
            return None;
        }
        // Quatre tableaux de segments et le bourrage doivent tenir.
        sub(t, 14, seg2 * 4 + 2)?;
        Some(Self::Format4(t, seg2 / 2))
    }

    fn format12(cmap: &'a [u8], off: usize) -> Option<Self> {
        let n = usize::try_from(u32_at(cmap, off + 12)?).ok()?;
        if n > MAX_GROUPS {
            return None;
        }
        Some(Self::Format12(sub(cmap, off + 16, n * 12)?))
    }

    /// Glyphe du caractère `c` (0 : absent).
    pub fn lookup(&self, c: u32) -> u16 {
        match *self {
            Self::Format4(t, n) => format4_lookup(t, n, c).unwrap_or(0),
            Self::Format12(g) => format12_lookup(g, c).unwrap_or(0),
        }
    }
}

fn format4_lookup(t: &[u8], n: usize, c: u32) -> Option<u16> {
    let c = u16::try_from(c).ok()?;
    let ends = 14;
    let starts = ends + 2 * n + 2;
    let deltas = starts + 2 * n;
    let ranges = deltas + 2 * n;
    // Premier segment dont la fin est ≥ c.
    let (mut lo, mut hi) = (0usize, n);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if u16_at(t, ends + 2 * mid)? < c {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let i = lo;
    if i >= n {
        return None;
    }
    let start = u16_at(t, starts + 2 * i)?;
    if c < start {
        return None;
    }
    let delta = u16_at(t, deltas + 2 * i)?;
    let ro_at = ranges + 2 * i;
    let ro = usize::from(u16_at(t, ro_at)?);
    if ro == 0 {
        return Some(c.wrapping_add(delta));
    }
    let at = ro_at + ro + 2 * usize::from(c - start);
    let g = u16_at(t, at)?;
    if g == 0 {
        return None;
    }
    Some(g.wrapping_add(delta))
}

fn format12_lookup(g: &[u8], c: u32) -> Option<u16> {
    let n = g.len() / 12;
    // Premier groupe dont la fin est ≥ c.
    let (mut lo, mut hi) = (0usize, n);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if u32_at(g, mid * 12 + 4)? < c {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    // Après le dernier groupe, la lecture sort de la tranche : `None`.
    let at = lo * 12;
    let start = u32_at(g, at)?;
    if c < start {
        return None;
    }
    let gid = u32_at(g, at + 8)?.checked_add(c - start)?;
    u16::try_from(gid).ok()
}
