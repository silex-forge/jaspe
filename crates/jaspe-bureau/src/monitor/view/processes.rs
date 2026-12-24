//! La liste des processus : synthèse en haut, puis un tableau triable —
//! pastille de couleur et nom, processeur avec sa mini-courbe, mémoire,
//! quota en trois paliers, capacités.

use alloc::format;
use alloc::vec::Vec;

use jaspe_charts::{Align, Face, Quantity, Trend, arrow, bytes, card, meter, percent, sparkline};
use jaspe_geom::{PanRect, Point, Rect};

use super::{Ctx, Hit, State, Tile, Value};
use crate::monitor::Sort;
use crate::monitor::domain::{self, process_hue};
use crate::monitor::history::{History, ProcHist, Range};

/// Processus de la dernière mesure, dans l'ordre du tri.
pub(crate) fn sorted(history: &History, sort: Sort, reverse: bool) -> Vec<u32> {
    let mut rows: Vec<&ProcHist> = history.processes().collect();
    let cpu = |p: &ProcHist| p.cpu.last().copied().unwrap_or(0);
    let used = |p: &ProcHist| quota_share(p.last.quota_used, p.last.quota);
    rows.sort_by(|a, b| {
        let by = match sort {
            Sort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            Sort::Cpu => cpu(b).cmp(&cpu(a)),
            Sort::Memory => b.last.resident.cmp(&a.last.resident),
            Sort::Quota => used(b).cmp(&used(a)),
            Sort::Caps => b.last.caps.cmp(&a.last.caps),
        };
        by.then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then(a.last.pid.cmp(&b.last.pid))
    });
    if reverse {
        rows.reverse();
    }
    rows.iter().map(|p| p.last.pid).collect()
}

/// La part du quota utilisée, en millièmes (0 sans quota).
pub(super) fn quota_share(used: u64, quota: u64) -> i64 {
    if quota == 0 {
        return 0;
    }
    i64::try_from(u128::from(used) * 1000 / u128::from(quota)).unwrap_or(1000)
}

/// Une colonne : son tri, son titre, où elle s'aligne (millièmes de la
/// largeur) et de quel côté.
struct Column {
    sort: Sort,
    title: &'static str,
    align: Align,
}

const COLUMNS: [Column; 5] = [
    Column {
        sort: Sort::Name,
        title: "Nom",
        align: Align::Start,
    },
    Column {
        sort: Sort::Cpu,
        title: "Processeur",
        align: Align::End,
    },
    Column {
        sort: Sort::Memory,
        title: "Mémoire",
        align: Align::End,
    },
    Column {
        sort: Sort::Quota,
        title: "Quota utilisé",
        align: Align::Start,
    },
    Column {
        sort: Sort::Caps,
        title: "Capacités",
        align: Align::End,
    },
];

/// La bande des tuiles de synthèse, en haut du corps.
/// Où se posent les colonnes (pixels écran), selon la largeur de la table :
/// les colonnes les moins utiles disparaissent (capacités, puis quota, puis
/// mémoire) plutôt que de se chevaucher ; la barre du quota s'efface avant
/// sa part.
#[derive(Clone, Copy, Debug)]
pub(super) struct Columns {
    /// Bord gauche du nom.
    name: i32,
    /// Bord droit de la part de processeur.
    cpu: i32,
    /// Bord droit de la mémoire.
    memory: Option<i32>,
    /// Bord gauche du quota, et sa barre (sinon la part seule).
    quota: Option<(i32, bool)>,
    /// Bord droit des capacités.
    caps: Option<i32>,
}

