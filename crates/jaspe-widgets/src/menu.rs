//! Menu et menu contextuel (`.menu` de `design/mockups/composants.html` et
//! `fichiers.html`) : surface flottante `eleve` à pans de 4 px, contour
//! `bordure`, strate de 2 px, 4 px de marge en haut et en bas, entre 200 et
//! 360 px de large ; éléments de 32 px (icône de 16 au début, libellé élidé,
//! raccourci jamais tronqué en `texte_doux` au bout, ou chevron d'un
//! sous-menu) ; élément courant sur `selection` avec un liseré `encre` de
//! 3 px au début ; inactif en `texte_inactif`, destructif en `danger` ;
//! séparateur d'un filet `bordure` entre 4 px de marge.
//!
//! Le menu est une couche flottante de [`jaspe_ui::Ui::open_layer`] : posé
//! contre une ancre (bouton, élément parent, point du clic secondaire),
//! gardé dans la fenêtre, fermé par Échap ou un clic dehors, le focus rendu
//! à l'ouvreur. Ses éléments sont un groupe à focus itinérant vertical qui
//! boucle (flèches haut et bas, Début, Fin) ; Entrée, Espace ou un clic
//! choisissent un élément (action `Activated`, puis toutes les couches se
//! ferment) ; un élément de sous-menu signale `Activated` sans rien fermer
//! (aussi par la flèche de fin de lecture) et l'application ouvre le
//! sous-menu par [`Menu::open_submenu`] ; la flèche de début de lecture
//! ferme un sous-menu ; Tab ferme tout.

use alloc::vec::Vec;

use jaspe_geom::{Fixed, Point, Rect};
use jaspe_icons::IconSize;
use jaspe_text::Work;
use jaspe_theme::{Token, font, height, pan, strate, text};
use jaspe_ui::{
    ActionKind, Anchor, Axis, Content, Dim, Dir, DisplayList, Edges, Event, EventCx, Item, Key,
    Kind, PaintCx, Placement, Reply, Role, Roving, Space, Style, TextId, TextStyle, Ui, UiError,
    Widget, WidgetId,
};

use crate::look;

/// Marge de chaque côté d'un élément (px).
const PAD: i32 = 12;
/// Icône (px).
const ICON: i32 = 16;
/// Écart entre icône, libellé et raccourci (px).
const GAP: i32 = 10;
/// Écart supplémentaire devant le raccourci (px).
const SHORTCUT_GAP: i32 = 24;
/// Liseré de l'élément courant (px).
const BAR: i32 = 3;
/// Largeur minimale du menu (px).
const MIN_WIDTH: i32 = 200;
/// Marge verticale du séparateur (px).
const SEPARATOR_MARGIN: i32 = 4;
/// Pas de mesure d'un raccourci (son texte est court : quelques glyphes).
const SHORTCUT_WORK: u64 = 1 << 16;

fn px(v: u32) -> Fixed {
    Fixed::from_int(i32::try_from(v).unwrap_or(i32::MAX))
}

fn narrow(v: u32) -> u8 {
    u8::try_from(v).unwrap_or(u8::MAX)
}

/// Variante d'un élément.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ItemKind {
    /// Élément ordinaire.
    #[default]
    Normal,
    /// Destructif (Supprimer…) : libellé, icône et raccourci en `danger`.
    Destructive,
}

/// Surface d'un menu, racine de sa couche.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Menu {
    /// Sous-menu (ouvert depuis un élément d'un autre menu).
    nested: bool,
}

impl Menu {
    /// Ouvre un menu vide contre `anchor` ; ses éléments s'ajoutent par
    /// [`Menu::add_item`], puis [`Menu::focus_first`] y entre.
    ///
    /// # Errors
    /// Celles de [`Ui::open_layer`].
    pub fn open(
        ui: &mut Ui<'_, '_>,
        anchor: impl Into<Anchor>,
        placement: Placement,
    ) -> Result<WidgetId, UiError> {
        Self::open_nested(ui, anchor.into(), placement, false)
    }

