//! Paragraphes : coupure des lignes, élision, alignement, curseur, test
//! de position, dessin (image de référence).
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use silex_geom::{Fixed, Point};
use silex_raster::{Color, Surface};
use silex_testkit::{Pnm, PnmKind, Rng, assert_reference};
use silex_text::{
    Align, DEFAULT_GLYPH_CACHE_BYTES, Font, GlyphCache, GlyphKind, Layout, Paragraph, Style,
    measure,
};

const ATKINSON: &[u8] = include_bytes!(
    "../../../../docs/design/desktop/mockups/fonts/AtkinsonHyperlegibleNext[wght].ttf"
);
const MONO: &[u8] =
    include_bytes!("../../../../docs/design/desktop/mockups/fonts/JetBrainsMono[wght].ttf");

fn fonts() -> [Font<'static>; 2] {
    [Font::parse(ATKINSON).unwrap(), Font::parse(MONO).unwrap()]
}

/// Corps de la charte : 14 / 20.
fn body(max: Option<i32>) -> (Style, Layout) {
    let mut l = Layout::new(20);
    l.max_width = max.map(Fixed::from_int);
    (Style::new(14), l)
}

fn para(text: &str, max: Option<i32>) -> Paragraph {
    let (s, l) = body(max);
    Paragraph::new(&fonts(), text.as_bytes(), &s, &l)
}

fn line_texts<'t>(p: &Paragraph, text: &'t str) -> Vec<&'t str> {
    p.lines().iter().map(|l| &text[l.text.clone()]).collect()
}

#[test]
fn no_width_means_one_line_per_hard_paragraph() {
    let t = "un\ndeux\r\ntrois\rquatre\u{2028}cinq\u{2029}six\u{85}sept\n";
    let p = para(t, None);
    assert_eq!(
        line_texts(&p, t),
        [
            "un\n",
            "deux\r\n",
            "trois\r",
            "quatre\u{2028}",
            "cinq\u{2029}",
            "six\u{85}",
            "sept\n",
            ""
        ]
    );
    assert_eq!(p.height(), Fixed::from_int(20 * 8));
}

#[test]
fn words_wrap_at_spaces_and_hyphens() {
    let t = "Le texte décide de la taille des boîtes-outils";
    let w = measure(&fonts(), "Le texte décide", &Style::new(14));
    let p = para(t, Some(w.ceil()));
    let lines = line_texts(&p, t);
    assert_eq!(lines[0], "Le texte décide ");
    assert!(lines.iter().all(|l| !l.starts_with(' ')));
    assert_eq!(lines.concat(), t);
    // Le trait d'union entre deux lettres permet la coupure.
    let narrow = measure(&fonts(), "boîtes-", &Style::new(14));
    let p = para("boîtes-outils", Some(narrow.ceil()));
    assert_eq!(line_texts(&p, "boîtes-outils"), ["boîtes-", "outils"]);
    // Pas après un trait d'union initial, ni à une espace insécable.
    let t = "-5 km\u{00A0}h";
    let w = measure(&fonts(), "km\u{00A0}h", &Style::new(14));
    assert_eq!(
        line_texts(&para(t, Some(w.ceil())), t),
        ["-5 ", "km\u{00A0}h"]
    );
}

#[test]
fn zero_width_space_allows_a_break_and_lone_hyphens_do_not() {
    let t = "abc\u{200B}def";
    let w = measure(&fonts(), "abc\u{200B}de", &Style::new(14));
    assert_eq!(
        line_texts(&para(t, Some(w.ceil())), t),
        ["abc\u{200B}", "def"]
    );
    // « -b » après une espace : pas de coupure après ce trait d'union.
    let t = "a -bc";
    let w = measure(&fonts(), "-b", &Style::new(14));
    assert_eq!(
        line_texts(&para(t, Some(w.ceil() + 1)), t),
        ["a ", "-b", "c"]
    );
}

#[test]
fn long_words_break_between_clusters_and_lines_fit() {
    let t = "Anticonstitutionnellement e\u{0301}crit";
    let p = para(t, Some(40));
    for l in p.lines() {
        assert!(l.width <= Fixed::from_int(40), "{:?}", l);
    }
    assert_eq!(line_texts(&p, t).concat(), t);
    // La marque reste avec sa base.
    assert!(line_texts(&p, t).iter().all(|l| !l.starts_with('\u{0301}')));
    // Une grappe seule plus large que la ligne y reste entière.
    let p = para("WW", Some(1));
    assert_eq!(line_texts(&p, "WW"), ["W", "W"]);
}

