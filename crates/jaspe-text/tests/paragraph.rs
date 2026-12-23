//! Paragraphes : coupure des lignes, élision, alignement, curseur, test
//! de position, dessin (image de référence).
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use jaspe_geom::{Fixed, Point};
use jaspe_raster::{Color, Surface};
use jaspe_testkit::{Pnm, PnmKind, Rng, assert_reference, assert_reference_rows};
use jaspe_text::bidi::Direction;
use jaspe_text::{
    Align, Arrow, Caret, DEFAULT_GLYPH_CACHE_BYTES, Font, GlyphCache, GlyphKind, Layout, Paragraph,
    Style, measure,
};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
const MONO: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono[wght].ttf");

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
    // Sous Miri, une colonne étroite : trois lignes pleines et une coupe
    // avec quatre fois moins de texte.
    let (s, mut l) = body(Some(if cfg!(miri) { 80 } else { 300 }));
    l.max_lines = Some(3);
    // 64 Kio sur une ligne, contrôles bidi et marques empilées.
    let mut t = String::new();
    while t.len() < if cfg!(miri) { 256 } else { 64 * 1024 } {
        t.push_str("a\u{0301}\u{0301}\u{0301}\u{202E}x\u{2066}");
    }
    let p = Paragraph::new(&fonts, t.as_bytes(), &s, &l);
    assert_eq!(p.lines().len(), 3);
    let bytes: Vec<u8> = (0..if cfg!(miri) { 128u32 } else { 4096 })
        .map(|i| (i * 37 % 251) as u8)
        .collect();
    let _ = Paragraph::new(&fonts, &bytes, &s, &l);
}

/// Planche `text_paragraph` : le corps (passage à la ligne, marques,
/// cyrillique, grec, glyphe manquant) et le titre (élidé, aligné à la fin).
fn paragraph_scene(body_on: bool, title_on: bool) -> Pnm {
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
    let mut cv = surface.canvas();
    if body_on {
        let p = Paragraph::new(&fonts, body.as_bytes(), &Style::new(14), &l);
        p.draw(&fonts, &mut cache, 0, &mut cv, Point::new(8, 6), text, soft)
            .unwrap();
    }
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
    if title_on {
        title
            .draw(
                &fonts,
                &mut cache,
                0,
                &mut cv,
                Point::new(8, 100),
                text,
                soft,
            )
            .unwrap();
    }
    let mut out = Pnm::new(PnmKind::Gray, w as usize, h as usize);
    for (i, px) in surface.data().iter().enumerate() {
        out.data[i] = (px >> 8) as u8;
    }
    out
}

#[test]
fn paragraph_matches_reference() {
    // Sous Miri, le titre seul (élision, alignement à la fin), comparé
    // dans sa bande ; l'hôte vérifie l'image entière, et que la bande du
    // titre seul donne les mêmes pixels.
    assert_reference_rows("text_paragraph", &paragraph_scene(false, true), 90..132);
    if !cfg!(miri) {
        assert_reference("text_paragraph", &paragraph_scene(true, true));
    }
}

// ------------------------------------------------------- bidirectionnel

fn clusters(p: &Paragraph, line: usize) -> Vec<u32> {
    let l = &p.lines()[line];
    let mut out: Vec<u32> = Vec::new();
    for g in &p.glyphs()[l.glyphs.clone()] {
        if out.last() != Some(&g.cluster) {
            out.push(g.cluster);
        }
    }
    out
}

fn with_dir(text: &str, max: Option<i32>, dir: Direction) -> Paragraph {
    let (s, mut l) = body(max);
    l.direction = dir;
    Paragraph::new(&fonts(), text.as_bytes(), &s, &l)
}

#[test]
fn right_to_left_runs_are_drawn_in_visual_order() {
    // « ab אבג cd » : א en 3, ב en 5, ג en 7 (deux octets chacun).
    let p = para("ab אבג cd", None);
    assert_eq!(clusters(&p, 0), [0, 1, 2, 7, 5, 3, 9, 10, 11]);
    assert_eq!(p.lines()[0].level, 0);
    // Paragraphe automatique : le premier fort est hébreu.
    let p = para("אבג ab", None);
    assert_eq!(p.lines()[0].level, 1);
    assert_eq!(clusters(&p, 0), [7, 8, 6, 4, 2, 0]);
}

#[test]
fn right_to_left_paragraphs_align_their_start_to_the_right() {
    let p = with_dir("אבג", Some(200), Direction::Auto);
    let l = &p.lines()[0];
    assert_eq!(l.x.saturating_add(l.width), Fixed::from_int(200));
    let (s, mut lay) = body(Some(200));
    lay.align = Align::End;
    let end = Paragraph::new(&fonts(), "אבג".as_bytes(), &s, &lay);
    assert_eq!(end.lines()[0].x, Fixed::ZERO);
    // Forcé à gauche-à-droite : début à gauche.
    let p = with_dir("אבג", Some(200), Direction::Ltr);
    assert_eq!(p.lines()[0].x, Fixed::ZERO);
}

