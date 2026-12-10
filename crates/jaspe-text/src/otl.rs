//! Structures communes des tables de mise en forme OpenType (GSUB, GPOS,
//! GDEF) : couvertures, classes, choix des fonctions par écriture,
//! recherches et leurs drapeaux. Toute lecture est bornée et rend `None`
//! plutôt que paniquer.

#![expect(
    clippy::arithmetic_side_effects,
    reason = "décalages formés de valeurs lues sur 16 ou 32 bits (quelques termes, < 2³⁶) : sans débordement sur une cible de 64 bits (vérifié dans lib.rs) ; `glyph - start` gardé par la recherche de plage"
)]

use alloc::vec::Vec;
use core::sync::atomic::{AtomicU8, Ordering};

use crate::read::{off16, sub, u16_at, u32_at};

/// Nombre maximal de recherches retenues pour un jeu de fonctions.
pub const MAX_LOOKUPS: usize = 128;

/// Nombre maximal de sous-tables lues par recherche.
pub const MAX_SUBTABLES: usize = 64;

/// Index de couverture de `glyph` (formats 1 et 2).
pub fn coverage(g: &[u8], at: usize, glyph: u16) -> Option<usize> {
    let n = usize::from(u16_at(g, at + 2)?);
    match u16_at(g, at)? {
        1 => crate::read::bsearch(n, u32::from(glyph), |i| {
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
pub fn range(g: &[u8], at: usize, n: usize, glyph: u16) -> Option<usize> {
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
pub fn class(g: &[u8], at: usize, glyph: u16) -> Option<u16> {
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

/// Classes de glyphes de GDEF.
pub const CLASS_BASE: u16 = 1;
/// Ligature.
pub const CLASS_LIGATURE: u16 = 2;
/// Marque.
pub const CLASS_MARK: u16 = 3;

/// Classe pas encore lue dans la mémoire des classes.
pub const UNKNOWN_CLASS: u8 = u8::MAX;

/// Table GDEF : classes de glyphes, classes d'attache des marques et jeux
/// de marques (version 1.2), avec une mémoire facultative des classes de
/// glyphes (une case par glyphe, [`UNKNOWN_CLASS`] tant qu'elle n'est pas
/// lue) : une recherche dans la table par glyphe distinct et par appel.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gdef<'a> {
    data: &'a [u8],
    glyph_classes: Option<usize>,
    attach_classes: Option<usize>,
    mark_sets: Option<usize>,
    memo: &'a [AtomicU8],
}

impl<'a> Gdef<'a> {
    pub fn new(data: Option<&'a [u8]>) -> Self {
        let Some(d) = data else {
            return Self::default();
        };
        let nz = |o: Option<usize>| o.filter(|&o| o != 0);
        let major = u16_at(d, 0);
        if major != Some(1) {
            return Self::default();
        }
        let minor = u16_at(d, 2).unwrap_or(0);
        Self {
            data: d,
            glyph_classes: nz(off16(d, 0, 4)),
            attach_classes: nz(off16(d, 0, 10)),
            mark_sets: if minor >= 2 {
                nz(off16(d, 0, 12))
            } else {
                None
            },
            memo: &[],
        }
    }

    /// La même table, qui garde les classes lues dans `memo` (indexée par
    /// glyphe ; les glyphes hors de `memo` sont lus à chaque fois).
    pub fn with_memo<'m>(self, memo: &'m [AtomicU8]) -> Gdef<'m>
    where
        'a: 'm,
    {
        Gdef { memo, ..self }
    }

    /// GDEF présente avec des classes de glyphes ?
    pub const fn has_classes(&self) -> bool {
        self.glyph_classes.is_some()
    }

    /// Classe du glyphe (0 : inconnue).
    pub fn glyph_class(&self, g: u16) -> u16 {
        let slot = self.memo.get(usize::from(g));
        if let Some(v) = slot.map(|m| m.load(Ordering::Relaxed))
            && v != UNKNOWN_CLASS
        {
            return u16::from(v);
        }
        let c = self
            .glyph_classes
            .and_then(|at| class(self.data, at, g))
            .unwrap_or(0);
        // Une classe hors de 0..255 n'est pas gardée : relue à chaque fois.
        if let (Some(s), Ok(v)) = (slot, u8::try_from(c))
            && v != UNKNOWN_CLASS
        {
            s.store(v, Ordering::Relaxed);
        }
        c
    }

    fn attach_class(&self, g: u16) -> u16 {
        self.attach_classes
            .and_then(|at| class(self.data, at, g))
            .unwrap_or(0)
    }

    fn in_mark_set(&self, set: u16, g: u16) -> bool {
        let Some(at) = self.mark_sets else {
            return false;
        };
        let d = self.data;
        let found = || -> Option<usize> {
            if u16_at(d, at)? != 1 || set >= u16_at(d, at + 2)? {
                return None;
            }
            let o = u32_at(d, at + 4 + 4 * usize::from(set))?;
            let cov = at.checked_add(usize::try_from(o).ok()?)?;
            coverage(d, cov, g)
        };
        found().is_some()
    }
}

/// Drapeaux d'une recherche.
const IGNORE_BASE: u16 = 0x0002;
const IGNORE_LIGATURES: u16 = 0x0004;
const IGNORE_MARKS: u16 = 0x0008;
const USE_MARK_SET: u16 = 0x0010;

/// Recherche lue : type réel (extensions résolues), drapeaux, jeu de
/// marques, sous-tables (décalages absolus dans la table).
#[derive(Clone, Debug)]
pub struct Lookup {
    pub kind: u16,
    pub flag: u16,
    pub mark_set: u16,
    pub subtables: Vec<usize>,
}

impl Lookup {
    /// Le glyphe est-il sauté par cette recherche ?
    pub fn skips(&self, gdef: &Gdef<'_>, g: u16) -> bool {
        match gdef.glyph_class(g) {
            CLASS_BASE => self.flag & IGNORE_BASE != 0,
            CLASS_LIGATURE => self.flag & IGNORE_LIGATURES != 0,
            CLASS_MARK => {
                if self.flag & IGNORE_MARKS != 0 {
                    return true;
                }
                if self.flag & USE_MARK_SET != 0 {
                    return !gdef.in_mark_set(self.mark_set, g);
                }
                let wanted = self.flag >> 8;
                wanted != 0 && gdef.attach_class(g) != wanted
            }
            _ => false,
        }
    }
}

/// Lit la recherche `index` ; `extension` est le type d'extension de la
/// table (7 pour GSUB, 9 pour GPOS).
pub fn lookup(t: &[u8], index: u16, extension: u16) -> Option<Lookup> {
    let list = off16(t, 0, 8)?;
    if index >= u16_at(t, list)? {
        return None;
    }
    let l = off16(t, list, list + 2 + 2 * usize::from(index))?;
    let declared = u16_at(t, l)?;
    let flag = u16_at(t, l + 2)?;
    let n = usize::from(u16_at(t, l + 4)?);
    let mark_set = if flag & USE_MARK_SET != 0 {
        u16_at(t, l + 6 + 2 * n)?
    } else {
        0
    };
    let mut kind = declared;
    let mut subtables = Vec::new();
    for j in 0..n.min(MAX_SUBTABLES) {
        let mut s = off16(t, l, l + 6 + 2 * j)?;
        if declared == extension {
            // Extension : format 1, type réel (le même pour toutes les
            // sous-tables), décalage 32 bits.
            let real = u16_at(t, s + 2)?;
            if u16_at(t, s)? != 1 || real == extension || (j > 0 && real != kind) {
                return None;
            }
            kind = real;
            s = s.checked_add(usize::try_from(u32_at(t, s + 4)?).ok()?)?;
        }
        subtables.push(s);
    }
    Some(Lookup {
        kind,
        flag,
        mark_set,
        subtables,
    })
}

/// Recherches des fonctions `features` pour l'écriture `script` (sinon
/// `DFLT`, sinon la première), système de langue par défaut, fonction
/// obligatoire comprise ; triées dans l'ordre de la liste, sans doublon.
pub fn feature_lookups(t: &[u8], script: [u8; 4], features: &[[u8; 4]]) -> Option<Vec<u16>> {
    if u16_at(t, 0)? != 1 {
        return None;
    }
    let scripts = off16(t, 0, 4)?;
    let feats = off16(t, 0, 6)?;
    let ns = usize::from(u16_at(t, scripts)?);
    let tag_at = |i: usize| sub(t, scripts + 2 + 6 * i, 4);
    let pick = (0..ns)
        .find(|&i| tag_at(i) == Some(&script[..]))
        .or_else(|| (0..ns).find(|&i| tag_at(i) == Some(&b"DFLT"[..])))
        .or(if ns > 0 { Some(0) } else { None })?;
    let s = off16(t, scripts, scripts + 2 + 6 * pick + 4)?;
    let lang = off16(t, s, s)?;
    if lang == s {
        return Some(Vec::new());
    }
    let required = u16_at(t, lang + 2)?;
    let n = usize::from(u16_at(t, lang + 4)?);
    let nf = u16_at(t, feats)?;
    let mut out = Vec::new();
    let take = |fi: u16, out: &mut Vec<u16>| -> Option<()> {
        if fi >= nf {
            return None;
        }
        let rec = feats + 2 + 6 * usize::from(fi);
        let tag = sub(t, rec, 4)?;
        if !features.iter().any(|f| f[..] == *tag) {
            return Some(());
        }
        let f = off16(t, feats, rec + 4)?;
        let count = usize::from(u16_at(t, f + 2)?);
        for j in 0..count {
            if out.len() >= MAX_LOOKUPS {
                break;
            }
            out.push(u16_at(t, f + 4 + 2 * j)?);
        }
        Some(())
    };
    if required != 0xFFFF {
        take(required, &mut out)?;
    }
    for i in 0..n {
        take(u16_at(t, lang + 6 + 2 * i)?, &mut out)?;
    }
    out.sort_unstable();
    out.dedup();
    Some(out)
}
