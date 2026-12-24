//! Le service `reglagesd`, sans noyau : il garde le magasin, répond aux
//! demandes de ses clients sous l'identité que le transport lui donne, et
//! écrit le fichier à chaque changement quand un disque est là.

use alloc::boxed::Box;
use alloc::vec::Vec;

use crate::file::{self, Loaded};
use crate::schema::Value;
use crate::store::{Error, Store};
use crate::wire::{self, MAX_MESSAGE, OK, Request};

/// Refus du disque (lecture ou écriture).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackendError;

/// Là où le fichier des réglages vit (Ardoise, dans Silex).
pub trait Backend {
    /// Le fichier ; `None` s'il n'existe pas encore.
    ///
    /// # Errors
    /// [`BackendError`] : le disque est là mais ne se lit pas.
    fn load(&mut self) -> Result<Option<Vec<u8>>, BackendError>;
    /// Remplace le fichier.
    ///
    /// # Errors
    /// [`BackendError`] : rien n'est garanti écrit.
    fn save(&mut self, bytes: &[u8]) -> Result<(), BackendError>;
}

/// Où sont gardés les réglages : ce que l'interface doit dire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keeping {
    /// Sur le disque : ils survivent à l'arrêt.
    Disk,
    /// En mémoire seulement, faute de volume persistant : ils sont perdus
    /// à l'arrêt.
    Memory,
    /// Le disque a refusé une lecture ou une écriture : en mémoire
    /// seulement depuis, jusqu'au prochain démarrage.
    DiskFailed,
}

impl Keeping {
    const fn code(self) -> u8 {
        match self {
            Self::Disk => 0,
            Self::Memory => 1,
            Self::DiskFailed => 2,
        }
    }

    pub(crate) const fn of(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Disk),
            1 => Some(Self::Memory),
            2 => Some(Self::DiskFailed),
            _ => None,
        }
    }
}

/// Le service.
pub struct Service {
    store: Store,
    backend: Option<Box<dyn Backend>>,
    /// Le disque qui ne s'est pas lu au démarrage (volume fermé, par
    /// exemple) : gardé pour [`Service::reload`], jamais écrit d'ici là.
    retry: Option<Box<dyn Backend>>,
    /// Les clés changées tant que le fichier n'était pas lu : elles
    /// l'emportent sur lui à la relecture.
    dirty: Vec<alloc::string::String>,
    keeping: Keeping,
    loaded: Loaded,
    /// Changements relevés mais pas encore dits, par abonnement : une
    /// réponse n'en porte que ce qui tient dans un message.
    held: Vec<(u32, Vec<(&'static str, Value)>)>,
}

impl core::fmt::Debug for Service {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Service")
            .field("store", &self.store)
            .field("keeping", &self.keeping)
            .finish_non_exhaustive()
    }
}

impl Service {
    /// Le service de `store`, qui relit d'abord le fichier de `backend`.
    /// Sans disque, ou si le disque ne se lit pas, les réglages restent en
    /// mémoire (et un fichier illisible n'est jamais écrasé).
    #[must_use]
    pub fn new(mut store: Store, backend: Option<Box<dyn Backend>>) -> Self {
        let mut loaded = Loaded::default();
        let mut retry = None;
        let (backend, keeping) = match backend {
            None => (None, Keeping::Memory),
            Some(mut b) => match b.load() {
                Ok(Some(bytes)) => {
                    loaded = file::decode(&mut store, &bytes);
                    (Some(b), Keeping::Disk)
                }
                Ok(None) => (Some(b), Keeping::Disk),
                Err(BackendError) => {
                    retry = Some(b);
                    (None, Keeping::DiskFailed)
                }
            },
        };
        Self {
            store,
            backend,
            retry,
            dirty: Vec::new(),
            keeping,
            loaded,
            held: Vec::new(),
        }
    }

    /// Où sont gardés les réglages.
    #[must_use]
    pub const fn keeping(&self) -> Keeping {
        self.keeping
    }

