//! Ce que le dialogue de déverrouillage demande au service des clés.
//!
//! Le bureau ne connaît ni la façon de chiffrer ni la forme de la clé de
//! secours : la plateforme lui donne un [`Keys`] (le service d'Ardoise, à
//! terme ; [`crate::fake::MemoryKeys`] sur l'hôte), et le dialogue ne
//! parle qu'à lui.
//!
//! **Secrets.** Une phrase ou une clé de secours ne passe que par des
//! tranches d'octets, jamais par un texte de l'interface ni par le
//! journal. Celui qui les tient les met à zéro dès qu'il s'en est servi.

use alloc::vec::Vec;

/// État du chiffrement du volume des fichiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyState {
    /// Volume en clair : rien à déverrouiller, mais il peut être protégé.
    Clear,
    /// Chiffré, fermé : le dossier personnel ne se lit pas.
    Locked,
    /// Chiffré, ouvert.
    Unlocked,
}

/// Refus du service des clés.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeysError {
    /// La phrase ou la clé de secours n'ouvre rien. Le service n'en dit
    /// pas davantage, le dialogue non plus.
    WrongSecret,
    /// La machine n'a pas de quoi tirer le hasard d'une clé : rien n'est
    /// chiffré.
    NoEntropy,
    /// Le service refuse cette demande à l'application.
    Denied,
    /// Le service ne répond pas, ou répond n'importe quoi.
    Unavailable,
    /// La demande est partie, sa réponse s'est perdue : on ne sait pas si
    /// elle a été suivie d'effet. Ni une réussite, ni un refus : le dialogue
    /// dit quoi garder et quoi essayer.
    Lost,
    /// Une demande précédente n'est pas encore rendue : le service n'en
    /// accepte pas de seconde (`start` la refuse).
    Busy,
}

impl KeysError {
    /// Phrase montrée à l'utilisateur.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::WrongSecret => "Phrase incorrecte. Essayez à nouveau.",
            Self::NoEntropy => {
                "Cette machine ne peut pas tirer de hasard pour l'instant : rien n'a été changé."
            }
            Self::Denied => "Ce bureau n'a pas le droit de gérer les clés.",
            Self::Unavailable => "Le service des clés ne répond pas.",
            Self::Lost => "Réponse perdue : on ne sait pas si la demande a été suivie d'effet.",
            Self::Busy => "Une demande précédente est encore en cours. Patientez un instant.",
        }
    }
}

/// Ce que le disque a fait d'un secret changé (phrase ou clé de secours).
/// Une réponse perdue n'en est pas une : [`KeysError::Lost`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// Acquis : le neuf vaut, l'ancien ne vaut plus.
    Settled,
    /// Acquis, mais l'ancien secret est resté sur le disque.
    OldLeft,
    /// Le disque n'a pas confirmé : un seul des deux ouvrira, on ne sait pas
    /// lequel. **Pas une réussite.**
    Unconfirmed,
}

/// Une demande au service des clés, pour [`Keys::start`]. Les secrets sont
/// prêtés en tranches : le service les copie dans son message, l'appelant
/// les met à zéro dès que `start` a rendu la main.
#[derive(Clone, Copy)]
pub enum KeysCall<'a> {
    /// [`Keys::unlock`].
    Unlock(&'a [u8]),
    /// [`Keys::unlock_with_recovery`].
    UnlockWithRecovery(&'a [u8]),
    /// [`Keys::activate`].
    Activate(&'a [u8]),
    /// [`Keys::change_passphrase`].
    ChangePassphrase {
        /// La phrase actuelle.
        old: &'a [u8],
        /// La phrase neuve.
        new: &'a [u8],
    },
    /// [`Keys::new_recovery`].
    NewRecovery(&'a [u8]),
    /// [`Keys::lock`].
    Lock,
}

// Jamais le contenu d'un secret dans un `Debug`.
impl core::fmt::Debug for KeysCall<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Unlock(_) => "KeysCall::Unlock(..)",
            Self::UnlockWithRecovery(_) => "KeysCall::UnlockWithRecovery(..)",
            Self::Activate(_) => "KeysCall::Activate(..)",
            Self::ChangePassphrase { .. } => "KeysCall::ChangePassphrase(..)",
            Self::NewRecovery(_) => "KeysCall::NewRecovery(..)",
            Self::Lock => "KeysCall::Lock",
        })
    }
}