#[test]
fn trailing_spaces_of_a_right_to_left_line_do_not_push_it() {
    let p = with_dir("אבג  ", Some(200), Direction::Rtl);
    let l = &p.lines()[0];
    assert_eq!(l.x.saturating_add(l.width), Fixed::from_int(200));
    assert!(l.pen < l.x, "les espaces de fin sont à gauche");
}

#[test]
fn caret_sits_on_the_leading_edge_in_right_to_left_text() {
    let t = "אבג";
    let p = with_dir(t, None, Direction::Rtl);
    let w = p.lines()[0].width;
    let l = &p.lines()[0];
    assert_eq!(p.caret(0).x, l.x.saturating_add(w), "début : bord droit");
    assert_eq!(p.caret(t.len()).x, l.x, "fin : bord gauche");
    assert!(p.caret(2).x < p.caret(0).x);
    assert!(p.caret(4).x < p.caret(2).x);
}

#[test]
fn hit_and_caret_agree_in_mixed_text() {
    for (t, dir) in [
        ("ab אבג cd", Direction::Ltr),
        ("אבג 123 abc", Direction::Auto),
        ("x (אב) y", Direction::Rtl),
        ("שלום world שלום", Direction::Auto),
    ] {
        let p = with_dir(t, Some(120), dir);
        for i in (0..=t.len()).filter(|&i| t.is_char_boundary(i)) {
            let c = p.caret(i);
            let y = p.lines()[c.line].top;
            let j = p.hit(c.x, y);
            assert_eq!(p.caret(j).x, c.x, "{t:?} {i} → {j}");
            assert_eq!(p.caret(j).line, c.line, "{t:?} {i}");
        }
    }
}

#[test]
fn selection_of_mixed_text_gives_visual_spans() {
    let t = "ab אבג cd";
    let p = para(t, None);
    // Logique « b א » (octets 1 à 5) : visuellement « b␠ » puis « א », à
    // l'autre bout de la suite hébraïque.
    let spans = p.selection(1..5);
    assert_eq!(spans.len(), 2, "{spans:?}");
    assert!(spans.iter().all(|s| s.line == 0 && s.x0 < s.x1));
    assert_eq!(spans[0].x0, p.caret(1).x);
    assert_eq!(
        spans[1].x1,
        p.caret(3).x,
        "א finit au bord droit de la suite"
    );
    // Texte d'un seul sens : une seule plage, du curseur au curseur.
    let q = para("abc def", None);
    let s = q.selection(1..5);
    assert_eq!(s.len(), 1);
    assert_eq!((s[0].x0, s[0].x1), (q.caret(1).x, q.caret(5).x));
    // Sur deux lignes : une plage par ligne.
    let r = para("abc def ghi", Some(30));
    assert!(r.lines().len() >= 2);
    let all = r.selection(0..11);
    assert_eq!(all.len(), r.lines().len());
    assert!(r.selection(4..4).is_empty());
}

#[test]
fn brackets_are_mirrored_at_odd_levels() {
    let f = fonts();
    let p = with_dir("א(ב)", None, Direction::Rtl);
    let open = p.glyphs().iter().find(|g| g.cluster == 2).unwrap();
    assert_eq!(open.kind, GlyphKind::Glyph(f[0].glyph_index(')').unwrap()));
    let p = para("a(b)", None);
    let open = p.glyphs().iter().find(|g| g.cluster == 1).unwrap();
    assert_eq!(open.kind, GlyphKind::Glyph(f[0].glyph_index('(').unwrap()));
}

#[test]
fn ellipsis_ends_a_right_to_left_line_on_the_left() {
    let (s, mut l) = body(Some(60));
    l.max_lines = Some(1);
    let t = "אבגדהוזחטיכלמנסעפצקרשת אבגדהוזחטיכלמנסעפצקרשת";
    let p = Paragraph::new(&fonts(), t.as_bytes(), &s, &l);
    assert!(p.is_ellipsized());
    let line = &p.lines()[0];
    let glyphs = &p.glyphs()[line.glyphs.clone()];
    let dots = glyphs.iter().map(|g| g.cluster).max().unwrap();
    assert_eq!(
        glyphs[0].cluster, dots,
        "« … » à gauche, au bout du sens de lecture"
    );
}

// ------------------------------------------- curseur visuel et curseur double

/// Marche du curseur depuis `from` par la même flèche jusqu'à l'arrêt :
/// octets visités.
fn walk(p: &Paragraph, from: Caret, arrow: Arrow) -> Vec<Caret> {
    let mut out = vec![from];
    let mut c = from;
    for _ in 0..1000 {
        let d = p.move_visual(c, arrow);
        if d == c {
            break;
        }
        out.push(d);
        c = d;
    }
    out
}

