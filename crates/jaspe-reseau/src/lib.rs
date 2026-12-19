//! Le réseau vu par l'interface de Silex, sans dépendre d'un noyau :
//!
//! - ce que l'interface montre et demande, derrière le trait [`Network`] :
//!   l'état de la connexion ([`Status`]), les réseaux Wi-Fi visibles
//!   ([`Visible`]), se connecter, donner la phrase secrète demandée, se
//!   déconnecter, oublier un réseau, relancer un balayage ;
//! - le protocole entre le service `reseau` de l'assemblage et le bureau
//!   ([`wire`], messages de 256 octets au plus), le client qui le parle
//!   sur un [`Link`] ([`Client`]) et le côté service ([`serve`]) ;
//! - un faux réseau pour les essais ([`fake::SimNetwork`]).
//!
//! La phrase secrète ne fait que passer : jamais dans une forme de
//! débogage ni un journal, mise à zéro dans les tampons du client après
//! l'envoi. Les phases, les sécurités et les échecs reprennent ceux du
//! gestionnaire de réseau de Silex (Tourmaline), simplifiés pour
//! l'interface.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

extern crate alloc;

pub mod fake;
pub mod wire;

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

pub use wire::serve;

/// Phrase secrète la plus longue (une clé brute de 64 chiffres
/// hexadécimaux) ; une phrase WPA a de 8 à 63 caractères ASCII
/// imprimables.
pub const MAX_PASSPHRASE: usize = 64;
/// Réseaux visibles rendus au plus.
pub const MAX_VISIBLE: usize = 64;

/// Où en est la connexion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Aucune connexion.
    Disconnected,
    /// Association, authentification ou demande d'adresse en cours.
    Connecting,
    /// Le réseau visé attend une phrase secrète ([`Network::passphrase`]).
    AwaitingPassphrase,
    /// Connecté, adresse obtenue.
    Connected,
}

/// Pourquoi la phrase secrète est demandée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prompt {
    /// Aucune n'est connue pour ce réseau.
    Missing,
    /// Celle qui a été donnée a été refusée par le point d'accès.
    Rejected,
}

/// Ce qui a échoué la dernière fois.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Le point d'accès n'a pas accepté l'association.
    Association,
    /// L'authentification n'a pas abouti (phrase refusée).
    Authentication,
    /// Aucune adresse obtenue.
    Addressing,
}

/// Sécurité annoncée par un réseau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    /// Ouvert, sans chiffrement.
    Open,
    /// WEP : cassé, jamais pris en charge.
    Wep,
    /// WPA2-Personnel.
    Wpa2Personal,
    /// WPA3-Personnel : pas encore pris en charge.
    Wpa3Personal,
    /// 802.1X (entreprise) : pas encore pris en charge.
    Enterprise,
}

impl Security {
    /// Toutes, dans l'ordre de leur numéro sur le fil.
    pub const ALL: [Self; 5] = [
        Self::Open,
        Self::Wep,
        Self::Wpa2Personal,
        Self::Wpa3Personal,
        Self::Enterprise,
    ];

    /// Faut-il une phrase secrète ?
    #[must_use]
    pub const fn needs_passphrase(self) -> bool {
        !matches!(self, Self::Open)
    }

    /// Silex sait-il s'y connecter ?
    #[must_use]
    pub const fn is_supported(self) -> bool {
        matches!(self, Self::Open | Self::Wpa2Personal)
    }

    /// Son nom, pour l'interface.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Open => "ouvert",
            Self::Wep => "WEP",
            Self::Wpa2Personal => "WPA2",
            Self::Wpa3Personal => "WPA3",
            Self::Enterprise => "entreprise",
        }
    }
}

/// Force d'un signal, pour l'interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strength {
    /// Au-dessus de −55 dBm.
    Strong,
    /// De −70 à −55 dBm.
    Fair,
    /// Sous −70 dBm.
    Weak,
}

impl Strength {
    /// La force d'un signal de `dbm`.
    #[must_use]
    pub const fn of(dbm: i8) -> Self {
        if dbm > -55 {
            Self::Strong
        } else if dbm >= -70 {
            Self::Fair
        } else {
            Self::Weak
        }
    }

    /// Son nom, pour l'interface.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Strong => "signal fort",
            Self::Fair => "signal moyen",
            Self::Weak => "signal faible",
        }
    }
}

