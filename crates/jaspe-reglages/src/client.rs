//! Le côté client de `reglagesd` : ce que le bureau et les applications
//! appellent, quel que soit le transport.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use crate::schema::Value;
use core::cell::RefCell;

use crate::service::{Keeping, Service};
use crate::store::Error;
use crate::wire::{self, MAX_MESSAGE, OK, Reader, Request};

/// Lien coupé : le service n'a pas répondu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkError;

/// Le transport vers le service : un appel, une réponse.
pub trait Link {
    /// Envoie `request` et met la réponse dans `reply` (vidé d'abord).
    ///
    /// # Errors
    /// [`LinkError`] : pas de réponse.
    fn call(&mut self, request: &[u8], reply: &mut Vec<u8>) -> Result<(), LinkError>;
}

/// Les réglages, vus d'une application.
pub trait Settings {
    /// Valeur d'une clé.
    ///
    /// # Errors
    /// Refus du magasin, ou [`Error::Link`].
    fn get(&mut self, key: &str) -> Result<Value, Error>;
    /// Écrit une clé.
    ///
    /// # Errors
    /// Refus du magasin (la valeur d'avant reste), ou [`Error::Link`].
    fn set(&mut self, key: &str, value: &Value) -> Result<(), Error>;
    /// Remet une clé à sa valeur de départ.
    ///
    /// # Errors
    /// Comme [`Settings::set`].
    fn reset(&mut self, key: &str) -> Result<(), Error>;
    /// S'abonne aux clés d'un préfixe.
    ///
    /// # Errors
    /// Refus du magasin, ou [`Error::Link`].
    fn subscribe(&mut self, prefix: &str) -> Result<u32, Error>;
    /// Relève les changements d'un abonnement.
    ///
    /// # Errors
    /// [`Error::UnknownSubscription`], [`Error::Link`].
    fn changes(&mut self, id: u32, out: &mut Vec<(String, Value)>) -> Result<(), Error>;
    /// Où sont gardés les réglages.
    ///
    /// # Errors
    /// [`Error::Link`].
    fn keeping(&mut self) -> Result<Keeping, Error>;
    /// Relit le fichier des réglages : à appeler quand le volume qui le
    /// porte vient de s'ouvrir (il était fermé au démarrage du service).
    /// Rend où les réglages sont gardés ensuite. Par défaut : ne relit rien
    /// et dit où ils sont.
    ///
    /// # Errors
    /// [`Error::Link`].
    fn reload(&mut self) -> Result<Keeping, Error> {
        self.keeping()
    }
}

/// Relevés au plus par [`Settings::changes`] : assez pour toutes les clés
/// d'un magasin, sans qu'un service fautif retienne le client.
const MAX_ROUNDS: usize = 64;

/// Client de `reglagesd` sur un [`Link`].
#[derive(Debug)]
pub struct Client<L> {
    link: L,
    request: Vec<u8>,
    reply: Vec<u8>,
}

impl<L: Link> Client<L> {
    /// Client sur `link`.
    pub fn new(link: L) -> Self {
        Self {
            link,
            request: Vec::with_capacity(MAX_MESSAGE),
            reply: Vec::with_capacity(MAX_MESSAGE),
        }
    }

    /// Envoie `request` ; rend le lecteur de la réponse, après son code.
    fn call(&mut self, request: &Request<'_>) -> Result<Reader<'_>, Error> {
        self.request.clear();
        request
            .encode(&mut self.request)
            .map_err(|_| Error::BadName)?;
        self.reply.clear();
        self.link
            .call(&self.request, &mut self.reply)
            .map_err(|LinkError| Error::Link)?;
        if self.reply.len() > MAX_MESSAGE {
            return Err(Error::Malformed);
        }
        let mut r = Reader::new(&self.reply);
        match r.byte() {
            Some(OK) => Ok(r),
            Some(code) => Err(wire::error_of(code, r.byte().unwrap_or(0))),
            None => Err(Error::Malformed),
        }
    }

    fn done(&mut self, request: &Request<'_>) -> Result<(), Error> {
        self.call(request).map(|_| ())
    }
}

impl<L: Link> Settings for Client<L> {
    fn get(&mut self, key: &str) -> Result<Value, Error> {
        self.call(&Request::Get(key))?
            .value()
            .ok_or(Error::Malformed)
    }

    fn set(&mut self, key: &str, value: &Value) -> Result<(), Error> {
        self.done(&Request::Set(key, value.clone()))
    }

    fn reset(&mut self, key: &str) -> Result<(), Error> {
        self.done(&Request::Reset(key))
    }

    fn subscribe(&mut self, prefix: &str) -> Result<u32, Error> {
        self.call(&Request::Subscribe(prefix))?
            .u32()
            .ok_or(Error::Malformed)
    }

    fn changes(&mut self, id: u32, out: &mut Vec<(String, Value)>) -> Result<(), Error> {
        for _ in 0..MAX_ROUNDS {
            let mut r = self.call(&Request::Changes(id))?;
            let more = r.byte().ok_or(Error::Malformed)? != 0;
            while !r.is_empty() {
                let key = r.str(crate::schema::MAX_KEY).ok_or(Error::Malformed)?;
                let key = String::from(key);
                let value = r.value().ok_or(Error::Malformed)?;
                out.push((key, value));
            }
            if !more {
                break;
            }
        }
        Ok(())
    }

    fn keeping(&mut self) -> Result<Keeping, Error> {
        self.call(&Request::Status)?
            .byte()
            .and_then(Keeping::of)
            .ok_or(Error::Malformed)
    }

    fn reload(&mut self) -> Result<Keeping, Error> {
        self.call(&Request::Reload)?
            .byte()
            .and_then(Keeping::of)
            .ok_or(Error::Malformed)
    }
}

/// Lien vers un [`Service`] du même processus, sous l'identité `app` : le
/// bureau s'en sert tant que `reglagesd` n'est pas joint, et les essais.
pub struct Local {
    service: Rc<RefCell<Service>>,
    app: String,
}

impl Local {
    /// Lien de `app` vers `service`.
    #[must_use]
    pub fn new(service: Rc<RefCell<Service>>, app: &str) -> Self {
        Self {
            service,
            app: String::from(app),
        }
    }
}

impl Link for Local {
    fn call(&mut self, request: &[u8], reply: &mut Vec<u8>) -> Result<(), LinkError> {
        let mut service = self.service.try_borrow_mut().map_err(|_| LinkError)?;
        service.handle(&self.app, request, reply);
        Ok(())
    }
}
