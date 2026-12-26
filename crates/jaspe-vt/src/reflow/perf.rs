//! Coût du reflow sur un long historique : linéaire, sans surcoût caché.
//!
//! Aucune borne en millisecondes : la même machine va du simple au double
//! selon le cœur et la charge. Le reflow est comparé à un étalon mesuré dans
//! le même essai, sur les mêmes lignes.

use super::*;
use std::time::{Duration, Instant};

const LINES: usize = 10_000;
/// Mesures avant de conclure, et au plus. La plus courte de chaque côté
/// compte : une passe interrompue par le reste de la machine ne juge rien.
const PASSES: core::ops::Range<usize> = 3..25;

/// L'étalon : chaque ligne lue et copiée, `times` fois. Rien de `jaspe-vt`
/// n'y travaille : un ralentissement du code jugé ne ralentit pas son juge.
fn linear_passes(lines: &[Line], times: usize) -> Duration {
    let start = Instant::now();
    for line in (0..times).flat_map(|_| lines) {
        let copy: Vec<Cell> = line.cells().to_vec();
        let seen = copy.iter().filter(|c| c.c != ' ').count();
        std::hint::black_box((&copy, seen));
    }
    start.elapsed()
}

/// Redécoupe `lines` à `cols` colonnes et exige que cela coûte moins de deux
/// fois `usual` passes de l'étalon, son coût ordinaire (code non optimisé,
/// puis optimisé). Les deux mesures durent donc à peu près autant : une
/// machine chargée les interrompt autant l'une que l'autre.
fn stays_linear(lines: &[Line], cols: usize, usual: (usize, usize)) -> Vec<Line> {
    let usual = if cfg!(debug_assertions) {
        usual.0
    } else {
        usual.1
    };
    let (mut unit, mut spent) = (Duration::MAX, Duration::MAX);
    for pass in 1..=PASSES.end {
        unit = unit.min(linear_passes(lines, usual));
        let given = lines.to_vec();
        let start = Instant::now();
        let (out, _) = reflow(given, &[], cols);
        spent = spent.min(start.elapsed());
        if pass >= PASSES.start && spent < unit * 2 {
            return out;
        }
    }
    panic!(
        "reflow de {} lignes : {spent:?}, plus de deux fois {usual} passes linéaires ({unit:?})",
        lines.len()
    );
}

fn line_of(cols: usize, text: &str) -> Line {
    let mut line = Line::new(cols);
    for (c, ch) in text.chars().enumerate() {
        line.set(c, Cell::new(ch, Default::default()));
    }
    line
}

/// Un historique de 10 000 lignes courtes, redécoupé à chaque colonne
/// franchie pendant un glisser : 4 passes de
/// l'étalon environ, 3 en code optimisé.
#[test]
#[cfg_attr(
    miri,
    ignore = "mesure chronométrée sur 10 000 lignes : sans objet sous Miri ; sur l'hôte ; sous Miri, les essais de reflow/tests.rs parcourent le même repli"
)]
fn reflowing_ten_thousand_short_lines_is_fast() {
    let lines: Vec<Line> = (0..LINES)
        .map(|i| line_of(120, &format!("ligne {i} avec un peu de texte")))
        .collect();
    let out = stays_linear(&lines, 119, (4, 3));
    assert_eq!(out.len(), LINES);
    assert_eq!(
        out[9_999].text().trim_end(),
        "ligne 9999 avec un peu de texte"
    );
}

/// 10 000 lignes de 157 caractères, 200 → 120 colonnes : tout se replie :
/// 10 passes environ, 6 en code optimisé.
#[test]
#[cfg_attr(
    miri,
    ignore = "mesure chronométrée sur 10 000 lignes : sans objet sous Miri ; sur l'hôte ; sous Miri, les essais de reflow/tests.rs parcourent le même repli"
)]
fn reflowing_ten_thousand_long_lines_stays_bounded() {
    let lines: Vec<Line> = (0..LINES)
        .map(|i| line_of(200, &format!("{i:06} {}", "x".repeat(150))))
        .collect();
    let out = stays_linear(&lines, 120, (10, 6));
    assert_eq!(out.len(), 2 * LINES);
}
