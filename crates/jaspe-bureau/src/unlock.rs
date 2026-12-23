//! « Déverrouillage » : la fenêtre qui demande la phrase secrète une fois
//! le bureau affiché, et qui, sur un volume encore en clair, aide à le
//! protéger (phrase choisie deux fois, puis clé de secours à noter).
//!
//! Le bureau démarre sans elle : ce qui dépend du dossier personnel
//! attend ([`crate::FilesError::Locked`]) et reprend au déverrouillage.
//!
//! **Secrets.** La phrase et la clé de secours ne vivent que dans un champ
//! masqué ([`SecretField`]) et dans des tampons que ce module met à zéro
//! dès qu'il s'en est servi ; la clé de secours montrée est effacée du
//! texte de l'interface à la fermeture de l'écran. Rien n'est écrit au
//! journal, aucun texte d'erreur ne reprend une phrase.
//!
//! **Limite.** L'appel du service est synchrone : le calcul de la clé
//! d'une phrase (une à deux secondes) fige la fenêtre.

use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use jaspe_desktop::ClientRequest;
use jaspe_geom::{Fixed, Size};
use jaspe_theme::{Token, font};
use jaspe_ui::{
    Action, ActionKind, Axis, Dim, Group, Input, Key, Kind as Layout, Space, Style, Ui, UiError,
    WidgetId,
};
use jaspe_widgets::{
    Alphabet, Button, ButtonKind, CheckBox, Label, SecretField, scrub, wipe, zero,
};

use crate::apps::App;
use crate::keys::{KeyState, Keys, KeysError};

/// Zone cliente que la fenêtre demande.
pub(crate) const SIZE: Size = Size::new(460, 400);
/// Plus petite zone cliente acceptée.
pub(crate) const MIN: Size = Size::new(380, 370);

/// Caractères d'une phrase choisie, au moins.
pub(crate) const MIN_PHRASE: usize = 8;

/// Où en est le dialogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Screen {
    /// Volume fermé : la phrase.
    Phrase,
    /// Volume fermé : la clé de secours.
    Recovery,
    /// Volume en clair : choisir une phrase.
    Choose,
    /// Volume protégé : la clé de secours à noter.
    Note,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Secret,
    Confirm,
    Show,
    Submit,
    Switch,
    Later,
    Noted,
    Understood,
    Finish,
}

/// Ce qui attend d'être demandé au service, une fois l'image
/// « Vérification… » montrée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    Phrase,
    Recovery,
    Activate,
}

/// Le dialogue.
pub(crate) struct UnlockApp {
    keys: Rc<RefCell<dyn Keys>>,
    screen: Screen,
    controls: Vec<(WidgetId, Control)>,
    /// La phrase d'erreur (ou une ligne vide).
    error: Option<WidgetId>,
    /// Les caractères sont-ils montrés ?
    shown: bool,
    /// La clé de secours à noter, jusqu'à ce qu'elle soit effacée.
    key: Vec<u8>,
    /// Les lignes qui la montrent.
    key_lines: Vec<WidgetId>,
    asks: Vec<ClientRequest>,
    /// La demande en attente, et si l'image qui le dit a déjà été
    /// montrée (un tour du bureau de plus avant l'appel).
    job: Option<Job>,
    armed: bool,
    /// Vrai tant qu'une demande attend : le bureau se réveille sans
    /// attendre un événement.
    busy: Rc<Cell<bool>>,
    /// La phrase d'attente (« Vérification… »).
    status: Option<WidgetId>,
    /// La case « Je comprends… » est-elle cochée ?
    understood: bool,
    /// Ce que les gardes `Wiped` ont vu après la mise à zéro (essais).
    #[cfg(test)]
    zeroed: Rc<RefCell<Vec<Vec<u8>>>>,
}

impl core::fmt::Debug for UnlockApp {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("UnlockApp")
            .field("screen", &self.screen)
            .finish_non_exhaustive()
    }
}

/// L'activation a été coupée après la validation des phrases : la clé de
/// secours n'a jamais été montrée, donc rien n'est à retrouver ; la
/// protection ne se refait pas sur place.
const CUT_ACTIVATION: &str = "La protection a été interrompue et la clé de secours n'a jamais \
     été affichée. Choisissez à nouveau une phrase pour en obtenir une neuve.";

/// Octets d'un secret, mis à zéro en entier à la chute : après l'appel du
/// service, qu'il ait réussi ou refusé, et même si le code quitte la
/// fonction plus tôt.
struct Wiped(
    Vec<u8>,
    /// Les essais y lisent ce que la garde a vu après la mise à zéro.
    #[cfg(test)]
    Rc<RefCell<Vec<Vec<u8>>>>,
);

impl core::ops::Deref for Wiped {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl core::fmt::Debug for Wiped {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // Jamais le secret, pas même sa longueur.
        f.debug_struct("Wiped").finish_non_exhaustive()
    }
}

impl Drop for Wiped {
    fn drop(&mut self) {
        zero(&mut self.0);
        #[cfg(test)]
        self.1.borrow_mut().push(self.0.clone());
        self.0.clear();
    }
}

