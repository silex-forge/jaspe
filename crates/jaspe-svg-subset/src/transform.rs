//! Transformations affines (`matrix`, `translate`, `scale`, `rotate`).

use crate::ErrorKind;
use crate::math::{PI, abs, cos, sin, sqrt};
use crate::number::Cursor;

/// `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

/// Nombre maximal de transformations dans un attribut.
const MAX_TRANSFORMS: usize = 16;

impl Affine {
    pub(crate) const IDENTITY: Self = Self::new(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);

    pub(crate) const fn new(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) -> Self {
        Self { a, b, c, d, e, f }
    }

    pub(crate) const fn translate(x: f64, y: f64) -> Self {
        Self::new(1.0, 0.0, 0.0, 1.0, x, y)
    }

    /// `self ∘ other` : `other` d'abord.
    pub(crate) fn then(&self, o: &Self) -> Self {
        Self::new(
            self.a * o.a + self.c * o.b,
            self.b * o.a + self.d * o.b,
            self.a * o.c + self.c * o.d,
            self.b * o.c + self.d * o.d,
            self.a * o.e + self.c * o.f + self.e,
            self.b * o.e + self.d * o.f + self.f,
        )
    }

    pub(crate) fn apply(&self, p: (f64, f64)) -> (f64, f64) {
        (
            self.a * p.0 + self.c * p.1 + self.e,
            self.b * p.0 + self.d * p.1 + self.f,
        )
    }

    /// Échelle moyenne (racine du déterminant), pour l'épaisseur des traits.
    pub(crate) fn mean_scale(&self) -> f64 {
        sqrt(abs(self.a * self.d - self.b * self.c))
    }

    /// Tous les coefficients finis.
    pub(crate) fn is_finite(&self) -> bool {
        [self.a, self.b, self.c, self.d, self.e, self.f]
            .iter()
            .all(|v| v.is_finite())
    }
}

/// Lit une liste de transformations (appliquées de droite à gauche).
pub(crate) fn parse(s: &[u8]) -> Result<Affine, ErrorKind> {
    let bad = ErrorKind::BadTransform;
    let mut c = Cursor::new(s);
    let mut m = Affine::IDENTITY;
    let mut count = 0;
    while !c.at_end() {
        count += 1;
        if count > MAX_TRANSFORMS {
            return Err(bad);
        }
        let mut name = [0u8; 9];
        let mut len = 0;
        while let Some(ch) = c.peek().filter(u8::is_ascii_alphabetic) {
            *name.get_mut(len).ok_or(bad)? = ch;
            len += 1;
            c.bump();
        }
        c.skip_ws();
        if c.peek() != Some(b'(') {
            return Err(bad);
        }
        c.bump();
        let mut args = [0.0f64; 6];
        let mut n = 0;
        while c.number_ahead() {
            *args.get_mut(n).ok_or(bad)? = c.number().map_err(|_| bad)?;
            n += 1;
        }
        c.skip_ws();
        if c.peek() != Some(b')') {
            return Err(bad);
        }
        c.bump();
        c.skip_sep();
        let t = match (name.get(..len).ok_or(bad)?, n) {
            (b"matrix", 6) => Affine::new(args[0], args[1], args[2], args[3], args[4], args[5]),
            (b"translate", 1) => Affine::translate(args[0], 0.0),
            (b"translate", 2) => Affine::translate(args[0], args[1]),
            (b"scale", 1) => Affine::new(args[0], 0.0, 0.0, args[0], 0.0, 0.0),
            (b"scale", 2) => Affine::new(args[0], 0.0, 0.0, args[1], 0.0, 0.0),
            (b"rotate", 1 | 3) => {
                let r = args[0] * PI / 180.0;
                let (sn, cs) = (sin(r), cos(r));
                let rot = Affine::new(cs, sn, -sn, cs, 0.0, 0.0);
                let (cx, cy) = (args[1], args[2]);
                Affine::translate(cx, cy)
                    .then(&rot)
                    .then(&Affine::translate(-cx, -cy))
            }
            _ => return Err(bad),
        };
        m = m.then(&t);
    }
    if m.is_finite() { Ok(m) } else { Err(bad) }
}
