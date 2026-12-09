//! Polices variables : axes (`fvar`), normalisation et carte des
//! segments (`avar`), écarts des points (`gvar` : tuples embarqués ou
//! partagés, régions intermédiaires, points partagés ou propres,
//! interpolation des points non touchés, points fantômes), écarts
//! d'avance (`HVAR`, magasin de variations d'éléments).
//!
//! Les coordonnées normalisées sont en F2Dot14 ; les produits et sommes
//! d'écarts en 16.16 (i64), arrondis au plus proche (moitié vers le
//! haut) une seule fois, sur la coordonnée finale, comme une instance
//! statique. Non lus : `MVAR` (métriques verticales), variations du GPOS
//! (crénage, points d'attache), `cvar`.

#![expect(
    clippy::arithmetic_side_effects,
    reason = "décalages formés de valeurs lues sur 16 ou 32 bits (< 2³⁶) sur une cible de 64 bits (vérifié dans lib.rs) ; calcul en i64 de valeurs lues sur 16 bits fois 2¹⁶ (< 2³³), produits de deux telles valeurs < 2⁶², produits d'écarts déjà vérifiés par checked_mul"
)]

use alloc::vec;
use alloc::vec::Vec;

use crate::read::{i16_at, sub, u8_at, u16_at, u32_at};
use crate::{Axis, FontError};

/// Nombre maximal d'axes pris en charge ; au-delà, la police est lue
/// comme statique.
pub const MAX_AXES: usize = 8;

/// 1,0 en F2Dot14.
const F2_ONE: i32 = 1 << 14;

/// 1,0 en 16.16.
const ONE: i64 = 1 << 16;

/// Tables de variation vérifiées en tête.
#[derive(Clone, Copy, Debug)]
pub struct Var<'a> {
    fvar: &'a [u8],
    axes_at: usize,
    axis_size: usize,
    axis_count: usize,
    avar: Option<&'a [u8]>,
    gvar: Option<Gvar<'a>>,
    hvar: Option<&'a [u8]>,
}

#[derive(Clone, Copy, Debug)]
struct Gvar<'a> {
    data: &'a [u8],
    shared_at: usize,
    shared_count: usize,
    glyph_count: usize,
    long: bool,
    array_at: usize,
}

/// Arrondi au plus proche, moitié vers le haut.
fn div_round(num: i64, den: i64) -> i64 {
    if den == 0 {
        return 0;
    }
    let (n, d) = if den < 0 { (-num, -den) } else { (num, den) };
    (2 * n + d).div_euclid(2 * d)
}

fn fixed_at(d: &[u8], at: usize) -> Option<i64> {
    Some(i64::from(u32_at(d, at)?.cast_signed()))
}

impl<'a> Var<'a> {
    /// `None` si `fvar` manque ou est incohérente.
    pub fn new(
        fvar: Option<&'a [u8]>,
        avar: Option<&'a [u8]>,
        gvar: Option<&'a [u8]>,
        hvar: Option<&'a [u8]>,
    ) -> Option<Self> {
        let f = fvar?;
        if u16_at(f, 0)? != 1 {
            return None;
        }
        let axes_at = usize::from(u16_at(f, 4)?);
        let axis_count = usize::from(u16_at(f, 8)?);
        let axis_size = usize::from(u16_at(f, 10)?);
        if axis_count == 0 || axis_count > MAX_AXES || axis_size < 20 {
            return None;
        }
        sub(f, axes_at, axis_count * axis_size)?;
        let mut v = Self {
            fvar: f,
            axes_at,
            axis_size,
            axis_count,
            avar: avar.filter(|a| {
                u16_at(a, 0) == Some(1) && u16_at(a, 6).map(usize::from) == Some(axis_count)
            }),
            gvar: None,
            hvar: hvar.filter(|h| u16_at(h, 0) == Some(1)),
        };
        // Un axe incohérent (min > défaut > max) rend la police statique.
        for i in 0..axis_count {
            let (min, def, max) = v.axis_fixed(i)?;
            if min > def || def > max {
                return None;
            }
        }
        v.gvar = gvar.and_then(|g| Gvar::new(g, axis_count));
        Some(v)
    }

    pub const fn axis_count(&self) -> usize {
        self.axis_count
    }

