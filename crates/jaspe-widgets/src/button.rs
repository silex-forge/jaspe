//! Bouton (charte 6.4) : 32 px de haut (24 en compact), pans de 2,
//! contour 1 px, texte `corps` centré, icône facultative de 16 au début ;
//! largeur du contenu entre 64 et 320 px, élidé au-delà. Icône seule :
//! carré de 32 (24 en compact). Large (choix d'une demande) : pleine
//! largeur, 40 px au moins, texte au début qui passe à la ligne.

use alloc::vec::Vec;

use jaspe_geom::{Fixed, Point, Rect};
use jaspe_icons::IconSize;
use jaspe_theme::{Token, font, height, space, text};
use jaspe_ui::{
    ActionKind, Content, Dim, Dir, DisplayList, Edges, Event, EventCx, Item, Key, Kind, PaintCx,
    Reply, Role, Space, Style, TextId, TextStyle, Ui, UiError, Widget, WidgetId,
};

use crate::look;

/// Variante de couleur (charte 6.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ButtonKind {
    /// Bouton ordinaire.
    #[default]
    Normal,
    /// Principal : un seul par vue, fond `accent`, texte en 600.
    Primary,
    /// Danger : seulement dans le dialogue de confirmation.
    Danger,
    /// Destructif hors confirmation : contour et texte `danger`.
    Destructive,
    /// Barre d'outils : sans fond ni contour au repos, `survol` au survol.
    Flat,
}

/// Forme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ButtonShape {
    /// 32 px de haut.
    #[default]
    Normal,
    /// 24 px de haut, texte `legende`.
    Compact,
    /// Carré de 32 px, icône seule (le libellé reste le nom accessible).
    Icon,
    /// Carré de 24 px, icône seule.
    CompactIcon,
    /// Pleine largeur, 40 px au moins, texte au début qui passe à la ligne.
    Large,
}

/// Côté de l'icône (px).
const ICON: i32 = 16;
/// Écart entre l'icône et le texte (px), `espace.s`.
const ICON_GAP: i32 = 8;
/// Marges d'un bouton large (maquette : 10 px en haut et en bas, 16 sur
/// les côtés).
const LARGE_PAD: (i32, i32) = (16, 10);
/// Hauteur minimale d'un bouton large (px).
const LARGE_MIN: i32 = 40;

/// Bouton.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    label: TextId,
    kind: ButtonKind,
    shape: ButtonShape,
    icon: Option<&'static str>,
    /// Icône en droite-à-gauche (flèche de sens, par exemple).
    icon_rtl: Option<&'static str>,
}

fn px(v: u32) -> Fixed {
    Fixed::from_int(i32::try_from(v).unwrap_or(i32::MAX))
}

