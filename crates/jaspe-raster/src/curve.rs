//! Aplatissement des courbes de Bézier quadratiques et cubiques.
//!
//! **Méthode.** Le nombre de segments `n` est choisi d'après la courbure :
//! l'écart entre une courbe et la corde d'un intervalle de paramètre `h`
//! est au plus `h² × max|B''| / 8`. Avec les différences secondes des
//! contrôles (`d = P₀ − 2P₁ + P₂`, et pour une cubique le maximum des deux),
//! `max|B''|` vaut `2|d|` (quadratique) ou au plus `6|d|` (cubique) ; on
//! prend `n = ⌈√(|d| / 4τ)⌉` ou `⌈√(3|d| / 4τ)⌉`, où `τ` est la tolérance.
//! La norme utilisée est `|dx| + |dy|`, qui majore la norme euclidienne :
//! le choix est prudent. `n` est borné à [`MAX_CURVE_SEGMENTS`].
//!
//! **Points exacts.** Chaque point `t = i/n` est évalué directement par la
//! forme de Bernstein en entiers (`i64`), arrondi au plus proche : pas
//! d'accumulation d'erreur, aucun flottant, et le dernier point est
//! exactement l'extrémité. Les poids de `i` et de `n − i` sont symétriques :
//! une courbe parcourue à l'envers donne les mêmes points.
//!
//! **Entrées hostiles.** Les coordonnées sont ramenées dans ±2²⁸ (comme le
//! rastériseur), la tolérance dans `1..=2²⁰` : sommes et produits tiennent
//! dans un `i64` (au plus 2²⁴ × 2²⁸ × 8).

use jaspe_geom::{Fixed, PointF};

/// Tolérance d'aplatissement par défaut, en 1/256 px : 1/16 px.
pub const DEFAULT_TOLERANCE: i32 = 16;

/// Nombre maximal de segments par courbe.
pub const MAX_CURVE_SEGMENTS: u32 = 256;

/// Bornes des coordonnées (en 1/256 px), celles du rastériseur.
const COORD_LIMIT: i64 = 1 << 28;
/// Borne haute de la tolérance (en 1/256 px).
const TOLERANCE_LIMIT: i64 = 1 << 20;

fn coords(p: PointF) -> (i64, i64) {
    (
        i64::from(p.x.raw()).clamp(-COORD_LIMIT, COORD_LIMIT),
        i64::from(p.y.raw()).clamp(-COORD_LIMIT, COORD_LIMIT),
    )
}

/// `⌈√(num / den)⌉`, borné à `1..=MAX_CURVE_SEGMENTS` (`num ≥ 0`, `den > 0`).
fn segments(num: i64, den: i64) -> i64 {
    let q = num
        .saturating_add(den.saturating_sub(1))
        .checked_div(den)
        .unwrap_or(0);
    let q = u64::try_from(q).unwrap_or(0);
    let mut n = q.isqrt();
    if n.saturating_mul(n) < q {
        n = n.saturating_add(1);
    }
    i64::try_from(n.clamp(1, u64::from(MAX_CURVE_SEGMENTS))).unwrap_or(1)
}

/// `round(num / den)` (`den > 0`), ramené dans la plage d'un `i32`.
fn round_div(num: i64, den: i64) -> Fixed {
    let v = num.saturating_add(den / 2).div_euclid(den);
    Fixed::from_raw(i32::try_from(v).unwrap_or(0))
}

fn tolerance(t: i32) -> i64 {
    i64::from(t).clamp(1, TOLERANCE_LIMIT)
}

/// Aplatit la quadratique `p0 → p2` (contrôle `p1`) : appelle `out` pour
/// chaque point après `p0`, le dernier étant `p2`. `tolerance` est l'écart
/// maximal à la courbe, en 1/256 px (ramené dans `1..=2²⁰`).
#[expect(
    clippy::arithmetic_side_effects,
    reason = "coordonnées ramenées à ±2²⁸ (coords), n ≤ MAX_CURVE_SEGMENTS = 256 : poids ≤ 3·n³ = 2²⁶, sommes de quatre produits < 2⁵⁷, tolérance ≤ 2²⁰"
)]
pub fn flatten_quad(
    p0: PointF,
    p1: PointF,
    p2: PointF,
    tolerance_256: i32,
    mut out: impl FnMut(PointF),
) {
    let (a, b, c) = (coords(p0), coords(p1), coords(p2));
    let d = (a.0 - 2 * b.0 + c.0).abs() + (a.1 - 2 * b.1 + c.1).abs();
    let n = segments(d, 4 * tolerance(tolerance_256));
    let nn = n * n;
    for i in 1..=n {
        let (u, t) = (n - i, i);
        let (wa, wb, wc) = (u * u, 2 * u * t, t * t);
        out(PointF::new(
            round_div(wa * a.0 + wb * b.0 + wc * c.0, nn),
            round_div(wa * a.1 + wb * b.1 + wc * c.1, nn),
        ));
    }
}

/// Aplatit la cubique `p0 → p3` (contrôles `p1`, `p2`) : appelle `out` pour
/// chaque point après `p0`, le dernier étant `p3`. `tolerance` en 1/256 px.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "coordonnées ramenées à ±2²⁸ (coords), n ≤ MAX_CURVE_SEGMENTS = 256 : poids ≤ 3·n³ = 2²⁶, sommes de quatre produits < 2⁵⁷, tolérance ≤ 2²⁰"
)]
pub fn flatten_cubic(
    p0: PointF,
    p1: PointF,
    p2: PointF,
    p3: PointF,
    tolerance_256: i32,
    mut out: impl FnMut(PointF),
) {
    let (a, b, c, e) = (coords(p0), coords(p1), coords(p2), coords(p3));
    let d1 = (a.0 - 2 * b.0 + c.0).abs() + (a.1 - 2 * b.1 + c.1).abs();
    let d2 = (b.0 - 2 * c.0 + e.0).abs() + (b.1 - 2 * c.1 + e.1).abs();
    let n = segments(3 * d1.max(d2), 4 * tolerance(tolerance_256));
    let n3 = n * n * n;
    for i in 1..=n {
        let (u, t) = (n - i, i);
        let (wa, wb, wc, we) = (u * u * u, 3 * u * u * t, 3 * u * t * t, t * t * t);
        out(PointF::new(
            round_div(wa * a.0 + wb * b.0 + wc * c.0 + we * e.0, n3),
            round_div(wa * a.1 + wb * b.1 + wc * c.1 + we * e.1, n3),
        ));
    }
}
