//! Contours `glyf` : glyphes simples (courbes quadratiques, points
//! implicites) et composites (décalages, échelles, matrices 2 × 2), à
//! profondeur et travail bornés.

#![expect(
    clippy::arithmetic_side_effects,
    reason = "décalages formés de valeurs lues sur 16 bits (< 2³⁶) sur une cible de 64 bits (vérifié dans lib.rs) ; coordonnées cumulées de ≤ 65 535 écarts de 16 bits (< 2³¹) ; matrices 2.14 calculées en i64"
)]

use alloc::vec::Vec;

use crate::read::{i16_at, sub, u8_at, u16_at};
use crate::var::{Var, round_delta};
use crate::{FontError, OutlineSink};

/// Instance variable : tables et coordonnées normalisées.
#[derive(Clone, Copy)]
pub struct VarCtx<'v, 'a> {
    pub var: &'v Var<'a>,
    pub coords: &'v [i16],
}

/// Points des quatre fantômes ajoutés aux points d'un glyphe.
const PHANTOMS: usize = 4;

/// Profondeur maximale d'emboîtement des composites.
pub const MAX_COMPOSITE_DEPTH: usize = 8;

/// Travail maximal d'un contour : points lus plus composants visités. Borne
/// l'explosion d'un composite qui répète des composants profonds.
pub const MAX_OUTLINE_WORK: usize = 1 << 16;

const ON_CURVE: u8 = 0x01;
const X_SHORT: u8 = 0x02;
const Y_SHORT: u8 = 0x04;
const REPEAT: u8 = 0x08;
const X_SAME: u8 = 0x10;
const Y_SAME: u8 = 0x20;

const ARG_WORDS: u16 = 0x0001;
const ARGS_XY: u16 = 0x0002;
const HAS_SCALE: u16 = 0x0008;
const MORE: u16 = 0x0020;
const HAS_XY_SCALE: u16 = 0x0040;
const HAS_2X2: u16 = 0x0080;

/// Transformation affine : matrice en 2.14, décalage en unités.
/// x' = a·x + c·y + e ; y' = b·x + d·y + f.
#[derive(Clone, Copy, Debug)]
pub struct Tf {
    a: i64,
    b: i64,
    c: i64,
    d: i64,
    e: i64,
    f: i64,
}

const ONE: i64 = 1 << 14;

impl Tf {
    pub const IDENTITY: Self = Self {
        a: ONE,
        b: 0,
        c: 0,
        d: ONE,
        e: 0,
        f: 0,
    };

    fn mul(p: i64, q: i64) -> i64 {
        (p * q + ONE / 2) >> 14
    }

    /// Composition `self ∘ child`.
    fn then(&self, child: &Self) -> Result<Self, FontError> {
        let t = Self {
            a: Self::mul(self.a, child.a) + Self::mul(self.c, child.b),
            b: Self::mul(self.b, child.a) + Self::mul(self.d, child.b),
            c: Self::mul(self.a, child.c) + Self::mul(self.c, child.d),
            d: Self::mul(self.b, child.c) + Self::mul(self.d, child.d),
            e: Self::mul(self.a, child.e) + Self::mul(self.c, child.f) + self.e,
            f: Self::mul(self.b, child.e) + Self::mul(self.d, child.f) + self.f,
        };
        // Bornes : coefficients et décalages restent petits (au plus 2⁴
        // en 2.14, ± 2²⁴ unités), les produits ne débordent donc jamais.
        let lim = 1i64 << 24;
        if [t.a, t.b, t.c, t.d].iter().any(|v| v.abs() > ONE << 4)
            || t.e.abs() > lim
            || t.f.abs() > lim
        {
            return Err(FontError::BadGlyph);
        }
        Ok(t)
    }

    fn apply(&self, x: i32, y: i32) -> (i64, i64) {
        let (x, y) = (i64::from(x), i64::from(y));
        (
            Self::mul(self.a, x) + Self::mul(self.c, y) + self.e,
            Self::mul(self.b, x) + Self::mul(self.d, y) + self.f,
        )
    }
}