    fn open_nested(
        ui: &mut Ui<'_, '_>,
        anchor: Anchor,
        placement: Placement,
        nested: bool,
    ) -> Result<WidgetId, UiError> {
        let style = Style {
            min_width: Fixed::from_int(MIN_WIDTH),
            max_width: px(text::ELEMENT_MENU_MAX),
            padding: Edges {
                top: Space::Xs,
                bottom: Space::Xs,
                ..Edges::default()
            },
            ..Style::new(Kind::Stack(Axis::Vertical))
        };
        ui.open_layer(anchor, placement, style, Self { nested })
    }

    /// Menu contextuel au point `at` (clic secondaire) : sous le point et
    /// après lui dans le sens de lecture, gardé dans la fenêtre.
    ///
    /// # Errors
    /// Celles de [`Ui::open_layer`].
    pub fn context(ui: &mut Ui<'_, '_>, at: Point) -> Result<WidgetId, UiError> {
        Self::open(ui, at, Placement::Below)
    }

    /// Ouvre le sous-menu de l'élément `item` (après lui, aligné en haut),
    /// après avoir fermé les couches ouvertes au-dessus de la sienne.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`] si `item` n'est pas dans une couche ;
    /// celles de [`Ui::open_layer`].
    pub fn open_submenu(
        ui: &mut Ui<'_, '_>,
        item: WidgetId,
        work: &mut Work,
    ) -> Result<WidgetId, UiError> {
        let own = ui.layer(item).ok_or(UiError::UnknownWidget)?;
        let above = ui.layers().skip_while(|&l| l != own).nth(1);
        if let Some(l) = above {
            ui.close_layer(l, work)?;
        }
        Self::open_nested(ui, Anchor::Widget(item), Placement::After, true)
    }

    /// Ajoute un élément : icône `icon` de l'atlas (ou une place vide),
    /// libellé `label`, raccourci `shortcut` affiché au bout.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add_item(
        ui: &mut Ui<'_, '_>,
        menu: WidgetId,
        icon: Option<&'static str>,
        label: &str,
        shortcut: Option<&str>,
    ) -> Result<WidgetId, UiError> {
        MenuItem::build(ui, menu, icon, label, shortcut, false)
    }

    /// Ajoute un élément qui ouvre un sous-menu (chevron au bout).
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add_submenu(
        ui: &mut Ui<'_, '_>,
        menu: WidgetId,
        icon: Option<&'static str>,
        label: &str,
    ) -> Result<WidgetId, UiError> {
        MenuItem::build(ui, menu, icon, label, None, true)
    }

    /// Ajoute un séparateur.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add_separator(ui: &mut Ui<'_, '_>, menu: WidgetId) -> Result<WidgetId, UiError> {
        let h = Fixed::from_int(SEPARATOR_MARGIN.saturating_mul(2).saturating_add(1));
        let style = Style {
            height: Dim::Px(h),
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: Fixed::ZERO,
                height: h,
            }))
        };
        ui.add(menu, style, MenuSeparator)
    }

    /// Donne le focus au premier élément actif du menu, avec l'anneau
    /// (l'élément courant) si le menu a été ouvert au clavier.
    ///
    /// # Errors
    /// Celles de [`Ui::set_focus`].
    pub fn focus_first(
        ui: &mut Ui<'_, '_>,
        menu: WidgetId,
        keyboard: bool,
        work: &mut Work,
    ) -> Result<Option<WidgetId>, UiError> {
        let first = ui
            .children(menu)
            .find(|&c| ui.get::<MenuItem>(c).is_some() && ui.state(c).is_some_and(|s| !s.disabled));
        if let Some(c) = first {
            ui.set_focus(Some(c), keyboard, work)?;
        }
        Ok(first)
    }
}

impl Widget for Menu {
    fn role(&self) -> Role {
        Role::Menu
    }

    fn roving(&self) -> Option<Roving> {
        Some(Roving {
            axis: Axis::Vertical,
            wrap: true,
        })
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let p = narrow(pan::SURFACE_FLOTTANTE);
        out.push(Item::Strate {
            rect: r,
            pan: p,
            offset: narrow(strate::SURFACE_FLOTTANTE),
        });
        out.push(Item::Pan {
            rect: r,
            pan: p,
            color: Token::Eleve,
        });
        out.push(Item::PanRing {
            rect: r,
            pan: p,
            width: look::BORDER,
            color: Token::Bordure,
        });
    }
}

