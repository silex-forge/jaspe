//! Les séries de mesures : courbe, aire (pleine, pâle ou qui s'estompe),
//! aire empilée, barres, mini-courbe, et le point final qui dit sa valeur.

use alloc::vec::Vec;

use jaspe_geom::{Fixed, PanRect, PointF, Rect};
use jaspe_raster::{Canvas, Color};

use crate::colors::{Colors, mix};
use crate::plot::{Plot, fill, stroke};
use crate::scale::Axis;
use crate::text::{Align, Face, TextPainter};

/// Ce qui remplit le dessous d'une courbe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// Rien.
    None,
    /// Une teinte pâle, uniforme.
    Tint,
    /// Une teinte qui s'estompe vers le bas : des bandes de couleurs
    /// calculées, opaques, sans transparence.
    Fade,
}

/// Une série à tracer.
#[derive(Clone, Copy, Debug)]
pub struct Series<'a> {
    /// Les valeurs, de la plus ancienne à la plus récente.
    pub values: &'a [i64],
    /// La couleur du trait.
    pub color: Color,
    /// Le dessous.
    pub fill: Fill,
    /// L'épaisseur du trait, en quarts d'unité de l'interface.
    pub width: i32,
    /// Le texte du point final (sa valeur), si on le veut.
    pub marker: Option<&'a str>,
}

impl<'a> Series<'a> {
    /// Courbe fine de `values`, sans dessous ni point final.
    #[must_use]
    pub const fn new(values: &'a [i64], color: Color) -> Self {
        Self {
            values,
            color,
            fill: Fill::None,
            width: 6,
            marker: None,
        }
    }

    /// Avec un dessous.
    #[must_use]
    pub const fn filled(mut self, fill: Fill) -> Self {
        self.fill = fill;
        self
    }

    /// Avec un trait de `quarters` quarts d'unité.
    #[must_use]
    pub const fn thick(mut self, quarters: i32) -> Self {
        self.width = quarters;
        self
    }

    /// Avec un point final qui dit `text`.
    #[must_use]
    pub const fn ending(mut self, text: &'a str) -> Self {
        self.marker = Some(text);
        self
    }
}

fn width_of(plot: &Plot, quarters: i32) -> Fixed {
    Fixed::from_ratio(plot.k.saturating_mul(quarters), 4)
}

/// Trace une série : le dessous, le trait, le point final.
pub fn series(
    canvas: &mut Canvas<'_>,
    text: &mut TextPainter,
    plot: &Plot,
    colors: &Colors,
    s: &Series<'_>,
) {
    let points = plot.points(s.values);
    match s.fill {
        Fill::None => {}
        Fill::Tint => under(canvas, plot, &points, colors.tint(s.color)),
        Fill::Fade => fade(canvas, plot, &points, colors, s.color),
    }
    canvas.set_clip(PanRect::plain(plot.clip_rect()));
    stroke(canvas, &points, false, width_of(plot, s.width), s.color);
    canvas.reset_clip();
    if let (Some(last), Some(label)) = (points.last().copied(), s.marker) {
        end_marker(canvas, text, plot, colors, (&points, last), label, s.color);
    }
}

/// Le polygone du dessous d'une courbe : ses points, puis le bas.
fn under_polygon(plot: &Plot, points: &[PointF]) -> Vec<PointF> {
    let (Some(first), Some(last)) = (points.first().copied(), points.last().copied()) else {
        return Vec::new();
    };
    let mut poly = points.to_vec();
    poly.push(PointF::new(last.x, plot.bottom()));
    poly.push(PointF::new(first.x, plot.bottom()));
    poly
}

fn under(canvas: &mut Canvas<'_>, plot: &Plot, points: &[PointF], color: Color) {
    let poly = under_polygon(plot, points);
    if poly.is_empty() {
        return;
    }
    canvas.set_clip(PanRect::plain(plot.rect));
    fill(canvas, &poly, color);
    canvas.reset_clip();
}

