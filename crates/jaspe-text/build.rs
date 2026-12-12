//! Tables Unicode de `jaspe-text`, produites à la construction depuis les
//! fichiers officiels de la base Unicode (`third_party/unicode/`,
//! version et licence notées dans `NOTICE` et `README.md`).
//!
//! Format compact : une suite triée de débuts de plages, chacun empaqueté
//! dans un `u32` (`point de code << 8 | valeur`) ; une plage court jusqu'au
//! début suivant. La recherche est dichotomique. Toute ligne mal formée
//! fait échouer la compilation avec un message.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

// Lecture bornée des fichiers sources (`outils/lecture_bornee.rs`).
include!("../../outils/lecture_bornee.rs");

/// Dernier point de code plus un.
const END: u32 = 0x11_0000;

fn ucd_dir() -> PathBuf {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    Path::new(&manifest).join("../../third_party/unicode")
}

fn read(name: &str) -> String {
    let path = ucd_dir().join(name);
    println!("cargo:rerun-if-changed={}", path.display());
    println!("cargo:rerun-if-changed=../../outils/lecture_bornee.rs");
    // Le plus gros fichier de la base Unicode employé pèse 282 Kio.
    read_text_bounded(&path, 4 << 20)
}

fn hex(s: &str, line: &str) -> u32 {
    let v =
        u32::from_str_radix(s.trim(), 16).unwrap_or_else(|_| panic!("ligne mal formée : {line}"));
    assert!(v < END, "point de code hors d'Unicode : {line}");
    v
}

/// Plage `XXXX` ou `XXXX..YYYY` (bornes comprises) → [début, fin + 1).
fn range(s: &str, line: &str) -> (u32, u32) {
    match s.split_once("..") {
        Some((a, b)) => (hex(a, line), hex(b, line) + 1),
        None => {
            let a = hex(s, line);
            (a, a + 1)
        }
    }
}

/// Lignes de données « plage ; valeur » (commentaires retirés).
fn records(text: &str) -> Vec<(u32, u32, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let data = line.split('#').next().unwrap_or("").trim();
        if data.is_empty() {
            continue;
        }
        let mut fields = data.split(';').map(str::trim);
        let r = fields
            .next()
            .unwrap_or_else(|| panic!("ligne mal formée : {line}"));
        let v = fields
            .next()
            .unwrap_or_else(|| panic!("ligne mal formée : {line}"));
        let (a, b) = range(r, line);
        out.push((a, b, v.to_string()));
    }
    out
}

/// Valeur par point de code → débuts de plages empaquetés.
fn pack(values: &[u8]) -> Vec<u32> {
    let mut out = Vec::new();
    let mut prev = None;
    for (cp, &v) in (0u32..).zip(values) {
        if prev != Some(v) {
            out.push(cp << 8 | u32::from(v));
            prev = Some(v);
        }
    }
    out
}

fn emit(out: &mut String, name: &str, doc: &str, table: &[u32]) {
    writeln!(out, "/// {doc}").unwrap();
    writeln!(out, "pub static {name}: [u32; {}] = [", table.len()).unwrap();
    for chunk in table.chunks(8) {
        let items: Vec<String> = chunk.iter().map(|v| format!("0x{v:08X}")).collect();
        writeln!(out, "    {},", items.join(", ")).unwrap();
    }
    writeln!(out, "];").unwrap();
}

/// Classes de caractères utiles à la mise en forme (voir `unicode.rs`).
fn general() -> Vec<u32> {
    // Absent du fichier : non attribué (Cn).
    let mut v = vec![6u8; END as usize];
    for (a, b, gc) in records(&read("DerivedGeneralCategory.txt")) {
        let class = match gc.as_str() {
            "Mn" | "Me" => 1,
            "Mc" => 7,
            "Cf" => 2,
            "Cc" => 3,
            "Zs" => 4,
            "Zl" | "Zp" => 5,
            "Cn" => 6,
            _ => 0,
        };
        for c in a..b {
            v[c as usize] = class;
        }
    }
    pack(&v)
}

