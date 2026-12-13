//! Pré-rend les logos des pierres que le bureau montre (Jaspe sur le
//! bouton-logo, Silex pour « À propos ») depuis leurs fichiers canoniques
//! `design/logo/*.svg`, jamais retouchés : poids par plan
//! (`jaspe_icons::logo_planes`) et couleurs du fichier. Le binaire du
//! bureau n'embarque ainsi ni lecteur SVG ni rastériseur de logos.

use std::fmt::Write as _;
use std::path::PathBuf;

// Lecture bornée des fichiers sources (`outils/lecture_bornee.rs`).
include!("../../outils/lecture_bornee.rs");

/// Taille au plus d'un logo source.
const MAX_SOURCE: u64 = 256 << 10;

/// Côtés des logos pré-rendus : 24, 32 et 64 unités × 1, 2 et 3.
const SIDES: [u32; 8] = [24, 32, 48, 64, 72, 96, 128, 192];

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    println!(
        "cargo:rerun-if-changed={}",
        root.join("design/logo").display()
    );
    println!("cargo:rerun-if-changed=../../outils/lecture_bornee.rs");
    let mut rs = String::new();
    for stone in ["jaspe", "silex"] {
        let path = root.join(format!("design/logo/{stone}.svg"));
        let svg = read_bounded(&path, MAX_SOURCE);
        let icon = jaspe_svg_subset::parse_literal(&svg)
            .unwrap_or_else(|e| panic!("{} : {e:?}", path.display()));
        let colors: Vec<u32> = icon.colors.iter().map(|rgb| 0xff00_0000 | rgb).collect();
        // 24, 32 et 64 unités, aux échelles 1 à 3 du bureau.
        for side in SIDES {
            let planes = jaspe_icons::logo_planes(&icon, side, false)
                .unwrap_or_else(|e| panic!("{stone} à {side} px : {e:?}"));
            let file = format!("{stone}-{side}.planes");
            std::fs::write(out.join(&file), &planes.data).expect("écriture des plans");
            writeln!(
                rs,
                "Logo {{ name: \"{stone}\", side: {side}, planes: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{file}\")), colors: &{colors:?} }},"
            )
            .expect("écriture");
        }
    }
    std::fs::write(
        out.join("logos.rs"),
        format!(
            "/// Logos pré-rendus par `build.rs`.\nstatic LOGOS: [Logo; {}] = [\n{rs}];\n",
            2 * SIDES.len()
        ),
    )
    .expect("écriture de logos.rs");
}