/// La réponse d'une demande qui a réussi.
#[derive(Clone, PartialEq, Eq)]
pub enum KeysReply {
    /// Fait. En réponse à un changement de phrase, l'issue manque : le
    /// dialogue le tient pour non confirmé.
    Done,
    /// Fait, avec le texte d'une clé de secours à montrer une fois : la
    /// réponse à [`KeysCall::Activate`]. En réponse à
    /// [`KeysCall::NewRecovery`], l'issue manque : non confirmée.
    Recovery(Vec<u8>),
    /// La réponse à [`KeysCall::ChangePassphrase`].
    Changed(Outcome),
    /// La réponse à [`KeysCall::NewRecovery`] : la clé neuve, à montrer une
    /// fois **quelle que soit l'issue** (rien ne la rendra plus).
    Renewed(Vec<u8>, Outcome),
}

impl core::fmt::Debug for KeysReply {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Done => "KeysReply::Done",
            Self::Recovery(_) => "KeysReply::Recovery(..)",
            Self::Changed(outcome) => return write!(f, "KeysReply::Changed({outcome:?})"),
            Self::Renewed(_, outcome) => {
                return write!(f, "KeysReply::Renewed(.., {outcome:?})");
            }
        })
    }
}

/// Ce que rend [`Keys::start`].
#[derive(Debug, PartialEq, Eq)]
pub enum Started {
    /// La réponse est déjà là (service synchrone).
    Done(Result<KeysReply, KeysError>),
    /// La demande est partie : la réponse viendra par [`Keys::poll`].
    Waiting,
}

/// Le service des clés, vu de la session du bureau.
///
/// [`Keys::state`], [`Keys::lock`], [`Keys::start`], [`Keys::poll`],
/// [`Keys::deadline`] et [`Keys::abandon`] sont appelées **dans la boucle du
/// bureau** : elles rendent la main sans attendre. Jaspe ne peut pas
/// l'imposer ; « verrouiller à tout instant » en dépend. Les autres méthodes
/// ne sont appelées que par le corps par défaut de `start`.
pub trait Keys {
    /// L'état du volume.
    ///
    /// # Errors
    /// [`KeysError::Unavailable`] ou [`KeysError::Denied`].
    fn state(&mut self) -> Result<KeyState, KeysError>;

    /// Déverrouille par la phrase.
    ///
    /// # Errors
    /// [`KeysError::WrongSecret`], ou tout autre refus du service.
    fn unlock(&mut self, phrase: &[u8]) -> Result<(), KeysError>;

    /// Déverrouille par la clé de secours, telle que l'utilisateur l'a
    /// tapée (chiffres, tirets, espaces : le service la lit).
    ///
    /// # Errors
    /// [`KeysError::WrongSecret`] (y compris une clé mal formée), ou tout
    /// autre refus du service.
    fn unlock_with_recovery(&mut self, key: &[u8]) -> Result<(), KeysError>;

    /// Protège un volume en clair sous `phrase`, **en le reformatant**, et
    /// rend le texte de la clé de secours, à montrer une fois ; l'appelant
    /// le met à zéro dès qu'il l'a montré.
    ///
    /// # Errors
    /// [`KeysError::NoEntropy`], ou tout autre refus du service.
    fn activate(&mut self, phrase: &[u8]) -> Result<Vec<u8>, KeysError>;

    /// Change la phrase d'un volume **ouvert** : `old` est vérifiée, la clé
    /// du volume est ré-enveloppée sous `new`. La clé de secours reste
    /// valable. Rend ce que le disque en a fait. Par défaut : le service ne
    /// le fait pas.
    ///
    /// # Errors
    /// [`KeysError::Lost`] (demande partie, réponse perdue),
    /// [`KeysError::WrongSecret`] (`old` fausse), [`KeysError::Denied`] (par
    /// défaut, ou volume non ouvert), ou tout autre refus du service.
    fn change_passphrase(&mut self, old: &[u8], new: &[u8]) -> Result<Outcome, KeysError> {
        let _ = (old, new);
        Err(KeysError::Denied)
    }

    /// Tire une clé de secours **neuve** après avoir vérifié `phrase`, et
    /// rend son texte, à montrer une fois, avec ce que le disque en a fait
    /// (l'ancienne ne vaut plus une fois l'issue acquise) ; comme
    /// [`Keys::activate`], l'appelant le met à zéro dès qu'il l'a montré.
    /// Par défaut : le service ne le fait pas.
    ///
    /// # Errors
    /// [`KeysError::Lost`] (demande partie, réponse perdue, aucune clé),
    /// [`KeysError::WrongSecret`], [`KeysError::NoEntropy`],
    /// [`KeysError::Denied`] (par défaut), ou tout autre refus.
    fn new_recovery(&mut self, phrase: &[u8]) -> Result<(Vec<u8>, Outcome), KeysError> {
        let _ = phrase;
        Err(KeysError::Denied)
    }

