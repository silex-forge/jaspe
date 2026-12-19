//! Le protocole entre le service `reseau` et le bureau : une demande, une
//! réponse, [`MAX_MESSAGE`] octets au plus chacune (le tampon de messages
//! de Basalte). Entiers en petit-boutiste, textes précédés de leur
//! longueur sur un octet.
//!
//! | Code | Demande | Corps | Réponse après [`OK`] |
//! |---|---|---|---|
//! | 1 | `Status` | — | phase, drapeaux, invite, échec, ssid, adresse |
//! | 2 | `Networks` | rang du premier | total, nombre, réseaux |
//! | 3 | `Scan` | — | — |
//! | 4 | `Connect` | ssid | — |
//! | 5 | `Passphrase` | ssid, garder, phrase | — |
//! | 6 | `Disconnect` | — | — |
//! | 7 | `Forget` | ssid | — |
//!
//! État (`Status`) : phase (0 déconnecté, 1 connexion, 2 phrase attendue,
//! 3 connecté) ; drapeaux (bit 0 sans fil, bit 1 ssid présent, bit 2
//! adresse présente) ; invite (0 aucune, 1 absente, 2 refusée) ; échec
//! (0 aucun, 1 association, 2 authentification, 3 adresse) ; ssid ;
//! adresse (4 octets) et préfixe (1 octet) si le drapeau le dit.
//!
//! Réseau (`Networks`) : ssid, signal (dBm, octet signé), sécurité (rang
//! dans [`crate::Security::ALL`]), connu (0 ou 1).
//!
//! Un refus est un seul octet : [`UNAVAILABLE`], [`REFUSED`],
//! [`BAD_PASSPHRASE`], [`UNKNOWN`] ou [`MALFORMED`].
//!
//! La phrase secrète d'une demande `Passphrase` ne figure dans aucune
//! forme de débogage ; le service met à zéro le tampon où il l'a lue.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::{
    Address, Error, Failure, MAX_PASSPHRASE, MAX_VISIBLE, Network, Phase, Prompt, Security, Status,
    Visible,
};

/// Taille d'un message au plus.
pub const MAX_MESSAGE: usize = 256;
/// Nom de réseau le plus long (octets).
pub const MAX_SSID: usize = 32;

/// Réponse acceptée.
pub const OK: u8 = 0;
/// Refus : [`Error::Unavailable`].
pub const UNAVAILABLE: u8 = 1;
/// Refus : [`Error::Refused`].
pub const REFUSED: u8 = 2;
/// Refus : [`Error::BadPassphrase`].
pub const BAD_PASSPHRASE: u8 = 3;
/// Refus : [`Error::Unknown`].
pub const UNKNOWN: u8 = 4;
/// Refus : [`Error::Malformed`].
pub const MALFORMED: u8 = 5;

/// Le refus que dit `code`.
#[must_use]
pub const fn error_of(code: u8) -> Error {
    match code {
        UNAVAILABLE => Error::Unavailable,
        REFUSED => Error::Refused,
        BAD_PASSPHRASE => Error::BadPassphrase,
        UNKNOWN => Error::Unknown,
        _ => Error::Malformed,
    }
}

/// Le code d'un refus.
#[must_use]
pub const fn code_of(error: Error) -> u8 {
    match error {
        Error::Unavailable => UNAVAILABLE,
        Error::Refused => REFUSED,
        Error::BadPassphrase => BAD_PASSPHRASE,
        Error::Unknown => UNKNOWN,
        Error::Malformed => MALFORMED,
    }
}

/// Une demande.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Request<'a> {
    /// L'état.
    Status,
    /// Les réseaux visibles à partir du rang `from`.
    Networks {
        /// Rang du premier réseau voulu.
        from: u8,
    },
    /// Relancer un balayage.
    Scan,
    /// Se connecter.
    Connect(&'a str),
    /// La phrase secrète attendue.
    Passphrase {
        /// Le réseau.
        ssid: &'a str,
        /// La phrase.
        secret: &'a [u8],
        /// La garder une fois acceptée.
        remember: bool,
    },
    /// Se déconnecter.
    Disconnect,
    /// Oublier un réseau.
    Forget(&'a str),
}

impl fmt::Debug for Request<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Status => f.write_str("Status"),
            Self::Networks { from } => f.debug_struct("Networks").field("from", from).finish(),
            Self::Scan => f.write_str("Scan"),
            Self::Connect(s) => f.debug_tuple("Connect").field(s).finish(),
            // Jamais la phrase, ni sa longueur.
            Self::Passphrase { ssid, remember, .. } => f
                .debug_struct("Passphrase")
                .field("ssid", ssid)
                .field("remember", remember)
                .finish_non_exhaustive(),
            Self::Disconnect => f.write_str("Disconnect"),
            Self::Forget(s) => f.debug_tuple("Forget").field(s).finish(),
        }
    }
}

