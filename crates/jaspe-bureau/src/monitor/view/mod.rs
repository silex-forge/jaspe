//! Le dessin de « Moniteur » : en-tête, puis la vue d'ensemble, les
//! processus ou le détail. Tout passe par les briques de `jaspe-charts` sur
//! un canevas à l'échelle 1 (des pixels) ; `k` est l'échelle de
//! l'interface. Les pièces que les vues partagent — carte à icône et à
//! valeur, carte de graphe, tuile de synthèse, état vide — sont ici, une
//! seule fois.

#![allow(
    clippy::cast_possible_wrap,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "mise en page : les tailles en pixels (au plus 16 384) et les comptes (cœurs, processus, au plus 256) tiennent dans un i32 ; les coordonnées négatives sont écartées avant d'être converties"
)]

mod detail;
mod overview;
mod processes;

pub(crate) use processes::sorted;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use jaspe_charts::{
    Align, Axes, Axis, Colors, Face, Fill, Plot, Quantity, Series, TextPainter, Trend, arrow, card,
    frame, legend, legend_height, marker_room, mix, series, trend,
};
use jaspe_desktop::Look;
use jaspe_geom::{PanRect, Point, Rect};
use jaspe_icons::{Atlas, IconCache, IconSize, Paint};
use jaspe_raster::{Canvas, Color, Surface};

use super::domain::Domain;
use super::history::{History, Range};
use super::{Sort, View};

/// Zone cliquable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    Tab(View),
    Range(Range),
    Column(Sort),
    Row(u32),
    Back,
}

/// Ce que le dessin lit de l'application.
pub(crate) struct State {
    pub view: View,
    pub range: Range,
    pub sort: Sort,
    pub reverse: bool,
    pub selected: Option<u32>,
    pub hover: Option<u32>,
    pub scroll: usize,
    pub simulated: bool,
    /// Secondes sans mesure nouvelle, quand elles durent.
    pub stale: Option<u64>,
    /// Redessiner tout (en-tête compris) ou seulement le corps.
    pub whole: bool,
}

/// Les icônes de l'atlas, rendues une fois par taille et par couleur.
pub(crate) struct Icons {
    atlas: Atlas<'static>,
    cache: IconCache,
}

impl Icons {
    pub(crate) const fn new(atlas: Atlas<'static>) -> Self {
        Self {
            atlas,
            cache: IconCache::new(64 << 10),
        }
    }

    /// Pose l'icône `name` de seize unités, coin haut gauche en `at`, au trait
    /// de `color`.
    fn draw(&mut self, cv: &mut Canvas<'_>, name: &str, at: Point, k: i32, color: Color) {
        let Some(id) = self.atlas.id(name) else {
            return;
        };
        let scale = u32::try_from(k).unwrap_or(1);
        if let Ok(img) =
            self.cache
                .image(&self.atlas, id, IconSize::S16, scale, &Paint::Line(color))
        {
            img.draw(cv, at);
        }
    }
}

/// Un nombre à dire, et d'où il va.
pub(super) struct Value {
    pub text: String,
    pub trend: Option<(Trend, String)>,
}

impl Value {
    /// La dernière valeur de `values` et sa tendance sur dix secondes.
    pub(super) fn of(values: &[i64], q: Quantity) -> Self {
        let peak = values.iter().copied().max().unwrap_or(0);
        let trend =
            trend(values, 10, (peak / 50).max(1)).map(|(sense, delta)| (sense, q.delta(delta)));
        Self {
            text: q.value(values.last().copied().unwrap_or(0)),
            trend,
        }
    }
}

/// Une tuile de synthèse.
pub(super) struct Tile {
    pub domain: Domain,
    pub label: &'static str,
    pub value: Value,
    /// Couleur de la valeur (le texte courant par défaut).
    pub color: Option<Color>,
}

/// Une courbe d'un graphe.
pub(super) struct Line<'a> {
    pub values: &'a [i64],
    pub color: Color,
    pub fill: Fill,
    /// Dit-elle sa dernière valeur au bout ?
    pub marker: Option<String>,
}

/// Une carte de graphe : domaine, titres, valeur, légende, courbes.
pub(super) struct Metric<'a> {
    pub domain: Domain,
    pub title: &'a str,
    pub subtitle: &'a str,
    pub value: Value,
    pub legend: Vec<(Color, String)>,
    pub lines: Vec<Line<'a>>,
    pub quantity: Quantity,
    pub axis: Axis,
    pub range: Range,
}

pub(super) struct Ctx<'a, 'b> {
    pub cv: &'a mut Canvas<'b>,
    pub t: &'a mut TextPainter,
    pub icons: &'a mut Icons,
    pub c: Colors,
    pub k: i32,
    pub hits: &'a mut Vec<(Rect, Hit)>,
}

/// Ce qui s'écrit à la place d'une valeur que la source ne fournit pas.
pub(super) const NOT_MEASURED: &str = "non mesuré";

