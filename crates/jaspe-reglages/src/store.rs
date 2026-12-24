//! Le magasin : les valeurs de toutes les clés connues, les droits de
//! chaque application et ses abonnements.

use alloc::string::String;
use alloc::vec::Vec;

use crate::schema::{Invalid, KeyDef, MAX_KEY, Schema, SchemaError, Value, covers, well_formed};

/// Abonnements ouverts au plus, toutes applications comprises.
pub const MAX_SUBSCRIPTIONS: usize = 32;
/// Accords au plus.
pub const MAX_GRANTS: usize = 256;
/// Plus long identifiant d'application, en octets.
pub const MAX_APP: usize = 64;

/// Ce qu'un accord donne sur les clés d'un préfixe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    /// Lire et s'abonner.
    Read,
    /// Lire, s'abonner et écrire.
    Write,
}

/// Refus du magasin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Aucune clé de ce nom.
    UnknownKey,
    /// L'application n'a pas ce droit sur la clé.
    Denied,
    /// Valeur refusée par la clé.
    Invalid(Invalid),
    /// Plus de place : trop d'abonnements ou d'accords.
    Full,
    /// Aucun abonnement de ce numéro à cette application.
    UnknownSubscription,
    /// Identifiant ou préfixe mal formé.
    BadName,
    /// Le service n'a pas répondu (côté client).
    Link,
    /// Réponse du service illisible (côté client).
    Malformed,
}

impl From<Invalid> for Error {
    fn from(why: Invalid) -> Self {
        Self::Invalid(why)
    }
}

struct Entry {
    def: &'static KeyDef,
    owner: &'static str,
    value: Value,
}

struct Grant {
    app: String,
    prefix: String,
    access: Access,
}

struct Subscription {
    app: String,
    prefix: String,
    /// Clés changées depuis le dernier relevé, une fois chacune : la file
    /// est bornée par le nombre de clés.
    pending: Vec<usize>,
}

/// Le magasin de réglages.
pub struct Store {
    entries: Vec<Entry>,
    grants: Vec<Grant>,
    subscriptions: Vec<Option<Subscription>>,
}

impl core::fmt::Debug for Store {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Store")
            .field("keys", &self.entries.len())
            .field("grants", &self.grants.len())
            .finish_non_exhaustive()
    }
}

/// Identifiant d'application admis : non vide, borné, sans contrôle.
fn app_ok(app: &str) -> bool {
    !app.is_empty() && app.len() <= MAX_APP && !app.chars().any(char::is_control)
}

/// Préfixe admis : vide (tout) ou bien formé.
fn prefix_ok(prefix: &str) -> bool {
    prefix.is_empty() || well_formed(prefix)
}

impl Store {
    /// Magasin des clés de `schemas`, chacune à sa valeur de départ.
    ///
    /// # Errors
    /// Le premier défaut trouvé dans les schémas.
    pub fn new(schemas: &[&'static Schema]) -> Result<Self, SchemaError> {
        let mut entries: Vec<Entry> = Vec::new();
        for schema in schemas {
            for def in schema.keys {
                if !well_formed(def.id) || def.id.len() > MAX_KEY {
                    return Err(SchemaError::Name(def.id));
                }
                if !covers(schema.owner, def.id) || def.id == schema.owner {
                    return Err(SchemaError::Owner(def.id));
                }
                if entries.iter().any(|e| e.def.id == def.id) {
                    return Err(SchemaError::Duplicate(def.id));
                }
                let value = Value::from(def.initial);
                if def.check(&value).is_err() {
                    return Err(SchemaError::Initial(def.id));
                }
                entries.push(Entry {
                    def,
                    owner: schema.owner,
                    value,
                });
            }
        }
        Ok(Self {
            entries,
            grants: Vec::new(),
            subscriptions: Vec::new(),
        })
    }

    /// Donne à `app` l'accès `access` aux clés que `prefix` couvre (vide :
    /// toutes). Un accord déjà là sur le même préfixe est remplacé.
    ///
    /// # Errors
    /// [`Error::BadName`], [`Error::Full`].
    pub fn grant(&mut self, app: &str, prefix: &str, access: Access) -> Result<(), Error> {
        if !app_ok(app) || !prefix_ok(prefix) {
            return Err(Error::BadName);
        }
        if let Some(g) = self
            .grants
            .iter_mut()
            .find(|g| g.app == app && g.prefix == prefix)
        {
            g.access = access;
            return Ok(());
        }
        if self.grants.len() >= MAX_GRANTS {
            return Err(Error::Full);
        }
        self.grants.push(Grant {
            app: String::from(app),
            prefix: String::from(prefix),
            access,
        });
        Ok(())
    }

    /// Retire l'accord de `app` sur `prefix` ; ses abonnements ne lui
    /// disent plus ce qu'il ne peut plus lire.
    pub fn revoke(&mut self, app: &str, prefix: &str) {
        self.grants.retain(|g| g.app != app || g.prefix != prefix);
    }

    /// Les accords, pour qui les montre : application, préfixe, accès.
    pub fn grants(&self) -> impl Iterator<Item = (&str, &str, Access)> + '_ {
        self.grants
            .iter()
            .map(|g| (g.app.as_str(), g.prefix.as_str(), g.access))
    }