impl Drop for UnlockApp {
    fn drop(&mut self) {
        wipe(&mut self.key);
        self.busy.set(false);
    }
}

/// Les groupes de la clé de secours, quatre par ligne.
pub(crate) fn key_rows(key: &[u8]) -> Vec<Vec<Vec<u8>>> {
    let mut rows: Vec<Vec<Vec<u8>>> = Vec::new();
    for (i, group) in key.split(|b| *b == b'-').enumerate() {
        if i % 4 == 0 {
            rows.push(Vec::new());
        }
        if let Some(row) = rows.last_mut() {
            row.push(group.to_vec());
        }
    }
    rows
}

/// Largeur de la case d'un groupe de la clé (px) : les groupes se posent
/// en colonnes, les lignes s'alignent sans police à chasse fixe.
const GROUP_WIDTH: i32 = 64;

fn stack(
    ui: &mut Ui<'static, 'static>,
    parent: WidgetId,
    axis: Axis,
    gap: Space,
) -> Result<WidgetId, UiError> {
    let mut style = Style::new(Layout::Stack(axis));
    style.gap = gap;
    ui.add(parent, style, Group::default())
}

fn set_label(ui: &mut Ui<'static, 'static>, id: WidgetId, text: &str) {
    if let Some(t) = ui.get::<Label>(id).map(Label::text) {
        let _ = ui.set_text(id, t, text.as_bytes());
    }
}

impl UnlockApp {
    /// Le dialogue de l'état `state` du volume ; `None` quand il n'y a
    /// rien à demander.
    pub(crate) fn open(
        ui: &mut Ui<'static, 'static>,
        keys: Rc<RefCell<dyn Keys>>,
        state: KeyState,
        busy: Rc<Cell<bool>>,
    ) -> Result<Option<Self>, UiError> {
        let screen = match state {
            KeyState::Locked => Screen::Phrase,
            KeyState::Clear => Screen::Choose,
            KeyState::Unlocked => return Ok(None),
        };
        let mut app = Self {
            keys,
            screen,
            controls: Vec::new(),
            error: None,
            shown: false,
            key: Vec::new(),
            key_lines: Vec::new(),
            asks: Vec::new(),
            job: None,
            armed: false,
            busy,
            status: None,
            understood: false,
            #[cfg(test)]
            zeroed: Rc::default(),
        };
        app.build(ui)?;
        Ok(Some(app))
    }

    /// L'écran montré.
    #[cfg(test)]
    pub(crate) const fn screen(&self) -> Screen {
        self.screen
    }

    fn id_of(&self, wanted: Control) -> Option<WidgetId> {
        self.controls
            .iter()
            .find(|(_, c)| *c == wanted)
            .map(|c| c.0)
    }

    /// Retire l'écran montré : ses champs vident leur tampon en tombant,
    /// la clé de secours affichée est effacée du texte.
    fn clear(&mut self, ui: &mut Ui<'static, 'static>) {
        for line in self.key_lines.drain(..) {
            if let Some(t) = ui.get::<Label>(line).map(Label::text) {
                scrub(ui.texts_mut(), t);
            }
        }
        let kids: Vec<WidgetId> = ui.children(ui.root()).collect();
        for kid in kids {
            let _ = ui.remove(kid);
        }
        self.controls.clear();
        self.error = None;
        self.status = None;
    }

    fn rebuild(&mut self, ui: &mut Ui<'static, 'static>) {
        self.clear(ui);
        // Un budget épuisé laisse un écran à moitié bâti : la fenêtre se
        // ferme par « Plus tard » ou Échap, rien n'est perdu.
        let _ = self.build(ui);
    }

