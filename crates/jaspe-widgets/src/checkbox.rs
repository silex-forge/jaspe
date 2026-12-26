//! Case à cocher (charte 6, `.case` des maquettes) : boîte de 16 px à pans
//! au début, libellé après 8 px, 32 px de haut au moins ; toute la rangée
//! est la cible. Cochée : boîte `encre`, coche au trait `champ`.

use alloc::vec::Vec;

use jaspe_geom::{Fixed, Point, Rect};
use jaspe_icons::IconSize;
use jaspe_theme::{Token, font, height};
use jaspe_ui::{
    ActionKind, Content, Dir, DisplayList, Edges, Event, EventCx, Item, Key, Kind, PaintCx, Reply,
    Role, Space, Style, TextId, TextStyle, Ui, UiError, Widget, WidgetId,
};

use crate::look;

/// Côté de la boîte (px).
pub const BOX: i32 = 16;
/// Écart entre la boîte et le libellé (px), `espace.s`.
pub const GAP: i32 = 8;

/// Case à cocher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckBox {
    label: TextId,
    checked: bool,
}

impl CheckBox {
    /// Ajoute une case de libellé `label` à la fin de `parent`.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        label: &str,
        checked: bool,
    ) -> Result<WidgetId, UiError> {
        let t = ui.add_text(label.as_bytes(), TextStyle::label(font::CORPS), 1)?;
        let style = Style {
            min_height: Fixed::from_int(i32::try_from(height::CONTROLE).unwrap_or(32)),
            // 24 = boîte de 16 + écart de 8 ; 4 en fin (maquette).
            padding: Edges {
                start: Space::Xl,
                end: Space::Xs,
                ..Edges::default()
            },
            ..Style::new(Kind::Leaf(Content::Measured(t.key())))
        };
        ui.add(parent, style, Self { label: t, checked })
            .inspect_err(|_| ui.texts_mut().remove(t))
    }

    /// Cochée ?
    #[must_use]
    pub const fn is_checked(&self) -> bool {
        self.checked
    }

    /// Coche ou décoche (l'appelant redessine : [`Ui::update`]).
    pub const fn set_checked(&mut self, checked: bool) {
        self.checked = checked;
    }

    fn toggle(&mut self, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        self.checked = !self.checked;
        cx.emit(ActionKind::Toggled(self.checked));
        Reply::REPAINT
    }
}

impl Widget for CheckBox {
    fn role(&self) -> Role {
        Role::CheckBox
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        match *event {
            Event::PointerUp { inside: true, .. } => self.toggle(cx),
            Event::Key(Key::Space, m) if crate::look::plain(m) => self.toggle(cx),
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let s = cx.state();
        let h = i32::try_from(r.height()).unwrap_or(0);
        let y = r.y0().saturating_add(h.saturating_sub(BOX) / 2);
        let x = match cx.dir() {
            Dir::Ltr => r.x0(),
            Dir::Rtl => r.x1().saturating_sub(BOX),
        };
        let boite = Rect::from_ltrb(x, y, x.saturating_add(BOX), y.saturating_add(BOX));
        let (fill, border) = match (self.checked, s.disabled) {
            (true, false) => (Token::Encre, Token::Encre),
            (true, true) => (Token::TexteInactif, Token::TexteInactif),
            (false, false) => (Token::Champ, look::edge(s.hovered)),
            (false, true) => (Token::Champ, Token::Bordure),
        };
        look::control(out, boite, fill, border, look::BORDER);
        if self.checked
            && let Some(icon) = cx.icon("check")
        {
            out.push(Item::Icon {
                origin: Point::new(x, y),
                icon,
                size: IconSize::S16,
                line: Some(Token::Champ),
            });
        }
        if s.focus_visible {
            out.push(Item::PanRing {
                rect: r,
                pan: 0,
                width: look::FOCUS,
                color: Token::Focus,
            });
        }
        let lead = BOX.saturating_add(GAP);
        let end = 4;
        let text = match cx.dir() {
            Dir::Ltr => Rect::from_ltrb(
                r.x0().saturating_add(lead),
                r.y0(),
                r.x1().saturating_sub(end),
                r.y1(),
            ),
            Dir::Rtl => Rect::from_ltrb(
                r.x0().saturating_add(end),
                r.y0(),
                r.x1().saturating_sub(lead),
                r.y1(),
            ),
        };
        let ink = if s.disabled {
            Token::TexteInactif
        } else {
            Token::Texte
        };
        look::line_text(cx, out, self.label, text, false, ink);
    }

    fn name(&self) -> Option<TextId> {
        Some(self.label)
    }

    fn checked(&self) -> Option<bool> {
        Some(self.checked)
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.push(self.label);
    }
}
