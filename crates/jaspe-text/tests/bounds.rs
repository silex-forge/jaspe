//! Bornes de travail : les cas de la relecture n° 1 (entrées hostiles qui
//! étaient quadratiques), mesurés par le compteur de pas de [`Work`] et
//! non par l'horloge. Chaque cas est pris à deux tailles au moins : quatre
//! fois plus d'entrée doit coûter au plus 4,5 fois plus de pas (un coût
//! quadratique en coûterait seize).
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

mod common;

use common::{FontBuilder, Glyph, otl};
use jaspe_geom::Fixed;
use jaspe_text::{Font, Layout, Paragraph, Style, Work, shape_with};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
const MONO: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono[wght].ttf");

/// Petit facteur sous Miri, où chaque pas coûte cher.
fn n(v: usize) -> usize {
    if cfg!(miri) { (v / 64).max(8) } else { v }
}

fn shape_spent(fonts: &[Font<'_>], text: &str) -> u64 {
    let mut w = Work::for_text(text.len());
    let r = shape_with(fonts, text.as_bytes(), &Style::new(16), &mut w);
    assert!(r.is_ok(), "budget par défaut épuisé : {} pas", w.spent());
    w.spent()
}

fn para_spent(fonts: &[Font<'_>], text: &str, layout: &Layout) -> u64 {
    let mut w = Work::for_text(text.len());
    let r = Paragraph::with_work(fonts, text.as_bytes(), &Style::new(16), layout, &mut w);
    assert!(r.is_ok(), "budget par défaut épuisé : {} pas", w.spent());
    w.spent()
}

/// `cost(k)` pour k = 1 puis 4 : croissance au plus linéaire, et au plus
/// `per_byte` pas par octet d'entrée.
fn assert_linear(
    name: &str,
    size: impl Fn(usize) -> usize,
    cost: impl Fn(usize) -> u64,
    per_byte: u64,
) {
    let (a, b) = (cost(1), cost(4));
    let (sa, sb) = (size(1), size(4));
    eprintln!(
        "{name} : {sa} o → {a} pas ; {sb} o → {b} pas (×{:.2})",
        b as f64 / a as f64
    );
    assert!(
        b * 2 <= a * 9,
        "{name} : ×{:.2} pour ×4 d'entrée",
        b as f64 / a as f64
    );
    assert!(
        b <= per_byte * sb as u64 + Work::BASE,
        "{name} : {b} pas pour {sb} o"
    );
}

fn marks(base: &str, mark: char, count: usize) -> String {
    let mut s = String::from(base);
    s.extend(std::iter::repeat_n(mark, count));
    s
}

// --------------------------------------------------------- C1 : GPOS mark

fn square() -> Vec<Vec<(i16, i16, bool)>> {
    vec![vec![
        (0, 0, true),
        (100, 0, true),
        (100, 100, true),
        (0, 100, true),
    ]]
}

/// Une base et une marque, une recherche `mark` (type 4).
fn gpos_mark_font() -> Vec<u8> {
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 500 });
    fb.glyph(Glyph::Simple {
        contours: square(),
        advance: 300,
    });
    fb.glyph(Glyph::Simple {
        contours: square(),
        advance: 0,
    });
    fb.map('a', 1);
    fb.map('\u{301}', 2);
    let mb = otl::mark_base(&[(2, 0, 50, 0)], &[(1, vec![Some((50, 100))])], 1);
    fb.table(
        *b"GPOS",
        otl::table(&[(b"mark", vec![0])], &[otl::lookup(4, vec![mb])], None),
    );
    fb.build()
}

#[test]
fn stacked_marks_attach_in_linear_work() {
    let data = gpos_mark_font();
    let f = [Font::parse(&data).unwrap()];
    let base = if cfg!(miri) { 32 } else { 16_000 };
    assert_linear(
        "C1 police forgée, a + N × U+0301",
        |k| 1 + 2 * base * k,
        |k| shape_spent(&f, &marks("a", '\u{301}', base * k)),
        64,
    );
    // Toutes les marques sont attachées à la même base.
    let text = marks("a", '\u{301}', 50);
    let g = jaspe_text::shape(&f, &text, &Style::new(16));
    assert!(
        g[1..]
            .iter()
            .all(|x| x.x_offset == g[1].x_offset && x.y_offset == g[1].y_offset)
    );
    // Sous Miri, une seule police réelle (l'instance variable) : la
    // linéarité des quatre est prouvée sur l'hôte.
    let reals: &[(&str, &[u8], i32)] = if cfg!(miri) {
        &[("Atkinson", ATKINSON, 600)]
    } else {
        &[
            ("Atkinson", ATKINSON, 400),
            ("Atkinson", ATKINSON, 600),
            ("JetBrains Mono", MONO, 400),
            ("JetBrains Mono", MONO, 600),
        ]
    };
    for &(name, bytes, w) in reals {
        let real = Font::parse(bytes).unwrap();
        {
            let f = [real.with_weight(w)];
            assert_linear(
                &format!("C1 {name} {w}, a + N × U+0301"),
                |k| 1 + 2 * base * k,
                |k| shape_spent(&f, &marks("a", '\u{301}', base * k)),
                256,
            );
        }
    }
}

