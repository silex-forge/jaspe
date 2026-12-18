//! Les schémas de Silex : les clés du bureau, que le bureau applique dès
//! qu'elles changent et que l'application Réglages écrit.

use crate::schema::{Choice, Initial, KeyDef, Kind, Label, Schema};

/// Propriétaire des clés du bureau.
pub const DESKTOP: &str = "bureau";
/// Identifiant de l'application Réglages.
pub const SETTINGS_APP: &str = "reglages";

/// Thème clair ou sombre (identifiants de `jaspe_theme::Theme::id`).
pub const THEME: &str = "bureau.theme";
/// Schéma de couleurs, qui porte l'accent (`jaspe_theme::Scheme::id`).
pub const SCHEME: &str = "bureau.schema";
/// Échelle de l'interface : `auto`, `1`, `2` ou `3`.
pub const SCALE: &str = "bureau.echelle";
/// Disposition du clavier : `us` ou `fr`.
pub const LAYOUT: &str = "bureau.clavier";
/// L'heure dans le panneau.
pub const CLOCK: &str = "bureau.horloge";
/// La touche Silex seule ouvre le lanceur.
pub const SUPER_KEY: &str = "bureau.touche-silex";

const fn label(key: &'static str, fr: &'static str) -> Label {
    Label { key, fr }
}

const fn choice(id: &'static str, key: &'static str, fr: &'static str) -> Choice {
    Choice {
        id,
        label: label(key, fr),
    }
}

const THEMES: &[Choice] = &[
    choice("sombre", "reglages-theme-sombre", "Sombre"),
    choice("clair", "reglages-theme-clair", "Clair"),
];

const SCHEMES: &[Choice] = &[
    choice("galet", "reglages-schema-galet", "Galet"),
    choice("ardoise", "reglages-schema-ardoise", "Ardoise"),
    choice("geode", "reglages-schema-geode", "Géode"),
    choice("quartz", "reglages-schema-quartz", "Quartz"),
    choice("pyrite", "reglages-schema-pyrite", "Pyrite"),
    choice("onyx", "reglages-schema-onyx", "Onyx"),
];

const SCALES: &[Choice] = &[
    choice("auto", "reglages-echelle-auto", "Selon l'écran"),
    choice("1", "reglages-echelle-1", "100 %"),
    choice("2", "reglages-echelle-2", "200 %"),
    choice("3", "reglages-echelle-3", "300 %"),
];

const LAYOUTS: &[Choice] = &[
    choice("fr", "reglages-clavier-fr", "Français (AZERTY)"),
    choice("us", "reglages-clavier-us", "Anglais américain (QWERTY)"),
];

/// Les clés du bureau.
pub static DESKTOP_SCHEMA: Schema = Schema {
    owner: DESKTOP,
    keys: &[
        KeyDef {
            id: THEME,
            kind: Kind::Choice(THEMES),
            initial: Initial::Choice("sombre"),
            label: label("reglages-theme", "Thème"),
            keywords: &["apparence", "mode sombre", "mode clair", "nuit"],
        },
        KeyDef {
            id: SCHEME,
            kind: Kind::Choice(SCHEMES),
            initial: Initial::Choice("galet"),
            label: label("reglages-schema", "Schéma de couleurs"),
            keywords: &["accent", "couleur", "teinte", "apparence"],
        },
        KeyDef {
            id: SCALE,
            kind: Kind::Choice(SCALES),
            initial: Initial::Choice("auto"),
            label: label("reglages-echelle", "Échelle de l'interface"),
            keywords: &["taille", "zoom", "agrandir", "affichage", "hidpi"],
        },
        KeyDef {
            id: LAYOUT,
            kind: Kind::Choice(LAYOUTS),
            initial: Initial::Choice("fr"),
            label: label("reglages-clavier", "Disposition du clavier"),
            keywords: &["azerty", "qwerty", "touches", "langue"],
        },
        KeyDef {
            id: CLOCK,
            kind: Kind::Bool,
            initial: Initial::Bool(true),
            label: label("reglages-horloge", "Heure dans le panneau"),
            keywords: &["horloge", "montre", "panneau", "barre"],
        },
        KeyDef {
            id: SUPER_KEY,
            kind: Kind::Bool,
            initial: Initial::Bool(true),
            label: label("reglages-touche-silex", "La touche Silex ouvre le lanceur"),
            keywords: &["lanceur", "super", "windows", "raccourci", "applications"],
        },
    ],
};

/// Tous les schémas de Silex, dans l'ordre.
pub static SCHEMAS: [&Schema; 1] = [&DESKTOP_SCHEMA];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Access, Store, Value};

    #[test]
    fn the_desktop_schema_is_valid_and_settings_may_write_it() {
        let mut store = Store::new(&SCHEMAS).unwrap();
        store.grant(SETTINGS_APP, DESKTOP, Access::Write).unwrap();
        for key in [THEME, SCHEME, SCALE, LAYOUT, CLOCK, SUPER_KEY] {
            let value = store.get(SETTINGS_APP, key).unwrap();
            assert_eq!(store.set(SETTINGS_APP, key, value), Ok(false), "{key}");
        }
        assert_eq!(
            store.set(SETTINGS_APP, THEME, Value::Choice("clair".into())),
            Ok(true)
        );
    }
}