#[test]
fn wrapping_properties_on_random_text() {
    let mut rng = Rng::from_env(0x5EED_0009);
    let words = [
        "Silex",
        "pierre",
        "taillée",
        "é",
        "e\u{0301}",
        "Жук",
        "\u{4E00}",
        "a-b",
        "très-long-mot",
        "1\u{202F}000",
        "fi",
        "\u{200B}",
        "WWWWWWWW",
    ];
    let fonts = fonts();
    for _ in 0..if cfg!(miri) { 4 } else { 200 } {
        let n = rng.below(12) as usize;
        let mut t = String::new();
        for i in 0..n {
            if i > 0 {
                t.push(if rng.below(8) == 0 { '\n' } else { ' ' });
            }
            t.push_str(words[rng.below(words.len() as u64) as usize]);
        }
        let max = rng.range_i32(1, 200);
        let (s, mut l) = body(Some(max));
        l.align = [Align::Start, Align::Center, Align::End][rng.below(3) as usize];
        let p = Paragraph::new(&fonts, t.as_bytes(), &s, &l);
        // Le texte des lignes recompose le texte.
        let joined: String = line_texts(&p, &t).concat();
        assert_eq!(joined, t);
        for line in p.lines() {
            let glyphs = &p.glyphs()[line.glyphs.clone()];
            let clusters: std::collections::BTreeSet<u32> =
                glyphs.iter().map(|g| g.cluster).collect();
            // Une ligne plus large que le maximum n'a qu'une grappe visible.
            if line.width > Fixed::from_int(max) {
                let visible = clusters
                    .iter()
                    .filter(|&&c| !t[c as usize..].starts_with(char::is_whitespace))
                    .count();
                assert_eq!(visible, 1, "{t:?} {max} {line:?}");
            }
            assert!(line.x >= Fixed::ZERO);
            assert!(line.x.saturating_add(line.width) <= Fixed::from_int(max).max(line.width));
        }
        // Curseur : aller-retour par le test de position.
        for line in p.lines() {
            for i in line.text.clone() {
                let c = p.caret(i);
                assert!(c.index <= i);
                let y = line.top.saturating_add(Fixed::from_int(10));
                assert_eq!(p.caret(p.hit(c.x, y)).x, c.x, "{t:?} {i}");
            }
        }
    }
}

#[test]
fn ellipsis_keeps_the_last_line_within_width() {
    let t = "Une notification bien trop longue pour sa place";
    let (s, mut l) = body(Some(120));
    l.max_lines = Some(1);
    let p = Paragraph::new(&fonts(), t.as_bytes(), &s, &l);
    assert!(p.is_ellipsized());
    assert_eq!(p.lines().len(), 1);
    let line = &p.lines()[0];
    assert!(line.width <= Fixed::from_int(120));
    let ell = fonts()[0].glyph_index('\u{2026}').unwrap();
    let last = p.glyphs()[line.glyphs.end - 1];
    assert_eq!(last.kind, GlyphKind::Glyph(ell));
    // Pas d'espace avant « … ».
    let before = p.glyphs()[line.glyphs.end - 2];
    assert_ne!(&t[before.cluster as usize..=before.cluster as usize], " ");
    // Deux lignes.
    l.max_lines = Some(2);
    let p = Paragraph::new(&fonts(), t.as_bytes(), &s, &l);
    assert_eq!(p.lines().len(), 2);
    assert!(p.is_ellipsized());
    // Assez de place : rien n'est élidé.
    l.max_lines = Some(10);
    assert!(!Paragraph::new(&fonts(), t.as_bytes(), &s, &l).is_ellipsized());
}

#[test]
fn alignment_and_vertical_metrics() {
    let (s, mut l) = body(Some(200));
    for (align, want) in [(Align::Start, 0), (Align::End, 2), (Align::Center, 1)] {
        l.align = align;
        let p = Paragraph::new(&fonts(), b"Silex", &s, &l);
        let line = &p.lines()[0];
        let free = Fixed::from_int(200).saturating_sub(line.width);
        let expect = match want {
            0 => Fixed::ZERO,
            2 => free,
            _ => Fixed::from_int(free.raw() / 512),
        };
        assert_eq!(line.x, expect);
        assert_eq!(line.height, Fixed::from_int(20));
        assert_eq!(line.baseline.frac(), 0, "ligne de base au pixel entier");
        assert!(line.baseline > Fixed::from_int(10) && line.baseline < Fixed::from_int(20));
    }
    // L'interligne est un minimum : 14 px sur un interligne de 4.
    let mut l = Layout::new(4);
    l.max_width = None;
    let p = Paragraph::new(&fonts(), b"Silex", &s, &l);
    assert!(p.lines()[0].height >= Fixed::from_int(14));
}