// ------------------------------------------------- C2 : GSUB, glyphes sautés

/// Ligature de `k` entrées qui partagent la même table (second composant
/// jamais présent) ; la recherche saute les marques.
fn shared_ligatures(k: u16) -> Vec<u8> {
    let mut s: Vec<u8> = Vec::new();
    let p = |s: &mut Vec<u8>, v: u16| s.extend_from_slice(&v.to_be_bytes());
    let lig_rel = 2 + 2 * u32::from(k);
    let cov = 8 + lig_rel + 6;
    p(&mut s, 1);
    p(&mut s, cov as u16);
    p(&mut s, 1);
    p(&mut s, 8);
    p(&mut s, k);
    for _ in 0..k {
        p(&mut s, lig_rel as u16);
    }
    p(&mut s, 1);
    p(&mut s, 2);
    p(&mut s, 3);
    p(&mut s, 1);
    p(&mut s, 1);
    p(&mut s, 1);
    s
}

fn ligature_font(k: u16) -> Vec<u8> {
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 500 });
    fb.glyph(Glyph::Simple {
        contours: square(),
        advance: 300,
    });
    fb.glyph(Glyph::Simple {
        contours: square(),
        advance: 0,
    });
    fb.glyph(Glyph::Simple {
        contours: square(),
        advance: 300,
    });
    fb.map('a', 1);
    fb.map('\u{301}', 2);
    let mut l = otl::lookup(4, vec![shared_ligatures(k)]);
    l.flag = 0x0008;
    fb.table(*b"GSUB", otl::table(&[(b"liga", vec![0])], &[l], None));
    fb.table(*b"GDEF", otl::gdef(&[(1, 1), (2, 3), (3, 1)], &[]));
    fb.build()
}

#[test]
fn skipped_glyphs_cost_one_step_each() {
    let base = n(2_000);
    let fonts: Vec<Vec<u8>> = [1, 4]
        .iter()
        .map(|&k| ligature_font((base * k).min(30_000) as u16))
        .collect();
    assert_linear(
        "C2 K ligatures × N marques sautées",
        |k| fonts[usize::from(k == 4)].len() + 1 + 2 * base * k,
        |k| {
            let f = [Font::parse(&fonts[usize::from(k == 4)]).unwrap()];
            shape_spent(&f, &marks("a", '\u{301}', base * k))
        },
        64,
    );
}

// ------------------------------------------- M1 : substitution multiple

fn multiple_font() -> Vec<u8> {
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 500 });
    fb.glyph(Glyph::Simple {
        contours: square(),
        advance: 300,
    });
    fb.glyph(Glyph::Simple {
        contours: square(),
        advance: 300,
    });
    fb.map('a', 1);
    let m = otl::multiple(&[(1, vec![2, 2])]);
    fb.table(
        *b"GSUB",
        otl::table(&[(b"ccmp", vec![0])], &[otl::lookup(2, vec![m])], None),
    );
    fb.build()
}

#[test]
fn multiple_substitution_is_linear_and_bounded() {
    let data = multiple_font();
    let f = [Font::parse(&data).unwrap()];
    let base = n(8_000);
    assert_linear(
        "M1 1 → 2 sur toute la suite",
        |k| base * k,
        |k| shape_spent(&f, &"a".repeat(base * k)),
        64,
    );
    // Au-delà de 65 536 glyphes, la substitution reste appliquée (borne
    // relative à l'entrée).
    if !cfg!(miri) {
        let g = jaspe_text::shape(&f, &"a".repeat(40_000), &Style::new(14));
        assert_eq!(g.len(), 80_000);
    }
}

