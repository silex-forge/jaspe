//! Comparaison à des images de référence versées dans `ui/tests/ref/`.
//!
//! Les références sont calculées par notre code, relues à l'œil (texte
//! P2/P3, ou rendu ASCII dans le message d'échec), puis versées. Une
//! différence fait échouer le test, écrit l'image obtenue dans
//! `ui/target/raster-diff/` et nomme les deux sommes FNV-1a. `SILEX_BLESS=1`
//! régénère les références (à relire avant de verser).

use std::path::PathBuf;

use crate::{Pnm, fnv1a64};

/// Répertoire des références : `ui/tests/ref/`.
#[must_use]
pub fn reference_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/ref")
}

fn diff_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/raster-diff")
}

/// Compare `actual` à la référence `name` (sans extension).
///
/// # Panics
/// Si la référence manque ou diffère (sauf `SILEX_BLESS=1`, qui l'écrit).
pub fn assert_reference(name: &str, actual: &Pnm) {
    let path = reference_dir().join(format!("{name}.{}", actual.kind.extension()));
    if std::env::var_os("SILEX_BLESS").is_some_and(|v| v == "1") {
        std::fs::create_dir_all(reference_dir()).expect("création de tests/ref");
        std::fs::write(&path, actual.to_text()).expect("écriture de la référence");
        return;
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "référence {} illisible ({e}) ; SILEX_BLESS=1 pour la créer",
            path.display()
        )
    });
    let expected = Pnm::parse(&text).expect("référence mal formée");
    if &expected != actual {
        let out = diff_dir().join(format!("{name}.actual.{}", actual.kind.extension()));
        let _ = std::fs::create_dir_all(diff_dir());
        let _ = std::fs::write(&out, actual.to_text());
        panic!(
            "image {name} différente de sa référence : attendu {}×{} fnv {:016x}, obtenu {}×{} fnv {:016x} (écrit dans {})",
            expected.width,
            expected.height,
            fnv1a64(&expected.data),
            actual.width,
            actual.height,
            fnv1a64(&actual.data),
            out.display()
        );
    }
}
