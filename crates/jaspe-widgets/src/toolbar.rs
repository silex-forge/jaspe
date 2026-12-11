//! Barre d'outils (`.outils` de `design/mockups/fichiers.html`) : 44 px de
//! haut, fond `surface`, filet `bordure` de 1 px en bas, marges de 8 px,
//! écart de 4 px, membres centrés en hauteur. Ses membres (boutons
//! d'outil, boutons, segments, champs) sont un seul arrêt de tabulation,
//! parcouru aux flèches gauche et droite, Début et Fin (focus itinérant
//! de [`jaspe_ui::Roving`], en miroir en droite-à-gauche).
//!
//! Les membres sont des widgets ordinaires : [`Toolbar::add_tool`] ajoute
//! un bouton à icône seule sans fond au repos (`survol` au survol, contour
//! `texte_doux` à l'appui), [`Separator`] un filet entre deux groupes,
//! [`Toolbar::add_space`] une place extensible qui pousse la suite au
//! bout.
//!
//! Trop étroite, la barre retire ses derniers boutons d'outil (délestage
//! de [`jaspe_ui::Shed`]) et montre à leur place le bouton de
//! [`Toolbar::add_overflow`] ; [`Toolbar::open_overflow`] ouvre alors le
//! menu des outils retirés, dans leur ordre, chacun avec son icône, son nom
//! et son état ([`Overflow::tool`] retrouve l'outil d'un élément choisi).

use alloc::vec::Vec;

use jaspe_geom::{Fixed, Rect};
use jaspe_text::Work;
use jaspe_theme::{Token, height};
use jaspe_ui::{
    Align, Axis, Content, Dim, DisplayList, Edges, Item, Kind, PaintCx, Placement, Role, Roving,
    Shed, Space, Style, TextId, Ui, UiError, Widget, WidgetId,
};

use crate::{Button, ButtonKind, ButtonShape, Menu};

/// Hauteur du séparateur (px).
const SEPARATOR: i32 = 20;
/// Marge du séparateur de chaque côté (px), `espace.xs`.
const SEPARATOR_MARGIN: i32 = 4;

fn px(v: u32) -> Fixed {
    Fixed::from_int(i32::try_from(v).unwrap_or(i32::MAX))
}

/// Barre d'outils : conteneur horizontal à focus itinérant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Toolbar;

impl Toolbar {
    /// Ajoute une barre pleine largeur à la fin de `parent`.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add(ui: &mut Ui<'_, '_>, parent: WidgetId) -> Result<WidgetId, UiError> {
        let style = Style {
            width: Dim::Fill(1),
            height: Dim::Px(px(height::BARRE_OUTILS)),
            padding: Edges {
                start: Space::S,
                end: Space::S,
                ..Edges::default()
            },
            gap: Space::Xs,
            align: Align::Center,
            ..Style::new(Kind::Stack(Axis::Horizontal))
        };
        ui.add(parent, style, Self)
    }

    /// Ajoute un bouton d'outil : icône `icon` de l'atlas seule, 32 px,
    /// sans fond au repos ; `label` le nomme (arbre sémantique, infobulle,
    /// menu de débordement). Il est retiré de la barre quand elle manque de
    /// place ([`Shed::Drop`]), du dernier vers le premier.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add_tool(
        ui: &mut Ui<'_, '_>,
        bar: WidgetId,
        icon: &'static str,
        label: &str,
    ) -> Result<WidgetId, UiError> {
        Self::add_shed(ui, bar, icon, label, Shed::Drop)
    }

    /// Ajoute le bouton de débordement (icône « more ») : montré seulement
    /// quand au moins un outil est retiré faute de place ; son activation
    /// appelle [`Toolbar::open_overflow`]. À ajouter en dernier.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add_overflow(
        ui: &mut Ui<'_, '_>,
        bar: WidgetId,
        label: &str,
    ) -> Result<WidgetId, UiError> {
        Self::add_shed(ui, bar, "more", label, Shed::Marker)
    }

    fn add_shed(
        ui: &mut Ui<'_, '_>,
        bar: WidgetId,
        icon: &'static str,
        label: &str,
        shed: Shed,
    ) -> Result<WidgetId, UiError> {
        let id = Button::build(
            ui,
            bar,
            label,
            ButtonKind::Flat,
            ButtonShape::Icon,
            Some(icon),
        )?;
        let style = Style {
            shed,
            ..ui.style(id)?
        };
        if let Err(e) = ui.set_style(id, style) {
            let _ = ui.remove(id);
            return Err(e);
        }
        Ok(id)
    }

    /// Ouvre, sous le bouton de débordement de `bar`, le menu de ses outils
    /// retirés faute de place (au dernier placement), dans leur ordre :
    /// icône, nom, état inactif ; le focus va au premier actif (avec
    /// l'anneau si `keyboard`). L'élément choisi signale `Activated` ;
    /// [`Overflow::tool`] donne l'outil à déclencher.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`] si `bar` n'a pas de bouton de débordement
    /// montré ; celles de [`Menu::open`] et [`Menu::add_item`].
    pub fn open_overflow(
        ui: &mut Ui<'_, '_>,
        bar: WidgetId,
        keyboard: bool,
        work: &mut Work,
    ) -> Result<Overflow, UiError> {
        let marker = ui
            .children(bar)
            .find(|&c| {
                ui.hidden(c) == Some(false) && ui.style(c).is_ok_and(|s| s.shed == Shed::Marker)
            })
            .ok_or(UiError::UnknownWidget)?;
        let shed: Vec<WidgetId> = ui
            .children(bar)
            .filter(|&c| ui.shed(c) == Some(true))
            .collect();
        let menu = Menu::open(ui, marker, Placement::Below)?;
        let mut items = Vec::with_capacity(shed.len());
        let dir = ui.direction();
        let mut label = Vec::new();
        for tool in shed {
            let Some(b) = ui.get::<Button>(tool) else {
                continue;
            };
            let icon = b.icon_for(dir);
            label.clear();
            label.extend_from_slice(ui.texts().get(b.label()).unwrap_or_default());
            let text = core::str::from_utf8(&label).unwrap_or_default();
            let item = Menu::add_item(ui, menu, icon, text, None)?;
            if ui.state(tool).is_some_and(|s| s.disabled) {
                ui.set_disabled(item, true)?;
            }
            items.push((item, tool));
        }
        Menu::focus_first(ui, menu, keyboard, work)?;
        Ok(Overflow { menu, items })
    }

    /// [`Toolbar::add_tool`] d'une flèche de sens : `icon` de gauche à
    /// droite, `icon_rtl` de droite à gauche (« Précédent » pointe vers le
    /// début de la lecture).
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add_directional_tool(
        ui: &mut Ui<'_, '_>,
        bar: WidgetId,
        icon: &'static str,
        icon_rtl: &'static str,
        label: &str,
    ) -> Result<WidgetId, UiError> {
        let id = Self::add_tool(ui, bar, icon, label)?;
        ui.update::<Button, _>(id, |b, _| {
            b.set_icon_rtl(Some(icon_rtl));
            (jaspe_ui::Reply::REPAINT, ())
        })?;
        Ok(id)
    }

    /// Ajoute une place extensible : les membres qui la suivent vont au
    /// bout de la barre.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add_space(ui: &mut Ui<'_, '_>, bar: WidgetId) -> Result<WidgetId, UiError> {
        let style = Style {
            width: Dim::Fill(1),
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: Fixed::ZERO,
                height: Fixed::ZERO,
            }))
        };
        ui.add(bar, style, jaspe_ui::Group::default())
    }
}

