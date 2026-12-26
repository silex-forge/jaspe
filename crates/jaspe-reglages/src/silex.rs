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
/// La carte graphique dessine le bureau, si la machine sait le faire. Éteint
/// au départ : lui confier le bureau est un choix.
pub const ACCELERATION: &str = "bureau.rendu-accelere";
/// La touche Silex seule ouvre le lanceur.
pub const SUPER_KEY: &str = "bureau.touche-silex";
/// Vitesse du pointeur, en pour cent (50 à 300 : hors de là, il ne se
/// conduit plus).
pub const POINTER_SPEED: &str = "bureau.souris-vitesse";
/// Accélération du pointeur.
pub const POINTER_ACCELERATION: &str = "bureau.souris-acceleration";
/// Sens du défilement : `classique` ou `naturel`.
pub const SCROLL_DIRECTION: &str = "bureau.souris-defilement";
/// Lignes par cran de molette (1 à 10).
pub const SCROLL_LINES: &str = "bureau.souris-lignes";
/// Boutons échangés, pour la main gauche.
pub const LEFT_HANDED: &str = "bureau.souris-gaucher";
/// Délai du double-clic : `libre` (sans limite), `long`, `moyen`, `court`.
pub const DOUBLE_CLICK: &str = "bureau.souris-double-clic";

/// Les réglages de la souris, que « Rétablir » remet ensemble à leur
/// valeur de départ.
pub const MOUSE: [&str; 6] = [
    POINTER_SPEED,
    POINTER_ACCELERATION,
    SCROLL_DIRECTION,
    SCROLL_LINES,
    LEFT_HANDED,
    DOUBLE_CLICK,
];

/// Niveau de maîtrise : `novice`, `intermediaire`, `expert`. Il décide de ce
/// que Réglages montre et du ton des aides, jamais de ce qui est appliqué.
pub const LEVEL: &str = "bureau.niveau";

/// Taille du texte du Terminal, en unités de l'interface (10 à 24).
pub const TERMINAL_SIZE: &str = "bureau.terminal-taille";
/// Couleurs du Terminal : `bureau` (le thème du bureau), `sombre`, `clair`.
pub const TERMINAL_COLORS: &str = "bureau.terminal-couleurs";
/// Forme du curseur du Terminal : `pave`, `barre`, `trait`.
pub const TERMINAL_CURSOR: &str = "bureau.terminal-curseur";
/// Le curseur du Terminal clignote.
pub const TERMINAL_BLINK: &str = "bureau.terminal-clignotement";
/// Lignes d'historique d'une fenêtre de Terminal, au plus.
pub const TERMINAL_HISTORY: &str = "bureau.terminal-historique";
/// Ce que le programme écrit ramène la vue en bas.
pub const TERMINAL_FOLLOW_OUTPUT: &str = "bureau.terminal-suit-sortie";
/// Ce qui est tapé ramène la vue en bas.
pub const TERMINAL_FOLLOW_KEYS: &str = "bureau.terminal-suit-frappe";

/// Les réglages du Terminal, que « Rétablir » remet ensemble à leur valeur
/// de départ.
pub const TERMINAL: [&str; 7] = [
    TERMINAL_SIZE,
    TERMINAL_COLORS,
    TERMINAL_CURSOR,
    TERMINAL_BLINK,
    TERMINAL_HISTORY,
    TERMINAL_FOLLOW_OUTPUT,
    TERMINAL_FOLLOW_KEYS,
];

const fn label(key: &'static str, fr: &'static str) -> Label {
    Label { key, fr }
}

const fn choice(id: &'static str, key: &'static str, fr: &'static str) -> Choice {
    Choice {
        id,
        label: label(key, fr),
    }
}

const LEVELS: &[Choice] = &[
    choice("novice", "reglages-niveau-novice", "Novice"),
    choice(
        "intermediaire",
        "reglages-niveau-intermediaire",
        "Intermédiaire",
    ),
    choice("expert", "reglages-niveau-expert", "Expert"),
];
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

