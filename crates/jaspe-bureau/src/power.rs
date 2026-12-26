//! « Éteindre » : la demande de confirmation avant l'arrêt. Le bouton
//! d'alimentation du panneau n'éteint plus d'un clic : le compositeur ouvre
//! cette surface du système, et seul « Éteindre » demande l'arrêt au bureau
//! (une application ordinaire ne le peut pas). « Annuler » a le clavier, et
//! Échap annule.
//!
//! Une clé de secours neuve n'existe qu'en mémoire tant qu'elle n'est pas
//! notée : la question dit alors ce que l'arrêt perd, bureau verrouillé
//! compris, sans jamais montrer la clé.

use alloc::vec::Vec;

use jaspe_desktop::ClientRequest;
use jaspe_desktop::Exposure;
use jaspe_geom::Size;
use jaspe_theme::{Token, font};
use jaspe_ui::{
    Action, ActionKind, Axis, Group, Input, Key, Kind as Layout, Space, Style, Ui, UiError,
    WidgetId,
};
use jaspe_widgets::{Button, ButtonKind, Label};

use crate::apps::App;
use crate::guide::{Level, Levels};
use crate::keys::Outcome;
use crate::unlock::Wake;

const WIDTH: u32 = 420;
/// Largeur minimale.
const MIN_WIDTH: u32 = 340;

/// Ce que l'arrêt coûte quand une clé de secours neuve n'est pas notée.
/// La rotation est acquise dès la réponse du service, pas au « Terminer » :
/// l'ancienne clé ne vaut plus rien (ou il n'y en avait pas), et la phrase
/// reste la même.
const LOST: Levels<&str> = Levels {
    novice: "Une clé de secours neuve n'a pas été confirmée. Si vous éteignez \
             maintenant, elle sera perdue : votre phrase continuera d'ouvrir le \
             volume, mais vous n'aurez plus de clé de secours valable connue. \
             Choisissez « Revenir » pour la noter ; si l'écran est verrouillé, \
             elle s'affichera après votre phrase.",
    intermediate: "Une clé de secours neuve n'a pas été confirmée. Si vous éteignez \
                   maintenant, elle sera perdue : votre phrase continuera d'ouvrir \
                   le volume, mais vous n'aurez plus de clé de secours valable connue.",
    expert: "Clé de secours neuve non confirmée, en mémoire seulement : perdue à \
             l'arrêt. La phrase ouvre toujours ; aucune autre clé de secours ne vaut.",
};

/// La même chose quand le disque n'a pas confirmé la rotation : au démarrage
/// suivant, l'ancienne clé ou la neuve vaudra, on ne sait pas laquelle.
const UNSURE: Levels<&str> = Levels {
    novice: "Une clé de secours neuve n'a pas été confirmée. Si vous éteignez \
             maintenant, elle sera perdue : votre phrase continuera d'ouvrir le \
             volume. L'ancienne clé vaut peut-être encore : gardez-la, sans \
             compter dessus. Choisissez « Revenir » pour noter la neuve ; si \
             l'écran est verrouillé, elle s'affichera après votre phrase.",
    intermediate: "Une clé de secours neuve n'a pas été confirmée. Si vous éteignez \
                   maintenant, elle sera perdue : votre phrase continuera d'ouvrir \
                   le volume. L'ancienne clé vaut peut-être encore : gardez-la, \
                   sans compter dessus.",
    expert: "Clé de secours neuve non confirmée, en mémoire seulement : perdue à \
             l'arrêt. Le disque n'a pas confirmé la rotation : l'ancienne clé vaut \
             peut-être encore. La phrase ouvre toujours.",
};

/// La confirmation d'arrêt.
pub(crate) struct PowerApp {
    wake: Wake,
    /// La clé neuve que cette question annonce perdue : ce que le disque a
    /// fait de l'ancienne. `None` : la question ordinaire.
    unsaved: Option<Outcome>,
    cancel: WidgetId,
    confirm: WidgetId,
    asks: Vec<ClientRequest>,
}