#[test]
fn arrows_cross_mixed_text_in_screen_order() {
    // « ab אבג cd » : visuellement « ab גבא cd ».
    let t = "ab אבג cd";
    let p = para(t, None);
    let right = walk(&p, p.caret(0), Arrow::Right);
    let idx: Vec<usize> = right.iter().map(|c| c.index).collect();
    // Aux deux frontières de sens, une pression change le côté d'attache
    // (3 puis 9) sans déplacer le trait.
    assert_eq!(idx, [0, 1, 2, 3, 9, 7, 5, 3, 9, 10, 11, 12]);
    assert!(right.windows(2).all(|w| w[0].x <= w[1].x), "{right:?}");
    assert_eq!(right[3].x, right[4].x);
    assert_eq!(right[7].x, right[8].x);
    assert!(right[4].x < right[5].x && right[5].x < right[6].x);
    // Le retour refait le même chemin à l'envers.
    let mut left = walk(&p, *right.last().unwrap(), Arrow::Left);
    left.reverse();
    assert_eq!(left, right);
    // Paragraphe droite-à-gauche : la flèche droite remonte la lecture.
    let q = with_dir("אבג", None, Direction::Rtl);
    let idx: Vec<usize> = walk(&q, q.caret(0), Arrow::Right)
        .iter()
        .map(|c| c.index)
        .collect();
    assert_eq!(idx, [0], "début d'une ligne droite-à-gauche : bord droit");
    let idx: Vec<usize> = walk(&q, q.caret(0), Arrow::Left)
        .iter()
        .map(|c| c.index)
        .collect();
    assert_eq!(idx, [0, 2, 4, 6]);
}

#[test]
fn arrows_go_to_the_neighbouring_line_at_a_line_end() {
    let t = "abc def ghi";
    let p = para(t, Some(30));
    assert!(p.lines().len() >= 2);
    let idx: Vec<usize> = walk(&p, p.caret(0), Arrow::Right)
        .iter()
        .map(|c| c.index)
        .collect();
    // Chaque octet de début de grappe, puis la fin, une seule fois.
    let expect: Vec<usize> = (0..=t.len()).collect();
    assert_eq!(idx, expect);
    // En droite-à-gauche, la flèche gauche avance d'une ligne à l'autre.
    let h = "אבג דהו זחט";
    let q = with_dir(h, Some(30), Direction::Rtl);
    assert!(q.lines().len() >= 2);
    let last = walk(&q, q.caret(0), Arrow::Left);
    assert_eq!(last.last().unwrap().index, h.len());
    assert!(last.iter().any(|c| c.line > 0));
}

#[test]
fn double_caret_marks_both_sides_of_a_direction_boundary() {
    let t = "ab אבג cd";
    let p = para(t, None);
    // Octet 3 (avant א) : trait principal au bord d'attaque de א (bord
    // droit de la suite), second trait après l'espace logique précédente.
    let (main, second) = p.carets(3);
    assert_eq!(main, p.caret(3));
    let second = second.expect("frontière de sens : deux traits");
    assert_eq!(second.index, 3);
    assert!(second.x < main.x);
    // Octet 9 (après ג) : mêmes deux abscisses.
    let (m9, s9) = p.carets(9);
    assert_eq!(m9.x, main.x);
    assert_eq!(s9.map(|c| c.x), Some(second.x));
    // Hors frontière : un seul trait.
    assert_eq!(p.carets(1).1, None);
    assert_eq!(p.carets(5).1, None);
    assert_eq!(p.carets(t.len()).1, None);
    assert_eq!(p.carets(0).1, None);
    // Fin d'un paragraphe gauche-à-droite qui finit en hébreu : le bout de
    // la ligne et le bord gauche de la suite.
    let u = "ab אב";
    let r = para(u, None);
    let (m, s) = r.carets(u.len());
    let s = s.expect("fin après une suite droite-à-gauche");
    assert_eq!(m.x, r.lines()[0].x.saturating_add(r.lines()[0].width));
    // Bord gauche de la suite hébraïque : là où finit l'espace.
    assert_eq!(Some(s.x), r.carets(3).1.map(|c| c.x));
}

/// Texte mêlé tiré au hasard : latin, hébreu, chiffres, blancs, crochets.
fn mixed_text(rng: &mut Rng, hard_breaks: bool) -> String {
    const PIECES: &[&str] = &[
        "a",
        "b",
        "mot",
        "א",
        "ב",
        "שלום",
        "1",
        "23",
        " ",
        " ",
        "(",
        ")",
        ".",
        "-",
        "e\u{0301}",
        "\u{200F}",
        "\u{200E}",
    ];
    let n = rng.below(24) as usize;
    let mut s = String::new();
    for _ in 0..n {
        if hard_breaks && rng.below(10) == 0 {
            s.push('\n');
        }
        s.push_str(PIECES[rng.below(PIECES.len() as u64) as usize]);
    }
    s
}