    /// Bilan de la lecture du fichier au démarrage.
    #[must_use]
    pub const fn loaded(&self) -> Loaded {
        self.loaded
    }

    /// Le magasin.
    #[must_use]
    pub const fn store(&self) -> &Store {
        &self.store
    }

    /// Le magasin, pour les accords (fixés par l'assemblage au démarrage).
    pub const fn store_mut(&mut self) -> &mut Store {
        &mut self.store
    }

    /// Répond à la demande `request` de `caller` dans `reply` (vidé
    /// d'abord ; jamais plus de [`MAX_MESSAGE`] octets).
    pub fn handle(&mut self, caller: &str, request: &[u8], reply: &mut Vec<u8>) {
        reply.clear();
        let Some(request) = Request::decode(request) else {
            reply.extend_from_slice(&[wire::MALFORMED, 0]);
            return;
        };
        if let Err(e) = self.answer(caller, request, reply) {
            reply.clear();
            reply.extend_from_slice(&wire::error_code(e));
        }
    }

    fn answer(
        &mut self,
        caller: &str,
        request: Request<'_>,
        reply: &mut Vec<u8>,
    ) -> Result<(), Error> {
        match request {
            Request::Get(key) => {
                let value = self.store.get(caller, key)?;
                reply.push(OK);
                wire::put_value(reply, &value).map_err(|_| Error::Malformed)
            }
            Request::Set(key, value) => {
                if self.store.set(caller, key, value)? {
                    self.save();
                    self.note_dirty(key);
                }
                reply.push(OK);
                Ok(())
            }
            Request::Reset(key) => {
                if self.store.reset(caller, key)? {
                    self.save();
                    self.note_dirty(key);
                }
                reply.push(OK);
                Ok(())
            }
            Request::Subscribe(prefix) => {
                let id = self.store.subscribe(caller, prefix)?;
                self.held.retain(|h| h.0 != id);
                reply.push(OK);
                reply.extend_from_slice(&id.to_le_bytes());
                Ok(())
            }
            Request::Unsubscribe(id) => {
                if self.store.subscribed(caller, id) {
                    self.store.unsubscribe(caller, id);
                    self.held.retain(|h| h.0 != id);
                }
                reply.push(OK);
                Ok(())
            }
            Request::Changes(id) => self.changes(caller, id, reply),
            Request::Status => {
                reply.extend_from_slice(&[OK, self.keeping.code()]);
                Ok(())
            }
            Request::Reload => {
                self.reload();
                reply.extend_from_slice(&[OK, self.keeping.code()]);
                Ok(())
            }
        }
    }

    /// Relevé : `[OK, encore ?]` puis autant de couples clé-valeur que le
    /// message en tient ; le reste attend la demande suivante.
    fn changes(&mut self, caller: &str, id: u32, reply: &mut Vec<u8>) -> Result<(), Error> {
        let mut fresh = Vec::new();
        self.store.changes(caller, id, &mut fresh)?;
        let mut pending = match self.held.iter().position(|h| h.0 == id) {
            Some(i) => self.held.swap_remove(i).1,
            None => Vec::new(),
        };
        for (key, value) in fresh {
            pending.retain(|p| p.0 != key);
            pending.push((key, value));
        }
        reply.extend_from_slice(&[OK, 0]);
        let mut rest = Vec::new();
        let mut entry = Vec::new();
        for (key, value) in pending {
            // Un droit retiré depuis le relevé : la clé n'est plus dite.
            if self.store.get(caller, key).is_err() {
                continue;
            }
            entry.clear();
            entry.push(u8::try_from(key.len()).unwrap_or(u8::MAX));
            entry.extend_from_slice(key.as_bytes());
            if wire::put_value(&mut entry, &value).is_err() {
                continue;
            }
            if rest.is_empty() && reply.len().saturating_add(entry.len()) <= MAX_MESSAGE {
                reply.extend_from_slice(&entry);
            } else {
                rest.push((key, value));
            }
        }
        if !rest.is_empty() {
            if let Some(more) = reply.get_mut(1) {
                *more = 1;
            }
            self.held.push((id, rest));
        }
        Ok(())
    }

