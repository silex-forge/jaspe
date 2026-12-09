//! Géométrie : le crayon (`Pen`) qui transforme, borne, aplatit et marque
//! les sommets, et la lecture des données de chemin (`d`).

use alloc::vec::Vec;

use jaspe_geom::{Fixed, PointF};
use jaspe_raster::{flatten_cubic, flatten_quad};

use crate::math::{PI, abs, atan2, cos, round_i64, sin, sqrt};
use crate::number::Cursor;
use crate::transform::Affine;
use crate::{Contour, ErrorKind, MAX_POINTS, OUT_OF_RANGE_UNITS, Vertex};

/// Tolérance d'aplatissement, en 1/256 d'unité : 1/64 d'unité (à 48 px,
/// 1/64 px ; à 64 px × 2, 1/24 px).
const TOLERANCE: i32 = 4;
/// Constante des quarts d'ellipse en cubiques.
pub(crate) const KAPPA: f64 = 0.552_284_749_830_793_4;

type Pt = (f64, f64);

/// Crayon : construit les contours d'un élément.
pub(crate) struct Pen<'p> {
    m: Affine,
    pub contours: Vec<Contour>,
    cur: Vec<PointF>,
    /// `straight[i]` : le segment qui finit au sommet `i` est droit.
    straight: Vec<bool>,
    drawn: bool,
    points: &'p mut usize,
}

impl<'p> Pen<'p> {
    pub(crate) fn new(m: Affine, points: &'p mut usize) -> Self {
        Self {
            m,
            contours: Vec::new(),
            cur: Vec::new(),
            straight: Vec::new(),
            drawn: false,
            points,
        }
    }

    fn fixed(&self, p: Pt) -> Result<PointF, ErrorKind> {
        let (x, y) = self.m.apply(p);
        let lim = i64::from(OUT_OF_RANGE_UNITS) * 256;
        let c = |v: f64| {
            if !v.is_finite() {
                return Err(ErrorKind::OutOfRange);
            }
            let r = round_i64(v * 256.0);
            if r.abs() > lim {
                return Err(ErrorKind::OutOfRange);
            }
            Ok(Fixed::from_raw(
                i32::try_from(r).map_err(|_| ErrorKind::OutOfRange)?,
            ))
        };
        Ok(PointF::new(c(x)?, c(y)?))
    }

    fn push(&mut self, p: PointF, straight: bool) -> Result<(), ErrorKind> {
        self.drawn = true;
        if self.cur.last() == Some(&p) {
            return Ok(());
        }
        *self.points += 1;
        if *self.points > MAX_POINTS {
            return Err(ErrorKind::TooManyPoints);
        }
        self.cur.push(p);
        self.straight.push(straight);
        Ok(())
    }

    fn end(&mut self, closed: bool) {
        let mut pts = core::mem::take(&mut self.cur);
        let mut straight = core::mem::take(&mut self.straight);
        let drawn = core::mem::replace(&mut self.drawn, false);
        if pts.is_empty() || !drawn {
            return;
        }
        // `seg[i]` : segment du sommet `i` au suivant (le dernier, de la
        // fin au début, n'existe que fermé).
        let mut close_straight = true;
        if closed && pts.len() > 1 && pts.first() == pts.last() {
            pts.pop();
            close_straight = straight.pop().unwrap_or(true);
        }
        let n = pts.len();
        let mut seg: Vec<bool> = straight.iter().skip(1).copied().collect();
        if closed {
            seg.push(close_straight);
        }
        let mut vertices: Vec<Vertex> = pts
            .iter()
            .map(|&point| Vertex {
                point,
                snap_x: false,
                snap_y: false,
            })
            .collect();
        for (i, &s) in seg.iter().enumerate() {
            let j = (i + 1) % n;
            if !s || i == j {
                continue;
            }
            let (a, b) = (pts[i], pts[j]);
            if a.x == b.x {
                vertices[i].snap_x = true;
                vertices[j].snap_x = true;
            }
            if a.y == b.y {
                vertices[i].snap_y = true;
                vertices[j].snap_y = true;
            }
        }
        self.contours.push(Contour { closed, vertices });
    }

    pub(crate) fn move_to(&mut self, p: Pt) -> Result<(), ErrorKind> {
        self.end(false);
        let q = self.fixed(p)?;
        self.push(q, true)?;
        self.drawn = false;
        Ok(())
    }

    pub(crate) fn line_to(&mut self, p: Pt) -> Result<(), ErrorKind> {
        let q = self.fixed(p)?;
        self.push(q, true)
    }

    fn start(&self) -> Option<PointF> {
        self.cur.last().copied()
    }

    pub(crate) fn quad_to(&mut self, c: Pt, p: Pt) -> Result<(), ErrorKind> {
        let (c, q) = (self.fixed(c)?, self.fixed(p)?);
        let Some(s) = self.start() else {
            return self.push(q, true);
        };
        let mut r = Ok(());
        flatten_quad(s, c, q, TOLERANCE, |v| {
            if r.is_ok() {
                r = self.push(v, false);
            }
        });
        r
    }

