//! Barre d'onglets (charte 6.7, `.onglets` de `design/mockups/jaspe.css`) :
//! 32 px de haut, fond `systeme`, filet `bordure` de 1 px en bas. Un
//! onglet : libellé `corps` en `texte_doux` à 12 px du bord, séparateur
//! `bordure` de 1 px côté fin ; l'actif est sur `surface`, couvre le filet
//! du bas, porte une arête `encre` de 2 px en haut et son libellé en 600 ;
//! survol sur `survol` ; focus au clavier par un anneau de 2 px dans
//! l'onglet actif. Fermer : croix de 16 px dans une cible de 24, montrée
//! pour l'onglet actif ou survolé.
//!
//! Largeurs : entre 64 et 240 px. L'actif garde son libellé entier jusqu'à
//! min(240 px, 60 % de la barre) ; quand la place manque, les autres se
//! partagent le reste, élidés, jusqu'à 64 px. S'ils ne tiennent plus à
//! 64 px, un bouton de débordement de 32 px paraît côté fin : la barre
//! montre la suite d'onglets qui contient l'actif, et
//! [`Tabs::open_overflow`] liste les autres dans un menu.
//!
//! La barre est un seul arrêt de tabulation : flèches (en miroir en
//! droite-à-gauche), Début et Fin choisissent l'onglet, sans boucle. Elle
//! ne retire jamais un onglet d'elle-même : la croix signale
//! [`ActionKind::CloseRequested`], l'appelant décide
//! ([`Tabs::remove_tab`]).

use alloc::vec::Vec;

use jaspe_geom::{Fixed, Point, Rect, Work};
use jaspe_icons::IconSize;
use jaspe_theme::{Token, font, height, space, text};
use jaspe_ui::{
    ActionKind, Content, Dim, Dir, DisplayList, Event, EventCx, Item, Key, Kind, PaintCx,
    Placement, Reply, Role, Style, TextId, TextStyle, Ui, UiError, Widget, WidgetId,
};

use crate::{Menu, look};

/// Onglets au plus dans une barre.
pub const MAX_TABS: usize = 64;

/// Cible de la croix (px).
const CLOSE: i32 = 24;
/// Écart entre le libellé et la croix, puis entre la croix et le filet (px).
const CLOSE_GAP: (i32, i32) = (6, 4);
/// Largeur du bouton de débordement (px).
const MORE: i32 = 32;
/// Côté des icônes (px).
const ICON: i32 = 16;
/// Arête de l'onglet actif (px).
const EDGE: i32 = 2;

fn px(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

/// Un onglet : libellé en 400 puis en 600, largeur naturelle du plus large.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tab {
    labels: [TextId; 2],
    natural: i32,
}

/// Partie de la barre sous le pointeur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Tab(usize),
    Close(usize),
    More,
}

/// Placement des onglets dans une barre de largeur donnée : `count`
/// onglets montrés à partir de `first`, leurs largeurs, bouton de
/// débordement.
#[derive(Clone, Copy, Debug)]
struct Placed {
    first: usize,
    count: usize,
    widths: [i32; MAX_TABS],
    more: bool,
}

/// Barre d'onglets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tabs {
    tabs: Vec<Tab>,
    active: usize,
    /// Premier onglet montré quand la barre déborde.
    first: usize,
    closable: bool,
    hover: Option<Part>,
}