/// Part de la couleur (millièmes) en haut et en bas d'un dessous qui
/// s'estompe.
const FADE_TOP: u32 = 360;
const FADE_BOTTOM: u32 = 40;
/// Bandes d'un dessous qui s'estompe, au plus.
const MAX_BANDS: i64 = 48;

/// Le dessous qui s'estompe : des bandes horizontales de quatre unités,
/// chacune d'une teinte mélangée à la carte, du plus soutenu en haut de
/// la zone au plus pâle en bas.
fn fade(canvas: &mut Canvas<'_>, plot: &Plot, points: &[PointF], colors: &Colors, color: Color) {
    let poly = under_polygon(plot, points);
    if poly.is_empty() {
        return;
    }
    let (top, bottom) = (plot.rect.y0(), plot.rect.y1());
    let height = i64::from(bottom.saturating_sub(top).max(1));
    // Quatre unités par bande, mais jamais plus de quarante-huit bandes :
    // une zone démesurée ne coûte pas davantage.
    let band = i32::try_from((height + MAX_BANDS - 1) / MAX_BANDS)
        .unwrap_or(i32::MAX)
        .max(plot.k.saturating_mul(4))
        .max(1);
    let mut y = top;
    while y < bottom {
        let next = y.saturating_add(band).min(bottom);
        let mid = i64::from(y.saturating_add(next) / 2 - top);
        let span = i64::from(FADE_TOP) - i64::from(FADE_BOTTOM);
        let part = i64::from(FADE_TOP) - span * mid / height;
        let shade = mix(color, colors.card, u32::try_from(part).unwrap_or(0));
        let clip = Rect::from_ltrb(plot.rect.x0(), y, plot.rect.x1(), next);
        canvas.set_clip(PanRect::plain(clip));
        fill(canvas, &poly, shade);
        y = next;
    }
    canvas.reset_clip();
}

/// Le point final : un disque, et sa valeur dans une étiquette au bord
/// droit, au-dessus du point quand la place le permet.
fn end_marker(
    canvas: &mut Canvas<'_>,
    text: &mut TextPainter,
    plot: &Plot,
    colors: &Colors,
    (points, at): (&[PointF], PointF),
    label: &str,
    color: Color,
) {
    let k = plot.k;
    canvas.set_clip(PanRect::plain(plot.clip_rect()));
    stroke(
        canvas,
        &[at],
        false,
        Fixed::from_int(k.saturating_mul(5)),
        colors.card,
    );
    stroke(
        canvas,
        &[at],
        false,
        Fixed::from_int(k.saturating_mul(3)),
        color,
    );
    canvas.reset_clip();
    let px = k.saturating_mul(11);
    let (w, h) = (
        text.width(Face::Mono, px, label),
        px.saturating_add(k.saturating_mul(6)),
    );
    let right = plot.rect.x1().saturating_sub(k.saturating_mul(9));
    let dot_y = at.y.round();
    let tag_at = |top: i32| {
        Rect::from_ltrb(
            right.saturating_sub(w).saturating_sub(k.saturating_mul(5)),
            top,
            right.saturating_add(k.saturating_mul(5)),
            top.saturating_add(h),
        )
    };
    // Au-dessus du point, ou dessous : du côté où la courbe ne passe pas
    // sous l'étiquette ; le haut du tracé est préféré, puis le bas.
    let above = dot_y.saturating_sub(h).saturating_sub(k.saturating_mul(5));
    let below = dot_y.saturating_add(k.saturating_mul(7));
    let fits = |top: i32| top >= plot.rect.y0() && top.saturating_add(h) <= plot.rect.y1();
    let (up, down) = (tag_at(above), tag_at(below));
    let (hit_up, hit_down) = (
        if fits(above) {
            curve_hits(points, &up, k)
        } else {
            usize::MAX
        },
        if fits(below) {
            curve_hits(points, &down, k)
        } else {
            usize::MAX
        },
    );
    let tag = if hit_up == usize::MAX && hit_down == usize::MAX {
        // Ni l'un ni l'autre ne tient : au plus près du point, dans le tracé.
        let top = above.max(plot.rect.y0());
        tag_at(top)
    } else if hit_up <= hit_down {
        up
    } else {
        down
    };
    let top = tag.y0();
    let pan = u32::try_from(k.saturating_mul(2)).unwrap_or(2);
    canvas.fill_pan(&PanRect::new(tag, pan), color);
    canvas.fill_pan(
        &PanRect::new(tag.inset(k), pan.saturating_sub(1)),
        colors.card,
    );
    text.line(
        canvas,
        Face::Mono,
        px,
        label,
        (right, top.saturating_add(h / 2)),
        Align::End,
        colors.text,
    );
}

