//! Comparaison à des images de référence versées dans `tests/ref/`.
//!
//! Les références sont calculées par notre code, relues à l'œil (texte
//! P2/P3, ou rendu ASCII dans le message d'échec), puis versées. Une
//! différence fait échouer le test, écrit l'image obtenue dans
//! `target/raster-diff/` et nomme les deux sommes FNV-1a. `JASPE_BLESS=1`
//! régénère les références (à relire avant de verser).

use std::path::PathBuf;

use crate::{Pnm, fnv1a64};

/// Répertoire des références : `tests/ref/`.
#[must_use]
pub fn reference_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/ref")
}

fn diff_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/raster-diff")
}

/// Empreinte versée d'une grande image : `largeur hauteur fnv` (FNV-1a 64
/// des octets, en hexadécimal), une ligne.
fn digest_line(img: &Pnm) -> String {
    format!("{} {} {:016x}\n", img.width, img.height, fnv1a64(&img.data))
}

/// Compare `actual` à l'empreinte versée `tests/ref/<name>.fnv` : pour les
/// planches trop grandes pour un texte P2/P3. L'image elle-même est écrite
/// en binaire (P5/P6) dans `target/raster-diff/<name>.<ext>` en cas d'écart
/// et sous `JASPE_BLESS=1` (qui régénère l'empreinte), pour être relue.
///
/// # Panics
/// Si l'empreinte manque ou diffère (sauf `JASPE_BLESS=1`).
pub fn assert_digest(name: &str, actual: &Pnm) {
    let path = reference_dir().join(format!("{name}.fnv"));
    let line = digest_line(actual);
    let image = diff_dir().join(format!("{name}.{}", actual.kind.extension()));
    if std::env::var_os("JASPE_BLESS").is_some_and(|v| v == "1") {
        std::fs::create_dir_all(reference_dir()).expect("création de tests/ref");
        std::fs::write(&path, &line).expect("écriture de l'empreinte");
        let _ = std::fs::create_dir_all(diff_dir());
        let _ = std::fs::write(&image, actual.to_binary());
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "empreinte {} illisible ({e}) ; JASPE_BLESS=1 pour la créer",
            path.display()
        )
    });
    if expected != line {
        let _ = std::fs::create_dir_all(diff_dir());
        let _ = std::fs::write(&image, actual.to_binary());
        panic!(
            "image {name} différente de son empreinte : attendu {}, obtenu {} (écrit dans {})",
            expected.trim_end(),
            line.trim_end(),
            image.display()
        );
    }
}

/// Compare `actual` à la référence `name` (sans extension).
///
/// # Panics
/// Si la référence manque ou diffère (sauf `JASPE_BLESS=1`, qui l'écrit).
pub fn assert_reference(name: &str, actual: &Pnm) {
    let path = reference_dir().join(format!("{name}.{}", actual.kind.extension()));
    if std::env::var_os("JASPE_BLESS").is_some_and(|v| v == "1") {
        std::fs::create_dir_all(reference_dir()).expect("création de tests/ref");
        std::fs::write(&path, actual.to_text()).expect("écriture de la référence");
        return;
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "référence {} illisible ({e}) ; JASPE_BLESS=1 pour la créer",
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

/// Compare les rangées `rows` de `actual` à celles de la référence `name`
/// (même taille d'image exigée) ; ne l'écrit jamais. Sert sous Miri, où
/// une image entière coûte trop : on ne dessine que ce qui tombe dans une
/// bande, et l'hôte vérifie que la bande seule donne les mêmes pixels. La
/// comparaison se fait sur le texte des rangées (une ligne de texte par
/// rangée, celui qu'écrit [`Pnm::to_text`]) : rien n'est relu en nombres.
///
/// # Panics
/// Si la référence manque, n'a pas la taille de `actual`, ou diffère
/// dans la bande.
pub fn assert_reference_rows(name: &str, actual: &Pnm, rows: std::ops::Range<usize>) {
    use std::fmt::Write as _;
    let path = reference_dir().join(format!("{name}.{}", actual.kind.extension()));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("référence {} illisible ({e})", path.display()));
    let mut lines = text.lines();
    let magic = match actual.kind {
        crate::PnmKind::Gray => "P2",
        crate::PnmKind::Rgb => "P3",
    };
    let header = [
        magic.to_owned(),
        format!("{} {}", actual.width, actual.height),
        "255".to_owned(),
    ];
    for h in &header {
        assert_eq!(
            lines.next(),
            Some(h.as_str()),
            "{name} : en-tête différent de la référence"
        );
    }
    let row_len = actual.width * actual.kind.channels();
    let mut line = String::new();
    for (y, expected) in lines.enumerate().take(rows.end).skip(rows.start) {
        line.clear();
        for (i, v) in actual.data[y * row_len..(y + 1) * row_len]
            .iter()
            .enumerate()
        {
            if i > 0 {
                line.push(' ');
            }
            let _ = write!(line, "{v}");
        }
        assert!(
            expected == line,
            "{name} : rangée {y} différente de la référence"
        );
    }
}