/// Dessine tout et rend le nombre de rangées que la liste montre, avec le
/// haut du corps (pixels), d'où part ce qui change à chaque seconde.
pub(crate) fn paint(
    buffer: &mut Surface,
    look: Look,
    (text, icons): (&mut TextPainter, &mut Icons),
    history: &History,
    st: &State,
    hits: &mut Vec<(Rect, Hit)>,
) -> (usize, i32) {
    let k = i32::from(buffer.scale().factor());
    let mut cv = buffer.canvas();
    cv.set_scale(jaspe_geom::Scale::ONE);
    let colors = Colors::new(look.scheme, look.theme);
    let (w, h) = (
        i32::try_from(cv.width()).unwrap_or(0),
        i32::try_from(cv.height()).unwrap_or(0),
    );
    let mut cx = Ctx {
        cv: &mut cv,
        t: text,
        icons,
        c: colors,
        k,
        hits,
    };
    let pad = 16 * k;
    let top = 14 * k + 28 * k;
    let body = Rect::from_ltrb(pad, top + 12 * k, w - pad, h - pad);
    if st.whole {
        cx.cv.fill_rect(cx.cv.bounds(), cx.c.window);
        cx.header(st, w);
    } else {
        cx.cv.fill_rect(Rect::from_ltrb(0, top, w, h), cx.c.window);
    }
    let shown = if history.now().is_none() {
        cx.waiting(body);
        0
    } else {
        match st.view {
            View::Overview => {
                cx.overview(history, st.range, body);
                0
            }
            View::Processes => cx.processes(history, st, body),
            View::Detail(pid) => {
                cx.detail(history, st, pid, body);
                0
            }
        }
    };
    (shown, top)
}

impl Ctx<'_, '_> {
    /// Texte sur la ligne de milieu `at.1`, calé sur `at.0`.
    pub(super) fn txt(
        &mut self,
        face: Face,
        size: i32,
        s: &str,
        at: (i32, i32),
        align: Align,
        color: Color,
    ) {
        self.t
            .line(self.cv, face, size * self.k, s, at, align, color);
    }

    /// `s` raccourci par « … » pour tenir dans `room` pixels écran.
    pub(super) fn fit(&self, face: Face, size: i32, s: &str, room: i32) -> alloc::string::String {
        self.t.fit(face, size * self.k, s, room)
    }

    pub(super) fn width(&self, face: Face, size: i32, s: &str) -> i32 {
        self.t.width(face, size * self.k, s)
    }

    fn pan(&self, units: i32) -> u32 {
        u32::try_from(units * self.k).unwrap_or(1)
    }

    /// Onglets, état des mesures et durées.
    fn header(&mut self, st: &State, width: i32) {
        let k = self.k;
        let (y0, h) = (14 * k, 28 * k);
        let mut x = 16 * k;
        for (view, label) in [
            (View::Overview, "Vue d'ensemble"),
            (View::Processes, "Processus"),
        ] {
            let w = self.width(Face::Strong, 13, label) + 28 * k;
            let rect = Rect::from_ltrb(x, y0, x + w, y0 + h);
            let active = match st.view {
                View::Detail(_) => view == View::Processes,
                v => v == view,
            };
            jaspe_charts::pill(self.cv, self.t, rect, k, &self.c, label, active);
            self.hits.push((rect, Hit::Tab(view)));
            x += w + 6 * k;
        }
        let mut right = width - 16 * k;
        if st.view != View::Processes {
            let shown = if matches!(st.view, View::Detail(_)) && st.range == Range::Hour {
                Range::Five
            } else {
                st.range
            };
            // Toutes les durées si elles tiennent à côté des onglets ; sinon
            // la seule durée montrée, ou aucune (les raccourcis restent).
            let all = right - 64 * k * Range::ALL.len() as i32 >= x;
            let one = right - 58 * k >= x;
            for range in Range::ALL
                .iter()
                .rev()
                .filter(|r| all || (one && **r == shown))
            {
                let rect = Rect::from_ltrb(right - 58 * k, y0, right, y0 + h);
                jaspe_charts::pill(
                    self.cv,
                    self.t,
                    rect,
                    k,
                    &self.c,
                    range.name(),
                    *range == shown,
                );
                self.hits.push((rect, Hit::Range(*range)));
                right -= 64 * k;
            }
        }
        let (label, color) = match (st.stale, st.simulated) {
            (Some(secs), _) => (
                format!("Mesure indisponible depuis {secs} s"),
                self.c.danger,
            ),
            (None, true) => (
                String::from("Mesures simulées"),
                self.c.data(jaspe_charts::hue::AMBER),
            ),
            (None, false) => return,
        };
        let need = self.width(Face::Regular, 12, &label) + 30 * k;
        if right - need > x + 16 * k {
            let rect = Rect::from_ltrb(right - need, y0, right - 6 * k, y0 + h);
            let cy = y0 + h / 2;
            let dot = Rect::from_ltrb(
                rect.x0() + 6 * k,
                cy - 3 * k,
                rect.x0() + 12 * k,
                cy + 3 * k,
            );
            self.cv.fill_pan(&PanRect::new(dot, self.pan(1)), color);
            self.txt(
                Face::Regular,
                12,
                &label,
                (rect.x0() + 20 * k, cy),
                Align::Start,
                if st.stale.is_some() {
                    color
                } else {
                    self.c.soft
                },
            );
        }
    }

    /// Pastille carrée à l'icône du domaine, sur une teinte de sa couleur.
    pub(super) fn badge(&mut self, at: Point, side: i32, domain: Domain) {
        let k = self.k;
        let color = self.c.data(domain.hue);
        let rect = Rect::from_ltrb(at.x, at.y, at.x + side * k, at.y + side * k);
        self.cv.fill_pan(
            &PanRect::new(rect, self.pan(5)),
            mix(color, self.c.card, 190),
        );
        let inset = (side - 16) * k / 2;
        self.icons.draw(
            self.cv,
            domain.icon,
            Point::new(at.x + inset, at.y + inset),
            k,
            color,
        );
    }

