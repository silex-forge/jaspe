//! Traits : une ligne brisée épaissie, convertie en polygones de
//! remplissage.
//!
//! **Méthode.** Le trait est l'union de morceaux tous orientés dans le même
//! sens (aire signée positive) : un rectangle par segment, une pièce par
//! jointure (disque, coin en pointe ou biseau, du côté extérieur du
//! virage), une pièce par bout (disque, carré). Rendue avec la règle non
//! nulle, cette union est exactement le trait, sans calcul d'intersection
//! ni de contour décalé : simple, sûr sur toute entrée, et la couverture
//! reste exacte. Coût : plus d'arêtes qu'un contour décalé (les jointures
//! rondes surtout) ; c'est sans importance pour des icônes rastérisées une
//! fois par taille.
//!
//! **Entiers seulement.** Normales `(−dy, dx) × w/2 / ‖d‖` avec la racine
//! entière, arrondies symétriquement (un trait inversé ou mis en miroir
//! donne les mêmes pièces) ; pointe de la jointure en `i128`.
//!
//! **Entrées hostiles.** Coordonnées ramenées dans ±2²⁸ (celles du
//! rastériseur), limite de pointe dans `1..=1 000` ; une épaisseur nulle ou
//! négative ne dessine rien. Les produits tiennent dans un `i128` quelle que
//! soit l'épaisseur ; les points obtenus sont ramenés dans les bornes.

use alloc::vec::Vec;

use jaspe_geom::{Fixed, PointF};

use crate::Rasterizer;

/// Forme des jointures entre deux segments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineJoin {
    /// Coin en pointe, remplacé par un biseau au-delà de la limite.
    Miter,
    /// Coin arrondi.
    Round,
    /// Coin coupé.
    Bevel,
}

/// Forme des bouts d'une ligne ouverte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineCap {
    /// Le trait s'arrête au point.
    Butt,
    /// Demi-disque au-delà du point.
    Round,
    /// Demi-carré au-delà du point.
    Square,
}

/// Style d'un trait.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StrokeStyle {
    /// Épaisseur totale (24.8).
    pub width: Fixed,
    /// Jointures.
    pub join: LineJoin,
    /// Bouts.
    pub cap: LineCap,
    /// Rapport maximal longueur de pointe / épaisseur (24.8), comme
    /// `stroke-miterlimit` ; ramené dans `1..=1 000`.
    pub miter_limit: Fixed,
}

const COORD_LIMIT: i64 = 1 << 28;
/// `4/3 × (√2 − 1)` sur 16 bits : contrôles d'un quart de cercle.
const KAPPA_16: i64 = 36_195;

type P = (i64, i64);

fn clamp_point(p: PointF) -> P {
    (
        i64::from(p.x.raw()).clamp(-COORD_LIMIT, COORD_LIMIT),
        i64::from(p.y.raw()).clamp(-COORD_LIMIT, COORD_LIMIT),
    )
}

/// `round(a / b)`, moitiés loin de zéro (symétrique), `b > 0`.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "points ramenés à ±2²⁸ (clamp_point), demi-largeur < 2³⁰ : sommes < 2³¹ en i64, produits croisés de deux écarts en i128"
)]
fn div_sym(a: i128, b: i128) -> i64 {
    let q = (a.abs() + b / 2) / b;
    let q = if a < 0 { -q } else { q };
    i64::try_from(q).unwrap_or(0)
}

/// Normale à gauche de `d`, de longueur `hw`.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "points ramenés à ±2²⁸ (clamp_point), demi-largeur < 2³⁰ : sommes < 2³¹ en i64, produits croisés de deux écarts en i128"
)]
fn normal(d: P, hw: i64) -> P {
    let len2 = u64::try_from(d.0 * d.0 + d.1 * d.1).unwrap_or(0);
    let len = i128::from(len2.isqrt().max(1));
    (
        div_sym(-i128::from(d.1) * i128::from(hw), len),
        div_sym(i128::from(d.0) * i128::from(hw), len),
    )
}

