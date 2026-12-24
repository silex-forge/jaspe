//! Les axes : quadrillage et valeurs à gauche, temps dessous, et le cadre
//! qui les règle ensemble — la place des étiquettes, la zone de tracé qui
//! reste — pour que tous les graphes soient gradués de la même façon.

use jaspe_geom::Rect;
use jaspe_raster::{Canvas, Color};

use crate::colors::Colors;
use crate::plot::Plot;
use crate::scale::{Axis, Quantity};
use crate::text::{Align, Face, TextPainter};

/// Corps des graduations, en unités de l'interface.
pub const TICK_PX: i32 = 11;

fn hline(canvas: &mut Canvas<'_>, plot: &Plot, y: i32, color: Color) {
    let top = y.saturating_sub(plot.k / 2);
    canvas.fill_rect(
        Rect::from_ltrb(
            plot.rect.x0(),
            top,
            plot.rect.x1(),
            top.saturating_add(plot.k),
        ),
        color,
    );
}

/// Graduations : lignes horizontales à chaque pas, ligne de base, et
/// valeurs à gauche (alignées à droite contre le tracé), dans l'unité du
/// haut de l'axe.
pub fn y_axis(
    canvas: &mut Canvas<'_>,
    text: &mut TextPainter,
    plot: &Plot,
    colors: &Colors,
    q: Quantity,
) {
    let px = TICK_PX.saturating_mul(plot.k);
    let gap = plot.k.saturating_mul(6);
    let top = plot.axis.max;
    let tick = |canvas: &mut Canvas<'_>, text: &mut TextPainter, v: i64, y: i32| {
        text.line(
            canvas,
            Face::Mono,
            px,
            &q.tick(v, top),
            (plot.rect.x0().saturating_sub(gap), y),
            Align::End,
            colors.soft,
        );
    };
    // Les lignes à chaque pas ; les valeurs seulement quand elles ne
    // s'empilent pas : la base, puis le haut, puis les intermédiaires qui
    // gardent une hauteur de texte d'écart avec toutes les précédentes.
    hline(canvas, plot, plot.rect.y1(), colors.edge);
    tick(canvas, text, 0, plot.rect.y1());
    let mut drawn = alloc::vec![plot.rect.y1()];
    let ticks: alloc::vec::Vec<i64> = plot.axis.ticks().collect();
    for &v in &ticks {
        hline(canvas, plot, plot.y_px(v), colors.grid);
    }
    for &v in ticks.iter().rev() {
        let y = plot.y_px(v);
        if drawn
            .iter()
            .all(|&d: &i32| d.abs_diff(y) >= px.unsigned_abs())
        {
            tick(canvas, text, v, y);
            drawn.push(y);
        }
    }
}

/// Graduations du temps sous le tracé : `(case, texte)`, le texte centré
/// sous la case (aligné au bord aux deux extrémités). Quand la zone est
/// trop étroite pour tous les textes, ceux du milieu s'effacent : le
/// premier et le dernier restent, et rien ne se chevauche.
pub fn x_axis(
    canvas: &mut Canvas<'_>,
    text: &mut TextPainter,
    plot: &Plot,
    colors: &Colors,
    labels: &[(usize, &str)],
) {
    let k = plot.k;
    let px = TICK_PX.saturating_mul(k);
    let mid = plot.rect.y1().saturating_add(k.saturating_mul(11));
    let gap = k.saturating_mul(10);
    let last_slot = plot.slots.saturating_sub(1);
    // Où chaque texte se pose : (bord gauche, bord droit, ancre, calage).
    let place = |text: &TextPainter, slot: usize, name: &str| {
        let x = i32::try_from(plot.x_raw(slot) / 256).unwrap_or(0);
        let w = text.width(Face::Mono, px, name);
        let (left, anchor, align) = if slot == 0 {
            (x, x, Align::Start)
        } else if slot >= last_slot {
            (
                x.saturating_add(k).saturating_sub(w),
                x.saturating_add(k),
                Align::End,
            )
        } else {
            (x.saturating_sub(w / 2), x, Align::Center)
        };
        (left, left.saturating_add(w), anchor, align, x)
    };
    // Le dernier texte réserve sa place ; les autres passent de gauche à
    // droite s'ils tiennent entre le texte d'avant et lui.
    let reserved = labels
        .iter()
        .find(|(slot, _)| *slot >= last_slot)
        .map_or(i32::MAX, |(slot, name)| place(text, *slot, name).0);
    let mut edge = i32::MIN;
    for (slot, name) in labels {
        let (left, right, anchor, align, x) = place(text, *slot, name);
        let is_last = *slot >= last_slot;
        if !is_last && (left < edge.saturating_add(gap) || right.saturating_add(gap) > reserved) {
            continue;
        }
        canvas.fill_rect(
            Rect::from_ltrb(
                x,
                plot.rect.y1(),
                x.saturating_add(k),
                plot.rect.y1().saturating_add(k.saturating_mul(3)),
            ),
            colors.edge,
        );
        text.line(
            canvas,
            Face::Mono,
            px,
            name,
            (anchor, mid),
            align,
            colors.soft,
        );
        edge = right;
    }
}