    fn build(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        let root = ui.root();
        let (title, body) = match self.screen {
            Screen::Phrase => (
                "Déverrouiller vos fichiers",
                "Saisissez votre phrase secrète pour ouvrir votre dossier personnel.",
            ),
            Screen::Recovery => (
                "Clé de secours",
                "Saisissez la clé de secours notée lors de la protection de vos fichiers.",
            ),
            Screen::Choose => (
                "Protéger vos fichiers",
                "Choisissez une phrase secrète. Sans elle ni la clé de secours, \
                 vos fichiers sont perdus. Cette protection ne se refait pas sur place.",
            ),
            Screen::Note => (
                "Notez votre clé de secours",
                "Elle ouvre vos fichiers si vous oubliez votre phrase. \
                 Elle ne sera plus affichée.",
            ),
        };
        Label::add(ui, root, title, font::ENTETE, Token::Texte)?;
        Label::add(ui, root, body, font::CORPS, Token::TexteDoux)?;
        let focus = match self.screen {
            Screen::Phrase => Some(self.field(
                ui,
                "Phrase secrète",
                "Phrase secrète",
                Control::Secret,
                true,
            )?),
            Screen::Recovery => Some(self.field(
                ui,
                "Clé de secours",
                "0123-4567-89AB-CDEF-…",
                Control::Secret,
                true,
            )?),
            Screen::Choose => {
                Label::add(
                    ui,
                    root,
                    "Le volume actuel sera effacé.",
                    font::CORPS_FORT,
                    Token::Danger,
                )?;
                let first = self.field(
                    ui,
                    "Phrase secrète",
                    "Phrase secrète",
                    Control::Secret,
                    true,
                )?;
                Label::add(
                    ui,
                    root,
                    "Au moins 8 caractères.",
                    font::CORPS,
                    Token::TexteDoux,
                )?;
                self.field(
                    ui,
                    "Confirmer la phrase",
                    "Confirmer la phrase",
                    Control::Confirm,
                    false,
                )?;
                let seen = CheckBox::add(
                    ui,
                    root,
                    "Je comprends que les fichiers actuels seront effacés",
                    self.understood,
                )?;
                self.controls.push((seen, Control::Understood));
                Some(first)
            }
            Screen::Note => {
                self.show_key(ui)?;
                let noted = CheckBox::add(ui, root, "J'ai noté la clé de secours", false)?;
                self.controls.push((noted, Control::Noted));
                Some(noted)
            }
        };
        self.error = Some(Label::add(ui, root, " ", font::CORPS, Token::Danger)?);
        let row = stack(ui, root, Axis::Horizontal, Space::S)?;
        let (submit, label) = match self.screen {
            Screen::Phrase | Screen::Recovery => (Control::Submit, "Déverrouiller"),
            Screen::Choose => (Control::Submit, "Effacer et protéger"),
            Screen::Note => (Control::Finish, "Terminer"),
        };
        // Ce qui efface le volume n'a pas l'air d'une validation anodine.
        let kind = if self.screen == Screen::Choose {
            ButtonKind::Danger
        } else {
            ButtonKind::Primary
        };
        let main = Button::add(ui, row, label, kind, false)?;
        self.controls.push((main, submit));
        if self.screen == Screen::Note || (self.screen == Screen::Choose && !self.understood) {
            ui.set_disabled(main, true)?;
        }
        if self.screen != Screen::Note {
            let later = Button::add(ui, row, "Plus tard", ButtonKind::Normal, false)?;
            self.controls.push((later, Control::Later));
        }
        // « Vérification… » à côté des boutons : la place est réservée,
        // rien ne bouge quand il paraît.
        self.status = Some(Label::add(ui, row, " ", font::CORPS, Token::TexteDoux)?);
        let other = match self.screen {
            Screen::Phrase => Some("Utiliser la clé de secours"),
            Screen::Recovery => Some("Utiliser la phrase secrète"),
            Screen::Choose | Screen::Note => None,
        };
        if let Some(other) = other {
            let switch = Button::add(ui, root, other, ButtonKind::Normal, true)?;
            self.controls.push((switch, Control::Switch));
        }
        if let Some(first) = focus {
            let mut work = ui.default_work();
            ui.set_focus(Some(first), true, &mut work)?;
        }
        // Une clé de secours de 64 chiffres se tape en clair : on y voit
        // ce qu'on fait.
        if self.screen == Screen::Recovery {
            self.toggle_show(ui);
        }
        Ok(())
    }

    /// Un champ masqué, avec ou sans son bouton « Afficher ».
    fn field(
        &mut self,
        ui: &mut Ui<'static, 'static>,
        name: &str,
        hint: &str,
        control: Control,
        with_show: bool,
    ) -> Result<WidgetId, UiError> {
        let root = ui.root();
        let row = stack(ui, root, Axis::Horizontal, Space::S)?;
        // Sur toute la largeur utile ; « Afficher » reste à droite du champ.
        let mut row_style = ui.style(row)?;
        row_style.width = Dim::Fill(1);
        ui.set_style(row, row_style)?;
        let alphabet = if self.screen == Screen::Recovery {
            Alphabet::Recovery
        } else {
            Alphabet::Phrase
        };
        let field = SecretField::with(ui, row, name, hint, alphabet)?;
        let mut style = ui.style(field)?;
        style.width = Dim::Fill(1);
        style.min_width = Fixed::from_int(120);
        ui.set_style(field, style)?;
        self.controls.push((field, control));
        if with_show {
            let show = Button::add(ui, row, "Afficher", ButtonKind::Normal, false)?;
            self.controls.push((show, Control::Show));
        }
        self.shown = false;
        Ok(field)
    }

    /// La clé de secours, en quatre lignes de quatre groupes ; chaque
    /// groupe a sa case de largeur fixe.
    fn show_key(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        let root = ui.root();
        let group = stack(ui, root, Axis::Vertical, Space::Xs)?;
        for mut row in key_rows(&self.key) {
            let line = stack(ui, group, Axis::Horizontal, Space::S)?;
            for part in &mut row {
                let text = core::str::from_utf8(part).unwrap_or("");
                let id = Label::add(ui, line, text, font::CODE, Token::Texte);
                wipe(part);
                let id = id?;
                let mut style = ui.style(id)?;
                style.width = Dim::Px(Fixed::from_int(GROUP_WIDTH));
                ui.set_style(id, style)?;
                self.key_lines.push(id);
            }
        }
        Ok(())
    }

