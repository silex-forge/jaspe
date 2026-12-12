// Lecture bornée pour les scripts de construction, incluse par
// `include!("../../outils/lecture_bornee.rs")` dans chaque `build.rs` (les
// scripts n'ont pas de crate commune). Un script de construction lit des
// fichiers du dépôt, mais leur chemin peut venir de l'environnement
// (`JASPE_TOKENS`) ou d'un lien : rien n'est lu sans borne. Avant 0.41.6,
// un fichier de jetons de 128 Mio coûtait 665 Mio de mémoire avant d'être
// refusé (relecture 3, B1).
//
// Tests : `crates/jaspe-testkit/tests/lecture_bornee.rs`.

/// Octets de `path`, qui doit être un fichier ordinaire d'au plus `max`
/// octets : sinon la construction échoue avec un message, sans rien lire
/// de plus que la borne (même si le fichier grandit entre le contrôle et
/// la lecture).
#[allow(dead_code)]
fn read_bounded(path: &std::path::Path, max: u64) -> Vec<u8> {
    use std::io::Read as _;
    let shown = path.display();
    let meta = std::fs::metadata(path).unwrap_or_else(|e| panic!("lecture de {shown} : {e}"));
    assert!(meta.is_file(), "{shown} n'est pas un fichier ordinaire");
    assert!(
        meta.len() <= max,
        "{shown} : {} octets, plus que la borne de {max} octets",
        meta.len()
    );
    let file = std::fs::File::open(path).unwrap_or_else(|e| panic!("lecture de {shown} : {e}"));
    let mut bytes = Vec::new();
    file.take(max.saturating_add(1))
        .read_to_end(&mut bytes)
        .unwrap_or_else(|e| panic!("lecture de {shown} : {e}"));
    assert!(
        u64::try_from(bytes.len()).is_ok_and(|n| n <= max),
        "{shown} : plus que la borne de {max} octets"
    );
    bytes
}

/// Texte UTF-8 de `path`, dans les mêmes bornes que [`read_bounded`].
#[allow(dead_code)]
fn read_text_bounded(path: &std::path::Path, max: u64) -> String {
    String::from_utf8(read_bounded(path, max))
        .unwrap_or_else(|_| panic!("{} n'est pas de l'UTF-8", path.display()))
}

/// Entrées du dossier `dir`, au plus `max` : au-delà la construction
/// échoue.
#[allow(dead_code)]
fn read_dir_bounded(dir: &std::path::Path, max: usize) -> Vec<std::path::PathBuf> {
    let shown = dir.display();
    let entries: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("lecture de {shown} : {e}"))
        .take(max.saturating_add(1))
        .map(|e| {
            e.unwrap_or_else(|e| panic!("lecture de {shown} : {e}"))
                .path()
        })
        .collect();
    assert!(
        entries.len() <= max,
        "{shown} : plus que la borne de {max} entrées"
    );
    entries
}
