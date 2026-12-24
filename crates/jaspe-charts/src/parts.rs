//! Les petites pièces autour des graphes : carte, pastille, légende, barre
//! de mesure, flèche de tendance.

use alloc::vec::Vec;

use jaspe_geom::{PanRect, Point, PointF, Rect};
use jaspe_raster::{Canvas, Color, FillRule, Rasterizer};

use crate::colors::Colors;
use crate::text::{Align, Face, TextPainter};

fn pan(k: i32, units: i32) -> u32 {
    u32::try_from(k.saturating_mul(units)).unwrap_or(1)
}

/// Carte : un fond de la couleur des cartes, un contour d'une unité, des
/// coins à pans.
pub fn card(canvas: &mut Canvas<'_>, rect: Rect, k: i32, colors: &Colors) {
    canvas.fill_pan(&PanRect::new(rect, pan(k, 4)), colors.edge);
    canvas.fill_pan(
        &PanRect::new(rect.inset(k), pan(k, 4).saturating_sub(pan(k, 1))),
        colors.card,
    );
}

/// Pastille de `rect`, active (accent) ou au simple contour.
pub fn pill(
    canvas: &mut Canvas<'_>,
    text: &mut TextPainter,
    rect: Rect,
    k: i32,
    colors: &Colors,
    label: &str,
    active: bool,
) {
    let radius = pan(k, 3);
    if active {
        canvas.fill_pan(&PanRect::new(rect, radius), colors.accent);
    } else {
        canvas.fill_pan(&PanRect::new(rect, radius), colors.edge);
        canvas.fill_pan(
            &PanRect::new(rect.inset(k), radius.saturating_sub(1)),
            colors.window,
        );
    }
    let (face, color) = if active {
        (Face::Strong, colors.on_accent)
    } else {
        (Face::Regular, colors.soft)
    };
    let mid = (
        rect.x0().saturating_add(rect.x1()) / 2,
        rect.y0().saturating_add(rect.y1()) / 2,
    );
    text.line(
        canvas,
        face,
        k.saturating_mul(13),
        label,
        mid,
        Align::Center,
        color,
    );
}

/// Largeur que prend la flèche d'une entrée de légende (unités).
const SENSE_WIDTH: i32 = 13;

/// Une entrée de légende peut commencer par `↓` ou `↑` : la flèche est
/// alors dessinée (la police n'a pas ces signes) et le nom la suit, de sorte
/// que la distinction ne repose pas que sur la couleur.
fn split_sense(name: &str) -> (Option<Trend>, &str) {
    if let Some(rest) = name.strip_prefix('↓') {
        (Some(Trend::Down), rest.trim_start())
    } else if let Some(rest) = name.strip_prefix('↑') {
        (Some(Trend::Up), rest.trim_start())
    } else {
        (None, name)
    }
}

/// Où se pose chaque entrée d'une légende, et la hauteur qu'elle prend :
/// les entrées se suivent sur une ligne et passent à la suivante quand la
/// place manque jusqu'à `right`.
fn lay_out(
    text: &TextPainter,
    origin: Point,
    right: i32,
    k: i32,
    items: &[(Color, &str)],
) -> (Vec<Point>, i32) {
    let px = 12i32.saturating_mul(k);
    let line = 18i32.saturating_mul(k);
    let dot = 8i32.saturating_mul(k);
    let (mut x, mut y) = (origin.x, origin.y);
    let mut spots = Vec::with_capacity(items.len());
    for (_, full) in items {
        let (sense, name) = split_sense(full);
        let arrow = if sense.is_some() {
            SENSE_WIDTH.saturating_mul(k)
        } else {
            0
        };
        let need = dot
            .saturating_add(6i32.saturating_mul(k))
            .saturating_add(arrow)
            .saturating_add(text.width(Face::Regular, px, name));
        if x > origin.x && x.saturating_add(need) > right {
            x = origin.x;
            y = y.saturating_add(line);
        }
        spots.push(Point::new(x, y));
        x = x
            .saturating_add(need)
            .saturating_add(10i32.saturating_mul(k));
    }
    let height = if items.is_empty() {
        0
    } else {
        y.saturating_add(line).saturating_sub(origin.y)
    };
    (spots, height)
}