    fn axis_fixed(&self, i: usize) -> Option<(i64, i64, i64)> {
        let at = self.axes_at + i * self.axis_size;
        Some((
            fixed_at(self.fvar, at + 4)?,
            fixed_at(self.fvar, at + 8)?,
            fixed_at(self.fvar, at + 12)?,
        ))
    }

    fn axis_tag(&self, i: usize) -> Option<[u8; 4]> {
        sub(self.fvar, self.axes_at + i * self.axis_size, 4)?
            .try_into()
            .ok()
    }

    /// Axes, valeurs ramenées à l'entier inférieur.
    pub fn axes(&self) -> Vec<Axis> {
        (0..self.axis_count)
            .filter_map(|i| {
                let (min, def, max) = self.axis_fixed(i)?;
                let int = |v: i64| i32::try_from(v >> 16).unwrap_or(0);
                Some(Axis {
                    tag: self.axis_tag(i)?,
                    min: int(min),
                    default: int(def),
                    max: int(max),
                })
            })
            .collect()
    }

    /// Coordonnée normalisée de l'axe `tag` à la valeur `value`, ou
    /// `None` si l'axe n'existe pas.
    pub fn normalize(&self, tag: [u8; 4], value: i32) -> Option<(usize, i16)> {
        let i = (0..self.axis_count).find(|&i| self.axis_tag(i) == Some(tag))?;
        let (min, def, max) = self.axis_fixed(i)?;
        // Hors des bornes de l'axe : la coordonnée normalisée est ramenée
        // à [−1, 1] plus bas.
        let v = i64::from(value) << 16;
        let n = match v.cmp(&def) {
            core::cmp::Ordering::Less => div_round((v - def) * i64::from(F2_ONE), def - min),
            core::cmp::Ordering::Greater => div_round((v - def) * i64::from(F2_ONE), max - def),
            core::cmp::Ordering::Equal => 0,
        };
        let n = self
            .avar_map(i, n)
            .clamp(-i64::from(F2_ONE), i64::from(F2_ONE));
        Some((i, i16::try_from(n).unwrap_or(0)))
    }

    /// Carte des segments de l'axe `axis` (linéaire par morceaux).
    fn avar_map(&self, axis: usize, n: i64) -> i64 {
        let Some(a) = self.avar else {
            return n;
        };
        let mut at = 8usize;
        for _ in 0..axis {
            let Some(c) = u16_at(a, at) else {
                return n;
            };
            at += 2 + 4 * usize::from(c);
        }
        let Some(count) = u16_at(a, at).map(usize::from) else {
            return n;
        };
        let pair = |k: usize| -> Option<(i64, i64)> {
            Some((
                i64::from(i16_at(a, at + 2 + 4 * k)?),
                i64::from(i16_at(a, at + 4 + 4 * k)?),
            ))
        };
        if count == 0 {
            return n;
        }
        let (Some(first), Some(last)) = (pair(0), pair(count - 1)) else {
            return n;
        };
        if n <= first.0 {
            return n + first.1 - first.0;
        }
        if n >= last.0 {
            return n + last.1 - last.0;
        }
        for k in 1..count {
            let (Some(lo), Some(hi)) = (pair(k - 1), pair(k)) else {
                return n;
            };
            if n == hi.0 {
                return hi.1;
            }
            if n < hi.0 {
                if hi.0 <= lo.0 {
                    return n;
                }
                return lo.1 + div_round((n - lo.0) * (hi.1 - lo.1), hi.0 - lo.0);
            }
        }
        n
    }

    /// Écarts (16.16) des `n` points du glyphe `gid` (fantômes compris :
    /// les quatre derniers) ; `orig` donne leurs coordonnées et `ends` les
    /// fins des contours, pour l'interpolation.
    pub fn glyph_deltas(
        &self,
        coords: &[i16],
        gid: u16,
        orig: &[(i32, i32)],
        ends: &[usize],
        work: &mut usize,
    ) -> Result<Vec<(i64, i64)>, FontError> {
        let n = orig.len();
        let mut out = vec![(0i64, 0i64); n];
        if let Some(g) = &self.gvar {
            g.deltas(coords, gid, orig, ends, work, &mut out)?;
        }
        Ok(out)
    }

    pub const fn has_gvar(&self) -> bool {
        self.gvar.is_some()
    }