impl Columns {
    fn of(inner: Rect, k: i32) -> Self {
        let name = inner.x0() + 14 * k;
        let w = inner.width() as i32 - 28 * k;
        let units = w / k.max(1);
        // Un peu d'air avant la barre de défilement.
        let mut right = name + w - 8 * k;
        let caps = (units >= 480).then(|| {
            let at = right;
            right -= 90 * k;
            at
        });
        let quota = (units >= 370).then(|| {
            let bar = units >= 720;
            right -= if bar { 140 * k } else { 100 * k };
            let at = right;
            right -= 14 * k;
            (at, bar)
        });
        let memory = (units >= 250).then(|| {
            let at = right;
            right -= 90 * k;
            at
        });
        let cpu = right.min(name + (w * 330 / 1000).max(170 * k));
        Self {
            name,
            cpu,
            memory,
            quota,
            caps,
        }
    }

    /// Bord d'attache du titre et du contenu de la colonne.
    fn at(&self, sort: Sort) -> Option<i32> {
        match sort {
            Sort::Name => Some(self.name),
            Sort::Cpu => Some(self.cpu),
            Sort::Memory => self.memory,
            Sort::Quota => self.quota.map(|q| q.0),
            Sort::Caps => self.caps,
        }
    }
}

pub(super) fn geo_strip(body: Rect, k: i32) -> Rect {
    Rect::from_ltrb(body.x0(), body.y0(), body.x1(), body.y0() + 56 * k)
}

/// Où se pose le tableau des processus, sous la bande de tuiles.
#[derive(Clone, Copy, Debug)]
pub(super) struct Geometry {
    pub table: Rect,
    pub head_h: i32,
    pub row_h: i32,
    /// Rangées que le tableau montre (au moins une).
    pub shown: usize,
}

/// Les rangées se serrent à 32 unités ; s'il y en a peu, elles s'élargissent
/// (jusqu'à 42) pour remplir, et la carte s'arrête où elles s'arrêtent : pas
/// de vide au bas de la liste. Sans rien tracer.
pub(super) fn table_geometry(body: Rect, k: i32, rows: usize) -> Geometry {
    let top = geo_strip(body, k).y1() + 12 * k;
    let head_h = 34 * k;
    let free = body.y1() - top;
    let first_row = top + 8 * k + head_h + 2 * k;
    let avail = (body.y1() - 8 * k - first_row).max(1);
    let tight = 32 * k;
    let shown = (avail / tight).max(1) as usize;
    let row_h = if rows <= shown {
        (avail / rows.max(1) as i32).clamp(tight, 42 * k)
    } else {
        tight
    };
    let used = rows.min(shown) as i32 * row_h;
    Geometry {
        table: Rect::from_ltrb(
            body.x0(),
            top,
            body.x1(),
            (first_row + used + 8 * k).min(top + free),
        ),
        head_h,
        row_h,
        shown,
    }
}

impl Ctx<'_, '_> {
    pub(in crate::monitor) fn processes(&mut self, h: &History, st: &State, body: Rect) -> usize {
        let order = sorted(h, st.sort, st.reverse);
        let procs: Vec<&ProcHist> = order.iter().filter_map(|p| h.process(*p)).collect();
        self.process_strip(h, &procs, body);
        self.process_table(st, &procs, body)
    }

    /// Le tableau : titres, rangées, barre de défilement. Rend le nombre de
    /// rangées que la place permet.
    pub(super) fn process_table(&mut self, st: &State, procs: &[&ProcHist], body: Rect) -> usize {
        let k = self.k;
        let geo = table_geometry(body, k, procs.len());
        let (table, head_h, row_h, shown) = (geo.table, geo.head_h, geo.row_h, geo.shown);
        card(self.cv, table, k, &self.c);
        let inner = table.inset(8 * k);
        let cols = Columns::of(inner, k);
        self.head_row(st, inner, head_h, &cols);
        let line_y = inner.y0() + head_h;
        self.cv.fill_rect(
            Rect::from_ltrb(inner.x0() + 6 * k, line_y, inner.x1() - 6 * k, line_y + k),
            self.c.edge,
        );
        if procs.is_empty() {
            self.txt(
                Face::Regular,
                13,
                "Aucun processus mesuré.",
                (inner.x0() + 14 * k, line_y + 24 * k),
                Align::Start,
                self.c.soft,
            );
            return shown;
        }
        let first = st.scroll.min(procs.len().saturating_sub(shown));
        for (i, p) in procs.iter().skip(first).take(shown).enumerate() {
            let y0 = line_y + 2 * k + i as i32 * row_h;
            self.row(p, st, (inner, y0, row_h), &cols);
        }
        if procs.len() > shown {
            let track = Rect::from_ltrb(
                inner.x1() - 8 * k,
                line_y + 4 * k,
                inner.x1() - 3 * k,
                inner.y1() - 4 * k,
            );
            self.scrollbar(track, first, shown, procs.len());
        }
        shown
    }