#[expect(
    clippy::arithmetic_side_effects,
    reason = "points ramenés à ±2²⁸ (clamp_point), demi-largeur < 2³⁰ : sommes < 2³¹ en i64, produits croisés de deux écarts en i128"
)]
fn add(a: P, b: P) -> P {
    (a.0 + b.0, a.1 + b.1)
}

#[expect(
    clippy::arithmetic_side_effects,
    reason = "points ramenés à ±2²⁸ (clamp_point), demi-largeur < 2³⁰ : sommes < 2³¹ en i64, produits croisés de deux écarts en i128"
)]
fn sub(a: P, b: P) -> P {
    (a.0 - b.0, a.1 - b.1)
}

fn to_point(p: P) -> PointF {
    let c =
        |v: i64| Fixed::from_raw(i32::try_from(v.clamp(-COORD_LIMIT, COORD_LIMIT)).unwrap_or(0));
    PointF::new(c(p.0), c(p.1))
}

impl Rasterizer {
    /// Ajoute un polygone en le tournant dans le sens positif.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "points ramenés à ±2²⁸ (clamp_point), demi-largeur < 2³⁰ : sommes < 2³¹ en i64, produits croisés de deux écarts en i128"
    )]
    fn oriented(&mut self, pts: &[P]) {
        let n = pts.len();
        let mut twice_area: i128 = 0;
        for (i, a) in pts.iter().enumerate() {
            let b = pts[(i + 1) % n];
            twice_area += i128::from(a.0) * i128::from(b.1) - i128::from(b.0) * i128::from(a.1);
        }
        for k in 0..n {
            let p = to_point(if twice_area > 0 {
                pts[k]
            } else {
                pts[n - 1 - k]
            });
            if k == 0 {
                self.move_to(p);
            } else {
                self.line_to(p);
            }
        }
        self.close();
    }

    /// Disque de rayon `r` centré en `c` (quatre cubiques aplaties ; sens
    /// positif).
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "points ramenés à ±2²⁸ (clamp_point), demi-largeur < 2³⁰ : sommes < 2³¹ en i64, produits croisés de deux écarts en i128"
    )]
    fn disc(&mut self, c: P, r: i64) {
        if r <= 0 {
            return;
        }
        let k = (r * KAPPA_16 + (1 << 15)) >> 16;
        let q = |dx: i64, dy: i64| to_point((c.0 + dx, c.1 + dy));
        self.move_to(q(r, 0));
        self.cubic_to(q(r, k), q(k, r), q(0, r));
        self.cubic_to(q(-k, r), q(-r, k), q(-r, 0));
        self.cubic_to(q(-r, -k), q(-k, -r), q(0, -r));
        self.cubic_to(q(k, -r), q(r, -k), q(r, 0));
        self.close();
    }

    /// Bout de la ligne en `p`, `d` pointant vers l'extérieur.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "points ramenés à ±2²⁸ (clamp_point), demi-largeur < 2³⁰ : sommes < 2³¹ en i64, produits croisés de deux écarts en i128"
    )]
    fn cap(&mut self, p: P, d: P, hw: i64, cap: LineCap) {
        match cap {
            LineCap::Butt => {}
            LineCap::Round => self.disc(p, hw),
            LineCap::Square => {
                let n = normal(d, hw);
                let t = (n.1, -n.0); // `d` normalisé à `hw`
                let e = add(p, t);
                self.oriented(&[add(p, n), add(e, n), sub(e, n), sub(p, n)]);
            }
        }
    }

    /// Jointure en `v` entre les directions `d1` et `d2`.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "points ramenés à ±2²⁸ (clamp_point), demi-largeur < 2³⁰ : sommes < 2³¹ en i64, produits croisés de deux écarts en i128"
    )]
    fn join(&mut self, v: P, d1: P, d2: P, hw: i64, st: &StrokeStyle, limit: i128) {
        let cross = i128::from(d1.0) * i128::from(d2.1) - i128::from(d1.1) * i128::from(d2.0);
        let dot = i128::from(d1.0) * i128::from(d2.0) + i128::from(d1.1) * i128::from(d2.1);
        if cross == 0 && dot > 0 {
            return; // même direction : les rectangles se touchent
        }
        if st.join == LineJoin::Round {
            self.disc(v, hw);
            return;
        }
        if cross == 0 {
            return; // demi-tour : pointe infinie, biseau plat
        }
        let s = if cross > 0 { -1 } else { 1 };
        let (n1, n2) = (normal(d1, hw), normal(d2, hw));
        let (n1, n2) = ((s * n1.0, s * n1.1), (s * n2.0, s * n2.1));
        let (p1, p2) = (add(v, n1), add(v, n2));
        if st.join == LineJoin::Miter {
            let hw2 = i128::from(hw) * i128::from(hw);
            let nn = i128::from(n1.0) * i128::from(n2.0) + i128::from(n1.1) * i128::from(n2.1);
            let denom = hw2 + nn;
            // Rapport de pointe ≤ L ⇔ (hw² + N₁·N₂) × L² ≥ 2 hw².
            if denom > 0 && denom * limit * limit >= 2 * hw2 * 65_536 {
                let tip = (
                    v.0 + div_sym(i128::from(n1.0 + n2.0) * hw2, denom),
                    v.1 + div_sym(i128::from(n1.1 + n2.1) * hw2, denom),
                );
                self.oriented(&[v, p1, tip, p2]);
                return;
            }
        }
        self.oriented(&[v, p1, p2]);
    }

    /// Ajoute le trait de la ligne brisée `points` (fermée si `closed`)
    /// sous forme de polygones à remplir avec la règle
    /// [`FillRule::NonZero`](crate::FillRule::NonZero). Ferme le contour en
    /// cours. Les points confondus successifs sont ignorés ; un point isolé
    /// donne un disque ou un carré selon les bouts (rien pour `Butt`).
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "points ramenés à ±2²⁸ (clamp_point), demi-largeur < 2³⁰ : sommes < 2³¹ en i64, produits croisés de deux écarts en i128"
    )]
    pub fn stroke_polyline(&mut self, points: &[PointF], closed: bool, style: &StrokeStyle) {
        self.close();
        let width = i64::from(style.width.raw());
        if width <= 0 {
            return;
        }
        let hw = width / 2;
        if hw == 0 {
            return;
        }
        let limit = i128::from(style.miter_limit.raw().clamp(256, 256_000));
        let mut pts: Vec<P> = Vec::with_capacity(points.len());
        for &p in points {
            let p = clamp_point(p);
            if pts.last() != Some(&p) {
                pts.push(p);
            }
        }
        if closed && pts.len() > 1 && pts.first() == pts.last() {
            pts.pop();
        }
        let n = pts.len();
        if n == 0 {
            return;
        }
        if n == 1 {
            let p = pts[0];
            match style.cap {
                LineCap::Butt => {}
                LineCap::Round => self.disc(p, hw),
                LineCap::Square => self.oriented(&[
                    (p.0 - hw, p.1 - hw),
                    (p.0 + hw, p.1 - hw),
                    (p.0 + hw, p.1 + hw),
                    (p.0 - hw, p.1 + hw),
                ]),
            }
            return;
        }
        let segs = if closed { n } else { n - 1 };
        for i in 0..segs {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            let nrm = normal(sub(b, a), hw);
            self.oriented(&[add(a, nrm), add(b, nrm), sub(b, nrm), sub(a, nrm)]);
        }
        let joins = if closed { 0..n } else { 1..n - 1 };
        for i in joins {
            let prev = pts[(i + n - 1) % n];
            let (v, next) = (pts[i], pts[(i + 1) % n]);
            self.join(v, sub(v, prev), sub(next, v), hw, style, limit);
        }
        if !closed {
            self.cap(pts[0], sub(pts[0], pts[1]), hw, style.cap);
            self.cap(pts[n - 1], sub(pts[n - 1], pts[n - 2]), hw, style.cap);
        }
    }
}