    /// Facteurs (16.16) de toutes les régions de `HVAR` aux coordonnées
    /// `coords`, calculés une fois par instance : régions × axes pas, tous
    /// lus dans la police. `None` si la liste de régions n'a pas autant
    /// d'axes que `fvar` (la spécification l'exige ; la table est alors
    /// ignorée).
    pub fn hvar_scalars(&self, coords: &[i16]) -> Option<Vec<i64>> {
        let h = self.hvar?;
        let store = usize::try_from(u32_at(h, 4)?).ok()?;
        self.store_scalars(h, store, coords)
    }

    /// Facteurs (16.16) des régions du magasin de variations d'éléments
    /// placé en `store` dans la table `h` (`HVAR`, `GDEF`), aux
    /// coordonnées `coords` : régions × axes pas. `None` si la liste de
    /// régions n'a pas autant d'axes que `fvar`.
    pub fn store_scalars(&self, h: &[u8], store: usize, coords: &[i16]) -> Option<Vec<i64>> {
        if store == 0 || u16_at(h, store)? != 1 {
            return None;
        }
        let regions = store.checked_add(usize::try_from(u32_at(h, store + 2)?).ok()?)?;
        let axes = usize::from(u16_at(h, regions)?);
        let count = usize::from(u16_at(h, regions + 2)?);
        if axes != self.axis_count || axes != coords.len() {
            return None;
        }
        sub(h, regions + 4, count.checked_mul(axes)?.checked_mul(6)?)?;
        let mut out = Vec::with_capacity(count);
        for r in 0..count {
            let base = regions + 4 + r * axes * 6;
            out.push(region_scalar(coords, axes, |i| {
                let a = base + i * 6;
                Some((
                    i32::from(i16_at(h, a)?),
                    i32::from(i16_at(h, a + 2)?),
                    i32::from(i16_at(h, a + 4)?),
                ))
            }));
        }
        Some(out)
    }

    /// Élément du magasin de `HVAR` du glyphe `gid` : (externe, interne,
    /// nombre de régions de sa ligne).
    pub fn hvar_item(&self, gid: u16) -> Option<(usize, usize, usize)> {
        let h = self.hvar?;
        let store = usize::try_from(u32_at(h, 4)?).ok()?;
        let map = usize::try_from(u32_at(h, 8)?).ok()?;
        let (outer, inner) = if map == 0 {
            (0usize, usize::from(gid))
        } else {
            delta_set_index(h, map, gid)?
        };
        if outer >= usize::from(u16_at(h, store + 6)?) {
            return None;
        }
        let ivd = store.checked_add(usize::try_from(u32_at(h, store + 8 + 4 * outer)?).ok()?)?;
        Some((outer, inner, usize::from(u16_at(h, ivd + 4)?)))
    }

    /// Écart d'avance (16.16) de l'élément (`outer`, `inner`), avec les
    /// facteurs de [`Var::hvar_scalars`] : un pas par région de la ligne,
    /// au plus une par région de la liste.
    pub fn hvar_item_delta(&self, outer: usize, inner: usize, scalars: &[i64]) -> Option<i64> {
        let h = self.hvar?;
        let store = usize::try_from(u32_at(h, 4)?).ok()?;
        item_delta(h, store, outer, inner, scalars)
    }
}

/// Écart (16.16) de l'élément (`outer`, `inner`) du magasin placé en
/// `store` dans `h`, facteurs de [`Var::store_scalars`] donnés.
pub fn store_delta(
    h: &[u8],
    store: usize,
    outer: usize,
    inner: usize,
    scalars: &[i64],
) -> Option<i64> {
    item_delta(h, store, outer, inner, scalars)
}

/// Magasin de variations de `GDEF` (version 1.3 et plus) : son décalage.
pub fn gdef_store(gdef: &[u8]) -> Option<usize> {
    if u16_at(gdef, 0)? != 1 || u16_at(gdef, 2)? < 3 {
        return None;
    }
    let at = usize::try_from(u32_at(gdef, 14)?).ok()?;
    (at != 0).then_some(at)
}

/// Entrée de la table de correspondance (formats 0 et 1).
fn delta_set_index(h: &[u8], at: usize, gid: u16) -> Option<(usize, usize)> {
    let format = u8_at(h, at)?;
    let entry = u8_at(h, at + 1)?;
    let (count, data) = match format {
        0 => (usize::from(u16_at(h, at + 2)?), at + 4),
        1 => (usize::try_from(u32_at(h, at + 2)?).ok()?, at + 6),
        _ => return None,
    };
    if count == 0 {
        return None;
    }
    let size = usize::from((entry >> 4) & 3) + 1;
    let inner_bits = u32::from(entry & 0xF) + 1;
    let i = usize::from(gid).min(count - 1);
    let bytes = sub(h, data + i * size, size)?;
    let v = bytes.iter().fold(0u32, |a, &b| (a << 8) | u32::from(b));
    let outer = usize::try_from(v >> inner_bits).ok()?;
    let inner = usize::try_from(v & ((1u32 << inner_bits) - 1)).ok()?;
    Some((outer, inner))
}

