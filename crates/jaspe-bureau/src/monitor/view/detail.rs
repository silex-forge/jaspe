//! Le détail d'un processus : cinq valeurs, puis ses quatre courbes
//! (processeur, mémoire, appels IPC, quota) sur cinq minutes au plus.

use alloc::format;
use alloc::vec::Vec;

use jaspe_charts::{Align, Axis, Face, Fill, Quantity, bytes, meter, nice_axis, percent};
use jaspe_geom::{PanRect, Rect};
use jaspe_raster::Color;

use super::processes::quota_share;
use super::{Ctx, Hit, Line, Metric, NOT_MEASURED, State, Tile, Value};
use crate::monitor::domain::{self, process_hue};
use crate::monitor::history::{History, ProcHist, Range};

impl Ctx<'_, '_> {
    pub(in crate::monitor) fn detail(&mut self, h: &History, st: &State, pid: u32, body: Rect) {
        let k = self.k;
        let Some(p) = h.process(pid) else {
            self.txt(
                Face::Regular,
                14,
                "Ce processus n'existe plus.",
                (body.x0(), body.y0() + 20 * k),
                Align::Start,
                self.c.soft,
            );
            return;
        };
        let range = self.detail_head(p, pid, st, body);
        let [cpu, mem, ipc, quota] = self.detail_tiles(p, range, body);
        let strip = Rect::from_ltrb(body.x0(), body.y0() + 40 * k, body.x1(), body.y0() + 96 * k);

        let grid = Rect::from_ltrb(body.x0(), strip.y1() + 12 * k, body.x1(), body.y1());
        let gap = 12 * k;
        let (w, hh) = (
            (grid.width() as i32 - gap) / 2,
            (grid.height() as i32 - gap) / 2,
        );
        let cell = |c: i32, r: i32| {
            let (x, y) = (grid.x0() + c * (w + gap), grid.y0() + r * (hh + gap));
            Rect::from_ltrb(x, y, x + w, y + hh)
        };
        let hue = |d: domain::Domain| self.c.data(d.hue);
        let (blue, violet, green) = (hue(domain::CPU), hue(domain::MEMORY), hue(domain::IPC));
        let peak = |v: &[i64]| v.iter().copied().max().unwrap_or(0);
        self.metric(
            cell(0, 0),
            &Self::series_card(
                domain::CPU,
                ("Processeur", "part de la machine"),
                &cpu,
                (blue, Quantity::Percent),
                nice_axis(peak(&cpu), 3),
                range,
            ),
        );
        self.metric(
            cell(1, 0),
            &Self::series_card(
                domain::MEMORY,
                ("Mémoire résidente", "octets"),
                &mem,
                (violet, Quantity::Bytes),
                nice_axis(peak(&mem), 3),
                range,
            ),
        );
        if p.last.ipc.is_some() {
            self.metric(
                cell(0, 1),
                &Self::series_card(
                    domain::IPC,
                    ("Appels IPC", "par seconde"),
                    &ipc,
                    (green, Quantity::Count),
                    nice_axis(peak(&ipc), 3),
                    range,
                ),
            );
        } else {
            let none = Value {
                text: "—".into(),
                trend: None,
            };
            let card = cell(0, 1);
            let top = self.head(card, domain::IPC, ("Appels IPC", "par seconde"), &none);
            self.not_measured(card, top);
        }
        self.quota_card(cell(1, 1), p, &quota, range);
    }

    /// Le retour, la pastille et le nom du processus ; rend la durée montrée.
    pub(super) fn detail_head(&mut self, p: &ProcHist, pid: u32, st: &State, body: Rect) -> Range {
        let k = self.k;
        // Le retour, la pastille et le nom du processus.
        let back = Rect::from_ltrb(
            body.x0(),
            body.y0(),
            body.x0() + 104 * k,
            body.y0() + 28 * k,
        );
        jaspe_charts::pill(self.cv, self.t, back, k, &self.c, "‹ Processus", false);
        self.hits.push((back, Hit::Back));
        let cy = body.y0() + 14 * k;
        let x = back.x1() + 18 * k;
        let dot = Rect::from_ltrb(x, cy - 5 * k, x + 10 * k, cy + 5 * k);
        self.cv.fill_pan(
            &PanRect::new(dot, 3 * k as u32),
            self.c.data(process_hue(&p.name)),
        );
        let name = self.fit(Face::Strong, 20, &p.name, body.x1() - x - 18 * k);
        self.txt(
            Face::Strong,
            20,
            &name,
            (x + 18 * k, cy),
            Align::Start,
            self.c.text,
        );
        let name_w = self.width(Face::Strong, 20, &name);
        let range = if st.range == Range::Hour {
            Range::Five
        } else {
            st.range
        };
        let note = if st.range == Range::Hour {
            " · cinq minutes au plus par processus"
        } else {
            ""
        };
        let id = self.fit(
            Face::Regular,
            12,
            &format!("identifiant {pid}{note}"),
            body.x1() - x - 30 * k - name_w,
        );
        self.txt(
            Face::Regular,
            12,
            &id,
            (x + 30 * k + name_w, cy + 2 * k),
            Align::Start,
            self.c.soft,
        );
        range
    }