    fn say(&mut self, ui: &mut Ui<'static, 'static>, text: &str) {
        if let Some(id) = self.error {
            set_label(ui, id, text);
        }
    }

    fn focus_first(&mut self, ui: &mut Ui<'static, 'static>) {
        if let Some(id) = self.id_of(Control::Secret) {
            let mut work = ui.default_work();
            let _ = ui.set_focus(Some(id), true, &mut work);
        }
    }

    /// Montre ou cache les caractères de tous les champs.
    fn toggle_show(&mut self, ui: &mut Ui<'static, 'static>) {
        self.shown = !self.shown;
        for (id, control) in self.controls.clone() {
            match control {
                Control::Secret | Control::Confirm => SecretField::reveal(ui, id, self.shown),
                Control::Show => {
                    if let Some(t) = ui.get::<Button>(id).map(Button::label) {
                        let _ =
                            ui.set_text(id, t, if self.shown { b"Masquer" } else { b"Afficher" });
                    }
                }
                _ => {}
            }
        }
    }

    /// Les octets d'un champ, dans une garde qui les met à zéro à la chute.
    fn wiped(&self, ui: &mut Ui<'static, 'static>, which: Control) -> Wiped {
        let bytes = self.take(ui, which);
        #[cfg(test)]
        return Wiped(bytes, self.zeroed.clone());
        #[cfg(not(test))]
        Wiped(bytes)
    }

    fn take(&self, ui: &mut Ui<'static, 'static>, which: Control) -> Vec<u8> {
        self.id_of(which)
            .and_then(|id| SecretField::take(ui, id))
            .unwrap_or_default()
    }

    /// Ce que Entrée ou le bouton principal fait de l'écran. L'appel du
    /// service est long (le calcul d'une clé) : l'écran passe d'abord à
    /// « Vérification… », champs et boutons inactifs, et l'appel ne part
    /// qu'au tour suivant du bureau, quand l'image a été montrée.
    fn submit(&mut self, ui: &mut Ui<'static, 'static>) {
        if self.job.is_some() {
            return;
        }
        match self.screen {
            Screen::Phrase | Screen::Recovery => {
                let empty = self.secret_is_empty(ui, Control::Secret);
                if empty {
                    // Rien à demander : une phrase vide n'ouvre rien.
                    let text = self.refusal(KeysError::WrongSecret);
                    self.say(ui, text);
                } else if self.screen == Screen::Phrase {
                    self.queue(ui, Job::Phrase, "Vérification…");
                } else {
                    self.queue(ui, Job::Recovery, "Vérification…");
                }
            }
            Screen::Choose if !self.understood => {
                self.say(ui, "Cochez la case pour continuer.");
            }
            Screen::Choose => self.choose(ui),
            Screen::Note => {}
        }
    }