/// Toutes les positions atteintes depuis le début par les deux flèches.
fn reachable(p: &Paragraph) -> Vec<Caret> {
    let mut seen = vec![p.caret(0)];
    let mut k = 0;
    while k < seen.len() && seen.len() < 10_000 {
        let c = seen[k];
        for a in [Arrow::Left, Arrow::Right] {
            let d = p.move_visual(c, a);
            if !seen.contains(&d) {
                seen.push(d);
            }
        }
        k += 1;
    }
    seen
}

#[test]
fn visual_motion_properties_on_random_mixed_text() {
    let mut rng = Rng::from_env(0x0B1D_CA2E);
    let cases = if cfg!(miri) { 2 } else { 300 };
    for _ in 0..cases {
        // Un même sens pour tous les paragraphes durs : l'aller-retour vaut
        // aussi d'une ligne à l'autre.
        let dir = [Direction::Ltr, Direction::Rtl][rng.below(2) as usize];
        let auto = rng.coin();
        let t = mixed_text(&mut rng, !auto);
        let width = [None, Some(40), Some(90)][rng.below(3) as usize];
        let p = with_dir(&t, width, if auto { Direction::Auto } else { dir });
        let all = reachable(&p);
        // Chaque position logique est atteignable, par ses deux traits.
        for i in (0..=t.len()).filter(|&i| t.is_char_boundary(i)) {
            let (main, second) = p.carets(i);
            assert!(all.contains(&main), "{t:?} {i} : {main:?} hors d'atteinte");
            if let Some(s) = second {
                assert!(all.contains(&s), "{t:?} {i} : second trait {s:?}");
                assert_ne!(s.x, main.x);
            }
        }
        // Les flèches ne mènent qu'à des positions de curseur.
        for c in &all {
            let (main, second) = p.carets(c.index);
            assert!(*c == main || Some(*c) == second, "{t:?} : {c:?}");
        }
        // Aller puis retour revient au point de départ (sens unique).
        if !auto || p.lines().iter().all(|l| l.level == p.lines()[0].level) {
            for c in &all {
                for (a, b) in [(Arrow::Right, Arrow::Left), (Arrow::Left, Arrow::Right)] {
                    let d = p.move_visual(*c, a);
                    if d != *c {
                        assert_eq!(p.move_visual(d, b), *c, "{t:?} {c:?} {a:?}");
                    }
                }
            }
        }
        // Sur une ligne, la flèche droite ne recule jamais.
        for c in &all {
            let d = p.move_visual(*c, Arrow::Right);
            if d.line == c.line {
                assert!(d.x >= c.x, "{t:?} {c:?} → {d:?}");
            }
        }
    }
}

/// Planche : une rangée par pression de la flèche droite, trait courant
/// plein (2 px), second trait de l'octet en demi-hauteur (1 px).
#[test]
#[cfg_attr(
    miri,
    ignore = "planche de 30 rangées : le dessin est déjà vu par paragraph_matches_reference"
)]
fn visual_caret_walk_matches_reference() {
    let fonts = fonts();
    let mut cache = GlyphCache::new(DEFAULT_GLYPH_CACHE_BYTES);
    let text = Color::rgb(231, 238, 245);
    let soft = Color::rgb(150, 160, 170);
    let accent = Color::rgb(255, 196, 64);
    let cases = [
        ("ab אבג cd", Direction::Auto),
        ("שלום 12 world", Direction::Auto),
    ];
    let mut rows: Vec<(Paragraph, Caret)> = Vec::new();
    for (t, dir) in cases {
        let p = with_dir(t, None, dir);
        let start = if p.lines()[0].level % 2 == 1 {
            *walk(&p, p.caret(0), Arrow::Left).last().unwrap()
        } else {
            p.caret(0)
        };
        for c in walk(&p, start, Arrow::Right) {
            rows.push((p.clone(), c));
        }
    }
    let (w, row) = (200u32, 22i32);
    let h = row as u32 * rows.len() as u32 + 8;
    let mut surface = Surface::new(w, h, Color::rgb(31, 35, 41)).unwrap();
    let mut cv = surface.canvas();
    for (k, (p, c)) in rows.iter().enumerate() {
        let top = 4 + row * k as i32;
        p.draw(
            &fonts,
            &mut cache,
            0,
            &mut cv,
            Point::new(8, top),
            text,
            soft,
        )
        .unwrap();
        let x = 8 + ((c.x.raw() + 128) >> 8);
        cv.fill_rect(
            jaspe_geom::Rect::from_ltrb(x - 1, top, x + 1, top + 20),
            accent,
        );
        let (main, second) = p.carets(c.index);
        let other = if main.x == c.x { second } else { Some(main) };
        if let Some(o) = other {
            let x = 8 + ((o.x.raw() + 128) >> 8);
            cv.fill_rect(
                jaspe_geom::Rect::from_ltrb(x, top + 10, x + 1, top + 20),
                accent,
            );
        }
    }
    let mut out = Pnm::new(PnmKind::Rgb, w as usize, h as usize);
    for (i, px) in surface.data().iter().enumerate() {
        out.data[3 * i..3 * i + 3].copy_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
    }
    jaspe_testkit::assert_digest("text_caret_walk", &out);
}