/// Élément de menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuItem {
    label: TextId,
    shortcut: Option<TextId>,
    icon: Option<&'static str>,
    kind: ItemKind,
    submenu: bool,
    nested: bool,
}

impl MenuItem {
    fn build(
        ui: &mut Ui<'_, '_>,
        menu: WidgetId,
        icon: Option<&'static str>,
        label: &str,
        shortcut: Option<&str>,
        submenu: bool,
    ) -> Result<WidgetId, UiError> {
        let nested = ui.get::<Menu>(menu).ok_or(UiError::UnknownWidget)?.nested;
        let style = TextStyle::label(font::CORPS);
        let t = ui.add_text(label.as_bytes(), style, 1)?;
        let sc = match shortcut {
            Some(s) => match ui.add_text(s.as_bytes(), style, 1) {
                Ok(id) => Some(id),
                Err(e) => {
                    ui.texts_mut().remove(t);
                    return Err(e);
                }
            },
            None => None,
        };
        let mut work = Work::new(SHORTCUT_WORK);
        let sc_w = sc
            .and_then(|s| ui.texts_mut().measure_natural(s, &mut work))
            .map_or(0, |(w, _)| w.ceil());
        let trail = Self::trail(sc.is_some(), sc_w, submenu);
        let lead = PAD.saturating_add(ICON).saturating_add(GAP);
        ui.texts_mut()
            .set_extra(t, Fixed::from_int(lead.saturating_add(trail)), Fixed::ZERO);
        let item = Self {
            label: t,
            shortcut: sc,
            icon,
            kind: ItemKind::Normal,
            submenu,
            nested,
        };
        let style = Style {
            height: Dim::Px(px(height::ELEMENT_MENU)),
            ..Style::new(Kind::Leaf(Content::Measured(t.key())))
        };
        ui.add(menu, style, item).inspect_err(|_| {
            ui.texts_mut().remove(t);
            if let Some(s) = sc {
                ui.texts_mut().remove(s);
            }
        })
    }

    /// Place réservée au bout : marge, raccourci ou chevron.
    fn trail(shortcut: bool, shortcut_width: i32, submenu: bool) -> i32 {
        let end = if shortcut {
            GAP.saturating_add(SHORTCUT_GAP)
                .saturating_add(shortcut_width)
        } else if submenu {
            GAP.saturating_add(ICON)
        } else {
            0
        };
        PAD.saturating_add(end)
    }

    /// Variante ; l'appelant redessine.
    pub const fn set_kind(&mut self, kind: ItemKind) {
        self.kind = kind;
    }

    /// Variante.
    #[must_use]
    pub const fn kind(&self) -> ItemKind {
        self.kind
    }

    /// Ouvre-t-il un sous-menu ?
    #[must_use]
    pub const fn has_submenu(&self) -> bool {
        self.submenu
    }

    /// Libellé.
    #[must_use]
    pub const fn label(&self) -> TextId {
        self.label
    }

    /// Choisi : un élément de sous-menu le signale sans rien fermer.
    fn choose(&self, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        cx.emit(ActionKind::Activated);
        if !self.submenu {
            cx.close_all_layers();
        }
        Reply::HANDLED
    }
}

