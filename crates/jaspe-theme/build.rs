//! Lit `design/tokens.toml` (sous-ensemble de TOML : tables,
//! chaînes, entiers, tableaux d'une ligne ; le reste est gardé brut et
//! ignoré) et écrit `tokens.rs` dans `OUT_DIR` : énumérations des schémas
//! et thèmes, palettes typées, mesures entières. Toute incohérence du
//! fichier (couleur mal formée, clés différentes d'un thème à l'autre,
//! champs en double) fait échouer la compilation avec un message.
//!
//! Aucune dépendance : un lecteur TOML réduit suffit pour un fichier que le
//! projet produit lui-même.

use std::fmt::Write as _;
use std::path::PathBuf;

#[derive(Clone, Debug)]
enum Value {
    Str(String),
    Int(i64),
    StrArray(Vec<String>),
    /// Table en ligne d'entiers : `{ taille = 12, interligne = 16 }`.
    IntTable(Vec<(String, i64)>),
    Other,
}

type Table = Vec<(String, Value)>;

// Lecture bornée des fichiers sources (`outils/lecture_bornee.rs`).
include!("../../outils/lecture_bornee.rs");

/// Retire un commentaire `#` hors des chaînes.
fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut prev = ' ';
    for (i, c) in line.char_indices() {
        match c {
            '"' if prev != '\\' => in_str = !in_str,
            '#' if !in_str => return &line[..i],
            _ => {}
        }
        prev = c;
    }
    line
}

fn parse_value(raw: &str, where_: &str) -> Value {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix('"') {
        let end = rest
            .rfind('"')
            .unwrap_or_else(|| panic!("{where_} : chaîne non fermée"));
        return Value::Str(rest[..end].replace("\\\"", "\""));
    }
    if let Ok(v) = raw.parse::<i64>() {
        return Value::Int(v);
    }
    if let Some(inner) = raw.strip_prefix('{').and_then(|r| r.strip_suffix('}')) {
        let items: Option<Vec<(String, i64)>> = inner
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                let (k, v) = s.split_once('=')?;
                Some((k.trim().to_string(), v.trim().parse::<i64>().ok()?))
            })
            .collect();
        return items.map_or(Value::Other, Value::IntTable);
    }
    if let Some(inner) = raw.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        let items: Vec<&str> = inner
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if items
            .iter()
            .all(|s| s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
        {
            return Value::StrArray(
                items
                    .iter()
                    .map(|s| s[1..s.len() - 1].to_string())
                    .collect(),
            );
        }
        return Value::Other;
    }
    if raw.starts_with('[') {
        panic!("{where_} : tableau sur plusieurs lignes non pris en charge");
    }
    Value::Other
}

fn parse(text: &str) -> Vec<(String, Table)> {
    let mut tables: Vec<(String, Table)> = vec![(String::new(), Vec::new())];
    for (n, line) in text.lines().enumerate() {
        let line = strip_comment(line).trim();
        if line.is_empty() {
            continue;
        }
        let where_ = format!("tokens.toml:{}", n + 1);
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let name = name.trim().to_string();
            assert!(
                tables.iter().all(|(t, _)| *t != name),
                "{where_} : table [{name}] en double"
            );
            tables.push((name, Vec::new()));
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .unwrap_or_else(|| panic!("{where_} : ligne illisible « {line} »"));
        let key = key.trim().trim_matches('"').to_string();
        let value = parse_value(value, &where_);
        let table = &mut tables.last_mut().expect("table courante").1;
        assert!(
            table.iter().all(|(k, _)| *k != key),
            "{where_} : clé {key} en double"
        );
        table.push((key, value));
    }
    tables
}

fn table<'a>(doc: &'a [(String, Table)], name: &str) -> &'a Table {
    doc.iter()
        .find(|(t, _)| t == name)
        .map(|(_, t)| t)
        .unwrap_or_else(|| panic!("tokens.toml : table [{name}] absente"))
}

fn get<'a>(t: &'a Table, key: &str, table_name: &str) -> &'a Value {
    t.iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
        .unwrap_or_else(|| panic!("tokens.toml : [{table_name}] sans {key}"))
}

fn string(t: &Table, key: &str, table_name: &str) -> String {
    match get(t, key, table_name) {
        Value::Str(s) => s.clone(),
        v => panic!("tokens.toml : [{table_name}] {key} n'est pas une chaîne ({v:?})"),
    }
}