/// Combien de pixels de la courbe passent dans `tag` (marge de deux
/// unités) : l'étiquette ne doit pas masquer le trait. Le travail est
/// borné par la taille de l'étiquette, jamais par la longueur des
/// segments : une courbe hostile (coordonnées démesurées) ne le prolonge pas.
#[must_use]
pub fn curve_hits(points: &[PointF], tag: &Rect, k: i32) -> usize {
    let tag = tag.inset(k.saturating_mul(-2));
    let (tx0, tx1) = (i64::from(tag.x0()), i64::from(tag.x1()));
    let (ty0, ty1) = (i64::from(tag.y0()), i64::from(tag.y1()));
    let mut hits = 0usize;
    for pair in points.windows(2) {
        let [a, b] = pair else { continue };
        let (x0, y0) = (i64::from(a.x.round()), i64::from(a.y.round()));
        let (x1, y1) = (i64::from(b.x.round()), i64::from(b.y.round()));
        // Le segment vu de l'étiquette : rien à compter hors de sa boîte.
        if x0.max(x1) < tx0 || x0.min(x1) >= tx1 || y0.max(y1) < ty0 || y0.min(y1) >= ty1 {
            continue;
        }
        if x0 == x1 {
            // Vertical : les lignes de l'étiquette que le segment couvre.
            let lo = y0.min(y1).max(ty0);
            let hi = y0.max(y1).min(ty1.saturating_sub(1));
            if x0 >= tx0 && x0 < tx1 && hi >= lo {
                hits = hits.saturating_add(usize::try_from(hi - lo + 1).unwrap_or(0));
            }
            continue;
        }
        // Une colonne par abscisse de l'étiquette que le segment traverse.
        let (left, right) = (x0.min(x1).max(tx0), x0.max(x1).min(tx1.saturating_sub(1)));
        let mut x = left;
        while x <= right {
            let y = y0 + (y1 - y0) * (x - x0) / (x1 - x0);
            if y >= ty0 && y < ty1 {
                hits = hits.saturating_add(1);
            }
            x += 1;
        }
    }
    if let [only] = points
        && only.x.round() >= tag.x0()
        && only.x.round() < tag.x1()
        && only.y.round() >= tag.y0()
        && only.y.round() < tag.y1()
    {
        hits = 1;
    }
    hits
}

/// Courbe de `values`.
pub fn line(canvas: &mut Canvas<'_>, plot: &Plot, values: &[i64], color: Color) {
    let points = plot.points(values);
    canvas.set_clip(PanRect::plain(plot.clip_rect()));
    stroke(canvas, &points, false, width_of(plot, 6), color);
    canvas.reset_clip();
}

/// Le dessous d'une courbe, plein de `color`.
pub fn area(canvas: &mut Canvas<'_>, plot: &Plot, values: &[i64], color: Color) {
    under(canvas, plot, &plot.points(values), color);
}

/// Courbe sur une aire pâle : la forme habituelle d'une mesure.
pub fn line_area(
    canvas: &mut Canvas<'_>,
    plot: &Plot,
    values: &[i64],
    colors: &Colors,
    color: Color,
) {
    area(canvas, plot, values, colors.tint(color));
    line(canvas, plot, values, color);
}