/// Facteur (16.16) d'une région sur un axe ; `None` : facteur nul.
fn axis_scalar(coord: i32, start: i32, peak: i32, end: i32) -> Option<i64> {
    if peak == 0 || start > peak || peak > end || (start < 0 && end > 0) || coord == peak {
        return Some(ONE);
    }
    if coord <= start || end <= coord {
        return None;
    }
    let (c, s, p, e) = (
        i64::from(coord),
        i64::from(start),
        i64::from(peak),
        i64::from(end),
    );
    Some(if coord < peak {
        div_round((c - s) * ONE, p - s)
    } else {
        div_round((e - c) * ONE, e - p)
    })
}

/// Produit des facteurs d'axes (16.16) ; 0 dès qu'un axe est hors région.
fn region_scalar(
    coords: &[i16],
    axes: usize,
    region: impl Fn(usize) -> Option<(i32, i32, i32)>,
) -> i64 {
    let mut s = ONE;
    for i in 0..axes {
        let c = coords.get(i).map_or(0, |&v| i32::from(v));
        let Some((start, peak, end)) = region(i) else {
            return 0;
        };
        match axis_scalar(c, start, peak, end) {
            Some(f) => s = div_round(s * f, ONE),
            None => return 0,
        }
    }
    s
}

/// Écart d'un élément du magasin de variations (16.16), facteurs de
/// régions donnés : une ligne a au plus autant de références que la liste
/// a de régions.
fn item_delta(h: &[u8], store: usize, outer: usize, inner: usize, scalars: &[i64]) -> Option<i64> {
    if u16_at(h, store)? != 1 {
        return None;
    }
    if outer >= usize::from(u16_at(h, store + 6)?) {
        return None;
    }
    let ivd = store.checked_add(usize::try_from(u32_at(h, store + 8 + 4 * outer)?).ok()?)?;
    let items = usize::from(u16_at(h, ivd)?);
    let words = u16_at(h, ivd + 2)?;
    let long = words & 0x8000 != 0;
    let word_count = usize::from(words & 0x7FFF);
    let rc = usize::from(u16_at(h, ivd + 4)?);
    if inner >= items || word_count > rc || rc > scalars.len() {
        return None;
    }
    let (wide, narrow) = if long { (4, 2) } else { (2, 1) };
    let row_size = word_count * wide + (rc - word_count) * narrow;
    let row = ivd + 6 + 2 * rc + inner * row_size;
    let mut total = 0i64;
    let mut at = row;
    for k in 0..rc {
        let size = if k < word_count { wide } else { narrow };
        let d = match size {
            4 => i64::from(u32_at(h, at)?.cast_signed()),
            2 => i64::from(i16_at(h, at)?),
            _ => i64::from(u8_at(h, at)?.cast_signed()),
        };
        at += size;
        let s = *scalars.get(usize::from(u16_at(h, ivd + 6 + 2 * k)?))?;
        total = total.checked_add(d.checked_mul(s)?)?;
    }
    Some(total)
}

/// Lecteur séquentiel borné.
struct Cursor<'d> {
    d: &'d [u8],
    at: usize,
}