/// Un budget trop petit se dit par une erreur typée ; le résultat de la
/// variante sans budget reste cohérent.
#[test]
fn exhausted_budget_is_a_typed_error() {
    let data = ligature_font(8_000);
    let f = [Font::parse(&data).unwrap()];
    let text = marks("a", '\u{301}', 100);
    let mut w = Work::new(1_000);
    let e = shape_with(&f, text.as_bytes(), &Style::new(16), &mut w).unwrap_err();
    assert!(e.spent > e.limit && e.limit == 1_000);
    assert!(w.is_exhausted());
    let mut l = Layout::new(20);
    l.max_width = Some(Fixed::from_int(100));
    let mut w = Work::new(10);
    assert!(Paragraph::with_work(&f, text.as_bytes(), &Style::new(16), &l, &mut w).is_err());
    let mut w = Work::for_text(text.len());
    assert!(Paragraph::with_work(&f, text.as_bytes(), &Style::new(16), &l, &mut w).is_ok());
}

// --------------------------------------------- texte courant (cas nominal)

#[test]
fn nominal_text_cost() {
    let unit = "Le texte décide de la taille : il passe à la ligne, écrit les marques, \
                cite Жук et Ωμέγα, et 1 000 octets. ffi fl -> == ";
    let fonts = [Font::parse(ATKINSON).unwrap(), Font::parse(MONO).unwrap()];
    // Sous Miri, une répétition (le paragraphe passe encore à la ligne).
    let reps = if cfg!(miri) { 1 } else { 64 };
    let mut l = Layout::new(20);
    l.max_width = Some(Fixed::from_int(400));
    assert_linear(
        "texte courant, paragraphe de 400 px",
        |k| unit.len() * reps * k,
        |k| para_spent(&fonts, &unit.repeat(reps * k), &l),
        256,
    );
}

/// Travail du cas nominal figé : du français courant (le texte du banc
/// `bench_nominal_french`), Atkinson à 14 px, 600 px, aux graisses 400 et
/// 600. Une régression du chemin courant (recherche GSUB relue alors
/// qu'aucune de ses couvertures de tête ne touche le texte, avance d'une
/// instance par défaut payée comme un contour…) se voit ici sans horloge.
#[test]
fn nominal_french_work_is_pinned() {
    let unit = "Silex est un système d'exploitation écrit en Rust : sûreté, performance, \
légèreté. Le bureau se dessine sur le processeur, sans carte graphique ; chaque fenêtre a \
son tampon, et le texte décide de la taille des boîtes. ";
    let text: String = unit.chars().cycle().take(n(8_000)).collect();
    let mut l = Layout::new(20);
    l.max_width = Some(Fixed::from_int(600));
    for weight in [400, 600] {
        let f = [Font::parse(ATKINSON).unwrap().with_weight(weight)];
        let mut w = Work::for_text(text.len());
        let r = Paragraph::with_work(&f, text.as_bytes(), &Style::new(14), &l, &mut w);
        assert!(r.is_ok());
        let per_byte = w.spent() as f64 / text.len() as f64;
        eprintln!(
            "graisse {weight} : {} pas, {per_byte:.2} par octet",
            w.spent()
        );
        assert!(
            (20.0..=25.0).contains(&per_byte),
            "graisse {weight} : {per_byte:.2} pas par octet, attendu entre 20 et 25"
        );
    }
}

// ------------------------------------------------------------ paragraphes

#[test]
fn giant_cluster_wraps_in_linear_work() {
    // I1 : une base suivie de N marques Mc (une seule grappe), 100 px.
    let f = [Font::parse(ATKINSON).unwrap()];
    let mut l = Layout::new(20);
    l.max_width = Some(Fixed::from_int(100));
    let base = n(5_000);
    assert_linear(
        "I1 grappe géante, a + N × U+0903",
        |k| 1 + 3 * base * k,
        |k| para_spent(&f, &marks("a", '\u{903}', base * k), &l),
        256,
    );
    // La grappe reste entière, sur une seule ligne.
    let p = Paragraph::new(
        &f,
        marks("a", '\u{903}', 40).as_bytes(),
        &Style::new(16),
        &l,
    );
    assert_eq!(p.lines().len(), 1);
}

#[test]
fn paragraph_separators_cost_linear_work() {
    // I2 : U+001C (classe B) répété.
    let f = [Font::parse(ATKINSON).unwrap()];
    // Sous Miri, chaque paragraphe coûte cher : 16 séparateurs suffisent.
    let base = if cfg!(miri) { 16 } else { 5_000 };
    assert_linear(
        "I2 « a U+001C » × N",
        |k| 2 * base * k,
        |k| para_spent(&f, &"a\u{1C}".repeat(base * k), &Layout::new(20)),
        256,
    );
}