    /// La phrase d'un refus, pour l'écran montré : la clé de secours a la
    /// sienne.
    fn refusal(&self, e: KeysError) -> &'static str {
        if e == KeysError::WrongSecret && self.screen == Screen::Recovery {
            "Clé de secours incorrecte. Vérifiez les caractères saisis."
        } else {
            e.text()
        }
    }

    fn secret_is_empty(&self, ui: &Ui<'static, 'static>, which: Control) -> bool {
        self.id_of(which)
            .and_then(|id| ui.get::<SecretField>(id))
            .is_none_or(SecretField::is_empty)
    }

    fn choose(&mut self, ui: &mut Ui<'static, 'static>) {
        let letters = self
            .id_of(Control::Secret)
            .and_then(|id| ui.get::<SecretField>(id))
            .map_or(0, SecretField::chars);
        let same = self
            .id_of(Control::Secret)
            .zip(self.id_of(Control::Confirm))
            .is_some_and(|(a, b)| SecretField::same(ui, a, b));
        // Un écart ne vide que la confirmation : la phrase choisie reste.
        let (problem, back) = if letters < MIN_PHRASE {
            (Some("Choisissez au moins 8 caractères."), Control::Secret)
        } else if !same {
            (Some("Les deux phrases sont différentes."), Control::Confirm)
        } else {
            (None, Control::Secret)
        };
        match problem {
            Some(problem) => {
                let mut gone = self.take(ui, Control::Confirm);
                wipe(&mut gone);
                self.say(ui, problem);
                if let Some(id) = self.id_of(back) {
                    let mut work = ui.default_work();
                    let _ = ui.set_focus(Some(id), true, &mut work);
                }
            }
            None => self.queue(ui, Job::Activate, "Protection de vos fichiers…"),
        }
    }

    /// Met la demande en attente et le dit.
    fn queue(&mut self, ui: &mut Ui<'static, 'static>, job: Job, text: &str) {
        self.job = Some(job);
        self.armed = false;
        self.busy.set(true);
        self.say(ui, " ");
        if let Some(id) = self.status {
            set_label(ui, id, text);
        }
        self.enable(ui, false);
    }

    /// Champs et boutons actifs, ou inactifs le temps d'une demande.
    fn enable(&mut self, ui: &mut Ui<'static, 'static>, on: bool) {
        for (id, control) in self.controls.clone() {
            let off = !on || (control == Control::Submit && !self.submit_allowed());
            let _ = ui.set_disabled(id, off);
        }
    }

    /// Le bouton principal peut-il servir ? Celui qui efface le volume
    /// attend la case « Je comprends… ».
    const fn submit_allowed(&self) -> bool {
        !matches!(self.screen, Screen::Choose) || self.understood
    }

    /// Vide les champs de l'écran (et recache ce qu'ils montraient).
    fn hush(&mut self, ui: &mut Ui<'static, 'static>) {
        for which in [Control::Secret, Control::Confirm] {
            let mut gone = self.take(ui, which);
            wipe(&mut gone);
        }
    }

    /// Le tour qui suit l'image « Vérification… » : l'appel part.
    fn run(&mut self, ui: &mut Ui<'static, 'static>, job: Job) {
        let result = match job {
            Job::Phrase | Job::Recovery => {
                let secret = self.wiped(ui, Control::Secret);
                let mut keys = self.keys.borrow_mut();
                let result = if job == Job::Phrase {
                    keys.unlock(&secret)
                } else {
                    keys.unlock_with_recovery(&secret)
                };
                result.map(|()| None)
            }
            Job::Activate => {
                let first = self.wiped(ui, Control::Secret);
                let _second = self.wiped(ui, Control::Confirm);
                self.keys.borrow_mut().activate(&first).map(Some)
            }
        };
        if let Some(id) = self.status {
            set_label(ui, id, " ");
        }
        match result {
            Ok(None) => self.asks.push(ClientRequest::Close),
            Ok(Some(key)) => {
                self.key = key;
                self.screen = Screen::Note;
                self.rebuild(ui);
            }
            Err(e) => {
                self.enable(ui, true);
                let text = if job == Job::Activate && e == KeysError::Unavailable {
                    CUT_ACTIVATION
                } else {
                    self.refusal(e)
                };
                self.say(ui, text);
                self.focus_first(ui);
            }
        }
    }

    /// La clé est notée : elle est effacée, et le volume s'ouvre (ou
    /// demande sa phrase s'il est resté fermé).
    fn finish(&mut self, ui: &mut Ui<'static, 'static>) {
        wipe(&mut self.key);
        let state = self.keys.borrow_mut().state();
        if state == Ok(KeyState::Unlocked) {
            self.clear(ui);
            self.asks.push(ClientRequest::Close);
        } else {
            self.screen = Screen::Phrase;
            self.rebuild(ui);
        }
    }
}

impl App for UnlockApp {
    fn input(&mut self, ui: &mut Ui<'static, 'static>, input: Input) -> bool {
        // Pendant une demande, le clavier attend.
        if self.job.is_some() {
            return true;
        }
        // Échap : « Plus tard », sauf devant la clé, qui ne reviendra pas.
        if let Input::KeyDown(Key::Escape, mods) = input
            && !(mods.ctrl || mods.alt || mods.logo)
            && self.screen != Screen::Note
        {
            self.hush(ui);
            self.asks.push(ClientRequest::Close);
            return true;
        }
        false
    }

    fn action(&mut self, ui: &mut Ui<'static, 'static>, action: Action) {
        if self.job.is_some() {
            return;
        }
        let Some(control) = self
            .controls
            .iter()
            .find(|(id, _)| *id == action.id)
            .map(|c| c.1)
        else {
            return;
        };
        match (control, action.kind) {
            // Entrée dans la première phrase passe à la confirmation.
            (Control::Secret, ActionKind::Submitted) if self.screen == Screen::Choose => {
                if let Some(id) = self.id_of(Control::Confirm) {
                    let mut work = ui.default_work();
                    let _ = ui.set_focus(Some(id), true, &mut work);
                }
            }
            (Control::Understood, ActionKind::Toggled(on)) => {
                self.understood = on;
                if let Some(id) = self.id_of(Control::Submit) {
                    let _ = ui.set_disabled(id, !on);
                }
            }
            (Control::Secret | Control::Confirm, ActionKind::Submitted)
            | (Control::Submit, ActionKind::Activated) => self.submit(ui),
            (Control::Secret | Control::Confirm, ActionKind::Changed) => self.say(ui, " "),
            (Control::Show, ActionKind::Activated) => self.toggle_show(ui),
            (Control::Switch, ActionKind::Activated) => {
                self.screen = if self.screen == Screen::Phrase {
                    Screen::Recovery
                } else {
                    Screen::Phrase
                };
                self.rebuild(ui);
            }
            (Control::Later, ActionKind::Activated) => {
                self.hush(ui);
                self.asks.push(ClientRequest::Close);
            }
            (Control::Noted, ActionKind::Toggled(on)) => {
                if let Some(finish) = self.id_of(Control::Finish) {
                    let _ = ui.set_disabled(finish, !on);
                }
            }
            (Control::Finish, ActionKind::Activated) => self.finish(ui),
            _ => {}
        }
    }