fn strings(t: &Table, key: &str, table_name: &str) -> Vec<String> {
    match get(t, key, table_name) {
        Value::StrArray(s) => s.clone(),
        v => panic!("tokens.toml : [{table_name}] {key} n'est pas une liste de chaînes ({v:?})"),
    }
}

/// `#RRGGBB` → `0xRRGGBB`.
fn color(v: &Value, ctx: &str) -> u32 {
    let Value::Str(s) = v else {
        panic!("tokens.toml : {ctx} n'est pas une couleur");
    };
    let hex = s
        .strip_prefix('#')
        .filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .unwrap_or_else(|| panic!("tokens.toml : {ctx} = « {s} » n'est pas #RRGGBB"));
    u32::from_str_radix(hex, 16).expect("hexadécimal vérifié")
}

fn camel(id: &str) -> String {
    let mut c = id.chars();
    c.next()
        .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
        .unwrap_or_default()
}

/// `texte_doux` → `TexteDoux`, `icone_1` → `Icone1`.
fn pascal(id: &str) -> String {
    id.split('_').map(camel).collect()
}

fn theme_variant(id: &str) -> &'static str {
    match id {
        "sombre" => "Dark",
        "clair" => "Light",
        _ => panic!("tokens.toml : thème inconnu {id}"),
    }
}

/// Couleurs d'une table, dans l'ordre du fichier.
fn colors(doc: &[(String, Table)], name: &str) -> Vec<(String, u32)> {
    table(doc, name)
        .iter()
        .map(|(k, v)| (k.clone(), color(v, &format!("[{name}] {k}"))))
        .collect()
}

fn keys(c: &[(String, u32)]) -> Vec<&str> {
    c.iter().map(|(k, _)| k.as_str()).collect()
}

const SYSTEM_ONLY: &str = "cadre_systeme";

/// Tables de mesures : (table, module Rust).
const METRICS: &[(&str, &str, &str)] = &[
    ("espace", "space", "Espacements (px à 1×), charte 4.1."),
    (
        "trait",
        "stroke",
        "Épaisseurs de trait (px à 1×), charte 4.3.",
    ),
    ("pan", "pan", "Longueurs de pan (px à 1×), charte 4.2."),
    (
        "strate",
        "strate",
        "Décalages de la strate (px à 1×), charte 4.4.",
    ),
    (
        "hauteur",
        "height",
        "Hauteurs et largeurs de composants (px à 1×), charte 4.5.",
    ),
    (
        "texte",
        "text",
        "Bornes de largeur liées au texte (px à 1×), charte 11.",
    ),
    (
        "effets",
        "effects",
        "Effets réservés pour une version future (`docs/design/effets.md`).",
    ),
];

