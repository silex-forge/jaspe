//! « Moniteur » : un moniteur système aux graphes de `jaspe-charts`.
//!
//! Trois vues, toutes au clavier :
//!
//! | Touche | Effet |
//! |---|---|
//! | Tab, Maj+Tab | passer de la vue d'ensemble aux processus |
//! | ←, → (vue d'ensemble, détail) | durée de l'historique : 60 s, 5 min, 1 h |
//! | ←, → (processus) | colonne de tri |
//! | R | inverser le tri |
//! | ↑, ↓, Début, Fin, Page | choisir un processus |
//! | Entrée | détail du processus choisi |
//! | Échap, Retour arrière | revenir à la liste |
//!
//! La vue d'ensemble montre le processeur (total, par cœur), la mémoire
//! (aire empilée par usage), le réseau, le disque, les interruptions et les
//! appels IPC. Les valeurs se rafraîchissent une fois par seconde, sans
//! transition : le rendu est opaque et sans animation.
//!
//! Les mesures viennent d'un [`MetricsSource`] ; sans service, une source
//! simulée et déterministe les invente, et le bandeau le dit.

#![allow(
    clippy::arithmetic_side_effects,
    reason = "mise en page en pixels bornée par la taille de la fenêtre (au plus 16 384 px) ; les mesures de la source sont ramenées dans des bornes à l'entrée (Sample::bounded) et les débits en i64 saturants"
)]

mod domain;
mod history;
mod source;
mod view;

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::Cell;

use jaspe_charts::TextPainter;
use jaspe_desktop::Exposure;
use jaspe_desktop::{Client, ClientEvent, ClientRequest, Look};
use jaspe_geom::{Rect, Size};
use jaspe_raster::Surface;
use jaspe_ui::{Button, Input, Key, Mods};

pub use history::Range;
pub use source::{
    MAX_CORES, MAX_PROCESSES, MetricsSource, ProcessSample, Sample, SimulatedMetrics,
};

use history::History;
use view::{Hit, Icons};

/// Secondes sans mesure à partir desquelles le bandeau le dit.
const STALE_SECS: u64 = 3;

/// Zone cliente demandée.
pub(crate) const SIZE: Size = Size::new(1040, 660);
/// Plus petite zone cliente.
pub(crate) const MIN: Size = Size::new(640, 440);

/// Les vues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum View {
    Overview,
    Processes,
    Detail(u32),
}

/// Colonne de tri de la liste des processus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sort {
    Name,
    Cpu,
    Memory,
    Quota,
    Caps,
}

impl Sort {
    const ALL: [Self; 5] = [Self::Name, Self::Cpu, Self::Memory, Self::Quota, Self::Caps];

    fn step(self, forward: bool) -> Self {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        let j = if forward {
            (i + 1).min(4)
        } else {
            i.saturating_sub(1)
        };
        Self::ALL.get(j).copied().unwrap_or(self)
    }

    /// Le tri naturel d'une colonne : les noms de A à Z, le reste du plus
    /// grand au plus petit.
    pub(crate) const fn descending(self) -> bool {
        !matches!(self, Self::Name)
    }
}

/// Horloge partagée avec le bureau (ms ; `None` : pas encore lue).
pub(crate) type Clock = Rc<Cell<Option<u64>>>;

/// L'application.
pub struct Monitor {
    source: Box<dyn MetricsSource>,
    history: History,
    clock: Clock,
    /// Fenêtres ouvertes, comptées par le bureau (il réveille la plateforme
    /// chaque seconde tant qu'il y en a).
    open: Rc<Cell<usize>>,
    text: TextPainter,
    icons: Icons,
    view: View,
    range: Range,
    sort: Sort,
    reverse: bool,
    selected: Option<u32>,
    /// Le processus sous le pointeur.
    hover: Option<u32>,
    /// L'heure de la dernière lecture de l'horloge (ms).
    now: u64,
    /// L'heure de la dernière mesure reçue (ms).
    last_sample: Option<u64>,
    /// L'heure de la première lecture de l'horloge (ms).
    opened_at: u64,
    /// Nombre de mesures passées demandées à l'ouverture : une heure.
    wanted: usize,
    /// Secondes sans mesure, quand elles passent le seuil.
    stale: Option<u64>,
    /// Tout redessiner (l'en-tête aussi) au prochain tour.
    whole: bool,
    /// Première rangée montrée de la liste.
    scroll: usize,
    /// Rangées que la liste montre (connu au dernier dessin).
    rows_shown: usize,
    size: Size,
    scale: u32,
    look: Option<Look>,
    loaded: bool,
    dirty: bool,
    hits: Vec<(Rect, Hit)>,
    title: String,
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.open.set(self.open.get().saturating_sub(1));
    }
}