    fn may(&self, app: &str, entry: &Entry, access: Access) -> bool {
        entry.owner == app
            || self
                .grants
                .iter()
                .any(|g| g.app == app && g.access >= access && covers(&g.prefix, entry.def.id))
    }

    fn index(&self, key: &str) -> Result<usize, Error> {
        self.entries
            .iter()
            .position(|e| e.def.id == key)
            .ok_or(Error::UnknownKey)
    }

    /// Description d'une clé.
    #[must_use]
    pub fn def(&self, key: &str) -> Option<&'static KeyDef> {
        self.entries.iter().find(|e| e.def.id == key).map(|e| e.def)
    }

    /// Valeur de `key`, lue par `app`.
    ///
    /// # Errors
    /// [`Error::UnknownKey`], [`Error::Denied`].
    pub fn get(&self, app: &str, key: &str) -> Result<Value, Error> {
        let entry = self
            .entries
            .get(self.index(key)?)
            .ok_or(Error::UnknownKey)?;
        if !self.may(app, entry, Access::Read) {
            return Err(Error::Denied);
        }
        Ok(entry.value.clone())
    }

    /// Écrit `value` dans `key` pour `app` ; rend `true` si la valeur a
    /// changé (les abonnés l'apprendront), `false` si elle était déjà là.
    ///
    /// # Errors
    /// [`Error::UnknownKey`], [`Error::Denied`], [`Error::Invalid`] : la
    /// valeur d'avant reste.
    pub fn set(&mut self, app: &str, key: &str, value: Value) -> Result<bool, Error> {
        let index = self.index(key)?;
        let entry = self.entries.get(index).ok_or(Error::UnknownKey)?;
        if !self.may(app, entry, Access::Write) {
            return Err(Error::Denied);
        }
        entry.def.check(&value)?;
        Ok(self.put(index, value))
    }

    /// Remet `key` à sa valeur de départ.
    ///
    /// # Errors
    /// Celles de [`Store::set`].
    pub fn reset(&mut self, app: &str, key: &str) -> Result<bool, Error> {
        let def = self.def(key).ok_or(Error::UnknownKey)?;
        self.set(app, key, Value::from(def.initial))
    }

    /// Écrit une valeur déjà vérifiée et prévient les abonnés.
    fn put(&mut self, index: usize, value: Value) -> bool {
        let Some(entry) = self.entries.get_mut(index) else {
            return false;
        };
        if entry.value == value {
            return false;
        }
        entry.value = value;
        let id = entry.def.id;
        let owner = entry.owner;
        let readers: Vec<bool> = self
            .subscriptions
            .iter()
            .map(|s| {
                s.as_ref().is_some_and(|s| {
                    covers(&s.prefix, id)
                        && (s.app == owner
                            || self
                                .grants
                                .iter()
                                .any(|g| g.app == s.app && covers(&g.prefix, id)))
                })
            })
            .collect();
        for (sub, reads) in self.subscriptions.iter_mut().zip(readers) {
            if let (Some(sub), true) = (sub, reads)
                && !sub.pending.contains(&index)
            {
                sub.pending.push(index);
            }
        }
        true
    }

    /// Écrit sans contrôle de droit (chargement du fichier par le service).
    pub(crate) fn load(&mut self, key: &str, value: Value) -> Result<(), Error> {
        let index = self.index(key)?;
        let entry = self.entries.get(index).ok_or(Error::UnknownKey)?;
        entry.def.check(&value)?;
        self.put(index, value);
        Ok(())
    }

    /// Remet toutes les clés à leur valeur de départ, sans contrôle de
    /// droit ; les abonnés l'apprennent comme d'un changement ordinaire.
    pub(crate) fn reset_all(&mut self) {
        for index in 0..self.entries.len() {
            let Some(initial) = self.entries.get(index).map(|e| Value::from(e.def.initial)) else {
                continue;
            };
            self.put(index, initial);
        }
    }

    /// Toutes les clés et leurs valeurs, sans contrôle de droit (écriture
    /// du fichier par le service).
    pub(crate) fn entries(&self) -> impl Iterator<Item = (&'static KeyDef, &Value)> + '_ {
        self.entries.iter().map(|e| (e.def, &e.value))
    }

    /// Abonne `app` aux changements des clés que `prefix` couvre et
    /// qu'elle peut lire ; rend le numéro de l'abonnement.
    ///
    /// # Errors
    /// [`Error::BadName`], [`Error::Full`].
    pub fn subscribe(&mut self, app: &str, prefix: &str) -> Result<u32, Error> {
        if !app_ok(app) || !prefix_ok(prefix) {
            return Err(Error::BadName);
        }
        let sub = Subscription {
            app: String::from(app),
            prefix: String::from(prefix),
            pending: Vec::new(),
        };
        let slot = match self.subscriptions.iter().position(Option::is_none) {
            Some(free) => free,
            None if self.subscriptions.len() < MAX_SUBSCRIPTIONS => {
                self.subscriptions.push(None);
                self.subscriptions.len().saturating_sub(1)
            }
            None => return Err(Error::Full),
        };
        if let Some(s) = self.subscriptions.get_mut(slot) {
            *s = Some(sub);
        }
        u32::try_from(slot).map_err(|_| Error::Full)
    }

    /// Ferme l'abonnement `id` de `app` (rien si ce n'est pas le sien).
    pub fn unsubscribe(&mut self, app: &str, id: u32) {
        if let Some(slot) = self.slot(app, id) {
            *slot = None;
        }
    }

    /// L'abonnement `id` est-il ouvert, et à `app` ?
    #[must_use]
    pub fn subscribed(&self, app: &str, id: u32) -> bool {
        usize::try_from(id)
            .ok()
            .and_then(|i| self.subscriptions.get(i))
            .is_some_and(|s| s.as_ref().is_some_and(|s| s.app == app))
    }

    fn slot(&mut self, app: &str, id: u32) -> Option<&mut Option<Subscription>> {
        let slot = self.subscriptions.get_mut(usize::try_from(id).ok()?)?;
        if slot.as_ref().is_some_and(|s| s.app == app) {
            Some(slot)
        } else {
            None
        }
    }

    /// Relève les changements de l'abonnement `id` de `app` : chaque clé
    /// changée une fois, avec sa valeur d'aujourd'hui, si `app` peut
    /// encore la lire.
    ///
    /// # Errors
    /// [`Error::UnknownSubscription`].
    pub fn changes(
        &mut self,
        app: &str,
        id: u32,
        out: &mut Vec<(&'static str, Value)>,
    ) -> Result<(), Error> {
        let pending = match self.slot(app, id) {
            Some(Some(sub)) => core::mem::take(&mut sub.pending),
            _ => return Err(Error::UnknownSubscription),
        };
        for index in pending {
            if let Some(entry) = self.entries.get(index)
                && self.may(app, entry, Access::Read)
            {
                out.push((entry.def.id, entry.value.clone()));
            }
        }
        Ok(())
    }

    /// Les clés que `app` peut lire dont le libellé, un mot-clé ou un
    /// choix contient `query` (sans tenir compte des majuscules ni des
    /// accents).
    pub fn search<'s>(
        &'s self,
        app: &'s str,
        query: &'s str,
    ) -> impl Iterator<Item = &'static KeyDef> + 's {
        self.entries
            .iter()
            .filter(move |e| self.may(app, e, Access::Read) && matches(e.def, query))
            .map(|e| e.def)
    }
}

/// La clé répond-elle à la recherche ?
#[must_use]
pub fn matches(def: &KeyDef, query: &str) -> bool {
    contains_folded(def.label.fr, query)
        || def.keywords.iter().any(|k| contains_folded(k, query))
        || def
            .choices()
            .iter()
            .any(|c| contains_folded(c.label.fr, query))
}

/// Une lettre sans accent ni majuscule (français et latin courant).
#[must_use]
pub fn fold(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => 'a',
        'ç' => 'c',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' | 'í' | 'ì' => 'i',
        'ô' | 'ö' | 'ó' | 'ò' | 'õ' => 'o',
        'ù' | 'û' | 'ü' | 'ú' => 'u',
        'ÿ' => 'y',
        _ => c,
    }
}

/// `query` est-il dans `text`, sans majuscules ni accents ? La recherche
/// vide trouve tout.
#[must_use]
pub fn contains_folded(text: &str, query: &str) -> bool {
    let needle: Vec<char> = query.trim().chars().map(fold).collect();
    if needle.is_empty() {
        return true;
    }
    let hay: Vec<char> = text.chars().map(fold).collect();
    hay.windows(needle.len()).any(|w| w == needle.as_slice())
}