#[test]
fn ellipsis_costs_linear_work() {
    // I3 : une ligne de N caractères sans chasse à élider.
    let f = [Font::parse(ATKINSON).unwrap()];
    let mut l = Layout::new(20);
    l.max_lines = Some(1);
    l.max_width = Some(Fixed::from_int(62));
    let base = n(5_000);
    let text = |k: usize| format!("WWWW{}\nb", "\u{2060}".repeat(base * k));
    assert_linear(
        "I3 élision, WWWW + N × U+2060",
        |k| text(k).len(),
        |k| para_spent(&f, &text(k), &l),
        256,
    );
    let p = Paragraph::new(&f, text(1).as_bytes(), &Style::new(16), &l);
    assert!(p.is_ellipsized());
    assert!(p.lines()[0].width <= Fixed::from_int(62));
}

#[test]
fn lines_past_max_lines_are_not_laid_out() {
    // M7 : un texte de N lignes limité à deux lignes coûte autant qu'une
    // ligne de plus, pas autant que N.
    let f = [Font::parse(ATKINSON).unwrap()];
    let mut l = Layout::new(20);
    l.max_lines = Some(2);
    let short = para_spent(&f, &"abc\n".repeat(4), &l);
    let long = para_spent(&f, &"abc\n".repeat(n(4_000)), &l);
    // Restent le décodage et la recherche des séparateurs, linéaires et
    // d'un pas par octet chacun.
    assert!(long <= short + 3 * 4 * n(4_000) as u64, "{short} → {long}");
}

#[test]
fn fallback_marks_measure_each_glyph_once() {
    // Sans GPOS : chaque marque est centrée sur sa base, dont l'englobant
    // n'est calculé qu'une fois.
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 500 });
    fb.glyph(Glyph::Simple {
        contours: square(),
        advance: 300,
    });
    fb.glyph(Glyph::Simple {
        contours: square(),
        advance: 0,
    });
    fb.map('a', 1);
    fb.map('\u{301}', 2);
    let data = fb.build();
    let f = [Font::parse(&data).unwrap()];
    let base = n(8_000);
    assert_linear(
        "M7 marques de repli, a + N × U+0301",
        |k| 1 + 2 * base * k,
        |k| shape_spent(&f, &marks("a", '\u{301}', base * k)),
        8,
    );
}

// ------------------------------------------------------------- C3 : HVAR

const WGHT: [u8; 4] = *b"wght";

/// `HVAR` : `regions` régions de `axes` axes neutres (facteur 1), une
/// ligne de `rc` références (à la région `k % regions`) par élément,
/// chaque écart valant 1.
fn hvar(axes: u16, regions: u16, rc: u16, items: u16) -> Vec<u8> {
    hvar_mapped(axes, regions, rc, items, 0)
}

/// Comme [`hvar`], avec une table de correspondance qui envoie les
/// `mapped` premiers glyphes sur l'élément (0, 0).
fn hvar_mapped(axes: u16, regions: u16, rc: u16, items: u16, mapped: u16) -> Vec<u8> {
    let mut s: Vec<u8> = Vec::new();
    let p16 = |s: &mut Vec<u8>, v: u16| s.extend_from_slice(&v.to_be_bytes());
    let p32 = |s: &mut Vec<u8>, v: u32| s.extend_from_slice(&v.to_be_bytes());
    p16(&mut s, 1);
    p16(&mut s, 0);
    p32(&mut s, 20);
    p32(&mut s, 0);
    p32(&mut s, 0);
    p32(&mut s, 0);
    let region_rel = 12u32;
    let ivd_rel = region_rel + 4 + u32::from(axes) * u32::from(regions) * 6;
    p16(&mut s, 1);
    p32(&mut s, region_rel);
    p16(&mut s, 1);
    p32(&mut s, ivd_rel);
    p16(&mut s, axes);
    p16(&mut s, regions);
    s.extend(std::iter::repeat_n(
        0u8,
        usize::from(axes) * usize::from(regions) * 6,
    ));
    p16(&mut s, items);
    p16(&mut s, 0);
    p16(&mut s, rc);
    for k in 0..rc {
        p16(&mut s, k % regions.max(1));
    }
    s.extend(std::iter::repeat_n(
        1u8,
        usize::from(rc) * usize::from(items),
    ));
    if mapped > 0 {
        let at = s.len() as u32;
        s[8..12].copy_from_slice(&at.to_be_bytes());
        // Format 0, entrées d'un octet, un bit d'indice interne.
        s.extend_from_slice(&[0, 0]);
        s.extend_from_slice(&mapped.to_be_bytes());
        s.extend(std::iter::repeat_n(0u8, usize::from(mapped)));
    }
    s
}

