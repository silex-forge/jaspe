//! « Éteindre » : la demande de confirmation avant l'arrêt. Le bouton
//! d'alimentation du panneau n'éteint plus d'un clic : le compositeur ouvre
//! cette surface du système, et seul « Éteindre » demande l'arrêt au bureau
//! (une application ordinaire ne le peut pas). « Annuler » a le clavier, et
//! Échap annule.

use alloc::vec::Vec;

use jaspe_desktop::ClientRequest;
use jaspe_geom::Size;
use jaspe_theme::{Token, font};
use jaspe_ui::{
    Action, ActionKind, Axis, Group, Input, Key, Kind as Layout, Space, Style, Ui, UiError,
    WidgetId,
};
use jaspe_widgets::{Button, ButtonKind, Label};

use crate::apps::App;

/// Zone cliente demandée.
pub(crate) const SIZE: Size = Size::new(420, 160);
/// Taille minimale.
pub(crate) const MIN: Size = Size::new(340, 150);

/// La confirmation d'arrêt.
#[derive(Debug)]
pub(crate) struct PowerApp {
    cancel: WidgetId,
    confirm: WidgetId,
    asks: Vec<ClientRequest>,
}

impl PowerApp {
    /// Bâtit la fenêtre dans `ui`.
    pub(crate) fn open(ui: &mut Ui<'static, 'static>) -> Result<Self, UiError> {
        let root = ui.root();
        Label::add(
            ui,
            root,
            "Éteindre l'ordinateur ?",
            font::ENTETE,
            Token::Texte,
        )?;
        Label::add(
            ui,
            root,
            "Les applications ouvertes seront fermées. Celles qui ont du travail \
             non enregistré vous le diront d'abord.",
            font::CORPS,
            Token::TexteDoux,
        )?;
        let mut row = Style::new(Layout::Stack(Axis::Horizontal));
        row.gap = Space::S;
        let row = ui.add(root, row, Group::default())?;
        // « Annuler » d'abord : c'est lui qui a le clavier, Entrée n'éteint
        // pas par mégarde.
        let cancel = Button::add(ui, row, "Annuler", ButtonKind::Primary, false)?;
        let confirm = Button::add(ui, row, "Éteindre", ButtonKind::Danger, false)?;
        let mut work = ui.default_work();
        ui.set_focus(Some(cancel), true, &mut work)?;
        Ok(Self {
            cancel,
            confirm,
            asks: Vec::new(),
        })
    }
}

impl App for PowerApp {
    fn input(&mut self, _ui: &mut Ui<'static, 'static>, input: Input) -> bool {
        if let Input::KeyDown(Key::Escape, mods) = input
            && !(mods.ctrl || mods.alt || mods.logo)
        {
            self.asks.push(ClientRequest::Close);
            return true;
        }
        false
    }

    fn action(&mut self, _ui: &mut Ui<'static, 'static>, action: Action) {
        if action.kind != ActionKind::Activated {
            return;
        }
        if action.id == self.confirm {
            // L'arrêt d'abord (les fenêtres sont consultées, cette
            // confirmation comprise), puis la fermeture de la confirmation.
            self.asks.push(ClientRequest::PowerOff);
            self.asks.push(ClientRequest::Close);
        } else if action.id == self.cancel {
            self.asks.push(ClientRequest::Close);
        }
    }

    fn request(&mut self) -> Option<ClientRequest> {
        if self.asks.is_empty() {
            None
        } else {
            Some(self.asks.remove(0))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::sync::OnceLock;
    use std::vec;

    use jaspe_text::Font;
    use jaspe_ui::{Fonts, Mods, NoClipboard};

    fn fonts() -> Fonts<'static, 'static> {
        static FONTS: OnceLock<(Vec<Font<'static>>, Vec<Font<'static>>)> = OnceLock::new();
        let (regular, strong) = FONTS.get_or_init(|| {
            let font = Font::parse(crate::FONT).unwrap();
            (vec![font.with_weight(400)], vec![font.with_weight(600)])
        });
        Fonts { regular, strong }
    }

    fn open() -> (Ui<'static, 'static>, PowerApp) {
        let mut root = Style::new(Layout::Stack(Axis::Vertical));
        root.gap = Space::M;
        let mut ui = Ui::new(fonts(), root).unwrap();
        let app = PowerApp::open(&mut ui).unwrap();
        (ui, app)
    }

    fn drain(app: &mut PowerApp) -> Vec<ClientRequest> {
        core::iter::from_fn(|| app.request()).collect()
    }

    fn press(ui: &mut Ui<'static, 'static>, app: &mut PowerApp, key: Key) {
        let mut work = ui.default_work();
        ui.dispatch(
            Input::KeyDown(key, Mods::default()),
            &mut NoClipboard,
            &mut work,
        )
        .unwrap();
        let actions: Vec<Action> = ui.drain_actions().collect();
        for action in actions {
            app.action(ui, action);
        }
    }

    #[test]
    fn the_confirmation_cancels_by_default_and_only_its_button_powers_off() {
        // Entrée d'emblée : « Annuler ».
        let (mut ui, mut app) = open();
        press(&mut ui, &mut app, Key::Enter);
        assert_eq!(drain(&mut app), [ClientRequest::Close]);
        // Échap : annule.
        let (mut ui, mut app) = open();
        assert!(app.input(&mut ui, Input::KeyDown(Key::Escape, Mods::default())));
        assert_eq!(drain(&mut app), [ClientRequest::Close]);
        // Tab, Entrée : « Éteindre », l'arrêt d'abord, la fermeture ensuite.
        let (mut ui, mut app) = open();
        press(&mut ui, &mut app, Key::Tab);
        press(&mut ui, &mut app, Key::Enter);
        assert_eq!(
            drain(&mut app),
            [ClientRequest::PowerOff, ClientRequest::Close]
        );
    }
}
