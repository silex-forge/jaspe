//! Jeu fermé d'icônes du menu de démarrage, pré-rendu à la construction :
//! l'icône « autre système » (`computer` d'IconPark), prise telle quelle
//! dans l'atlas de `jaspe-iconpark` (même dérivation que sur le bureau), et
//! le logo de Silex, lu dans son fichier canonique `design/logo/silex.svg`
//! par `jaspe_svg_subset::parse_literal` (ses propres couleurs ; s'il
//! manquait, l'emplacement du logo resterait vide, zéro plan). Rendus en poids par plan (`jaspe_icons::planes`) à
//! 24 px ; le menu les teint à l'exécution sans rastériseur. Écrit
//! `OUT_DIR/boot_icons.rs`, avec l'empreinte des fichiers sources lus ;
//! aucun SVG n'est lu à l'exécution.

use std::fmt::Write as _;
use std::path::PathBuf;

use jaspe_icons::{Atlas, IconSize, logo_planes, planes};

// Lecture bornée des fichiers sources (`outils/lecture_bornee.rs`).
include!("../../outils/lecture_bornee.rs");

/// Octets lus au plus d'un fichier source (SVG, retouches).
const MAX_SOURCE: u64 = 256 << 10;

/// Tables d'un dessin : poids des plans gardés, et pour chacun sa couleur
/// (littérale `0xRRGGBB`) ou son emplacement (0 à 3).
fn table(rs: &mut String, name: &str, doc: &str, p: &jaspe_icons::Planes, keep: &[usize]) {
    let n = (p.size * p.size) as usize;
    let mut data = Vec::with_capacity(n * keep.len());
    for &k in keep {
        data.extend_from_slice(&p.data[k * n..(k + 1) * n]);
    }
    writeln!(rs, "/// {doc}").unwrap();
    writeln!(rs, "pub(crate) static {name}: [u8; {}] = [", data.len()).unwrap();
    for row in data.chunks(32) {
        let line: Vec<String> = row.iter().map(u8::to_string).collect();
        writeln!(rs, "    {},", line.join(", ")).unwrap();
    }
    writeln!(rs, "];").unwrap();
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn main() {
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let root = dir.join("../..");
    // Le dossier entier : la création de design/logo/silex.svg relance.
    println!("cargo:rerun-if-changed={}", root.join("design").display());
    let logo_path = root.join("design/logo/silex.svg");
    let mut sources = Vec::new();
    println!("cargo:rerun-if-changed=../../outils/lecture_bornee.rs");
    // Un logo absent laisse son emplacement vide ; présent, il est lu
    // dans la borne des SVG (256 Kio ; l'analyseur refuse au-delà de 64).
    let (logo_colors, lp) = match logo_path
        .exists()
        .then(|| read_bounded(&logo_path, MAX_SOURCE))
    {
        Some(svg) => {
            let logo = jaspe_svg_subset::parse_literal(&svg)
                .unwrap_or_else(|e| panic!("{} refusé : {e:?}", logo_path.display()));
            sources.extend_from_slice(b"silex.svg\0");
            sources.extend_from_slice(&svg);
            // Rendu de logo : fidèle au fichier (ni facteur de trait, ni
            // épaisseur arrondie, ni calage sur la grille).
            let p = logo_planes(&logo, 24, false).expect("logo à 24 px");
            (logo.colors, Some(p))
        }
        None => (Vec::new(), None),
    };
    let size = IconSize::S24;
    for rel in [
        "assets/icons/iconpark/Hardware/computer.svg",
        "design/outils/retouches.toml",
    ] {
        let bytes = read_bounded(&root.join(rel), MAX_SOURCE);
        sources.extend_from_slice(rel.as_bytes());
        sources.push(0);
        sources.extend_from_slice(&bytes);
    }
    let atlas = Atlas::parse(jaspe_iconpark::ATLAS).expect("atlas IconPark");
    let id = atlas.id("computer").expect("icône computer d'IconPark");
    let other = atlas.icon(id).expect("géométrie de computer");
    let op = planes(&other, size, 1, false).expect("computer à 24 px");
    // Plans vides retirés : seuls les emplacements peints sont gardés.
    let used: Vec<usize> = (0..op.count).filter(|&k| op.used(k)).collect();

    let mut rs = String::new();
    writeln!(rs, "// Engendré par build.rs : ne pas modifier.").unwrap();
    writeln!(rs, "/// Côté des icônes pré-rendues.").unwrap();
    writeln!(rs, "pub(crate) const SIDE: u32 = {};", size.px()).unwrap();
    writeln!(
        rs,
        "/// Empreinte FNV-1a 64 des fichiers sources lus pour le jeu pré-rendu\n\
         /// (`design/logo/silex.svg` s'il existe, `computer.svg` d'IconPark,\n\
         /// `design/outils/retouches.toml`)."
    )
    .unwrap();
    writeln!(
        rs,
        "pub const ICON_SOURCES_FNV: u64 = {:#018x};",
        fnv(&sources)
    )
    .unwrap();
    writeln!(
        rs,
        "/// Couleurs du logo, une par plan (celles du fichier ; aucune : pas de logo)."
    )
    .unwrap();
    let colors: Vec<String> = logo_colors.iter().map(|c| format!("{c:#08x}")).collect();
    writeln!(
        rs,
        "pub(crate) const LOGO_COLORS: [u32; {}] = [{}];",
        colors.len(),
        colors.join(", ")
    )
    .unwrap();
    match &lp {
        Some(lp) => {
            let all: Vec<usize> = (0..lp.count).collect();
            table(
                &mut rs,
                "LOGO_PLANES",
                "Logo de Silex, poids des plans.",
                lp,
                &all,
            );
        }
        None => {
            writeln!(rs, "/// Logo de Silex : pas encore versé, aucun plan.").unwrap();
            writeln!(rs, "pub(crate) static LOGO_PLANES: [u8; 0] = [];").unwrap();
        }
    }
    writeln!(
        rs,
        "/// Emplacement de couleur (A = 0 … D = 3) de chaque plan gardé de « autre système »."
    )
    .unwrap();
    let slots: Vec<String> = used.iter().map(usize::to_string).collect();
    writeln!(
        rs,
        "pub(crate) const OTHER_SLOTS: [usize; {}] = [{}];",
        used.len(),
        slots.join(", ")
    )
    .unwrap();
    table(
        &mut rs,
        "OTHER_PLANES",
        "« Autre système » (computer d'IconPark), poids des plans gardés.",
        &op,
        &used,
    );

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(out.join("boot_icons.rs"), rs).expect("écriture de boot_icons.rs");
}
