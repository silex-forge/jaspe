//! Lecture bornée des scripts de construction (`outils/lecture_bornee.rs`,
//! relecture 3, B1) : un fichier plus gros que sa borne, un dossier ou un
//! fichier absent font échouer la construction avec un message, sans
//! rien lire au-delà de la borne.

use std::path::{Path, PathBuf};

include!("../../../outils/lecture_bornee.rs");

/// Dossier de travail du test `name`, vidé.
fn work(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("lecture-bornee")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Message de la panique de `f`.
fn refusal<T>(f: impl FnOnce() -> T + std::panic::UnwindSafe) -> String {
    let payload = std::panic::catch_unwind(f)
        .err()
        .expect("la lecture devait échouer");
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_default()
}

#[test]
#[cfg_attr(
    miri,
    ignore = "lit et écrit des fichiers : Miri isole le système de fichiers ; sur l'hôte"
)]
fn a_file_within_its_bound_is_read_whole() {
    let dir = work("entier");
    let path = dir.join("jetons.toml");
    std::fs::write(&path, "clé = \"é\"\n").unwrap();
    assert_eq!(read_text_bounded(&path, 64), "clé = \"é\"\n");
    // À la borne exacte : accepté.
    std::fs::write(&path, [7u8; 64]).unwrap();
    assert_eq!(read_bounded(&path, 64), [7u8; 64]);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "lit et écrit des fichiers : Miri isole le système de fichiers ; sur l'hôte"
)]
fn a_file_beyond_its_bound_is_refused_before_it_is_read() {
    let dir = work("geant");
    let path = dir.join("jetons.toml");
    // Fichier creux de 128 Mio : aucun bloc n'est écrit ni lu.
    std::fs::File::create(&path)
        .unwrap()
        .set_len(128 << 20)
        .unwrap();
    let said = refusal(|| read_bounded(&path, 1 << 20));
    assert!(
        said.contains("134217728 octets, plus que la borne de 1048576 octets"),
        "{said}"
    );
    // Un octet de trop suffit.
    std::fs::write(&path, [0u8; 65]).unwrap();
    assert!(refusal(|| read_bounded(&path, 64)).contains("plus que la borne de 64"));
}

#[test]
#[cfg_attr(
    miri,
    ignore = "lit et écrit des fichiers : Miri isole le système de fichiers ; sur l'hôte"
)]
fn only_an_ordinary_utf8_file_is_read() {
    let dir = work("ordinaire");
    assert!(refusal(|| read_bounded(&dir, 64)).contains("n'est pas un fichier ordinaire"));
    assert!(refusal(|| read_bounded(&dir.join("absent"), 64)).contains("lecture de"));
    let path = dir.join("latin1.toml");
    std::fs::write(&path, [0xE9u8]).unwrap();
    assert!(refusal(|| read_text_bounded(&path, 64)).contains("n'est pas de l'UTF-8"));
}

#[test]
#[cfg_attr(
    miri,
    ignore = "lit et écrit des fichiers : Miri isole le système de fichiers ; sur l'hôte"
)]
fn a_directory_beyond_its_bound_is_refused() {
    let dir = work("dossier");
    for k in 0..5 {
        std::fs::write(dir.join(format!("{k}.svg")), "").unwrap();
    }
    assert_eq!(read_dir_bounded(&dir, 5).len(), 5);
    assert!(refusal(|| read_dir_bounded(&dir, 4)).contains("plus que la borne de 4 entrées"));
}

/// Un fichier peut contenir plus qu'il ne l'annonce (il grandit entre le
/// contrôle et la lecture ; sous Linux, les fichiers de `/proc` annoncent
/// zéro octet) : la lecture elle-même s'arrête un octet après la borne et
/// refuse.
#[test]
#[cfg(target_os = "linux")]
#[cfg_attr(
    miri,
    ignore = "lit et écrit des fichiers : Miri isole le système de fichiers ; sur l'hôte"
)]
fn a_file_longer_than_it_says_is_refused_while_it_is_read() {
    let path = Path::new("/proc/self/status");
    assert_eq!(std::fs::metadata(path).unwrap().len(), 0, "taille annoncée");
    let said = refusal(|| read_bounded(path, 16));
    assert!(said.contains("plus que la borne de 16 octets"), "{said}");
    assert!(!said.contains(" 0 octets"), "refusé à la lecture : {said}");
}