/// Classes bidirectionnelles, dans l'ordre de `bidi::BidiClass`.
const BIDI_CLASSES: [(&str, &str); 23] = [
    ("L", "Left_To_Right"),
    ("R", "Right_To_Left"),
    ("AL", "Arabic_Letter"),
    ("EN", "European_Number"),
    ("ES", "European_Separator"),
    ("ET", "European_Terminator"),
    ("AN", "Arabic_Number"),
    ("CS", "Common_Separator"),
    ("NSM", "Nonspacing_Mark"),
    ("BN", "Boundary_Neutral"),
    ("B", "Paragraph_Separator"),
    ("S", "Segment_Separator"),
    ("WS", "White_Space"),
    ("ON", "Other_Neutral"),
    ("LRE", "Left_To_Right_Embedding"),
    ("LRO", "Left_To_Right_Override"),
    ("RLE", "Right_To_Left_Embedding"),
    ("RLO", "Right_To_Left_Override"),
    ("PDF", "Pop_Directional_Format"),
    ("LRI", "Left_To_Right_Isolate"),
    ("RLI", "Right_To_Left_Isolate"),
    ("FSI", "First_Strong_Isolate"),
    ("PDI", "Pop_Directional_Isolate"),
];

fn bidi_class(name: &str, line: &str) -> u8 {
    let i = BIDI_CLASSES
        .iter()
        .position(|(s, l)| *s == name || *l == name)
        .unwrap_or_else(|| panic!("classe bidirectionnelle inconnue : {line}"));
    u8::try_from(i).expect("23 classes")
}

/// Classes bidirectionnelles : valeurs par défaut des lignes `@missing`
/// (dans l'ordre, les plus précises en dernier), puis les données.
fn bidi() -> Vec<u32> {
    let text = read("DerivedBidiClass.txt");
    let mut v = vec![0u8; END as usize];
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("# @missing:") {
            let (r, name) = rest
                .split_once(';')
                .unwrap_or_else(|| panic!("ligne mal formée : {line}"));
            let (a, b) = range(r.trim(), line);
            let c = bidi_class(name.trim(), line);
            v[a as usize..b as usize].fill(c);
        }
    }
    for (a, b, name) in records(&text) {
        let c = bidi_class(&name, &name);
        v[a as usize..b as usize].fill(c);
    }
    pack(&v)
}

/// Paires `point de code ; point de code` (sans plage), triées.
fn pairs(name: &str) -> Vec<(u32, u32, String)> {
    let mut out = Vec::new();
    for line in read(name).lines() {
        let data = line.split('#').next().unwrap_or("").trim();
        if data.is_empty() {
            continue;
        }
        let f: Vec<&str> = data.split(';').map(str::trim).collect();
        assert!(f.len() >= 2, "ligne mal formée : {line}");
        out.push((
            hex(f[0], line),
            hex(f[1], line),
            f.get(2).copied().unwrap_or("").to_string(),
        ));
    }
    out.sort_unstable();
    assert!(out.windows(2).all(|w| w[0].0 < w[1].0), "{name} : doublon");
    out
}

fn main() {
    let mut out = String::new();
    writeln!(
        out,
        "// Produit par build.rs depuis la base Unicode ; ne pas éditer."
    )
    .unwrap();
    emit(
        &mut out,
        "GENERAL",
        "Classes générales réduites, en débuts de plages empaquetés.",
        &general(),
    );
    emit(
        &mut out,
        "BIDI",
        "Classes bidirectionnelles (ordre de `BidiClass`), en débuts de plages empaquetés.",
        &bidi(),
    );
    let mirrors = pairs("BidiMirroring.txt");
    writeln!(
        out,
        "/// Glyphes miroirs (Bidi_Mirroring_Glyph) : (point de code, miroir), triés."
    )
    .unwrap();
    writeln!(
        out,
        "pub static MIRRORS: [(u32, u32); {}] = [",
        mirrors.len()
    )
    .unwrap();
    for (a, b, _) in &mirrors {
        writeln!(out, "    (0x{a:04X}, 0x{b:04X}),").unwrap();
    }
    writeln!(out, "];").unwrap();
    let brackets = pairs("BidiBrackets.txt");
    writeln!(
        out,
        "/// Paires de crochets (Bidi_Paired_Bracket) : (point de code, paire, ouvrant), triés."
    )
    .unwrap();
    writeln!(
        out,
        "pub static BRACKETS: [(u32, u32, bool); {}] = [",
        brackets.len()
    )
    .unwrap();
    for (a, b, t) in &brackets {
        let open = match t.as_str() {
            "o" => true,
            "c" => false,
            _ => panic!("BidiBrackets.txt : type inconnu {t}"),
        };
        writeln!(out, "    (0x{a:04X}, 0x{b:04X}, {open}),").unwrap();
    }
    writeln!(out, "];").unwrap();
    let dest = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("unicode_tables.rs");
    std::fs::write(&dest, out).unwrap_or_else(|e| panic!("{}: {e}", dest.display()));
    println!("cargo:rerun-if-changed=build.rs");
}