#[test]
fn caret_positions_follow_clusters() {
    let t = "ae\u{0301}b";
    let p = para(t, None);
    let carets: Vec<usize> = (0..=t.len()).map(|i| p.caret(i).index).collect();
    // L'aigu combinant fait grappe avec « e » : pas d'arrêt à l'octet 2.
    assert_eq!(carets, [0, 1, 1, 1, 4, 5]);
    assert_eq!(p.caret(0).x, Fixed::ZERO);
    assert_eq!(p.caret(t.len()).x, p.lines()[0].width);
    assert!(p.caret(1).x < p.caret(4).x);
    // Test de position : avant le milieu d'une grappe, son début.
    let mid = Fixed::from_raw(p.caret(1).x.raw() / 2);
    assert_eq!(p.hit(Fixed::from_raw(mid.raw() - 64), Fixed::ZERO), 0);
    assert_eq!(p.hit(Fixed::from_raw(mid.raw() + 64), Fixed::ZERO), 1);
    assert_eq!(p.hit(Fixed::from_int(-50), Fixed::ZERO), 0);
    assert_eq!(p.hit(Fixed::from_int(500), Fixed::from_int(500)), t.len());
    // Ligne dure : le curseur se pose avant le saut de ligne.
    let p = para("ab\ncd", None);
    assert_eq!(p.caret(2).line, 0);
    assert_eq!(p.caret(3).line, 1);
    assert_eq!(p.hit(Fixed::from_int(500), Fixed::from_int(5)), 2);
}

#[test]
fn hostile_text_is_bounded() {
    let fonts = fonts();
    let (s, mut l) = body(Some(300));
    l.max_lines = Some(3);
    // 64 Kio sur une ligne, contrôles bidi et marques empilées.
    let mut t = String::new();
    while t.len() < if cfg!(miri) { 2048 } else { 64 * 1024 } {
        t.push_str("a\u{0301}\u{0301}\u{0301}\u{202E}x\u{2066}");
    }
    let p = Paragraph::new(&fonts, t.as_bytes(), &s, &l);
    assert_eq!(p.lines().len(), 3);
    let bytes: Vec<u8> = (0..if cfg!(miri) { 256u32 } else { 4096 })
        .map(|i| (i * 37 % 251) as u8)
        .collect();
    let _ = Paragraph::new(&fonts, &bytes, &s, &l);
}

#[test]
fn paragraph_matches_reference() {
    let fonts = fonts();
    let (w, h) = (360u32, 132u32);
    let mut surface = Surface::new(w, h, Color::rgb(31, 35, 41)).unwrap();
    let mut cache = GlyphCache::new(DEFAULT_GLYPH_CACHE_BYTES);
    let text = Color::rgb(231, 238, 245);
    let soft = Color::rgb(150, 160, 170);
    let mut l = Layout::new(20);
    l.max_width = Some(Fixed::from_int(344));
    let body = "Le texte décide de la taille : il passe à la ligne, \
                e\u{0301}crit les marques, cite Жук et Ωμέγα, montre \u{4E00} \
                manquant et 1\u{202F}000 octets.";
    let p = Paragraph::new(&fonts, body.as_bytes(), &Style::new(14), &l);
    let mut cv = surface.canvas();
    p.draw(&fonts, &mut cache, 0, &mut cv, Point::new(8, 6), text, soft);
    l.max_lines = Some(1);
    l.align = Align::End;
    let title = Paragraph::new(
        &fonts,
        "Titre à 600 bientôt, élidé faute de place à droite de la fenêtre".as_bytes(),
        &Style::new(16),
        &Layout {
            line_height: Fixed::from_int(24),
            ..l
        },
    );
    title.draw(
        &fonts,
        &mut cache,
        0,
        &mut cv,
        Point::new(8, 100),
        text,
        soft,
    );
    let mut out = Pnm::new(PnmKind::Gray, w as usize, h as usize);
    for (i, px) in surface.data().iter().enumerate() {
        out.data[i] = (px >> 8) as u8;
    }
    assert_reference("text_paragraph", &out);
}