impl Tabs {
    /// Ajoute une barre d'onglets vide, pleine largeur, à la fin de
    /// `parent` ; `closable` : chaque onglet porte une croix.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add(ui: &mut Ui<'_, '_>, parent: WidgetId, closable: bool) -> Result<WidgetId, UiError> {
        let h = Fixed::from_int(px(height::ONGLET));
        let style = Style {
            width: Dim::Fill(1),
            height: Dim::Px(h),
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: Fixed::ZERO,
                height: h,
            }))
        };
        ui.add(
            parent,
            style,
            Self {
                tabs: Vec::new(),
                active: 0,
                first: 0,
                closable,
                hover: None,
            },
        )
    }

    /// Ajoute l'onglet `label` à la fin de la barre `id` et rend son rang.
    /// Le libellé, coupé à la borne des noms, est mesuré tout de suite
    /// (`work`). Le premier onglet ajouté est l'actif.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`] si `id` n'est pas une barre d'onglets ;
    /// [`UiError::TooManyWidgets`] au-delà de [`MAX_TABS`] ;
    /// [`UiError::Exhausted`] si la mesure dépasse `work` ; celles de
    /// [`Ui::add_text`].
    pub fn push(
        ui: &mut Ui<'_, '_>,
        id: WidgetId,
        label: &str,
        work: &mut Work,
    ) -> Result<usize, UiError> {
        let len = ui.get::<Self>(id).ok_or(UiError::UnknownWidget)?.len();
        if len >= MAX_TABS {
            return Err(UiError::TooManyWidgets);
        }
        let bytes = crate::launcher::kept(label);
        let mut labels = [None; 2];
        let mut natural = 0i32;
        let mut fail = None;
        for (slot, ty) in labels.iter_mut().zip([font::CORPS, font::CORPS_FORT]) {
            match ui.add_text(bytes.as_slice(), TextStyle::label(ty), 1) {
                Ok(t) => {
                    *slot = Some(t);
                    match ui.texts_mut().measure_natural(t, work) {
                        Some((w, _)) => natural = natural.max(w.ceil()),
                        None => fail = Some(UiError::Exhausted),
                    }
                }
                Err(e) => fail = Some(e),
            }
        }
        let tab = match (labels, fail) {
            ([Some(a), Some(b)], None) => Tab {
                labels: [a, b],
                natural,
            },
            _ => {
                for t in labels.into_iter().flatten() {
                    ui.texts_mut().remove(t);
                }
                return Err(fail.unwrap_or(UiError::Exhausted));
            }
        };
        ui.update::<Self, _>(id, |tabs, _| {
            tabs.tabs.push(tab);
            (Reply::REPAINT, len)
        })
    }

    /// Retire l'onglet de rang `index` de la barre `id`. L'onglet actif
    /// reste le même ; si c'est lui qu'on retire, le suivant prend sa
    /// place (ou le dernier).
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`] si `id` n'est pas une barre d'onglets ou
    /// si elle n'a pas d'onglet de ce rang.
    pub fn remove_tab(ui: &mut Ui<'_, '_>, id: WidgetId, index: usize) -> Result<(), UiError> {
        let gone = ui.update::<Self, _>(id, |tabs, texts| {
            if index >= tabs.tabs.len() {
                return (Reply::IGNORED, false);
            }
            let tab = tabs.tabs.remove(index);
            for t in tab.labels {
                texts.remove(t);
            }
            if index < tabs.active {
                tabs.active = tabs.active.saturating_sub(1);
            }
            tabs.active = tabs.active.min(tabs.tabs.len().saturating_sub(1));
            tabs.hover = None;
            (Reply::REPAINT, true)
        })?;
        if gone {
            Ok(())
        } else {
            Err(UiError::UnknownWidget)
        }
    }

    /// Ouvre, sous le bouton de débordement de la barre `id`, le menu des
    /// onglets qu'elle ne montre pas (au dernier dessin), dans leur ordre ;
    /// le focus va au premier (avec l'anneau si `keyboard`). L'élément
    /// choisi signale `Activated` ; [`TabOverflow::tab`] donne le rang de
    /// l'onglet à rendre actif ([`Tabs::set_active`]).
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`] si `id` n'est pas une barre d'onglets
    /// qui déborde ; celles de [`Menu::open`] et de [`Menu::add_item`].
    pub fn open_overflow(
        ui: &mut Ui<'_, '_>,
        id: WidgetId,
        keyboard: bool,
        work: &mut Work,
    ) -> Result<TabOverflow, UiError> {
        let bar = ui.rect(id).ok_or(UiError::UnknownWidget)?;
        let dir = ui.direction();
        let tabs = ui.get::<Self>(id).ok_or(UiError::UnknownWidget)?;
        let anchor = tabs.more_rect(bar, dir).ok_or(UiError::UnknownWidget)?;
        let placed = tabs.place(bar);
        let shown = placed.first..placed.first.saturating_add(placed.count);
        let hidden: Vec<(usize, TextId)> = tabs
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, _)| !shown.contains(i))
            .map(|(i, t)| (i, t.labels[0]))
            .collect();
        let menu = Menu::open(ui, anchor, Placement::Below)?;
        let mut items = Vec::with_capacity(hidden.len());
        let mut label = Vec::new();
        for (index, text) in hidden {
            label.clear();
            label.extend_from_slice(ui.texts().get(text).unwrap_or_default());
            let name = core::str::from_utf8(&label).unwrap_or_default();
            let item = Menu::add_item(ui, menu, None, name, None)?;
            items.push((item, index));
        }
        Menu::focus_first(ui, menu, keyboard, work)?;
        Ok(TabOverflow { menu, items })
    }

    /// Nombre d'onglets.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    /// Aucun onglet ?
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// Rang de l'onglet actif (0 pour une barre vide).
    #[must_use]
    pub const fn active(&self) -> usize {
        self.active
    }

    /// Rend actif l'onglet de rang `index`, ramené au dernier s'il n'existe
    /// pas (l'appelant redessine : [`Ui::update`]).
    pub fn set_active(&mut self, index: usize) {
        self.active = index.min(self.tabs.len().saturating_sub(1));
    }

    /// Rectangle de l'onglet `index` dans la barre `bar`, s'il est montré
    /// (ancre d'une infobulle).
    #[must_use]
    pub fn tab_rect(&self, bar: Rect, dir: Dir, index: usize) -> Option<Rect> {
        let p = self.place(bar);
        let k = index.checked_sub(p.first).filter(|k| *k < p.count)?;
        let before = p
            .widths
            .iter()
            .skip(p.first)
            .take(k)
            .fold(0i32, |a, w| a.saturating_add(*w));
        let w = *p.widths.get(index)?;
        Some(slot(bar, dir, before, w))
    }

    /// Cible de la croix de l'onglet `index`, s'il est montré et si la
    /// barre a des croix : 24 × 24 px, à 4 px du séparateur.
    #[must_use]
    pub fn close_rect(&self, bar: Rect, dir: Dir, index: usize) -> Option<Rect> {
        if !self.closable {
            return None;
        }
        let t = self.tab_rect(bar, dir, index)?;
        let off = CLOSE_GAP.1.saturating_add(1);
        let y = t
            .y0()
            .saturating_add(px(t.height()).saturating_sub(CLOSE) / 2);
        let x = match dir {
            Dir::Ltr => t.x1().saturating_sub(off).saturating_sub(CLOSE),
            Dir::Rtl => t.x0().saturating_add(off),
        };
        Some(Rect::from_ltrb(
            x,
            y,
            x.saturating_add(CLOSE),
            y.saturating_add(CLOSE),
        ))
    }

    /// Rectangle du bouton de débordement dans la barre `bar`, s'il est
    /// montré : 32 px côté fin.
    #[must_use]
    pub fn more_rect(&self, bar: Rect, dir: Dir) -> Option<Rect> {
        if !self.place(bar).more {
            return None;
        }
        let w = MORE.min(px(bar.width()));
        Some(slot(bar, dir, px(bar.width()).saturating_sub(w), w))
    }

    /// Largeur voulue de l'onglet `i` : libellé, marges, croix, filet ;
    /// entre 64 px et `max`.
    fn wanted(&self, i: usize, max: i32) -> i32 {
        let min = px(text::ONGLET_MIN);
        let pad = px(space::M);
        let tail = if self.closable {
            CLOSE_GAP
                .0
                .saturating_add(CLOSE)
                .saturating_add(CLOSE_GAP.1)
        } else {
            pad
        };
        let natural = self.tabs.get(i).map_or(0, |t| t.natural);
        natural
            .saturating_add(pad)
            .saturating_add(tail)
            .saturating_add(1)
            .clamp(min, max.max(min))
    }

    /// Place les onglets dans la barre `bar`.
    fn place(&self, bar: Rect) -> Placed {
        let total = px(bar.width());
        let min = px(text::ONGLET_MIN);
        let max = px(text::ONGLET_MAX);
        let n = self.tabs.len();
        let mut placed = Placed {
            first: 0,
            count: n,
            widths: [0; MAX_TABS],
            more: false,
        };
        if n == 0 {
            return placed;
        }
        // L'actif : son libellé entier jusqu'à min(240 px, 60 % de la barre).
        let own = self.wanted(self.active, max.min(total.saturating_mul(3) / 5).min(total));
        let others = total.saturating_sub(own);
        let sum = |cap: i32| {
            (0..n)
                .filter(|i| *i != self.active)
                .fold(0i32, |a, i| a.saturating_add(self.wanted(i, cap)))
        };
        // Le plafond le plus haut, de 240 à 64 px, sous lequel tout tient.
        let mut cap = max;
        while cap > min && sum(cap) > others {
            cap = cap.saturating_sub(1);
        }
        if sum(cap) <= others {
            for (i, w) in placed.widths.iter_mut().enumerate().take(n) {
                *w = if i == self.active {
                    own
                } else {
                    self.wanted(i, cap)
                };
            }
            return placed;
        }
        // Débordement : l'actif, autant d'autres à 64 px que la place en
        // laisse à côté du bouton, et la suite qui le contient par le plus
        // court déplacement depuis la dernière montrée.
        placed.more = true;
        let room = others.saturating_sub(MORE).max(0);
        let fit = usize::try_from(room.checked_div(min).unwrap_or(0))
            .unwrap_or(0)
            .saturating_add(1)
            .min(n);
        let mut first = self.first.min(n.saturating_sub(fit));
        if self.active < first {
            first = self.active;
        } else if self.active >= first.saturating_add(fit) {
            first = self.active.saturating_add(1).saturating_sub(fit);
        }
        placed.first = first;
        placed.count = fit;
        for (i, w) in placed.widths.iter_mut().enumerate().skip(first).take(fit) {
            *w = if i == self.active { own } else { min };
        }
        placed
    }

    /// Partie de la barre au point `at`.
    fn hit(&self, bar: Rect, dir: Dir, at: Point) -> Option<Part> {
        if self.more_rect(bar, dir).is_some_and(|r| r.contains(at)) {
            return Some(Part::More);
        }
        let p = self.place(bar);
        (p.first..p.first.saturating_add(p.count)).find_map(|i| {
            let r = self.tab_rect(bar, dir, i)?;
            if !r.contains(at) {
                return None;
            }
            if self.close_rect(bar, dir, i).is_some_and(|c| c.contains(at)) {
                Some(Part::Close(i))
            } else {
                Some(Part::Tab(i))
            }
        })
    }

    fn choose(&mut self, index: usize, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        if index == self.active || index >= self.tabs.len() {
            return Reply::HANDLED;
        }
        self.active = index;
        cx.emit(ActionKind::Selected(index));
        Reply::REPAINT
    }

    fn paint_tab(
        &self,
        cx: &mut PaintCx<'_, '_, '_>,
        out: &mut DisplayList,
        index: usize,
        tab: Rect,
    ) {
        let Some(labels) = self.tabs.get(index).map(|t| t.labels) else {
            return;
        };
        let s = cx.state();
        let dir = cx.dir();
        let bar = cx.rect();
        let active = index == self.active;
        let hovered = !s.disabled
            && s.hovered
            && matches!(self.hover, Some(Part::Tab(i) | Part::Close(i)) if i == index);
        // Le corps : l'onglet sans son séparateur côté fin.
        let (body, sep) = match dir {
            Dir::Ltr => (
                Rect::from_ltrb(tab.x0(), tab.y0(), tab.x1().saturating_sub(1), tab.y1()),
                tab.x1().saturating_sub(1),
            ),
            Dir::Rtl => (
                Rect::from_ltrb(tab.x0().saturating_add(1), tab.y0(), tab.x1(), tab.y1()),
                tab.x0(),
            ),
        };
        // Sous un onglet inactif, le filet du bas de la barre reste.
        let floor = if active && !s.disabled {
            tab.y1()
        } else {
            tab.y1().saturating_sub(1)
        };
        if active && !s.disabled {
            out.push(Item::Rect {
                rect: body,
                color: Token::Surface,
            });
            out.push(Item::Rect {
                rect: Rect::from_ltrb(
                    body.x0(),
                    body.y0(),
                    body.x1(),
                    body.y0().saturating_add(EDGE),
                ),
                color: Token::Encre,
            });
        } else if hovered {
            out.push(Item::Rect {
                rect: Rect::from_ltrb(body.x0(), body.y0(), body.x1(), floor),
                color: Token::Survol,
            });
        }
        out.push(Item::Rect {
            rect: Rect::from_ltrb(sep, tab.y0(), sep.saturating_add(1), floor),
            color: Token::Bordure,
        });
        if active && s.focus_visible {
            out.push(Item::PanRing {
                rect: body,
                pan: 0,
                width: look::FOCUS,
                color: Token::Focus,
            });
        }
        let pad = px(space::M);
        // La croix n'est montrée que pour l'onglet actif ou survolé ; cachée,
        // elle laisse sa place au libellé (à 64 px, il n'en resterait rien).
        let close = self
            .close_rect(bar, dir, index)
            .filter(|_| !s.disabled && (active || hovered));
        // Le libellé : de la marge du début à la croix (ou à la marge de
        // fin), élidé s'il est trop long.
        let (x0, x1) = match (dir, close) {
            (Dir::Ltr, Some(c)) => (
                body.x0().saturating_add(pad),
                c.x0().saturating_sub(CLOSE_GAP.0),
            ),
            (Dir::Ltr, None) => (body.x0().saturating_add(pad), body.x1().saturating_sub(pad)),
            (Dir::Rtl, Some(c)) => (
                c.x1().saturating_add(CLOSE_GAP.0),
                body.x1().saturating_sub(pad),
            ),
            (Dir::Rtl, None) => (body.x0().saturating_add(pad), body.x1().saturating_sub(pad)),
        };
        let ink = if s.disabled {
            Token::TexteInactif
        } else if active {
            Token::Texte
        } else {
            Token::TexteDoux
        };
        if x1 > x0 {
            look::line_text(
                cx,
                out,
                labels[usize::from(active && !s.disabled)],
                Rect::from_ltrb(x0, tab.y0(), x1, tab.y1()),
                false,
                ink,
            );
        }
        if let Some(c) = close
            && let Some(icon) = cx.icon("close-small")
        {
            let line = if hovered && self.hover == Some(Part::Close(index)) {
                Token::Texte
            } else {
                Token::TexteDoux
            };
            out.push(Item::Icon {
                origin: centered(c),
                icon,
                size: IconSize::S16,
                line: Some(line),
            });
        }
    }
}

