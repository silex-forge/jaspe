//! Le protocole de `reglagesd` : une demande et sa réponse tiennent chacune
//! en [`MAX_MESSAGE`] octets, le tampon de messages d'un appel de Basalte.
//! Le transport ne porte que ces octets ; l'identité de l'appelant est
//! celle que le service voit (l'étiquette de sa poignée), jamais un champ
//! du message.
//!
//! Chaînes : un octet de longueur, puis l'UTF-8. Valeur : un octet de type
//! (0 oui-non, 1 entier, 2 choix, 3 texte), puis un octet (oui-non), huit
//! octets petit-boutistes (entier) ou une chaîne.

use alloc::string::String;
use alloc::vec::Vec;

use crate::schema::{Invalid, MAX_KEY, MAX_TEXT, Value};
use crate::store::Error;

/// Plus long message, dans un sens ou dans l'autre.
pub const MAX_MESSAGE: usize = 256;

/// Une demande au service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request<'a> {
    /// Lire une clé.
    Get(&'a str),
    /// Écrire une clé.
    Set(&'a str, Value),
    /// Remettre une clé à sa valeur de départ.
    Reset(&'a str),
    /// S'abonner à un préfixe.
    Subscribe(&'a str),
    /// Fermer un abonnement.
    Unsubscribe(u32),
    /// Relever un abonnement.
    Changes(u32),
    /// Où le service garde-t-il les réglages ?
    Status,
    /// Relire le fichier : le volume qui le porte vient de s'ouvrir.
    Reload,
}

const GET: u8 = 1;
const SET: u8 = 2;
const RESET: u8 = 3;
const SUBSCRIBE: u8 = 4;
const UNSUBSCRIBE: u8 = 5;
const CHANGES: u8 = 6;
const STATUS: u8 = 7;
const RELOAD: u8 = 8;

/// Message trop long pour le fil.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLong;

fn put_str(out: &mut Vec<u8>, s: &str, max: usize) -> Result<(), TooLong> {
    if s.len() > max {
        return Err(TooLong);
    }
    out.push(u8::try_from(s.len()).map_err(|_| TooLong)?);
    out.extend_from_slice(s.as_bytes());
    Ok(())
}

/// Écrit `value` au bout de `out`.
///
/// # Errors
/// [`TooLong`] pour un texte de plus de [`MAX_TEXT`] octets.
pub fn put_value(out: &mut Vec<u8>, value: &Value) -> Result<(), TooLong> {
    match value {
        Value::Bool(b) => out.extend_from_slice(&[0, u8::from(*b)]),
        Value::Int(i) => {
            out.push(1);
            out.extend_from_slice(&i.to_le_bytes());
        }
        Value::Choice(c) => {
            out.push(2);
            put_str(out, c, MAX_TEXT)?;
        }
        Value::Text(t) => {
            out.push(3);
            put_str(out, t, MAX_TEXT)?;
        }
    }
    Ok(())
}

/// Lecteur d'octets borné.
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(crate) const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    pub(crate) fn byte(&mut self) -> Option<u8> {
        let (first, rest) = self.bytes.split_first()?;
        self.bytes = rest;
        Some(*first)
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.bytes.len() {
            return None;
        }
        let (head, rest) = self.bytes.split_at(n);
        self.bytes = rest;
        Some(head)
    }

    pub(crate) fn str(&mut self, max: usize) -> Option<&'a str> {
        let n = usize::from(self.byte()?);
        if n > max {
            return None;
        }
        core::str::from_utf8(self.take(n)?).ok()
    }

    pub(crate) fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    pub(crate) fn value(&mut self) -> Option<Value> {
        Some(match self.byte()? {
            0 => match self.byte()? {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                _ => return None,
            },
            1 => Value::Int(i64::from_le_bytes(self.take(8)?.try_into().ok()?)),
            2 => Value::Choice(String::from(self.str(MAX_TEXT)?)),
            3 => Value::Text(String::from(self.str(MAX_TEXT)?)),
            _ => return None,
        })
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

impl<'a> Request<'a> {
    /// Les octets de la demande, au bout de `out`.
    ///
    /// # Errors
    /// [`TooLong`] : une clé de plus de [`MAX_KEY`] octets, un texte de
    /// plus de [`MAX_TEXT`].
    pub fn encode(&self, out: &mut Vec<u8>) -> Result<(), TooLong> {
        match self {
            Self::Get(key) => {
                out.push(GET);
                put_str(out, key, MAX_KEY)
            }
            Self::Set(key, value) => {
                out.push(SET);
                put_str(out, key, MAX_KEY)?;
                put_value(out, value)
            }
            Self::Reset(key) => {
                out.push(RESET);
                put_str(out, key, MAX_KEY)
            }
            Self::Subscribe(prefix) => {
                out.push(SUBSCRIBE);
                put_str(out, prefix, MAX_KEY)
            }
            Self::Unsubscribe(id) => {
                out.push(UNSUBSCRIBE);
                out.extend_from_slice(&id.to_le_bytes());
                Ok(())
            }
            Self::Changes(id) => {
                out.push(CHANGES);
                out.extend_from_slice(&id.to_le_bytes());
                Ok(())
            }
            Self::Status => {
                out.push(STATUS);
                Ok(())
            }
            Self::Reload => {
                out.push(RELOAD);
                Ok(())
            }
        }
    }

    /// Lit une demande ; `None` si les octets n'en sont pas une, ou en
    /// portent de trop.
    #[must_use]
    pub fn decode(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() > MAX_MESSAGE {
            return None;
        }
        let mut r = Reader::new(bytes);
        let request = match r.byte()? {
            GET => Self::Get(r.str(MAX_KEY)?),
            SET => Self::Set(r.str(MAX_KEY)?, r.value()?),
            RESET => Self::Reset(r.str(MAX_KEY)?),
            SUBSCRIBE => Self::Subscribe(r.str(MAX_KEY)?),
            UNSUBSCRIBE => Self::Unsubscribe(r.u32()?),
            CHANGES => Self::Changes(r.u32()?),
            STATUS => Self::Status,
            RELOAD => Self::Reload,
            _ => return None,
        };
        r.is_empty().then_some(request)
    }
}

/// Code de réponse : tout va bien.
pub const OK: u8 = 0;
/// Code de réponse : demande illisible.
pub const MALFORMED: u8 = 7;

/// Code de réponse d'un refus.
#[must_use]
pub const fn error_code(e: Error) -> [u8; 2] {
    match e {
        Error::UnknownKey => [1, 0],
        Error::Denied => [2, 0],
        Error::Invalid(why) => [
            3,
            match why {
                Invalid::Type => 0,
                Invalid::OutOfRange => 1,
                Invalid::NoSuchChoice => 2,
                Invalid::TooLong => 3,
                Invalid::Control => 4,
            },
        ],
        Error::Full => [4, 0],
        Error::UnknownSubscription => [5, 0],
        Error::BadName => [6, 0],
        Error::Link | Error::Malformed => [MALFORMED, 0],
    }
}

/// Refus lu d'un code de réponse (pas [`OK`]).
#[must_use]
pub const fn error_of(code: u8, detail: u8) -> Error {
    match code {
        1 => Error::UnknownKey,
        2 => Error::Denied,
        3 => Error::Invalid(match detail {
            0 => Invalid::Type,
            1 => Invalid::OutOfRange,
            2 => Invalid::NoSuchChoice,
            3 => Invalid::TooLong,
            _ => Invalid::Control,
        }),
        4 => Error::Full,
        5 => Error::UnknownSubscription,
        6 => Error::BadName,
        _ => Error::Malformed,
    }
}
