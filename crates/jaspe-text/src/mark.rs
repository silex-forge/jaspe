//! Attache des marques (GPOS) : marque sur base (type 4) et marque sur
//! marque (type 6), sous extension (9). Les points d'attache (tous
//! formats) sont lus pour leurs seules coordonnées ; les tables de
//! périphérique et les variations sont ignorées. Les marques sur
//! ligature (type 5) ne sont pas lues : le repli de la mise en forme
//! s'applique alors.

#![expect(
    clippy::arithmetic_side_effects,
    reason = "décalages formés de valeurs lues sur 16 bits (quelques termes, < 2³⁶) : sans débordement sur une cible de 64 bits (vérifié dans lib.rs)"
)]

use crate::otl::{CLASS_MARK, Gdef, coverage, lookup};
use crate::read::{i16_at, off16, u16_at};
use crate::work::Work;

/// Type d'extension de GPOS.
const EXTENSION: u16 = 9;

/// Attache d'une marque : son origine est celle du glyphe `base` décalée
/// de (`dx`, `dy`) unités de la police.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attach {
    pub base: usize,
    pub dx: i32,
    pub dy: i32,
}

fn anchor(t: &[u8], at: usize) -> Option<(i32, i32)> {
    Some((i32::from(i16_at(t, at + 2)?), i32::from(i16_at(t, at + 4)?)))
}

/// Point d'attache de la marque `mi` (classe, x, y).
fn mark_anchor(t: &[u8], array: usize, mi: usize) -> Option<(u16, (i32, i32))> {
    if mi >= usize::from(u16_at(t, array)?) {
        return None;
    }
    let rec = array + 2 + 4 * mi;
    let class = u16_at(t, rec)?;
    Some((class, anchor(t, off16(t, array, rec + 2)?)?))
}

/// Point d'attache de la base `bi` pour la classe `class` (absent si nul).
fn base_anchor(
    t: &[u8],
    array: usize,
    bi: usize,
    classes: usize,
    class: u16,
) -> Option<(i32, i32)> {
    let c = usize::from(class);
    if bi >= usize::from(u16_at(t, array)?) || c >= classes {
        return None;
    }
    let at = array + 2 + 2 * (bi * classes + c);
    if u16_at(t, at)? == 0 {
        return None;
    }
    anchor(t, off16(t, array, at)?)
}

/// Attache selon une sous-table (types 4 et 6, même disposition).
fn attach(t: &[u8], s: usize, mark: u16, base: u16) -> Option<(i32, i32)> {
    if u16_at(t, s)? != 1 {
        return None;
    }
    let mi = coverage(t, off16(t, s, s + 2)?, mark)?;
    let bi = coverage(t, off16(t, s, s + 4)?, base)?;
    let classes = usize::from(u16_at(t, s + 6)?);
    let (class, m) = mark_anchor(t, off16(t, s, s + 8)?, mi)?;
    let b = base_anchor(t, off16(t, s, s + 10)?, bi, classes, class)?;
    Some((b.0.checked_sub(m.0)?, b.1.checked_sub(m.1)?))
}

/// Applique les recherches de marques `lookups` à `glyphs` ; `is_mark`
/// dit si un glyphe est une marque (GDEF, sinon Unicode). Les attaches
/// trouvées sont écrites dans `out` (une recherche plus tardive
/// l'emporte). Une seule passe avant par recherche : la base d'une marque
/// est la dernière base vue (type 4), ou le dernier glyphe non sauté s'il
/// est une marque (type 6). Chaque glyphe coûte `1 + sous-tables` pas de
/// `work` ; au-delà du budget, les attaches s'arrêtent.
pub fn position(
    gpos: &[u8],
    gdef: &Gdef<'_>,
    lookups: &[u16],
    glyphs: &[u16],
    is_mark: &dyn Fn(usize) -> bool,
    out: &mut [Option<Attach>],
    work: &mut Work,
) {
    for &index in lookups {
        let Some(l) = lookup(gpos, index, EXTENSION) else {
            continue;
        };
        if l.kind != 4 && l.kind != 6 {
            continue;
        }
        // Dernière base, dernier glyphe non sauté (avant `i`).
        let mut last_base: Option<usize> = None;
        let mut last_kept: Option<usize> = None;
        for (i, &g) in glyphs.iter().enumerate() {
            if !work.spend(l.subtables.len().saturating_add(1)) {
                return;
            }
            let mark = is_mark(i);
            let skipped = l.skips(gdef, g);
            if mark && !skipped {
                let base = if l.kind == 4 {
                    last_base
                } else {
                    last_kept.filter(|&j| {
                        let jg = glyphs.get(j).copied().unwrap_or(0);
                        if gdef.has_classes() {
                            gdef.glyph_class(jg) == CLASS_MARK
                        } else {
                            is_mark(j)
                        }
                    })
                };
                if let Some(base) = base
                    && let Some(&bg) = glyphs.get(base)
                {
                    let found = l.subtables.iter().find_map(|&s| attach(gpos, s, g, bg));
                    if let (Some((dx, dy)), Some(slot)) = (found, out.get_mut(i)) {
                        *slot = Some(Attach { base, dx, dy });
                    }
                }
            }
            if !mark {
                last_base = Some(i);
            }
            if !skipped {
                last_kept = Some(i);
            }
        }
    }
}