/// La hauteur qu'aurait la légende de `items` dans `width` pixels : pour
/// placer le graphe dessous avant de la dessiner.
#[must_use]
pub fn legend_height(text: &TextPainter, width: i32, k: i32, items: &[(Color, &str)]) -> i32 {
    lay_out(text, Point::new(0, 0), width, k, items).1
}

/// Légende : une pastille et un nom par série, sur autant de lignes qu'il
/// faut jusqu'à `right`. Rend la hauteur utilisée.
pub fn legend(
    canvas: &mut Canvas<'_>,
    text: &mut TextPainter,
    origin: Point,
    right: i32,
    k: i32,
    colors: &Colors,
    items: &[(Color, &str)],
) -> i32 {
    let (spots, height) = lay_out(text, origin, right, k, items);
    let dot = 8i32.saturating_mul(k);
    for ((color, full), at) in items.iter().zip(spots) {
        let (sense, name) = split_sense(full);
        let cy = at.y.saturating_add(9i32.saturating_mul(k));
        let swatch = Rect::from_ltrb(
            at.x,
            cy.saturating_sub(dot / 2),
            at.x.saturating_add(dot),
            cy.saturating_add(dot / 2),
        );
        canvas.fill_pan(&PanRect::new(swatch, pan(k, 1)), *color);
        let mut text_x =
            at.x.saturating_add(dot)
                .saturating_add(6i32.saturating_mul(k));
        if let Some(sense) = sense {
            let size = 9i32.saturating_mul(k);
            arrow(
                canvas,
                Point::new(text_x.saturating_add(size / 2), cy),
                size,
                sense,
                colors.text,
            );
            text_x = text_x.saturating_add(SENSE_WIDTH.saturating_mul(k));
        }
        // Un nom trop long pour la largeur se raccourcit par « … ».
        let name = text.fit(
            Face::Regular,
            12i32.saturating_mul(k),
            name,
            right.saturating_sub(text_x),
        );
        text.line(
            canvas,
            Face::Regular,
            12i32.saturating_mul(k),
            &name,
            (text_x, cy),
            Align::Start,
            colors.text,
        );
    }
    height
}

/// Barre horizontale pleine à `permille` millièmes.
pub fn meter(
    canvas: &mut Canvas<'_>,
    rect: Rect,
    permille: i64,
    k: i32,
    colors: &Colors,
    color: Color,
) {
    let radius = pan(k, 2);
    canvas.fill_pan(&PanRect::new(rect, radius), colors.track);
    let w = i64::from(rect.width()).saturating_mul(permille.clamp(0, 1000)) / 1000;
    if w <= 0 {
        return;
    }
    let right = i32::try_from(i64::from(rect.x0()).saturating_add(w)).unwrap_or(rect.x1());
    let filled = Rect::from_ltrb(
        rect.x0(),
        rect.y0(),
        right.max(rect.x0().saturating_add(1)),
        rect.y1(),
    );
    canvas.fill_pan(&PanRect::new(filled, radius), color);
}