    /// Le texte d'une tendance : la flèche puis l'écart, calés à droite.
    pub(super) fn trend_line(&mut self, right: i32, cy: i32, value: &Value, color: Color) {
        let k = self.k;
        let Some((sense, delta)) = &value.trend else {
            return;
        };
        let w = self.width(Face::Mono, 11, delta);
        self.txt(Face::Mono, 11, delta, (right, cy), Align::End, self.c.soft);
        arrow(
            self.cv,
            Point::new(right - w - 8 * k, cy),
            7 * k,
            *sense,
            color,
        );
    }

    /// L'en-tête commun des cartes : icône, titre, sous-titre, valeur et
    /// tendance à droite. Rend le haut du contenu.
    pub(super) fn head(
        &mut self,
        rect: Rect,
        domain: Domain,
        (title, subtitle): (&str, &str),
        value: &Value,
    ) -> i32 {
        let k = self.k;
        card(self.cv, rect, k, &self.c);
        // Une carte trop basse pour son en-tête reste vide, plutôt que de
        // déborder sur la suivante.
        if (rect.height() as i32) < 48 * k {
            return rect.y1();
        }
        let right = rect.x1() - 16 * k;
        // Dans une carte étroite, la pastille cède sa place aux textes.
        let need =
            self.width(Face::Strong, 14, title) + 8 * k + self.width(Face::Mono, 20, &value.text);
        let tx = if need <= right - rect.x0() - 52 * k {
            self.badge(
                Point::new(rect.x0() + 14 * k, rect.y0() + 12 * k),
                28,
                domain,
            );
            rect.x0() + 52 * k
        } else {
            rect.x0() + 14 * k
        };
        // La valeur, à droite, est posée d'abord ; le titre et le
        // sous-titre se raccourcissent par « … » pour lui laisser sa place.
        let shown = self.fit(Face::Mono, 20, &value.text, right - tx);
        let value_w = self.width(Face::Mono, 20, &shown);
        let title_room = right - tx - value_w - 8 * k;
        let title = self.fit(Face::Strong, 14, title, title_room);
        self.txt(
            Face::Strong,
            14,
            &title,
            (tx, rect.y0() + 21 * k),
            Align::Start,
            self.c.text,
        );
        // La tendance ne se montre que si le sous-titre garde de la place.
        let trend_w = value
            .trend
            .as_ref()
            .map_or(0, |(_, delta)| self.width(Face::Mono, 11, delta) + 15 * k);
        let with_trend = trend_w > 0 && right - tx - trend_w - 8 * k >= 60 * k;
        let sub_room = if with_trend {
            right - tx - trend_w - 8 * k
        } else {
            right - tx
        };
        let subtitle = self.fit(Face::Regular, 12, subtitle, sub_room);
        self.txt(
            Face::Regular,
            12,
            &subtitle,
            (tx, rect.y0() + 38 * k),
            Align::Start,
            self.c.soft,
        );
        self.txt(
            Face::Mono,
            20,
            &shown,
            (right, rect.y0() + 21 * k),
            Align::End,
            self.c.text,
        );
        if with_trend {
            let hue = self.c.data(domain.hue);
            self.trend_line(right, rect.y0() + 39 * k, value, hue);
        }
        rect.y0() + 52 * k
    }