/// La demande ne tient pas dans un message (nom ou phrase trop longs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLong;

fn put_str(out: &mut Vec<u8>, s: &[u8], max: usize) -> Result<(), TooLong> {
    if s.len() > max {
        return Err(TooLong);
    }
    out.push(u8::try_from(s.len()).map_err(|_| TooLong)?);
    out.extend_from_slice(s);
    Ok(())
}

impl<'a> Request<'a> {
    /// Ajoute la demande à `out`.
    ///
    /// # Errors
    /// [`TooLong`] si un nom dépasse [`MAX_SSID`] octets ou la phrase
    /// [`MAX_PASSPHRASE`].
    pub fn encode(&self, out: &mut Vec<u8>) -> Result<(), TooLong> {
        match *self {
            Self::Status => out.push(1),
            Self::Networks { from } => out.extend_from_slice(&[2, from]),
            Self::Scan => out.push(3),
            Self::Connect(ssid) => {
                out.push(4);
                put_str(out, ssid.as_bytes(), MAX_SSID)?;
            }
            Self::Passphrase {
                ssid,
                secret,
                remember,
            } => {
                out.push(5);
                put_str(out, ssid.as_bytes(), MAX_SSID)?;
                out.push(u8::from(remember));
                put_str(out, secret, MAX_PASSPHRASE)?;
            }
            Self::Disconnect => out.push(6),
            Self::Forget(ssid) => {
                out.push(7);
                put_str(out, ssid.as_bytes(), MAX_SSID)?;
            }
        }
        Ok(())
    }

    /// La demande que portent `bytes` ; `None` si elle est mal formée ou
    /// suivie d'autres octets.
    #[must_use]
    pub fn decode(bytes: &'a [u8]) -> Option<Self> {
        let mut r = Reader { bytes };
        let request = match r.byte()? {
            1 => Self::Status,
            2 => Self::Networks { from: r.byte()? },
            3 => Self::Scan,
            4 => Self::Connect(r.str(MAX_SSID)?),
            5 => {
                let ssid = r.str(MAX_SSID)?;
                let remember = match r.byte()? {
                    0 => false,
                    1 => true,
                    _ => return None,
                };
                let secret = r.bytes(MAX_PASSPHRASE)?;
                Self::Passphrase {
                    ssid,
                    secret,
                    remember,
                }
            }
            6 => Self::Disconnect,
            7 => Self::Forget(r.str(MAX_SSID)?),
            _ => return None,
        };
        r.bytes.is_empty().then_some(request)
    }
}

/// Lecture bornée.
struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (&b, rest) = self.bytes.split_first()?;
        self.bytes = rest;
        Some(b)
    }

    fn bytes(&mut self, max: usize) -> Option<&'a [u8]> {
        let len = usize::from(self.byte()?);
        if len > max {
            return None;
        }
        let (head, rest) = self.bytes.split_at_checked(len)?;
        self.bytes = rest;
        Some(head)
    }

    fn str(&mut self, max: usize) -> Option<&'a str> {
        core::str::from_utf8(self.bytes(max)?).ok()
    }
}

/// Ajoute l'état à `out`.
fn put_status(out: &mut Vec<u8>, s: &Status) {
    let phase = match s.phase {
        Phase::Disconnected => 0,
        Phase::Connecting => 1,
        Phase::AwaitingPassphrase => 2,
        Phase::Connected => 3,
    };
    let ssid = s
        .ssid
        .as_deref()
        .filter(|n| n.len() <= MAX_SSID)
        .unwrap_or_default();
    let flags =
        u8::from(s.wifi) | (u8::from(s.ssid.is_some()) << 1) | (u8::from(s.address.is_some()) << 2);
    let prompt = match s.prompt {
        None => 0,
        Some(Prompt::Missing) => 1,
        Some(Prompt::Rejected) => 2,
    };
    let failure = match s.failure {
        None => 0,
        Some(Failure::Association) => 1,
        Some(Failure::Authentication) => 2,
        Some(Failure::Addressing) => 3,
    };
    out.extend_from_slice(&[phase, flags, prompt, failure]);
    let _ = put_str(out, ssid.as_bytes(), MAX_SSID);
    if let Some(a) = s.address {
        out.extend_from_slice(&a.ip);
        out.push(a.prefix.min(32));
    }
}

