//! Étiquette : texte de l'interface, qui passe à la ligne à la largeur que
//! la mise en page lui donne.

use jaspe_geom::Fixed;
use jaspe_theme::{Token, font::Type};
use jaspe_ui::{
    Content, DisplayList, Kind, PaintCx, Role, Style, TextId, TextStyle, Ui, UiError, Widget,
    WidgetId,
};

/// Étiquette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label {
    text: TextId,
    color: Token,
}

impl Label {
    /// Ajoute une étiquette de texte `text`, de marche `kind` de l'échelle,
    /// en couleur `color` (`texte`, `texte_doux`…), à la fin de `parent`.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        text: &str,
        kind: Type,
        color: Token,
    ) -> Result<WidgetId, UiError> {
        let t = ui.add_text(text.as_bytes(), TextStyle::label(kind), 0)?;
        let style = Style::new(Kind::Leaf(Content::Measured(t.key())));
        ui.add(parent, style, Self { text: t, color })
            .inspect_err(|_| ui.texts_mut().remove(t))
    }

    /// Texte.
    #[must_use]
    pub const fn text(&self) -> TextId {
        self.text
    }
}

impl Widget for Label {
    fn role(&self) -> Role {
        Role::Label
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let color = if cx.state().disabled {
            Token::TexteInactif
        } else {
            self.color
        };
        let w = Fixed::from_int(i32::try_from(r.width()).unwrap_or(i32::MAX));
        cx.text(out, self.text, r.origin(), Some(w), 0, color);
    }

    fn name(&self) -> Option<TextId> {
        Some(self.text)
    }

    fn texts(&self, out: &mut alloc::vec::Vec<TextId>) {
        out.push(self.text);
    }
}
