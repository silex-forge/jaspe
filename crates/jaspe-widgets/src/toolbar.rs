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

use alloc::vec::Vec;

use jaspe_geom::{Fixed, Rect};
use jaspe_theme::{Token, height};
use jaspe_ui::{
    Align, Axis, Content, Dim, DisplayList, Edges, Item, Kind, PaintCx, Role, Roving, Space, Style,
    TextId, Ui, UiError, Widget, WidgetId,
};

use crate::{Button, ButtonKind, ButtonShape};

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
    /// sans fond au repos ; `label` le nomme (arbre sémantique, infobulle).
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add_tool(
        ui: &mut Ui<'_, '_>,
        bar: WidgetId,
        icon: &'static str,
        label: &str,
    ) -> Result<WidgetId, UiError> {
        Button::build(
            ui,
            bar,
            label,
            ButtonKind::Flat,
            ButtonShape::Icon,
            Some(icon),
        )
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
