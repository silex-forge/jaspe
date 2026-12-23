//! La jauge : un arc de 270°, ouvert vers le bas, en un ou plusieurs
//! segments (une mémoire par usage, un processeur d'un seul trait).

use alloc::vec::Vec;

use jaspe_geom::{Fixed, Point, PointF};
use jaspe_raster::{Canvas, Color, LineCap};

use crate::colors::Colors;
use crate::plot::{fx, stroke_with};

/// Angle de départ (degrés, sens horaire depuis la droite) : en bas à
/// gauche.
const START: i32 = 135;
/// Ouverture de l'arc.
const SWEEP: i32 = 270;
/// Valeur de 1.0 des sinus entiers.
const ONE: i64 = 65_536;

/// Sinus d'un angle en degrés, sur 16 bits de fraction (formule de
/// Bhaskara : écart de 0,2 % au plus, un dixième de pixel à 50 px).
fn sin_deg(degrees: i32) -> i64 {
    let d = i64::from(degrees.rem_euclid(360));
    let (x, sign) = if d <= 180 { (d, 1) } else { (d - 180, -1) };
    let p = x * (180 - x);
    sign * (4 * p * ONE) / (40_500 - p)
}

fn cos_deg(degrees: i32) -> i64 {
    sin_deg(degrees.saturating_add(90))
}

/// L'arc de `from` à `to` degrés de l'ouverture, au rayon `mid`.
fn arc(center: Point, mid: i32, from: i32, to: i32) -> Vec<PointF> {
    let degrees = to.saturating_sub(from).max(0);
    // Un point tous les six degrés : la corde s'écarte de l'arc de moins
    // d'un demi-pixel jusqu'à 100 px de rayon, et le trait coûte moitié moins.
    let steps = (degrees / 6).max(1);
    (0..=steps)
        .map(|i| {
            let a = START
                .saturating_add(from)
                .saturating_add(degrees.saturating_mul(i) / steps);
            let (c, s) = (cos_deg(a), sin_deg(a));
            let x = i64::from(center.x) * 256 + i64::from(mid) * c * 256 / ONE;
            let y = i64::from(center.y) * 256 + i64::from(mid) * s * 256 / ONE;
            PointF::new(fx(x), fx(y))
        })
        .collect()
}

/// Jauge de segments `parts` (millièmes du tout, couleur), les uns après
/// les autres sur la piste, de rayon extérieur `radius` et d'épaisseur
/// `thickness`. Un segment de moins d'un millième est omis ; le total est
/// borné au tour.
pub fn gauge_segments(
    canvas: &mut Canvas<'_>,
    center: Point,
    (radius, thickness): (i32, i32),
    parts: &[(i64, Color)],
    colors: &Colors,
) {
    let mid = radius.saturating_sub(thickness / 2).max(1);
    let width = Fixed::from_int(thickness.max(1));
    stroke_with(
        canvas,
        &arc(center, mid, 0, SWEEP),
        false,
        width,
        LineCap::Round,
        colors.track,
    );
    let mut used = 0i64;
    for (part, color) in parts {
        let part = (*part).clamp(0, 1000_i64.saturating_sub(used));
        if part == 0 {
            continue;
        }
        let from = i32::try_from(used.saturating_mul(i64::from(SWEEP)) / 1000).unwrap_or(0);
        used = used.saturating_add(part);
        let to = i32::try_from(used.saturating_mul(i64::from(SWEEP)) / 1000).unwrap_or(SWEEP);
        // Bouts plats entre deux segments : ils se touchent sans se
        // chevaucher ; le premier et le dernier restent arrondis par la
        // piste dessous.
        stroke_with(
            canvas,
            &arc(center, mid, from, to.max(from.saturating_add(2))),
            false,
            width,
            LineCap::Butt,
            *color,
        );
    }
}

/// Jauge d'un rapport `permille` (0 à 1000) d'une seule couleur.
pub fn gauge(
    canvas: &mut Canvas<'_>,
    center: Point,
    (radius, thickness): (i32, i32),
    permille: i64,
    colors: &Colors,
    color: Color,
) {
    gauge_segments(
        canvas,
        center,
        (radius, thickness),
        &[(permille, color)],
        colors,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sine_is_close_enough_for_pixels() {
        for d in 0..720i32 {
            let exact_x1000 = {
                // Table de référence à 15° près, puis symétries.
                let t = [0, 259, 500, 707, 866, 966, 1000];
                let m = d.rem_euclid(360);
                let (a, s) = if m <= 180 { (m, 1) } else { (m - 180, -1) };
                let a = if a > 90 { 180 - a } else { a };
                let i = usize::try_from(a / 15).unwrap_or(0);
                if a % 15 != 0 {
                    continue;
                }
                s * t.get(i).copied().unwrap_or(0)
            };
            let got = sin_deg(d) * 1000 / ONE;
            assert!(
                (got - exact_x1000).abs() <= 3,
                "{d}° : {got} contre {exact_x1000}"
            );
        }
        assert_eq!(cos_deg(0), ONE);
        assert_eq!(sin_deg(0), 0);
        assert_eq!(sin_deg(270), -ONE);
    }
}