/// Ce qu'[`emit`] envoie au puits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Emit {
    /// Les contours (`move_to`, `line_to`, `quad_to`, `close`).
    Contours,
    /// Les seuls points du glyphe, chacun par `move_to`, sans contour :
    /// pour un englobant (les milieux implicites d'un contour sont dans
    /// l'enveloppe de ses points), sans les parcourir.
    Points,
}

/// Émet le contour du glyphe `gid` transformé par `tf`.
#[allow(clippy::too_many_arguments)]
pub fn emit<'a>(
    glyph: &dyn Fn(u16) -> Result<&'a [u8], FontError>,
    gid: u16,
    tf: &Tf,
    depth: usize,
    work: &mut usize,
    var: Option<VarCtx<'_, '_>>,
    sink: &mut dyn OutlineSink,
    what: Emit,
) -> Result<(), FontError> {
    let d = glyph(gid)?;
    if d.is_empty() {
        return Ok(());
    }
    let n = i16_at(d, 0).ok_or(FontError::BadGlyph)?;
    if let Ok(contours) = usize::try_from(n) {
        return simple(d, gid, contours, tf, work, var, sink, what);
    }
    if depth >= MAX_COMPOSITE_DEPTH {
        return Err(FontError::TooDeep);
    }
    let mut parts = components(d, work)?;
    if let Some(v) = var {
        let orig: Vec<(i32, i32)> = parts
            .iter()
            .map(|p| (to_i32(p.1.e).unwrap_or(0), to_i32(p.1.f).unwrap_or(0)))
            .chain([(0, 0); PHANTOMS])
            .collect();
        let deltas = v.var.glyph_deltas(v.coords, gid, &orig, &[], work)?;
        for (p, dl) in parts.iter_mut().zip(deltas) {
            if p.2 {
                p.1.e += round_delta(dl.0);
                p.1.f += round_delta(dl.1);
            }
        }
    }
    for (child, local, _) in &parts {
        emit(
            glyph,
            *child,
            &tf.then(local)?,
            depth + 1,
            work,
            var,
            sink,
            what,
        )?;
    }
    Ok(())
}

/// Nombre de points d'un glyphe pour `gvar` (contours, ou un par
/// composant), fantômes non compris.
pub fn point_count(d: &[u8], work: &mut usize) -> Result<usize, FontError> {
    if d.is_empty() {
        return Ok(0);
    }
    let n = i16_at(d, 0).ok_or(FontError::BadGlyph)?;
    match usize::try_from(n) {
        Ok(0) => Ok(0),
        Ok(c) => Ok(usize::from(u16_at(d, 10 + 2 * (c - 1)).ok_or(FontError::BadGlyph)?) + 1),
        Err(_) => Ok(components(d, work)?.len()),
    }
}

/// Composants d'un composite : (glyphe, transformation locale, décalage
/// en x, y plutôt qu'en points appariés).
fn components(d: &[u8], work: &mut usize) -> Result<Vec<(u16, Tf, bool)>, FontError> {
    let bad = FontError::BadGlyph;
    let mut out = Vec::new();
    let mut at = 10usize;
    loop {
        *work = work.checked_sub(1).ok_or(FontError::TooComplex)?;
        let flags = u16_at(d, at).ok_or(bad)?;
        let child = u16_at(d, at + 2).ok_or(bad)?;
        at += 4;
        let (dx, dy) = if flags & ARG_WORDS != 0 {
            let v = (i16_at(d, at), i16_at(d, at + 2));
            at += 4;
            (i64::from(v.0.ok_or(bad)?), i64::from(v.1.ok_or(bad)?))
        } else {
            let v = (u8_at(d, at), u8_at(d, at + 1));
            at += 2;
            (
                i64::from(v.0.ok_or(bad)?.cast_signed()),
                i64::from(v.1.ok_or(bad)?.cast_signed()),
            )
        };
        // Sans ARGS_XY, les arguments désignent des points à faire
        // coïncider : non pris en charge, le composant reste en place.
        let (e, f) = if flags & ARGS_XY != 0 {
            (dx, dy)
        } else {
            (0, 0)
        };
        let mut local = Tf {
            e,
            f,
            ..Tf::IDENTITY
        };
        let f2 = |at: usize| i16_at(d, at).map(i64::from).ok_or(bad);
        if flags & HAS_SCALE != 0 {
            local.a = f2(at)?;
            local.d = local.a;
            at += 2;
        } else if flags & HAS_XY_SCALE != 0 {
            local.a = f2(at)?;
            local.d = f2(at + 2)?;
            at += 4;
        } else if flags & HAS_2X2 != 0 {
            local.a = f2(at)?;
            local.b = f2(at + 2)?;
            local.c = f2(at + 4)?;
            local.d = f2(at + 6)?;
            at += 8;
        }
        out.push((child, local, flags & ARGS_XY != 0));
        if flags & MORE == 0 {
            return Ok(out);
        }
    }
}