impl Cursor<'_> {
    fn u8(&mut self) -> Result<u8, FontError> {
        let v = u8_at(self.d, self.at).ok_or(FontError::BadGlyph)?;
        self.at += 1;
        Ok(v)
    }
    fn u16(&mut self) -> Result<u16, FontError> {
        let v = u16_at(self.d, self.at).ok_or(FontError::BadGlyph)?;
        self.at += 2;
        Ok(v)
    }

    /// Numéros de points compactés ; `None` : tous les points.
    fn points(&mut self, limit: usize) -> Result<Option<Vec<u16>>, FontError> {
        let first = self.u8()?;
        let count = if first & 0x80 != 0 {
            (usize::from(first & 0x7F) << 8) | usize::from(self.u8()?)
        } else {
            usize::from(first)
        };
        if count == 0 {
            return Ok(None);
        }
        if count > limit {
            return Err(FontError::BadGlyph);
        }
        let mut out = Vec::with_capacity(count);
        let mut p = 0u16;
        while out.len() < count {
            let c = self.u8()?;
            let run = usize::from(c & 0x7F) + 1;
            for _ in 0..run.min(count - out.len()) {
                let d = if c & 0x80 != 0 {
                    self.u16()?
                } else {
                    u16::from(self.u8()?)
                };
                p = p.wrapping_add(d);
                out.push(p);
            }
        }
        Ok(Some(out))
    }

    /// `count` écarts compactés.
    fn deltas(&mut self, count: usize) -> Result<Vec<i32>, FontError> {
        let mut out = Vec::with_capacity(count);
        while out.len() < count {
            let c = self.u8()?;
            let run = usize::from(c & 0x3F) + 1;
            for _ in 0..run.min(count - out.len()) {
                let d = if c & 0x80 != 0 {
                    0
                } else if c & 0x40 != 0 {
                    i32::from(self.u16()?.cast_signed())
                } else {
                    i32::from(self.u8()?.cast_signed())
                };
                out.push(d);
            }
        }
        Ok(out)
    }
}

impl<'a> Gvar<'a> {
    fn new(g: &'a [u8], axes: usize) -> Option<Self> {
        if u16_at(g, 0)? != 1 || usize::from(u16_at(g, 4)?) != axes {
            return None;
        }
        let shared_count = usize::from(u16_at(g, 6)?);
        let shared_at = usize::try_from(u32_at(g, 8)?).ok()?;
        let glyph_count = usize::from(u16_at(g, 12)?);
        let long = u16_at(g, 14)? & 1 != 0;
        let array_at = usize::try_from(u32_at(g, 16)?).ok()?;
        sub(g, shared_at, shared_count * axes * 2)?;
        sub(g, 20, (glyph_count + 1) * if long { 4 } else { 2 })?;
        Some(Self {
            data: g,
            shared_at,
            shared_count,
            glyph_count,
            long,
            array_at,
        })
    }

    fn offset(&self, i: usize) -> Option<usize> {
        if self.long {
            usize::try_from(u32_at(self.data, 20 + 4 * i)?).ok()
        } else {
            Some(2 * usize::from(u16_at(self.data, 20 + 2 * i)?))
        }
    }

    fn deltas(
        &self,
        coords: &[i16],
        gid: u16,
        orig: &[(i32, i32)],
        ends: &[usize],
        work: &mut usize,
        out: &mut [(i64, i64)],
    ) -> Result<(), FontError> {
        let bad = FontError::BadGlyph;
        let g = usize::from(gid);
        if g >= self.glyph_count || coords.iter().all(|&c| c == 0) {
            return Ok(());
        }
        let (from, to) = (self.offset(g).ok_or(bad)?, self.offset(g + 1).ok_or(bad)?);
        if to <= from {
            return Ok(());
        }
        let start = self.array_at.checked_add(from).ok_or(bad)?;
        let d = sub(self.data, start, to - from).ok_or(bad)?;
        let axes = coords.len();
        let n = orig.len();
        let head = u16_at(d, 0).ok_or(bad)?;
        let count = usize::from(head & 0x0FFF);
        let mut data = Cursor {
            d,
            at: usize::from(u16_at(d, 2).ok_or(bad)?),
        };
        let shared_points = if head & 0x8000 != 0 {
            data.points(n)?
        } else {
            None
        };
        let mut h = 4usize;
        for _ in 0..count {
            *work = work.checked_sub(n.max(1)).ok_or(FontError::TooComplex)?;
            let size = usize::from(u16_at(d, h).ok_or(bad)?);
            let index = u16_at(d, h + 2).ok_or(bad)?;
            h += 4;
            let peak_at = if index & 0x8000 != 0 {
                let p = h;
                h += 2 * axes;
                Some((d, p))
            } else {
                let i = usize::from(index & 0x0FFF);
                (i < self.shared_count).then_some((self.data, self.shared_at + 2 * axes * i))
            };
            let inter_at = if index & 0x4000 != 0 {
                let p = h;
                h += 4 * axes;
                Some(p)
            } else {
                None
            };
            let tuple_end = data.at.checked_add(size).ok_or(bad)?;
            let Some((pd, pa)) = peak_at else {
                data.at = tuple_end;
                continue;
            };
            let scalar = region_scalar(coords, axes, |i| {
                let peak = i32::from(i16_at(pd, pa + 2 * i)?);
                Some(match inter_at {
                    Some(ia) => (
                        i32::from(i16_at(d, ia + 2 * i)?),
                        peak,
                        i32::from(i16_at(d, ia + 2 * (axes + i))?),
                    ),
                    None => (peak.min(0), peak, peak.max(0)),
                })
            });
            if scalar == 0 {
                data.at = tuple_end;
                continue;
            }
            let mut tuple = Cursor {
                d: sub(d, data.at, size).ok_or(bad)?,
                at: 0,
            };
            data.at = tuple_end;
            let points = if index & 0x2000 != 0 {
                tuple.points(n)?
            } else {
                shared_points.clone()
            };
            let m = points.as_ref().map_or(n, Vec::len);
            let dx = tuple.deltas(m)?;
            let dy = tuple.deltas(m)?;
            let raw = match points {
                None => dx
                    .iter()
                    .zip(&dy)
                    .map(|(&x, &y)| Some((i64::from(x) * ONE, i64::from(y) * ONE)))
                    .collect(),
                Some(pts) => {
                    let mut touched: Vec<Option<(i64, i64)>> = vec![None; n];
                    for ((&p, &x), &y) in pts.iter().zip(&dx).zip(&dy) {
                        if let Some(t) = touched.get_mut(usize::from(p)) {
                            *t = Some((i64::from(x) * ONE, i64::from(y) * ONE));
                        }
                    }
                    iup(orig, ends, &mut touched);
                    touched
                }
            };
            for (o, r) in out.iter_mut().zip(raw) {
                if let Some((x, y)) = r {
                    o.0 = o.0.saturating_add(div_round(x * scalar, ONE));
                    o.1 = o.1.saturating_add(div_round(y * scalar, ONE));
                }
            }
        }
        Ok(())
    }
}