    fn request(&mut self) -> Option<ClientRequest> {
        (!self.asks.is_empty()).then(|| self.asks.remove(0))
    }

    /// Un tour sans événement : la demande en attente part, une fois que
    /// l'image qui dit « Vérification… » a été montrée.
    fn tick(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        let Some(job) = self.job else {
            return false;
        };
        if !self.armed {
            self.armed = true;
            return false;
        }
        self.job = None;
        self.armed = false;
        self.busy.set(false);
        self.run(ui, job);
        true
    }

    /// La clé de secours ne revient pas : la fenêtre reste tant qu'elle
    /// n'est pas notée.
    fn close(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        if self.screen == Screen::Note {
            self.say(
                ui,
                "Cochez la case, puis terminez : la clé ne sera plus affichée.",
            );
            return false;
        }
        self.hush(ui);
        true
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::fake::{MemoryKeys, SAMPLE_RECOVERY};
    use crate::keys::KeysError;
    use jaspe_text::Font;
    use jaspe_ui::{Fonts, Mods, NoClipboard};
    use std::sync::OnceLock;
    use std::vec;

    /// Les polices vivent dans un `static` : atteignables à la fin, Miri
    /// n'y voit pas de fuite.
    fn fonts() -> Fonts<'static, 'static> {
        static FONTS: OnceLock<(Vec<Font<'static>>, Vec<Font<'static>>)> = OnceLock::new();
        let (regular, strong) = FONTS.get_or_init(|| {
            let font = Font::parse(crate::FONT).unwrap();
            (vec![font.with_weight(400)], vec![font.with_weight(600)])
        });
        Fonts { regular, strong }
    }

    struct Bench {
        ui: Ui<'static, 'static>,
        app: UnlockApp,
        keys: Rc<RefCell<MemoryKeys>>,
        busy: Rc<Cell<bool>>,
    }

    fn bench(keys: MemoryKeys) -> Bench {
        let keys = Rc::new(RefCell::new(keys));
        let mut root = Style::new(Layout::Stack(Axis::Vertical));
        root.gap = Space::M;
        let mut ui = Ui::new(fonts(), root).unwrap();
        let state = keys.borrow_mut().state().unwrap();
        let busy = Rc::new(Cell::new(false));
        let app = UnlockApp::open(&mut ui, keys.clone(), state, busy.clone())
            .unwrap()
            .unwrap();
        Bench {
            ui,
            app,
            keys,
            busy,
        }
    }

    impl Bench {
        fn send(&mut self, input: Input) {
            let mut work = self.ui.default_work();
            self.ui
                .dispatch(input, &mut NoClipboard, &mut work)
                .unwrap();
            let actions: Vec<Action> = self.ui.drain_actions().collect();
            for action in actions {
                self.app.action(&mut self.ui, action);
            }
        }

        fn type_text(&mut self, text: &str) {
            for c in text.chars() {
                self.send(Input::Text(c));
            }
        }

        fn key(&mut self, key: Key) {
            self.send(Input::KeyDown(key, Mods::default()));
        }

        /// Les tours du bureau qu'il faut à une demande : le premier montre
        /// « Vérification… », le second appelle le service.
        fn settle(&mut self) {
            for _ in 0..3 {
                if self.app.tick(&mut self.ui) {
                    let actions: Vec<Action> = self.ui.drain_actions().collect();
                    for action in actions {
                        self.app.action(&mut self.ui, action);
                    }
                }
            }
        }

        fn asked(&mut self) -> Vec<ClientRequest> {
            let mut out = Vec::new();
            while let Some(r) = self.app.request() {
                out.push(r);
            }
            out
        }

        fn secret_is_empty(&self, which: Control) -> bool {
            self.app
                .id_of(which)
                .and_then(|id| self.ui.get::<SecretField>(id))
                .is_none_or(SecretField::is_empty)
        }
    }

    #[test]
    fn the_key_is_cut_in_rows_of_four_groups() {
        let rows = key_rows(b"AAAA-BBBB-CCCC-DDDD-EEEE-FFFF-0000-1111-2222");
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[0],
            [
                b"AAAA".to_vec(),
                b"BBBB".to_vec(),
                b"CCCC".to_vec(),
                b"DDDD".to_vec()
            ]
        );
        assert_eq!(rows[2], [b"2222".to_vec()]);
        assert!(key_rows(b"").len() <= 1);
        assert_eq!(key_rows(b"sans tirets"), [[b"sans tirets".to_vec()]]);
    }

    /// Les tampons qui ont porté un secret, remis à zéro à la chute : ce que
    /// la garde `Wiped` a vu juste avant de rendre la mémoire.
    fn zeroed(b: &Bench) -> Vec<Vec<u8>> {
        core::mem::take(&mut *b.app.zeroed.borrow_mut())
    }

