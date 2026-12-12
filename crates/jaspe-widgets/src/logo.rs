//! Bouton-logo du panneau (charte 6.2) : le logo de Jaspe, tel que
//! `design/logo/jaspe.svg` le dessine, sur un puits ; un clic, Espace ou
//! Entrée demande d'ouvrir le lanceur (ou de le fermer s'il est ouvert).
//!
//! Le bouton ne redessine jamais le logo : il pose un [`Item::Icon`] de
//! 32 px à l'identifiant que donne l'appelant, rendu par l'atlas ou par le
//! crochet d'icônes pré-rendues ([`Ui::set_icon_draw`]). Il ne connaît pas
//! le lanceur : il émet [`ActionKind::Activated`], le compositeur fait le
//! reste (la touche Silex, [`jaspe_ui::GlobalKeys`], demande la même
//! chose) et lui dit en retour si le lanceur est ouvert
//! ([`LogoButton::set_open`]).

use alloc::vec::Vec;

use jaspe_geom::{Fixed, Point, Rect};
use jaspe_icons::{IconId, IconSize};
use jaspe_theme::{Token, font};
use jaspe_ui::{
    ActionKind, Content, Dim, Dir, DisplayList, Event, EventCx, Item, Key, Kind, PaintCx, Reply,
    Role, Style, TextId, TextStyle, Ui, UiError, Widget, WidgetId,
};

use crate::look;

/// Côté du bouton (px) : le puits de la pierre.
pub const LOGO_BUTTON: i32 = 40;
/// Côté du logo (px).
const LOGO: i32 = 32;
/// Marque « ouvert » : largeur et hauteur (px).
const MARK: (i32, i32) = (3, 24);
/// Pan du puits (px).
const PAN: u8 = 4;

/// Bouton-logo du panneau.
#[derive(Debug)]
pub struct LogoButton {
    label: TextId,
    icon: IconId,
    open: bool,
}

impl LogoButton {
    /// Ajoute à la fin de `parent` un bouton qui montre le logo `icon`
    /// (`IconId::of("jaspe")`) ; `label` le nomme (« Applications ») sans
    /// être dessiné.
    ///
    /// # Errors
    /// Celles de [`Ui::add`] et de [`Ui::add_text`].
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        icon: IconId,
        label: &str,
    ) -> Result<WidgetId, UiError> {
        let label = ui.add_text(
            crate::launcher::kept(label).as_slice(),
            TextStyle::label(font::CORPS),
            1,
        )?;
        let side = Fixed::from_int(LOGO_BUTTON);
        let style = Style {
            width: Dim::Px(side),
            height: Dim::Px(side),
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: side,
                height: side,
            }))
        };
        ui.add(
            parent,
            style,
            Self {
                label,
                icon,
                open: false,
            },
        )
    }

    /// Le lanceur est ouvert ?
    #[must_use]
    pub const fn open(&self) -> bool {
        self.open
    }

    /// Dit au bouton si le lanceur est ouvert (il le montre et le dit à
    /// l'arbre sémantique) ; l'appelant redessine ([`Ui::update`]).
    pub const fn set_open(&mut self, open: bool) {
        self.open = open;
    }
}

impl Widget for LogoButton {
    fn role(&self) -> Role {
        Role::Button
    }

    fn focusable(&self) -> bool {
        true
    }

    fn checked(&self) -> Option<bool> {
        Some(self.open)
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        match *event {
            Event::PointerUp { inside: true, .. } => {
                cx.emit(ActionKind::Activated);
                Reply::HANDLED
            }
            Event::Key(Key::Space | Key::Enter, m) if look::plain(m) => {
                cx.emit(ActionKind::Activated);
                Reply::HANDLED
            }
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let s = cx.state();
        // Une pierre repose toujours sur un puits `champ` (charte 5.7) ;
        // l'état se lit au contour, jamais à un fond qui lui ôterait son
        // contraste.
        out.push(Item::Pan {
            rect: r,
            pan: PAN,
            color: Token::Champ,
        });
        let ring = if s.disabled {
            None
        } else if s.pressed {
            Some((1, Token::TexteDoux))
        } else if s.hovered {
            Some((1, Token::BordureForte))
        } else {
            None
        };
        if let Some((width, color)) = ring {
            out.push(Item::PanRing {
                rect: r,
                pan: PAN,
                width,
                color,
            });
        }
        // Lanceur ouvert : la marque des applications au premier plan
        // (charte 6.2), 3 × 24 px en `encre`, côté début.
        if self.open {
            let h = i32::try_from(r.height()).unwrap_or(0);
            let y = r.y0().saturating_add(h.saturating_sub(MARK.1) / 2);
            let x = match cx.dir() {
                Dir::Ltr => r.x0(),
                Dir::Rtl => r.x1().saturating_sub(MARK.0),
            };
            out.push(Item::Rect {
                rect: Rect::from_ltrb(x, y, x.saturating_add(MARK.0), y.saturating_add(MARK.1)),
                color: Token::Encre,
            });
        }
        if s.focus_visible {
            look::focus_ring(out, r, Token::Focus);
        }
        let side = |v: u32| i32::try_from(v).unwrap_or(0).saturating_sub(LOGO) / 2;
        out.push(Item::Icon {
            origin: Point::new(
                r.x0().saturating_add(side(r.width())),
                r.y0().saturating_add(side(r.height())),
            ),
            icon: self.icon,
            size: IconSize::S32,
            line: None,
        });
    }

    fn name(&self) -> Option<TextId> {
        Some(self.label)
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.push(self.label);
    }
}