    /// Verrouille tout de suite : la clé du volume est oubliée, `state`
    /// rend `Locked`, les fichiers répondent « verrouillé ». Par défaut :
    /// le service ne le fait pas. Permis **pendant une demande en vol**
    /// ([`Keys::start`]), dont la réponse viendra quand même par
    /// [`Keys::poll`] : une phrase ou une clé pas encore prise est
    /// **retirée** et répond [`KeysError::Busy`] ; prise, le verrouillage est
    /// exécuté juste après elle. Appelé même si `state` rend déjà `Locked`
    /// (une lecture gardée est peut-être en retard) : idempotent. Jamais sur
    /// un volume en clair, sauf pendant sa première protection.
    ///
    /// # Errors
    /// Quelle que soit l'erreur, le bureau ferme ses vues et ne les rouvre
    /// que sur une phrase ou une clé acceptée. [`KeysError::Unavailable`] ou
    /// [`KeysError::Lost`] : le verrouillage a peut-être eu lieu.
    /// [`KeysError::Denied`] (par défaut) ou tout autre refus : le service
    /// tient encore le volume ouvert, et le bureau le dit. Il redemande tant
    /// que `state` rend `Unlocked`.
    fn lock(&mut self) -> Result<(), KeysError> {
        Err(KeysError::Denied)
    }

    /// Lance une demande **sans attendre sa réponse**. Il copie les secrets
    /// prêtés dans son message, met sa copie à zéro, rend `Started::Waiting`
    /// et répond par [`Keys::poll`].
    ///
    /// Le corps par défaut fait l'appel synchrone sur place : il ne convient
    /// qu'à un service qui répond à l'instant (essais, démonstration). Une
    /// dérivation de clé ou une rotation y arrêterait **tout le bureau**,
    /// verrouillage compris.
    fn start(&mut self, call: KeysCall<'_>) -> Started {
        Started::Done(match call {
            KeysCall::Unlock(p) => self.unlock(p).map(|()| KeysReply::Done),
            KeysCall::UnlockWithRecovery(k) => {
                self.unlock_with_recovery(k).map(|()| KeysReply::Done)
            }
            KeysCall::Activate(p) => self.activate(p).map(KeysReply::Recovery),
            KeysCall::ChangePassphrase { old, new } => {
                self.change_passphrase(old, new).map(KeysReply::Changed)
            }
            KeysCall::NewRecovery(p) => self
                .new_recovery(p)
                .map(|(key, outcome)| KeysReply::Renewed(key, outcome)),
            KeysCall::Lock => self.lock().map(|()| KeysReply::Done),
        })
    }

    /// Combien de temps attendre la réponse de `call`, en millisecondes,
    /// lu juste avant [`Keys::start`] ; `None` : sans limite, le service
    /// s'engage à répondre un jour, même par une erreur. Passé ce délai,
    /// l'utilisateur apprend que la réponse manque, et le bureau appelle
    /// [`Keys::abandon`]. Par défaut : soixante secondes.
    fn deadline(&self, call: &KeysCall<'_>) -> Option<u64> {
        let _ = call;
        Some(crate::unlock::REPLY_DEADLINE_MS)
    }

    /// Abandonne la demande en vol, dont l'échéance est passée. `true` :
    /// c'est fait, sa réponse ne viendra **jamais** par [`Keys::poll`], et
    /// `start` accepte la suivante. `false` : pas possible, et le service
    /// **doit** alors finir par répondre, même par une erreur ; la question
    /// revient à chaque tour, et aucune autre demande ne part d'ici là. Ne
    /// dit rien de l'effet de la demande : elle a pu aboutir. Rend la main
    /// sans attendre.
    ///
    /// Un service dont `start` rend `Waiting` et qui peut perdre une réponse
    /// (processus mort, canal rompu) écrit cette méthode. Par défaut :
    /// `false`.
    fn abandon(&mut self) -> bool {
        false
    }

    /// La réponse de la demande lancée par [`Keys::start`] (`Waiting`) :
    /// `None` tant qu'elle n'est pas arrivée, sans jamais attendre. La
    /// session la relève, que la fenêtre qui a demandé soit là ou non.
    fn poll(&mut self) -> Option<Result<KeysReply, KeysError>> {
        None
    }
}

/// Aucun service des clés : il n'apprend rien et refuse tout.
pub(crate) struct NoKeys;

impl Keys for NoKeys {
    fn state(&mut self) -> Result<KeyState, KeysError> {
        Err(KeysError::Busy)
    }

    fn unlock(&mut self, _: &[u8]) -> Result<(), KeysError> {
        Err(KeysError::Denied)
    }

    fn unlock_with_recovery(&mut self, _: &[u8]) -> Result<(), KeysError> {
        Err(KeysError::Denied)
    }

    fn activate(&mut self, _: &[u8]) -> Result<Vec<u8>, KeysError> {
        Err(KeysError::Denied)
    }
}