/// Ce qu'un graphe gradue.
#[derive(Clone, Copy, Debug)]
pub struct Axes<'a> {
    /// L'axe vertical.
    pub axis: Axis,
    /// Les cases de temps montrées.
    pub slots: usize,
    /// Ce que l'axe mesure.
    pub quantity: Quantity,
    /// Les graduations du temps (`None` : pas d'axe du temps).
    pub time: Option<&'a [(usize, &'a str)]>,
}

/// Largeur de la marge gauche d'un tracé : celle de la **plus large**
/// graduation (« 1,5 Mo/s » est plus large que « 0 Mo/s » et que le
/// maximum), plus l'espace avant le tracé. Jamais une graduation coupée.
#[must_use]
pub fn y_gutter(text: &TextPainter, k: i32, axis: Axis, q: Quantity) -> i32 {
    let px = TICK_PX.saturating_mul(k);
    let mut widest = text
        .width(Face::Mono, px, &q.tick(axis.max, axis.max))
        .max(text.width(Face::Mono, px, &q.tick(0, axis.max)));
    for v in axis.ticks() {
        widest = widest.max(text.width(Face::Mono, px, &q.tick(v, axis.max)));
    }
    widest.saturating_add(k.saturating_mul(10))
}

/// Place les axes dans `outer` et rend la zone de tracé qui reste, ou
/// `None` quand `outer` est trop petite pour un graphe lisible (la marge
/// gauche vient de [`y_gutter`]).
pub fn frame(
    canvas: &mut Canvas<'_>,
    text: &mut TextPainter,
    colors: &Colors,
    k: i32,
    outer: Rect,
    axes: &Axes<'_>,
) -> Option<Plot> {
    let px = TICK_PX.saturating_mul(k);
    let gutter = y_gutter(text, k, axes.axis, axes.quantity);
    let below = if axes.time.is_some() { 24 } else { 6 };
    let rect = Rect::from_ltrb(
        outer.x0().saturating_add(gutter),
        outer.y0().saturating_add(k.saturating_mul(6)),
        outer.x1().saturating_sub(k.saturating_mul(4)),
        outer.y1().saturating_sub(k.saturating_mul(below)),
    );
    if rect.width() < 20 || rect.height() < 12 {
        return None;
    }
    let plot = Plot {
        rect,
        slots: axes.slots,
        axis: axes.axis,
        k,
    };
    y_axis(canvas, text, &plot, colors, axes.quantity);
    if let Some(labels) = axes.time {
        // Le nombre de graduations ne dépend que de la largeur de la case
        // (et non de celle des étiquettes verticales) : des cartes de même
        // largeur graduent le temps de la même façon.
        let widest = labels
            .iter()
            .map(|(_, name)| text.width(Face::Mono, px, name))
            .max()
            .unwrap_or(0);
        let room = i32::try_from(outer.width())
            .unwrap_or(i32::MAX)
            .saturating_sub(gutter_nominal(k));
        let fit =
            usize::try_from(room / widest.saturating_add(k.saturating_mul(22)).max(1)).unwrap_or(1);
        let shown = thin(labels, fit.max(2));
        x_axis(canvas, text, &plot, colors, &shown);
    }
    Some(plot)
}

/// Largeur de réserve que l'on retire à la case avant de compter les
/// graduations du temps (ordre de grandeur de la marge des valeurs).
const fn gutter_nominal(k: i32) -> i32 {
    k.saturating_mul(40)
}

/// Garde au plus `fit` graduations : la première, la dernière, et des
/// intermédiaires à pas régulier.
fn thin<'a>(labels: &[(usize, &'a str)], fit: usize) -> alloc::vec::Vec<(usize, &'a str)> {
    let n = labels.len();
    if n <= fit {
        return labels.to_vec();
    }
    let inner = n.saturating_sub(2);
    let want = fit.saturating_sub(2);
    if want == 0 {
        return alloc::vec![labels[0], labels[n - 1]];
    }
    let step = inner.div_ceil(want).max(1);
    // Les intermédiaires sont gardés à partir de la fin, de sorte que les
    // plus proches de « maintenant » restent.
    let mut keep: alloc::vec::Vec<(usize, &str)> = alloc::vec![labels[0]];
    for (i, l) in labels.iter().enumerate().take(n - 1).skip(1) {
        if (n - 1 - i).is_multiple_of(step) {
            keep.push(*l);
        }
    }
    keep.push(labels[n - 1]);
    keep
}
