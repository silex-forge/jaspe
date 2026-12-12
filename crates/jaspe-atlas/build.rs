//! Atlas de démarrage (`BOOT`) : jeu de caractères et faces déclarés ici,
//! glyphes rastérisés par le moteur de polices à la construction
//! (`jaspe-atlas-build`), source Rust écrite dans `OUT_DIR/boot.rs`.

use jaspe_theme::font::{self, Type};

// Lecture bornée des fichiers sources (`outils/lecture_bornee.rs`).
include!("../../outils/lecture_bornee.rs");

/// Caractères déclarés : français et anglais complets (ASCII, Latin-1,
/// `Œ œ Ÿ`, ponctuation typographique, espaces fines), contrôles et
/// caractères de format invisibles (avance nulle, comme le moteur),
/// caractère de remplacement des séquences UTF-8 invalides. Pas de
/// marques de sens (U+200E, U+200F) : l'atlas n'a pas de bidirectionnel.
fn chars() -> Vec<char> {
    let ranges = [
        0x00..=0x1F,
        0x20..=0x7E,
        0x7F..=0x9F,
        0xA0..=0xFF,
        0x2009..=0x2009,
        0x200B..=0x200B,
        0x2010..=0x2011,
        0x2013..=0x2014,
        0x2018..=0x201E,
        0x2020..=0x2022,
        0x2026..=0x2026,
        0x2028..=0x2028,
        0x2030..=0x2030,
        0x2032..=0x2033,
        0x2039..=0x203A,
        0x202F..=0x202F,
        0x2060..=0x2060,
        0x20AC..=0x20AC,
        0x2122..=0x2122,
        0xFEFF..=0xFEFF,
        0xFFFD..=0xFFFD,
    ];
    let mut out: Vec<char> = ranges
        .into_iter()
        .flatten()
        .filter_map(char::from_u32)
        .collect();
    out.extend(['Œ', 'œ', 'Ÿ']);
    out
}

/// Faces déclarées : celles des widgets du profil de démarrage (liste,
/// bouton, étiquette de titre).
const FACES: [Type; 3] = [font::CORPS, font::CORPS_FORT, font::TITRE];

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let path = format!("{dir}/../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
    println!("cargo:rerun-if-changed=../../outils/lecture_bornee.rs");
    // La police de la charte pèse 115 Kio.
    let font = read_bounded(std::path::Path::new(&path), 8 << 20);
    let faces: Vec<(u16, u16)> = FACES
        .iter()
        .map(|t| {
            (
                u16::try_from(t.size).expect("taille"),
                u16::try_from(t.weight).expect("graisse"),
            )
        })
        .collect();
    let chars = chars();
    let g = jaspe_atlas_build::generate(&jaspe_atlas_build::Spec {
        font: &font,
        chars: &chars,
        faces: &faces,
        name: "BOOT",
    })
    .expect("atlas de démarrage");
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    std::fs::write(format!("{out}/boot.rs"), g.source).expect("boot.rs");
    std::fs::write(format!("{out}/boot.txt"), g.report).expect("boot.txt");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={path}");
}