fn main() {
    let path = std::env::var_os("JASPE_TOKENS").map_or_else(
        || {
            PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
                .join("../../design/tokens.toml")
        },
        PathBuf::from,
    );
    println!("cargo:rerun-if-changed={}", path.display());
    println!("cargo:rerun-if-env-changed=JASPE_TOKENS");
    println!("cargo:rerun-if-changed=../../outils/lecture_bornee.rs");
    // Le chemin peut venir de l'environnement : fichier ordinaire, 1 Mio
    // au plus (le fichier du dépôt pèse 13 Kio).
    let text = read_text_bounded(&path, 1 << 20);
    let doc = parse(&text);

    let meta = table(&doc, "meta");
    let version = string(meta, "version", "meta");
    let schemes = strings(meta, "schemas", "meta");
    let themes = strings(meta, "themes", "meta");
    let default_scheme = string(meta, "schema_par_defaut", "meta");
    let default_theme = string(meta, "theme_par_defaut", "meta");
    assert!(
        schemes.contains(&default_scheme),
        "schéma par défaut inconnu"
    );
    assert!(themes.contains(&default_theme), "thème par défaut inconnu");

    // Palette d'application : neutre (sans le cadre système) + état +
    // schéma ; mêmes clés partout, noms disjoints.
    let mut fields: Vec<String> = Vec::new();
    let mut system_frame: Vec<u32> = Vec::new();
    // values[schéma][thème] = couleurs dans l'ordre de `fields`.
    let mut values: Vec<Vec<Vec<u32>>> = vec![Vec::new(); schemes.len()];
    for (ti, th) in themes.iter().enumerate() {
        let neutral = colors(&doc, &format!("theme.{th}.neutre"));
        let state = colors(&doc, &format!("theme.{th}.etat"));
        let frame = neutral
            .iter()
            .find(|(k, _)| k == SYSTEM_ONLY)
            .unwrap_or_else(|| panic!("[theme.{th}.neutre] sans {SYSTEM_ONLY}"))
            .1;
        system_frame.push(frame);
        for (si, sc) in schemes.iter().enumerate() {
            let scheme = colors(&doc, &format!("schema.{sc}.{th}"));
            let all: Vec<(String, u32)> = neutral
                .iter()
                .filter(|(k, _)| k != SYSTEM_ONLY)
                .chain(&state)
                .chain(&scheme)
                .cloned()
                .collect();
            let names: Vec<String> = keys(&all).iter().map(|s| (*s).to_string()).collect();
            let mut sorted = names.clone();
            sorted.sort();
            sorted.dedup();
            assert_eq!(
                sorted.len(),
                names.len(),
                "noms de couleurs en double ({sc}/{th})"
            );
            if ti == 0 && si == 0 {
                fields = names;
            } else {
                assert_eq!(fields, names, "clés différentes pour {sc}/{th}");
            }
            values[si].push(all.iter().map(|(_, v)| *v).collect());
        }
    }

    let mut out = String::new();
    let w = &mut out;
    writeln!(
        w,
        "// Généré par build.rs depuis tokens.toml {version} — ne pas éditer."
    )
    .unwrap();
    writeln!(w, "/// Version de `tokens.toml` lue à la compilation.").unwrap();
    writeln!(w, "pub const TOKENS_VERSION: &str = {version:?};\n").unwrap();

    // Thèmes.
    writeln!(w, "/// Thème (clair ou sombre).").unwrap();
    writeln!(
        w,
        "#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]\npub enum Theme {{"
    )
    .unwrap();
    for th in &themes {
        writeln!(w, "    /// Thème « {th} ».\n    {},", theme_variant(th)).unwrap();
    }
    writeln!(w, "}}\n\nimpl Theme {{").unwrap();
    let list: Vec<String> = themes
        .iter()
        .map(|t| format!("Self::{}", theme_variant(t)))
        .collect();
    writeln!(
        w,
        "    /// Tous les thèmes.\n    pub const ALL: [Self; {}] = [{}];",
        themes.len(),
        list.join(", ")
    )
    .unwrap();
    writeln!(
        w,
        "    /// Thème par défaut.\n    pub const DEFAULT: Self = Self::{};",
        theme_variant(&default_theme)
    )
    .unwrap();
    writeln!(w, "    /// Identifiant dans `tokens.toml`.\n    #[must_use]\n    pub const fn id(self) -> &'static str {{\n        match self {{").unwrap();
    for th in &themes {
        writeln!(w, "            Self::{} => {th:?},", theme_variant(th)).unwrap();
    }
    writeln!(w, "        }}\n    }}\n}}\n").unwrap();

    // Schémas.
    writeln!(w, "/// Schéma de couleur (accent et couleurs des icônes).").unwrap();
    writeln!(
        w,
        "#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]\npub enum Scheme {{"
    )
    .unwrap();
    for sc in &schemes {
        let name = string(table(&doc, &format!("schema.{sc}")), "nom", sc);
        writeln!(w, "    /// {name}.\n    {},", camel(sc)).unwrap();
    }
    writeln!(w, "}}\n\nimpl Scheme {{").unwrap();
    let list: Vec<String> = schemes
        .iter()
        .map(|s| format!("Self::{}", camel(s)))
        .collect();
    writeln!(
        w,
        "    /// Tous les schémas.\n    pub const ALL: [Self; {}] = [{}];",
        schemes.len(),
        list.join(", ")
    )
    .unwrap();
    writeln!(
        w,
        "    /// Schéma par défaut.\n    pub const DEFAULT: Self = Self::{};",
        camel(&default_scheme)
    )
    .unwrap();
    writeln!(w, "    /// Identifiant dans `tokens.toml`.\n    #[must_use]\n    pub const fn id(self) -> &'static str {{\n        match self {{").unwrap();
    for sc in &schemes {
        writeln!(w, "            Self::{} => {sc:?},", camel(sc)).unwrap();
    }
    writeln!(w, "        }}\n    }}\n    /// Nom affiché (français).\n    #[must_use]\n    pub const fn name(self) -> &'static str {{\n        match self {{").unwrap();
    for sc in &schemes {
        let name = string(table(&doc, &format!("schema.{sc}")), "nom", sc);
        writeln!(w, "            Self::{} => {name:?},", camel(sc)).unwrap();
    }
    writeln!(w, "        }}\n    }}\n}}\n").unwrap();

    // Palette d'application.
    writeln!(w, "/// Palette d'une application : base neutre (sans `cadre_systeme`, réservé\n/// au système), états et schéma. Noms de champs = jetons de la charte.").unwrap();
    writeln!(
        w,
        "#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]\npub struct AppPalette {{"
    )
    .unwrap();
    for f in &fields {
        writeln!(w, "    /// Jeton `{f}`.\n    pub {f}: Rgb,").unwrap();
    }
    writeln!(w, "}}\n").unwrap();
    // Jetons nommés : ce que les listes d'affichage portent à la place
    // des couleurs (la palette ne se lit qu'au dessin).
    writeln!(w, "/// Jeton de couleur de la palette d'application (charte 2) : les listes\n/// d'affichage portent des jetons, la palette les résout au dessin.\n#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]\npub enum Token {{").unwrap();
    for f in &fields {
        writeln!(w, "    /// Jeton `{f}`.\n    {},", pascal(f)).unwrap();
    }
    writeln!(w, "}}\n\nimpl Token {{\n    /// Tous les jetons, dans l'ordre de `tokens.toml`.\n    pub const ALL: [Self; {}] = [{}];\n\n    /// Nom dans `tokens.toml`.\n    #[must_use]\n    pub const fn name(self) -> &'static str {{\n        match self {{", fields.len(), fields.iter().map(|f| format!("Self::{}", pascal(f))).collect::<Vec<_>>().join(", ")).unwrap();
    for f in &fields {
        writeln!(w, "            Self::{} => {f:?},", pascal(f)).unwrap();
    }
    writeln!(w, "        }}\n    }}\n}}\n\nimpl AppPalette {{\n    /// Couleur du jeton.\n    #[must_use]\n    pub const fn get(&self, token: Token) -> Rgb {{\n        match token {{").unwrap();
    for f in &fields {
        writeln!(w, "            Token::{} => self.{f},", pascal(f)).unwrap();
    }
    writeln!(w, "        }}\n    }}\n}}\n").unwrap();
    writeln!(
        w,
        "const APP: [[AppPalette; {}]; {}] = [",
        themes.len(),
        schemes.len()
    )
    .unwrap();
    for per_scheme in &values {
        writeln!(w, "    [").unwrap();
        for per_theme in per_scheme {
            writeln!(w, "        AppPalette {{").unwrap();
            for (f, v) in fields.iter().zip(per_theme) {
                writeln!(w, "            {f}: Rgb::from_hex(0x{v:06X}),").unwrap();
            }
            writeln!(w, "        }},").unwrap();
        }
        writeln!(w, "    ],").unwrap();
    }
    writeln!(w, "];\n").unwrap();
    writeln!(w, "/// Palette d'application du schéma et du thème.\n#[must_use]\npub const fn app_palette(scheme: Scheme, theme: Theme) -> AppPalette {{\n    APP[scheme as usize][theme as usize]\n}}\n").unwrap();

    // Palette du terminal (charte 2.5) : `[theme.<thème>.terminal]`, les
    // seize couleurs ANSI dans l'ordre des index 0 à 15.
    const ANSI: [&str; 8] = [
        "noir", "rouge", "vert", "jaune", "bleu", "magenta", "cyan", "blanc",
    ];
    writeln!(w, "/// Palette du terminal d'un thème (charte 2.5) : le terminal n'applique\n/// pas l'accent du schéma, sauf au curseur.\n#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct TerminalPalette {{\n    /// Fond (`fond`).\n    pub background: Rgb,\n    /// Texte par défaut (`texte`).\n    pub foreground: Rgb,\n    /// Les seize couleurs ANSI, index 0 à 15 (`noir` … `blanc`, puis les\n    /// mêmes en `_vif`).\n    pub ansi: [Rgb; 16],\n}}\n").unwrap();
    writeln!(w, "const TERMINAL: [TerminalPalette; {}] = [", themes.len()).unwrap();
    for th in &themes {
        let name = format!("theme.{th}.terminal");
        let t = table(&doc, &name);
        let hex = |k: &str| color(get(t, k, &name), &format!("[{name}] {k}"));
        let ansi: Vec<String> = ANSI
            .iter()
            .map(|c| hex(c))
            .chain(ANSI.iter().map(|c| hex(&format!("{c}_vif"))))
            .map(|v| format!("Rgb::from_hex(0x{v:06X})"))
            .collect();
        writeln!(
            w,
            "    TerminalPalette {{\n        background: Rgb::from_hex(0x{:06X}),\n        foreground: Rgb::from_hex(0x{:06X}),\n        ansi: [{}],\n    }},",
            hex("fond"),
            hex("texte"),
            ansi.join(", ")
        )
        .unwrap();
    }
    writeln!(w, "];\n").unwrap();
    writeln!(w, "/// Palette du terminal du thème.\n#[must_use]\npub const fn terminal_palette(theme: Theme) -> TerminalPalette {{\n    TERMINAL[theme as usize]\n}}\n").unwrap();
    // Couleurs de données (charte 2.5b) : `[theme.<thème>.donnees]`, dans
    // l'ordre du fichier.
    const DATA: [&str; 8] = [
        "bleu", "violet", "sarcelle", "orange", "rose", "vert", "ambre", "ardoise",
    ];
    writeln!(w, "/// Les huit couleurs de données d'un thème (charte 2.5b), dans l'ordre :\n/// bleu, violet, sarcelle, orange, rose, vert, ambre, ardoise.\n#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct DataPalette {{\n    /// Les couleurs.\n    pub colors: [Rgb; 8],\n}}\n").unwrap();
    writeln!(w, "const DATA: [DataPalette; {}] = [", themes.len()).unwrap();
    for th in &themes {
        let name = format!("theme.{th}.donnees");
        let t = table(&doc, &name);
        let colors: Vec<String> = DATA
            .iter()
            .map(|k| {
                format!(
                    "Rgb::from_hex(0x{:06X})",
                    color(get(t, k, &name), &format!("[{name}] {k}"))
                )
            })
            .collect();
        writeln!(
            w,
            "    DataPalette {{\n        colors: [{}],\n    }},",
            colors.join(", ")
        )
        .unwrap();
    }
    writeln!(w, "];\n").unwrap();
    writeln!(w, "/// Les couleurs de données du thème.\n#[must_use]\npub const fn data_palette(theme: Theme) -> DataPalette {{\n    DATA[theme as usize]\n}}\n").unwrap();
    writeln!(
        w,
        "#[cfg(feature = \"system\")]\nconst SYSTEM_FRAME: [Rgb; {}] = [{}];\n",
        themes.len(),
        system_frame
            .iter()
            .map(|v| format!("Rgb::from_hex(0x{v:06X})"))
            .collect::<Vec<_>>()
            .join(", ")
    )
    .unwrap();

    // Mesures.
    for (tname, module, doc_line) in METRICS {
        writeln!(w, "/// {doc_line}\npub mod {module} {{").unwrap();
        for (k, v) in table(&doc, tname) {
            if let Value::Int(i) = v {
                let i = u32::try_from(*i).unwrap_or_else(|_| panic!("[{tname}] {k} hors de u32"));
                writeln!(
                    w,
                    "    /// Jeton `{tname}.{k}`.\n    pub const {}: u32 = {i};",
                    k.to_ascii_uppercase()
                )
                .unwrap();
            }
        }
        writeln!(w, "}}\n").unwrap();
    }

    // Échelle typographique (charte 3.2).
    writeln!(w, "/// Échelle typographique (px à 1×), charte 3.2.\npub mod font {{\n    /// Une marche de l'échelle.\n    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]\n    pub struct Type {{\n        /// Taille (px par em).\n        pub size: u32,\n        /// Interligne (px).\n        pub line_height: u32,\n        /// Graisse (400 ou 600).\n        pub weight: u32,\n    }}\n").unwrap();
    for (k, v) in table(&doc, "police.echelle") {
        let Value::IntTable(t) = v else {
            panic!("[police.echelle] {k} : table en ligne attendue");
        };
        let field = |name: &str| {
            let v = t
                .iter()
                .find(|(n, _)| n == name)
                .unwrap_or_else(|| panic!("[police.echelle] {k} sans {name}"))
                .1;
            u32::try_from(v).unwrap_or_else(|_| panic!("[police.echelle] {k}.{name} hors de u32"))
        };
        writeln!(
            w,
            "    /// Marche `police.echelle.{k}`.\n    pub const {}: Type = Type {{ size: {}, line_height: {}, weight: {} }};",
            k.to_ascii_uppercase(),
            field("taille"),
            field("interligne"),
            field("graisse")
        )
        .unwrap();
    }
    writeln!(w, "}}\n").unwrap();

    let dest = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("tokens.rs");
    std::fs::write(&dest, out).expect("écriture de tokens.rs");
}
