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
use jaspe_reglages::Settings;
use jaspe_theme::{Token, font};
use jaspe_ui::{
    Action, ActionKind, Axis, Dim, Group, Input, Key, Kind as Layout, Space, Style, Ui, UiError,
    WidgetId,
};
use jaspe_widgets::{
    Alphabet, Button, ButtonKind, CheckBox, Label, SecretField, scrub, wipe, zero,
};

use crate::apps::{App, SECURITY};
use crate::keys::{KeyState, Keys, KeysCall, KeysError, KeysReply, Started};
use crate::monitor::Clock;

/// Largeur de la zone cliente que la fenêtre demande.
const WIDTH: u32 = 460;

/// Caractères d'une phrase choisie, au moins.
pub(crate) const MIN_PHRASE: usize = 8;

/// Où en est le dialogue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Screen {
    /// Volume fermé : la phrase.
    Phrase,
    /// Volume fermé : la clé de secours.
    Recovery,
    /// Volume en clair : choisir une phrase.
    Choose,
    /// Volume protégé : la clé de secours à noter.
    Note,
    /// Volume ouvert : changer la phrase (actuelle, nouvelle, confirmation).
    #[default]
    Change,
    /// Volume ouvert : la phrase, pour obtenir une clé de secours neuve.
    Renew,
    /// La phrase est changée.
    Changed,
}

