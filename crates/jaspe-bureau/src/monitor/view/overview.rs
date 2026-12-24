//! La vue d'ensemble : processeur et mémoire en haut, réseau, disque,
//! interruptions et appels IPC dessous.

use alloc::format;
use alloc::vec::Vec;

use jaspe_charts::{
    Align, Axes, Axis, Face, Fill, Quantity, bytes, frame, meter_segments, nice_axis, percent,
    sparkline, stacked_area,
};
use jaspe_geom::Rect;
use jaspe_raster::Color;

use super::{Ctx, Line, Metric, NOT_MEASURED, Value};
use crate::monitor::domain::{self, Domain};
use crate::monitor::history::{History, Range, Tick};

/// Largeur d'une case de cœur (unités) : le numéro, la part « 100 % » et
/// leurs marges.
const CORE_CELL_W: i32 = 58;
/// Hauteur (unités) gardée à la courbe du total au-dessus de la grille.
const CHART_MIN: i32 = 60;

/// Part du haut de la vue (millièmes de sa hauteur).
const TOP_ROW: i32 = 560;

/// Où se posent les cartes de la vue d'ensemble : le processeur et la
/// mémoire en haut, les quatre petites cartes dessous. Sans rien tracer,
/// pour pouvoir être vérifié seul.
#[derive(Clone, Copy, Debug)]
pub(super) struct OverviewLayout {
    pub cpu: Rect,
    pub memory: Rect,
    pub row: [Rect; 4],
}

pub(super) fn overview_layout(body: Rect, k: i32) -> OverviewLayout {
    let gap = 12 * k;
    let tall = (body.height() as i32 - gap) * TOP_ROW / 1000;
    let row1 = Rect::from_ltrb(body.x0(), body.y0(), body.x1(), body.y0() + tall);
    let row2 = Rect::from_ltrb(body.x0(), row1.y1() + gap, body.x1(), body.y1());
    let split = body.x0() + (body.width() as i32 - gap) * 580 / 1000;
    let quarter = (row2.width() as i32 - 3 * gap) / 4;
    let col = |i: i32| {
        let x = row2.x0() + i * (quarter + gap);
        Rect::from_ltrb(
            x,
            row2.y0(),
            if i == 3 { row2.x1() } else { x + quarter },
            row2.y1(),
        )
    };
    OverviewLayout {
        cpu: Rect::from_ltrb(row1.x0(), row1.y0(), split, row1.y1()),
        memory: Rect::from_ltrb(split + gap, row1.y0(), row1.x1(), row1.y1()),
        row: [col(0), col(1), col(2), col(3)],
    }
}

impl Ctx<'_, '_> {
    pub(in crate::monitor) fn overview(&mut self, h: &History, range: Range, body: Rect) {
        let l = overview_layout(body, self.k);
        self.cpu_card(h, range, l.cpu);
        self.memory_card(h, range, l.memory);
        let col = |i: usize| l.row[i];
        self.pair(
            h,
            range,
            col(0),
            (
                domain::NETWORK,
                "Réseau",
                ["↓ Reçu", "↑ Émis", "reçu + émis"],
            ),
            domain::NETWORK_SERIES,
            |t| (t.rx, t.tx),
        );
        self.pair(
            h,
            range,
            col(1),
            (
                domain::DISK,
                "Disque",
                ["↓ Lu", "↑ Écrit", "lecture + écriture"],
            ),
            domain::DISK_SERIES,
            |t| (t.read, t.write),
        );
        self.single(h, range, col(2), (domain::IRQ, "Interruptions"), |t| t.irq);
        self.single(h, range, col(3), (domain::IPC, "Appels IPC"), |t| t.ipc);
    }