/// Tranche de `bar` qui commence à `before` px de son début (dans le sens
/// de l'interface) et large de `width` px.
fn slot(bar: Rect, dir: Dir, before: i32, width: i32) -> Rect {
    match dir {
        Dir::Ltr => {
            let x = bar.x0().saturating_add(before);
            Rect::from_ltrb(x, bar.y0(), x.saturating_add(width), bar.y1())
        }
        Dir::Rtl => {
            let x = bar.x1().saturating_sub(before);
            Rect::from_ltrb(x.saturating_sub(width), bar.y0(), x, bar.y1())
        }
    }
}

/// Coin d'une icône de 16 px centrée dans `r`.
fn centered(r: Rect) -> Point {
    Point::new(
        r.x0()
            .saturating_add(px(r.width()).saturating_sub(ICON) / 2),
        r.y0()
            .saturating_add(px(r.height()).saturating_sub(ICON) / 2),
    )
}

impl Widget for Tabs {
    fn role(&self) -> Role {
        Role::Tabs
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let (bar, dir) = (cx.rect(), cx.dir());
        match *event {
            Event::PointerMove { at } => {
                let h = self.hit(bar, dir, at);
                if h == self.hover {
                    Reply::IGNORED
                } else {
                    self.hover = h;
                    Reply::REPAINT
                }
            }
            Event::PointerUp {
                inside: true, at, ..
            } => match self.hit(bar, dir, at) {
                Some(Part::Tab(i)) => self.choose(i, cx),
                Some(Part::Close(i)) => {
                    cx.emit(ActionKind::CloseRequested(i));
                    Reply::HANDLED
                }
                Some(Part::More) => {
                    cx.emit(ActionKind::Activated);
                    Reply::HANDLED
                }
                None => Reply::HANDLED,
            },
            Event::Key(k @ (Key::Left | Key::Right), m) if look::plain(m) => {
                let toward_end = (k == Key::Right) != (dir == Dir::Rtl);
                let next = if toward_end {
                    self.active.saturating_add(1)
                } else if self.active == 0 {
                    return Reply::HANDLED;
                } else {
                    self.active.saturating_sub(1)
                };
                self.choose(next, cx)
            }
            Event::Key(Key::Home, m) if look::plain(m) => self.choose(0, cx),
            Event::Key(Key::End, m) if look::plain(m) => {
                self.choose(self.tabs.len().saturating_sub(1), cx)
            }
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let bar = cx.rect();
        let dir = cx.dir();
        out.push(Item::Rect {
            rect: bar,
            color: Token::Systeme,
        });
        out.push(Item::Rect {
            rect: Rect::from_ltrb(bar.x0(), bar.y1().saturating_sub(1), bar.x1(), bar.y1()),
            color: Token::Bordure,
        });
        let placed = self.place(bar);
        // La suite montrée est retenue : le prochain choix la déplace du
        // moins possible.
        self.first = placed.first;
        for i in placed.first..placed.first.saturating_add(placed.count) {
            if let Some(tab) = self.tab_rect(bar, dir, i) {
                self.paint_tab(cx, out, i, tab);
            }
        }
        if let Some(more) = self.more_rect(bar, dir) {
            let s = cx.state();
            if s.hovered && !s.disabled && self.hover == Some(Part::More) {
                out.push(Item::Rect {
                    rect: Rect::from_ltrb(
                        more.x0(),
                        more.y0(),
                        more.x1(),
                        more.y1().saturating_sub(1),
                    ),
                    color: Token::Survol,
                });
            }
            if let Some(icon) = cx.icon("more") {
                out.push(Item::Icon {
                    origin: centered(more),
                    icon,
                    size: IconSize::S16,
                    line: Some(if s.disabled {
                        Token::TexteInactif
                    } else {
                        Token::Texte
                    }),
                });
            }
        }
    }

    fn name(&self) -> Option<TextId> {
        self.tabs.get(self.active).map(|t| t.labels[0])
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.extend(self.tabs.iter().flat_map(|t| t.labels));
    }
}

/// Menu de débordement ouvert par [`Tabs::open_overflow`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabOverflow {
    menu: WidgetId,
    /// Élément du menu, rang de l'onglet qu'il nomme.
    items: Vec<(WidgetId, usize)>,
}

impl TabOverflow {
    /// Racine du menu (sa couche).
    #[must_use]
    pub const fn menu(&self) -> WidgetId {
        self.menu
    }

    /// Rang de l'onglet que nomme l'élément `item` du menu.
    #[must_use]
    pub fn tab(&self, item: WidgetId) -> Option<usize> {
        self.items.iter().find(|(i, _)| *i == item).map(|(_, t)| *t)
    }
}