    fn assert_zeroed(seen: &[Vec<u8>], lens: &[usize]) {
        let got: Vec<usize> = seen.iter().map(Vec::len).collect();
        assert_eq!(got, lens, "un tampon par secret, à sa taille entière");
        assert!(seen.iter().all(|v| v.iter().all(|b| *b == 0)));
    }

    #[test]
    fn every_buffer_that_carried_a_secret_is_zeroed_after_the_call_even_on_error() {
        let phrase = "pierre à feu";
        let n = phrase.len();
        // Phrase fausse : refusée, le tampon est zéro quand même.
        let mut b = bench(MemoryKeys::locked(phrase, "0A1B"));
        b.type_text("mauvaise");
        b.key(Key::Enter);
        b.settle();
        assert_zeroed(&zeroed(&b), &["mauvaise".len()]);
        // Phrase juste.
        b.type_text(phrase);
        b.key(Key::Enter);
        b.settle();
        assert_zeroed(&zeroed(&b), &[n]);
        // Clé de secours.
        let mut b = bench(MemoryKeys::locked(phrase, "0A1B-2C3D"));
        let switch = b.app.id_of(Control::Switch).unwrap();
        b.app.action(
            &mut b.ui,
            Action {
                id: switch,
                kind: ActionKind::Activated,
            },
        );
        b.type_text("0A1B-2C3D");
        b.key(Key::Enter);
        b.settle();
        assert_zeroed(&zeroed(&b), &["0A1B-2C3D".len()]);
        // Activation : les deux champs, réussie ou refusée.
        for keys in [MemoryKeys::clear(), MemoryKeys::clear().without_entropy()] {
            let mut b = bench(keys);
            let seen = b.app.id_of(Control::Understood).unwrap();
            b.app.action(
                &mut b.ui,
                Action {
                    id: seen,
                    kind: ActionKind::Toggled(true),
                },
            );
            b.type_text(phrase);
            b.key(Key::Enter);
            b.type_text(phrase);
            b.key(Key::Enter);
            b.settle();
            assert_zeroed(&zeroed(&b), &[n, n]);
        }
    }

    #[test]
    fn a_cut_activation_says_the_key_was_never_shown_and_offers_a_new_phrase() {
        let mut b = bench(MemoryKeys::clear().cut_activation());
        let seen = b.app.id_of(Control::Understood).unwrap();
        b.app.action(
            &mut b.ui,
            Action {
                id: seen,
                kind: ActionKind::Toggled(true),
            },
        );
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.settle();
        // Toujours à l'écran du choix, rien n'a été montré, rien n'est activé.
        assert_eq!(b.app.screen(), Screen::Choose);
        assert!(b.app.key.is_empty());
        let said = b
            .app
            .error
            .and_then(|id| b.ui.get::<Label>(id).map(Label::text));
        let said = said.map(|t| {
            alloc::string::String::from_utf8_lossy(b.ui.texts().get(t).unwrap_or(&[])).into_owned()
        });
        let said = said.unwrap_or_default();
        assert!(
            said.contains("jamais été affichée") && said.contains("une neuve"),
            "{said}"
        );
    }

    #[test]
    fn no_debug_output_shows_what_was_typed() {
        let mut b = bench(MemoryKeys::locked("pierre à feu", "0A1B"));
        b.type_text("pierre à feu");
        let shown = alloc::format!(
            "{:?} {:?}",
            b.app,
            b.ui.get::<SecretField>(b.app.id_of(Control::Secret).unwrap())
        );
        assert!(
            !shown.contains("pierre") && !shown.contains("feu"),
            "{shown}"
        );
    }

    #[test]
    fn the_texts_say_what_went_wrong_without_naming_a_phrase() {
        for e in [
            KeysError::WrongSecret,
            KeysError::NoEntropy,
            KeysError::Denied,
            KeysError::Unavailable,
        ] {
            assert!(!e.text().is_empty());
            assert!(e.text().ends_with('.'));
        }
        assert_eq!(
            KeysError::WrongSecret.text(),
            "Phrase incorrecte. Essayez à nouveau."
        );
    }

    #[test]
    fn the_memory_keys_open_by_phrase_or_key_and_count_misses() {
        let mut keys = MemoryKeys::locked("pierre", SAMPLE_RECOVERY);
        assert_eq!(keys.unlock(b"autre"), Err(KeysError::WrongSecret));
        assert_eq!(keys.unlock(b""), Err(KeysError::WrongSecret));
        assert_eq!(keys.misses(), 2);
        assert_eq!(
            keys.unlock_with_recovery(b"0a1b"),
            Err(KeysError::WrongSecret)
        );
        assert!(
            keys.unlock_with_recovery(SAMPLE_RECOVERY.to_lowercase().as_bytes())
                .is_ok()
        );
        assert!(keys.is_unlocked());
        // Ouvert, il n'y a plus rien à ouvrir ni à protéger.
        assert_eq!(keys.unlock(b"pierre"), Err(KeysError::Denied));
        assert_eq!(
            keys.activate("pierre à feu".as_bytes()),
            Err(KeysError::Denied)
        );
        let mut clear = MemoryKeys::clear().without_entropy();
        assert_eq!(
            clear.activate("pierre à feu".as_bytes()),
            Err(KeysError::NoEntropy)
        );
        assert_eq!(clear.unlock(b"x"), Err(KeysError::Denied));
    }

