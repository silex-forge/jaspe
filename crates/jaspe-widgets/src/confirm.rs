//! Réponses d'une question avant une action qui détruit.
//!
//! La règle est ici, pour toutes les confirmations : le clavier est donné à
//! la réponse **sûre**. La touche qui a posé la question, tenue ou pressée de
//! nouveau, y répond donc « non » ; détruire demande une autre touche (Tab)
//! ou un clic. Rien de cela ne suppose que la plateforme sache dire une
//! touche tenue.

use jaspe_ui::{Axis, Group, Kind, Space, Style, Ui, UiError, WidgetId};

use crate::{Button, ButtonKind};

/// Les deux réponses, sur une rangée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Confirm {
    /// La rangée, à retirer avec la question.
    pub row: WidgetId,
    /// Ne rien détruire : a le clavier.
    pub safe: WidgetId,
    /// Détruire.
    pub danger: WidgetId,
}

impl Confirm {
    /// Ajoute les réponses à la fin de `parent` et donne le clavier à la
    /// sûre. `main` : la question est toute la vue, la réponse sûre en est
    /// le bouton principal.
    ///
    /// # Errors
    /// Celles de [`Ui::add`] et de [`Ui::set_focus`] ; rien ne reste alors.
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        safe: &str,
        danger: &str,
        main: bool,
    ) -> Result<Self, UiError> {
        let mut style = Style::new(Kind::Stack(Axis::Horizontal));
        style.gap = Space::S;
        let row = ui.add(parent, style, Group::default())?;
        Self::fill(ui, row, safe, danger, main).inspect_err(|_| {
            let _ = ui.remove(row);
        })
    }

    fn fill(
        ui: &mut Ui<'_, '_>,
        row: WidgetId,
        safe: &str,
        danger: &str,
        main: bool,
    ) -> Result<Self, UiError> {
        let kind = if main {
            ButtonKind::Primary
        } else {
            ButtonKind::Normal
        };
        let safe = Button::add(ui, row, safe, kind, false)?;
        let danger = Button::add(ui, row, danger, ButtonKind::Danger, false)?;
        let mut work = ui.default_work();
        ui.set_focus(Some(safe), true, &mut work)?;
        Ok(Self { row, safe, danger })
    }
}