impl PowerApp {
    /// Bâtit la fenêtre dans `ui`.
    pub(crate) fn open(ui: &mut Ui<'static, 'static>, wake: Wake) -> Result<Self, UiError> {
        let unsaved = wake.vault.borrow().unsaved_key();
        let (title, body, stay, leave) = match unsaved {
            None => (
                "Éteindre l'ordinateur ?",
                "Les applications ouvertes seront fermées. Celles qui ont du travail \
                 non enregistré vous le diront d'abord.",
                "Annuler",
                "Éteindre",
            ),
            Some(outcome) => (
                "Éteindre sans la clé de secours ?",
                match outcome {
                    Outcome::Settled | Outcome::OldLeft => &LOST,
                    Outcome::Unconfirmed => &UNSURE,
                }
                .at(wake.level.get()),
                "Revenir",
                "Éteindre quand même",
            ),
        };
        let root = ui.root();
        Label::add(ui, root, title, font::ENTETE, Token::Texte)?;
        Label::add(ui, root, body, font::CORPS, Token::TexteDoux)?;
        let mut row = Style::new(Layout::Stack(Axis::Horizontal));
        row.gap = Space::S;
        let row = ui.add(root, row, Group::default())?;
        // Rester d'abord : c'est ce bouton qui a le clavier, Entrée n'éteint
        // pas par mégarde.
        let cancel = Button::add(ui, row, stay, ButtonKind::Primary, false)?;
        let confirm = Button::add(ui, row, leave, ButtonKind::Danger, false)?;
        let mut work = ui.default_work();
        ui.set_focus(Some(cancel), true, &mut work)?;
        Ok(Self {
            wake,
            unsaved,
            cancel,
            confirm,
            asks: Vec::new(),
        })
    }

    /// Zone cliente demandée, puis la plus petite.
    pub(crate) fn sizes(&self) -> (Size, Size) {
        let height = match (self.unsaved, self.wake.level.get()) {
            (None, _) => 160_u32,
            (Some(Outcome::Unconfirmed), Level::Novice) => 248,
            (Some(_), Level::Novice) => 228,
            (Some(_), Level::Intermediate) => 208,
            (Some(_), Level::Expert) => 188,
        };
        (
            Size::new(WIDTH, height),
            Size::new(MIN_WIDTH, height.saturating_sub(10)),
        )
    }

    /// Une clé neuve est arrivée, ou vient d'être notée, depuis que la
    /// question est posée : elle ne dit plus vrai. Le bureau la repose.
    fn outdated(&mut self) -> bool {
        let stale = self.wake.vault.borrow().unsaved_key() != self.unsaved;
        if stale && !self.wake.ask_again.replace(true) {
            self.asks.push(ClientRequest::Close);
        }
        stale
    }
}

/// L'arrêt a eu lieu ou a été retenu : la clé neuve est de nouveau gardée.
impl Drop for PowerApp {
    fn drop(&mut self) {
        self.wake.leaving.set(false);
    }
}

impl App for PowerApp {
    /// Une surface du système.
    fn exposure(&self) -> Exposure {
        Exposure::Protected
    }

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
            if self.outdated() {
                return;
            }
            self.wake.leaving.set(self.unsaved.is_some());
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

