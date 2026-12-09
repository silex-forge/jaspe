//! Conformité à l'algorithme bidirectionnel d'Unicode : 100 % des cas de
//! `BidiTest.txt` et de `BidiCharacterTest.txt` (Unicode 18.0.0).
//!
//! Les deux fichiers (15 Mo) ne sont pas versés : `third_party/unicode/
//! recuperer-tests-bidi.sh` les récupère et vérifie leurs sommes SHA-256
//! (`check.sh` le lance s'ils manquent). Trop longs pour Miri, qui passe
//! par les tests de `bidi.rs`.

#![cfg(not(miri))]

use std::path::PathBuf;

use jaspe_text::bidi::{BidiClass, BidiParagraph, Direction};

fn data(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../third_party/unicode/tests")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{} illisible ({e}) : lancer third_party/unicode/recuperer-tests-bidi.sh",
            path.display()
        )
    })
}

fn class(name: &str) -> BidiClass {
    BidiClass::ALL
        .iter()
        .copied()
        .find(|c| c.name() == name)
        .unwrap_or_else(|| panic!("classe inconnue : {name}"))
}

/// Niveaux attendus (`None` pour « x ») et ordre visuel attendu.
fn parse_levels(s: &str) -> Vec<Option<u8>> {
    s.split_whitespace()
        .map(|t| {
            if t == "x" {
                None
            } else {
                Some(t.parse().unwrap())
            }
        })
        .collect()
}

fn parse_order(s: &str) -> Vec<usize> {
    s.split_whitespace().map(|t| t.parse().unwrap()).collect()
}

/// Compare niveaux et ordre ; renvoie la description de l'écart.
fn compare(p: &BidiParagraph, levels: &[Option<u8>], order: &[usize]) -> Option<String> {
    let n = levels.len();
    let line = p.line_levels(0..n);
    for (i, want) in levels.iter().enumerate() {
        if let Some(w) = want
            && line[i] != *w
        {
            return Some(format!("niveaux {line:?}, attendu {levels:?}"));
        }
    }
    let visual: Vec<usize> = p
        .visual_order(0..n)
        .into_iter()
        .filter(|&i| levels[i].is_some())
        .collect();
    if visual != order {
        return Some(format!("ordre {visual:?}, attendu {order:?}"));
    }
    None
}

#[test]
fn bidi_test_txt_passes_entirely() {
    let text = data("BidiTest.txt");
    let (mut levels, mut order) = (Vec::new(), Vec::new());
    let (mut cases, mut failures) = (0usize, Vec::new());
    for (no, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        if let Some(l) = line.strip_prefix("@Levels:") {
            levels = parse_levels(l);
            continue;
        }
        if let Some(r) = line.strip_prefix("@Reorder:") {
            order = parse_order(r);
            continue;
        }
        if line.starts_with('@') {
            continue;
        }
        let (input, bits) = line.split_once(';').unwrap();
        let classes: Vec<BidiClass> = input.split_whitespace().map(class).collect();
        let bits = u8::from_str_radix(bits.trim(), 16).unwrap();
        for (bit, dir) in [
            (1, Direction::Auto),
            (2, Direction::Ltr),
            (4, Direction::Rtl),
        ] {
            if bits & bit == 0 {
                continue;
            }
            cases += 1;
            let p = BidiParagraph::from_classes(&classes, dir);
            if let Some(why) = compare(&p, &levels, &order) {
                failures.push(format!("ligne {} {input} ({dir:?}) : {why}", no + 1));
            }
        }
    }
    assert!(cases > 400_000, "{cases} cas seulement");
    assert!(
        failures.is_empty(),
        "{} échecs sur {cases} :\n{}",
        failures.len(),
        failures[..failures.len().min(20)].join("\n")
    );
}

#[test]
fn bidi_character_test_txt_passes_entirely() {
    let text = data("BidiCharacterTest.txt");
    let (mut cases, mut failures) = (0usize, Vec::new());
    for (no, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split(';').collect();
        assert_eq!(f.len(), 5, "ligne {}", no + 1);
        let chars: Vec<char> = f[0]
            .split_whitespace()
            .map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap())
            .collect();
        let dir = match f[1] {
            "0" => Direction::Ltr,
            "1" => Direction::Rtl,
            "2" => Direction::Auto,
            d => panic!("direction inconnue {d}"),
        };
        let para_level: u8 = f[2].parse().unwrap();
        let levels = parse_levels(f[3]);
        let order = parse_order(f[4]);
        cases += 1;
        let p = BidiParagraph::new(&chars, dir);
        let why = if p.paragraph_level(0) == para_level {
            compare(&p, &levels, &order)
        } else {
            Some(format!(
                "niveau de paragraphe {}, attendu {para_level}",
                p.paragraph_level(0)
            ))
        };
        if let Some(why) = why {
            failures.push(format!("ligne {} {} ({dir:?}) : {why}", no + 1, f[0]));
        }
    }
    assert!(cases > 90_000, "{cases} cas seulement");
    assert!(
        failures.is_empty(),
        "{} échecs sur {cases} :\n{}",
        failures.len(),
        failures[..failures.len().min(20)].join("\n")
    );
}
