//! Le fichier des réglages : une ligne `clé=valeur` par clé qui n'est pas
//! à sa valeur de départ, sous une ligne d'en-tête qui porte la version du
//! format. Lu avec des bornes : une ligne fautive est perdue seule, un
//! fichier d'un autre format ou trop grand est ignoré en entier.

use alloc::string::String;
use alloc::vec::Vec;

use crate::schema::{Kind, Value};
use crate::store::Store;

/// En-tête du format 1.
pub const HEADER: &str = "# reglages 1";
/// Plus gros fichier lu, en octets.
pub const MAX_FILE: usize = 64 << 10;

/// Bilan d'une lecture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    /// Lignes appliquées.
    pub applied: usize,
    /// Lignes refusées (ou 1 pour un fichier refusé en entier).
    pub rejected: usize,
}

/// Le fichier de `store`.
#[must_use]
pub fn encode(store: &Store) -> Vec<u8> {
    let mut out = String::from(HEADER);
    out.push('\n');
    for (def, value) in store.entries() {
        if *value == Value::from(def.initial) {
            continue;
        }
        out.push_str(def.id);
        out.push('=');
        match value {
            Value::Bool(true) => out.push_str("true"),
            Value::Bool(false) => out.push_str("false"),
            Value::Int(i) => {
                let _ = core::fmt::Write::write_fmt(&mut out, format_args!("{i}"));
            }
            Value::Choice(t) | Value::Text(t) => out.push_str(t),
        }
        out.push('\n');
    }
    out.into_bytes()
}

/// Applique le fichier `bytes` à `store`, sans contrôle de droit (le
/// service le fait au démarrage, avant tout client).
pub fn decode(store: &mut Store, bytes: &[u8]) -> Loaded {
    let whole = Loaded {
        applied: 0,
        rejected: 1,
    };
    if bytes.len() > MAX_FILE {
        return whole;
    }
    let Ok(text) = core::str::from_utf8(bytes) else {
        return whole;
    };
    let mut lines = text.split('\n');
    if lines.next() != Some(HEADER) {
        return whole;
    }
    let mut loaded = Loaded::default();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if apply(store, line) {
            loaded.applied = loaded.applied.saturating_add(1);
        } else {
            loaded.rejected = loaded.rejected.saturating_add(1);
        }
    }
    loaded
}

fn apply(store: &mut Store, line: &str) -> bool {
    let Some((key, raw)) = line.split_once('=') else {
        return false;
    };
    let Some(def) = store.def(key) else {
        return false;
    };
    let value = match def.kind {
        Kind::Bool => match raw {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => return false,
        },
        Kind::Int { .. } => match raw.parse::<i64>() {
            Ok(i) => Value::Int(i),
            Err(_) => return false,
        },
        Kind::Choice(_) => Value::Choice(String::from(raw)),
        Kind::Text { .. } => Value::Text(String::from(raw)),
    };
    store.load(key, value).is_ok()
}