#[test]
fn paragraph_separators_follow_bidi_class_b() {
    // U+001C à U+001E coupent le paragraphe (classe B) : le second est
    // droite-à-gauche à lui seul.
    for sep in ['\u{1C}', '\u{1D}', '\u{1E}'] {
        let t = format!("ab{sep}אב");
        let p = para(&t, None);
        assert_eq!(p.lines().len(), 2, "{sep:?}");
        assert_eq!((p.lines()[0].level, p.lines()[1].level), (0, 1));
    }
    // U+2028 (classe WS) coupe la ligne sans ouvrir de paragraphe : la
    // seconde ligne garde le sens du premier fort.
    let t = "ab\u{2028}אב";
    let p = para(t, None);
    assert_eq!(p.lines().len(), 2);
    assert_eq!((p.lines()[0].level, p.lines()[1].level), (0, 0));
    assert_eq!(p.lines()[0].end_stop, Some(2));
    assert_eq!(p.lines()[1].text, 5..t.len());
    assert_eq!(p.caret(2).line, 0);
    assert_eq!(p.caret(5).line, 1);
    // Le séparateur ne se dessine pas.
    assert!(p.glyphs().iter().all(|g| g.cluster != 2));
}

// ------------------------- M3 : pile de polices et clés du cache au dessin

