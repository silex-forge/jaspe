//! Le schéma d'une clé : son type, sa valeur de départ, ses bornes, son
//! libellé traduisible et les mots qui la font trouver.

use alloc::string::String;

/// Libellé traduisible : la clé du catalogue de messages et le texte
/// français source, langue de référence de Silex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label {
    /// Identifiant stable dans le catalogue.
    pub key: &'static str,
    /// Texte français.
    pub fr: &'static str,
}

/// Un choix d'une clé à choix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    /// Identifiant stable, écrit dans le fichier et sur le fil.
    pub id: &'static str,
    /// Libellé montré.
    pub label: Label,
}

/// Type d'une clé, avec ses bornes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Oui ou non.
    Bool,
    /// Entier entre `min` et `max`, bornes comprises.
    Int {
        /// Plus petite valeur admise.
        min: i64,
        /// Plus grande valeur admise.
        max: i64,
    },
    /// Un choix parmi ceux-là.
    Choice(&'static [Choice]),
    /// Texte d'une ligne, sans caractère de contrôle, de `max` octets au
    /// plus (au plus [`MAX_TEXT`]).
    Text {
        /// Longueur maximale, en octets UTF-8.
        max: usize,
    },
}

/// Plus long texte qu'une clé peut porter, en octets : il passe en un seul
/// message du service, avec sa clé.
pub const MAX_TEXT: usize = 200;

/// Plus longue clé ou plus long préfixe, en octets.
pub const MAX_KEY: usize = 48;

/// Valeur de départ d'une clé, écrite dans le schéma.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Initial {
    /// Oui ou non.
    Bool(bool),
    /// Entier.
    Int(i64),
    /// Identifiant d'un choix.
    Choice(&'static str),
    /// Texte.
    Text(&'static str),
}

/// Valeur d'une clé.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// Oui ou non.
    Bool(bool),
    /// Entier.
    Int(i64),
    /// Identifiant d'un choix.
    Choice(String),
    /// Texte.
    Text(String),
}

impl From<Initial> for Value {
    fn from(initial: Initial) -> Self {
        match initial {
            Initial::Bool(b) => Self::Bool(b),
            Initial::Int(i) => Self::Int(i),
            Initial::Choice(c) => Self::Choice(String::from(c)),
            Initial::Text(t) => Self::Text(String::from(t)),
        }
    }
}

/// Pourquoi une valeur est refusée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    /// Pas le type de la clé.
    Type,
    /// Hors des bornes.
    OutOfRange,
    /// Aucun choix de ce nom.
    NoSuchChoice,
    /// Texte trop long.
    TooLong,
    /// Texte qui porte un caractère de contrôle (un saut de ligne…).
    Control,
}

/// Une clé décrite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyDef {
    /// Nom complet, segments séparés par des points : `bureau.theme`.
    /// Minuscules ASCII, chiffres, `-` et `.`, [`MAX_KEY`] octets au plus ;
    /// le premier segment est le propriétaire du schéma.
    pub id: &'static str,
    /// Type et bornes.
    pub kind: Kind,
    /// Valeur de départ.
    pub initial: Initial,
    /// Libellé.
    pub label: Label,
    /// Mots qui font trouver la clé par la recherche, en plus du libellé.
    pub keywords: &'static [&'static str],
}

impl KeyDef {
    /// La valeur convient-elle à la clé ?
    ///
    /// # Errors
    /// La raison du refus.
    pub fn check(&self, value: &Value) -> Result<(), Invalid> {
        match (self.kind, value) {
            (Kind::Bool, Value::Bool(_)) => Ok(()),
            (Kind::Int { min, max }, Value::Int(i)) => {
                if (min..=max).contains(i) {
                    Ok(())
                } else {
                    Err(Invalid::OutOfRange)
                }
            }
            (Kind::Choice(choices), Value::Choice(c)) => {
                if choices.iter().any(|x| x.id == c) {
                    Ok(())
                } else {
                    Err(Invalid::NoSuchChoice)
                }
            }
            (Kind::Text { max }, Value::Text(t)) => {
                if t.len() > max.min(MAX_TEXT) {
                    Err(Invalid::TooLong)
                } else if t.chars().any(char::is_control) {
                    Err(Invalid::Control)
                } else {
                    Ok(())
                }
            }
            _ => Err(Invalid::Type),
        }
    }

    /// Les choix d'une clé à choix ; aucun sinon.
    #[must_use]
    pub const fn choices(&self) -> &'static [Choice] {
        match self.kind {
            Kind::Choice(c) => c,
            _ => &[],
        }
    }
}

/// Les clés d'un propriétaire : une application, ou le bureau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schema {
    /// Identifiant du propriétaire, premier segment de chacune de ses clés.
    pub owner: &'static str,
    /// Ses clés.
    pub keys: &'static [KeyDef],
}

/// Défaut d'un schéma, trouvé par [`crate::Store::new`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemaError {
    /// Deux clés de ce nom.
    Duplicate(&'static str),
    /// Nom mal formé.
    Name(&'static str),
    /// Clé hors de l'espace de son propriétaire.
    Owner(&'static str),
    /// Valeur de départ refusée par la clé elle-même.
    Initial(&'static str),
}

/// Le nom est-il une clé, ou un préfixe non vide, bien formé ?
pub(crate) fn well_formed(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_KEY
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains("..")
}

/// `prefix` couvre-t-il `key` ? Par segments entiers : `bureau` couvre
/// `bureau.theme`, pas `bureaux.theme` ; le préfixe vide couvre tout.
#[must_use]
pub fn covers(prefix: &str, key: &str) -> bool {
    prefix.is_empty()
        || key == prefix
        || key
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('.'))
}