/// Un réseau Wi-Fi visible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visible {
    /// Son nom (32 octets au plus).
    pub ssid: String,
    /// Puissance reçue, en dBm.
    pub signal_dbm: i8,
    /// Sécurité annoncée.
    pub security: Security,
    /// Une phrase secrète est-elle gardée pour lui ?
    pub known: bool,
}

/// Adresse IPv4 et longueur du préfixe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Address {
    /// L'adresse.
    pub ip: [u8; 4],
    /// Longueur du préfixe (0 à 32).
    pub prefix: u8,
}

impl Address {
    /// `ip/prefix`.
    #[must_use]
    pub const fn new(ip: [u8; 4], prefix: u8) -> Self {
        Self { ip, prefix }
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d] = self.ip;
        write!(f, "{a}.{b}.{c}.{d}/{}", self.prefix)
    }
}

/// L'état, pour l'interface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// La connexion.
    pub phase: Phase,
    /// L'interface est-elle sans fil (sinon Ethernet) ?
    pub wifi: bool,
    /// Le réseau visé ou rejoint.
    pub ssid: Option<String>,
    /// L'adresse, une fois connecté.
    pub address: Option<Address>,
    /// Pourquoi la phrase est demandée, en [`Phase::AwaitingPassphrase`].
    pub prompt: Option<Prompt>,
    /// Le dernier échec, s'il y en a eu un depuis la dernière demande.
    pub failure: Option<Failure>,
}

/// Refus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Le service ne répond pas.
    Unavailable,
    /// Pas maintenant, ou pas ce réseau (sécurité non prise en charge,
    /// aucune phrase attendue).
    Refused,
    /// Phrase de longueur ou de caractères refusés (8 à 63 caractères
    /// ASCII imprimables, ou 64 chiffres hexadécimaux).
    BadPassphrase,
    /// Réseau inconnu.
    Unknown,
    /// Demande ou réponse mal formée.
    Malformed,
}

/// La phrase a-t-elle une forme acceptable ?
#[must_use]
pub fn passphrase_is_valid(secret: &[u8]) -> bool {
    let raw_key = secret.len() == MAX_PASSPHRASE && secret.iter().all(u8::is_ascii_hexdigit);
    raw_key
        || ((8..MAX_PASSPHRASE).contains(&secret.len())
            && secret.iter().all(|b| (0x20..=0x7e).contains(b)))
}

/// Le réseau, tel que l'interface s'en sert.
pub trait Network {
    /// L'état de la connexion.
    ///
    /// # Errors
    /// [`Error::Unavailable`] si le service ne répond pas.
    fn status(&mut self) -> Result<Status, Error>;

    /// Les réseaux visibles au dernier balayage, du plus fort au plus
    /// faible, [`MAX_VISIBLE`] au plus, ajoutés à `out`.
    ///
    /// # Errors
    /// [`Error::Unavailable`].
    fn networks(&mut self, out: &mut Vec<Visible>) -> Result<(), Error>;

    /// Relance un balayage.
    ///
    /// # Errors
    /// [`Error::Unavailable`].
    fn scan(&mut self) -> Result<(), Error>;

    /// Se connecte à `ssid` ; s'il faut une phrase, l'état passe en
    /// [`Phase::AwaitingPassphrase`].
    ///
    /// # Errors
    /// [`Error::Unknown`], [`Error::Refused`], [`Error::Unavailable`].
    fn connect(&mut self, ssid: &str) -> Result<(), Error>;

    /// Donne la phrase attendue pour `ssid`, gardée par le service si
    /// `remember` (une fois acceptée par le point d'accès seulement).
    ///
    /// # Errors
    /// [`Error::BadPassphrase`], [`Error::Refused`] (aucune phrase
    /// attendue pour ce réseau), [`Error::Unavailable`].
    fn passphrase(&mut self, ssid: &str, secret: &[u8], remember: bool) -> Result<(), Error>;

    /// Se déconnecte.
    ///
    /// # Errors
    /// [`Error::Unavailable`].
    fn disconnect(&mut self) -> Result<(), Error>;

    /// Oublie la phrase gardée pour `ssid` (et s'en déconnecte).
    ///
    /// # Errors
    /// [`Error::Unknown`], [`Error::Unavailable`].
    fn forget(&mut self, ssid: &str) -> Result<(), Error>;
}