    pub(crate) fn cubic_to(&mut self, c1: Pt, c2: Pt, p: Pt) -> Result<(), ErrorKind> {
        let (c1, c2, q) = (self.fixed(c1)?, self.fixed(c2)?, self.fixed(p)?);
        let Some(s) = self.start() else {
            return self.push(q, true);
        };
        let mut r = Ok(());
        flatten_cubic(s, c1, c2, q, TOLERANCE, |v| {
            if r.is_ok() {
                r = self.push(v, false);
            }
        });
        r
    }

    pub(crate) fn close(&mut self) {
        self.drawn = true;
        self.end(true);
    }

    pub(crate) fn finish(mut self) -> Vec<Contour> {
        self.end(false);
        self.contours
    }

    /// Ellipse entière (quatre cubiques), contour fermé.
    pub(crate) fn ellipse(&mut self, cx: f64, cy: f64, rx: f64, ry: f64) -> Result<(), ErrorKind> {
        let (kx, ky) = (rx * KAPPA, ry * KAPPA);
        self.move_to((cx + rx, cy))?;
        self.cubic_to((cx + rx, cy + ky), (cx + kx, cy + ry), (cx, cy + ry))?;
        self.cubic_to((cx - kx, cy + ry), (cx - rx, cy + ky), (cx - rx, cy))?;
        self.cubic_to((cx - rx, cy - ky), (cx - kx, cy - ry), (cx, cy - ry))?;
        self.cubic_to((cx + kx, cy - ry), (cx + rx, cy - ky), (cx + rx, cy))?;
        self.close();
        Ok(())
    }

    /// Rectangle à coins arrondis (rayons déjà ramenés à la moitié des
    /// côtés, strictement positifs), dans l'ordre du chemin équivalent de
    /// SVG 2 : de `(x + rx, y)` vers la droite, coins en quarts d'ellipse.
    #[allow(clippy::many_single_char_names)]
    pub(crate) fn rounded_rect(
        &mut self,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        rx: f64,
        ry: f64,
    ) -> Result<(), ErrorKind> {
        let (kx, ky) = (rx * (1.0 - KAPPA), ry * (1.0 - KAPPA));
        let (r, b) = (x + w, y + h);
        self.move_to((x + rx, y))?;
        self.line_to((r - rx, y))?;
        self.cubic_to((r - kx, y), (r, y + ky), (r, y + ry))?;
        self.line_to((r, b - ry))?;
        self.cubic_to((r, b - ky), (r - kx, b), (r - rx, b))?;
        self.line_to((x + rx, b))?;
        self.cubic_to((x + kx, b), (x, b - ky), (x, b - ry))?;
        self.line_to((x, y + ry))?;
        self.cubic_to((x, y + ky), (x + kx, y), (x + rx, y))?;
        self.close();
        Ok(())
    }

    /// Arc elliptique de SVG (paramétrage par les extrémités, annexe F.6),
    /// en cubiques d'au plus un quart de tour.
    #[allow(clippy::too_many_arguments, clippy::many_single_char_names)]
    fn arc(
        &mut self,
        p0: Pt,
        rx: f64,
        ry: f64,
        deg: f64,
        large: bool,
        sweep: bool,
        p1: Pt,
    ) -> Result<(), ErrorKind> {
        if p0 == p1 {
            return Ok(());
        }
        let (mut rx, mut ry) = (abs(rx), abs(ry));
        if rx == 0.0 || ry == 0.0 {
            return self.line_to(p1);
        }
        let phi = deg * PI / 180.0;
        let (sn, cs) = (sin(phi), cos(phi));
        let (dx, dy) = ((p0.0 - p1.0) / 2.0, (p0.1 - p1.1) / 2.0);
        let (x1, y1) = (cs * dx + sn * dy, -sn * dx + cs * dy);
        let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
        if lambda > 1.0 {
            let s = sqrt(lambda);
            rx *= s;
            ry *= s;
        }
        let (rx2, ry2) = (rx * rx, ry * ry);
        let num = rx2 * ry2 - rx2 * y1 * y1 - ry2 * x1 * x1;
        let den = rx2 * y1 * y1 + ry2 * x1 * x1;
        let mut k = if den > 0.0 && num > 0.0 {
            sqrt(num / den)
        } else {
            0.0
        };
        if large == sweep {
            k = -k;
        }
        let (cxp, cyp) = (k * rx * y1 / ry, -k * ry * x1 / rx);
        let cx = cs * cxp - sn * cyp + (p0.0 + p1.0) / 2.0;
        let cy = sn * cxp + cs * cyp + (p0.1 + p1.1) / 2.0;
        let (ux, uy) = ((x1 - cxp) / rx, (y1 - cyp) / ry);
        let (vx, vy) = ((-x1 - cxp) / rx, (-y1 - cyp) / ry);
        let th1 = atan2(uy, ux);
        let mut dth = atan2(ux * vy - uy * vx, ux * vx + uy * vy);
        if !sweep && dth > 0.0 {
            dth -= 2.0 * PI;
        } else if sweep && dth < 0.0 {
            dth += 2.0 * PI;
        }
        let mut n = 1u32;
        while n < 4 && abs(dth) > f64::from(n) * PI / 2.0 + 1e-9 {
            n += 1;
        }
        let step = dth / f64::from(n);
        let t = 4.0 / 3.0 * sin(step / 4.0) / cos(step / 4.0);
        let e = |a: f64| {
            let (ca, sa) = (cos(a), sin(a));
            (
                (
                    cx + rx * cs * ca - ry * sn * sa,
                    cy + rx * sn * ca + ry * cs * sa,
                ),
                (-rx * cs * sa - ry * sn * ca, -rx * sn * sa + ry * cs * ca),
            )
        };
        for i in 0..n {
            let a1 = th1 + f64::from(i) * step;
            let a2 = a1 + step;
            let ((x1, y1), (dx1, dy1)) = e(a1);
            let ((x2, y2), (dx2, dy2)) = e(a2);
            let end = if i + 1 == n { p1 } else { (x2, y2) };
            self.cubic_to(
                (x1 + t * dx1, y1 + t * dy1),
                (x2 - t * dx2, y2 - t * dy2),
                end,
            )?;
        }
        Ok(())
    }
}

