//! Les réglages d'un « Terminal » : une copie partagée par toutes les
//! fenêtres, que le bureau tient à jour depuis le magasin. Une fenêtre les
//! relit à chaque tour ([`super::Terminal::with_options`]) et les applique
//! aussitôt.

use jaspe_reglages::Value;
use jaspe_reglages::silex::{
    TERMINAL_BLINK, TERMINAL_COLORS, TERMINAL_CURSOR, TERMINAL_FOLLOW_KEYS, TERMINAL_FOLLOW_OUTPUT,
    TERMINAL_HISTORY, TERMINAL_SIZE,
};
use jaspe_theme::{Theme, font};
use jaspe_vt::CursorShape;

use super::HISTORY;

/// Ce que les réglages disent d'un terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Taille du texte (unités), dans [`Options::SIZES`].
    pub size: u32,
    /// Palette ; `None` : celle du thème du bureau.
    pub theme: Option<Theme>,
    /// Forme du curseur tant que le programme n'en demande pas.
    pub cursor: CursorShape,
    /// Le curseur clignote quand la fenêtre a le clavier.
    pub blink: bool,
    /// Lignes d'historique, au plus [`HISTORY`].
    pub history: usize,
    /// Ce que le programme écrit ramène la vue en bas.
    pub follow_output: bool,
    /// Ce qui est tapé ramène la vue en bas.
    pub follow_keys: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            size: font::CODE.size,
            theme: None,
            cursor: CursorShape::Block,
            blink: false,
            history: HISTORY,
            follow_output: false,
            follow_keys: true,
        }
    }
}

impl Options {
    /// Tailles acceptées, bornes comprises.
    pub const SIZES: (u32, u32) = (10, 24);

    /// Prend ce que `value` dit pour `key` ; `false` si ce n'est pas un
    /// réglage du terminal ou si la valeur est inconnue ou hors bornes : le
    /// réglage d'avant reste. Le magasin a déjà vérifié la valeur ; rien
    /// ici n'en dépend.
    pub(crate) fn set(&mut self, key: &str, value: &Value) -> bool {
        match (key, value) {
            (TERMINAL_SIZE, Value::Int(v)) => match u32::try_from(*v) {
                Ok(v) if (Self::SIZES.0..=Self::SIZES.1).contains(&v) => self.size = v,
                _ => return false,
            },
            (TERMINAL_COLORS, Value::Choice(id)) => match id.as_str() {
                "bureau" => self.theme = None,
                "sombre" => self.theme = Some(Theme::Dark),
                "clair" => self.theme = Some(Theme::Light),
                _ => return false,
            },
            (TERMINAL_CURSOR, Value::Choice(id)) => match id.as_str() {
                "pave" => self.cursor = CursorShape::Block,
                "barre" => self.cursor = CursorShape::Beam,
                "trait" => self.cursor = CursorShape::Underline,
                _ => return false,
            },
            (TERMINAL_BLINK, Value::Bool(on)) => self.blink = *on,
            (TERMINAL_HISTORY, Value::Choice(id)) => match id.as_str() {
                "0" => self.history = 0,
                "500" => self.history = 500,
                "1000" => self.history = 1000,
                "2000" => self.history = HISTORY,
                _ => return false,
            },
            (TERMINAL_FOLLOW_OUTPUT, Value::Bool(on)) => self.follow_output = *on,
            (TERMINAL_FOLLOW_KEYS, Value::Bool(on)) => self.follow_keys = *on,
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use jaspe_reglages::silex::{DESKTOP, SCHEMAS, TERMINAL};
    use jaspe_reglages::{Kind, Store};

    /// Les valeurs de départ du schéma sont le terminal d'avant ses
    /// réglages, et chaque valeur que le schéma admet est comprise.
    #[test]
    fn the_schema_and_the_terminal_agree() {
        let store = Store::new(&SCHEMAS).unwrap();
        let mut initial = Options {
            size: 24,
            theme: Some(Theme::Light),
            cursor: CursorShape::Beam,
            blink: true,
            history: 0,
            follow_output: true,
            follow_keys: false,
        };
        for key in TERMINAL {
            assert!(initial.set(key, &store.get(DESKTOP, key).unwrap()), "{key}");
            let def = SCHEMAS[0].keys.iter().find(|d| d.id == key).unwrap();
            for c in def.choices() {
                let value = Value::Choice(c.id.into());
                assert!(Options::default().set(key, &value), "{key} = {}", c.id);
            }
            if let Kind::Int { min, max } = def.kind {
                assert_eq!(
                    (min, max),
                    (Options::SIZES.0.into(), Options::SIZES.1.into())
                );
            }
        }
        assert_eq!(initial, Options::default());
    }

    /// Une valeur hostile, même passée par ailleurs que le magasin, ne
    /// change rien.
    #[test]
    fn a_hostile_value_changes_nothing() {
        let mut o = Options::default();
        for (key, value) in [
            (TERMINAL_SIZE, Value::Int(0)),
            (TERMINAL_SIZE, Value::Int(25)),
            (TERMINAL_SIZE, Value::Int(i64::MIN)),
            (TERMINAL_SIZE, Value::Int(i64::MAX)),
            (TERMINAL_SIZE, Value::Bool(true)),
            (TERMINAL_COLORS, Value::Choice("rose".into())),
            (TERMINAL_CURSOR, Value::Choice(std::string::String::new())),
            (TERMINAL_HISTORY, Value::Choice("2001".into())),
            (TERMINAL_HISTORY, Value::Choice("-1".into())),
            (TERMINAL_HISTORY, Value::Choice("1".into())),
            (TERMINAL_HISTORY, Value::Choice("1999".into())),
            (TERMINAL_HISTORY, Value::Choice("0500".into())),
            (TERMINAL_HISTORY, Value::Choice("+500".into())),
            (
                TERMINAL_HISTORY,
                Value::Choice("99999999999999999999999".into()),
            ),
            ("bureau.theme", Value::Choice("clair".into())),
        ] {
            assert!(!o.set(key, &value), "{key} {value:?}");
        }
        assert_eq!(o, Options::default());
    }
}