/// Pixels d'un paragraphe dessiné sur 160 × 40.
fn drawn(
    p: &Paragraph,
    fonts: &[Font<'_>],
    cache: &mut GlyphCache,
    id: u32,
) -> Result<Vec<u32>, jaspe_text::FontsMismatch> {
    let mut s = Surface::new(160, 40, Color::rgb(0, 0, 0)).unwrap();
    let white = Color::rgb(255, 255, 255);
    p.draw(
        fonts,
        cache,
        id,
        &mut s.canvas(),
        Point::new(4, 4),
        white,
        white,
    )?;
    Ok((0..40)
        .flat_map(|y| (0..160).map(move |x| (x, y)))
        .map(|(x, y)| s.pixel(x, y).unwrap())
        .collect())
}

#[test]
fn drawing_needs_the_shaping_font_stack() {
    let atk = [Font::parse(ATKINSON).unwrap()];
    let mono = [Font::parse(MONO).unwrap()];
    let bold = [atk[0].with_weight(700)];
    let p = Paragraph::new(&atk, b"Mesure", &Style::new(16), &Layout::new(20));
    let mut cache = GlyphCache::new(DEFAULT_GLYPH_CACHE_BYTES);
    assert!(drawn(&p, &atk, &mut cache, 0).is_ok());
    assert_eq!(
        drawn(&p, &mono, &mut cache, 0),
        Err(jaspe_text::FontsMismatch)
    );
    assert_eq!(
        drawn(&p, &bold, &mut cache, 0),
        Err(jaspe_text::FontsMismatch)
    );
    let two = [atk[0].clone(), mono[0].clone()];
    assert_eq!(
        drawn(&p, &two, &mut cache, 0),
        Err(jaspe_text::FontsMismatch)
    );
    // Une copie des mêmes données est la même police.
    let copy = ATKINSON.to_vec();
    let again = [Font::parse(&copy).unwrap()];
    assert!(drawn(&p, &again, &mut cache, 0).is_ok());
}

#[test]
fn large_cache_ids_do_not_share_entries() {
    // Constat M3 : `cache_id × 16 + rang` saturait dès 2²⁸ ; deux piles
    // différentes partageaient alors leurs glyphes.
    let atk = [Font::parse(ATKINSON).unwrap()];
    let mono = [Font::parse(MONO).unwrap()];
    let style = Style::new(16);
    let a = Paragraph::new(&atk, b"Mesure", &style, &Layout::new(20));
    // Texte de la police à chasse fixe dont les glyphes ont les mêmes
    // numéros que ceux de « Mesure » dans Atkinson : seule la clé du cache
    // les distingue.
    let twins: String = "Mesure"
        .chars()
        .filter_map(|c| {
            let g = atk[0].glyph_index(c)?;
            // Sous Miri, la recherche s'arrête au latin étendu : quatre
            // jumeaux sur six y sont (G, Ș, ā, Ș), assez pour le constat.
            (0x20..if cfg!(miri) { 0x250 } else { 0x3000 })
                .filter_map(char::from_u32)
                .find(|&d| mono[0].glyph_index(d) == Some(g))
        })
        .collect();
    assert!(twins.chars().count() >= 3, "{twins:?}");
    let m = Paragraph::new(&mono, twins.as_bytes(), &style, &Layout::new(20));
    let alone = |p: &Paragraph, f: &[Font<'_>]| {
        drawn(p, f, &mut GlyphCache::new(DEFAULT_GLYPH_CACHE_BYTES), 0).unwrap()
    };
    // Chaque image seule une fois ; puis les deux piles dans un même
    // cache, à des clés voisines du bout (2³² et 2²⁸, le seuil du constat).
    let (lone_a, lone_m) = (alone(&a, &atk), alone(&m, &mono));
    let mut shared = GlyphCache::new(DEFAULT_GLYPH_CACHE_BYTES);
    // Sous Miri, la paire au seuil de 2²⁸ suffit (la même saturation).
    let keys: &[(u32, u32)] = if cfg!(miri) {
        &[(1 << 28, (1 << 28) + 1)]
    } else {
        &[(u32::MAX - 1, u32::MAX), (1 << 28, (1 << 28) + 1)]
    };
    for &(ka, km) in keys {
        assert_eq!(drawn(&a, &atk, &mut shared, ka).unwrap(), lone_a);
        assert_eq!(drawn(&m, &mono, &mut shared, km).unwrap(), lone_m);
    }
}

/// Remettre en page un paragraphe déjà mis en forme (`rewrap`) donne
/// exactement le paragraphe neuf de la nouvelle mise en page, sans refaire
/// la mise en forme ; un paragraphe qui ne s'y prête pas (droite-à-gauche,
/// séparateur de ligne, élision, autre pile ou autre taille) est refusé.
#[test]
fn rewrapping_equals_a_fresh_layout() {
    use jaspe_text::Work;
    let mut rng = Rng::from_env(0x5EED_0031);
    let words = [
        "Silex",
        "pierre",
        "taillée",
        "e\u{0301}",
        "Жук",
        "\u{4E00}",
        "a-b",
        "fi",
        "\u{200B}",
        "WWWWWWWW",
        "  ",
        "\t",
        "\u{00A0}",
        "שלום",
        "\u{2028}",
        "x\u{FFFD}",
    ];
    let fonts = fonts();
    let (mut taken, mut refused) = (0, 0);
    for _ in 0..if cfg!(miri) { 6 } else { 400 } {
        let n = rng.below(10) as usize;
        let mut t = String::new();
        for i in 0..n {
            if i > 0 {
                t.push(if rng.below(6) == 0 { '\n' } else { ' ' });
            }
            // Un mot sur quatre peut venir de toute la liste, les autres
            // sont latins et cyrilliques (gauche-à-droite).
            let k = if rng.below(4) == 0 { words.len() } else { 6 };
            t.push_str(words[rng.below(k as u64) as usize]);
        }
        let layout = |rng: &mut Rng| {
            let mut l = Layout::new(rng.range_i32(0, 30));
            l.max_width = (rng.below(4) != 0).then(|| Fixed::from_raw(rng.range_i32(0, 300 * 256)));
            l.max_lines = (rng.below(3) == 0).then(|| rng.below(4) as usize);
            l.align = [Align::Start, Align::Center, Align::End][rng.below(3) as usize];
            l.direction = [Direction::Auto, Direction::Ltr, Direction::Rtl][rng.below(3) as usize];
            l
        };
        let s = Style::new(rng.range_i32(8, 30));
        let (from, to) = (layout(&mut rng), layout(&mut rng));
        let src = Paragraph::new(&fonts, t.as_bytes(), &s, &from);
        let fresh = Paragraph::new(&fonts, t.as_bytes(), &s, &to);
        let mut work = Work::for_text(t.len());
        match src.rewrap(&fonts, t.as_bytes(), &to, &mut work) {
            Some(Ok(r)) => {
                assert_eq!(
                    format!("{r:?}"),
                    format!("{fresh:?}"),
                    "{t:?} {from:?} {to:?}"
                );
                taken += 1;
            }
            Some(Err(e)) => panic!("budget épuisé : {e}"),
            None => {
                // Refus seulement pour un paragraphe qui ne s'y prête pas.
                let plain = !t.contains(['ש', 'ל', 'ו', 'ם', '\u{2028}'])
                    && from.direction != Direction::Rtl
                    && to.direction != Direction::Rtl
                    && !src.is_ellipsized();
                assert!(!plain, "refusé à tort : {t:?} {from:?}");
                refused += 1;
            }
        }
    }
    // Un tiers environ des tirages s'y prête (sens, élision, mots).
    assert!(cfg!(miri) || taken * 4 > refused, "{taken} {refused}");
    // Autre pile de polices, ou budget trop court.
    let t = "Un libellé assez long pour passer à la ligne";
    let (s, l) = body(None);
    let src = Paragraph::new(&fonts, t.as_bytes(), &s, &l);
    let (_, narrow) = body(Some(80));
    let other = [Font::parse(MONO).unwrap()];
    assert!(
        src.rewrap(&other, t.as_bytes(), &narrow, &mut Work::for_text(t.len()))
            .is_none()
    );
    assert!(matches!(
        src.rewrap(&fonts, t.as_bytes(), &narrow, &mut Work::new(3)),
        Some(Err(_))
    ));
}

/// Un cache de mise en forme gardé d'un paragraphe à l'autre
/// (`Paragraph::with_cache`) ne change aucun paragraphe : mêmes résultats
/// qu'une mise en forme neuve, piles de polices alternées (le cache se vide
/// quand la pile change), avec moins de travail compté.
#[test]
fn a_kept_shaping_cache_changes_nothing() {
    use jaspe_text::{ShapeCache, Work};
    let mut rng = Rng::from_env(0x5EED_0032);
    let words = [
        "Silex",
        "pierre",
        "taillée",
        "e\u{0301}",
        "Жук",
        "\u{4E00}",
        "fi",
        "WAVE",
        "שלום",
        "\u{0627}\u{0644}\u{0639}\u{0631}\u{0628}\u{064A}\u{0629}",
        "1\u{202F}000",
        "x\u{FFFD}",
    ];
    let a = Font::parse(ATKINSON).unwrap();
    let m = Font::parse(MONO).unwrap();
    let stacks = [
        vec![a.with_weight(400), m.clone()],
        vec![a.with_weight(600), m.with_weight(700)],
    ];
    let mut cache = ShapeCache::new();
    let (mut kept, mut fresh) = (0u64, 0u64);
    for _ in 0..if cfg!(miri) { 4 } else { 150 } {
        let n = rng.below(8) as usize;
        let mut t = String::new();
        for i in 0..n {
            if i > 0 {
                t.push(' ');
            }
            t.push_str(words[rng.below(words.len() as u64) as usize]);
        }
        let fonts = &stacks[rng.below(2) as usize];
        let mut l = Layout::new(20);
        l.max_width = (rng.below(2) == 0).then(|| Fixed::from_int(rng.range_i32(10, 200)));
        let s = Style::new(rng.range_i32(8, 30));
        let mut w1 = Work::for_text(t.len());
        let p1 = Paragraph::with_cache(fonts, t.as_bytes(), &s, &l, &mut w1, &mut cache).unwrap();
        let mut w2 = Work::for_text(t.len());
        let p2 = Paragraph::with_work(fonts, t.as_bytes(), &s, &l, &mut w2).unwrap();
        assert_eq!(format!("{p1:?}"), format!("{p2:?}"), "{t:?}");
        kept += w1.spent();
        fresh += w2.spent();
    }
    assert!(cfg!(miri) || kept < fresh, "{kept} {fresh}");
    // Refait seulement quand la pile change.
    let before = cache.resets();
    let t = b"Silex";
    let l = Layout::new(20);
    let s = Style::new(14);
    for _ in 0..3 {
        Paragraph::with_cache(&stacks[0], t, &s, &l, &mut Work::new(1 << 20), &mut cache).unwrap();
    }
    let after = cache.resets();
    assert!(after - before <= 1);
    Paragraph::with_cache(&stacks[1], t, &s, &l, &mut Work::new(1 << 20), &mut cache).unwrap();
    Paragraph::with_cache(&stacks[1], t, &s, &l, &mut Work::new(1 << 20), &mut cache).unwrap();
    assert_eq!(cache.resets(), after + 1);
}

// ---------------------------------------------------------------- échelle

/// Englobant (x0, y0, x1, y1) des pixels qui ne valent pas `back`.
fn painted_box(s: &Surface, back: Color) -> Option<(i32, i32, i32, i32)> {
    let mut b: Option<(i32, i32, i32, i32)> = None;
    for y in 0..s.height() as i32 {
        for x in 0..s.width() as i32 {
            if s.pixel(x, y) != Some(back.argb()) {
                let (x0, y0, x1, y1) = b.unwrap_or((x, y, x + 1, y + 1));
                b = Some((x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)));
            }
        }
    }
    b
}