/// Le lien ne répond pas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkError;

/// Un aller-retour d'octets vers le service : `request` part, la réponse
/// arrive dans `reply` (vidé d'abord), [`wire::MAX_MESSAGE`] octets au
/// plus dans chaque sens.
pub trait Link {
    /// Un appel.
    ///
    /// # Errors
    /// [`LinkError`] si le service ne répond pas.
    fn call(&mut self, request: &[u8], reply: &mut Vec<u8>) -> Result<(), LinkError>;
}

/// Met à zéro puis vide.
pub(crate) fn wipe(bytes: &mut Vec<u8>) {
    for b in bytes.iter_mut() {
        // `black_box` : l'écriture n'est pas ôtée comme inutile.
        *b = core::hint::black_box(0);
    }
    bytes.clear();
}

/// [`Network`] par le protocole, sur un [`Link`].
pub struct Client<L> {
    link: L,
    request: Vec<u8>,
    reply: Vec<u8>,
}

impl<L: Link> Client<L> {
    /// Sur `link`.
    pub fn new(link: L) -> Self {
        Self {
            link,
            request: Vec::with_capacity(wire::MAX_MESSAGE),
            reply: Vec::with_capacity(wire::MAX_MESSAGE),
        }
    }

    /// Le lien.
    pub const fn link(&self) -> &L {
        &self.link
    }

    /// Le lien, modifiable.
    pub const fn link_mut(&mut self) -> &mut L {
        &mut self.link
    }

    /// Le tampon des demandes tel qu'il reste après le dernier appel
    /// (mis à zéro puis vidé) : pour vérifier qu'aucune phrase n'y reste.
    #[must_use]
    pub fn buffer(&self) -> &[u8] {
        &self.request
    }

    /// Envoie `request` ; la réponse, sans son octet d'état, est dans
    /// `self.reply[1..]`.
    fn call(&mut self, request: &wire::Request<'_>) -> Result<(), Error> {
        self.request.clear();
        let encoded = request.encode(&mut self.request);
        let answer = match encoded {
            Ok(()) => self
                .link
                .call(&self.request, &mut self.reply)
                .map_err(|_| Error::Unavailable),
            Err(_) => Err(Error::Malformed),
        };
        // La phrase ne reste pas dans le tampon des demandes.
        wipe(&mut self.request);
        answer?;
        match self.reply.first() {
            Some(&wire::OK) => Ok(()),
            Some(&code) => Err(wire::error_of(code)),
            None => Err(Error::Malformed),
        }
    }
}

impl<L: Link> Network for Client<L> {
    fn status(&mut self) -> Result<Status, Error> {
        self.call(&wire::Request::Status)?;
        wire::decode_status(self.reply.get(1..).unwrap_or_default()).ok_or(Error::Malformed)
    }

    fn networks(&mut self, out: &mut Vec<Visible>) -> Result<(), Error> {
        let start = out.len();
        loop {
            let from =
                u8::try_from(out.len().saturating_sub(start)).map_err(|_| Error::Malformed)?;
            self.call(&wire::Request::Networks { from })?;
            let (total, page) = wire::decode_networks(self.reply.get(1..).unwrap_or_default())
                .ok_or(Error::Malformed)?;
            let empty = page.is_empty();
            out.extend(page);
            let got = out.len().saturating_sub(start);
            if got >= usize::from(total) || got >= MAX_VISIBLE || empty {
                out.truncate(start.saturating_add(MAX_VISIBLE));
                return Ok(());
            }
        }
    }

    fn scan(&mut self) -> Result<(), Error> {
        self.call(&wire::Request::Scan)
    }

    fn connect(&mut self, ssid: &str) -> Result<(), Error> {
        self.call(&wire::Request::Connect(ssid))
    }

    fn passphrase(&mut self, ssid: &str, secret: &[u8], remember: bool) -> Result<(), Error> {
        if !passphrase_is_valid(secret) {
            return Err(Error::BadPassphrase);
        }
        self.call(&wire::Request::Passphrase {
            ssid,
            secret,
            remember,
        })
    }

    fn disconnect(&mut self) -> Result<(), Error> {
        self.call(&wire::Request::Disconnect)
    }

    fn forget(&mut self, ssid: &str) -> Result<(), Error> {
        self.call(&wire::Request::Forget(ssid))
    }
}
