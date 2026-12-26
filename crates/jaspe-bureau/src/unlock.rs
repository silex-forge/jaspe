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
//! La fenêtre ne garde rien qui compte : la demande en vol, le verrou et
//! l'issue à lire vivent dans le [`Vault`] de la session.

use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell, RefMut};

use jaspe_desktop::ClientRequest;
use jaspe_desktop::Exposure;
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

use crate::apps::{App, SECURITY, UNLOCK};
use crate::guide::{Level, Levels};
use crate::keys::{KeyState, Keys, KeysCall, KeysError, Outcome};
use crate::monitor::Clock;
use crate::vault::{Answer, Job, Notice, Settled, Vault, View};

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
    /// La clé de secours à noter, et ce que le disque en a fait.
    Note(Outcome),
    /// Volume ouvert : changer la phrase (actuelle, nouvelle, confirmation).
    #[default]
    Change,
    /// Volume ouvert : la phrase, pour obtenir une clé de secours neuve.
    Renew,
    /// La phrase a été changée, ou le disque ne l'a pas confirmé.
    Changed(Outcome),
    /// Une clé de secours a peut-être été tirée, sans qu'on puisse la montrer.
    NoKey,
    /// Verrouillage demandé sur un volume sans protection : rien n'a été fait.
    Unprotected,
}

/// Le corps de [`Screen::Unprotected`].
const UNPROTECTED: Levels<&str> = Levels {
    novice: "Ce volume n'est pas protégé : rien n'est chiffré. Toute personne devant \
             cette machine peut lire vos fichiers. Ne la laissez pas sans surveillance.",
    intermediate: "Ce volume n'est pas protégé : rien n'est chiffré. \
                   Vos fenêtres et vos programmes restent ouverts.",
    expert: "Ce volume n'est pas protégé : rien n'est chiffré. \
             Aucune clé à oublier, aucun shell fermé.",
};

/// Ce que devient une clé affichée si l'on verrouille avant de l'avoir notée.
const COMES_BACK: Levels<&str> = Levels {
    novice: "Notez-la maintenant. Si vous verrouillez avant, elle reviendra après \
             votre phrase, tant que vous n'avez pas choisi « Terminer ». \
             Éteindre la machine la perd.",
    intermediate: "Notez-la : elle reviendra après votre phrase tant que vous n'avez \
                   pas choisi « Terminer ». Éteindre la machine la perd.",
    expert: "Cachée au verrouillage, rendue après la phrase jusqu'à « Terminer ». \
             En mémoire seulement : perdue à l'arrêt.",
};

impl Screen {
    /// L'écran qui montre `notice`.
    const fn of(notice: &Notice) -> Self {
        match notice {
            Notice::Changed(outcome) => Self::Changed(*outcome),
            Notice::Key(_, outcome) => Self::Note(*outcome),
            Notice::NoKey => Self::NoKey,
        }
    }

    /// Une issue, que seul « Terminer » referme.
    const fn is_notice(self) -> bool {
        matches!(self, Self::Note(_) | Self::Changed(_) | Self::NoKey)
    }

    /// Zone cliente demandée et plus petite zone acceptée : la fenêtre
    /// s'ouvre à la hauteur de son contenu (le `Shell` donne la taille à
    /// l'ouverture, pas après). Deux écrans qui se suivent dans la même
    /// fenêtre prennent la hauteur du plus haut.
    pub(crate) const fn sizes(self) -> (Size, Size) {
        let height = match self {
            Self::Phrase | Self::Recovery => 248_u32,
            // La même fenêtre passe de l'un à l'autre.
            Self::Change | Self::Renew => 352,
            Self::Note(Outcome::Settled) => 392,
            Self::Note(_) => 412,
            Self::Choose => 384,
            Self::Changed(Outcome::Settled) => 168,
            Self::Changed(_) | Self::NoKey => 188,
            Self::Unprotected => 208,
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

/// Le dialogue.
pub(crate) struct UnlockApp {
    keys: Rc<RefCell<dyn Keys>>,
    /// Un essai a été demandé depuis le dernier tour du bureau : sans horloge,
    /// ce tour n'avance pas le compteur de secours (une touche tenue ne use
    /// pas le délai).
    attempted: bool,
    screen: Screen,
    controls: Vec<(WidgetId, Control)>,
    /// La phrase d'erreur (ou une ligne vide).
    error: Option<WidgetId>,
    /// Le dernier champ qui a eu le clavier, et s'il était montré.
    last: Option<(WidgetId, bool)>,
    /// Les lignes qui la montrent.
    key_lines: Vec<WidgetId>,
    asks: Vec<ClientRequest>,
    /// La demande en attente, et si l'image qui le dit a déjà été
    /// montrée (un tour du bureau de plus avant l'appel).
    job: Option<Job>,
    armed: bool,
    /// Sa demande est partie, la réponse n'est pas encore là : la fenêtre
    /// reste vivante, mais ne sait plus que verrouiller.
    waiting: bool,
    /// Le magasin de réglages : relu quand le volume s'ouvre (il pouvait
    /// démarrer avant la phrase, fichier illisible).
    settings: Option<Rc<RefCell<dyn Settings>>>,
    wake: Wake,
    /// Son numéro auprès du coffre.
    owner: u32,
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

/// Le service n'a ni répondu ni abandonné : aucune autre demande ne part.
/// Une seule ligne, comme le suivant : la fenêtre a la hauteur d'une.
const STUCK: &str = "Le service n'a pas répondu. Patientez ; si cela dure, redémarrez.";

/// Une autre fenêtre montre une clé neuve, ou l'issue d'un changement.
const UNREAD: &str = "Terminez d'abord la fenêtre qui montre le changement précédent.";

/// Le service a refusé de verrouiller, puis d'ouvrir : le bureau reste fermé.
const DEAD_END: &str = "Le service refuse de verrouiller et d'ouvrir. Redémarrez la machine.";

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
    /// Le verrou, la demande en vol et l'issue à lire.
    pub(crate) vault: Rc<RefCell<Vault>>,
    /// L'heure du bureau, posée à chaque tour.
    pub(crate) clock: Clock,
    /// Le niveau de maîtrise réglé.
    pub(crate) level: Rc<Cell<Level>>,
    /// L'écran que « Réglages › Sécurité » demande au dialogue « Sécurité ».
    pub(crate) secure: Rc<Cell<Screen>>,
    /// Les réglages n'ont pas pu se relire à l'ouverture du volume (ils
    /// étaient pris) : le bureau réessaie à son tour suivant.
    pub(crate) reload: Rc<Cell<bool>>,
    /// Demander la phrase au prochain tour du bureau.
    pub(crate) prompt: Rc<Cell<bool>>,
    /// L'arrêt est confirmé, clé neuve non notée comprise : sa fenêtre ne le
    /// retient plus. Vrai le temps de consulter les fenêtres.
    pub(crate) leaving: Rc<Cell<bool>>,
    /// Reposer la question de l'arrêt au prochain tour du bureau : ce qu'elle
    /// disait d'une clé neuve n'est plus vrai.
    pub(crate) ask_again: Rc<Cell<bool>>,
    /// Phrases (ou clés de secours) fausses de suite : au bureau, pas à la
    /// fenêtre, pour que fermer et rouvrir la fenêtre ne remette rien à
    /// zéro. Une réussite le remet à zéro.
    pub(crate) misses: Rc<Cell<u32>>,
    /// Avant cette heure (ms du bureau), aucun nouvel essai ne part.
    /// `None` : pas de délai en cours (ou heure inconnue).
    pub(crate) retry_at: Rc<Cell<Option<u64>>>,
    /// Dernière heure connue pour compter le délai : la plus grande heure lue
    /// (jamais en arrière) ; horloge illisible, elle avance de
    /// [`FALLBACK_STEP_MS`] à chaque tour du bureau sans essai ni touche, comme
    /// le compteur de secours du service des clés, si bien qu'une attente finit
    /// toujours (et qu'une touche tenue ne l'use pas ; un mouvement du pointeur
    /// l'avance).
    pub(crate) seen: Rc<Cell<u64>>,
}

impl Wake {
    /// L'heure du délai, et si elle a été lue. Horloge illisible, le compteur
    /// de secours (qui n'avance qu'aux tours du bureau sans essai, voir
    /// [`UnlockApp::tick`]) en tient lieu : une entrée ne l'avance jamais.
    fn delay_now(&self) -> (u64, bool) {
        match self.clock.get() {
            Some(read) => {
                self.seen.set(self.seen.get().max(read));
                (self.seen.get(), true)
            }
            None => (self.seen.get(), false),
        }
    }

    /// Une réponse du service est arrivée, d'une fenêtre encore là ou non :
    /// un échec allonge le délai, une réussite le remet à zéro ; un volume
    /// ouvert fait relire les réglages (ils ont démarré avant la phrase).
    pub(crate) fn settled(&self, settled: Settled, settings: Option<&Rc<RefCell<dyn Settings>>>) {
        if guesses(settled.job) {
            match settled.result {
                Ok(()) => {
                    self.misses.set(0);
                    self.retry_at.set(None);
                }
                Err(KeysError::WrongSecret) => {
                    let misses = self.misses.get().saturating_add(1);
                    self.misses.set(misses);
                    // Horloge illisible : le délai maximal, jamais aucun.
                    let (now, read) = self.delay_now();
                    let delay = if read {
                        retry_delay_ms(misses)
                    } else {
                        DELAY_MAX_MS
                    };
                    self.retry_at
                        .set((delay > 0).then(|| now.saturating_add(delay)));
                }
                Err(_) => {}
            }
        }
        if let Some(settings) = settings.filter(|_| settled.opened) {
            match settings.try_borrow_mut() {
                // Un refus ne gêne pas : les réglages restent en mémoire, et
                // le panneau le dit.
                Ok(mut settings) => {
                    let _ = settings.reload();
                }
                // Pris à cet instant : le bureau relira à son prochain tour.
                Err(_) => self.reload.set(true),
            }
        }
    }
}

/// Délai maximal (ms) entre deux essais.
const DELAY_MAX_MS: u64 = 30_000;
/// Avance du compteur de secours à chaque tour du bureau sans essai, horloge illisible (ms).
const FALLBACK_STEP_MS: u64 = 100;

/// Délai (ms) avant le prochain essai après `misses` échecs de suite : aucun
/// avant le premier essai, puis une seconde après le premier échec, doublée à
/// chaque échec, au plus trente secondes — le calendrier de `pause_after` du
/// service des clés de l'assemblage. Il freine la frappe devant la fenêtre ;
/// il ne protège pas d'un appelant direct du service des clés (celui-ci a
/// le sien).
pub(crate) const fn retry_delay_ms(misses: u32) -> u64 {
    match misses.checked_sub(1) {
        None => 0,
        Some(n) if n >= 5 => DELAY_MAX_MS,
        Some(n) => 1_000 << n,
    }
}

/// Les demandes qui devinent un secret (les autres n'ont rien à deviner).
const fn guesses(job: Job) -> bool {
    matches!(job, Job::Phrase | Job::Recovery | Job::Renew | Job::Change)
}

/// Au bout de ce délai (ms) sans réponse du service des clés, la demande
/// est tenue pour perdue, sauf avis du service ([`Keys::deadline`]). Argon2id sur 64 Mio prend de l'ordre de la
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
        if let Ok(mut vault) = self.wake.vault.try_borrow_mut() {
            vault.leave(self.owner);
        }
    }
}

/// Les groupes de la clé de secours, quatre par ligne.
/// Sans copie : rien à effacer si la mise en page échoue.
fn key_rows(key: &[u8]) -> Vec<Vec<&[u8]>> {
    let groups: Vec<&[u8]> = key.split(|b| *b == b'-').collect();
    groups.chunks(4).map(<[&[u8]]>::to_vec).collect()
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
        let owner = wake.vault.borrow_mut().owner();
        let mut app = Self {
            keys,
            screen,
            controls: Vec::new(),
            error: None,
            last: None,
            key_lines: Vec::new(),
            asks: Vec::new(),
            job: None,
            armed: false,
            waiting: false,
            settings,
            busy: Flag::new(Rc::clone(&wake.asking)),
            owner,
            wake,
            attempted: false,
            status: None,
            understood: false,
            #[cfg(test)]
            zeroed: Rc::default(),
        };
        app.build(ui)?;
        Ok(Some(app))
    }

