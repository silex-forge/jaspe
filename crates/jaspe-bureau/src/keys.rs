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
}

impl KeysError {
    /// Phrase montrée à l'utilisateur.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::WrongSecret => "Phrase incorrecte. Essayez à nouveau.",
            Self::NoEntropy => "Cette machine ne peut pas chiffrer pour l'instant.",
            Self::Denied => "Ce bureau n'a pas le droit de gérer les clés.",
            Self::Unavailable => "Le service des clés ne répond pas.",
        }
    }
}

/// Le service des clés, vu du dialogue. Chaque appel est borné : il rend
/// la main sans attendre l'utilisateur (le calcul de la clé d'une phrase
/// prend pourtant son temps : le dialogue le dit avant de l'attendre).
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
}
