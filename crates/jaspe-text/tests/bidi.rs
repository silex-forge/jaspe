//! Algorithme bidirectionnel (UAX #9) : cas nommés, bornes, entrées
//! hostiles. La conformité complète est dans `bidi_conformance.rs`.

#![allow(clippy::cast_possible_truncation)]

use jaspe_testkit::Rng;
use jaspe_text::bidi::{BidiClass, BidiParagraph, Direction, MAX_DEPTH, bidi_class, mirror};

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

fn levels(s: &str, dir: Direction) -> Vec<u8> {
    let c = chars(s);
    BidiParagraph::new(&c, dir).line_levels(0..c.len())
}

fn visual(s: &str, dir: Direction) -> String {
    let c = chars(s);
    let p = BidiParagraph::new(&c, dir);
    p.visual_order(0..c.len())
        .into_iter()
        .map(|i| c[i])
        .collect()
}

const ITER: usize = if cfg!(miri) { 20 } else { 3_000 };

#[test]
fn classes_come_from_the_ucd() {
    assert_eq!(bidi_class('a'), BidiClass::L);
    assert_eq!(bidi_class('א'), BidiClass::R);
    assert_eq!(bidi_class('ب'), BidiClass::AL);
    assert_eq!(bidi_class('1'), BidiClass::EN);
    assert_eq!(bidi_class('\u{0661}'), BidiClass::AN);
    assert_eq!(bidi_class(' '), BidiClass::WS);
    assert_eq!(bidi_class('\n'), BidiClass::B);
    assert_eq!(bidi_class('\t'), BidiClass::S);
    assert_eq!(bidi_class('\u{2067}'), BidiClass::RLI);
    assert_eq!(bidi_class('\u{200B}'), BidiClass::BN);
    assert_eq!(bidi_class('$'), BidiClass::ET);
    // Non attribué dans un bloc hébreu : R par défaut (@missing).
    assert_eq!(bidi_class('\u{05FF}'), BidiClass::R);
    assert_eq!(bidi_class('\u{08FF}'), BidiClass::NSM);
}

#[test]
fn mirrors_and_names() {
    assert_eq!(mirror('('), Some(')'));
    assert_eq!(mirror(')'), Some('('));
    assert_eq!(mirror('«'), Some('»'));
    assert_eq!(mirror('a'), None);
    for c in BidiClass::ALL {
        assert!(!c.name().is_empty());
    }
}

#[test]
fn plain_and_hebrew_text() {
    assert_eq!(levels("abc", Direction::Auto), [0, 0, 0]);
    assert_eq!(levels("abc", Direction::Rtl), [2, 2, 2]);
    assert_eq!(levels("אבג", Direction::Auto), [1, 1, 1]);
    assert_eq!(visual("ab אבג cd", Direction::Ltr), "ab גבא cd");
    assert_eq!(visual("אבג 123", Direction::Auto), "123 גבא");
    // Le paragraphe automatique suit le premier fort.
    let p = BidiParagraph::new(&chars("1 אב"), Direction::Auto);
    assert_eq!(p.paragraph_level(0), 1);
}

#[test]
fn brackets_are_resolved_and_mirrored_by_level() {
    // N0 : les crochets autour de texte hébreu dans un paragraphe hébreu.
    // Ordre visuel en points de code : le miroir (L4) se fait au rendu.
    assert_eq!(visual("אב (גד) הו", Direction::Rtl), "וה )דג( בא");
    let c = chars("אב(c)");
    let p = BidiParagraph::new(&c, Direction::Rtl);
    let l = p.line_levels(0..c.len());
    assert_eq!(l[2] % 2, 1, "crochet ouvrant en contexte droite-à-gauche");
}

#[test]
fn isolates_do_not_leak_into_the_host_sentence() {
    // Texte cité en isolat (charte 11.4) : le titre hébreu ne retourne pas
    // la phrase française autour.
    let s = "Le fichier \u{2068}אבג.txt\u{2069} est ouvert";
    let v = visual(s, Direction::Ltr);
    assert!(v.starts_with("Le fichier "), "{v}");
    assert!(v.ends_with(" est ouvert"), "{v}");
}