    /// Axes et courbes dans `outer`.
    pub(super) fn chart(
        &mut self,
        outer: Rect,
        lines: &[Line<'_>],
        quantity: Quantity,
        axis: Axis,
        range: Range,
    ) -> Option<Plot> {
        let axes = Axes {
            axis,
            slots: range.slots(),
            quantity,
            time: Some(range.labels()),
        };
        // La pastille de fin de courbe a sa marge, à droite de la zone de
        // tracé : le tracé rétrécit d'autant, la pastille ne couvre jamais
        // le trait.
        let room = lines
            .iter()
            .filter_map(|l| l.marker.as_deref())
            .map(|m| marker_room(self.t, self.k, m))
            .max()
            .unwrap_or(0);
        let outer = Rect::from_ltrb(
            outer.x0(),
            outer.y0(),
            outer.x1().saturating_sub(room).max(outer.x0()),
            outer.y1(),
        );
        let plot = frame(self.cv, self.t, &self.c, self.k, outer, &axes)?;
        for line in lines {
            let mut s = Series::new(line.values, line.color)
                .filled(line.fill)
                .thick(8);
            if let Some(text) = &line.marker {
                s = s.ending(text);
            }
            series(self.cv, self.t, &plot, &self.c, &s);
        }
        Some(plot)
    }

    /// Légende sous l'en-tête d'une carte ; rend le haut de ce qui reste.
    pub(super) fn legend_row(&mut self, rect: Rect, top: i32, items: &[(Color, String)]) -> i32 {
        if items.is_empty() {
            return top;
        }
        let k = self.k;
        let refs: Vec<(Color, &str)> = items.iter().map(|(c, s)| (*c, s.as_str())).collect();
        let width = rect.width() as i32 - 28 * k;
        let height = legend_height(self.t, width, k, &refs);
        // Une légende qui sortirait de sa carte ne se montre pas.
        if top - 4 * k + height > rect.y1() {
            return top;
        }
        legend(
            self.cv,
            self.t,
            Point::new(rect.x0() + 14 * k, top - 4 * k),
            rect.x1() - 14 * k,
            k,
            &self.c,
            &refs,
        );
        top + height - 4 * k
    }

    /// Une carte de graphe entière.
    pub(super) fn metric(&mut self, rect: Rect, m: &Metric<'_>) {
        let k = self.k;
        let top = self.head(rect, m.domain, (m.title, m.subtitle), &m.value);
        let top = self.legend_row(rect, top, &m.legend);
        let chart = Rect::from_ltrb(
            rect.x0() + 14 * k,
            top,
            rect.x1() - 12 * k,
            rect.y1() - 10 * k,
        );
        self.chart(chart, &m.lines, m.quantity, m.axis, m.range);
    }

    /// Le corps d'une carte dont la source ne mesure rien.
    pub(super) fn not_measured(&mut self, rect: Rect, top: i32) {
        let k = self.k;
        if top + 24 * k > rect.y1() {
            return;
        }
        let room = rect.x1() - rect.x0() - 28 * k;
        let shown = self.fit(Face::Regular, 13, NOT_MEASURED, room);
        self.txt(
            Face::Regular,
            13,
            &shown,
            (rect.x0() + 14 * k, top + 14 * k),
            Align::Start,
            self.c.soft,
        );
    }

    /// Une rangée de tuiles de synthèse.
    pub(super) fn tiles(&mut self, row: Rect, tiles: &[Tile]) {
        let k = self.k;
        let gap = 12 * k;
        let n = tiles.len() as i32;
        let w = (row.width() as i32 - gap * (n - 1)) / n.max(1);
        for (i, tile) in tiles.iter().enumerate() {
            let x = row.x0() + i as i32 * (w + gap);
            let rect = Rect::from_ltrb(x, row.y0(), x + w, row.y1());
            card(self.cv, rect, k, &self.c);
            let color = self.c.data(tile.domain.hue);
            // Un filet de la couleur du domaine, au bord gauche.
            self.cv.fill_pan(
                &PanRect::new(
                    Rect::from_ltrb(
                        rect.x0() + k,
                        rect.y0() + 10 * k,
                        rect.x0() + 4 * k,
                        rect.y1() - 10 * k,
                    ),
                    self.pan(1),
                ),
                color,
            );
            let right = rect.x1() - 14 * k;
            // « non mesuré » n'est pas un chiffre : il s'écrit plus petit,
            // pour tenir entier.
            let unmeasured = tile.value.text == NOT_MEASURED;
            let (face, size) = if unmeasured {
                (Face::Regular, 13)
            } else {
                (Face::Mono, 19)
            };
            // Dans une tuile étroite, la pastille cède sa place à la valeur.
            let tx = if self.width(face, size, &tile.value.text) <= right - x - 52 * k {
                self.badge(Point::new(x + 14 * k, rect.y0() + 14 * k), 28, tile.domain);
                x + 52 * k
            } else {
                x + 14 * k
            };
            let room = right - tx;
            // Rien ne déborde sur le voisin : le libellé et la valeur se
            // raccourcissent par « … » ; la tendance, à droite de la valeur,
            // n'est posée que si elle tient à côté.
            let label = self.fit(Face::Regular, 12, tile.label, room);
            self.txt(
                Face::Regular,
                12,
                &label,
                (tx, rect.y0() + 21 * k),
                Align::Start,
                self.c.soft,
            );
            let value = if unmeasured {
                self.c.soft
            } else {
                tile.color.unwrap_or(self.c.text)
            };
            let value_w = self.width(face, size, &tile.value.text);
            let trend = tile.value.trend.as_ref().filter(|(_, delta)| {
                let w = self.width(Face::Mono, 11, delta) + 15 * k;
                value_w + 10 * k + w <= room
            });
            let shown = self.fit(face, size, &tile.value.text, room);
            self.txt(
                face,
                size,
                &shown,
                (tx, rect.y0() + 42 * k),
                Align::Start,
                value,
            );
            if trend.is_some() {
                self.trend_line(right, rect.y0() + 44 * k, &tile.value, color);
            }
        }
    }

    /// L'état vide : pas encore de mesure.
    fn waiting(&mut self, body: Rect) {
        let k = self.k;
        card(self.cv, body, k, &self.c);
        let (mx, my) = ((body.x0() + body.x1()) / 2, (body.y0() + body.y1()) / 2);
        self.badge(Point::new(mx - 14 * k, my - 56 * k), 28, super::domain::CPU);
        self.txt(
            Face::Strong,
            15,
            "En attente des premières mesures",
            (mx, my - 4 * k),
            Align::Center,
            self.c.text,
        );
        self.txt(
            Face::Regular,
            12,
            "Le moniteur affiche une mesure par seconde, dès que le système en donne.",
            (mx, my + 18 * k),
            Align::Center,
            self.c.soft,
        );
    }
}

/// Atlas sans aucune icône (l'en-tête d'un atlas, zéro entrée) : les
/// pastilles se dessinent sans interpréter les icônes. Pour les essais.
#[cfg(test)]
pub(super) static EMPTY_ATLAS: [u8; 8] = *b"JPIC\x01\x00\x00\x00";

/// Jumeaux, sous Miri, des essais de rendu du bureau (`tests/moniteur.rs`) :
/// le même code de tracé, par morceau et sur une surface juste assez grande
/// pour lui. Miri interprète chaque trait en secondes (une ligne de texte :
/// 0,6 s, une carte : 3 s, une série avec dégradé : 10 s) ; chaque essai
/// reste donc sous soixante secondes, et le texte est réduit au minimum
/// (trois cœurs, trois processus, une seule durée).
///
/// Correspondance fonction → jumeau :
/// - `overview_layout`, `table_geometry`, `geo_strip` : `layouts_hold_their_rectangles` (rien n'est tracé) ;
/// - `Icons::draw`, `Ctx::badge` : `an_icon_is_drawn_in_its_badge` ;
/// - `paint`, `Ctx::header`, `Ctx::waiting`, `Ctx::txt`, `Ctx::width`, `Ctx::pan` : `the_empty_window_says_it_waits` ;
/// - `Ctx::cpu_card`, `Ctx::head`, `Ctx::trend_line`, `Ctx::chart` : `the_processor_card_draws_its_core_grid` ;
/// - `Ctx::memory_card` : `the_memory_card_draws_its_segmented_bar` ;
/// - `Ctx::pair`, `Ctx::metric`, `Ctx::legend_row` : `a_two_series_card_draws_arrows_in_its_legend` ;
/// - `Ctx::single` : `a_one_series_card_draws_its_end_marker` ;
/// - `Ctx::tiles`, `Ctx::process_strip` : `the_process_strip_draws_its_tiles` ;
/// - `Ctx::process_table`, `Ctx::head_row`, `Ctx::row`, `Ctx::scrollbar` : `the_process_table_draws_rows_and_a_scrollbar` ;
/// - `Ctx::processes`, `Ctx::detail` (colle, et processus disparu) : `the_glue_runs_and_a_vanished_process_is_said` ;
/// - `Ctx::detail_head` : `the_detail_head_names_the_process` ;
/// - `Ctx::detail_tiles` : `the_detail_tiles_draw_five_values` ;
/// - `Ctx::series_card`, `Ctx::quota_card` : `the_quota_card_draws_its_meter_and_curve`.
#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::monitor::history::History;
    use crate::monitor::source::{MetricsSource, SimulatedMetrics};
    use jaspe_charts::nice_axis;
    use jaspe_theme::{Scheme, Theme};