impl Widget for MenuItem {
    fn role(&self) -> Role {
        Role::MenuItem
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        // Flèches du sens de lecture : vers la fin ouvre, vers le début
        // ferme un sous-menu.
        let (forward, backward) = match cx.dir() {
            Dir::Ltr => (Key::Right, Key::Left),
            Dir::Rtl => (Key::Left, Key::Right),
        };
        match *event {
            // Le focus suit le pointeur : un seul élément courant.
            Event::PointerMove { .. } => {
                cx.request_focus();
                Reply::IGNORED
            }
            Event::PointerUp { inside: true, .. } => self.choose(cx),
            Event::Key(Key::Enter | Key::Space, m) if look::plain(m) => self.choose(cx),
            Event::Key(k, m) if k == forward && self.submenu && look::plain(m) && !m.shift => {
                self.choose(cx)
            }
            Event::Key(k, m) if k == backward && self.nested && look::plain(m) && !m.shift => {
                cx.close_layer();
                Reply::HANDLED
            }
            Event::Key(Key::Tab, m) if !m.ctrl && !m.alt => {
                cx.close_all_layers();
                Reply::HANDLED
            }
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let s = cx.state();
        // Courant : l'élément focalisé, s'il l'a été au clavier ou s'il est
        // sous le pointeur (le focus suit le pointeur) ; un seul à la fois,
        // et aucun dans un menu ouvert à la souris avant le survol.
        let current = !s.disabled && s.focused && (s.focus_visible || s.hovered || s.pressed);
        let rtl = cx.dir() == Dir::Rtl;
        if current {
            out.push(Item::Rect {
                rect: r,
                color: Token::Selection,
            });
            let bar = if rtl {
                Rect::from_ltrb(r.x1().saturating_sub(BAR), r.y0(), r.x1(), r.y1())
            } else {
                Rect::from_ltrb(r.x0(), r.y0(), r.x0().saturating_add(BAR), r.y1())
            };
            out.push(Item::Rect {
                rect: bar,
                color: Token::Encre,
            });
        }
        let (ink, soft) = match (s.disabled, self.kind) {
            (true, _) => (Token::TexteInactif, Token::TexteInactif),
            (false, ItemKind::Destructive) => (Token::Danger, Token::Danger),
            (false, ItemKind::Normal) => (Token::Texte, Token::TexteDoux),
        };
        let h = i32::try_from(r.height()).unwrap_or(0);
        let icon_y = r.y0().saturating_add(h.saturating_sub(ICON) / 2);
        // Bord de début et de fin dans le sens de lecture.
        let at_start = |d: i32, w: i32| {
            if rtl {
                r.x1().saturating_sub(d).saturating_sub(w)
            } else {
                r.x0().saturating_add(d)
            }
        };
        let at_end = |d: i32, w: i32| {
            if rtl {
                r.x0().saturating_add(d)
            } else {
                r.x1().saturating_sub(d).saturating_sub(w)
            }
        };
        let icon = |cx: &PaintCx<'_, '_, '_>, out: &mut DisplayList, name: &str, x: i32, t| {
            if let Some(icon) = cx.icon(name) {
                out.push(Item::Icon {
                    origin: Point::new(x, icon_y),
                    icon,
                    size: IconSize::S16,
                    line: Some(t),
                });
            }
        };
        if let Some(name) = self.icon {
            icon(cx, out, name, at_start(PAD, ICON), ink);
        }
        let sc_w = self
            .shortcut
            .and_then(|t| cx.texts().natural(t))
            .map_or(0, |(w, _)| w.ceil());
        if let Some(t) = self.shortcut {
            let x = at_end(PAD, sc_w);
            let sr = Rect::from_ltrb(x, r.y0(), x.saturating_add(sc_w), r.y1());
            look::line_text(cx, out, t, sr, false, soft);
        } else if self.submenu {
            let chevron = if rtl { "left" } else { "right" };
            icon(cx, out, chevron, at_end(PAD, ICON), soft);
        }
        let lead = PAD.saturating_add(ICON).saturating_add(GAP);
        let trail = Self::trail(self.shortcut.is_some(), sc_w, self.submenu);
        let w = i32::try_from(r.width())
            .unwrap_or(0)
            .saturating_sub(lead)
            .saturating_sub(trail)
            .max(0);
        let x = at_start(lead, w);
        let lr = Rect::from_ltrb(x, r.y0(), x.saturating_add(w), r.y1());
        look::line_text(cx, out, self.label, lr, false, ink);
    }

    fn name(&self) -> Option<TextId> {
        Some(self.label)
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.push(self.label);
        if let Some(s) = self.shortcut {
            out.push(s);
        }
    }
}

/// Séparateur de menu : filet `bordure` de 1 px, 4 px de marge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuSeparator;

impl Widget for MenuSeparator {
    fn role(&self) -> Role {
        Role::Separator
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let y = r.y0().saturating_add(SEPARATOR_MARGIN);
        out.push(Item::Rect {
            rect: Rect::from_ltrb(r.x0(), y, r.x1(), y.saturating_add(1)),
            color: Token::Bordure,
        });
    }
}