fn pair(c: &mut Cursor<'_>) -> Result<Pt, ErrorKind> {
    Ok((c.number()?, c.number()?))
}

/// Lit les données de chemin `d` avec le crayon.
pub(crate) fn run(d: &[u8], pen: &mut Pen<'_>) -> Result<(), ErrorKind> {
    let bad = ErrorKind::BadPathData;
    let mut c = Cursor::new(d);
    let mut cmd: Option<u8> = None;
    let mut cur: Pt = (0.0, 0.0);
    let mut start: Pt = (0.0, 0.0);
    // Dernier contrôle cubique ou quadratique, pour S et T.
    let mut last_c: Option<Pt> = None;
    let mut last_q: Option<Pt> = None;
    while !c.at_end() {
        let ch = c.peek().ok_or(bad)?;
        let command = if ch.is_ascii_alphabetic() {
            c.bump();
            ch
        } else {
            match cmd {
                None | Some(b'Z' | b'z') => return Err(bad),
                Some(b'M') => b'L',
                Some(b'm') => b'l',
                Some(x) => x,
            }
        };
        if cmd.is_none() && !matches!(command, b'M' | b'm') {
            return Err(bad);
        }
        let rel = command.is_ascii_lowercase();
        let base = if rel { cur } else { (0.0, 0.0) };
        let abs_pt = |p: Pt| (base.0 + p.0, base.1 + p.1);
        let (mut nc, mut nq) = (None, None);
        match command.to_ascii_uppercase() {
            b'M' => {
                cur = abs_pt(pair(&mut c)?);
                start = cur;
                pen.move_to(cur)?;
            }
            b'L' => {
                cur = abs_pt(pair(&mut c)?);
                pen.line_to(cur)?;
            }
            b'H' => {
                let x = c.number()?;
                cur = (if rel { cur.0 + x } else { x }, cur.1);
                pen.line_to(cur)?;
            }
            b'V' => {
                let y = c.number()?;
                cur = (cur.0, if rel { cur.1 + y } else { y });
                pen.line_to(cur)?;
            }
            b'C' => {
                let (c1, c2, p) = (
                    abs_pt(pair(&mut c)?),
                    abs_pt(pair(&mut c)?),
                    abs_pt(pair(&mut c)?),
                );
                pen.cubic_to(c1, c2, p)?;
                (cur, nc) = (p, Some(c2));
            }
            b'S' => {
                let c1 = last_c.map_or(cur, |k| (2.0 * cur.0 - k.0, 2.0 * cur.1 - k.1));
                let (c2, p) = (abs_pt(pair(&mut c)?), abs_pt(pair(&mut c)?));
                pen.cubic_to(c1, c2, p)?;
                (cur, nc) = (p, Some(c2));
            }
            b'Q' => {
                let (k, p) = (abs_pt(pair(&mut c)?), abs_pt(pair(&mut c)?));
                pen.quad_to(k, p)?;
                (cur, nq) = (p, Some(k));
            }
            b'T' => {
                let k = last_q.map_or(cur, |k| (2.0 * cur.0 - k.0, 2.0 * cur.1 - k.1));
                let p = abs_pt(pair(&mut c)?);
                pen.quad_to(k, p)?;
                (cur, nq) = (p, Some(k));
            }
            b'A' => {
                let (rx, ry, deg) = (c.number()?, c.number()?, c.number()?);
                let (large, sweep) = (c.flag()?, c.flag()?);
                let p = abs_pt(pair(&mut c)?);
                pen.arc(cur, rx, ry, deg, large, sweep, p)?;
                cur = p;
            }
            b'Z' => {
                pen.close();
                cur = start;
                // Un tracé qui suit `Z` sans `M` repart du début.
                pen.move_to(cur)?;
            }
            _ => return Err(bad),
        }
        (last_c, last_q) = (nc, nq);
        cmd = Some(command);
    }
    Ok(())
}