const DIRECTIONS: &[Choice] = &[
    choice("classique", "reglages-defilement-classique", "Classique"),
    choice("naturel", "reglages-defilement-naturel", "Naturel"),
];

const DOUBLE_CLICKS: &[Choice] = &[
    choice("libre", "reglages-double-clic-libre", "Sans limite"),
    choice("long", "reglages-double-clic-long", "Long (0,8 s)"),
    choice("moyen", "reglages-double-clic-moyen", "Moyen (0,5 s)"),
    choice("court", "reglages-double-clic-court", "Court (0,3 s)"),
];

const TERMINAL_THEMES: &[Choice] = &[
    choice("bureau", "reglages-terminal-bureau", "Comme le bureau"),
    choice("sombre", "reglages-terminal-sombre", "Sombre"),
    choice("clair", "reglages-terminal-clair", "Clair"),
];

const CURSORS: &[Choice] = &[
    choice("pave", "reglages-curseur-pave", "Pavé"),
    choice("barre", "reglages-curseur-barre", "Barre verticale"),
    choice("trait", "reglages-curseur-trait", "Trait sous le caractère"),
];

/// 2 000 au plus : la mémoire d'une fenêtre est bornée pour ce nombre.
const HISTORIES: &[Choice] = &[
    choice("0", "reglages-historique-0", "Aucun"),
    choice("500", "reglages-historique-500", "500 lignes"),
    choice("1000", "reglages-historique-1000", "1 000 lignes"),
    choice("2000", "reglages-historique-2000", "2 000 lignes"),
];