/// Glyphe simple : points décodés puis contours (ou points) émis.
#[allow(clippy::too_many_arguments)]
fn simple(
    d: &[u8],
    gid: u16,
    contours: usize,
    tf: &Tf,
    work: &mut usize,
    var: Option<VarCtx<'_, '_>>,
    sink: &mut dyn OutlineSink,
    what: Emit,
) -> Result<(), FontError> {
    let bad = FontError::BadGlyph;
    if contours == 0 {
        return Ok(());
    }
    let mut ends = Vec::with_capacity(contours.min(d.len() / 2));
    let mut prev: Option<u16> = None;
    for i in 0..contours {
        let e = u16_at(d, 10 + 2 * i).ok_or(bad)?;
        if prev.is_some_and(|p| e <= p) {
            return Err(bad);
        }
        prev = Some(e);
        ends.push(usize::from(e));
    }
    let n = ends.last().map_or(0, |e| e + 1);
    *work = work.checked_sub(n).ok_or(FontError::TooComplex)?;
    let ins = 10 + 2 * contours;
    let mut at = ins + 2 + usize::from(u16_at(d, ins).ok_or(bad)?);
    // Drapeaux, avec répétitions.
    let mut flags = Vec::with_capacity(n);
    while flags.len() < n {
        let f = u8_at(d, at).ok_or(bad)?;
        at += 1;
        let mut count = 1usize;
        if f & REPEAT != 0 {
            count += usize::from(u8_at(d, at).ok_or(bad)?);
            at += 1;
        }
        for _ in 0..count.min(n - flags.len()) {
            flags.push(f);
        }
    }
    let mut raw: Vec<(i32, i32)> = Vec::with_capacity(n + PHANTOMS);
    let mut v = 0i32;
    for &f in &flags {
        v = v
            .checked_add(coord(d, &mut at, f, X_SHORT, X_SAME)?)
            .ok_or(bad)?;
        raw.push((v, 0));
    }
    v = 0;
    for (p, &f) in raw.iter_mut().zip(&flags) {
        v = v
            .checked_add(coord(d, &mut at, f, Y_SHORT, Y_SAME)?)
            .ok_or(bad)?;
        p.1 = v;
    }
    if let Some(var) = var {
        raw.extend([(0, 0); PHANTOMS]);
        let deltas = var.var.glyph_deltas(var.coords, gid, &raw, &ends, work)?;
        raw.truncate(n);
        for (p, dl) in raw.iter_mut().zip(deltas) {
            p.0 = to_i32(i64::from(p.0) + round_delta(dl.0))?;
            p.1 = to_i32(i64::from(p.1) + round_delta(dl.1))?;
        }
    }
    if what == Emit::Points {
        // Chaque point est émis par un contour (sur la courbe, contrôle
        // ou départ) : mêmes points, mêmes erreurs de conversion.
        for &(x, y) in &raw {
            let (tx, ty) = tf.apply(x, y);
            sink.move_to(to_i32(tx)?, to_i32(ty)?);
        }
        return Ok(());
    }
    let mut pts: Vec<(i64, i64, bool)> = Vec::with_capacity(n);
    for (&f, &(x, y)) in flags.iter().zip(&raw) {
        let (tx, ty) = tf.apply(x, y);
        pts.push((tx, ty, f & ON_CURVE != 0));
    }
    let mut start = 0usize;
    for &end in &ends {
        let c = sub_slice(&pts, start, end + 1).ok_or(bad)?;
        contour(c, sink)?;
        start = end + 1;
    }
    Ok(())
}