#[test]
fn trailing_whitespace_takes_the_paragraph_level() {
    let l = levels("אב  ", Direction::Ltr);
    assert_eq!(l, [1, 1, 0, 0]);
}

#[test]
fn several_paragraphs_each_find_their_level() {
    let c = chars("abc\nאבג");
    let p = BidiParagraph::new(&c, Direction::Auto);
    assert_eq!(p.paragraph_level(0), 0);
    assert_eq!(p.paragraph_level(4), 1);
    assert_eq!(p.line_levels(4..7), [1, 1, 1]);
}

#[test]
fn depth_is_bounded_to_125() {
    // 200 plongements imbriqués : au-delà de 125, ignorés.
    let mut s: Vec<char> = core::iter::repeat_n('\u{202B}', 200).collect();
    s.push('a');
    let p = BidiParagraph::new(&s, Direction::Ltr);
    let l = p.line_levels(0..s.len());
    assert!(l.iter().all(|&v| v <= MAX_DEPTH + 1), "{:?}", l.last());
    assert_eq!(
        *l.last().unwrap(),
        MAX_DEPTH + 1,
        "a pair au niveau 124 → 125, puis L monte à 126"
    );
    let mut iso: Vec<char> = core::iter::repeat_n('\u{2067}', 300).collect();
    iso.extend(['b'; 3]);
    iso.extend(core::iter::repeat_n('\u{2069}', 300));
    let p = BidiParagraph::new(&iso, Direction::Auto);
    assert!(
        p.line_levels(0..iso.len())
            .iter()
            .all(|&v| v <= MAX_DEPTH + 1)
    );
}

#[test]
fn visual_order_is_a_permutation_and_levels_are_bounded() {
    let mut rng = Rng::from_env(0xb1d1);
    for _ in 0..ITER {
        let n = rng.below(40) as usize;
        let classes: Vec<BidiClass> = (0..n)
            .map(|_| BidiClass::ALL[rng.below(23) as usize])
            .collect();
        let dir = [Direction::Auto, Direction::Ltr, Direction::Rtl][rng.below(3) as usize];
        let p = BidiParagraph::from_classes(&classes, dir);
        let l = p.line_levels(0..n);
        assert_eq!(l.len(), n);
        assert!(l.iter().all(|&v| v <= MAX_DEPTH + 1));
        let mut o = p.visual_order(0..n);
        o.sort_unstable();
        assert_eq!(o, (0..n).collect::<Vec<_>>(), "{classes:?}");
        // Sous-lignes : ordre local, permutation de la plage.
        if n > 2 {
            let a = rng.below(n as u64) as usize;
            let mut o = p.visual_order(a..n);
            o.sort_unstable();
            assert_eq!(o, (a..n).collect::<Vec<_>>());
        }
    }
}

#[test]
fn hostile_code_points_never_panic() {
    let mut rng = Rng::from_env(0xb1d2);
    for _ in 0..ITER {
        let n = rng.below(64) as usize;
        let s: Vec<char> = (0..n)
            .map(|_| {
                let pool = [
                    '(', ')', '[', ']', '\u{2329}', '\u{3009}', 'a', 'א', 'ب', '1', '\u{0661}',
                    ' ', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}', '\u{202A}', '\u{202E}',
                    '\u{202C}', '\u{0300}', '\n', '\t', '\u{200B}', '-', '%',
                ];
                if rng.coin() {
                    pool[rng.below(pool.len() as u64) as usize]
                } else {
                    char::from_u32(rng.below(0x11_0000) as u32).unwrap_or('?')
                }
            })
            .collect();
        let p = BidiParagraph::new(&s, Direction::Auto);
        let mut o = p.visual_order(0..n);
        o.sort_unstable();
        assert_eq!(o, (0..n).collect::<Vec<_>>());
    }
}