impl Monitor {
    /// Moniteur sur `source`. `None` : une police illisible (binaire
    /// abîmé).
    pub(crate) fn new(
        source: Box<dyn MetricsSource>,
        atlas: jaspe_icons::Atlas<'static>,
        (clock, open): (Clock, Rc<Cell<usize>>),
    ) -> Option<Self> {
        let text = TextPainter::new(crate::FONT, crate::terminal::MONO)?;
        open.set(open.get().saturating_add(1));
        Some(Self {
            source,
            history: History::new(),
            clock,
            open,
            text,
            icons: Icons::new(atlas),
            view: View::Overview,
            range: Range::Minute,
            sort: Sort::Cpu,
            reverse: false,
            selected: None,
            hover: None,
            now: 0,
            last_sample: None,
            opened_at: 0,
            wanted: history::COARSE * history::COARSE_SECONDS + 1,
            stale: None,
            whole: true,
            scroll: 0,
            rows_shown: 8,
            size: Size::new(0, 0),
            scale: 1,
            look: None,
            loaded: false,
            dirty: true,
            hits: Vec::new(),
            title: String::new(),
        })
    }

    /// Prend les mesures nouvelles : l'historique passé à la première
    /// lecture de l'horloge, puis une mesure par seconde. `true` si
    /// quelque chose a changé.
    fn pull(&mut self) -> bool {
        let Some(now) = self.clock.get() else {
            return false;
        };
        self.now = now;
        let mut changed = false;
        if !self.loaded {
            self.loaded = true;
            self.opened_at = now;
            for sample in self.source.backlog(now, self.wanted) {
                self.history.push(sample);
            }
            changed = true;
        }
        if let Some(sample) = self.source.sample(now) {
            self.history.push(sample);
            self.last_sample = Some(now);
            changed = true;
        }
        if changed {
            self.keep_selection();
        }
        // Une source qui se tait plus de trois secondes : le bandeau le dit,
        // et compte les secondes.
        let silent = now.saturating_sub(self.last_sample.unwrap_or(self.opened_at)) / 1000;
        let stale = (silent >= STALE_SECS).then_some(silent);
        if stale != self.stale {
            self.stale = stale;
            self.whole = true;
            changed = true;
        }
        changed
    }

    /// Le processus choisi existe encore ; sinon le premier de la liste.
    fn keep_selection(&mut self) {
        let rows = view::sorted(&self.history, self.sort, self.reverse);
        if self.selected.is_none_or(|pid| !rows.contains(&pid)) {
            self.selected = rows.first().copied();
        }
        if let View::Detail(pid) = self.view
            && !rows.contains(&pid)
        {
            self.view = View::Processes;
        }
    }

    fn rows(&self) -> Vec<u32> {
        view::sorted(&self.history, self.sort, self.reverse)
    }

    fn move_selection(&mut self, to: impl FnOnce(usize, usize) -> usize) {
        let rows = self.rows();
        let at = self
            .selected
            .and_then(|pid| rows.iter().position(|p| *p == pid))
            .unwrap_or(0);
        let next = to(at, rows.len()).min(rows.len().saturating_sub(1));
        self.selected = rows.get(next).copied();
        // Garde la rangée dans la fenêtre de la liste.
        let shown = self.rows_shown.max(1);
        if next < self.scroll {
            self.scroll = next;
        } else if next >= self.scroll + shown {
            self.scroll = next + 1 - shown;
        }
    }

    fn switch_view(&mut self) {
        self.view = match self.view {
            View::Overview => View::Processes,
            View::Processes | View::Detail(_) => View::Overview,
        };
    }

    /// Une touche : `true` si elle a changé l'écran.
    fn key(&mut self, key: Key, mods: Mods) -> bool {
        if mods.ctrl || mods.alt || mods.logo {
            return false;
        }
        match (key, self.view) {
            (Key::Tab, _) => self.switch_view(),
            (Key::Left | Key::Right, View::Overview | View::Detail(_)) => {
                let before = self.range;
                self.range = self.range.step(key == Key::Right);
                return self.range != before;
            }
            (Key::Left | Key::Right, View::Processes) => {
                let before = self.sort;
                self.sort = self.sort.step(key == Key::Right);
                self.reverse = false;
                self.scroll = 0;
                return self.sort != before;
            }
            (Key::Char('r' | 'R'), View::Processes) => self.reverse = !self.reverse,
            (Key::Up, View::Processes) => self.move_selection(|at, _| at.saturating_sub(1)),
            (Key::Down, View::Processes) => self.move_selection(|at, _| at + 1),
            (Key::Home, View::Processes) => self.move_selection(|_, _| 0),
            (Key::End, View::Processes) => self.move_selection(|_, n| n),
            (Key::PageUp, View::Processes) => {
                let page = self.rows_shown;
                self.move_selection(|at, _| at.saturating_sub(page));
            }
            (Key::PageDown, View::Processes) => {
                let page = self.rows_shown;
                self.move_selection(|at, _| at + page);
            }
            (Key::Enter, View::Processes) => {
                let Some(pid) = self.selected else {
                    return false;
                };
                self.view = View::Detail(pid);
            }
            (Key::Escape | Key::Backspace, View::Detail(_)) => self.view = View::Processes,
            _ => return false,
        }
        true
    }