    /// La bande de synthèse : combien de processus, le processeur, la
    /// mémoire résidente et les capacités.
    pub(super) fn process_strip(&mut self, h: &History, procs: &[&ProcHist], body: Rect) {
        let k = self.k;
        let resident: u64 = procs.iter().map(|p| p.last.resident).sum();
        let caps: u64 = procs.iter().map(|p| u64::from(p.last.caps)).sum();
        let cpu = h.series(Range::Minute, |t| t.total);
        let mut memory = Value::of(
            &h.series(Range::Minute, |t| t.mem.iter().sum::<i64>()),
            Quantity::Bytes,
        );
        memory.text = bytes(resident);
        let tiles = [
            Tile {
                domain: domain::PROCESSES,
                label: "Processus",
                value: Value {
                    text: format!("{}", procs.len()),
                    trend: None,
                },
                color: None,
            },
            Tile {
                domain: domain::CPU,
                label: "Processeur",
                value: Value::of(&cpu, Quantity::Percent),
                color: None,
            },
            Tile {
                domain: domain::MEMORY,
                label: "Mémoire résidente",
                value: memory,
                color: None,
            },
            Tile {
                domain: domain::CAPS,
                label: "Capacités",
                value: Value {
                    text: format!("{caps}"),
                    trend: None,
                },
                color: None,
            },
        ];
        let strip = geo_strip(body, k);
        self.tiles(strip, &tiles);
    }

    /// Les titres des colonnes, avec la flèche du tri.
    fn head_row(&mut self, st: &State, inner: Rect, head_h: i32, cols: &Columns) {
        let k = self.k;
        let cy = inner.y0() + head_h / 2;
        let down = st.sort.descending() ^ st.reverse;
        for (i, col) in COLUMNS.iter().enumerate() {
            let Some(anchor) = cols.at(col.sort) else {
                continue;
            };
            let x = anchor
                + if col.align == Align::Start && i == 0 {
                    14 * k
                } else {
                    0
                };
            let active = col.sort == st.sort;
            let color = if active { self.c.text } else { self.c.soft };
            self.txt(Face::Strong, 12, col.title, (x, cy), col.align, color);
            let w = self.width(Face::Strong, 12, col.title);
            let (left, right) = if col.align == Align::End {
                (x - w, x)
            } else {
                (x, x + w)
            };
            if active {
                let ax = if col.align == Align::End {
                    left - 10 * k
                } else {
                    right + 10 * k
                };
                let sense = if down { Trend::Down } else { Trend::Up };
                arrow(self.cv, Point::new(ax, cy), 7 * k, sense, self.c.ink);
            }
            self.hits.push((
                Rect::from_ltrb(
                    left - 14 * k,
                    inner.y0(),
                    right + 8 * k,
                    inner.y0() + head_h,
                ),
                Hit::Column(col.sort),
            ));
        }
    }

