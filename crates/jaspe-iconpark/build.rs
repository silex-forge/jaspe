//! Compile l'atlas des icônes IconPark : lit `assets/icons/iconpark/<Catégorie>/<nom>.svg`
//! par `jaspe-svg-subset`, l'encode par `jaspe-icons::encode` et écrit dans
//! `OUT_DIR` l'atlas binaire (`iconpark.atlas`) et la liste des noms
//! (`iconpark.rs`).
//!
//! Les icônes que le sous-ensemble SVG refuse sont déclarées dans
//! [`UNSUPPORTED`] avec leur raison. La construction échoue si une icône non
//! déclarée est refusée, si une icône déclarée est désormais acceptée (la
//! liste doit suivre l'analyseur), ou si deux icônes portent le même nom.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Icônes refusées par le sous-ensemble SVG, et pourquoi.
const UNSUPPORTED: &[(&str, &str)] = &[
    ("camera", RX),
    ("attention", CLIP_RULE),
    ("forbid", CLIP_RULE),
    ("info", CLIP_RULE),
    ("clear", CLIP_RULE),
    ("lock", RX),
    ("unlock", RX),
    ("view-grid-card", RX),
    ("computer", RX),
    ("cpu", CLIP_RULE),
    ("ethernet-off", RX),
    ("ethernet-on", RX),
    ("router", RX),
    ("voice", RX),
    ("box", RX),
    ("file-zip", RX),
    ("view-list", RX),
    ("terminal", RX),
    ("earth", CLIP_RULE),
];

const RX: &str = "rect à coins arrondis (rx), refusé par le sous-ensemble";
const CLIP_RULE: &str = "attribut clip-rule, inconnu du sous-ensemble";

fn svg_files(root: &Path) -> Vec<(String, PathBuf)> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap_or_else(|e| panic!("lecture de {} : {e}", root.display()))
        .map(|e| e.expect("entrée de répertoire").path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    let mut files = Vec::new();
    for dir in dirs {
        let mut svgs: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("lecture de {} : {e}", dir.display()))
            .map(|e| e.expect("entrée de répertoire").path())
            .filter(|p| p.extension().is_some_and(|x| x == "svg"))
            .collect();
        svgs.sort();
        for path in svgs {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .expect("nom de fichier UTF-8")
                .to_string();
            files.push((name, path));
        }
    }
    files
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let root = manifest.join("../../assets/icons/iconpark");
    println!("cargo:rerun-if-changed={}", root.display());

    let mut accepted = Vec::new();
    let mut refused = Vec::new();
    for (name, path) in svg_files(&root) {
        println!("cargo:rerun-if-changed={}", path.display());
        let bytes =
            std::fs::read(&path).unwrap_or_else(|e| panic!("lecture de {} : {e}", path.display()));
        let declared = UNSUPPORTED.iter().find(|(n, _)| *n == name);
        match (jaspe_svg_subset::parse(&bytes), declared) {
            (Ok(icon), None) => accepted.push((name, icon)),
            (Err(_), Some(&(n, why))) => refused.push((n, why)),
            (Err(e), None) => panic!("{} refusée ({e:?}) sans être déclarée", path.display()),
            (Ok(_), Some(_)) => panic!(
                "{} est acceptée : la retirer de UNSUPPORTED",
                path.display()
            ),
        }
    }
    for (n, _) in UNSUPPORTED {
        assert!(
            refused.iter().any(|(r, _)| r == n),
            "{n} déclarée dans UNSUPPORTED mais absente de {}",
            root.display()
        );
    }
    let mut names: Vec<&str> = accepted.iter().map(|(n, _)| n.as_str()).collect();
    names.sort_unstable();
    assert!(
        names.windows(2).all(|w| w[0] != w[1]),
        "deux icônes IconPark portent le même nom"
    );

    let refs: Vec<(&str, &jaspe_svg_subset::Icon)> =
        accepted.iter().map(|(n, i)| (n.as_str(), i)).collect();
    let atlas = jaspe_icons::encode(&refs).unwrap_or_else(|e| panic!("atlas : {e:?}"));

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(out.join("iconpark.atlas"), &atlas).expect("écriture de l'atlas");

    let mut rs = String::new();
    writeln!(
        rs,
        "/// Noms des {} icônes de l'atlas (nom de fichier IconPark sans `.svg`), triés.",
        names.len()
    )
    .unwrap();
    writeln!(rs, "pub const NAMES: [&str; {}] = [", names.len()).unwrap();
    for n in &names {
        writeln!(rs, "    {n:?},").unwrap();
    }
    writeln!(rs, "];").unwrap();
    refused.sort_unstable();
    writeln!(
        rs,
        "/// Icônes IconPark présentes mais refusées par le sous-ensemble SVG : (nom, raison)."
    )
    .unwrap();
    writeln!(
        rs,
        "pub const UNSUPPORTED: [(&str, &str); {}] = [",
        refused.len()
    )
    .unwrap();
    for (n, why) in &refused {
        writeln!(rs, "    ({n:?}, {why:?}),").unwrap();
    }
    writeln!(rs, "];").unwrap();
    std::fs::write(out.join("iconpark.rs"), rs).expect("écriture de iconpark.rs");
}
