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

/// Dernier point de code plus un.
const END: u32 = 0x11_0000;

fn ucd_dir() -> PathBuf {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    Path::new(&manifest).join("../../third_party/unicode")
}

fn read(name: &str) -> String {
    let path = ucd_dir().join(name);
    println!("cargo:rerun-if-changed={}", path.display());
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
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
    let dest = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("unicode_tables.rs");
    std::fs::write(&dest, out).unwrap_or_else(|e| panic!("{}: {e}", dest.display()));
    println!("cargo:rerun-if-changed=build.rs");
}