    /// Un clic au pixel `at`.
    fn click(&mut self, at: jaspe_geom::Point) -> bool {
        // Le pointeur est en unités, les zones en pixels.
        let k = i32::try_from(self.scale).unwrap_or(1);
        let at = jaspe_geom::Point::new(at.x.saturating_mul(k), at.y.saturating_mul(k));
        let Some(hit) = self
            .hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(at))
            .map(|h| h.1)
        else {
            return false;
        };
        match hit {
            Hit::Tab(view) => self.view = view,
            Hit::Range(range) => self.range = range,
            Hit::Column(sort) => {
                if self.sort == sort {
                    self.reverse = !self.reverse;
                } else {
                    self.sort = sort;
                    self.reverse = false;
                }
                self.scroll = 0;
            }
            Hit::Row(pid) => {
                // Un second clic sur la rangée choisie ouvre son détail.
                if self.selected == Some(pid) {
                    self.view = View::Detail(pid);
                }
                self.selected = Some(pid);
            }
            Hit::Back => self.view = View::Processes,
        }
        true
    }

    /// Dessine et rend ce qui a changé, en unités : toute la fenêtre, ou
    /// seulement le corps quand c'est une mesure ou le survol qui a bougé.
    fn draw(&mut self, buffer: &mut Surface, look: Look) -> Rect {
        let whole = self.whole || self.look != Some(look);
        self.look = Some(look);
        self.dirty = false;
        self.whole = false;
        let scale = buffer.scale();
        self.scale = u32::from(scale.factor());
        let mut hits = Vec::new();
        let (shown, top) = view::paint(
            buffer,
            look,
            (&mut self.text, &mut self.icons),
            &self.history,
            &view::State {
                view: self.view,
                range: self.range,
                sort: self.sort,
                reverse: self.reverse,
                selected: self.selected,
                hover: self.hover,
                scroll: self.scroll,
                simulated: self.source.simulated(),
                stale: self.stale,
                whole,
            },
            &mut hits,
        );
        self.rows_shown = shown;
        // Les zones cliquables de l'en-tête ne sont refaites qu'avec lui.
        if whole {
            self.hits = hits;
        } else {
            self.hits
                .retain(|(_, h)| matches!(h, Hit::Tab(_) | Hit::Range(_)));
            self.hits.extend(hits);
        }
        let all = Rect::from_origin_size(jaspe_geom::Point::ORIGIN, buffer.logical_size());
        if whole {
            all
        } else {
            let k = i32::try_from(self.scale).unwrap_or(1).max(1);
            Rect::from_ltrb(all.x0(), top / k, all.x1(), all.y1())
        }
    }

    /// Le processus sous le pointeur (en unités), s'il y en a un.
    fn row_at(&self, at: jaspe_geom::Point) -> Option<u32> {
        let k = i32::try_from(self.scale).unwrap_or(1);
        let at = jaspe_geom::Point::new(at.x.saturating_mul(k), at.y.saturating_mul(k));
        self.hits.iter().rev().find_map(|(r, h)| match h {
            Hit::Row(pid) if r.contains(at) => Some(*pid),
            _ => None,
        })
    }
}

impl Client for Monitor {
    /// Des mesures de la machine.
    fn exposure(&self) -> Exposure {
        Exposure::Shareable
    }

    fn event(&mut self, event: ClientEvent, buffer: &mut Surface, look: Look) -> Rect {
        match event {
            ClientEvent::Resized(size) => {
                self.size = size;
                self.pull();
                return self.draw(buffer, look);
            }
            ClientEvent::Input(Input::KeyDown(key, mods)) => {
                let changed = self.key(key, mods);
                self.whole |= changed;
                self.dirty |= changed;
            }
            ClientEvent::Input(Input::PointerMove(at)) => {
                let hover = self.row_at(at);
                self.dirty |= hover != self.hover;
                self.hover = hover;
            }
            ClientEvent::Input(Input::PointerDown(at, Button::Primary)) => {
                let changed = self.click(at);
                self.whole |= changed;
                self.dirty |= changed;
            }
            ClientEvent::Input(Input::Wheel { dy, .. }) if self.view == View::Processes => {
                let rows = self.rows().len();
                let max = rows.saturating_sub(self.rows_shown);
                let step = if dy > 0 { 3 } else { 0 };
                let back = if dy < 0 { 3 } else { 0 };
                let next = (self.scroll + step).saturating_sub(back).min(max);
                self.dirty |= next != self.scroll;
                self.scroll = next;
            }
            ClientEvent::Input(_) | ClientEvent::Focused | ClientEvent::CloseRequested => {}
        }
        self.dirty |= self.pull();
        if self.dirty || self.look != Some(look) {
            self.draw(buffer, look)
        } else {
            Rect::EMPTY
        }
    }