    /// Le dialogue de « Sécurité » : l'issue que personne n'a encore lue,
    /// volume ouvert ou non ; sinon l'écran `ask` (changer la phrase, clé de
    /// secours neuve) sur un volume **ouvert**. `None` : rien à montrer.
    pub(crate) fn open_security(
        ui: &mut Ui<'static, 'static>,
        keys: Rc<RefCell<dyn Keys>>,
        ask: Screen,
        wake: Wake,
        settings: Option<Rc<RefCell<dyn Settings>>>,
    ) -> Result<Option<Self>, UiError> {
        let unread = {
            let mut vault = wake.vault.borrow_mut();
            vault.observe(&keys);
            let notice = vault.notice().filter(|_| vault.unread());
            match (notice.map(Screen::of), ask) {
                (_, Screen::Unprotected) if vault.unprotected() => None,
                (_, Screen::Unprotected) => return Ok(None),
                (Some(screen), _) => Some(screen),
                (None, Screen::Change | Screen::Renew) if vault.view() == View::Open => None,
                _ => return Ok(None),
            }
        };
        let mut app =
            Self::open(ui, keys, KeyState::Locked, wake, settings)?.ok_or(UiError::Exhausted)?;
        if unread.is_some() {
            app.vault().read(app.owner);
        }
        if matches!(ask, Screen::Change | Screen::Renew) {
            app.wake.secure.set(ask);
        }
        app.screen = unread.unwrap_or(ask);
        app.rebuild(ui);
        Ok(Some(app))
    }