/// Interpole les points non touchés de chaque contour (écarts 16.16).
fn iup(orig: &[(i32, i32)], ends: &[usize], d: &mut [Option<(i64, i64)>]) {
    let mut start = 0usize;
    for &end in ends {
        if end < start || end >= d.len() || end >= orig.len() {
            return;
        }
        let range = start..=end;
        let touched: Vec<usize> = range
            .clone()
            .filter(|&i| d.get(i).is_some_and(Option::is_some))
            .collect();
        start = end + 1;
        let Some(&first) = touched.first() else {
            continue;
        };
        // Chaque paire de points touchés consécutifs (en boucle) encadre
        // les points qui les séparent ; un point touché seul s'encadre
        // lui-même et tout le contour le suit.
        for (k, &a) in touched.iter().enumerate() {
            let b = touched.get(k + 1).copied().unwrap_or(first);
            let mut i = a;
            loop {
                i = if i == end { *range.start() } else { i + 1 };
                if i == b {
                    break;
                }
                let v = interpolate(orig, d, a, b, i);
                if let Some(slot) = d.get_mut(i) {
                    *slot = v;
                }
            }
        }
    }
}

/// Écart du point `i` entre les points touchés `a` et `b`.
fn interpolate(
    orig: &[(i32, i32)],
    d: &[Option<(i64, i64)>],
    a: usize,
    b: usize,
    i: usize,
) -> Option<(i64, i64)> {
    let (pa, pb, p) = (orig.get(a)?, orig.get(b)?, orig.get(i)?);
    let (da, db) = (d.get(a).copied()??, d.get(b).copied()??);
    let axis = |x1: i32, x2: i32, d1: i64, d2: i64, x: i32| -> i64 {
        if x1 == x2 {
            return if d1 == d2 { d1 } else { 0 };
        }
        let (x1, x2, d1, d2) = if x1 > x2 {
            (x2, x1, d2, d1)
        } else {
            (x1, x2, d1, d2)
        };
        if x <= x1 {
            d1
        } else if x >= x2 {
            d2
        } else {
            d1 + div_round((d2 - d1) * i64::from(x - x1), i64::from(x2 - x1))
        }
    };
    Some((
        axis(pa.0, pb.0, da.0, db.0, p.0),
        axis(pa.1, pb.1, da.1, db.1, p.1),
    ))
}

/// Écart 16.16 → unités, au plus proche.
pub fn round_delta(v: i64) -> i64 {
    (v + ONE / 2).div_euclid(ONE)
}