/// Barre horizontale segmentée : chaque part prend sa largeur (en
/// millièmes de la barre), l'une après l'autre, séparées d'un filet de la
/// couleur de la carte ; le reste est la piste. Lisible même à faible
/// remplissage, contrairement à un anneau mince.
pub fn meter_segments(
    canvas: &mut Canvas<'_>,
    rect: Rect,
    parts: &[(i64, Color)],
    k: i32,
    colors: &Colors,
) {
    let radius = pan(k, 3);
    canvas.fill_pan(&PanRect::new(rect, radius), colors.track);
    let width = i64::from(rect.width());
    let mut done = 0_i64;
    let mut x = i64::from(rect.x0());
    for (i, (permille, color)) in parts.iter().enumerate() {
        done = (done.saturating_add((*permille).clamp(0, 1000))).min(1000);
        let end = i64::from(rect.x0()).saturating_add(width.saturating_mul(done) / 1000);
        let right = end.max(x.saturating_add(1)).min(i64::from(rect.x1()));
        if right > x {
            let part = Rect::from_ltrb(
                i32::try_from(x).unwrap_or(rect.x0()),
                rect.y0(),
                i32::try_from(right).unwrap_or(rect.x1()),
                rect.y1(),
            );
            // Seules les extrémités de la barre sont arrondies.
            let r = if i == 0 { radius } else { pan(k, 0) };
            canvas.fill_pan(&PanRect::new(part, r), *color);
            if i > 0 {
                canvas.fill_rect(
                    Rect::from_ltrb(part.x0(), part.y0(), part.x0().saturating_add(k), part.y1()),
                    colors.card,
                );
            }
        }
        x = right;
    }
}

/// Sens d'une tendance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trend {
    /// Monte.
    Up,
    /// Descend.
    Down,
    /// Ne bouge pas (de plus de `quiet` près).
    Flat,
}

/// La tendance de la dernière valeur de `values` par rapport à celle de
/// `back` cases plus tôt : le sens et l'écart. `quiet` est l'écart sous
/// lequel on ne dit rien. `None` s'il n'y a pas de passé.
#[must_use]
pub fn trend(values: &[i64], back: usize, quiet: i64) -> Option<(Trend, i64)> {
    let last = *values.last()?;
    let before = *values.get(values.len().checked_sub(back.saturating_add(1))?)?;
    let delta = last.saturating_sub(before);
    let sense = if delta.saturating_abs() <= quiet {
        Trend::Flat
    } else if delta > 0 {
        Trend::Up
    } else {
        Trend::Down
    };
    Some((sense, delta))
}

/// Flèche de tendance de `size` pixels, centrée en (`x`, `y`) : un
/// triangle plein vers le haut ou le bas, un tiret quand rien ne bouge.
pub fn arrow(canvas: &mut Canvas<'_>, at: Point, size: i32, sense: Trend, color: Color) {
    let h = size / 2;
    let (l, r) = (at.x.saturating_sub(h), at.x.saturating_add(h));
    let rise = h / 2 + 1;
    let pts = match sense {
        Trend::Up => [
            Point::new(l, at.y.saturating_add(rise)),
            Point::new(r, at.y.saturating_add(rise)),
            Point::new(at.x, at.y.saturating_sub(h)),
        ],
        Trend::Down => [
            Point::new(l, at.y.saturating_sub(rise)),
            Point::new(r, at.y.saturating_sub(rise)),
            Point::new(at.x, at.y.saturating_add(h)),
        ],
        Trend::Flat => {
            let bar = size / 8;
            canvas.fill_rect(
                Rect::from_ltrb(
                    l,
                    at.y.saturating_sub(bar),
                    r,
                    at.y.saturating_add(bar).saturating_add(1),
                ),
                color,
            );
            return;
        }
    };
    let poly: Vec<PointF> = pts.iter().map(|p| PointF::from_point(*p)).collect();
    let mut rast = Rasterizer::new();
    rast.polygon(&poly);
    canvas.fill_path(&mut rast, FillRule::NonZero, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trends_compare_with_the_past_and_stay_quiet_when_small() {
        assert_eq!(trend(&[1, 2, 3, 10], 3, 0), Some((Trend::Up, 9)));
        assert_eq!(trend(&[10, 5, 5, 4], 3, 0), Some((Trend::Down, -6)));
        assert_eq!(trend(&[10, 5, 5, 11], 3, 2), Some((Trend::Flat, 1)));
        assert_eq!(trend(&[1, 2], 3, 0), None);
        assert_eq!(trend(&[], 0, 0), None);
        assert_eq!(
            trend(&[i64::MIN, i64::MAX], 1, 0).map(|t| t.0),
            Some(Trend::Up)
        );
    }
}