/// L'état que porte une réponse (sans son octet [`OK`]).
#[must_use]
pub fn decode_status(bytes: &[u8]) -> Option<Status> {
    let mut r = Reader { bytes };
    let phase = match r.byte()? {
        0 => Phase::Disconnected,
        1 => Phase::Connecting,
        2 => Phase::AwaitingPassphrase,
        3 => Phase::Connected,
        _ => return None,
    };
    let flags = r.byte()?;
    let prompt = match r.byte()? {
        0 => None,
        1 => Some(Prompt::Missing),
        2 => Some(Prompt::Rejected),
        _ => return None,
    };
    let failure = match r.byte()? {
        0 => None,
        1 => Some(Failure::Association),
        2 => Some(Failure::Authentication),
        3 => Some(Failure::Addressing),
        _ => return None,
    };
    let ssid = r.str(MAX_SSID)?;
    let address = if flags & 4 != 0 {
        let ip = [r.byte()?, r.byte()?, r.byte()?, r.byte()?];
        let prefix = r.byte()?;
        if prefix > 32 {
            return None;
        }
        Some(Address::new(ip, prefix))
    } else {
        None
    };
    r.bytes.is_empty().then(|| Status {
        phase,
        wifi: flags & 1 != 0,
        ssid: (flags & 2 != 0).then(|| String::from(ssid)),
        address,
        prompt,
        failure,
    })
}

/// Les réseaux qu'une réponse porte (sans son octet [`OK`]) : le total
/// connu du service et la page.
#[must_use]
pub fn decode_networks(bytes: &[u8]) -> Option<(u8, Vec<Visible>)> {
    let mut r = Reader { bytes };
    let total = r.byte()?;
    let count = r.byte()?;
    let mut out = Vec::with_capacity(usize::from(count).min(MAX_VISIBLE));
    for _ in 0..count {
        let ssid = String::from(r.str(MAX_SSID)?);
        let signal_dbm = i8::from_le_bytes([r.byte()?]);
        let security = *Security::ALL.get(usize::from(r.byte()?))?;
        let known = match r.byte()? {
            0 => false,
            1 => true,
            _ => return None,
        };
        out.push(Visible {
            ssid,
            signal_dbm,
            security,
            known,
        });
    }
    r.bytes.is_empty().then_some((total, out))
}

/// Le côté service : répond à `request` (octets reçus) dans `reply` en
/// appelant `network`. Une demande mal formée reçoit [`MALFORMED`] ;
/// jamais de panique. L'appelant met à zéro le tampon de `request`
/// après l'appel (il peut porter une phrase secrète).
pub fn serve(network: &mut dyn Network, request: &[u8], reply: &mut Vec<u8>) {
    reply.clear();
    let Some(request) = Request::decode(request) else {
        reply.push(MALFORMED);
        return;
    };
    let done = match request {
        Request::Status => network.status().map(|s| {
            reply.push(OK);
            put_status(reply, &s);
        }),
        Request::Networks { from } => {
            let mut all = Vec::new();
            network.networks(&mut all).map(|()| {
                all.truncate(MAX_VISIBLE);
                reply.push(OK);
                reply.push(u8::try_from(all.len()).unwrap_or(u8::MAX));
                let at = reply.len();
                reply.push(0);
                let mut count = 0u8;
                for v in all.iter().skip(usize::from(from)) {
                    let need = v.ssid.len().saturating_add(4);
                    if v.ssid.len() > MAX_SSID || reply.len().saturating_add(need) > MAX_MESSAGE {
                        break;
                    }
                    let _ = put_str(reply, v.ssid.as_bytes(), MAX_SSID);
                    reply.push(v.signal_dbm.to_le_bytes()[0]);
                    let sec = Security::ALL
                        .iter()
                        .position(|s| *s == v.security)
                        .unwrap_or(0);
                    reply.push(u8::try_from(sec).unwrap_or(0));
                    reply.push(u8::from(v.known));
                    count = count.saturating_add(1);
                }
                if let Some(slot) = reply.get_mut(at) {
                    *slot = count;
                }
            })
        }
        Request::Scan => network.scan().map(|()| reply.push(OK)),
        Request::Connect(ssid) => network.connect(ssid).map(|()| reply.push(OK)),
        Request::Passphrase {
            ssid,
            secret,
            remember,
        } => network
            .passphrase(ssid, secret, remember)
            .map(|()| reply.push(OK)),
        Request::Disconnect => network.disconnect().map(|()| reply.push(OK)),
        Request::Forget(ssid) => network.forget(ssid).map(|()| reply.push(OK)),
    };
    if let Err(e) = done {
        reply.clear();
        reply.push(code_of(e));
    }
}