impl Button {
    /// Ajoute un bouton de libellé `label` à la fin de `parent`.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        label: &str,
        kind: ButtonKind,
        compact: bool,
    ) -> Result<WidgetId, UiError> {
        let shape = if compact {
            ButtonShape::Compact
        } else {
            ButtonShape::Normal
        };
        Self::build(ui, parent, label, kind, shape, None)
    }

    /// Ajoute un bouton de forme `shape`, avec l'icône `icon` de l'atlas au
    /// début (au trait, couleur du texte) ; pour les formes à icône seule,
    /// `label` n'est pas dessiné mais nomme le bouton (arbre sémantique).
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn build(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        label: &str,
        kind: ButtonKind,
        shape: ButtonShape,
        icon: Option<&'static str>,
    ) -> Result<WidgetId, UiError> {
        let strong = matches!(kind, ButtonKind::Primary | ButtonKind::Danger);
        let ty = match (shape, strong) {
            (ButtonShape::Compact | ButtonShape::CompactIcon, _) => font::LEGENDE,
            (_, true) => font::CORPS_FORT,
            (_, false) => font::CORPS,
        };
        let lines = if shape == ButtonShape::Large { 0 } else { 1 };
        let t = ui.add_text(label.as_bytes(), TextStyle::label(ty), lines)?;
        let style = match shape {
            ButtonShape::Normal | ButtonShape::Compact => {
                let compact = shape == ButtonShape::Compact;
                if icon.is_some() {
                    let lead = Fixed::from_int(ICON.saturating_add(ICON_GAP));
                    ui.texts_mut().set_extra(t, lead, Fixed::ZERO);
                }
                let side = if compact { Space::S } else { Space::M };
                Style {
                    height: Dim::Px(px(if compact {
                        height::CONTROLE_COMPACT
                    } else {
                        height::CONTROLE
                    })),
                    min_width: px(if compact {
                        height::CIBLE_MIN
                    } else {
                        text::BOUTON_MIN
                    }),
                    max_width: px(text::BOUTON_MAX),
                    padding: Edges {
                        start: side,
                        end: side,
                        ..Edges::default()
                    },
                    ..Style::new(Kind::Leaf(Content::Measured(t.key())))
                }
            }
            ButtonShape::Icon | ButtonShape::CompactIcon => {
                let side = px(if shape == ButtonShape::Icon {
                    height::CONTROLE
                } else {
                    height::CONTROLE_COMPACT
                });
                Style {
                    width: Dim::Px(side),
                    height: Dim::Px(side),
                    ..Style::new(Kind::Leaf(Content::Fixed {
                        width: side,
                        height: side,
                    }))
                }
            }
            ButtonShape::Large => {
                let (x, y) = LARGE_PAD;
                ui.texts_mut().set_extra(
                    t,
                    Fixed::from_int(x.saturating_mul(2)),
                    Fixed::from_int(y.saturating_mul(2)),
                );
                Style {
                    width: Dim::Fill(1),
                    min_height: Fixed::from_int(LARGE_MIN),
                    ..Style::new(Kind::Leaf(Content::Measured(t.key())))
                }
            }
        };
        let b = Self {
            label: t,
            kind,
            shape,
            icon,
            icon_rtl: None,
        };
        ui.add(parent, style, b)
            .inspect_err(|_| ui.texts_mut().remove(t))
    }

    /// Libellé.
    #[must_use]
    pub const fn label(&self) -> TextId {
        self.label
    }

    /// Variante.
    #[must_use]
    pub const fn kind(&self) -> ButtonKind {
        self.kind
    }

    /// Icône dessinée en droite-à-gauche à la place de la première (une
    /// flèche « Précédent » pointe alors vers la droite) ; l'appelant
    /// redessine.
    pub const fn set_icon_rtl(&mut self, name: Option<&'static str>) {
        self.icon_rtl = name;
    }

    /// Icône dans le sens `dir`.
    #[must_use]
    pub fn icon_for(&self, dir: Dir) -> Option<&'static str> {
        match (dir, self.icon_rtl) {
            (Dir::Rtl, Some(name)) => Some(name),
            _ => self.icon,
        }
    }

    /// Couleurs (fond, contour, texte, anneau de focus) selon l'état.
    fn colors(&self, cx: &PaintCx<'_, '_, '_>) -> (Token, Token, Token, Token) {
        let s = cx.state();
        if s.disabled {
            return (
                Token::Champ,
                Token::Bordure,
                Token::TexteInactif,
                Token::Focus,
            );
        }
        let hot = s.hovered || s.pressed;
        match self.kind {
            ButtonKind::Normal => (
                if hot { Token::Survol } else { Token::Champ },
                if s.pressed {
                    Token::TexteDoux
                } else {
                    Token::BordureForte
                },
                Token::Texte,
                Token::Focus,
            ),
            ButtonKind::Primary => (
                if hot {
                    Token::AccentSurvol
                } else {
                    Token::Accent
                },
                Token::AccentBord,
                Token::SurAccent,
                Token::SurAccent,
            ),
            ButtonKind::Danger => (
                Token::Danger,
                if hot { Token::Texte } else { Token::Danger },
                Token::SurDanger,
                Token::SurDanger,
            ),
            ButtonKind::Flat => (Token::Survol, Token::Survol, Token::Texte, Token::Focus),
            ButtonKind::Destructive => (
                if hot { Token::Survol } else { Token::Champ },
                Token::Danger,
                Token::Danger,
                Token::Focus,
            ),
        }
    }

    fn icon_item(
        cx: &PaintCx<'_, '_, '_>,
        out: &mut DisplayList,
        name: &str,
        at: Point,
        ink: Token,
    ) {
        if let Some(icon) = cx.icon(name) {
            out.push(Item::Icon {
                origin: at,
                icon,
                size: IconSize::S16,
                line: Some(ink),
            });
        }
    }
}