    fn row(
        &mut self,
        p: &ProcHist,
        st: &State,
        (inner, y0, row_h): (Rect, i32, i32),
        cols: &Columns,
    ) {
        let k = self.k;
        let pid = p.last.pid;
        let band = Rect::from_ltrb(
            inner.x0() + 4 * k,
            y0,
            inner.x1() - 12 * k,
            y0 + row_h - 2 * k,
        );
        let chosen = st.selected == Some(pid);
        let hue = self.c.data(process_hue(&p.name));
        if chosen || st.hover == Some(pid) {
            let fill = if chosen { self.c.select } else { self.c.hover };
            self.cv.fill_pan(&PanRect::new(band, 3 * k as u32), fill);
        }
        if chosen {
            self.cv.fill_rect(
                Rect::from_ltrb(
                    band.x0(),
                    band.y0() + 5 * k,
                    band.x0() + 3 * k,
                    band.y1() - 5 * k,
                ),
                self.c.ink,
            );
        }
        self.hits.push((band, Hit::Row(pid)));
        let cy = y0 + (row_h - 2 * k) / 2;
        // Pastille et nom.
        let dot = Rect::from_ltrb(
            cols.name + 2 * k,
            cy - 4 * k,
            cols.name + 10 * k,
            cy + 4 * k,
        );
        self.cv.fill_pan(&PanRect::new(dot, 2 * k as u32), hue);
        let face = if chosen { Face::Strong } else { Face::Regular };
        let name = self.fit(face, 13, &p.name, cols.cpu - cols.name - 18 * k - 56 * k);
        self.txt(
            face,
            13,
            &name,
            (cols.name + 18 * k, cy),
            Align::Start,
            self.c.text,
        );
        // Processeur : la valeur, puis la mini-courbe des soixante dernières secondes.
        let cpu = p.cpu.last().copied().unwrap_or(0);
        self.txt(
            Face::Mono,
            12,
            &percent(cpu),
            (cols.cpu, cy),
            Align::End,
            self.c.text,
        );
        let values: Vec<i64> = p.cpu.recent(60).copied().collect();
        let peak = values.iter().copied().max().unwrap_or(0).max(20);
        if let Some(memory) = cols.memory {
            let spark = Rect::from_ltrb(
                cols.cpu + 12 * k,
                y0 + 4 * k,
                memory - 90 * k,
                y0 + row_h - 6 * k,
            );
            if spark.width() as i32 >= 24 * k {
                sparkline(self.cv, spark, &values, (peak, 60), k, &self.c, hue);
            }
            self.txt(
                Face::Mono,
                12,
                &bytes(p.last.resident),
                (memory, cy),
                Align::End,
                self.c.text,
            );
        }
        if let Some((left, with_bar)) = cols.quota {
            let (used, quota) = (p.last.quota_used, p.last.quota);
            if quota == 0 {
                self.txt(
                    Face::Regular,
                    12,
                    "sans quota",
                    (left, cy),
                    Align::Start,
                    self.c.soft,
                );
            } else {
                let share = quota_share(used, quota);
                let tier = self.c.tier(share);
                let text = if share >= 850 { tier } else { self.c.text };
                let at = if with_bar {
                    let bar = Rect::from_ltrb(left, cy - 3 * k, left + 84 * k, cy + 3 * k);
                    meter(self.cv, bar, share, k, &self.c, tier);
                    (bar.x1() + 44 * k, cy)
                } else {
                    (left + 44 * k, cy)
                };
                self.txt(Face::Mono, 12, &percent(share), at, Align::End, text);
            }
        }
        if let Some(caps) = cols.caps {
            self.txt(
                Face::Mono,
                12,
                &format!("{}", p.last.caps),
                (caps, cy),
                Align::End,
                self.c.text,
            );
        }
    }

    fn scrollbar(&mut self, track: Rect, first: usize, shown: usize, total: usize) {
        let k = self.k;
        let radius = k as u32;
        self.cv.fill_pan(&PanRect::new(track, radius), self.c.track);
        let h = i64::from(track.height());
        let t = i64::try_from(total.max(1)).unwrap_or(1);
        let y0 = track.y0() + i32::try_from(h * i64::try_from(first).unwrap_or(0) / t).unwrap_or(0);
        let y1 =
            y0 + i32::try_from((h * i64::try_from(shown).unwrap_or(1) / t).max(12)).unwrap_or(12);
        let thumb = Rect::from_ltrb(track.x0(), y0, track.x1(), y1.min(track.y1()));
        self.cv.fill_pan(&PanRect::new(thumb, radius), self.c.soft);
    }
}