/// Les clés du bureau.
pub static DESKTOP_SCHEMA: Schema = Schema {
    owner: DESKTOP,
    keys: &[
        KeyDef {
            id: LEVEL,
            kind: Kind::Choice(LEVELS),
            initial: Initial::Choice("novice"),
            label: label("reglages-niveau", "Niveau de maîtrise"),
            keywords: &["débutant", "avancé", "aide", "options", "simple"],
        },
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
            id: ACCELERATION,
            kind: Kind::Bool,
            initial: Initial::Bool(false),
            label: label("reglages-acceleration", "Dessin par la carte graphique"),
            keywords: &["ombres", "effets", "accélération", "opale", "gpu"],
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
        KeyDef {
            id: POINTER_SPEED,
            kind: Kind::Int { min: 50, max: 300 },
            initial: Initial::Int(100),
            label: label("reglages-souris-vitesse", "Vitesse du pointeur"),
            keywords: &["souris", "pavé tactile", "curseur", "sensibilité"],
        },
        KeyDef {
            id: POINTER_ACCELERATION,
            kind: Kind::Bool,
            initial: Initial::Bool(false),
            label: label("reglages-souris-acceleration", "Accélération du pointeur"),
            keywords: &["souris", "pavé tactile", "vitesse", "précision"],
        },
        KeyDef {
            id: SCROLL_DIRECTION,
            kind: Kind::Choice(DIRECTIONS),
            initial: Initial::Choice("classique"),
            label: label("reglages-souris-defilement", "Sens du défilement"),
            keywords: &["souris", "molette", "pavé tactile", "inversé"],
        },
        KeyDef {
            id: SCROLL_LINES,
            kind: Kind::Int { min: 1, max: 10 },
            initial: Initial::Int(3),
            label: label("reglages-souris-lignes", "Vitesse du défilement"),
            keywords: &["souris", "molette", "lignes", "cran"],
        },
        KeyDef {
            id: LEFT_HANDED,
            kind: Kind::Bool,
            initial: Initial::Bool(false),
            label: label("reglages-souris-gaucher", "Souris pour gaucher"),
            keywords: &["main gauche", "boutons", "inverser", "échanger"],
        },
        KeyDef {
            id: DOUBLE_CLICK,
            kind: Kind::Choice(DOUBLE_CLICKS),
            initial: Initial::Choice("libre"),
            label: label("reglages-souris-double-clic", "Délai du double-clic"),
            keywords: &["souris", "ouvrir", "clic", "temps"],
        },
        KeyDef {
            id: TERMINAL_SIZE,
            kind: Kind::Int { min: 10, max: 24 },
            initial: Initial::Int(13),
            label: label("reglages-terminal-taille", "Taille du texte du Terminal"),
            keywords: &["police", "caractères", "zoom", "agrandir", "console"],
        },
        KeyDef {
            id: TERMINAL_COLORS,
            kind: Kind::Choice(TERMINAL_THEMES),
            initial: Initial::Choice("bureau"),
            label: label("reglages-terminal-couleurs", "Couleurs du Terminal"),
            keywords: &["thème", "fond", "contraste", "console"],
        },
        KeyDef {
            id: TERMINAL_CURSOR,
            kind: Kind::Choice(CURSORS),
            initial: Initial::Choice("pave"),
            label: label("reglages-terminal-curseur", "Forme du curseur"),
            keywords: &["terminal", "console", "pavé", "barre", "souligné"],
        },
        KeyDef {
            id: TERMINAL_BLINK,
            kind: Kind::Bool,
            initial: Initial::Bool(false),
            label: label("reglages-terminal-clignotement", "Curseur clignotant"),
            keywords: &["terminal", "console", "clignoter", "clignotement"],
        },
        KeyDef {
            id: TERMINAL_HISTORY,
            kind: Kind::Choice(HISTORIES),
            initial: Initial::Choice("2000"),
            label: label("reglages-terminal-historique", "Historique du Terminal"),
            keywords: &["défilement", "lignes", "mémoire", "console"],
        },
        KeyDef {
            id: TERMINAL_FOLLOW_OUTPUT,
            kind: Kind::Bool,
            initial: Initial::Bool(false),
            label: label(
                "reglages-terminal-suit-sortie",
                "Revenir en bas quand le programme écrit",
            ),
            keywords: &["terminal", "défilement", "sortie", "console"],
        },
        KeyDef {
            id: TERMINAL_FOLLOW_KEYS,
            kind: Kind::Bool,
            initial: Initial::Bool(true),
            label: label(
                "reglages-terminal-suit-frappe",
                "Revenir en bas à la frappe",
            ),
            keywords: &["terminal", "défilement", "clavier", "console"],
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
        let keys = [THEME, SCHEME, ACCELERATION, SCALE, LAYOUT, CLOCK, SUPER_KEY];
        for key in keys.into_iter().chain(MOUSE).chain(TERMINAL) {
            let value = store.get(SETTINGS_APP, key).unwrap();
            assert_eq!(store.set(SETTINGS_APP, key, value), Ok(false), "{key}");
        }
        assert_eq!(
            store.set(SETTINGS_APP, THEME, Value::Choice("clair".into())),
            Ok(true)
        );
    }

    /// Confier le bureau à la carte graphique est un choix, jamais un départ.
    #[test]
    fn the_acceleration_starts_off() {
        let store = Store::new(&SCHEMAS).unwrap();
        assert_eq!(store.get(DESKTOP, ACCELERATION), Ok(Value::Bool(false)));
    }

    /// Une vitesse qui rendrait le pointeur inutilisable est refusée.
    #[test]
    fn an_unusable_pointer_is_refused() {
        let mut store = Store::new(&SCHEMAS).unwrap();
        for (key, values) in [
            (POINTER_SPEED, [i64::MIN, 0, 49, 301]),
            (SCROLL_LINES, [-3, 0, 11, i64::MAX]),
            (TERMINAL_SIZE, [i64::MIN, 0, 9, 25]),
        ] {
            let before = store.get(DESKTOP, key).unwrap();
            for v in values {
                assert!(store.set(DESKTOP, key, Value::Int(v)).is_err(), "{key} {v}");
            }
            assert_eq!(store.get(DESKTOP, key).unwrap(), before);
        }
    }
}