/// Dessine `text` au corps `14 × body`, coin en `at` (unités de
/// l'interface), sur une surface de `160 × body` par `40 × body` unités à
/// l'échelle `scale`.
fn drawn_at_scale(text: &str, body: i32, at: Point, scale: u8) -> Surface {
    let fonts = fonts();
    let back = Color::rgb(0, 0, 0);
    let scale = jaspe_geom::Scale::new(scale).unwrap();
    let side = |v: i32| (v * body) as u32;
    let mut s = Surface::scaled(jaspe_geom::Size::new(side(160), side(40)), scale, back).unwrap();
    let p = Paragraph::new(
        &fonts,
        text.as_bytes(),
        &Style::new(14 * body),
        &Layout::new(20 * body),
    );
    let mut cache = GlyphCache::new(DEFAULT_GLYPH_CACHE_BYTES);
    p.draw(
        &fonts,
        &mut cache,
        0,
        &mut s.canvas(),
        at,
        Color::rgb(255, 255, 255),
        Color::rgb(128, 128, 128),
    )
    .unwrap();
    s
}

/// À l'échelle `k`, un texte est rendu au corps multiplié — net, pas
/// agrandi — et posé à `k` fois sa place : la même encre, à deux pixels
/// près (arrondis de la ligne de base et des chasses), que le texte
/// composé d'emblée au corps `k` fois plus grand.
#[test]
fn a_scaled_canvas_draws_text_at_the_multiplied_body() {
    let back = Color::rgb(0, 0, 0);
    // Sous Miri, une échelle et une lettre : l'interprète est lent.
    let (scales, texts): (&[u8], &[&str]) = if cfg!(miri) {
        (&[2], &["H"])
    } else {
        (&[2, 3], &["H", "Silex, bureau"])
    };
    for &k in scales {
        let n = i32::from(k);
        for &text in texts {
            let scaled = drawn_at_scale(text, 1, Point::new(3, 5), k);
            let native = {
                let big = drawn_at_scale(text, n, Point::new(3 * n, 5 * n), 1);
                painted_box(&big, back).expect("texte dessiné")
            };
            let got = painted_box(&scaled, back).expect("texte dessiné à l'échelle");
            let near = |a: i32, b: i32| (a - b).abs() <= 2;
            assert!(
                near(got.0, native.0)
                    && near(got.1, native.1)
                    && near(got.2, native.2)
                    && near(got.3, native.3),
                "échelle {k}, « {text} » : {got:?} contre {native:?}"
            );
            // Net : des pixels de bord anticrénelés sur des colonnes
            // voisines, ce qu'un agrandissement au plus proche voisin
            // (colonnes égales deux à deux) ne donne pas.
            let column = |x: i32| -> Vec<u32> {
                (got.1..got.3)
                    .map(|y| scaled.pixel(x, y).unwrap())
                    .collect()
            };
            assert!(
                (got.0..got.2 - 1)
                    .step_by(usize::from(k))
                    .any(|x| column(x) != column(x + 1)),
                "échelle {k}, « {text} » : simple agrandissement"
            );
        }
    }
}