    /// Oublie ce que le volume a donné : à appeler quand il se verrouille.
    /// Les valeurs reviennent à leur départ (les abonnés l'apprennent, et
    /// restent abonnés), le disque repasse en attente (il sera relu par
    /// [`Service::reload`], rien n'est écrit d'ici là), et les choix faits
    /// pendant que le fichier était illisible sont oubliés avec le reste.
    /// Sans disque, les réglages ne viennent d'aucun volume : rien ne change.
    ///
    /// Pas de demande sur le fil : n'importe quel appelant pourrait sinon
    /// remettre les réglages à zéro ; seul le détenteur du service l'appelle.
    pub fn forget(&mut self) {
        let Some(disk) = self.backend.take().or_else(|| self.retry.take()) else {
            return;
        };
        self.retry = Some(disk);
        self.keeping = Keeping::DiskFailed;
        self.dirty.clear();
        self.held.clear();
        self.loaded = Loaded::default();
        self.store.reset_all();
    }

    /// Retient qu'une clé a changé tant que le fichier n'est pas lu.
    fn note_dirty(&mut self, key: &str) {
        if self.retry.is_some() && !self.dirty.iter().any(|k| k == key) {
            self.dirty.push(alloc::string::String::from(key));
        }
    }

    /// Relit le fichier d'un disque qui ne s'était pas lu au démarrage
    /// (volume fermé) : à appeler quand il s'ouvre. Les valeurs du fichier
    /// arrivent (les abonnés l'apprennent), sauf pour les clés changées
    /// entre-temps, qui l'emportent et sont alors écrites. **Jamais le
    /// fichier n'est écrasé par les valeurs de départ** : rien n'est écrit
    /// si rien n'a changé, ni si le fichier est refusé en entier. Sans
    /// disque en attente, ou si le disque ne se lit toujours pas : rien ne
    /// change. Rend le bilan de la lecture quand elle a eu lieu.
    pub fn reload(&mut self) -> Option<Loaded> {
        let mut disk = self.retry.take()?;
        let found = match disk.load() {
            Ok(found) => found,
            Err(BackendError) => {
                self.retry = Some(disk);
                return None;
            }
        };
        // Les valeurs choisies pendant que le fichier était illisible.
        let mine: Vec<(alloc::string::String, Value)> = self
            .dirty
            .drain(..)
            .filter_map(|key| {
                self.store
                    .entries()
                    .find(|(def, _)| def.id == key)
                    .map(|(_, value)| (key.clone(), value.clone()))
            })
            .collect();
        let loaded = match found {
            Some(bytes) => file::decode(&mut self.store, &bytes),
            None => Loaded::default(),
        };
        self.loaded = loaded;
        if loaded.applied == 0 && loaded.rejected > 0 {
            // Un fichier refusé en entier : on n'y touche pas, mais le disque
            // n'est pas abandonné (le fichier peut être réparé) et les clés
            // changées restent à reporter.
            self.retry = Some(disk);
            for (key, _) in &mine {
                self.note_dirty(key);
            }
            return Some(loaded);
        }
        for (key, value) in &mine {
            let _ = self.store.load(key, value.clone());
        }
        self.backend = Some(disk);
        self.keeping = Keeping::Disk;
        if !mine.is_empty() {
            self.save();
            // L'écriture a échoué (reverrouillé entre-temps) : ces clés
            // restent à reporter à la prochaine relecture.
            for (key, _) in &mine {
                self.note_dirty(key);
            }
        }
        Some(loaded)
    }

    /// Écrit le fichier ; un refus fait passer en mémoire seule, mais le
    /// disque n'est pas abandonné : il attend dans `retry` (volume verrouillé
    /// entre-temps), et [`Service::reload`] le relira à la réouverture.
    fn save(&mut self) {
        let Some(backend) = self.backend.as_mut() else {
            return;
        };
        if backend.save(&file::encode(&self.store)).is_err() {
            self.retry = self.backend.take();
            self.keeping = Keeping::DiskFailed;
        }
    }
}
