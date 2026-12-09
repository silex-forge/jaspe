//! Compile l'atlas des icônes IconPark : lit `assets/icons/iconpark/<Catégorie>/<nom>.svg`,
//! le dérive (retouches de `design/outils/retouches.toml`, puis règle du
//! cœur : voir `derive.rs`), l'analyse par `jaspe-svg-subset`, l'encode par
//! `jaspe-icons::encode` et écrit dans `OUT_DIR` l'atlas binaire
//! (`iconpark.atlas`) et la liste des noms (`iconpark.rs`).
//!
//! La construction échoue si un dessin est refusé par le sous-ensemble, si
//! une retouche vise une icône absente, ou si deux icônes portent le même
//! nom.

#[path = "derive.rs"]
#[allow(dead_code)]
mod derive;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// (« Catégorie/nom », nom, chemin) de chaque SVG, triés.
fn svg_files(root: &Path) -> Vec<(String, String, PathBuf)> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap_or_else(|e| panic!("lecture de {} : {e}", root.display()))
        .map(|e| e.expect("entrée de répertoire").path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    let mut files = Vec::new();
    for dir in dirs {
        let category = dir
            .file_name()
            .and_then(|s| s.to_str())
            .expect("nom de catégorie UTF-8")
            .to_string();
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
            files.push((format!("{category}/{name}"), name, path));
        }
    }
    files
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let root = manifest.join("../../assets/icons/iconpark");
    let retouches_path = manifest.join("../../design/outils/retouches.toml");
    println!("cargo:rerun-if-changed={}", root.display());
    println!("cargo:rerun-if-changed={}", retouches_path.display());
    println!("cargo:rerun-if-changed=derive.rs");

    let retouches_text = std::fs::read_to_string(&retouches_path)
        .unwrap_or_else(|e| panic!("lecture de {} : {e}", retouches_path.display()));
    let retouches = derive::parse_retouches(&retouches_text)
        .unwrap_or_else(|e| panic!("{} : {e}", retouches_path.display()));

    let files = svg_files(&root);
    for (key, _) in &retouches {
        assert!(
            files.iter().any(|(k, _, _)| k == key),
            "retouche de {key}, absente de {}",
            root.display()
        );
    }
    let mut accepted = Vec::new();
    for (key, name, path) in files {
        println!("cargo:rerun-if-changed={}", path.display());
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("lecture de {} : {e}", path.display()));
        let r = retouches.iter().find(|(k, _)| *k == key).map(|(_, r)| r);
        let drawing =
            derive::derive(&text, r).unwrap_or_else(|e| panic!("{} : {e}", path.display()));
        let icon = jaspe_svg_subset::parse(drawing.to_svg().as_bytes())
            .unwrap_or_else(|e| panic!("{} refusée : {e:?}", path.display()));
        accepted.push((name, icon));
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
    std::fs::write(out.join("iconpark.rs"), rs).expect("écriture de iconpark.rs");
}
