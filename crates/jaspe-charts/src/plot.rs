//! La zone de tracé : où elle est, combien de cases de temps elle montre,
//! jusqu'où monte son axe ; la conversion d'une série en points ; les
//! deux primitives de tracé (trait et aplat) que toutes les briques
//! partagent.

use alloc::vec::Vec;

use jaspe_geom::{Fixed, PointF, Rect};
use jaspe_raster::{Canvas, Color, FillRule, LineCap, LineJoin, Rasterizer, StrokeStyle};

use crate::scale::Axis;

/// Zone de tracé : où, combien de cases de temps, quel axe vertical.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plot {
    /// Rectangle du tracé, en pixels.
    pub rect: Rect,
    /// Cases de temps de la zone : la plus récente est au bord droit.
    pub slots: usize,
    /// Axe vertical, de 0 à `axis.max`.
    pub axis: Axis,
    /// Échelle de l'interface.
    pub k: i32,
}

/// Un 24.8 depuis une valeur brute, saturé.
pub(crate) fn fx(raw: i64) -> Fixed {
    Fixed::from_raw(i32::try_from(raw).unwrap_or(if raw < 0 { i32::MIN } else { i32::MAX }))
}

impl Plot {
    /// Abscisse de la case `slot`, en 24.8.
    pub(crate) fn x_raw(&self, slot: usize) -> i64 {
        let w = i64::from(self.rect.width());
        let last = i64::try_from(self.slots.saturating_sub(1).max(1)).unwrap_or(1);
        let slot = i64::try_from(slot.min(self.slots)).unwrap_or(0);
        i64::from(self.rect.x0())
            .saturating_mul(256)
            .saturating_add(slot.saturating_mul(w).saturating_mul(256) / last)
    }

    /// Ordonnée de `v`, en 24.8 (la valeur est bornée à l'axe).
    pub(crate) fn y_raw(&self, v: i64) -> i64 {
        let max = i128::from(self.axis.max.max(1));
        let v = i128::from(v).clamp(0, max);
        let h = i128::from(self.rect.height());
        let up = v.saturating_mul(h).saturating_mul(256) / max;
        i64::from(self.rect.y1())
            .saturating_mul(256)
            .saturating_sub(i64::try_from(up).unwrap_or(0))
    }

    /// Ordonnée entière de `v`, en pixels.
    pub(crate) fn y_px(&self, v: i64) -> i32 {
        i32::try_from(self.y_raw(v) / 256).unwrap_or(self.rect.y1())
    }

    /// Points d'une série : les `slots` dernières valeurs, la plus récente
    /// au bord droit. Une série plus dense que la zone n'est large (une
    /// heure dans une petite carte) est ramenée à un point par pixel : le
    /// plus haut de chaque paquet, pour qu'un pic ne disparaisse pas.
    #[must_use]
    pub fn points(&self, values: &[i64]) -> Vec<PointF> {
        let n = values.len().min(self.slots);
        let shown = values.get(values.len().saturating_sub(n)..).unwrap_or(&[]);
        let first = self.slots.saturating_sub(n);
        let cap = usize::try_from(self.rect.width()).unwrap_or(1).max(2);
        let group = n.div_ceil(cap).max(1);
        shown
            .chunks(group)
            .enumerate()
            .map(|(c, chunk)| {
                let top = chunk.iter().copied().max().unwrap_or(0);
                // Le paquet se pose sur sa dernière case : la plus récente
                // reste au bord droit.
                let slot = first
                    .saturating_add(c.saturating_mul(group))
                    .saturating_add(chunk.len().saturating_sub(1));
                PointF::new(fx(self.x_raw(slot)), fx(self.y_raw(top)))
            })
            .collect()
    }

    /// Le bas de la zone, en 24.8.
    pub(crate) fn bottom(&self) -> Fixed {
        Fixed::from_int(self.rect.y1())
    }

    /// La zone élargie de deux unités : un trait ne s'y coupe pas aux bords.
    pub(crate) fn clip_rect(&self) -> Rect {
        self.rect.inset(self.k.saturating_mul(-2))
    }
}

fn style(width: Fixed, cap: LineCap) -> StrokeStyle {
    StrokeStyle {
        width,
        join: LineJoin::Round,
        cap,
        miter_limit: Fixed::from_int(2),
    }
}

/// Trait de `points`, de largeur `width`, bouts ronds.
pub(crate) fn stroke(
    canvas: &mut Canvas<'_>,
    points: &[PointF],
    closed: bool,
    width: Fixed,
    color: Color,
) {
    stroke_with(canvas, points, closed, width, LineCap::Round, color);
}

/// Trait de `points` avec le bout `cap`.
pub(crate) fn stroke_with(
    canvas: &mut Canvas<'_>,
    points: &[PointF],
    closed: bool,
    width: Fixed,
    cap: LineCap,
    color: Color,
) {
    let mut r = Rasterizer::new();
    r.stroke_polyline(points, closed, &style(width, cap));
    canvas.fill_path(&mut r, FillRule::NonZero, color);
}

/// Aplat de `polygon`.
pub(crate) fn fill(canvas: &mut Canvas<'_>, polygon: &[PointF], color: Color) {
    let mut r = Rasterizer::new();
    r.polygon(polygon);
    canvas.fill_path(&mut r, FillRule::NonZero, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plot(width: i32, slots: usize) -> Plot {
        Plot {
            rect: Rect::from_ltrb(0, 0, width, 100),
            slots,
            axis: Axis::fixed(100, 25),
            k: 1,
        }
    }

    #[test]
    fn a_dense_series_keeps_its_peaks_and_its_right_edge() {
        let p = plot(100, 360);
        let mut values = alloc::vec![10i64; 360];
        values[137] = 90;
        let pts = p.points(&values);
        assert!(pts.len() <= 100, "un point par pixel au plus");
        let top = pts.iter().map(|q| q.y).min().unwrap();
        assert_eq!(top, fx(p.y_raw(90)), "le pic survit");
        assert_eq!(
            pts.last().unwrap().x,
            fx(p.x_raw(359)),
            "le bord droit reste"
        );
    }

    #[test]
    fn a_sparse_series_is_untouched() {
        let p = plot(100, 5);
        assert_eq!(p.points(&[1, 2, 3]).len(), 3);
        assert!(p.points(&[]).is_empty());
        // Plus de valeurs que de cases : les plus récentes.
        assert_eq!(p.points(&[9, 9, 1, 2, 3, 4, 5]).len(), 5);
    }
}