    fn empty_atlas() -> Atlas<'static> {
        Atlas::parse(&super::EMPTY_ATLAS).unwrap()
    }

    /// Historique de `seconds` mesures (au moins 2), `cores` cœurs et
    /// `procs` processus.
    fn history(seconds: usize, cores: usize, procs: usize) -> History {
        let mut h = History::new();
        let mut s = SimulatedMetrics::new(5);
        for mut sample in s.backlog(0, seconds) {
            sample.cpu.truncate(cores);
            sample.processes.truncate(procs);
            h.push(sample);
        }
        h
    }

    fn state() -> State {
        State {
            view: View::Overview,
            range: Range::Minute,
            sort: Sort::Cpu,
            reverse: false,
            selected: None,
            hover: None,
            scroll: 0,
            simulated: false,
            stale: None,
            whole: true,
        }
    }

    /// Un `Ctx` sur une surface `w × h`, et ce que `f` y dessine.
    fn with_ctx(
        size: (u32, u32),
        theme: Theme,
        icons: Icons,
        f: impl FnOnce(&mut Ctx<'_, '_>, Rect),
    ) -> Surface {
        let mut buffer = Surface::new(size.0, size.1, Color::rgb(1, 2, 3)).unwrap();
        let mut text = TextPainter::new(crate::FONT, crate::terminal::MONO).unwrap();
        let mut icons = icons;
        let mut hits = Vec::new();
        {
            let mut cv = buffer.canvas();
            let rect = Rect::from_ltrb(0, 0, size.0 as i32, size.1 as i32);
            let mut cx = Ctx {
                cv: &mut cv,
                t: &mut text,
                icons: &mut icons,
                c: Colors::new(Scheme::DEFAULT, theme),
                k: 1,
                hits: &mut hits,
            };
            f(&mut cx, rect.inset(4));
        }
        buffer
    }

    fn painted(buffer: &Surface) -> bool {
        buffer
            .data()
            .iter()
            .any(|p| *p != 0xFF01_0203 && *p != 0x0001_0203)
    }

    #[test]
    fn layouts_hold_their_rectangles() {
        for k in [1, 2, 3] {
            for (w, h) in [(260, 160), (1000, 600), (2400, 1400)] {
                let body = Rect::from_ltrb(16 * k, 54 * k, w * k, h * k);
                let l = overview::overview_layout(body, k);
                let cards = [l.cpu, l.memory, l.row[0], l.row[1], l.row[2], l.row[3]];
                for (i, a) in cards.iter().enumerate() {
                    assert!(
                        a.x0() >= body.x0() && a.x1() <= body.x1() && a.y1() <= body.y1(),
                        "{a:?} dans {body:?}"
                    );
                    for b in &cards[i + 1..] {
                        let apart = a.x1() <= b.x0()
                            || b.x1() <= a.x0()
                            || a.y1() <= b.y0()
                            || b.y1() <= a.y0();
                        assert!(apart, "{a:?} chevauche {b:?}");
                    }
                }
                for rows in [0, 1, 3, 14, 200] {
                    let g = processes::table_geometry(body, k, rows);
                    assert!(g.shown >= 1);
                    assert!(g.row_h >= 32 * k && g.row_h <= 42 * k);
                    assert!(
                        g.table.y1() <= body.y1().max(g.table.y0()),
                        "{:?} sous {body:?}",
                        g.table
                    );
                    assert!(g.table.y0() >= processes::geo_strip(body, k).y1());
                }
            }
        }
    }

    #[test]
    fn an_icon_is_drawn_in_its_badge() {
        let atlas = Atlas::parse(jaspe_iconpark::ATLAS).unwrap();
        let b = with_ctx((40, 40), Theme::Light, Icons::new(atlas), |cx, r| {
            cx.badge(Point::new(r.x0(), r.y0()), 28, super::super::domain::CPU);
        });
        assert!(painted(&b));
    }

    #[test]
    fn the_empty_window_says_it_waits() {
        let mut buffer = Surface::new(640, 150, Color::rgb(1, 2, 3)).unwrap();
        let mut text = TextPainter::new(crate::FONT, crate::terminal::MONO).unwrap();
        let mut icons = Icons::new(empty_atlas());
        let mut hits = Vec::new();
        let look = Look {
            theme: Theme::Dark,
            ..Look::default()
        };
        let st = State {
            stale: Some(7),
            ..state()
        };
        let (shown, top) = paint(
            &mut buffer,
            look,
            (&mut text, &mut icons),
            &History::new(),
            &st,
            &mut hits,
        );
        assert_eq!(shown, 0);
        assert!(top > 0 && painted(&buffer));
        assert!(hits.iter().any(|(_, h)| matches!(h, Hit::Tab(_))));
        assert!(hits.iter().any(|(_, h)| matches!(h, Hit::Range(_))));
    }

    #[test]
    fn the_processor_card_draws_its_core_grid() {
        let h = history(8, 3, 3);
        let b = with_ctx(
            (330, 170),
            Theme::Dark,
            Icons::new(empty_atlas()),
            |cx, r| {
                cx.cpu_card(&h, Range::Minute, r);
            },
        );
        assert!(painted(&b));
    }

    #[test]
    fn the_memory_card_draws_its_segmented_bar() {
        let h = history(8, 3, 3);
        let b = with_ctx(
            (300, 180),
            Theme::Light,
            Icons::new(empty_atlas()),
            |cx, r| {
                cx.memory_card(&h, Range::Minute, r);
            },
        );
        assert!(painted(&b));
    }

    #[test]
    fn a_two_series_card_draws_arrows_in_its_legend() {
        let h = history(8, 3, 3);
        let b = with_ctx(
            (250, 140),
            Theme::Dark,
            Icons::new(empty_atlas()),
            |cx, r| {
                cx.pair(
                    &h,
                    Range::Minute,
                    r,
                    (
                        super::super::domain::NETWORK,
                        "Réseau",
                        ["↓ Reçu", "↑ Émis", "reçu + émis"],
                    ),
                    super::super::domain::NETWORK_SERIES,
                    |t| (t.rx, t.tx),
                );
            },
        );
        assert!(painted(&b));
    }

    /// Les boîtes de tous les textes d'une rangée de tuiles ne se
    /// recouvrent jamais, et aucune ne sort de sa tuile : la légende
    /// « Mémoire résidente » et la tendance « +524 ko » du relevé d'audit.
    #[test]
    fn no_two_texts_of_a_tile_overlap_at_any_size() {
        let trend = Some((Trend::Up, alloc::string::String::from("+524 ko")));
        let tiles: Vec<Tile> = [
            "Processeur",
            "Mémoire résidente",
            "Quota utilisé",
            "Capacités",
            "Appels IPC",
        ]
        .iter()
        .map(|label| Tile {
            domain: super::super::domain::MEMORY,
            label,
            value: Value {
                text: "1 524 Mio".into(),
                trend: trend.clone(),
            },
            color: None,
        })
        .take(if cfg!(miri) { 2 } else { 5 })
        .collect();
        // (largeur de la fenêtre en pixels logiques, échelle)
        // Sous Miri, la seule largeur la plus étroite : chaque ligne de texte
        // y coûte des secondes.
        let sizes: &[(i32, i32)] = if cfg!(miri) {
            &[(640, 1)]
        } else {
            &[(640, 1), (1360, 1), (1280, 2), (2560, 1)]
        };
        for &(width, k) in sizes {
            let size = (
                u32::try_from(width * k).unwrap(),
                120 * u32::try_from(k).unwrap(),
            );
            let mut buffer = Surface::new(size.0, size.1, Color::rgb(1, 2, 3)).unwrap();
            let mut text = TextPainter::new(crate::FONT, crate::terminal::MONO).unwrap();
            text.trace();
            let mut icons = Icons::new(empty_atlas());
            let mut hits = Vec::new();
            let row = Rect::from_ltrb(16 * k, 8 * k, (width - 16) * k, 64 * k);
            {
                let mut cv = buffer.canvas();
                let mut cx = Ctx {
                    cv: &mut cv,
                    t: &mut text,
                    icons: &mut icons,
                    c: Colors::new(Scheme::DEFAULT, Theme::Light),
                    k,
                    hits: &mut hits,
                };
                cx.tiles(row, &tiles);
            }
            let boxes = text.take_trace();
            assert!(!boxes.is_empty());
            let boxes: Vec<_> = boxes.into_iter().filter(|(_, t)| !t.is_empty()).collect();
            for (i, (a, ta)) in boxes.iter().enumerate() {
                assert!(
                    a.x1() <= row.x1() && a.x0() >= row.x0(),
                    "« {ta} » sort de la rangée à {width}"
                );
                for (b, tb) in &boxes[i + 1..] {
                    assert!(
                        !a.intersects(b),
                        "« {ta} » {a:?} recouvre « {tb} » {b:?} à {width} × {k}"
                    );
                }
            }
        }
    }

    /// Aucun texte n'en recouvre un autre, et aucun ne sort de la fenêtre,
    /// sur toutes les vues, à toute taille d'écran (de 640 × 480 à
    /// 3840 × 2400, échelles 1 et 2), avec 16 cœurs et des processus.
    /// Constats M1 et M2 du premier essai sur une vraie machine.
    #[test]
    #[cfg_attr(miri, ignore = "des centaines de vues entières ; sur l'hôte")]
    #[allow(clippy::arithmetic_side_effects)]
    fn no_two_texts_overlap_in_any_view_at_any_screen_size() {
        use jaspe_desktop::Look;
        use jaspe_geom::{Scale, Size};
        let h = history(120, 16, 24);
        let pid = h.processes().next().unwrap().last.pid;
        let mut text = TextPainter::new(crate::FONT, crate::terminal::MONO).unwrap();
        let mut icons = Icons::new(empty_atlas());
        let mut failures = Vec::new();
        let screens = [
            (640, 480),
            (800, 600),
            (1024, 768),
            (1280, 720),
            (1360, 768),
            (1920, 1080),
            (2560, 1600),
            (3840, 2400),
        ];
        for (sw, sh) in screens {
            for k in [1u8, 2] {
                // La fenêtre par défaut, réduite à la place de l'écran (le
                // panneau et la barre de titre retirés), puis agrandie.
                let max = (sw / i32::from(k) - 56, sh / i32::from(k) - 32);
                let def = (
                    (crate::monitor::SIZE.width as i32).min(max.0),
                    (crate::monitor::SIZE.height as i32).min(max.1),
                );
                for (w, ht) in [def, max] {
                    for view in [View::Overview, View::Processes, View::Detail(pid)] {
                        let mut st = state();
                        st.view = view;
                        let size = Size::new(w as u32, ht as u32);
                        let mut buffer =
                            Surface::scaled(size, Scale::new(k).unwrap(), Color::rgb(1, 2, 3))
                                .unwrap();
                        text.trace();
                        let mut hits = Vec::new();
                        paint(
                            &mut buffer,
                            Look::default(),
                            (&mut text, &mut icons),
                            &h,
                            &st,
                            &mut hits,
                        );
                        let boxes: Vec<_> = text
                            .take_trace()
                            .into_iter()
                            .filter(|(_, t)| !t.is_empty())
                            .collect();
                        let window = Rect::from_ltrb(0, 0, w * i32::from(k), ht * i32::from(k));
                        for (i, (a, ta)) in boxes.iter().enumerate() {
                            if a.x1() > window.x1() || a.x0() < 0 || a.y1() > window.y1() {
                                failures.push(format!("{view:?} {w}x{ht}x{k} « {ta} » sort"));
                            }
                            for (b, tb) in &boxes[i + 1..] {
                                if a.intersects(b) {
                                    failures
                                        .push(format!("{view:?} {w}x{ht}x{k} « {ta} » / « {tb} »"));
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(
            failures.is_empty(),
            "{} chevauchements, dont : {:#?}",
            failures.len(),
            &failures[..failures.len().min(30)]
        );
    }

    /// Ce que la source ne mesure pas s'écrit « non mesuré », jamais
    /// « 0 o » : un zéro serait pris pour une mesure.
    #[test]
    #[cfg_attr(miri, ignore = "deux vues entières ; sur l'hôte")]
    fn what_the_source_does_not_measure_is_said_so_and_never_shown_as_zero() {
        use jaspe_desktop::Look;
        let mut h = History::new();
        let mut s = SimulatedMetrics::new(5);
        for mut sample in s.backlog(0, 30) {
            sample.mem_kernel = None;
            sample.mem_buffers = None;
            sample.mem_free = None;
            sample.net_rx = None;
            sample.net_tx = None;
            sample.disk_read = None;
            sample.disk_write = None;
            for p in &mut sample.processes {
                p.ipc = None;
            }
            h.push(sample);
        }
        let pid = h.processes().next().unwrap().last.pid;
        let mut text = TextPainter::new(crate::FONT, crate::terminal::MONO).unwrap();
        let mut icons = Icons::new(empty_atlas());
        let mut texts = |view| {
            let mut st = state();
            st.view = view;
            let mut buffer = Surface::new(1040, 660, Color::rgb(1, 2, 3)).unwrap();
            text.trace();
            paint(
                &mut buffer,
                Look::default(),
                (&mut text, &mut icons),
                &h,
                &st,
                &mut Vec::new(),
            );
            text.take_trace()
                .into_iter()
                .map(|(_, t)| t)
                .collect::<Vec<_>>()
        };
        let overview = texts(View::Overview);
        let count = |all: &[alloc::string::String], needle: &str| {
            all.iter().filter(|t| t.contains(needle)).count()
        };
        // Noyau, tampons, libre, réseau, disque.
        assert_eq!(count(&overview, "non mesuré"), 5, "{overview:?}");
        for zero in ["0\u{a0}o", "0\u{a0}o/s", "Reçu", "Lu "] {
            assert!(
                !overview.iter().any(|t| t == zero || t.starts_with(zero)),
                "{zero} : {overview:?}"
            );
        }
        let detail = texts(View::Detail(pid));
        // La tuile et la carte des appels IPC.
        assert_eq!(count(&detail, "non mesuré"), 2, "{detail:?}");
    }

    #[test]
    fn a_one_series_card_draws_its_end_marker() {
        let h = history(8, 3, 3);
        let b = with_ctx(
            (240, 130),
            Theme::Light,
            Icons::new(empty_atlas()),
            |cx, r| {
                cx.single(
                    &h,
                    Range::Minute,
                    r,
                    (super::super::domain::IRQ, "Interruptions"),
                    |t| t.irq,
                );
            },
        );
        assert!(painted(&b));
    }

    fn procs(h: &History) -> Vec<&crate::monitor::history::ProcHist> {
        h.processes().collect()
    }

    #[test]
    fn the_process_strip_draws_its_tiles() {
        let h = history(8, 3, 3);
        let b = with_ctx(
            (420, 70),
            Theme::Dark,
            Icons::new(empty_atlas()),
            |cx, r| {
                cx.process_strip(&h, &procs(&h), r);
            },
        );
        assert!(painted(&b));
    }

    #[test]
    fn the_process_table_draws_rows_and_a_scrollbar() {
        let h = history(8, 3, 2);
        let st = State {
            view: View::Processes,
            selected: Some(1),
            hover: Some(2),
            ..state()
        };
        // Un seul rang tient sur deux : la barre de défilement.
        let b = with_ctx(
            (420, 190),
            Theme::Dark,
            Icons::new(empty_atlas()),
            |cx, r| {
                let shown = cx.process_table(&st, &procs(&h), r.inset(0));
                assert_eq!(shown, 1);
                assert!(cx.hits.iter().any(|(_, hit)| matches!(hit, Hit::Row(_))));
                assert!(cx.hits.iter().any(|(_, hit)| matches!(hit, Hit::Column(_))));
            },
        );
        assert!(painted(&b));
    }

    #[test]
    fn the_glue_runs_and_a_vanished_process_is_said() {
        let h = history(8, 3, 3);
        // Surfaces trop petites pour tracer plus que les colles : les tuiles
        // et le tableau sortent de la zone, le message du détail reste.
        let b = with_ctx(
            (60, 30),
            Theme::Light,
            Icons::new(empty_atlas()),
            |cx, r| {
                let st = State {
                    view: View::Processes,
                    ..state()
                };
                cx.processes(&h, &st, r);
                cx.detail(&h, &st, 4_000_000, r);
            },
        );
        assert!(painted(&b));
    }

    #[test]
    fn the_detail_head_names_the_process() {
        let h = history(8, 3, 3);
        let p = procs(&h)[0];
        let st = State {
            range: Range::Hour,
            ..state()
        };
        let b = with_ctx(
            (330, 40),
            Theme::Light,
            Icons::new(empty_atlas()),
            |cx, r| {
                // Une heure demandée : le détail ne montre que cinq minutes.
                assert_eq!(cx.detail_head(p, p.last.pid, &st, r), Range::Five);
                assert!(cx.hits.iter().any(|(_, hit)| matches!(hit, Hit::Back)));
            },
        );
        assert!(painted(&b));
    }

    #[test]
    fn the_detail_tiles_draw_five_values() {
        let h = history(8, 3, 3);
        let p = procs(&h)[0];
        let b = with_ctx(
            (430, 110),
            Theme::Dark,
            Icons::new(empty_atlas()),
            |cx, r| {
                let [cpu, mem, ipc, quota] = cx.detail_tiles(p, Range::Minute, r);
                assert!(!cpu.is_empty() && !mem.is_empty() && !ipc.is_empty() && !quota.is_empty());
            },
        );
        assert!(painted(&b));
    }

    #[test]
    fn the_quota_card_draws_its_meter_and_curve() {
        let h = history(8, 3, 3);
        let p = h.processes().find(|p| p.last.quota > 0).unwrap();
        let used: Vec<i64> = p.quota.recent(8).copied().collect();
        let b = with_ctx(
            (250, 160),
            Theme::Dark,
            Icons::new(empty_atlas()),
            |cx, r| {
                cx.quota_card(r, p, &used, Range::Minute);
            },
        );
        assert!(painted(&b));
        // La carte de courbe des trois autres graphes : construite, sans la dessiner.
        let m = Ctx::series_card(
            super::super::domain::CPU,
            ("t", "s"),
            &used,
            (
                Colors::new(Scheme::DEFAULT, Theme::Dark).data(0),
                Quantity::Percent,
            ),
            nice_axis(10, 3),
            Range::Minute,
        );
        assert_eq!(m.lines.len(), 1);
    }
}