impl Widget for Button {
    fn role(&self) -> Role {
        Role::Button
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        match *event {
            Event::PointerUp { inside: true, .. } => {
                cx.emit(ActionKind::Activated);
                Reply::HANDLED
            }
            Event::Key(Key::Space | Key::Enter, m) if crate::look::plain(m) => {
                cx.emit(ActionKind::Activated);
                Reply::HANDLED
            }
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let (fill, border, ink, ring) = self.colors(cx);
        let s = cx.state();
        if self.kind != ButtonKind::Flat {
            look::control(out, r, fill, border, look::BORDER);
        } else if (s.hovered || s.pressed) && !s.disabled {
            out.push(Item::Pan {
                rect: r,
                pan: look::CONTROL_PAN,
                color: fill,
            });
            // Appui d'un bouton d'outil : contour `texte_doux`, comme le
            // bouton ordinaire appuyé (la maquette n'en dit rien).
            if s.pressed {
                out.push(Item::PanRing {
                    rect: r,
                    pan: look::CONTROL_PAN,
                    width: look::BORDER,
                    color: Token::TexteDoux,
                });
            }
        }
        if cx.state().focus_visible {
            look::focus_ring(out, r, ring);
        }
        let h = i32::try_from(r.height()).unwrap_or(0);
        let w = i32::try_from(r.width()).unwrap_or(0);
        let icon_y = r.y0().saturating_add(h.saturating_sub(ICON) / 2);
        match self.shape {
            ButtonShape::Icon | ButtonShape::CompactIcon => {
                if let Some(name) = self.icon_for(cx.dir()) {
                    let x = r.x0().saturating_add(w.saturating_sub(ICON) / 2);
                    Self::icon_item(cx, out, name, Point::new(x, icon_y), ink);
                }
            }
            ButtonShape::Large => {
                let (px_, py) = LARGE_PAD;
                let inner = Rect::from_ltrb(
                    r.x0().saturating_add(px_),
                    r.y0().saturating_add(py),
                    r.x1().saturating_sub(px_),
                    r.y1().saturating_sub(py),
                );
                let width = Fixed::from_int(i32::try_from(inner.width()).unwrap_or(0));
                cx.text(out, self.label, inner.origin(), Some(width), 0, ink);
            }
            ButtonShape::Normal | ButtonShape::Compact => {
                let side = i32::try_from(if self.shape == ButtonShape::Compact {
                    space::S
                } else {
                    space::M
                })
                .unwrap_or(0);
                let inner = Rect::from_ltrb(
                    r.x0().saturating_add(side),
                    r.y0(),
                    r.x1().saturating_sub(side),
                    r.y1(),
                );
                let Some(name) = self.icon_for(cx.dir()) else {
                    look::line_text(cx, out, self.label, inner, true, ink);
                    return;
                };
                // Icône et texte centrés ensemble, l'icône au début.
                let lead = ICON.saturating_add(ICON_GAP);
                let iw = i32::try_from(inner.width()).unwrap_or(0);
                let tw = cx
                    .texts()
                    .natural(self.label)
                    .map_or(0, |(w, _)| w.ceil())
                    .min(iw.saturating_sub(lead).max(0));
                let group = lead.saturating_add(tw);
                let x0 = inner
                    .x0()
                    .saturating_add(iw.saturating_sub(group).max(0) / 2);
                let (icon_x, text) = match cx.dir() {
                    Dir::Ltr => (
                        x0,
                        Rect::from_ltrb(
                            x0.saturating_add(lead),
                            r.y0(),
                            x0.saturating_add(group),
                            r.y1(),
                        ),
                    ),
                    Dir::Rtl => (
                        x0.saturating_add(tw).saturating_add(ICON_GAP),
                        Rect::from_ltrb(x0, r.y0(), x0.saturating_add(tw), r.y1()),
                    ),
                };
                Self::icon_item(cx, out, name, Point::new(icon_x, icon_y), ink);
                look::line_text(cx, out, self.label, text, true, ink);
            }
        }
    }

    fn name(&self) -> Option<TextId> {
        Some(self.label)
    }

    /// Un bouton à icône seule se nomme dans son infobulle.
    #[cfg(feature = "engine")]
    fn tip(&self) -> Option<TextId> {
        matches!(self.shape, ButtonShape::Icon | ButtonShape::CompactIcon).then_some(self.label)
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.push(self.label);
    }
}