impl Screen {
    /// Zone cliente demandée et plus petite zone acceptée : la fenêtre
    /// s'ouvre à la hauteur de son contenu (le `Shell` donne la taille à
    /// l'ouverture, pas après). Un écran qui peut en suivre un plus haut
    /// (la clé à noter après une clé neuve) prend la hauteur du plus haut.
    pub(crate) const fn sizes(self) -> (Size, Size) {
        let height = match self {
            Self::Phrase | Self::Recovery => 248_u32,
            Self::Change => 352,
            Self::Renew | Self::Note => 336,
            Self::Choose => 384,
            Self::Changed => 168,
        };
        (
            Size::new(WIDTH, height),
            Size::new(380, height.saturating_sub(16)),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Secret,
    /// La phrase neuve de l'écran « Changer la phrase ».
    New,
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
    Change,
    Renew,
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
    /// La demande partie dont la réponse n'est pas encore là : la fenêtre
    /// reste vivante, mais sans champs ni boutons.
    waiting: Option<Job>,
    /// Le magasin de réglages : relu quand le volume s'ouvre (il pouvait
    /// démarrer avant la phrase, fichier illisible).
    settings: Option<Rc<RefCell<dyn Settings>>>,
    /// Vrai tant qu'une réponse est attendue : le bureau se réveille toutes
    /// les 50 ms pour la relever (sans tourner à vide).
    polling: Flag,
    /// L'heure du bureau, et celle où la demande en attente est partie.
    clock: Clock,
    /// La demande partie dont l'échéance est passée : relevée en silence,
    /// aucune autre ne part avant qu'elle soit rendue.
    abandoned: Option<Job>,
    /// La confirmation d'un changement de phrase a été demandée : la
    /// fenêtre ne se ferme qu'une fois qu'elle est ouverte.
    confirming: bool,
    reload: Rc<Cell<bool>>,
    /// Où poser l'écran de la fenêtre suivante.
    secure: Rc<Cell<Screen>>,
    sent: Option<u64>,
    /// Vrai tant qu'une demande attend : le bureau se réveille sans
    /// attendre un événement.
    busy: Flag,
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

/// Compteur partagé entre les fenêtres de dialogue : le bureau se réveille
/// tant qu'il n'est pas nul. Chaque fenêtre a sa propre part ([`Flag`]),
/// que la fermeture d'une autre ne touche pas.
pub(crate) type Count = Rc<Cell<usize>>;

/// Ce que le bureau partage avec les dialogues : de quoi se réveiller et
/// l'heure (ms) pour borner une attente.
#[derive(Clone, Default)]
pub(crate) struct Wake {
    /// Une demande attend son tour : réveil sans attendre un événement.
    pub(crate) asking: Count,
    /// Une réponse est attendue : relevée toutes les 50 ms.
    pub(crate) polling: Count,
    /// L'heure du bureau, posée à chaque tour.
    pub(crate) clock: Clock,
    /// L'écran que « Réglages › Sécurité » demande au dialogue « Sécurité »,
    /// et que la phrase changée demande à sa fenêtre suivante.
    pub(crate) secure: Rc<Cell<Screen>>,
    /// Les réglages n'ont pas pu se relire à l'ouverture du volume (ils
    /// étaient pris) : le bureau réessaie à son tour suivant.
    pub(crate) reload: Rc<Cell<bool>>,
}

/// Au bout de ce délai (ms) sans réponse du service des clés, la demande
/// est tenue pour perdue. Argon2id sur 64 Mio prend de l'ordre de la
/// seconde sur une machine d'aujourd'hui (non mesuré sur Silex) : soixante
/// secondes laissent une marge très large sans laisser la fenêtre prise
/// sans fin.
pub(crate) const REPLY_DEADLINE_MS: u64 = 60_000;

/// La part d'une fenêtre dans un [`Count`] : levée ou baissée, rendue à la
/// chute.
struct Flag {
    count: Count,
    mine: Cell<bool>,
}

impl Flag {
    const fn new(count: Count) -> Self {
        Self {
            count,
            mine: Cell::new(false),
        }
    }

    fn set(&self, on: bool) {
        if self.mine.replace(on) != on {
            let n = self.count.get();
            self.count.set(if on {
                n.saturating_add(1)
            } else {
                n.saturating_sub(1)
            });
        }
    }
}

impl Drop for Flag {
    fn drop(&mut self) {
        self.set(false);
    }
}

impl Drop for UnlockApp {
    fn drop(&mut self) {
        wipe(&mut self.key);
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
        wake: Wake,
        settings: Option<Rc<RefCell<dyn Settings>>>,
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
            waiting: None,
            settings,
            polling: Flag::new(wake.polling),
            busy: Flag::new(wake.asking),
            clock: wake.clock,
            abandoned: None,
            confirming: false,
            reload: wake.reload,
            secure: wake.secure,
            sent: None,
            status: None,
            understood: false,
            #[cfg(test)]
            zeroed: Rc::default(),
        };
        app.build(ui)?;
        Ok(Some(app))
    }

    /// Le dialogue de « Sécurité » (changer la phrase, clé de secours
    /// neuve), sur un volume **ouvert** : `None` sinon, ou si `ask` n'est
    /// pas un écran de sécurité.
    pub(crate) fn open_security(
        ui: &mut Ui<'static, 'static>,
        keys: Rc<RefCell<dyn Keys>>,
        ask: Screen,
        wake: Wake,
        settings: Option<Rc<RefCell<dyn Settings>>>,
    ) -> Result<Option<Self>, UiError> {
        if !matches!(ask, Screen::Change | Screen::Renew | Screen::Changed)
            || keys.borrow_mut().state() != Ok(KeyState::Unlocked)
        {
            return Ok(None);
        }
        let mut app =
            Self::open(ui, keys, KeyState::Locked, wake, settings)?.ok_or(UiError::Exhausted)?;
        app.screen = ask;
        app.rebuild(ui);
        Ok(Some(app))
    }

    /// L'écran montré.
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
            Screen::Change => (
                "Changer la phrase",
                "Saisissez la phrase actuelle, puis la nouvelle. \
                 La clé de secours reste la même.",
            ),
            Screen::Renew => (
                "Nouvelle clé de secours",
                "L'ancienne clé ne vaudra plus rien. Saisissez votre phrase \
                 pour en obtenir une neuve.",
            ),
            Screen::Changed => (
                "Phrase changée",
                "Votre phrase est changée. La clé de secours reste la même.",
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
            Screen::Change => {
                let first = self.field(
                    ui,
                    "Phrase actuelle",
                    "Phrase actuelle",
                    Control::Secret,
                    true,
                )?;
                self.field(
                    ui,
                    "Nouvelle phrase",
                    "Nouvelle phrase",
                    Control::New,
                    false,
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
                    "Confirmer la nouvelle phrase",
                    "Confirmer la nouvelle phrase",
                    Control::Confirm,
                    false,
                )?;
                Some(first)
            }
            Screen::Renew => Some(self.field(
                ui,
                "Phrase actuelle",
                "Phrase actuelle",
                Control::Secret,
                true,
            )?),
            Screen::Changed => None,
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
            Screen::Note | Screen::Changed => (Control::Finish, "Terminer"),
            Screen::Change => (Control::Submit, "Changer la phrase"),
            Screen::Renew => (Control::Submit, "Obtenir une nouvelle clé"),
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
        if !matches!(self.screen, Screen::Note | Screen::Changed) {
            let name = if matches!(self.screen, Screen::Change | Screen::Renew) {
                "Annuler"
            } else {
                "Plus tard"
            };
            let later = Button::add(ui, row, name, ButtonKind::Normal, false)?;
            self.controls.push((later, Control::Later));
        }
        // « Vérification… » à côté des boutons : la place est réservée,
        // rien ne bouge quand il paraît.
        self.status = Some(Label::add(ui, row, " ", font::CORPS, Token::TexteDoux)?);
        let other = match self.screen {
            Screen::Phrase => Some("Utiliser la clé de secours"),
            Screen::Recovery => Some("Utiliser la phrase secrète"),
            Screen::Choose | Screen::Note | Screen::Change | Screen::Renew | Screen::Changed => {
                None
            }
        };
        if let Some(other) = other {
            let switch = Button::add(ui, root, other, ButtonKind::Normal, true)?;
            self.controls.push((switch, Control::Switch));
        }
        let focus = focus.or_else(|| (self.screen == Screen::Changed).then_some(main));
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
                Control::Secret | Control::New | Control::Confirm => {
                    SecretField::reveal(ui, id, self.shown);
                }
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
            Screen::Change => self.change(ui),
            Screen::Renew => {
                if self.secret_is_empty(ui, Control::Secret) {
                    let text = self.refusal(KeysError::WrongSecret);
                    self.say(ui, text);
                } else {
                    self.queue(ui, Job::Renew, "Vérification…");
                }
            }
            Screen::Note | Screen::Changed => {}
        }
    }

    /// La phrase d'un refus, pour l'écran montré : la clé de secours a la
    /// sienne.
    fn refusal(&self, e: KeysError) -> &'static str {
        if e == KeysError::WrongSecret && self.screen == Screen::Recovery {
            "Clé de secours incorrecte. Vérifiez les caractères saisis."
        } else if e == KeysError::WrongSecret
            && matches!(self.screen, Screen::Change | Screen::Renew)
        {
            "Phrase actuelle incorrecte. Essayez à nouveau."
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

    /// La phrase neuve : assez longue, confirmée, différente de l'actuelle.
    /// Un refus ne vide que la confirmation ; les deux autres champs restent
    /// pour qu'on corrige.
    fn change(&mut self, ui: &mut Ui<'static, 'static>) {
        if self.secret_is_empty(ui, Control::Secret) {
            let text = self.refusal(KeysError::WrongSecret);
            self.say(ui, text);
            return;
        }
        let letters = self
            .id_of(Control::New)
            .and_then(|id| ui.get::<SecretField>(id))
            .map_or(0, SecretField::chars);
        let same = self
            .id_of(Control::New)
            .zip(self.id_of(Control::Confirm))
            .is_some_and(|(a, b)| SecretField::same(ui, a, b));
        let unchanged = self
            .id_of(Control::Secret)
            .zip(self.id_of(Control::New))
            .is_some_and(|(a, b)| SecretField::same(ui, a, b));
        let (problem, back) = if letters < MIN_PHRASE {
            (Some("Choisissez au moins 8 caractères."), Control::New)
        } else if !same {
            (Some("Les deux phrases sont différentes."), Control::Confirm)
        } else if unchanged {
            (
                Some("La nouvelle phrase est la même que l'actuelle."),
                Control::New,
            )
        } else {
            (None, Control::New)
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
            None => self.queue(ui, Job::Change, "Changement de la phrase…"),
        }
    }

    /// Met la demande en attente et le dit.
    fn queue(&mut self, ui: &mut Ui<'static, 'static>, job: Job, text: &str) {
        if self.abandoned.is_some() {
            // Une demande précédente est encore en vol : pas de seconde.
            self.say(ui, KeysError::Busy.text());
            return;
        }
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
        for which in [Control::Secret, Control::New, Control::Confirm] {
            let mut gone = self.take(ui, which);
            wipe(&mut gone);
        }
    }

    /// Le tour qui suit l'image « Vérification… » : la demande part. Les
    /// secrets prêtés au service sont mis à zéro dès que `start` a rendu la
    /// main (le service a copié ce qu'il lui faut dans son message).
    fn run(&mut self, ui: &mut Ui<'static, 'static>, job: Job) {
        let started = match job {
            Job::Phrase | Job::Recovery => {
                let secret = self.wiped(ui, Control::Secret);
                let call = if job == Job::Phrase {
                    KeysCall::Unlock(&secret)
                } else {
                    KeysCall::UnlockWithRecovery(&secret)
                };
                self.keys.borrow_mut().start(call)
            }
            Job::Activate => {
                let first = self.wiped(ui, Control::Secret);
                let _second = self.wiped(ui, Control::Confirm);
                self.keys.borrow_mut().start(KeysCall::Activate(&first))
            }
            Job::Change => {
                let old = self.wiped(ui, Control::Secret);
                let new = self.wiped(ui, Control::New);
                let _confirm = self.wiped(ui, Control::Confirm);
                self.keys.borrow_mut().start(KeysCall::ChangePassphrase {
                    old: &old,
                    new: &new,
                })
            }
            Job::Renew => {
                let phrase = self.wiped(ui, Control::Secret);
                self.keys.borrow_mut().start(KeysCall::NewRecovery(&phrase))
            }
        };
        match started {
            Started::Done(result) => self.settle(ui, job, result),
            Started::Waiting => {
                // La demande est partie ; la fenêtre reste vivante, et la
                // réponse se relève par `tick`.
                self.waiting = Some(job);
                self.sent = self.clock.get();
                self.polling.set(true);
            }
        }
    }

    /// La réponse se fait trop attendre ? (L'heure de départ se prend au
    /// premier tour qui connaît l'heure.)
    fn late(&mut self) -> bool {
        let Some(now) = self.clock.get() else {
            return false;
        };
        let sent = *self.sent.get_or_insert(now);
        now.saturating_sub(sent) >= REPLY_DEADLINE_MS
    }

    /// Le service n'a pas répondu : la demande est tenue pour perdue. Le
    /// texte dit ce qui a pu se passer côté service, sans rien affirmer.
    fn give_up(&mut self, ui: &mut Ui<'static, 'static>, job: Job) {
        self.waiting = None;
        self.sent = None;
        // La réponse reste attendue (le service n'a ni identifiant ni
        // annulation) : relevée en silence, `polling` reste levé.
        self.abandoned = Some(job);
        if let Some(id) = self.status {
            set_label(ui, id, " ");
        }
        self.enable(ui, true);
        self.say(ui, Self::silence(job));
        self.focus_first(ui);
    }

    /// Une fenêtre de sécurité sur un volume qui vient de se fermer n'a plus
    /// de sens : elle se ferme (sauf si une clé neuve attend d'être notée ou
    /// si une demande est en vol, dont la réponse doit arriver).
    fn volume_closed_under_us(&self) -> bool {
        matches!(
            self.screen,
            Screen::Change | Screen::Renew | Screen::Changed
        ) && self.waiting.is_none()
            && self.job.is_none()
            && self.abandoned.is_none()
            && !self.confirming
            && !self.asks.contains(&ClientRequest::Close)
            && self
                .keys
                .try_borrow_mut()
                .is_ok_and(|mut k| k.state() != Ok(KeyState::Unlocked))
    }

    /// Ce que dit la fenêtre quand le service n'a pas répondu à temps.
    const fn silence(job: Job) -> &'static str {
        match job {
            Job::Renew => {
                "Le service n'a pas répondu. La clé de secours a peut-être changé : \
                 demandez-en une neuve avant de vous fier à l'ancienne."
            }
            Job::Change => {
                "Le service n'a pas répondu. La phrase a peut-être changé : essayez \
                 d'abord la nouvelle, puis l'ancienne."
            }
            Job::Activate => {
                "Le service n'a pas répondu. La protection a peut-être été posée sans \
                 que la clé de secours soit montrée : choisissez à nouveau une phrase \
                 pour en obtenir une neuve."
            }
            Job::Phrase | Job::Recovery => "Le service n'a pas répondu. Essayez à nouveau.",
        }
    }

    /// La réponse du service est là, tout de suite ou plus tard.
    fn settle(
        &mut self,
        ui: &mut Ui<'static, 'static>,
        job: Job,
        result: Result<KeysReply, KeysError>,
    ) {
        self.waiting = None;
        self.sent = None;
        self.polling.set(false);
        if let Some(id) = self.status {
            set_label(ui, id, " ");
        }
        match result {
            Ok(KeysReply::Done) if job == Job::Change => {
                // La confirmation est une fenêtre à sa propre hauteur : la
                // taille d'une fenêtre ne se donne qu'à son ouverture.
                self.secure.set(Screen::Changed);
                self.asks.push(ClientRequest::Launch(SECURITY));
                // Fermée seulement une fois la confirmation ouverte (le
                // lancement remet l'écran demandé) ; sinon, affichée ici.
                self.confirming = true;
                self.busy.set(true);
            }
            Ok(KeysReply::Done) => {
                // Le volume vient de s'ouvrir : les réglages se relisent.
                self.volume_opened();
                self.asks.push(ClientRequest::Close);
            }
            Ok(KeysReply::Recovery(key)) => {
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

    /// Le volume est ouvert : le service des réglages relit son fichier
    /// (il a démarré avant la phrase). Un refus ne gêne pas : les réglages
    /// restent en mémoire, et le panneau le dit.
    fn volume_opened(&mut self) {
        let Some(settings) = &self.settings else {
            return;
        };
        match settings.try_borrow_mut() {
            Ok(mut settings) => {
                let _ = settings.reload();
            }
            // Pris à cet instant : le bureau relira à son prochain tour.
            Err(_) => self.reload.set(true),
        }
    }

    /// La clé est notée : elle est effacée, et le volume s'ouvre (ou
    /// demande sa phrase s'il est resté fermé).
    fn finish(&mut self, ui: &mut Ui<'static, 'static>) {
        wipe(&mut self.key);
        let state = self.keys.borrow_mut().state();
        if state == Ok(KeyState::Unlocked) {
            self.volume_opened();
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
        if self.job.is_some() || self.waiting.is_some() {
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
        if self.job.is_some() || self.waiting.is_some() {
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
            (Control::Secret, ActionKind::Submitted) if self.screen == Screen::Change => {
                if let Some(id) = self.id_of(Control::New) {
                    let mut work = ui.default_work();
                    let _ = ui.set_focus(Some(id), true, &mut work);
                }
            }
            (Control::New, ActionKind::Submitted) => {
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
            (Control::Secret | Control::New | Control::Confirm, ActionKind::Changed) => {
                self.say(ui, " ");
            }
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
        if self.volume_closed_under_us() {
            self.asks.push(ClientRequest::Close);
            return true;
        }
        if self.confirming {
            self.confirming = false;
            self.busy.set(false);
            if self.secure.get() == Screen::Changed {
                // Le lancement a échoué : la confirmation s'affiche ici.
                self.screen = Screen::Changed;
                self.rebuild(ui);
            } else {
                self.asks.push(ClientRequest::Close);
            }
            return true;
        }
        if let Some(job) = self.abandoned
            && self.waiting.is_none()
        {
            let late = self.keys.borrow_mut().poll();
            if let Some(result) = late {
                // Rendue en retard : honorée si elle a réussi (volume ouvert,
                // clé neuve à noter), sinon jetée.
                self.abandoned = None;
                self.polling.set(false);
                if let Ok(reply) = result {
                    self.settle(ui, job, Ok(reply));
                }
                return true;
            }
            if self.job.is_none() {
                return false;
            }
        }
        if let Some(job) = self.waiting {
            // La réponse d'une demande partie : relevée sans attendre.
            let polled = self.keys.borrow_mut().poll();
            return match polled {
                Some(result) => {
                    self.settle(ui, job, result);
                    true
                }
                None if self.late() => {
                    self.give_up(ui, job);
                    true
                }
                None => false,
            };
        }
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
        // Une demande est partie : sa réponse (et son effet) ne se rappelle
        // pas ; la fenêtre attend qu'elle revienne.
        if self.waiting.is_some() {
            return false;
        }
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
        wake: Wake,
    }

    fn bench(keys: MemoryKeys) -> Bench {
        let keys = Rc::new(RefCell::new(keys));
        let mut root = Style::new(Layout::Stack(Axis::Vertical));
        root.gap = Space::M;
        let mut ui = Ui::new(fonts(), root).unwrap();
        let state = keys.borrow_mut().state().unwrap();
        let wake = Wake::default();
        let app = UnlockApp::open(&mut ui, keys.clone(), state, wake.clone(), None)
            .unwrap()
            .unwrap();
        Bench {
            ui,
            app,
            keys,
            wake,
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

    /// Un service qui répond plus tard : la fenêtre ne se fige pas. La
    /// demande part (les champs sont vides, les secrets à zéro), le bureau
    /// relève la réponse toutes les 50 ms, ni les champs ni la fermeture ne
    /// répondent d'ici là, puis le résultat paraît.
    #[test]
    fn a_slow_service_leaves_the_window_alive_and_the_answer_comes_later() {
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY).slow(3));
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        // Un tour : « Vérification… ». Le suivant : la demande part.
        assert!(!b.app.tick(&mut b.ui));
        assert!((b.wake.asking.get() > 0) && b.wake.polling.get() == 0);
        assert!(b.app.tick(&mut b.ui));
        assert_eq!(b.keys.borrow().waits(), 1, "partie sans attendre");
        assert!(
            (b.wake.polling.get() > 0) && b.wake.asking.get() == 0,
            "relevée toutes les 50 ms"
        );
        assert!(
            b.secret_is_empty(Control::Secret),
            "la phrase n'est plus là"
        );
        assert!(
            b.app
                .zeroed
                .borrow()
                .iter()
                .all(|z| z.iter().all(|c| *c == 0))
        );
        // D'ici la réponse : le clavier et la fermeture attendent.
        b.type_text("x");
        assert!(b.secret_is_empty(Control::Secret));
        assert!(!b.app.close(&mut b.ui), "la demande ne se rappelle pas");
        assert!(b.asked().is_empty());
        // Deux relevés sans réponse, le troisième la rend.
        assert!(!b.app.tick(&mut b.ui));
        assert!(!b.app.tick(&mut b.ui));
        assert!((b.wake.polling.get() > 0));
        assert!(b.app.tick(&mut b.ui), "l'image change à la réponse");
        assert!(b.wake.polling.get() == 0);
        assert_eq!(b.asked(), [ClientRequest::Close]);
        assert!(b.keys.borrow().is_unlocked());
    }

    fn said(b: &Bench) -> alloc::string::String {
        b.app
            .error
            .and_then(|id| b.ui.get::<Label>(id).map(Label::text))
            .map(|t| {
                alloc::string::String::from_utf8_lossy(b.ui.texts().get(t).unwrap_or(&[]))
                    .into_owned()
            })
            .unwrap_or_default()
    }

    /// Chaque fenêtre a sa part des réveils : fermer l'une ne coupe pas
    /// ceux de l'autre.
    #[test]
    fn closing_one_window_never_cuts_the_wake_ups_of_another() {
        let count: Count = Rc::default();
        let (a, b) = (Flag::new(count.clone()), Flag::new(count.clone()));
        a.set(true);
        a.set(true);
        b.set(true);
        assert_eq!(count.get(), 2, "une part par fenêtre, pas par appel");
        drop(a);
        assert_eq!(count.get(), 1, "l'autre veille encore");
        b.set(false);
        b.set(false);
        assert_eq!(count.get(), 0);
    }

    /// Deux dialogues sur le même bureau (Sécurité ouverte, puis phrase
    /// redemandée) : fermer le premier pendant que le second vérifie laisse
    /// le second relevé.
    #[test]
    fn a_window_closed_during_another_ones_check_leaves_that_check_polled() {
        let wake = Wake::default();
        let keys: Rc<RefCell<dyn Keys>> = Rc::new(RefCell::new(
            MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY).slow(5),
        ));
        let mut root = Style::new(Layout::Stack(Axis::Vertical));
        root.gap = Space::M;
        let mut ui = Ui::new(fonts(), root).unwrap();
        let first =
            UnlockApp::open_security(&mut ui, keys.clone(), Screen::Change, wake.clone(), None)
                .unwrap()
                .unwrap();
        let mut ui2 = Ui::new(fonts(), Style::new(Layout::Stack(Axis::Vertical))).unwrap();
        let mut second =
            UnlockApp::open_security(&mut ui2, keys, Screen::Renew, wake.clone(), None)
                .unwrap()
                .unwrap();
        second.waiting = Some(Job::Renew);
        second.polling.set(true);
        assert_eq!(wake.polling.get(), 1);
        drop(first);
        assert_eq!(wake.polling.get(), 1, "la vérification reste relevée");
    }

    /// Une réponse qui n'arrive jamais : au bout du délai la demande est
    /// tenue pour perdue, la fenêtre se ferme à nouveau, le bureau cesse de
    /// se réveiller, et pour une clé de secours neuve le texte dit que
    /// l'ancienne a pu cesser de valoir.
    #[test]
    fn a_reply_that_never_comes_ends_at_the_deadline_and_says_what_may_have_changed() {
        let mut b = security(
            MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY).slow(u32::MAX),
            Screen::Renew,
        );
        b.wake.clock.set(Some(1_000));
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.settle();
        assert!(b.wake.polling.get() > 0, "la demande est partie");
        assert!(!b.app.close(&mut b.ui));
        b.wake.clock.set(Some(1_000 + REPLY_DEADLINE_MS - 1));
        assert!(!b.app.tick(&mut b.ui), "pas encore");
        assert!(!b.app.close(&mut b.ui));
        b.wake.clock.set(Some(1_000 + REPLY_DEADLINE_MS));
        assert!(b.app.tick(&mut b.ui), "l'image change");
        assert!(b.wake.polling.get() > 0, "relevée en silence");
        let text = said(&b);
        assert!(
            text.contains("peut-être changé") && text.contains("neuve"),
            "{text}"
        );
        assert!(b.app.close(&mut b.ui), "la fenêtre se ferme à nouveau");
    }

    /// Pour la phrase aussi : jamais une fenêtre prise sans fin.
    #[test]
    fn a_change_that_gets_no_reply_says_the_phrase_may_have_changed() {
        let mut b = security(
            MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY).slow(u32::MAX),
            Screen::Change,
        );
        b.wake.clock.set(Some(5));
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.type_text("une phrase neuve");
        b.key(Key::Enter);
        b.type_text("une phrase neuve");
        b.key(Key::Enter);
        b.settle();
        assert!(b.wake.polling.get() > 0);
        b.wake.clock.set(Some(5 + REPLY_DEADLINE_MS));
        assert!(b.app.tick(&mut b.ui));
        assert!(said(&b).contains("peut-être changé"), "{}", said(&b));
        assert!(b.app.close(&mut b.ui));
    }

    /// Chaque refus d'un changement de phrase dit son propre motif, sans
    /// appel au service.
    #[test]
    fn each_refusal_of_a_phrase_change_says_its_own_reason() {
        for (new, confirm, words) in [
            ("court", "court", "au moins 8"),
            ("une phrase neuve", "une autre phrase", "différentes"),
            ("pierre à feu", "pierre à feu", "la même que l'actuelle"),
        ] {
            let mut b = security(
                MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY),
                Screen::Change,
            );
            b.type_text("pierre à feu");
            b.key(Key::Enter);
            b.type_text(new);
            b.key(Key::Enter);
            b.type_text(confirm);
            b.key(Key::Enter);
            b.settle();
            let text = said(&b);
            assert!(text.contains(words), "{new:?} : {text}");
            assert_eq!(b.app.screen(), Screen::Change);
            assert!(b.keys.borrow().phrase_is("pierre à feu"));
            assert_eq!(b.keys.borrow().misses(), 0, "aucun appel");
        }
    }

    /// Des réglages pris au moment où le volume s'ouvre ne sont pas oubliés :
    /// le bureau est prié de les relire à son tour suivant.
    #[test]
    fn settings_busy_when_the_volume_opens_are_reloaded_later() {
        use jaspe_reglages::{Error, Keeping, Value};
        struct Counting(Rc<Cell<u32>>);
        impl Settings for Counting {
            fn get(&mut self, _: &str) -> Result<Value, Error> {
                Err(Error::Malformed)
            }
            fn set(&mut self, _: &str, _: &Value) -> Result<(), Error> {
                Ok(())
            }
            fn reset(&mut self, _: &str) -> Result<(), Error> {
                Ok(())
            }
            fn subscribe(&mut self, _: &str) -> Result<u32, Error> {
                Ok(0)
            }
            fn changes(
                &mut self,
                _: u32,
                _: &mut Vec<(alloc::string::String, Value)>,
            ) -> Result<(), Error> {
                Ok(())
            }
            fn keeping(&mut self) -> Result<Keeping, Error> {
                Ok(Keeping::Disk)
            }
            fn reload(&mut self) -> Result<Keeping, Error> {
                self.0.set(self.0.get().saturating_add(1));
                Ok(Keeping::Disk)
            }
        }
        let reloads = Rc::new(Cell::new(0));
        let settings: Rc<RefCell<dyn Settings>> = Rc::new(RefCell::new(Counting(reloads.clone())));
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY));
        b.app.settings = Some(settings.clone());
        // Libre : relus tout de suite.
        b.app.volume_opened();
        assert_eq!((reloads.get(), b.wake.reload.get()), (1, false));
        // Pris : rien ne se perd, la relecture est demandée au bureau.
        let held = settings.borrow_mut();
        b.app.volume_opened();
        drop(held);
        assert_eq!((reloads.get(), b.wake.reload.get()), (1, true));
    }

    /// Après l'échéance la demande reste en vol : on la relève en silence,
    /// aucun nouveau `start` ne part tant qu'elle n'est pas rendue, et une
    /// clé de secours neuve rendue tard est montrée (la jeter laisserait
    /// sans clé valide connue).
    #[test]
    fn an_abandoned_request_blocks_new_ones_and_a_late_recovery_key_is_shown() {
        let mut b = security(
            MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY).slow(20),
            Screen::Renew,
        );
        b.wake.clock.set(Some(1_000));
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.settle();
        b.wake.clock.set(Some(1_000 + REPLY_DEADLINE_MS));
        assert!(b.app.tick(&mut b.ui), "échéance");
        assert!(said(&b).contains("peut-être changé"));
        assert!(b.wake.polling.get() > 0, "relevée en silence");
        // Une nouvelle demande est refusée, sans appel au service.
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.settle();
        assert_eq!(b.keys.borrow().waits(), 1, "aucun nouveau start");
        assert!(said(&b).contains("précédente"), "{}", said(&b));
        // La réponse tardive arrive : la clé neuve est montrée.
        for _ in 0..25 {
            b.app.tick(&mut b.ui);
        }
        assert_eq!(b.app.screen(), Screen::Note);
        let fresh: Vec<u8> = b.keys.borrow().recovery_text().to_vec();
        assert_eq!(b.app.key, fresh);
        assert_eq!(b.wake.polling.get(), 0);
    }

    /// Une réponse tardive d'une autre sorte est honorée si elle a réussi
    /// (le volume s'ouvre), jetée sinon, et la voie est libre ensuite.
    #[test]
    fn a_late_refusal_is_dropped_and_new_requests_are_allowed_again() {
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY).slow(20));
        b.wake.clock.set(Some(10));
        b.type_text("pierre à fer");
        b.key(Key::Enter);
        b.settle();
        b.wake.clock.set(Some(10 + REPLY_DEADLINE_MS));
        assert!(b.app.tick(&mut b.ui));
        for _ in 0..25 {
            b.app.tick(&mut b.ui);
        }
        assert_eq!(b.wake.polling.get(), 0, "rendue, plus relevée");
        assert!(b.asked().is_empty(), "un refus tardif ne ferme rien");
        // Le service est libre : un nouvel essai part.
        b.keys.borrow_mut().set_delay(0);
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.settle();
        assert!(b.keys.borrow().is_unlocked());
    }

    /// Le service refuse un `start` quand une réponse est en vol.
    #[test]
    fn the_service_refuses_a_start_while_an_answer_is_in_flight() {
        let mut keys = MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY).slow(5);
        assert!(matches!(
            keys.start(KeysCall::Unlock("pierre à fer".as_bytes())),
            Started::Waiting
        ));
        assert!(matches!(
            keys.start(KeysCall::Unlock("pierre à feu".as_bytes())),
            Started::Done(Err(KeysError::Busy))
        ));
        assert!(!keys.is_unlocked(), "la seconde demande n'a rien fait");
    }

    /// Le changement de phrase ne ferme la fenêtre qu'une fois la
    /// confirmation ouverte ; si elle ne s'ouvre pas, elle s'affiche ici.
    #[test]
    fn the_change_window_closes_only_once_the_confirmation_is_open() {
        let change = |b: &mut Bench| {
            b.type_text("pierre à feu");
            b.key(Key::Enter);
            b.type_text("une phrase neuve");
            b.key(Key::Enter);
            b.type_text("une phrase neuve");
            b.key(Key::Enter);
            // Un tour montre « Vérification… », le suivant appelle le service.
            b.app.tick(&mut b.ui);
            b.app.tick(&mut b.ui);
        };
        // La confirmation s'ouvre (le lancement remet l'écran demandé).
        let mut b = security(
            MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY),
            Screen::Change,
        );
        change(&mut b);
        assert_eq!(b.asked(), [ClientRequest::Launch(SECURITY)]);
        assert_eq!(b.app.screen(), Screen::Change, "pas encore fermée");
        b.wake.secure.set(Screen::Change);
        assert!(b.app.tick(&mut b.ui));
        assert_eq!(b.asked(), [ClientRequest::Close]);
        // Le lancement échoue (trop de fenêtres) : la confirmation est ici.
        let mut b = security(
            MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY),
            Screen::Change,
        );
        change(&mut b);
        assert_eq!(b.asked(), [ClientRequest::Launch(SECURITY)]);
        assert!(b.app.tick(&mut b.ui), "l'écran change");
        assert_eq!(b.app.screen(), Screen::Changed);
        assert!(b.asked().is_empty(), "rien ne se ferme sans confirmation");
    }

    /// Les chemins qui lâchent un champ ou une fenêtre sans `hush` : la
    /// bascule phrase ↔ clé de secours (reconstruction) et la fenêtre
    /// détruite après un volume refermé dessous. La phrase montrée est
    /// effacée du magasin de textes dans les deux (deux effacements voient le
    /// motif : le tampon du champ et le texte du magasin).
    #[test]
    fn a_shown_phrase_is_wiped_when_the_window_switches_screen_or_is_dropped() {
        const MOTIF: &str = "MOTIF-DISTINCTIF";
        let shown = |b: &mut Bench| {
            b.type_text(MOTIF);
            let show = b.app.id_of(Control::Show).unwrap();
            b.app.action(
                &mut b.ui,
                Action {
                    id: show,
                    kind: ActionKind::Activated,
                },
            );
            let mut work = b.ui.default_work();
            b.ui.frame(Size::new(WIDTH, 400), &mut work).unwrap();
        };
        // Bascule : la phrase montrée n'est plus là, rien ne l'a « prise ».
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY));
        shown(&mut b);
        jaspe_wipe::witness::reset();
        let switch = b.app.id_of(Control::Switch).unwrap();
        b.app.action(
            &mut b.ui,
            Action {
                id: switch,
                kind: ActionKind::Activated,
            },
        );
        assert!(
            jaspe_wipe::witness::count(MOTIF.as_bytes()) >= 2,
            "bascule : {}",
            jaspe_wipe::witness::count(MOTIF.as_bytes())
        );
        // Volume refermé sous « Sécurité » : la fenêtre se ferme sans `hush`,
        // puis la session détruit l'application et son interface.
        let mut b = security(
            MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY),
            Screen::Change,
        );
        shown(&mut b);
        b.keys.borrow_mut().lock().unwrap();
        assert!(b.app.tick(&mut b.ui));
        assert_eq!(b.asked(), [ClientRequest::Close]);
        jaspe_wipe::witness::reset();
        drop(b);
        assert!(
            jaspe_wipe::witness::count(MOTIF.as_bytes()) >= 2,
            "fermeture : {}",
            jaspe_wipe::witness::count(MOTIF.as_bytes())
        );
    }

    /// Le volume se verrouille pendant que « Sécurité » est ouverte : la
    /// fenêtre n'a plus de sens, elle se ferme.
    #[test]
    fn the_security_window_closes_when_the_volume_gets_locked() {
        let mut b = security(
            MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY),
            Screen::Change,
        );
        assert!(!b.app.tick(&mut b.ui));
        assert!(b.asked().is_empty());
        b.keys.borrow_mut().lock().unwrap();
        assert!(b.app.tick(&mut b.ui));
        assert_eq!(b.asked(), [ClientRequest::Close]);
    }

    /// Une phrase fausse, service lent : le refus arrive à son tour, les
    /// champs reviennent et on peut recommencer.
    #[test]
    fn a_slow_refusal_gives_the_fields_back() {
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY).slow(2));
        b.type_text("pierre à fer");
        b.key(Key::Enter);
        for _ in 0..2 {
            b.app.tick(&mut b.ui);
        }
        assert!((b.wake.polling.get() > 0));
        assert!(!b.app.tick(&mut b.ui));
        assert!(b.app.tick(&mut b.ui));
        assert!(b.wake.polling.get() == 0);
        assert!(b.asked().is_empty(), "rien ne se ferme sur un refus");
        b.type_text("pierre à feu");
        assert!(!b.secret_is_empty(Control::Secret), "les champs ont repris");
    }

    fn security(keys: MemoryKeys, screen: Screen) -> Bench {
        let keys = Rc::new(RefCell::new(keys));
        let mut root = Style::new(Layout::Stack(Axis::Vertical));
        root.gap = Space::M;
        let mut ui = Ui::new(fonts(), root).unwrap();
        let wake = Wake::default();
        let app = UnlockApp::open_security(&mut ui, keys.clone(), screen, wake.clone(), None)
            .unwrap()
            .expect("un volume ouvert");
        Bench {
            ui,
            app,
            keys,
            wake,
        }
    }

    /// « Sécurité » ne s'ouvre que sur un volume ouvert.
    #[test]
    fn the_security_dialogs_open_only_on_an_unlocked_volume() {
        for keys in [
            MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY),
            MemoryKeys::clear(),
        ] {
            let keys: Rc<RefCell<dyn Keys>> = Rc::new(RefCell::new(keys));
            let mut root = Style::new(Layout::Stack(Axis::Vertical));
            root.gap = Space::M;
            let mut ui = Ui::new(fonts(), root).unwrap();
            assert!(
                UnlockApp::open_security(&mut ui, keys, Screen::Change, Wake::default(), None)
                    .unwrap()
                    .is_none()
            );
        }
    }

    /// Changer la phrase : trois champs, au clavier ; chaque refus dit
    /// pourquoi sans rien changer ; la phrase change, la clé de secours
    /// reste ; tous les tampons sont à zéro.
    #[test]
    fn changing_the_phrase_checks_both_phrases_and_leaves_nothing_behind() {
        let mut b = security(
            MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY),
            Screen::Change,
        );
        // Actuelle fausse : refusée, les trois champs vidés ou gardés comme
        // pour le déverrouillage, la phrase du service intacte.
        b.type_text("pierre à fer");
        b.key(Key::Enter);
        b.type_text("une phrase neuve");
        b.key(Key::Enter);
        b.type_text("une phrase neuve");
        b.key(Key::Enter);
        b.settle();
        assert!(b.keys.borrow().phrase_is("pierre à feu"));
        assert_eq!(b.keys.borrow().misses(), 1);
        assert_eq!(b.app.screen(), Screen::Change);
        assert!(b.asked().is_empty());
        // Trop courte, puis différente : refus sans appel.
        let mut b = security(
            MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY),
            Screen::Change,
        );
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.type_text("court");
        b.key(Key::Enter);
        b.type_text("court");
        b.key(Key::Enter);
        b.settle();
        assert!(b.keys.borrow().phrase_is("pierre à feu"));
        assert_eq!(
            b.keys.borrow().misses(),
            0,
            "pas d'appel pour une phrase courte"
        );
        assert_eq!(b.app.screen(), Screen::Change);
        // La bonne : la phrase change, la clé de secours reste, l'écran le dit.
        let mut b = security(
            MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY),
            Screen::Change,
        );
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.type_text("une phrase neuve");
        b.key(Key::Enter);
        b.type_text("une autre phrase");
        b.key(Key::Enter);
        b.settle();
        assert!(
            b.keys.borrow().phrase_is("pierre à feu"),
            "confirmation différente"
        );
        assert!(
            b.secret_is_empty(Control::Confirm),
            "la confirmation seule est vidée"
        );
        b.type_text("une phrase neuve");
        b.key(Key::Enter);
        b.settle();
        assert!(b.keys.borrow().phrase_is("une phrase neuve"));
        assert_eq!(b.keys.borrow().recovery_text(), SAMPLE_RECOVERY.as_bytes());
        // La confirmation est une fenêtre neuve à sa hauteur, la fenêtre de
        // saisie se ferme (sa taille ne se donne qu'à l'ouverture).
        assert_eq!(b.asked(), [ClientRequest::Launch(SECURITY)]);
        assert_eq!(b.wake.secure.get(), Screen::Changed);
        // Rien de ce qui a été tapé ne reste : chaque tampon est à zéro.
        let seen = b.app.zeroed.borrow().clone();
        assert!(!seen.is_empty());
        assert!(seen.iter().all(|z| z.iter().all(|c| *c == 0)));
        // La fenêtre suivante dit que c'est fait, et se ferme sur « Terminer ».
        let mut next = security(
            MemoryKeys::unlocked("une phrase neuve", SAMPLE_RECOVERY),
            Screen::Changed,
        );
        assert_eq!(next.app.screen(), Screen::Changed);
        next.app.finish(&mut next.ui);
        assert_eq!(next.asked(), [ClientRequest::Close]);
    }

    /// Clé de secours neuve : la phrase d'abord ; la clé paraît une fois,
    /// l'ancienne ne vaut plus ; la fenêtre ne se ferme pas avant qu'on l'ait
    /// notée.
    #[test]
    fn a_new_recovery_key_needs_the_phrase_and_is_shown_once() {
        let mut b = security(
            MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY),
            Screen::Renew,
        );
        b.type_text("pierre à fer");
        b.key(Key::Enter);
        b.settle();
        assert_eq!(
            b.app.screen(),
            Screen::Renew,
            "phrase fausse : rien de neuf"
        );
        assert_eq!(b.keys.borrow().recovery_text(), SAMPLE_RECOVERY.as_bytes());
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.settle();
        assert_eq!(b.app.screen(), Screen::Note);
        let fresh: Vec<u8> = b.keys.borrow().recovery_text().to_vec();
        assert_ne!(fresh, SAMPLE_RECOVERY.as_bytes(), "l'ancienne ne vaut plus");
        assert_eq!(b.app.key, fresh);
        assert!(!b.app.close(&mut b.ui), "pas avant de l'avoir notée");
        let toggle = b.app.id_of(Control::Noted).unwrap();
        b.app.action(
            &mut b.ui,
            Action {
                id: toggle,
                kind: ActionKind::Toggled(true),
            },
        );
        b.app.finish(&mut b.ui);
        assert_eq!(b.asked(), [ClientRequest::Close]);
        assert!(b.app.key.is_empty(), "la clé est effacée");
    }

    /// Hauteur du contenu d'un écran, à la largeur de la fenêtre.
    fn content_height(b: &mut Bench, screen: Screen) -> u32 {
        b.app.screen = screen;
        b.app.key = SAMPLE_RECOVERY.as_bytes().to_vec();
        b.app.rebuild(&mut b.ui);
        let mut work = b.ui.default_work();
        b.ui.frame(Size::new(WIDTH, 2000), &mut work).unwrap();
        let kids: Vec<WidgetId> = b.ui.children(b.ui.root()).collect();
        kids.iter()
            .filter_map(|k| b.ui.rect(*k))
            .map(|r| u32::try_from(r.y1()).unwrap())
            .max()
            .unwrap()
    }

    /// La fenêtre s'ouvre à la hauteur de son contenu : tout y tient (marge
    /// du bas comprise), et pas beaucoup de vide en dessous. Un essai par
    /// écran (la mise en page de chacun est lente sous Miri) : ensemble ils
    /// les couvrent tous.
    fn fits(screen: Screen) {
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY));
        let content = content_height(&mut b, screen);
        let (size, min) = screen.sizes();
        // Contenu, marge du bas comprise.
        let needed = content.saturating_add(24);
        assert!(
            needed <= size.height,
            "{screen:?} : contenu {content} pour {}",
            size.height
        );
        // Pas de grand vide, sauf « Renew » : la clé de secours (écran « Note ») prend
        // sa fenêtre et ne peut pas passer dans une autre, un secret ne se confie pas.
        let follows_taller = screen == Screen::Renew;
        let spare = size.height.saturating_sub(needed);
        assert!(
            follows_taller || spare <= 24,
            "{screen:?} : {spare} px de vide"
        );
        assert!(min.height < size.height && min.width <= size.width);
    }

    #[test]
    fn the_phrase_screen_opens_at_the_height_of_its_content() {
        fits(Screen::Phrase);
    }

    #[test]
    fn the_recovery_screen_opens_at_the_height_of_its_content() {
        fits(Screen::Recovery);
    }

    #[test]
    fn the_choose_screen_opens_at_the_height_of_its_content() {
        fits(Screen::Choose);
    }

    #[test]
    fn the_note_screen_opens_at_the_height_of_its_content() {
        fits(Screen::Note);
    }

    #[test]
    fn the_change_screen_opens_at_the_height_of_its_content() {
        fits(Screen::Change);
    }

    #[test]
    fn the_renew_screen_opens_at_the_height_of_its_content() {
        fits(Screen::Renew);
    }

    #[test]
    fn the_changed_screen_opens_at_the_height_of_its_content() {
        fits(Screen::Changed);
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
        // Pas d'aléa : la machine ne peut pas tirer de clé, rien n'a bougé
        // (même début que `FilesError::NoEntropy`, qui finit par « rien n'a
        // été écrit » : ici rien n'a été changé).
        assert_eq!(
            KeysError::NoEntropy.text(),
            "Cette machine ne peut pas tirer de hasard pour l'instant : rien n'a été changé."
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
        assert!((b.wake.asking.get() > 0));
        assert_eq!(b.keys.borrow().misses(), 0);
        assert!(!b.secret_is_empty(Control::Secret));
        assert!(b.app.input(&mut b.ui, Input::Text('x')));
        assert!(!b.app.tick(&mut b.ui), "le premier tour arme");
        assert_eq!(b.keys.borrow().misses(), 0);
        b.settle();
        assert!(b.wake.asking.get() == 0);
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
        assert!(b.wake.asking.get() == 0);
        assert!(b.secret_is_empty(Control::Confirm));
        b.type_text("court");
        assert!(
            !b.secret_is_empty(Control::Confirm),
            "le focus a changé de champ"
        );
        // Sans la case, rien ne part.
        b.key(Key::Enter);
        assert!(b.wake.asking.get() == 0);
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
        assert!(b.wake.asking.get() == 0);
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