    pub(super) fn cpu_card(&mut self, h: &History, range: Range, rect: Rect) {
        let k = self.k;
        let cores = h.cores();
        let total = h.series(range, |t| t.total);
        let sub = format!(
            "{cores} cœurs logiques · moyenne {} · pic {}",
            percent(h.mean(range, |t| t.total)),
            percent(h.peak(range, |t| t.total))
        );
        let top = self.head(
            rect,
            domain::CPU,
            ("Processeur", &sub),
            &Value::of(&total, Quantity::Percent),
        );
        // La grille des cœurs en bas, la courbe du total au-dessus. Autant
        // de colonnes (8 au plus) que la largeur en porte avec leur numéro et
        // leur part ; des rangées moins hautes (sans courbe), voire pas de
        // grille, plutôt qu'une grille hors de la carte ou des textes
        // empilés.
        let inner_w = rect.width() as i32 - 28 * k;
        let fits = usize::try_from(inner_w / (CORE_CELL_W * k)).unwrap_or(0);
        let per_row = fits.min(if rect.width() as i32 >= 460 * k { 8 } else { 4 });
        let (per_row, rows) = if per_row == 0 || cores == 0 {
            (1, 0)
        } else {
            (per_row, cores.div_ceil(per_row) as i32)
        };
        let room = rect.y1() - 10 * k - top - CHART_MIN * k;
        let cell_h = if rows == 0 {
            0
        } else {
            (room / rows).min(40 * k)
        };
        let shown = rows > 0 && cell_h >= 14 * k;
        let grid_h = if shown { rows * cell_h + 4 * k } else { 0 };
        let chart_bottom = rect.y1() - 10 * k - grid_h;
        let blue = self.c.data(domain::CPU.hue);
        let marker = Some(percent(total.last().copied().unwrap_or(0)));
        self.chart(
            Rect::from_ltrb(rect.x0() + 14 * k, top, rect.x1() - 12 * k, chart_bottom),
            &[Line {
                values: &total,
                color: blue,
                fill: Fill::Fade,
                marker,
            }],
            Quantity::Percent,
            Axis::fixed(1000, 250),
            range,
        );
        let cell_w = inner_w / per_row as i32;
        for core in 0..if shown { cores } else { 0 } {
            let (col, row) = ((core % per_row) as i32, (core / per_row) as i32);
            let x0 = rect.x0() + 14 * k + col * cell_w;
            let y0 = chart_bottom + 6 * k + row * cell_h;
            let values = h.core(range, core);
            let last = values.last().copied().unwrap_or(0);
            let heat = self.c.heat(last);
            self.txt(
                Face::Mono,
                10,
                &format!("{core}"),
                (x0 + 4 * k, y0 + 6 * k),
                Align::Start,
                self.c.soft,
            );
            let text = if last >= 700 { heat } else { self.c.text };
            self.txt(
                Face::Mono,
                10,
                &percent(last),
                (x0 + cell_w - 8 * k, y0 + 6 * k),
                Align::End,
                text,
            );
            if cell_h >= 28 * k {
                let spark = Rect::from_ltrb(
                    x0 + 4 * k,
                    y0 + 14 * k,
                    x0 + cell_w - 8 * k,
                    y0 + cell_h - 3 * k,
                );
                // Le fond marque l'échelle de la case : de 0 % en bas à
                // 100 % en haut, la même pour tous les cœurs.
                self.cv.fill_rect(spark, self.c.track);
                sparkline(
                    self.cv,
                    spark,
                    &values,
                    (1000, range.slots()),
                    k,
                    &self.c,
                    heat,
                );
            }
        }
    }