fn hvar_font(table: Vec<u8>, glyphs: u16) -> Vec<u8> {
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 500 });
    for k in 1..glyphs {
        fb.glyph(Glyph::Simple {
            contours: square(),
            advance: 300,
        });
        fb.map(char::from_u32(0x4E00 + u32::from(k)).unwrap(), k);
    }
    fb.table(*b"fvar", common::var::fvar(&[(WGHT, 100, 400, 700)]));
    fb.table(*b"HVAR", table);
    fb.build()
}

#[test]
fn incoherent_hvar_is_ignored() {
    // Cas de la relecture : autant d'axes de région que de références, une
    // seule région ; `fvar` n'a qu'un axe.
    let data = hvar_font(hvar(n(4_096) as u16, 1, n(4_096) as u16, 4), 2);
    let f = Font::parse(&data).unwrap().with_variation(WGHT, 700);
    assert_eq!(
        f.advance(jaspe_text::GlyphId(1)),
        300,
        "axes ≠ fvar : HVAR ignorée"
    );
    let data = hvar_font(hvar(2, 1, 1, 4), 2);
    let f = Font::parse(&data).unwrap().with_variation(WGHT, 700);
    assert_eq!(
        f.advance(jaspe_text::GlyphId(1)),
        300,
        "deux axes de région, un dans fvar"
    );
    // Un axe, mais plus de références que de régions.
    let data = hvar_font(hvar(1, 1, n(4_096) as u16, 4), 2);
    let f = Font::parse(&data).unwrap().with_variation(WGHT, 700);
    assert_eq!(
        f.advance(jaspe_text::GlyphId(1)),
        300,
        "références > régions"
    );
    // Une ligne cohérente s'applique : trois régions, trois écarts de 1.
    let data = hvar_font(hvar(1, 3, 3, 4), 2);
    let f = Font::parse(&data).unwrap().with_variation(WGHT, 700);
    assert_eq!(f.advance(jaspe_text::GlyphId(1)), 303);
}

#[test]
fn hvar_rows_are_read_once_per_item() {
    // G glyphes distincts, tous envoyés par la table de correspondance sur
    // le même élément, dont la ligne a R références : la ligne est lue une
    // fois par appel (R + G pas), pas une fois par glyphe (R × G). G et R
    // quadruplent ensemble.
    let (g, r) = (n(256) as u16, n(1_024) as u16);
    let fonts: Vec<Vec<u8>> = [1u16, 4]
        .iter()
        .map(|&k| hvar_font(hvar_mapped(1, r * k, r * k, 1, g * k + 1), g * k + 1))
        .collect();
    let text = |k: u16| -> String {
        (1..=u32::from(g * k))
            .map(|i| char::from_u32(0x4E00 + i).unwrap())
            .collect()
    };
    assert_linear(
        "C3 HVAR, G glyphes × R références",
        |k| fonts[usize::from(k == 4)].len() + text(k as u16).len(),
        |k| {
            let f = [Font::parse(&fonts[usize::from(k == 4)])
                .unwrap()
                .with_variation(WGHT, 700)];
            shape_spent(&f, &text(k as u16))
        },
        64,
    );
    let f = [Font::parse(&fonts[0]).unwrap().with_variation(WGHT, 700)];
    let out = jaspe_text::shape(&f, &text(1), &Style::new(1000));
    assert!(
        out.iter()
            .all(|x| x.advance == Fixed::from_int(300 + i32::from(r)))
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "seize motifs sur deux vraies polices : trop lent sous Miri"
)]
fn real_font_ligatures_and_marks_are_linear() {
    // Cas `ligature_memmove` de la relecture : motifs à ligatures et à
    // marques répétés dans les deux polices de la charte.
    for data in [ATKINSON, MONO] {
        let f = [Font::parse(data).unwrap()];
        for pat in [
            "fi",
            "ff",
            "fl",
            "->",
            "==",
            "www",
            "\u{1E0B}\u{323}",
            "i\u{307}",
        ] {
            let text = |k: usize| pat.repeat(1_000 * k);
            assert_linear(pat, |k| text(k).len(), |k| shape_spent(&f, &text(k)), 64);
        }
    }
}