    fn vault(&self) -> RefMut<'_, Vault> {
        self.wake.vault.borrow_mut()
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
        // ferme par « Plus tard » ou Échap, rien n'est perdu. Une issue, que
        // seul « Terminer » referme, est rendue : le bureau la rouvrira.
        if self.build(ui).is_err() && self.screen.is_notice() {
            self.give_back(ui);
        }
    }

    /// Rend l'issue au coffre et se ferme, sans rien en garder : le bureau la
    /// montrera dans une fenêtre neuve, dès qu'elle peut l'être.
    fn give_back(&mut self, ui: &mut Ui<'static, 'static>) {
        self.clear(ui);
        self.vault().leave(self.owner);
        if !self.asks.contains(&ClientRequest::Close) {
            self.asks.push(ClientRequest::Close);
        }
    }

    /// La fenêtre montre-t-elle une clé que le volume fermé interdit ?
    fn shows_a_forbidden_key(&self) -> bool {
        matches!(self.screen, Screen::Note(_)) && self.vault().closed()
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
            Screen::Note(Outcome::Settled) => (
                "Notez votre clé de secours",
                "Elle ouvre vos fichiers si vous oubliez votre phrase.",
            ),
            Screen::Note(Outcome::OldLeft) => (
                "Notez votre clé de secours",
                "Elle remplace l'ancienne, qui n'a pas pu être effacée du disque : \
                 gardez-la secrète elle aussi.",
            ),
            Screen::Note(Outcome::Unconfirmed) => (
                "Clé neuve non confirmée",
                "Le disque n'a rien confirmé. Notez cette clé, gardez aussi \
                 l'ancienne, redémarrez, puis recommencez.",
            ),
            Screen::Change => (
                "Changer la phrase",
                "Saisissez la phrase actuelle, puis la nouvelle. \
                 La clé de secours reste la même.",
            ),
            Screen::Renew => (
                "Nouvelle clé de secours",
                "Une fois la nouvelle confirmée, l'ancienne ne vaudra plus rien. \
                 Saisissez votre phrase pour en obtenir une neuve.",
            ),
            Screen::Changed(Outcome::Settled) => (
                "Phrase changée",
                "Votre phrase est changée. La clé de secours reste la même.",
            ),
            Screen::Changed(Outcome::OldLeft) => (
                "Phrase changée",
                "L'ancienne n'a pas pu être effacée du disque : gardez-la secrète \
                 elle aussi. La clé de secours reste la même.",
            ),
            Screen::Changed(Outcome::Unconfirmed) => (
                "Changement non confirmé",
                "Le disque n'a rien confirmé. Gardez les deux phrases, \
                 redémarrez, puis essayez la nouvelle d'abord.",
            ),
            Screen::NoKey => (
                "Clé de secours non reçue",
                "Le service n'a pas répondu. L'ancienne clé ne vaut peut-être plus : \
                 ouvrez par la phrase, puis demandez-en une neuve.",
            ),
            Screen::Unprotected => (
                "Rien n'a été verrouillé",
                UNPROTECTED.at(self.wake.level.get()),
            ),
        };
        Label::add(ui, root, title, font::ENTETE, Token::Texte)?;
        Label::add(ui, root, body, font::CORPS, Token::TexteDoux)?;
        if matches!(self.screen, Screen::Note(_)) {
            let text = COMES_BACK.at(self.wake.level.get());
            Label::add(ui, root, text, font::CORPS, Token::TexteDoux)?;
        }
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
            Screen::Changed(_) | Screen::NoKey | Screen::Unprotected => None,
            Screen::Note(_) => {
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
            Screen::Note(_) | Screen::Changed(_) | Screen::NoKey => (Control::Finish, "Terminer"),
            Screen::Change => (Control::Submit, "Changer la phrase"),
            Screen::Renew => (Control::Submit, "Obtenir une nouvelle clé"),
            Screen::Unprotected => (Control::Later, self.later()),
        };
        // Ce qui efface le volume n'a pas l'air d'une validation anodine.
        let kind = if self.screen == Screen::Choose {
            ButtonKind::Danger
        } else {
            ButtonKind::Primary
        };
        let main = Button::add(ui, row, label, kind, false)?;
        self.controls.push((main, submit));
        if matches!(self.screen, Screen::Note(_))
            || (self.screen == Screen::Choose && !self.understood)
        {
            ui.set_disabled(main, true)?;
        }
        if self.screen == Screen::Unprotected {
            // Sans service des clés, il n'y a rien à proposer.
            if self.vault().view() == View::Clear {
                let text = "Protéger mes fichiers…";
                let protect = Button::add(ui, row, text, ButtonKind::Normal, false)?;
                self.controls.push((protect, Control::Submit));
            }
        } else if !self.screen.is_notice() {
            let later = Button::add(ui, row, self.later(), ButtonKind::Normal, false)?;
            self.controls.push((later, Control::Later));
        }
        // « Vérification… » à côté des boutons : la place est réservée,
        // rien ne bouge quand il paraît.
        self.status = Some(Label::add(ui, row, " ", font::CORPS, Token::TexteDoux)?);
        let other = match self.screen {
            Screen::Phrase => Some("Utiliser la clé de secours"),
            Screen::Recovery => Some("Utiliser la phrase secrète"),
            Screen::Choose
            | Screen::Note(_)
            | Screen::Change
            | Screen::Renew
            | Screen::Changed(_)
            | Screen::NoKey
            | Screen::Unprotected => None,
        };
        if let Some(other) = other {
            let switch = Button::add(ui, root, other, ButtonKind::Normal, true)?;
            self.controls.push((switch, Control::Switch));
        }
        // Un écran sans champ : Entrée ferme.
        let focus = focus.or(Some(main));
        if let Some(first) = focus {
            let mut work = ui.default_work();
            ui.set_focus(Some(first), true, &mut work)?;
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
        self.last = None;
        Ok(field)
    }

    /// La clé de secours, en quatre lignes de quatre groupes ; chaque
    /// groupe a sa case de largeur fixe.
    fn show_key(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        let root = ui.root();
        let group = stack(ui, root, Axis::Vertical, Space::Xs)?;
        let vault = self.wake.vault.borrow();
        let rows = match vault.notice() {
            Some(Notice::Key(key, _)) => key_rows(key),
            _ => Vec::new(),
        };
        for row in rows {
            let line = stack(ui, group, Axis::Horizontal, Space::S)?;
            for part in row {
                let text = core::str::from_utf8(part).unwrap_or("");
                let id = Label::add(ui, line, text, font::CODE, Token::Texte)?;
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

    /// Retient, avant l'entrée, le dernier champ qui a eu le clavier et s'il
    /// était montré : le bouton « Masquer » prend le clavier en se pressant,
    /// ce qui remasque déjà le champ.
    fn note_field(&mut self, ui: &Ui<'static, 'static>, input: Input) {
        if !matches!(input, Input::KeyDown(..) | Input::PointerDown(..)) {
            return;
        }
        let field = ui.focused().and_then(|id| {
            let shown = ui.get::<SecretField>(id)?.is_revealed();
            Some((id, shown))
        });
        self.last = field.or_else(|| self.last.map(|(id, _)| (id, false)));
    }

    /// Montre ou cache les caractères du dernier champ tapé (le premier, à
    /// défaut), et lui rend le clavier : sans lui, il se remasquerait.
    fn toggle_show(&mut self, ui: &mut Ui<'static, 'static>) {
        let first = self.id_of(Control::Secret).map(|id| (id, false));
        let Some((id, was)) = self.last.take().or(first) else {
            return;
        };
        let was = was
            || ui
                .get::<SecretField>(id)
                .is_some_and(SecretField::is_revealed);
        let mut work = ui.default_work();
        let _ = ui.set_focus(Some(id), true, &mut work);
        SecretField::reveal(ui, id, !was);
        self.last = Some((id, false));
        self.settle(ui);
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
            Screen::Unprotected => {
                self.asks.push(ClientRequest::Launch(UNLOCK));
                self.asks.push(ClientRequest::Close);
            }
            Screen::Note(_) | Screen::Changed(_) | Screen::NoKey => {}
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

    /// Un essai de plus peut-il partir ? Après des échecs de suite, pas avant
    /// l'échéance : la fenêtre le dit et garde la saisie.
    fn attempt_allowed(&mut self, ui: &mut Ui<'static, 'static>, job: Job) -> bool {
        if !guesses(job) {
            return true;
        }
        self.attempted = true;
        let Some(until) = self.wake.retry_at.get() else {
            return true;
        };
        let (now, _) = self.wake.delay_now();
        let left = until.saturating_sub(now);
        if left == 0 {
            return true;
        }
        let seconds = left.saturating_add(999) / 1_000;
        let text = alloc::format!("Trop d'essais. Patientez {seconds} s avant de réessayer.");
        self.say(ui, &text);
        false
    }

    /// Met la demande en attente et le dit.
    fn queue(&mut self, ui: &mut Ui<'static, 'static>, job: Job, text: &str) {
        if !self.attempt_allowed(ui, job) {
            return;
        }
        if self.vault().busy() {
            // Une demande précédente est encore en vol : pas de seconde.
            let stuck = self.vault().late();
            self.say(ui, if stuck { STUCK } else { KeysError::Busy.text() });
            return;
        }
        if job.changes() && self.vault().holds_notice() {
            self.unread(ui);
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

    /// Une issue attend d'être lue : le dit, et ramène devant la fenêtre qui
    /// la montre.
    fn unread(&mut self, ui: &mut Ui<'static, 'static>) {
        self.say(ui, UNREAD);
        self.asks.push(ClientRequest::Launch(SECURITY));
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
        let settled = match job {
            Job::Phrase | Job::Recovery => {
                let secret = self.wiped(ui, Control::Secret);
                let call = if job == Job::Phrase {
                    KeysCall::Unlock(&secret)
                } else {
                    KeysCall::UnlockWithRecovery(&secret)
                };
                self.send(job, call)
            }
            Job::Activate => {
                let first = self.wiped(ui, Control::Secret);
                let _second = self.wiped(ui, Control::Confirm);
                self.send(job, KeysCall::Activate(&first))
            }
            Job::Change => {
                let old = self.wiped(ui, Control::Secret);
                let new = self.wiped(ui, Control::New);
                let _confirm = self.wiped(ui, Control::Confirm);
                self.send(
                    job,
                    KeysCall::ChangePassphrase {
                        old: &old,
                        new: &new,
                    },
                )
            }
            Job::Renew => {
                let phrase = self.wiped(ui, Control::Secret);
                self.send(job, KeysCall::NewRecovery(&phrase))
            }
        };
        let answer = match settled {
            Ok(settled) => {
                if let Some(settled) = settled {
                    self.wake.settled(settled, self.settings.as_ref());
                }
                self.vault().take(self.owner)
            }
            Err(refused) => Some(refused),
        };
        match answer {
            Some(answer) => self.answered(ui, answer),
            None => {
                // La demande est partie ; la fenêtre reste vivante, et le
                // seul bouton qui serve encore est celui qui verrouille.
                self.waiting = true;
                self.label_later(ui, "Verrouiller");
                if let Some(id) = self.id_of(Control::Later) {
                    let _ = ui.set_disabled(id, false);
                }
            }
        }
    }

    fn send(&self, job: Job, call: KeysCall<'_>) -> Result<Option<Settled>, Answer> {
        self.vault()
            .send(&self.keys, self.owner, job, call, self.wake.clock.get())
    }

    /// Le nom du bouton qui renonce.
    const fn later(&self) -> &'static str {
        if matches!(self.screen, Screen::Change | Screen::Renew) {
            "Annuler"
        } else if matches!(self.screen, Screen::Unprotected) {
            "Fermer"
        } else {
            "Plus tard"
        }
    }

    fn label_later(&self, ui: &mut Ui<'static, 'static>, text: &str) {
        if let Some(id) = self.id_of(Control::Later)
            && let Some(t) = ui.get::<Button>(id).map(Button::label)
        {
            let _ = ui.set_text(id, t, text.as_bytes());
        }
    }

    /// Une fenêtre de sécurité sur un volume qui vient de se fermer n'a plus
    /// de sens : elle se ferme, sauf si sa demande est en vol.
    fn volume_closed_under_us(&self) -> bool {
        matches!(self.screen, Screen::Change | Screen::Renew)
            && !self.waiting
            && self.job.is_none()
            && !self.asks.contains(&ClientRequest::Close)
            && self.vault().closed()
    }

    /// La fenêtre « Sécurité », à la saisie, sans demande en cours.
    fn idle_security(&self) -> bool {
        matches!(self.screen, Screen::Change | Screen::Renew)
            && !self.waiting
            && self.job.is_none()
            && !self.asks.contains(&ClientRequest::Close)
    }

    /// L'issue montrée se lit, puis se dit lue.
    fn insist(&mut self, ui: &mut Ui<'static, 'static>) {
        let text = if matches!(self.screen, Screen::Note(_)) {
            "Cochez la case, puis terminez : la clé ne sera plus affichée."
        } else {
            "Lisez, puis choisissez « Terminer »."
        };
        self.say(ui, text);
    }

    /// Ce que dit la fenêtre quand le service n'a pas répondu à temps.
    const fn silence(job: Job) -> &'static str {
        match job {
            Job::Activate => {
                "Le service n'a pas répondu. La protection a peut-être été posée sans \
                 que la clé de secours soit montrée : choisissez à nouveau une phrase \
                 pour en obtenir une neuve."
            }
            // L'issue inconnue d'un changement a son écran ([`Notice`]).
            _ => "Le service n'a pas répondu. Essayez à nouveau.",
        }
    }

    /// Ce que la demande de cette fenêtre est devenue.
    fn answered(&mut self, ui: &mut Ui<'static, 'static>, answer: Answer) {
        self.waiting = false;
        if let Some(id) = self.status {
            set_label(ui, id, " ");
        }
        self.label_later(ui, self.later());
        let text = match answer {
            Answer::Opened => {
                self.asks.push(ClientRequest::VolumeLocked(false));
                self.asks.push(ClientRequest::Close);
                return;
            }
            Answer::Notice => {
                let screen = self.vault().notice().map(Screen::of);
                // Une issue, quelle que soit la demande (phrase, rotation,
                // première protection), a sa fenêtre à elle, à sa hauteur : la
                // taille ne se donne qu'à l'ouverture, et « Déverrouillage »
                // doit rester libre pour la phrase. Le bureau l'ouvre dès que
                // celle-ci est partie, volume ouvert.
                match screen {
                    Some(screen)
                        if self.screen.is_notice() && screen.sizes() == self.screen.sizes() =>
                    {
                        self.vault().read(self.owner);
                        self.screen = screen;
                        self.rebuild(ui);
                    }
                    _ => {
                        // Verrouillé pendant la première protection : cette
                        // fenêtre tenait lieu de demande de phrase.
                        if self.screen == Screen::Choose && self.vault().closed() {
                            self.wake.prompt.set(true);
                        }
                        self.give_back(ui);
                    }
                }
                return;
            }
            Answer::Unread => {
                self.enable(ui, true);
                self.unread(ui);
                return;
            }
            Answer::Overtaken => "Verrouillé entre-temps. Saisissez à nouveau.",
            Answer::Refused(Job::Activate, KeysError::Unavailable) => CUT_ACTIVATION,
            Answer::Late(Job::Phrase | Job::Recovery) if self.vault().late() => STUCK,
            Answer::Refused(job, KeysError::Lost) | Answer::Late(job) => Self::silence(job),
            Answer::Refused(_, KeysError::WrongSecret) => self.refusal(KeysError::WrongSecret),
            Answer::Refused(Job::Phrase | Job::Recovery, _)
                if matches!(self.vault().view(), View::Asked(Some(_))) =>
            {
                DEAD_END
            }
            Answer::Refused(_, e) => self.refusal(e),
        };
        self.enable(ui, true);
        self.say(ui, text);
        self.focus_first(ui);
    }

    /// L'issue est lue : elle est oubliée. Un volume fermé demande sa phrase.
    fn finish(&mut self, ui: &mut Ui<'static, 'static>) {
        self.vault().acknowledge(self.owner);
        self.clear(ui);
        if self.vault().closed() {
            self.asks.push(ClientRequest::Launch(UNLOCK));
        }
        self.asks.push(ClientRequest::Close);
    }
}

impl App for UnlockApp {
    /// La phrase, la clé de secours.
    fn exposure(&self) -> Exposure {
        Exposure::Protected
    }

    /// Le bouton dit ce qu'il ferait : le champ se remasque de lui-même.
    fn settle(&mut self, ui: &mut Ui<'static, 'static>) {
        let Some(id) = self.id_of(Control::Show) else {
            return;
        };
        let label: &[u8] = if SecretField::any_revealed(ui) {
            b"Masquer"
        } else {
            b"Afficher"
        };
        if let Some(t) = ui.get::<Button>(id).map(Button::label)
            && ui.texts().get(t) != Some(label)
        {
            let _ = ui.set_text(id, t, label);
        }
    }

    fn input(&mut self, ui: &mut Ui<'static, 'static>, input: Input) -> bool {
        self.note_field(ui, input);
        // Une touche (tenue ou non) fait de ce tour un tour occupé : il
        // n'avance pas le compteur de secours.
        if matches!(input, Input::KeyDown(..) | Input::Text(_)) {
            self.attempted = true;
        }
        if self.job.is_some() {
            return true;
        }
        // Échap : « Plus tard », sauf pendant une demande et devant une issue
        // à lire.
        if let Input::KeyDown(Key::Escape, mods) = input
            && !(mods.ctrl || mods.alt || mods.logo)
        {
            if self.waiting || self.screen.is_notice() {
                return true;
            }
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
        if self.waiting {
            if (control, action.kind) == (Control::Later, ActionKind::Activated) {
                self.asks.push(ClientRequest::VolumeLocked(true));
            }
            return;
        }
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

    /// Verrouillé, une clé neuve quitte l'écran dans ce tour ; le coffre la
    /// garde.
    fn volume_locked(&mut self, ui: &mut Ui<'static, 'static>, _locked: bool) -> bool {
        let gone = self.shows_a_forbidden_key();
        if gone {
            self.give_back(ui);
        }
        gone
    }

    /// Un tour sans événement : la demande en attente part, une fois que
    /// l'image qui dit « Vérification… » a été montrée.
    fn tick(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        // Sans horloge : un tour sans essai ni touche avance le compteur de
        // secours de 100 ms. Portée : seules les touches (essai, lettre tenue)
        // le retiennent ; un pointeur qui bouge ou une seconde fenêtre
        // « Sécurité » (le compteur est partagé) l'avancent, ce qui ne raccourcit
        // jamais l'attente de plus que le temps que ces tours prennent.
        if !core::mem::take(&mut self.attempted) && self.wake.clock.get().is_none() {
            self.wake
                .seen
                .set(self.wake.seen.get().saturating_add(FALLBACK_STEP_MS));
        }
        let answer = self.vault().take(self.owner);
        if let Some(answer) = answer {
            self.answered(ui, answer);
            return true;
        }
        if self.shows_a_forbidden_key() {
            self.give_back(ui);
            return true;
        }
        if self.volume_closed_under_us() {
            self.asks.push(ClientRequest::Close);
            return true;
        }
        if self.vault().nudged(self.owner) {
            self.insist(ui);
            return true;
        }
        if self.idle_security() {
            // La fenêtre « Sécurité » est unique : une issue que personne ne
            // montre lui revient, comme l'écran que Réglages demande.
            if self.vault().unread() {
                self.answered(ui, Answer::Notice);
                return true;
            }
            let asked = self.wake.secure.get();
            if asked != self.screen {
                self.hush(ui);
                self.screen = asked;
                self.rebuild(ui);
                return true;
            }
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
    /// n'est pas notée, sauf pour un arrêt que l'utilisateur a confirmé en
    /// sachant qu'il la perd.
    fn close(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        // Une demande est partie : sa réponse (et son effet) ne se rappelle
        // pas ; la fenêtre attend qu'elle revienne.
        if self.waiting {
            return false;
        }
        if self.screen.is_notice() {
            if matches!(self.screen, Screen::Note(_)) && self.wake.leaving.get() {
                return true;
            }
            self.insist(ui);
            return false;
        }
        self.hush(ui);
        true
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;

    use super::*;
    use crate::fake::{MemoryKeys, SAMPLE_RECOVERY};
    use crate::keys::{KeysError, Started};
    use jaspe_text::Font;
    use jaspe_ui::{Fonts, Mods, NoClipboard};
    use std::sync::OnceLock;
    use std::vec;

    /// Les polices vivent dans un `static` : atteignables à la fin, Miri
    /// n'y voit pas de fuite.
    pub(crate) fn fonts() -> Fonts<'static, 'static> {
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
        let state = keys.borrow_mut().state().unwrap();
        bench_on(keys, state, Wake::default())
    }

    /// Une fenêtre de phrase sur un bureau (et des clés) déjà là.
    fn bench_on(keys: Rc<RefCell<MemoryKeys>>, state: KeyState, wake: Wake) -> Bench {
        let mut root = Style::new(Layout::Stack(Axis::Vertical));
        root.gap = Space::M;
        let mut ui = Ui::new(fonts(), root).unwrap();
        let handle: Rc<RefCell<dyn Keys>> = keys.clone();
        wake.vault.borrow_mut().observe(&handle);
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
                if self.turn() {
                    let actions: Vec<Action> = self.ui.drain_actions().collect();
                    for action in actions {
                        self.app.action(&mut self.ui, action);
                    }
                }
            }
        }

        /// Un tour du bureau : l'état des clés, la réponse attendue, puis la
        /// fenêtre.
        fn turn(&mut self) -> bool {
            let keys: Rc<RefCell<dyn Keys>> = self.keys.clone();
            let settled = {
                let mut vault = self.wake.vault.borrow_mut();
                vault.observe(&keys);
                vault.poll(&keys, self.wake.clock.get())
            };
            if let Some(settled) = settled {
                self.wake.settled(settled, self.app.settings.as_ref());
            }
            self.app.tick(&mut self.ui)
        }

        fn busy(&self) -> bool {
            self.wake.vault.borrow().busy()
        }

        /// « Verrouiller maintenant », d'où que cela vienne.
        fn lock(&self) {
            let keys: Rc<RefCell<dyn Keys>> = self.keys.clone();
            self.wake.vault.borrow_mut().ask(&keys);
        }

        /// Ce que fait le bureau quand la fenêtre se ferme sur une issue : il
        /// en ouvre une neuve, si l'issue peut être montrée.
        fn follow(&mut self) {
            if self.app.asks.contains(&ClientRequest::Close) && self.wake.vault.borrow().unread() {
                *self = security_on(self.keys.clone(), Screen::Renew, self.wake.clone());
            }
        }

        /// Les groupes de clé que la fenêtre montre.
        fn groups(&self) -> usize {
            self.app.key_lines.len()
        }

        /// La fenêtre montre-t-elle tous les groupes de `key` ?
        fn shows(&mut self, key: &[u8]) -> bool {
            let mut tree = alloc::string::String::new();
            let mut work = self.ui.default_work();
            self.ui.frame(Size::new(520, 336), &mut work).unwrap();
            self.ui.write_tree(&mut tree).unwrap();
            // Les seize groupes, dans l'ordre où ils se lisent, rien d'autre.
            let shown: Vec<&str> = (tree.lines())
                .filter_map(|l| {
                    l.trim_start_matches("ui-tree:")
                        .trim()
                        .strip_prefix("label \"")
                })
                .filter_map(|l| l.split('"').next())
                .filter(|l| l.len() == 4 && l.chars().all(|c| c.is_ascii_hexdigit()))
                .collect();
            let groups: Vec<&str> = core::str::from_utf8(key).unwrap().split('-').collect();
            matches!(self.app.screen(), Screen::Note(_)) && groups.len() == 16 && shown == groups
        }

        /// La clé de secours à noter.
        fn key_shown(&self) -> Vec<u8> {
            match self.wake.vault.borrow().notice() {
                Some(Notice::Key(key, _)) => key.clone(),
                _ => Vec::new(),
            }
        }

        fn press(&mut self, control: Control) {
            let id = self.app.id_of(control).unwrap();
            let kind = ActionKind::Activated;
            self.app.action(&mut self.ui, Action { id, kind });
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
        b.wait_out();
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
        assert!(b.key_shown().is_empty());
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
        assert!(!b.turn());
        assert!((b.wake.asking.get() > 0) && !b.busy());
        assert!(b.turn());
        assert_eq!(b.keys.borrow().waits(), 1, "partie sans attendre");
        assert!(
            b.busy() && b.wake.asking.get() == 0,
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
        assert!(!b.turn());
        assert!(!b.turn());
        assert!(b.busy());
        assert!(b.turn(), "l'image change à la réponse");
        assert!(!b.busy());
        assert_eq!(
            b.asked(),
            [ClientRequest::VolumeLocked(false), ClientRequest::Close]
        );
        assert!(b.keys.borrow().is_unlocked());
    }

    /// Un essai refusé de phrase : tapée, validée, réponse relevée.
    fn try_phrase(b: &mut Bench, phrase: &str) {
        b.type_text(phrase);
        b.key(Key::Enter);
        b.settle();
    }

    /// Le délai entre deux essais : aucun avant le premier essai, puis, après
    /// chaque échec, une seconde doublée, au plus trente secondes : le même
    /// calendrier que `pause_after` du service des clés de l'assemblage.
    #[test]
    fn the_delay_between_attempts_doubles_up_to_thirty_seconds() {
        let ms: Vec<u64> = (0..10).map(retry_delay_ms).collect();
        assert_eq!(
            ms,
            [
                0, 1_000, 2_000, 4_000, 8_000, 16_000, 30_000, 30_000, 30_000, 30_000
            ]
        );
        assert_eq!(retry_delay_ms(u32::MAX), 30_000, "pas de débordement");
    }

    /// Après une phrase fausse, la fenêtre refuse de lancer l'essai suivant
    /// avant le délai, le dit sans rien demander au service, et garde ce qui
    /// est tapé ; passé le délai, l'essai part.
    #[test]
    fn wrong_phrases_slow_the_next_attempt_down() {
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY));
        b.wake.clock.set(Some(10_000));
        try_phrase(&mut b, "faux");
        assert!(
            said(&b).contains("incorrecte") || said(&b).contains("Phrase"),
            "{}",
            said(&b)
        );
        try_phrase(&mut b, "pierre à feu");
        assert!(said(&b).contains("Patientez 1 s"), "{}", said(&b));
        assert!(!b.keys.borrow().is_unlocked());
        assert!(!b.secret_is_empty(Control::Secret), "la saisie reste");
        b.wake.clock.set(Some(10_999));
        b.key(Key::Enter);
        b.settle();
        assert!(said(&b).contains("Patientez 1 s"), "{}", said(&b));
        b.wake.clock.set(Some(11_000));
        b.key(Key::Enter);
        b.settle();
        assert!(b.keys.borrow().is_unlocked(), "le bon essai passe le délai");
        assert_eq!(b.wake.misses.get(), 0, "une réussite remet à zéro");
    }

    /// Fermer la fenêtre et en ouvrir une autre ne remet rien à zéro : le
    /// compte et l'échéance sont au bureau, pas à la fenêtre.
    #[test]
    fn closing_and_reopening_the_window_does_not_reset_the_delay() {
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY));
        b.wake.clock.set(Some(5_000));
        try_phrase(&mut b, "faux");
        let state = b.keys.borrow_mut().state().unwrap();
        let wake = b.wake.clone();
        let keys = b.keys.clone();
        drop(b);
        let mut again = bench_on(keys, state, wake);
        try_phrase(&mut again, "pierre à feu");
        assert!(said(&again).contains("Patientez"), "{}", said(&again));
        assert!(!again.keys.borrow().is_unlocked());
    }

    /// La clé de secours et la vérification de la phrase actuelle (changer,
    /// renouveler) comptent dans les mêmes essais ; la pose de la protection
    /// (aucune phrase à deviner) n'est jamais retardée.
    #[test]
    fn every_guess_counts_and_choosing_a_phrase_is_never_delayed() {
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY));
        b.wake.misses.set(5);
        b.wake.clock.set(Some(1_000));
        b.wake.retry_at.set(Some(1_000 + 8_000));
        assert!(!b.app.attempt_allowed(&mut b.ui, Job::Recovery));
        assert!(!b.app.attempt_allowed(&mut b.ui, Job::Renew));
        assert!(!b.app.attempt_allowed(&mut b.ui, Job::Change));
        assert!(b.app.attempt_allowed(&mut b.ui, Job::Activate));
    }

    /// Sans horloge lisible, le délai n'est jamais nul : le délai maximal,
    /// compté en tours de `tick` du bureau sans essai (100 ms par tour, comme
    /// le compteur de secours du service des clés). Une touche tenue (Entrée
    /// qui se répète) n'use pas le délai : elle n'avance pas le compteur, et
    /// aucun de ses essais ne part.
    #[test]
    fn without_a_readable_clock_the_delay_counts_idle_turns_and_not_key_repeats() {
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY));
        b.wake.clock.set(None);
        try_phrase(&mut b, "faux");
        try_phrase(&mut b, "pierre à feu");
        assert!(said(&b).contains("Patientez 30 s"), "{}", said(&b));
        assert!(!b.keys.borrow().is_unlocked(), "jamais aucun délai");
        // Entrée tenue : mille répétitions, chacune suivie d'un tour du
        // bureau (une touche tenue produit un tour par répétition).
        for _ in 0..1_000 {
            b.key(Key::Enter);
            b.turn();
        }
        assert!(
            !b.keys.borrow().is_unlocked(),
            "la répétition n'use pas le délai"
        );
        assert!(said(&b).contains("Patientez"), "{}", said(&b));
        // Une lettre tenue (ni essai ni Entrée) n'avance pas non plus le
        // compteur : tout tour qui porte une touche est un tour occupé.
        let before = b.wake.seen.get();
        for _ in 0..1_000 {
            // Le bureau passe chaque entrée à l'application avant l'interface.
            b.app.input(&mut b.ui, Input::Text('a'));
            b.turn();
        }
        assert_eq!(
            b.wake.seen.get(),
            before,
            "la lettre tenue n'use pas le délai"
        );
        // Des tours sans entrée : l'attente finit en au plus 300 tours, et pas
        // avant 250 (30 s moins ceux déjà pris).
        let mut turns = 0;
        loop {
            b.turn();
            turns += 1;
            assert!(turns <= 301, "l'attente ne finit pas");
            if b.wake.seen.get() >= b.wake.retry_at.get().unwrap_or(0) {
                break;
            }
        }
        assert!(turns >= 250, "trop tôt : {turns} tours");
        b.key(Key::Enter);
        b.settle();
        assert!(b.keys.borrow().is_unlocked(), "l'essai part enfin");
    }

    impl Bench {
        /// Laisse passer le délai entre deux essais (l'heure saute de 31 s).
        fn wait_out(&self) {
            let now = self.wake.seen.get().max(self.wake.clock.get().unwrap_or(0));
            self.wake.clock.set(Some(now.saturating_add(31_000)));
        }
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

    /// Une fenêtre détruite pendant sa demande, ou pendant qu'une issue
    /// attend, ne perd rien : la suivante la montre, et la montre encore
    /// tant que « Terminer » n'a pas été choisi.
    #[test]
    fn an_outcome_survives_every_window_until_it_is_acknowledged() {
        for (screen, shown) in [
            (Screen::Change, Screen::Changed(Outcome::Settled)),
            (Screen::Renew, Screen::Note(Outcome::Settled)),
        ] {
            let mut b = security(
                MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY).slow(4),
                screen,
            );
            b.type_text("pierre à feu");
            b.key(Key::Enter);
            if screen == Screen::Change {
                for _ in 0..2 {
                    b.type_text("une phrase neuve");
                    b.key(Key::Enter);
                }
            }
            b.settle();
            assert!(b.busy());
            let (keys, wake) = (b.keys.clone(), b.wake.clone());
            drop(b);
            let handle: Rc<RefCell<dyn Keys>> = keys.clone();
            for _ in 0..4 {
                wake.vault.borrow_mut().poll(&handle, None);
            }
            // Verrouillé entre-temps : l'issue sans secret se lit quand même.
            if screen == Screen::Change {
                wake.vault.borrow_mut().ask(&handle);
            }
            for _ in 0..2 {
                assert!(wake.vault.borrow().unread());
                let mut next = security_on(keys.clone(), Screen::Renew, wake.clone());
                assert_eq!(next.app.screen(), shown);
                assert!(!wake.vault.borrow().unread(), "montrée une fois");
                let escape = Input::KeyDown(Key::Escape, Mods::default());
                assert!(next.app.input(&mut next.ui, escape));
                assert!(!next.app.close(&mut next.ui));
                assert!(next.asked().is_empty(), "Échap ne l'écarte pas");
                drop(next);
            }
            let mut last = security_on(keys, Screen::Renew, wake.clone());
            last.app.finish(&mut last.ui);
            let mut asked = last.asked();
            assert_eq!(asked.pop(), Some(ClientRequest::Close));
            let phrase = (screen == Screen::Change).then_some(ClientRequest::Launch(UNLOCK));
            assert_eq!(asked.pop(), phrase);
            drop(last);
            assert!(wake.vault.borrow().notice().is_none(), "lue");
        }
    }

    /// La réponse d'un déverrouillage demandé avant un verrouillage n'ouvre
    /// rien, même acceptée ; la suivante, oui.
    #[test]
    fn an_unlock_answered_after_a_lock_opens_nothing() {
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY).slow(4));
        try_phrase(&mut b, "pierre à feu");
        assert!(b.busy());
        // Le seul bouton encore actif verrouille.
        b.press(Control::Later);
        assert_eq!(b.asked(), [ClientRequest::VolumeLocked(true)]);
        b.lock();
        for _ in 0..6 {
            b.turn();
            assert!(b.wake.vault.borrow().closed());
        }
        assert!(!b.busy());
        assert!(b.asked().is_empty(), "ni ouvert, ni fermée");
        assert!(said(&b).contains("Verrouillé entre-temps"), "{}", said(&b));
        assert!(!b.keys.borrow().is_unlocked(), "le service est refermé");
        b.keys.borrow_mut().set_delay(0);
        try_phrase(&mut b, "pierre à feu");
        assert!(!b.wake.vault.borrow().closed());
        assert_eq!(
            b.asked(),
            [ClientRequest::VolumeLocked(false), ClientRequest::Close]
        );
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
        assert!(b.busy(), "la demande est partie");
        assert!(!b.app.close(&mut b.ui));
        b.wake.clock.set(Some(1_000 + REPLY_DEADLINE_MS - 1));
        assert!(!b.turn(), "pas encore");
        assert!(!b.app.close(&mut b.ui));
        b.wake.clock.set(Some(1_000 + REPLY_DEADLINE_MS));
        assert!(b.turn(), "l'image change");
        assert!(b.busy(), "relevée en silence");
        b.follow();
        assert_eq!(b.app.screen(), Screen::NoKey);
        let text = words(&b);
        assert!(
            text.contains("ne vaut peut-être plus") && text.contains("neuve"),
            "{text}"
        );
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
        assert!(b.busy());
        b.wake.clock.set(Some(5 + REPLY_DEADLINE_MS));
        assert!(b.turn());
        // Elle se ferme ; le bureau ouvre la confirmation, qui attend.
        assert_eq!(b.asked(), [ClientRequest::Close]);
        let (keys, wake) = (b.keys.clone(), b.wake.clone());
        drop(b);
        let next = security_on(keys, Screen::Change, wake);
        assert_eq!(next.app.screen(), Screen::Changed(Outcome::Unconfirmed));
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
        let open = |b: &Bench| {
            let settled = Settled {
                job: Job::Phrase,
                result: Ok(()),
                opened: true,
            };
            b.wake.settled(settled, b.app.settings.as_ref());
        };
        // Libre : relus tout de suite.
        open(&b);
        assert_eq!((reloads.get(), b.wake.reload.get()), (1, false));
        // Pris : rien ne se perd, la relecture est demandée au bureau.
        let held = settings.borrow_mut();
        open(&b);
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
        assert!(b.turn(), "échéance");
        b.follow();
        assert_eq!(b.app.screen(), Screen::NoKey);
        assert!(b.busy(), "relevée en silence");
        // Une nouvelle demande est refusée, sans appel au service.
        let mut other = security_on(b.keys.clone(), Screen::Renew, b.wake.clone());
        try_phrase(&mut other, "pierre à feu");
        assert_eq!(b.keys.borrow().waits(), 1, "aucun nouveau start");
        assert!(said(&other).contains("n'a pas répondu"), "{}", said(&other));
        // La réponse tardive arrive : la clé neuve est montrée.
        for _ in 0..25 {
            b.turn();
            b.follow();
        }
        assert_eq!(b.app.screen(), Screen::Note(Outcome::Settled));
        let fresh: Vec<u8> = b.keys.borrow().recovery_text().to_vec();
        assert_eq!(b.key_shown(), fresh);
        assert!(!b.busy());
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
        assert!(b.turn());
        for _ in 0..25 {
            b.turn();
        }
        assert!(!b.busy(), "rendue, plus relevée");
        assert!(b.asked().is_empty(), "un refus tardif ne ferme rien");
        assert_eq!(b.wake.misses.get(), 1, "mais compte comme un essai");
        b.wait_out();
        // Le service est libre : un nouvel essai part.
        b.keys.borrow_mut().set_delay(0);
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.settle();
        assert!(b.keys.borrow().is_unlocked());
    }

    /// Le service n'a pas répondu : le texte dit de réessayer s'il a
    /// abandonné la demande, et que rien ne partira sinon.
    #[test]
    fn a_silent_service_is_told_apart_from_a_stuck_one() {
        let late = |keys: MemoryKeys| {
            let mut b = bench(keys);
            b.wake.clock.set(Some(10));
            try_phrase(&mut b, "pierre à feu");
            b.wake.clock.set(Some(10 + REPLY_DEADLINE_MS));
            assert!(b.turn());
            b
        };
        let slow = || MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY).slow(u32::MAX);
        let mut b = late(slow().abandoning());
        assert!(said(&b).contains("Essayez à nouveau"), "{}", said(&b));
        b.keys.borrow_mut().set_delay(0);
        b.wake.vault.borrow_mut().observe(&b.app.keys);
        try_phrase(&mut b, "pierre à feu");
        assert!(b.keys.borrow().is_unlocked());

        let mut b = late(slow());
        assert!(said(&b).contains("redémarrez"), "{}", said(&b));
        try_phrase(&mut b, "pierre à feu");
        assert!(said(&b).contains("redémarrez"), "{}", said(&b));
        assert_eq!(b.keys.borrow().waits(), 1);
    }

    /// Verrouillage refusé, puis phrase refusée : le bureau reste fermé, et
    /// dit quoi faire.
    #[test]
    fn a_service_that_refuses_both_ways_is_named() {
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY));
        b.keys
            .borrow_mut()
            .unlock("pierre à feu".as_bytes())
            .unwrap();
        b.keys.borrow_mut().refuse_lock(Some(KeysError::Denied));
        b.wake.vault.borrow_mut().observe(&b.app.keys);
        try_phrase(&mut b, "pierre à feu");
        assert!(b.wake.vault.borrow().closed());
        assert!(said(&b).contains("refuse de verrouiller"), "{}", said(&b));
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

    /// La phrase changée : la confirmation s'ouvre dans sa fenêtre ; refusée,
    /// elle reste à lire, et le bureau la rouvrira.
    #[test]
    fn a_changed_phrase_hands_its_outcome_to_its_own_window() {
        let mut b = security(
            MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY),
            Screen::Change,
        );
        for text in ["pierre à feu", "une phrase neuve", "une phrase neuve"] {
            b.type_text(text);
            b.key(Key::Enter);
        }
        b.settle();
        // Elle se ferme ; le bureau ouvre la confirmation, qui attend.
        assert_eq!(b.asked(), [ClientRequest::Close]);
        assert!(b.wake.vault.borrow().unread());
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
        assert!(b.turn());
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
        assert!(!b.turn());
        assert!(b.asked().is_empty());
        b.keys.borrow_mut().lock().unwrap();
        assert!(b.turn());
        assert_eq!(b.asked(), [ClientRequest::Close]);
    }

    /// Verrouillé ailleurs pendant une rotation plus longue qu'une minute :
    /// la fenêtre attend la réponse aussi longtemps que le service le
    /// demande, et montre la clé neuve, seule valable désormais.
    #[test]
    fn a_long_rotation_outlives_the_minute_and_a_lock() {
        let phrase = "pierre à feu";
        for limit in [None, Some(600_000)] {
            let mut b = security(
                MemoryKeys::unlocked(phrase, SAMPLE_RECOVERY)
                    .slow(6)
                    .with_deadline(limit),
                Screen::Renew,
            );
            b.wake.clock.set(Some(1_000));
            b.type_text(phrase);
            b.key(Key::Enter);
            b.settle();
            assert_eq!(b.keys.borrow().waits(), 1);
            b.keys.borrow_mut().lock().unwrap();
            b.wake.clock.set(Some(1_000 + 5 * REPLY_DEADLINE_MS));
            assert!(!b.turn(), "toujours en attente");
            assert!(b.asked().is_empty(), "ni perdue, ni fermée");
            for _ in 0..6 {
                b.turn();
            }
            // Verrouillé : elle est arrivée, rien ne la montre.
            assert_eq!(b.groups(), 0);
            assert!(b.key_shown().is_empty() && !b.wake.vault.borrow().unread());
            assert_eq!(b.asked(), [ClientRequest::Close]);
            // La phrase la rend.
            reopen(&b);
            let mut b = security_on(b.keys.clone(), Screen::Renew, b.wake.clone());
            let key = b.keys.borrow().recovery_text().to_vec();
            assert!(b.shows(&key));
            b.turn();
            assert!(b.asked().is_empty(), "la clé reste à noter");
        }
    }

    /// Une phrase changée pendant que le volume se ferme : l'issue s'affiche
    /// quand même, et y reste.
    #[test]
    fn a_change_answered_after_a_lock_is_still_confirmed() {
        let mut b = security(
            MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY).slow(4),
            Screen::Change,
        );
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        for _ in 0..2 {
            b.type_text("une phrase neuve");
            b.key(Key::Enter);
        }
        b.settle();
        b.keys.borrow_mut().lock().unwrap();
        for _ in 0..8 {
            b.turn();
        }
        // Elle se ferme ; le bureau ouvre la confirmation, qui attend.
        assert_eq!(b.asked(), [ClientRequest::Close]);
        assert!(
            b.wake.vault.borrow().unread(),
            "à lire, volume fermé ou non"
        );
    }

    /// Une phrase fausse, service lent : le refus arrive à son tour, les
    /// champs reviennent et on peut recommencer.
    #[test]
    fn a_slow_refusal_gives_the_fields_back() {
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY).slow(2));
        b.type_text("pierre à fer");
        b.key(Key::Enter);
        for _ in 0..2 {
            b.turn();
        }
        assert!(b.busy());
        assert!(!b.turn());
        assert!(b.turn());
        assert!(!b.busy());
        assert!(b.asked().is_empty(), "rien ne se ferme sur un refus");
        b.type_text("pierre à feu");
        assert!(!b.secret_is_empty(Control::Secret), "les champs ont repris");
    }

    fn security(keys: MemoryKeys, screen: Screen) -> Bench {
        security_on(Rc::new(RefCell::new(keys)), screen, Wake::default())
    }

    fn security_on(keys: Rc<RefCell<MemoryKeys>>, screen: Screen, wake: Wake) -> Bench {
        let mut root = Style::new(Layout::Stack(Axis::Vertical));
        root.gap = Space::M;
        let mut ui = Ui::new(fonts(), root).unwrap();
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
        // Elle se ferme ; le bureau ouvre la confirmation, qui attend.
        assert_eq!(b.asked(), [ClientRequest::Close]);
        // Rien de ce qui a été tapé ne reste : chaque tampon est à zéro.
        let seen = b.app.zeroed.borrow().clone();
        assert!(!seen.is_empty());
        assert!(seen.iter().all(|z| z.iter().all(|c| *c == 0)));
        // La fenêtre suivante dit que c'est fait, et se ferme sur « Terminer ».
        let mut next = security_on(b.keys.clone(), Screen::Change, b.wake.clone());
        assert_eq!(next.app.screen(), Screen::Changed(Outcome::Settled));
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
        b.wait_out();
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.settle();
        b.follow();
        assert_eq!(b.app.screen(), Screen::Note(Outcome::Settled));
        let fresh: Vec<u8> = b.keys.borrow().recovery_text().to_vec();
        assert_ne!(fresh, SAMPLE_RECOVERY.as_bytes(), "l'ancienne ne vaut plus");
        assert_eq!(b.key_shown(), fresh);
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
        assert!(b.key_shown().is_empty(), "la clé est effacée");
    }

    /// La phrase, tapée dans une autre fenêtre, ouvre le volume.
    fn reopen(b: &Bench) {
        let keys: Rc<RefCell<dyn Keys>> = b.keys.clone();
        let mut vault = b.wake.vault.borrow_mut();
        let call = KeysCall::Unlock("pierre à feu".as_bytes());
        vault.send(&keys, 0, Job::Phrase, call, None).unwrap();
        while vault.busy() {
            vault.poll(&keys, None);
        }
        assert!(!vault.closed());
    }

    /// Verrouillé, la clé quitte la fenêtre dans le même tour, rien ne la
    /// rend, et elle revient, identique, après la phrase : rotation comme
    /// première protection.
    fn the_lock_takes_the_key_away(mut b: Bench) {
        let key = b.key_shown();
        assert!(b.shows(&key) && b.groups() == 16);
        b.lock();
        assert!(App::volume_locked(&mut b.app, &mut b.ui, true));
        assert!(!b.shows(&key) && b.groups() == 0);
        let mut left = alloc::string::String::new();
        b.ui.write_tree(&mut left).unwrap();
        let mut groups = core::str::from_utf8(&key).unwrap().split('-');
        assert!(groups.all(|g| !left.contains(g)), "{left}");
        assert_eq!(b.asked(), [ClientRequest::Close]);
        assert!(b.key_shown().is_empty(), "le coffre ne la rend pas");
        // Ni une autre fenêtre, ni celle-ci si elle vit encore un tour.
        b.turn();
        assert_eq!(b.groups(), 0);
        let mut ui = Ui::new(fonts(), Style::new(Layout::Stack(Axis::Vertical))).unwrap();
        let none =
            UnlockApp::open_security(&mut ui, b.keys.clone(), Screen::Renew, b.wake.clone(), None);
        assert!(none.unwrap().is_none(), "verrouillé, rien à montrer");
        assert!(b.wake.vault.borrow().holds_notice(), "gardée");
        reopen(&b);
        assert!(b.wake.vault.borrow().unread(), "elle revient d'elle-même");
        let mut again = security_on(b.keys.clone(), Screen::Renew, b.wake.clone());
        assert!(again.shows(&key));
        again.app.finish(&mut again.ui);
        assert!(!again.wake.vault.borrow().holds_notice());
    }

    #[test]
    fn a_locked_desktop_takes_the_key_away() {
        let keys = MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY);
        let mut b = security(keys, Screen::Renew);
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.settle();
        b.follow();
        the_lock_takes_the_key_away(b);
    }

    #[test]
    fn a_locked_desktop_takes_the_first_key_away() {
        the_lock_takes_the_key_away(protected(0));
    }

    /// Un volume qu'on vient de protéger, la clé affichée dans sa fenêtre.
    fn protected(polls: u32) -> Bench {
        let mut b = bench(MemoryKeys::clear().slow(polls));
        let seen = b.app.id_of(Control::Understood).unwrap();
        let kind = ActionKind::Toggled(true);
        b.app.action(&mut b.ui, Action { id: seen, kind });
        for _ in 0..2 {
            b.type_text("pierre à feu");
            b.key(Key::Enter);
        }
        b.settle();
        b.follow();
        b
    }

    /// Verrouillé pendant la première protection : la clé arrive, rien ne la
    /// montre, et la phrase est demandée.
    #[test]
    fn a_first_key_that_comes_after_the_lock_waits_for_the_phrase() {
        let mut b = protected(6);
        assert!(b.busy());
        b.lock();
        for _ in 0..8 {
            b.turn();
        }
        assert!(!b.busy() && b.groups() == 0 && b.key_shown().is_empty());
        assert_eq!(b.asked(), [ClientRequest::Close]);
        assert!(b.wake.prompt.get(), "la phrase, dans une fenêtre neuve");
        reopen(&b);
        let mut next = security_on(b.keys.clone(), Screen::Renew, b.wake.clone());
        assert!(next.shows(SAMPLE_RECOVERY.as_bytes()));
    }

    /// Avant de verrouiller, la fenêtre de la clé dit ce qui arrivera, aux
    /// trois niveaux.
    #[test]
    fn the_key_window_says_it_comes_back_until_finished() {
        for level in [Level::Novice, Level::Intermediate, Level::Expert] {
            let mut b = bench(MemoryKeys::clear());
            b.wake.level.set(level);
            b.app.screen = Screen::Note(Outcome::Settled);
            b.wake.vault.borrow_mut().sample_key(Outcome::Settled);
            b.app.rebuild(&mut b.ui);
            let said = words(&b);
            assert!(said.contains("après") && said.contains("phrase"), "{said}");
            assert!(said.contains("« Terminer »"), "{said}");
            assert!(said.contains("perd"), "{said}");
        }
    }

    /// Hauteur du contenu d'un écran, à la largeur de la fenêtre.
    fn content_height(b: &mut Bench, screen: Screen) -> u32 {
        b.app.screen = screen;
        if matches!(screen, Screen::Note(_)) {
            assert!(!b.wake.vault.borrow().closed(), "verrouillé, pas de clé");
            b.wake.vault.borrow_mut().sample_key(Outcome::Settled);
        }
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
        let keys = if matches!(screen, Screen::Note(_)) {
            MemoryKeys::clear()
        } else {
            MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY)
        };
        let mut b = bench(keys);
        let content = content_height(&mut b, screen);
        let (size, min) = screen.sizes();
        // Contenu, marge du bas comprise.
        let needed = content.saturating_add(32);
        assert!(
            needed <= size.height,
            "{screen:?} : contenu {content} pour {}",
            size.height
        );
        let spare = size.height.saturating_sub(needed);
        // « Renew » et « Change » se suivent dans la même fenêtre.
        assert!(
            screen == Screen::Renew || spare <= 24,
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
        fits(Screen::Note(Outcome::Settled));
    }

    /// Le refus de verrouiller tient dans sa fenêtre aux trois niveaux, et y
    /// dit la même vérité ; de là, on peut protéger ses fichiers.
    #[test]
    fn the_unprotected_screen_says_so_at_every_level() {
        let wake = Wake::default();
        let keys: Rc<RefCell<dyn Keys>> = Rc::new(RefCell::new(MemoryKeys::clear()));
        wake.vault.borrow_mut().ask(&keys);
        let keys = Rc::new(RefCell::new(MemoryKeys::clear()));
        let mut b = security_on(keys, Screen::Unprotected, wake);
        for level in [Level::Novice, Level::Intermediate, Level::Expert] {
            b.wake.level.set(level);
            let content = content_height(&mut b, Screen::Unprotected);
            let height = Screen::Unprotected.sizes().0.height;
            let spare = height.checked_sub(content.saturating_add(24)).unwrap();
            assert!(spare <= 40, "{level:?} : {spare} px de vide");
            let said = words(&b);
            assert!(said.contains("Rien n'a été verrouillé"), "{said}");
            assert!(said.contains("n'est pas protégé : rien n'est chiffré"));
        }
        b.press(Control::Submit);
        assert_eq!(
            b.asked(),
            [ClientRequest::Launch(UNLOCK), ClientRequest::Close]
        );
        b.press(Control::Later);
        assert_eq!(b.asked(), [ClientRequest::Close]);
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
        fits(Screen::Changed(Outcome::Settled));
    }

    #[test]
    fn the_doubtful_note_screens_open_at_the_height_of_their_content() {
        fits(Screen::Note(Outcome::OldLeft));
        fits(Screen::Note(Outcome::Unconfirmed));
    }

    #[test]
    fn the_doubtful_changed_screens_open_at_the_height_of_their_content() {
        fits(Screen::Changed(Outcome::OldLeft));
        fits(Screen::Changed(Outcome::Unconfirmed));
        fits(Screen::NoKey);
    }

    /// Tous les textes de l'écran.
    fn words(b: &Bench) -> alloc::string::String {
        b.ui.children(b.ui.root())
            .filter_map(|id| {
                let text = b.ui.get::<Label>(id)?.text();
                Some(alloc::string::String::from_utf8_lossy(b.ui.texts().get(text)?).into_owned())
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Deux dialogues ouverts, l'un montrant une clé neuve : l'autre ne lance
    /// ni rotation ni changement de phrase tant qu'elle n'est pas notée, dans
    /// quelque ordre que le bureau les consulte. La clé montrée reste la
    /// même, et aucun des deux n'attend sans fin.
    fn a_key_is_kept(screen: Screen, first_reads_first: bool) {
        let keys = MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY);
        let mut a = security(keys, Screen::Renew);
        a.type_text("pierre à feu");
        a.key(Key::Enter);
        a.settle();
        a.follow();
        let key = a.key_shown();
        assert!(!key.is_empty());
        let mut b = security_on(a.keys.clone(), screen, a.wake.clone());
        let texts: &[&str] = match screen {
            Screen::Renew => &["pierre à feu"],
            _ => &["pierre à feu", "une phrase neuve", "une phrase neuve"],
        };
        for text in texts {
            b.type_text(text);
            b.key(Key::Enter);
        }
        for _ in 0..3 {
            if first_reads_first {
                a.turn();
                b.turn();
            } else {
                b.turn();
                a.turn();
            }
        }
        assert_eq!(a.key_shown(), key, "{screen:?}");
        assert!(a.shows(&key) && !b.shows(&key), "{screen:?}");
        assert_eq!(a.keys.borrow().recovery_text(), key, "elle vaut encore");
        assert!(a.keys.borrow().phrase_is("pierre à feu"));
        assert!(said(&b).contains("Terminez d'abord"), "{}", said(&b));
        assert!(b.app.close(&mut b.ui), "rien ne l'attend");
        // Notée, elle laisse partir la suivante.
        a.app.finish(&mut a.ui);
        assert!(a.key_shown().is_empty());
    }

    #[test]
    fn a_new_key_waiting_to_be_noted_is_never_replaced() {
        a_key_is_kept(Screen::Renew, true);
    }

    #[test]
    fn a_new_key_is_never_replaced_whoever_reads_first() {
        a_key_is_kept(Screen::Renew, false);
    }

    #[test]
    fn no_phrase_changes_while_a_new_key_waits() {
        a_key_is_kept(Screen::Change, true);
    }

    #[test]
    fn no_phrase_changes_while_a_new_key_waits_whoever_reads_first() {
        a_key_is_kept(Screen::Change, false);
    }

    /// La fenêtre de la clé détruite : la suivante montre la même clé. Deux
    /// clés demandées et notées à la suite : chacune est montrée.
    #[test]
    fn a_key_survives_its_window_and_the_next_one_follows() {
        let keys = MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY);
        let ask = |b: &mut Bench| {
            b.type_text("pierre à feu");
            b.key(Key::Enter);
            b.settle();
            b.follow();
        };
        let mut a = security(keys, Screen::Renew);
        ask(&mut a);
        let first = a.key_shown();
        assert!(!first.is_empty());
        let (keys, wake) = (a.keys.clone(), a.wake.clone());
        drop(a);
        assert!(wake.vault.borrow().unread());
        let mut b = security_on(keys.clone(), Screen::Renew, wake.clone());
        assert!(b.shows(&first));
        b.app.finish(&mut b.ui);
        drop(b);
        assert!(wake.vault.borrow().notice().is_none());
        // Le volume d'essai rend toujours la même clé neuve : on remet
        // l'ancienne pour voir la suivante partir.
        let fresh = MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY);
        *keys.borrow_mut() = fresh;
        let mut c = security_on(keys.clone(), Screen::Renew, wake.clone());
        ask(&mut c);
        assert_ne!(keys.borrow().recovery_text(), SAMPLE_RECOVERY.as_bytes());
        assert!(c.shows(keys.borrow().recovery_text()));
        c.app.finish(&mut c.ui);
        assert!(wake.vault.borrow().notice().is_none());
    }

    /// Les deux demandes validées dans le même tour, avant qu'aucune issue
    /// n'existe : la première part, la seconde est refusée, dans les deux
    /// ordres, et la seule clé montrée est celle qui vaut.
    fn one_key_of_two(first_reads_first: bool) {
        let keys = MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY);
        let mut a = security(keys, Screen::Renew);
        let mut b = security_on(a.keys.clone(), Screen::Renew, a.wake.clone());
        for bench in [&mut a, &mut b] {
            bench.type_text("pierre à feu");
            bench.key(Key::Enter);
        }
        for _ in 0..4 {
            if first_reads_first {
                a.turn();
                a.follow();
                b.turn();
                b.follow();
            } else {
                b.turn();
                b.follow();
                a.turn();
                a.follow();
            }
        }
        let (winner, loser) = if first_reads_first {
            (&mut a, &mut b)
        } else {
            (&mut b, &mut a)
        };
        let key = winner.keys.borrow().recovery_text().to_vec();
        assert_eq!(winner.key_shown(), key);
        assert!(winner.shows(&key) && !loser.shows(&key));
        assert!(said(loser).contains("Terminez d'abord"), "{}", said(loser));
        assert!(loser.app.close(&mut loser.ui), "rien ne l'attend");
    }

    #[test]
    fn two_requests_in_the_same_turn_leave_one_key() {
        one_key_of_two(true);
    }

    #[test]
    fn two_requests_in_the_same_turn_leave_one_key_in_the_other_order() {
        one_key_of_two(false);
    }

    /// Une clé neuve dont le disque n'a pas confirmé l'inscription est
    /// montrée, sans un mot de réussite ; acquise, elle remplace l'ancienne ;
    /// la réponse perdue ne montre rien et dit quoi faire.
    #[test]
    fn a_new_recovery_key_says_what_the_disk_made_of_it() {
        let renew = |outcome| {
            let mut b = security(
                MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY).ending(outcome),
                Screen::Renew,
            );
            assert!(words(&b).contains("Une fois la nouvelle confirmée"));
            b.type_text("pierre à feu");
            b.key(Key::Enter);
            b.settle();
            b.follow();
            b
        };
        for (outcome, has, never) in [
            (Outcome::Settled, "Elle ouvre vos fichiers", "disque"),
            (Outcome::OldLeft, "pas pu être effacée", "non confirmée"),
            (
                Outcome::Unconfirmed,
                "gardez aussi l'ancienne",
                "ouvre vos fichiers",
            ),
        ] {
            let b = renew(Some(outcome));
            assert_eq!(b.app.screen(), Screen::Note(outcome));
            assert!(!b.key_shown().is_empty(), "montrée quoi qu'il arrive");
            let text = words(&b);
            assert!(text.contains(has) && !text.contains(never), "{text}");
        }
        let b = renew(None);
        assert_eq!(b.app.screen(), Screen::NoKey);
        assert!(b.key_shown().is_empty());
        assert!(words(&b).contains("ouvrez par la phrase"), "{}", words(&b));
    }

    /// De même pour la phrase : « changée » seulement quand c'est acquis.
    #[test]
    fn a_changed_phrase_says_what_the_disk_made_of_it() {
        let change = |outcome| {
            let mut b = security(
                MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY).ending(outcome),
                Screen::Change,
            );
            for text in ["pierre à feu", "une phrase neuve", "une phrase neuve"] {
                b.type_text(text);
                b.key(Key::Enter);
            }
            b.settle();
            security_on(b.keys.clone(), Screen::Change, b.wake.clone())
        };
        for (outcome, has, never) in [
            (Outcome::Settled, "Votre phrase est changée", "disque"),
            (Outcome::OldLeft, "pas pu être effacée", "non confirmé"),
            (Outcome::Unconfirmed, "Gardez les deux phrases", "changée"),
        ] {
            let b = change(Some(outcome));
            assert_eq!(b.app.screen(), Screen::Changed(outcome));
            let text = words(&b);
            assert!(text.contains(has) && !text.contains(never), "{text}");
        }
        let b = change(None);
        assert_eq!(b.app.screen(), Screen::Changed(Outcome::Unconfirmed));
    }

    /// Un service qui répond « fait » sans dire l'issue n'a rien confirmé :
    /// aucun mot de réussite, et la clé neuve est montrée quand même.
    #[test]
    fn a_change_without_an_outcome_is_never_a_success() {
        for polls in [0, 2] {
            let keys = || {
                MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY)
                    .without_outcome()
                    .slow(polls)
            };
            let mut b = security(keys(), Screen::Renew);
            b.type_text("pierre à feu");
            b.key(Key::Enter);
            for _ in 0..4 {
                b.turn();
            }
            b.follow();
            assert_eq!(b.app.screen(), Screen::Note(Outcome::Unconfirmed));
            assert!(!b.key_shown().is_empty(), "montrée quoi qu'il arrive");
            assert!(words(&b).contains("Clé neuve non confirmée"));
            let mut b = security(keys(), Screen::Change);
            for text in ["pierre à feu", "une phrase neuve", "une phrase neuve"] {
                b.type_text(text);
                b.key(Key::Enter);
            }
            for _ in 0..5 {
                b.turn();
            }
            let b = security_on(b.keys.clone(), Screen::Change, b.wake.clone());
            assert_eq!(b.app.screen(), Screen::Changed(Outcome::Unconfirmed));
            assert!(words(&b).contains("Changement non confirmé"));
        }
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

    /// « Afficher » montre le dernier champ tapé et lui rend le clavier ; le
    /// bouton suit le champ, et un clic sur « Masquer » le cache, bien que ce
    /// clic lui prenne d'abord le clavier.
    #[test]
    fn the_show_button_follows_the_field() {
        let mut b = bench(MemoryKeys::locked("pierre à feu", SAMPLE_RECOVERY));
        b.type_text("pierre");
        let field = b.app.id_of(Control::Secret).unwrap();
        let show = b.app.id_of(Control::Show).unwrap();
        let shown = |b: &Bench| b.ui.get::<SecretField>(field).unwrap().is_revealed();
        let label = |b: &Bench| {
            let t = b.ui.get::<Button>(show).unwrap().label();
            b.ui.texts().get(t).unwrap().to_vec()
        };
        // Comme `UiClient` : l'application voit l'entrée avant l'interface.
        let send = |b: &mut Bench, input| {
            assert!(!b.app.input(&mut b.ui, input));
            b.send(input);
        };
        let key = |b: &mut Bench, key| send(b, Input::KeyDown(key, Mods::default()));
        let mut work = b.ui.default_work();
        b.ui.frame(Size::new(WIDTH, 400), &mut work).unwrap();
        let at = b.ui.rect(show).unwrap();
        let at = jaspe_geom::Point::new(at.x0() + 5, at.y0() + 5);
        for want in [true, false, true] {
            send(&mut b, Input::PointerDown(at, jaspe_ui::Button::Primary));
            assert!(!shown(&b), "pressé, le bouton a pris le clavier");
            send(&mut b, Input::PointerUp(at, jaspe_ui::Button::Primary));
            assert_eq!(shown(&b), want);
            assert_eq!(b.ui.focused(), Some(field));
            let text: &[u8] = if want { b"Masquer" } else { b"Afficher" };
            assert_eq!(label(&b), text);
        }
        // Tab : le champ perd le clavier, le bouton propose de le montrer.
        key(&mut b, Key::Tab);
        b.app.settle(&mut b.ui);
        assert!(!shown(&b));
        assert_eq!(label(&b), b"Afficher");
        key(&mut b, Key::Space);
        assert!(shown(&b));
        // Pris par le service, puis retapé : masqué.
        key(&mut b, Key::Enter);
        b.settle();
        b.type_text("feu");
        assert!(!shown(&b), "une nouvelle saisie est masquée");
        // Grisé, le champ n'a plus le clavier : le bouton le dit aussitôt.
        SecretField::reveal(&mut b.ui, field, true);
        b.app.settle(&mut b.ui);
        assert_eq!(label(&b), b"Masquer");
        b.ui.set_disabled(field, true).unwrap();
        b.app.settle(&mut b.ui);
        assert_eq!(label(&b), b"Afficher");
        b.ui.set_disabled(field, false).unwrap();
        let mut work = b.ui.default_work();
        b.ui.set_focus(Some(field), true, &mut work).unwrap();
        // Une fenêtre rebâtie n'a que des champs masqués.
        SecretField::reveal(&mut b.ui, field, true);
        b.app.rebuild(&mut b.ui);
        assert!(!SecretField::any_revealed(&b.ui));
        // Pas même celui de la clé de secours, qui naissait montré.
        b.app.screen = Screen::Recovery;
        b.app.rebuild(&mut b.ui);
        b.type_text("0a1b");
        let field = b.app.id_of(Control::Secret).unwrap();
        assert!(!b.ui.get::<SecretField>(field).unwrap().is_revealed());
        let dots = "•".repeat(4);
        assert_eq!(SecretField::displayed(&b.ui, field), Some(dots.as_bytes()));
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
        assert!(!b.turn(), "le premier tour arme");
        assert_eq!(b.keys.borrow().misses(), 0);
        b.settle();
        assert!(b.wake.asking.get() == 0);
        assert!(b.secret_is_empty(Control::Secret), "vidée après l'essai");
        assert_eq!(b.keys.borrow().misses(), 1);
        assert!(b.asked().is_empty());
        b.wait_out();
        b.type_text("pierre à feu");
        b.key(Key::Enter);
        b.settle();
        assert!(b.keys.borrow().is_unlocked());
        assert_eq!(
            b.asked(),
            [ClientRequest::VolumeLocked(false), ClientRequest::Close]
        );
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
        // La clé a sa fenêtre à elle : « Déverrouillage » reste libre.
        assert_eq!(b.app.screen(), Screen::Choose);
        b.follow();
        assert_eq!(b.app.screen(), Screen::Note(Outcome::Settled));
        assert_eq!(b.key_shown(), SAMPLE_RECOVERY.as_bytes());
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
        assert!(b.key_shown().is_empty(), "la clé est effacée");
        assert!(b.app.key_lines.is_empty());
        assert!(b.keys.borrow().is_unlocked());
    }
}