    pub(super) fn memory_card(&mut self, h: &History, range: Range, rect: Rect) {
        let k = self.k;
        let tick = h.now();
        let total = tick.map_or(1, |t| t.mem_total).max(1);
        let layers: Vec<Vec<i64>> = (0..4).map(|i| h.series(range, move |t| t.mem[i])).collect();
        let used_series = h.series(range, |t| t.mem.iter().sum::<i64>());
        let measured = h.measured();
        let free = measured
            .free
            .map_or_else(|| NOT_MEASURED.into(), |v| bytes(natural(v)));
        let sub = format!("sur {} · libre {free}", bytes(natural(total)));
        let top = self.head(
            rect,
            domain::MEMORY,
            ("Mémoire", &sub),
            &Value::of(&used_series, Quantity::Bytes),
        );
        // Une barre segmentée sous le total (lisible même à faible
        // remplissage), puis la légende des usages sur deux colonnes.
        let (left, right) = (rect.x0() + 14 * k, rect.x1() - 14 * k);
        let bar = Rect::from_ltrb(left, top + 2 * k, right, top + 16 * k);
        let parts: Vec<(i64, Color)> = (0..4)
            .map(|i| {
                (
                    tick.map_or(0, |t| t.mem[i]) * 1000 / total,
                    self.c.data(domain::MEMORY_LAYERS[i]),
                )
            })
            .collect();
        meter_segments(self.cv, bar, &parts, k, &self.c);
        let names = ["Noyau", "Services", "Tampons de fichiers", "Pilotes"];
        let value_of = |i: usize| {
            if (i == 0 && !measured.kernel) || (i == 2 && !measured.buffers) {
                NOT_MEASURED.into()
            } else {
                bytes(natural(tick.map_or(0, |t| t.mem[i])))
            }
        };
        // Deux colonnes si chaque nom et sa valeur y tiennent, sinon une.
        let need = names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                14 * k
                    + self.width(Face::Regular, 12, n)
                    + 8 * k
                    + self.width(Face::Mono, 12, &value_of(i))
                    + 16 * k
            })
            .max()
            .unwrap_or(0);
        let cols = if need <= (right - left) / 2 { 2 } else { 1 };
        let col_w = (right - left) / cols;
        let mut below = bar.y1() + 8 * k;
        for (i, name) in names.iter().enumerate() {
            let (col, row) = (i as i32 % cols, i as i32 / cols);
            let x0 = left + col * col_w;
            let cy = bar.y1() + 16 * k + row * 18 * k;
            if cy + 8 * k > rect.y1() {
                break;
            }
            below = cy + 10 * k;
            let dot = Rect::from_ltrb(x0, cy - 4 * k, x0 + 8 * k, cy + 4 * k);
            self.cv.fill_pan(
                &jaspe_geom::PanRect::new(dot, 2 * k as u32),
                self.c.data(domain::MEMORY_LAYERS[i]),
            );
            let value = value_of(i);
            let value_w = self.width(Face::Mono, 12, &value);
            let name = self.fit(Face::Regular, 12, name, col_w - 30 * k - value_w - 8 * k);
            self.txt(
                Face::Regular,
                12,
                &name,
                (x0 + 14 * k, cy),
                Align::Start,
                self.c.text,
            );
            self.txt(
                Face::Mono,
                12,
                &value,
                (x0 + col_w - 16 * k, cy),
                Align::End,
                self.c.text,
            );
        }
        let outer = Rect::from_ltrb(
            rect.x0() + 14 * k,
            (top + 70 * k).max(below),
            rect.x1() - 12 * k,
            rect.y1() - 10 * k,
        );
        let slices: Vec<&[i64]> = layers.iter().map(Vec::as_slice).collect();
        let peak = used_series.iter().copied().max().unwrap_or(0);
        let axes = Axes {
            axis: nice_axis(peak, 3),
            slots: range.slots(),
            quantity: Quantity::Bytes,
            time: Some(range.labels()),
        };
        if let Some(plot) = frame(self.cv, self.t, &self.c, k, outer, &axes) {
            let palette = domain::MEMORY_LAYERS.map(|i| self.c.data(i));
            stacked_area(self.cv, &plot, &slices, &palette, &self.c);
        }
    }

    /// Une carte à deux séries (réseau, disque) : le total en tête, chaque
    /// série nommée avec sa valeur.
    pub(super) fn pair(
        &mut self,
        h: &History,
        range: Range,
        rect: Rect,
        (domain, title, names): (Domain, &str, [&str; 3]),
        series: [usize; 2],
        pick: fn(&Tick) -> (i64, i64),
    ) {
        let first = h.series(range, |t| pick(t).0);
        let second = h.series(range, |t| pick(t).1);
        let sum: Vec<i64> = first
            .iter()
            .zip(&second)
            .map(|(a, b)| a.saturating_add(*b))
            .collect();
        let (a, b) = (self.c.data(series[0]), self.c.data(series[1]));
        let (na, nb) = (
            first.last().copied().unwrap_or(0),
            second.last().copied().unwrap_or(0),
        );
        let peak = first.iter().chain(&second).copied().max().unwrap_or(0);
        let q = Quantity::Rate;
        let measured = h.measured();
        let known = if series == domain::NETWORK_SERIES {
            measured.net
        } else {
            measured.disk
        };
        if !known {
            let none = Value {
                text: "—".into(),
                trend: None,
            };
            let top = self.head(rect, domain, (title, names[2]), &none);
            self.not_measured(rect, top);
            return;
        }
        self.metric(
            rect,
            &Metric {
                domain,
                title,
                subtitle: names[2],
                value: Value::of(&sum, q),
                legend: alloc::vec![
                    (a, format!("{} {}", names[0], q.value(na))),
                    (b, format!("{} {}", names[1], q.value(nb)))
                ],
                lines: alloc::vec![
                    Line {
                        values: &first,
                        color: a,
                        fill: Fill::Fade,
                        marker: None
                    },
                    Line {
                        values: &second,
                        color: b,
                        fill: Fill::None,
                        marker: None
                    },
                ],
                quantity: q,
                axis: nice_axis(peak, 3),
                range,
            },
        );
    }

    /// Une carte à une série (interruptions, appels IPC).
    pub(super) fn single(
        &mut self,
        h: &History,
        range: Range,
        rect: Rect,
        (domain, title): (Domain, &str),
        pick: fn(&Tick) -> i64,
    ) {
        let values = h.series(range, pick);
        let color = self.c.data(domain.hue);
        let peak = values.iter().copied().max().unwrap_or(0);
        let q = Quantity::Count;
        let last = q.value(values.last().copied().unwrap_or(0));
        self.metric(
            rect,
            &Metric {
                domain,
                title,
                subtitle: "par seconde",
                value: Value::of(&values, q),
                legend: Vec::new(),
                lines: alloc::vec![Line {
                    values: &values,
                    color,
                    fill: Fill::Fade,
                    marker: Some(last)
                }],
                quantity: q,
                axis: nice_axis(peak, 3),
                range,
            },
        );
    }
}

fn natural(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}