    fn poll(&mut self, buffer: &mut Surface, look: Look) -> Rect {
        self.dirty |= self.pull();
        if self.dirty || self.look != Some(look) {
            self.draw(buffer, look)
        } else {
            Rect::EMPTY
        }
    }

    fn request(&mut self) -> Option<ClientRequest> {
        let wanted = match self.view {
            View::Overview => "Vue d'ensemble",
            View::Processes => "Processus",
            View::Detail(_) => "Détail d'un processus",
        };
        if self.title == wanted {
            return None;
        }
        self.title = String::from(wanted);
        Some(ClientRequest::Title(String::from(wanted)))
    }
}

/// Jumeau, sous Miri, de la logique de `Monitor` (les essais de rendu du
/// bureau sont dans `tests/moniteur.rs`, le tracé par morceau dans
/// `view::tests`) : touches, clic, survol, réveil, zone abîmée, titre et
/// fermeture, tant que l'historique n'a pas de seconde mesure, donc sans
/// autre tracé que l'attente.
#[cfg(test)]
mod tests {
    use super::*;
    use jaspe_desktop::ClientEvent;
    use jaspe_geom::Size;
    use jaspe_raster::Color;
    use jaspe_theme::Theme;

    fn waiting_monitor(clock: &Clock, open: &Rc<Cell<usize>>) -> Monitor {
        let atlas = jaspe_icons::Atlas::parse(&view::EMPTY_ATLAS).unwrap();
        let mut m = Monitor::new(
            Box::new(SimulatedMetrics::new(3)),
            atlas,
            (clock.clone(), open.clone()),
        )
        .unwrap();
        m.wanted = 5;
        m
    }

    fn dark() -> Look {
        Look {
            theme: Theme::Dark,
            ..Look::default()
        }
    }

    #[test]
    fn the_monitor_draws_whole_once_then_keeps_still_and_closes() {
        let clock: Clock = Rc::new(Cell::new(None));
        let open = Rc::new(Cell::new(0));
        let mut m = waiting_monitor(&clock, &open);
        assert_eq!(open.get(), 1);
        let mut buffer = Surface::new(60, 50, Color::rgb(1, 2, 3)).unwrap();
        let look = dark();
        // Sans horloge : rien à mesurer, l'attente se dessine entière.
        let all = m.event(ClientEvent::Resized(Size::new(60, 50)), &mut buffer, look);
        assert!(!all.is_empty());
        // Rien n'a changé : rien à redessiner, ni au repos ni au survol.
        assert!(m.poll(&mut buffer, look).is_empty());
        let hover = Input::PointerMove(jaspe_geom::Point::new(10, 10));
        assert!(
            m.event(ClientEvent::Input(hover), &mut buffer, look)
                .is_empty()
        );
        // Les touches changent de vue, y compris vers le détail, sans rien
        // dessiner (elles ne tracent qu'au tour d'après).
        let mods = Mods::default();
        assert!(m.key(Key::Tab, mods));
        assert_eq!(m.view, View::Processes);
        m.key(Key::Down, mods);
        m.key(Key::Enter, mods);
        m.key(Key::Escape, mods);
        assert!(m.key(Key::Tab, mods));
        assert_eq!(m.view, View::Overview);
        assert!(!m.key(Key::Left, Mods { ctrl: true, ..mods }));
        // Un clic sur rien ne change rien.
        assert!(!m.click(jaspe_geom::Point::new(-5, -5)));
        assert!(m.request().is_some());
        drop(m);
        assert_eq!(open.get(), 0);
    }

    #[test]
    fn a_new_second_repaints_only_the_body() {
        let clock: Clock = Rc::new(Cell::new(None));
        let open = Rc::new(Cell::new(0));
        let mut m = waiting_monitor(&clock, &open);
        let mut buffer = Surface::new(60, 50, Color::rgb(1, 2, 3)).unwrap();
        // L'en-tête est réputé dessiné : seule la première mesure se voit.
        let look = dark();
        m.look = Some(look);
        m.whole = false;
        m.size = Size::new(60, 50);
        m.scale = 1;
        clock.set(Some(0));
        let part = m.poll(&mut buffer, look);
        assert!(!part.is_empty() && part.y0() > 0, "zone abîmée : {part:?}");
    }
}