/// Les sommes cumulées des couches, la première en bas, sur les cases
/// que toutes ont.
#[must_use]
pub fn cumulate(layers: &[&[i64]]) -> Vec<Vec<i64>> {
    let len = layers.iter().map(|l| l.len()).min().unwrap_or(0);
    let mut cumulative: Vec<Vec<i64>> = Vec::with_capacity(layers.len());
    for (i, layer) in layers.iter().enumerate() {
        let below = i.checked_sub(1).and_then(|j| cumulative.get(j));
        let sum: Vec<i64> = layer
            .iter()
            .rev()
            .take(len)
            .rev()
            .enumerate()
            .map(|(t, v)| {
                v.max(&0)
                    .saturating_add(below.and_then(|b| b.get(t)).copied().unwrap_or(0))
            })
            .collect();
        cumulative.push(sum);
    }
    cumulative
}

/// Aire empilée : `layers[0]` en bas. Chaque couche est une aire pleine de
/// sa couleur, tracée du haut vers le bas ; une fine ligne de la couleur de
/// la carte les sépare.
pub fn stacked_area(
    canvas: &mut Canvas<'_>,
    plot: &Plot,
    layers: &[&[i64]],
    palette: &[Color],
    colors: &Colors,
) {
    let cumulative = cumulate(layers);
    for (i, top) in cumulative.iter().enumerate().rev() {
        let color = palette.get(i).copied().unwrap_or(colors.ink);
        area(canvas, plot, top, color);
    }
    canvas.set_clip(PanRect::plain(plot.clip_rect()));
    for top in &cumulative {
        stroke(
            canvas,
            &plot.points(top),
            false,
            Fixed::from_int(plot.k),
            colors.card,
        );
    }
    canvas.reset_clip();
}

/// Barres verticales, une par case de temps.
pub fn bars(canvas: &mut Canvas<'_>, plot: &Plot, values: &[i64], color: Color) {
    let n = values.len().min(plot.slots);
    if n == 0 {
        return;
    }
    let slots = i64::try_from(plot.slots.max(1)).unwrap_or(1);
    let w = i64::from(plot.rect.width());
    let first = plot.slots.saturating_sub(n);
    let gap = i64::from(plot.k);
    for (i, v) in values
        .iter()
        .skip(values.len().saturating_sub(n))
        .enumerate()
    {
        let s = i64::try_from(first.saturating_add(i)).unwrap_or(0);
        let x0 = i64::from(plot.rect.x0()).saturating_add(s.saturating_mul(w) / slots);
        let x1 = i64::from(plot.rect.x0())
            .saturating_add(s.saturating_add(1).saturating_mul(w) / slots)
            .saturating_sub(gap)
            .max(x0.saturating_add(1));
        let r = Rect::from_ltrb(
            i32::try_from(x0).unwrap_or(0),
            plot.y_px(*v).min(plot.rect.y1().saturating_sub(1)),
            i32::try_from(x1).unwrap_or(0),
            plot.rect.y1(),
        );
        canvas.fill_rect(r, color);
    }
}

/// Mini-courbe sans axes dans `rect` : une ligne, son aire estompée et un
/// point sur la dernière valeur. `max` est le haut de l'échelle.
pub fn sparkline(
    canvas: &mut Canvas<'_>,
    rect: Rect,
    values: &[i64],
    (max, slots): (i64, usize),
    k: i32,
    colors: &Colors,
    color: Color,
) {
    let plot = Plot {
        rect: rect.inset(k),
        slots: slots.max(2),
        axis: Axis::fixed(max.max(1), max.max(1)),
        k,
    };
    let points = plot.points(values);
    fade(canvas, &plot, &points, colors, color);
    canvas.set_clip(PanRect::plain(plot.clip_rect()));
    stroke(canvas, &points, false, width_of(&plot, 6), color);
    if let Some(last) = points.last().copied() {
        stroke(
            canvas,
            &[last],
            false,
            Fixed::from_int(k.saturating_mul(4)),
            color,
        );
    }
    canvas.reset_clip();
}