    /// Une seule interface pour tout le parcours : sous Miri, l'atlas et
    /// la police coûtent le plus.
    #[test]
    fn the_dialog_flows_from_the_phrase_to_the_key_and_leaves_nothing_behind() {
        // Un volume fermé : une phrase fausse se dit, se vide, et la bonne
        // ferme la fenêtre.
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY));
        assert_eq!(b.app.screen(), Screen::Phrase);
        b.type_text("faux");
        b.key(Key::Enter);
        // L'image « Vérification… » d'abord : le service n'a rien reçu, le
        // bureau se réveille, le clavier attend.
        assert!(b.busy.get());
        assert_eq!(b.keys.borrow().misses(), 0);
        assert!(!b.secret_is_empty(Control::Secret));
        assert!(b.app.input(&mut b.ui, Input::Text('x')));
        assert!(!b.app.tick(&mut b.ui), "le premier tour arme");
        assert_eq!(b.keys.borrow().misses(), 0);
        b.settle();
        assert!(!b.busy.get());
        assert!(b.secret_is_empty(Control::Secret), "vidée après l'essai");
        assert_eq!(b.keys.borrow().misses(), 1);
        assert!(b.asked().is_empty());
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.settle();
        assert!(b.keys.borrow().is_unlocked());
        assert_eq!(b.asked(), [ClientRequest::Close]);
        assert!(b.secret_is_empty(Control::Secret));
        // Échap : plus tard.
        let mut b = bench(MemoryKeys::locked("a", "b"));
        assert!(
            b.app
                .input(&mut b.ui, Input::KeyDown(Key::Escape, Mods::default()))
        );
        assert_eq!(b.asked(), [ClientRequest::Close]);

        // Un volume en clair : la case d'abord, trop court, différentes,
        // puis la clé.
        let mut b = bench(MemoryKeys::clear());
        assert_eq!(b.app.screen(), Screen::Choose);
        // Entrée dans la première phrase passe à la confirmation.
        b.type_text("court");
        b.key(Key::Enter);
        assert!(!b.busy.get());
        assert!(b.secret_is_empty(Control::Confirm));
        b.type_text("court");
        assert!(
            !b.secret_is_empty(Control::Confirm),
            "le focus a changé de champ"
        );
        // Sans la case, rien ne part.
        b.key(Key::Enter);
        assert!(!b.busy.get());
        assert_eq!(b.keys.borrow().activations(), 0);
        let seen = b.app.id_of(Control::Understood).unwrap();
        b.app.action(
            &mut b.ui,
            Action {
                id: seen,
                kind: ActionKind::Toggled(true),
            },
        );
        // Trop court : dit tout de suite, sans demande ; la confirmation
        // seule est vidée.
        b.key(Key::Enter);
        assert!(!b.busy.get());
        assert!(!b.secret_is_empty(Control::Secret), "la phrase reste");
        assert!(b.secret_is_empty(Control::Confirm));
        assert_eq!(b.keys.borrow().activations(), 0);
        // Différentes : la confirmation seule est vidée.
        let mut b = bench(MemoryKeys::clear());
        let seen = b.app.id_of(Control::Understood).unwrap();
        b.app.action(
            &mut b.ui,
            Action {
                id: seen,
                kind: ActionKind::Toggled(true),
            },
        );
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.type_text("pierre à fer");
        b.key(Key::Enter);
        assert_eq!(b.keys.borrow().activations(), 0);
        assert_eq!(b.app.screen(), Screen::Choose);
        assert!(!b.secret_is_empty(Control::Secret));
        assert!(b.secret_is_empty(Control::Confirm));
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        assert_eq!(b.keys.borrow().activations(), 0, "pas avant l'image");
        b.settle();
        assert_eq!(b.keys.borrow().activations(), 1);
        assert_eq!(b.app.screen(), Screen::Note);
        assert_eq!(b.app.key, SAMPLE_RECOVERY.as_bytes());
        assert_eq!(b.app.key_lines.len(), 16, "seize groupes de quatre signes");
        // La clé ne repart pas avant d'être notée : la fermeture est
        // refusée.
        assert!(!b.app.close(&mut b.ui));
        assert!(b.asked().is_empty());
        let noted = b.app.id_of(Control::Noted).unwrap();
        b.app.action(
            &mut b.ui,
            Action {
                id: noted,
                kind: ActionKind::Toggled(true),
            },
        );
        let finish = b.app.id_of(Control::Finish).unwrap();
        b.app.action(
            &mut b.ui,
            Action {
                id: finish,
                kind: ActionKind::Activated,
            },
        );
        assert_eq!(b.asked(), [ClientRequest::Close]);
        assert!(b.app.key.is_empty(), "la clé est effacée");
        assert!(b.app.key_lines.is_empty());
        assert!(b.keys.borrow().is_unlocked());
    }
}