    fn tick(&mut self, _ui: &mut Ui<'static, 'static>) -> bool {
        self.outdated()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::string::String;

    use crate::unlock::tests::fonts;
    use jaspe_ui::{Mods, NoClipboard};

    fn open() -> (Ui<'static, 'static>, PowerApp) {
        open_on(Wake::default())
    }

    fn open_on(wake: Wake) -> (Ui<'static, 'static>, PowerApp) {
        let mut root = Style::new(Layout::Stack(Axis::Vertical));
        // Celle des surfaces du système (`BuiltIn::system_ui`).
        root.padding = jaspe_ui::Edges::all(Space::L);
        root.gap = Space::M;
        let mut ui = Ui::new(fonts(), root).unwrap();
        let app = PowerApp::open(&mut ui, wake).unwrap();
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

    fn words(ui: &Ui<'static, 'static>) -> String {
        (ui.children(ui.root()))
            .filter_map(|id| ui.texts().get(ui.get::<Label>(id)?.text()))
            .flat_map(|t| [String::from_utf8_lossy(t).into_owned(), " ".into()])
            .collect()
    }

    fn waiting(outcome: Outcome, level: Level) -> Wake {
        let wake = Wake::default();
        wake.level.set(level);
        wake.vault.borrow_mut().sample_key(outcome);
        wake
    }

    /// Clé neuve non notée : la question dit ce que l'arrêt perd, garde le
    /// clavier sur « Revenir », et seul l'autre bouton laisse la fenêtre de
    /// la clé partir, le temps de la question.
    #[test]
    fn a_key_not_written_down_changes_the_question() {
        let wake = waiting(Outcome::Settled, Level::Novice);
        let (mut ui, mut app) = open_on(wake.clone());
        assert!(words(&ui).contains("elle sera perdue"));
        press(&mut ui, &mut app, Key::Enter);
        assert_eq!(drain(&mut app), [ClientRequest::Close]);
        assert!(!wake.leaving.get(), "« Revenir »");
        press(&mut ui, &mut app, Key::Tab);
        press(&mut ui, &mut app, Key::Enter);
        assert_eq!(
            drain(&mut app),
            [ClientRequest::PowerOff, ClientRequest::Close]
        );
        assert!(wake.leaving.get(), "« Éteindre quand même »");
        drop(app);
        assert!(!wake.leaving.get(), "la clé est de nouveau gardée");
        assert!(wake.vault.borrow().unsaved_key().is_some());
    }

    /// Ce qui est dit est vrai de chaque issue, à chaque niveau, et la clé
    /// n'y est jamais.
    #[test]
    fn the_warning_is_true_of_every_outcome_and_never_tells_the_key() {
        for level in [Level::Novice, Level::Intermediate, Level::Expert] {
            for outcome in [Outcome::Settled, Outcome::OldLeft, Outcome::Unconfirmed] {
                let (ui, _app) = open_on(waiting(outcome, level));
                let text = words(&ui);
                assert!(text.contains("phrase") && text.contains("ouv"), "{text}");
                assert_eq!(
                    text.contains("vaut peut-être encore"),
                    outcome == Outcome::Unconfirmed,
                    "{text}"
                );
                let mut groups = crate::fake::SAMPLE_RECOVERY.split('-');
                assert!(groups.all(|g| !text.contains(g)), "{text}");
            }
        }
    }

    /// Une clé arrive pendant que la question ordinaire est posée : rien ne
    /// s'éteint, la question se repose, une fois.
    #[test]
    fn a_key_that_arrives_meanwhile_asks_again() {
        let wake = Wake::default();
        let (mut ui, mut app) = open_on(wake.clone());
        assert!(!App::tick(&mut app, &mut ui));
        wake.vault.borrow_mut().sample_key(Outcome::Settled);
        press(&mut ui, &mut app, Key::Tab);
        press(&mut ui, &mut app, Key::Enter);
        App::tick(&mut app, &mut ui);
        assert_eq!(drain(&mut app), [ClientRequest::Close]);
        assert!(wake.ask_again.get() && !wake.leaving.get());
    }

    /// La fenêtre s'ouvre à la hauteur de son texte, à chaque niveau.
    fn fits(outcome: Outcome, level: Level) {
        let (mut ui, app) = open_on(waiting(outcome, level));
        let mut work = ui.default_work();
        ui.frame(Size::new(WIDTH, 2000), &mut work).unwrap();
        let kids: Vec<WidgetId> = ui.children(ui.root()).collect();
        let bottom = kids.iter().filter_map(|k| ui.rect(*k)).map(|r| r.y1());
        let needed = u32::try_from(bottom.max().unwrap())
            .unwrap()
            .saturating_add(16);
        let height = app.sizes().0.height;
        let spare = height.saturating_sub(needed);
        assert!(
            needed <= height && spare <= 24,
            "{outcome:?} {level:?} : {needed} pour {height}"
        );
    }

    #[test]
    fn the_novice_warning_fits_its_window() {
        fits(Outcome::Settled, Level::Novice);
    }

    #[test]
    fn the_intermediate_warning_fits_its_window() {
        fits(Outcome::Settled, Level::Intermediate);
    }

    #[test]
    fn the_expert_warning_fits_its_window() {
        fits(Outcome::Settled, Level::Expert);
    }

    #[test]
    fn the_novice_unsure_warning_fits_its_window() {
        fits(Outcome::Unconfirmed, Level::Novice);
    }

    #[test]
    fn the_intermediate_unsure_warning_fits_its_window() {
        fits(Outcome::Unconfirmed, Level::Intermediate);
    }

    #[test]
    fn the_expert_unsure_warning_fits_its_window() {
        fits(Outcome::Unconfirmed, Level::Expert);
    }
}