/// Le cadre d'un glyphe manquant est une forme : le canevas le multiplie,
/// trait compris.
fn enlarged_missing_box(k: u8) {
    let back = Color::rgb(0, 0, 0);
    let text = "\u{10FFFD}";
    let plain = drawn_at_scale(text, 1, Point::new(3, 5), 1);
    assert!(painted_box(&plain, back).is_some(), "cadre dessiné");
    let n = i32::from(k);
    let scaled = drawn_at_scale(text, 1, Point::new(3, 5), k);
    for y in 0..scaled.height() as i32 {
        for x in 0..scaled.width() as i32 {
            assert_eq!(scaled.pixel(x, y), plain.pixel(x / n, y / n), "({x}, {y})");
        }
    }
}

#[test]
fn a_scaled_canvas_enlarges_the_missing_glyph_box() {
    enlarged_missing_box(2);
}

#[test]
fn a_canvas_scaled_three_times_enlarges_the_missing_glyph_box() {
    enlarged_missing_box(3);
}

/// Le décalage vertical d'une marque est multiplié comme le reste : sous
/// deux accents empilés, le circonflexe de « x̂́ » descend de 2,4 px au
/// corps 14, donc de 7,2 px à l'échelle 3 — à sa place du texte composé au
/// corps triple, à l'arrondi près.
#[test]
#[cfg_attr(
    miri,
    ignore = "deux lignes rastérisées au corps 42 ; sur l'hôte ; sous Miri, a_scaled_canvas_draws_text_at_the_multiplied_body parcourt le même dessin"
)]
fn a_scaled_canvas_multiplies_the_offsets_of_marks() {
    let text = "x\u{302}\u{301}";
    let scaled = drawn_at_scale(text, 1, Point::new(3, 5), 3);
    let native = drawn_at_scale(text, 3, Point::new(9, 15), 1);
    // Encre par rangée, depuis la première rangée encrée : le profil ne
    // dépend pas de l'arrondi de la ligne de base.
    let profile = |s: &Surface| -> Vec<i64> {
        let width = s.width() as usize;
        s.data()
            .chunks(width)
            .map(|row| row.iter().filter(|p| **p != 0xFF00_0000).count() as i64)
            .skip_while(|n| *n == 0)
            .take(60)
            .collect()
    };
    let (a, b) = (profile(&scaled), profile(&native));
    assert_eq!(a.len(), 60);
    let apart: i64 = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum();
    let ink: i64 = b.iter().sum();
    assert!(
        apart * 8 < ink,
        "profils écartés de {apart} pour {ink} d'encre"
    );
}