fn sub_slice<T>(v: &[T], from: usize, to: usize) -> Option<&[T]> {
    v.get(from..to)
}

/// Une coordonnée relative : octet signé par `SAME`, mot, ou zéro.
fn coord(d: &[u8], at: &mut usize, f: u8, short: u8, same: u8) -> Result<i32, FontError> {
    let bad = FontError::BadGlyph;
    if f & short != 0 {
        let b = i32::from(u8_at(d, *at).ok_or(bad)?);
        *at += 1;
        Ok(if f & same != 0 { b } else { -b })
    } else if f & same != 0 {
        Ok(0)
    } else {
        let w = i16_at(d, *at).ok_or(bad)?;
        *at += 2;
        Ok(i32::from(w))
    }
}

fn to_i32(v: i64) -> Result<i32, FontError> {
    i32::try_from(v).map_err(|_| FontError::BadGlyph)
}

fn mid(p: (i64, i64), q: (i64, i64)) -> (i64, i64) {
    ((p.0 + q.0).div_euclid(2), (p.1 + q.1).div_euclid(2))
}

/// Émet un contour quadratique : deux points hors courbe consécutifs ont
/// pour point de passage implicite leur milieu.
fn contour(c: &[(i64, i64, bool)], sink: &mut dyn OutlineSink) -> Result<(), FontError> {
    let (Some(&first), Some(&last)) = (c.first(), c.last()) else {
        return Ok(());
    };
    let p = |q: (i64, i64, bool)| (q.0, q.1);
    // Point de départ et points à parcourir ensuite.
    let (start, rest) = if first.2 {
        (p(first), c.get(1..).unwrap_or_default())
    } else if last.2 {
        (p(last), c.get(..c.len() - 1).unwrap_or_default())
    } else {
        (mid(p(last), p(first)), c)
    };
    sink.move_to(to_i32(start.0)?, to_i32(start.1)?);
    let mut cur = start;
    let mut ctrl: Option<(i64, i64)> = None;
    let quad =
        |sink: &mut dyn OutlineSink, k: (i64, i64), to: (i64, i64)| -> Result<(), FontError> {
            sink.quad_to(to_i32(k.0)?, to_i32(k.1)?, to_i32(to.0)?, to_i32(to.1)?);
            Ok(())
        };
    for &q in rest {
        let pt = p(q);
        match (q.2, ctrl) {
            (true, Some(k)) => {
                quad(sink, k, pt)?;
                ctrl = None;
                cur = pt;
            }
            (true, None) => {
                sink.line_to(to_i32(pt.0)?, to_i32(pt.1)?);
                cur = pt;
            }
            (false, Some(k)) => {
                let m = mid(k, pt);
                quad(sink, k, m)?;
                ctrl = Some(pt);
                cur = m;
            }
            (false, None) => ctrl = Some(pt),
        }
    }
    match ctrl {
        Some(k) => quad(sink, k, start)?,
        None if cur != start => sink.line_to(to_i32(start.0)?, to_i32(start.1)?),
        None => {}
    }
    sink.close();
    Ok(())
}

/// Tranche de glyphe vérifiée.
pub fn slice(glyf: &[u8], from: usize, to: usize) -> Result<&[u8], FontError> {
    if to < from {
        return Err(FontError::BadTable);
    }
    sub(glyf, from, to - from).ok_or(FontError::BadTable)
}