impl Widget for Toolbar {
    fn role(&self) -> Role {
        Role::ToolBar
    }

    fn roving(&self) -> Option<Roving> {
        Some(Roving {
            axis: Axis::Horizontal,
            wrap: false,
        })
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        out.push(Item::Rect {
            rect: r,
            color: Token::Surface,
        });
        out.push(Item::Rect {
            rect: Rect::from_ltrb(r.x0(), r.y1().saturating_sub(1), r.x1(), r.y1()),
            color: Token::Bordure,
        });
    }

    fn texts(&self, _out: &mut Vec<TextId>) {}
}

/// Menu de débordement ouvert par [`Toolbar::open_overflow`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overflow {
    menu: WidgetId,
    /// Élément du menu, outil qu'il remplace.
    items: Vec<(WidgetId, WidgetId)>,
}

impl Overflow {
    /// Racine du menu (sa couche).
    #[must_use]
    pub const fn menu(&self) -> WidgetId {
        self.menu
    }

    /// Outil remplacé par l'élément `item` du menu.
    #[must_use]
    pub fn tool(&self, item: WidgetId) -> Option<WidgetId> {
        self.items.iter().find(|(i, _)| *i == item).map(|(_, t)| *t)
    }
}

/// Séparateur vertical d'une barre : 1 × 20 px `bordure`, 4 px de marge
/// de chaque côté (`.sep-v`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Separator;

impl Separator {
    /// Ajoute un séparateur à la fin de `parent`.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add(ui: &mut Ui<'_, '_>, parent: WidgetId) -> Result<WidgetId, UiError> {
        // Le filet et ses deux marges : la boîte fait 9 px de large.
        let side = Fixed::from_int(SEPARATOR_MARGIN.saturating_mul(2).saturating_add(1));
        let tall = Fixed::from_int(SEPARATOR);
        let style = Style {
            width: Dim::Px(side),
            height: Dim::Px(tall),
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: side,
                height: tall,
            }))
        };
        ui.add(parent, style, Self)
    }
}

impl Widget for Separator {
    fn role(&self) -> Role {
        Role::Separator
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let x = r.x0().saturating_add(SEPARATOR_MARGIN);
        out.push(Item::Rect {
            rect: Rect::from_ltrb(x, r.y0(), x.saturating_add(1), r.y1()),
            color: Token::Bordure,
        });
    }
}