    /// Les cinq tuiles du détail ; rend les quatre séries de la durée montrée
    /// (processeur, mémoire, IPC, quota).
    pub(super) fn detail_tiles(&mut self, p: &ProcHist, range: Range, body: Rect) -> [Vec<i64>; 4] {
        let k = self.k;
        let slots = range.slots();
        let get = |r: &jaspe_charts::Ring<i64>| -> Vec<i64> { r.recent(slots).copied().collect() };
        let (cpu, mem, ipc, quota) = (get(&p.cpu), get(&p.resident), get(&p.ipc), get(&p.quota));
        let share = quota_share(p.last.quota_used, p.last.quota);
        let tier = self.c.tier(share);
        let quota_share_series: Vec<i64> = quota
            .iter()
            .map(|q| quota_share(u64::try_from(*q).unwrap_or(0), p.last.quota))
            .collect();
        let tiles = [
            Tile {
                domain: domain::CPU,
                label: "Processeur",
                value: Value::of(&cpu, Quantity::Percent),
                color: None,
            },
            Tile {
                domain: domain::MEMORY,
                label: "Mémoire résidente",
                value: Value::of(&mem, Quantity::Bytes),
                color: None,
            },
            Tile {
                domain: domain::QUOTA,
                label: "Quota utilisé",
                value: if p.last.quota == 0 {
                    Value {
                        text: "aucun".into(),
                        trend: None,
                    }
                } else {
                    Value::of(&quota_share_series, Quantity::Percent)
                },
                color: (share >= 850).then_some(tier),
            },
            Tile {
                domain: domain::CAPS,
                label: "Capacités",
                value: Value {
                    text: format!("{}", p.last.caps),
                    trend: None,
                },
                color: None,
            },
            Tile {
                domain: domain::IPC,
                label: "Appels IPC",
                value: if p.last.ipc.is_some() {
                    Value::of(&ipc, Quantity::Count)
                } else {
                    Value {
                        text: NOT_MEASURED.into(),
                        trend: None,
                    }
                },
                color: None,
            },
        ];
        let strip = Rect::from_ltrb(body.x0(), body.y0() + 40 * k, body.x1(), body.y0() + 96 * k);
        self.tiles(strip, &tiles);
        [cpu, mem, ipc, quota]
    }

    /// Une carte de courbe d'un seul trait, pour le détail.
    pub(super) fn series_card<'a>(
        d: domain::Domain,
        (title, subtitle): (&'a str, &'a str),
        values: &'a [i64],
        (color, q): (Color, Quantity),
        axis: Axis,
        range: Range,
    ) -> Metric<'a> {
        Metric {
            domain: d,
            title,
            subtitle,
            value: Value::of(values, q),
            legend: Vec::new(),
            lines: alloc::vec![Line {
                values,
                color,
                fill: Fill::Fade,
                marker: Some(q.value(values.last().copied().unwrap_or(0)))
            }],
            quantity: q,
            axis,
            range,
        }
    }

    /// Le quota : la barre à trois paliers, ce qui est pris, et la courbe.
    pub(super) fn quota_card(&mut self, rect: Rect, p: &ProcHist, used: &[i64], range: Range) {
        let k = self.k;
        let (quota, taken) = (p.last.quota, p.last.quota_used);
        let share = quota_share(taken, quota);
        let value = if quota == 0 {
            Value {
                text: "aucun".into(),
                trend: None,
            }
        } else {
            Value::of(used, Quantity::Bytes)
        };
        let top = self.head(
            rect,
            domain::QUOTA,
            (
                "Quota de mémoire",
                if quota == 0 {
                    "sans limite"
                } else {
                    "octets pris sur le quota"
                },
            ),
            &value,
        );
        let room = rect.x1() - rect.x0() - 28 * k;
        // Une carte trop basse ne montre que ce que son en-tête a pu poser.
        if top + 30 * k > rect.y1() {
            return;
        }
        if quota == 0 {
            let none = self.fit(Face::Regular, 13, "Ce processus n'a pas de quota.", room);
            self.txt(
                Face::Regular,
                13,
                &none,
                (rect.x0() + 14 * k, top + 16 * k),
                Align::Start,
                self.c.soft,
            );
            return;
        }
        let tier = self.c.tier(share);
        let bar = Rect::from_ltrb(rect.x0() + 14 * k, top, rect.x1() - 14 * k, top + 10 * k);
        meter(self.cv, bar, share, k, &self.c, tier);
        let note = format!("{} sur {} · {}", bytes(taken), bytes(quota), percent(share));
        let note = self.fit(Face::Mono, 12, &note, room);
        self.txt(
            Face::Mono,
            12,
            &note,
            (bar.x0(), bar.y1() + 14 * k),
            Align::Start,
            if share >= 850 { tier } else { self.c.text },
        );
        let chart = Rect::from_ltrb(
            rect.x0() + 14 * k,
            bar.y1() + 26 * k,
            rect.x1() - 12 * k,
            rect.y1() - 10 * k,
        );
        let top_axis = nice_axis(i64::try_from(quota).unwrap_or(i64::MAX), 3);
        let marker = Some(bytes(taken));
        self.chart(
            chart,
            &[Line {
                values: used,
                color: tier,
                fill: Fill::Fade,
                marker,
            }],
            Quantity::Bytes,
            top_axis,
            range,
        );
    }
}
