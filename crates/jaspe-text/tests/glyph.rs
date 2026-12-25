//! Glyphes rendus : masques exacts d'un carré, positions sous le pixel,
//! vraies polices à toutes les tailles de la charte, cache borné, image de
//! référence d'une ligne de texte.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::{FontBuilder, Glyph, table_range};
use jaspe_geom::{Fixed, Point};
use jaspe_raster::{Color, Surface};
use jaspe_testkit::{Pnm, PnmKind, assert_reference, assert_reference_rows};
use jaspe_text::{
    DEFAULT_GLYPH_CACHE_BYTES, Font, FontError, GlyphCache, GlyphId, MAX_PX_PER_EM, SUBPIXELS,
    rasterize, split_subpixel,
};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
const MONO: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono[wght].ttf");

/// Police d'un carré de 100 unités sur 1 000 (glyphe 1) et d'une espace.
fn square_font() -> Vec<u8> {
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 300 });
    fb.glyph(Glyph::Simple {
        contours: vec![vec![
            (0, 0, true),
            (100, 0, true),
            (100, 100, true),
            (0, 100, true),
        ]],
        advance: 500,
    });
    fb.build()
}

fn px(v: i32) -> Fixed {
    Fixed::from_int(v)
}

/// Couverture absolue (x, y depuis l'origine du glyphe).
fn coverage(img: &jaspe_text::GlyphImage, x: i32, y: i32) -> u8 {
    let (mx, my) = (x - img.left(), y - img.top());
    let m = img.mask();
    if mx < 0 || my < 0 || mx >= m.width() as i32 || my >= m.height() as i32 {
        return 0;
    }
    m.data()[(my as u32 * m.width() + mx as u32) as usize]
}

fn total(img: &jaspe_text::GlyphImage) -> u32 {
    img.mask().data().iter().map(|&c| u32::from(c)).sum()
}

#[test]
fn a_square_fills_whole_pixels_above_the_baseline() {
    let data = square_font();
    let f = Font::parse(&data).unwrap();
    // 100 px par em : le carré fait 10 × 10 px, de x = 0 à 10, y = −10 à 0.
    let img = rasterize(&f, GlyphId(1), px(100), 0).unwrap().unwrap();
    for y in -12..2 {
        for x in -2..12 {
            let inside = (0..10).contains(&x) && (-10..0).contains(&y);
            assert_eq!(
                coverage(&img, x, y),
                if inside { 255 } else { 0 },
                "({x}, {y})"
            );
        }
    }
    assert_eq!(total(&img), 100 * 255);
}

#[test]
fn a_declared_box_one_pixel_too_small_does_not_clip() {
    // Englobant déclaré 10..90 pour un contour 0..100 : à 100 px par em,
    // le contour déborde d'un pixel de chaque côté, la marge le garde.
    let mut data = square_font();
    let glyf = table_range(&data, b"glyf").start;
    for (i, v) in [10i16, 10, 90, 90].into_iter().enumerate() {
        data[glyf + 2 + 2 * i..glyf + 4 + 2 * i].copy_from_slice(&v.to_be_bytes());
    }
    let f = Font::parse(&data).unwrap();
    for s in 0..SUBPIXELS {
        let img = rasterize(&f, GlyphId(1), px(100), s).unwrap().unwrap();
        assert!(
            total(&img).abs_diff(100 * 255) <= 10,
            "{s} : {}",
            total(&img)
        );
    }
}

#[test]
fn the_real_contour_sizes_the_mask() {
    // Constat M5 : englobant déclaré 40..60 pour un contour 0..100, ou
    // englobant inversé ; le masque suit le contour réel, rien n'est rogné.
    for declared in [[40i16, 40, 60, 60], [90, 90, 10, 10], [0, 0, 0, 0]] {
        let mut data = square_font();
        let glyf = table_range(&data, b"glyf").start;
        for (i, v) in declared.into_iter().enumerate() {
            data[glyf + 2 + 2 * i..glyf + 4 + 2 * i].copy_from_slice(&v.to_be_bytes());
        }
        let f = Font::parse(&data).unwrap();
        let img = rasterize(&f, GlyphId(1), px(100), 0).unwrap().unwrap();
        assert!(
            total(&img).abs_diff(100 * 255) <= 10,
            "{declared:?} : {}",
            total(&img)
        );
    }
}

#[test]
fn subpixel_positions_shift_by_quarter_pixels() {
    let data = square_font();
    let f = Font::parse(&data).unwrap();
    for s in 0..SUBPIXELS {
        let img = rasterize(&f, GlyphId(1), px(100), s).unwrap().unwrap();
        // L'aire ne change pas ; les colonnes de bord portent le quart.
        let sum = total(&img);
        assert!(sum.abs_diff(100 * 255) <= 10, "{s} : {sum}");
        let edge = u32::from(coverage(&img, 0, -5));
        let expected = 255 - 255 * u32::from(s) / 4;
        assert!(
            edge.abs_diff(expected) <= 1,
            "{s} : {edge} au lieu de {expected}"
        );
        let right = u32::from(coverage(&img, 10, -5));
        assert!(right.abs_diff(255 * u32::from(s) / 4) <= 1, "{s} : {right}");
    }
    assert_eq!(
        rasterize(&f, GlyphId(1), px(100), SUBPIXELS),
        Err(FontError::TooComplex)
    );
}

#[test]
fn sizes_are_bounded_and_spaces_have_no_mask() {
    let data = square_font();
    let f = Font::parse(&data).unwrap();
    assert_eq!(rasterize(&f, GlyphId(0), px(14), 0), Ok(None));
    assert_eq!(
        rasterize(&f, GlyphId(1), Fixed::from_raw(255), 0),
        Err(FontError::TooComplex)
    );
    assert!(rasterize(&f, GlyphId(1), Fixed::from_raw(256), 0).is_ok());
    assert!(rasterize(&f, GlyphId(1), px(MAX_PX_PER_EM), 0).is_ok());
    assert_eq!(
        rasterize(&f, GlyphId(1), Fixed::from_raw(MAX_PX_PER_EM * 256 + 1), 0),
        Err(FontError::TooComplex)
    );
    assert_eq!(
        rasterize(&f, GlyphId(2), px(14), 0),
        Err(FontError::NoGlyph)
    );
}

#[test]
fn split_subpixel_rounds_to_the_nearest_quarter() {
    let cases = [
        (0, (0, 0)),
        (31, (0, 0)),
        (32, (0, 1)),
        (64, (0, 1)),
        (128, (0, 2)),
        (223, (0, 3)),
        (224, (1, 0)),
        (256 * 7 + 70, (7, 1)),
        (-32, (0, 0)),
        (-33, (-1, 3)),
        (-256, (-1, 0)),
    ];
    for (raw, want) in cases {
        assert_eq!(split_subpixel(Fixed::from_raw(raw)), want, "{raw}");
    }
}

#[test]
fn every_real_glyph_renders_at_charter_sizes() {
    let step = if cfg!(miri) { 97 } else { 1 };
    for data in [ATKINSON, MONO] {
        let f = Font::parse(data).unwrap();
        let sizes: &[i32] = if cfg!(miri) {
            &[14]
        } else {
            &[11, 13, 14, 16, 20, 28, 40]
        };
        for &size in sizes {
            for g in (0..f.glyph_count() as u16).step_by(step) {
                if let Some(img) = rasterize(&f, GlyphId(g), px(size), (g % 4) as u8).unwrap() {
                    // Masque borné par la taille : au plus quelques em.
                    assert!(img.mask().width() as i32 <= 4 * size + 4, "{g} à {size}");
                    assert!(img.mask().height() as i32 <= 4 * size + 4, "{g} à {size}");
                }
            }
        }
    }
}

#[test]
fn accented_letters_cover_more_than_their_base() {
    let f = Font::parse(ATKINSON).unwrap();
    let g = |c| f.glyph_index(c).unwrap();
    let e = rasterize(&f, g('e'), px(20), 0).unwrap().unwrap();
    let ea = rasterize(&f, g('é'), px(20), 0).unwrap().unwrap();
    assert!(total(&ea) > total(&e));
    assert!(ea.top() < e.top(), "l'accent monte plus haut");
}

#[test]
fn cache_serves_hits_and_evicts_the_least_recent() {
    let f = Font::parse(ATKINSON).unwrap();
    let g = |c| f.glyph_index(c).unwrap();
    let size = px(20);
    // Le coût fixe d'une entrée : celui d'une espace, gardée sans masque.
    let mut blank = GlyphCache::new(1 << 20);
    assert_eq!(blank.glyph(1, &f, g(' '), size, 0).unwrap(), None);
    let fixed = blank.used_bytes();
    assert!(fixed >= 100, "{fixed} : deux places d'arbre à demi pleines");
    let one = (0..SUBPIXELS)
        .map(|s| rasterize(&f, g('A'), size, s).unwrap().unwrap().bytes() + fixed)
        .max()
        .unwrap();
    // Quatre entrées : chacune tient dans le quart du budget.
    let mut cache = GlyphCache::new(4 * one + 10);
    let a = cache
        .glyph(1, &f, g('A'), size, 0)
        .unwrap()
        .unwrap()
        .clone();
    assert_eq!(cache.glyph(1, &f, g('A'), size, 0).unwrap(), Some(&a));
    assert_eq!(cache.len(), 1);
    // Même glyphe, autre position sous le pixel ou autre police : autre image.
    for sub in 1..4 {
        cache.glyph(1, &f, g('A'), size, sub).unwrap();
    }
    assert_eq!(cache.len(), 4);
    // Le premier resservi devient le plus récent ; le suivant évince le
    // décalé d'un quart, le moins récent.
    cache.glyph(1, &f, g('A'), size, 0).unwrap();
    cache.glyph(2, &f, g('A'), size, 0).unwrap();
    assert!(cache.contains(1, g('A'), size, 0));
    assert!(!cache.contains(1, g('A'), size, 1));
    assert!(cache.contains(2, g('A'), size, 0));
    assert!(cache.contains(1, g('A'), size, 2));
    assert!(cache.used_bytes() <= 4 * one + 10);
    // Espaces gardées sans masque, comptées à leur coût fixe.
    let mut fresh = GlyphCache::new(4 * one + 10);
    assert_eq!(fresh.glyph(1, &f, g(' '), size, 0).unwrap(), None);
    assert_eq!(fresh.used_bytes(), fixed);
    let img = fresh
        .glyph(1, &f, g('A'), size, 0)
        .unwrap()
        .unwrap()
        .bytes();
    assert_eq!(fresh.used_bytes(), 2 * fixed + img);
    let before = cache.used_bytes();
    assert_eq!(cache.glyph(1, &f, g(' '), size, 0).unwrap(), None);
    assert!(cache.contains(1, g(' '), size, 0));
    assert!(cache.used_bytes() <= before + fixed);
    // Erreur : gardée (cache négatif), resservie sans nouvel essai.
    let n = cache.rasterized();
    assert!(cache.glyph(1, &f, GlyphId(60_000), size, 0).is_err());
    assert!(cache.contains(1, GlyphId(60_000), size, 0));
    assert!(cache.glyph(1, &f, GlyphId(60_000), size, 0).is_err());
    assert_eq!(cache.rasterized(), n + 1);
    assert_eq!(DEFAULT_GLYPH_CACHE_BYTES, 1 << 20);
}

#[test]
fn cache_budget_holds_over_a_long_run() {
    let f = Font::parse(MONO).unwrap();
    let budget = 64 * 1024;
    let mut cache = GlyphCache::new(budget);
    let n = if cfg!(miri) { 40 } else { 3000 };
    for i in 0..n {
        let g = GlyphId((i * 7 % f.glyph_count()) as u16);
        let _ = cache.glyph(0, &f, g, px(13 + (i % 3) as i32), (i % 4) as u8);
        assert!(cache.used_bytes() <= budget || cache.len() == 1);
    }
}

/// Pose une ligne : avances, crénage, positions sous le pixel.
fn line(s: &mut Surface, f: &Font<'_>, text: &str, size: i32, at: Point, color: Color) {
    let mut cache = GlyphCache::new(DEFAULT_GLYPH_CACHE_BYTES);
    let scale = |units: i32| Fixed::from_raw(units * size * 256 / i32::from(f.units_per_em()));
    let mut x = Fixed::from_int(at.x);
    let mut prev: Option<GlyphId> = None;
    for c in text.chars() {
        let Some(g) = f.glyph_index(c) else { continue };
        if let Some(p) = prev {
            x = x.saturating_add(scale(f.kerning(p, g)));
        }
        let (ix, sub) = split_subpixel(x);
        if let Some(img) = cache.glyph(0, f, g, px(size), sub).unwrap() {
            let mut cv = s.canvas();
            img.draw(&mut cv, Point::new(ix, at.y), color);
        }
        x = x.saturating_add(scale(i32::from(f.advance(g))));
        prev = Some(g);
    }
}

/// Les trois lignes de la planche `text_lines` : (police Mono ?, texte,
/// taille, origine).
const TEXT_LINES: [(bool, &str, i32, (i32, i32)); 3] = [
    (false, "Silex — Voilà, écrire « AVTo » 0123", 20, (8, 28)),
    (
        false,
        "Corps 14 : la boîte à outils, sans fioriture.",
        14,
        (8, 52),
    ),
    (true, "$ cargo test -p jaspe-text  ─│┼█", 13, (8, 76)),
];

/// Planche des lignes `which`, en niveaux de gris (canal vert : la teinte
/// claire est presque grise).
fn text_lines(which: &[usize]) -> Pnm {
    let (w, h) = (420u32, 96u32);
    let mut s = Surface::new(w, h, Color::rgb(31, 35, 41)).unwrap();
    let a = Font::parse(ATKINSON).unwrap();
    let m = Font::parse(MONO).unwrap();
    let text = Color::rgb(231, 238, 245);
    for &k in which {
        let (mono, t, size, (x, y)) = TEXT_LINES[k];
        line(
            &mut s,
            if mono { &m } else { &a },
            t,
            size,
            Point::new(x, y),
            text,
        );
    }
    let mut out = Pnm::new(PnmKind::Gray, w as usize, h as usize);
    for (i, p) in s.data().iter().enumerate() {
        out.data[i] = (p >> 8) as u8;
    }
    out
}

#[test]
fn text_lines_match_reference() {
    // Sous Miri, la planche entière coûte trop : la dernière ligne seule
    // (Mono et ses filets ; Atkinson et son crénage sont dessinés par
    // `paragraph_matches_reference` et comparés par `kerning_cache_is_exact`),
    // comparée dans sa bande. L'hôte vérifie l'image entière, et que la
    // première et la dernière ligne seules donnent les mêmes pixels dans
    // leurs bandes.
    if cfg!(miri) {
        assert_reference_rows("text_lines", &text_lines(&[2]), 60..96);
    } else {
        let bands = text_lines(&[0, 2]);
        assert_reference_rows("text_lines", &bands, 0..36);
        assert_reference_rows("text_lines", &bands, 60..96);
    }
    if !cfg!(miri) {
        assert_reference("text_lines", &text_lines(&[0, 1, 2]));
    }
}

// ------------------------------------- I5 : glyphes géants, cache borné

/// Police de 32 unités par em dont le glyphe 1 (« a ») est un carré de
/// ±`half` unités.
fn giant_font(half: i16) -> Vec<u8> {
    let mut fb = FontBuilder::new(32);
    fb.glyph(Glyph::Empty { advance: 16 });
    fb.glyph(Glyph::Simple {
        contours: vec![vec![
            (-half, -half, true),
            (half, -half, true),
            (half, half, true),
            (-half, half, true),
        ]],
        advance: 17,
    });
    fb.map('a', 1);
    fb.build()
}

#[test]
fn masks_are_bounded_by_the_requested_size() {
    // Cas de la relecture : ±2 000 unités sur 32, à 16 px, faisait un
    // masque de 2 002 × 2 002 pixels.
    let data = giant_font(2_000);
    let f = Font::parse(&data).unwrap();
    assert_eq!(
        rasterize(&f, GlyphId(1), px(16), 0).err(),
        Some(FontError::BadGlyph)
    );
    // À 512 px, le même glyphe (125 em) reste refusé ; un glyphe de 4 em
    // de côté passe.
    assert_eq!(
        rasterize(&f, GlyphId(1), px(512), 0).err(),
        Some(FontError::BadGlyph)
    );
    let data = giant_font(64);
    let f = Font::parse(&data).unwrap();
    let img = rasterize(&f, GlyphId(1), px(16), 0).unwrap().unwrap();
    assert!(img.mask().width() <= 4 * 16 + 4 && img.mask().height() <= 4 * 16 + 4);
    // Un peu plus de 4 em : refusé.
    let data = giant_font(72);
    let f = Font::parse(&data).unwrap();
    assert_eq!(
        rasterize(&f, GlyphId(1), px(16), 0).err(),
        Some(FontError::BadGlyph)
    );
}

#[test]
fn failures_are_cached() {
    // 2 000 « a » géants, dessinés deux fois : un essai par position sous
    // le pixel, puis plus aucun.
    let data = giant_font(2_000);
    let f = [Font::parse(&data).unwrap()];
    let text = "a".repeat(if cfg!(miri) { 40 } else { 2_000 });
    let p = jaspe_text::Paragraph::new(
        &f,
        text.as_bytes(),
        &jaspe_text::Style::new(16),
        &jaspe_text::Layout::new(20),
    );
    let mut s = Surface::new(64, 32, Color::rgb(0, 0, 0)).unwrap();
    let mut cache = GlyphCache::new(DEFAULT_GLYPH_CACHE_BYTES);
    let white = Color::rgb(255, 255, 255);
    p.draw(
        &f,
        &mut cache,
        0,
        &mut s.canvas(),
        Point::new(0, 0),
        white,
        white,
    )
    .unwrap();
    let first = cache.rasterized();
    assert!(first <= u64::from(SUBPIXELS), "{first} rastérisations");
    p.draw(
        &f,
        &mut cache,
        0,
        &mut s.canvas(),
        Point::new(0, 0),
        white,
        white,
    )
    .unwrap();
    assert_eq!(cache.rasterized(), first);
    assert!(cache.used_bytes() < 4_096);
}

#[test]
fn big_entries_do_not_evict_the_cache() {
    // Budget de 4 Kio : un glyphe de plus d'1 Kio (budget / 4) n'entre pas
    // dans le cache et n'en chasse rien ; il est gardé à part, le dernier.
    let f = Font::parse(ATKINSON).unwrap();
    let w = f.glyph_index('W').unwrap();
    let dot = f.glyph_index('.').unwrap();
    let mut cache = GlyphCache::new(4_096);
    cache.glyph(0, &f, dot, px(14), 0).unwrap();
    let big = cache.glyph(0, &f, w, px(64), 0).unwrap().unwrap();
    assert!(big.bytes() > 1_024);
    assert!(cache.contains(0, dot, px(14), 0));
    assert!(!cache.contains(0, w, px(64), 0));
    assert_eq!(cache.len(), 1);
    let n = cache.rasterized();
    cache.glyph(0, &f, w, px(64), 0).unwrap();
    assert_eq!(
        cache.rasterized(),
        n,
        "le dernier grand glyphe est resservi"
    );
    cache.glyph(0, &f, dot, px(14), 0).unwrap();
    assert_eq!(cache.rasterized(), n);
}

/// M5 de la relecture 1, repris : un composite à l'englobant déclaré nul
/// dont les parties débordent des quatre côtés (coordonnées négatives
/// comprises). Le masque couvre les deux carrés entiers, et `outline` rend
/// l'englobant réel des points, pas celui que la police déclare.
#[test]
fn a_composite_outside_its_declared_box_is_not_clipped() {
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 300 });
    fb.glyph(Glyph::Simple {
        contours: vec![vec![
            (0, 0, true),
            (100, 0, true),
            (100, 100, true),
            (0, 100, true),
        ]],
        advance: 500,
    });
    fb.glyph(Glyph::Composite {
        parts: vec![(1, -300, -250, None), (1, 250, 700, None)],
        advance: 500,
    });
    let data = fb.build();
    let f = Font::parse(&data).unwrap();
    struct Nop;
    impl jaspe_text::OutlineSink for Nop {
        fn move_to(&mut self, _: i32, _: i32) {}
        fn line_to(&mut self, _: i32, _: i32) {}
        fn quad_to(&mut self, _: i32, _: i32, _: i32, _: i32) {}
        fn close(&mut self) {}
    }
    let b = f.outline(GlyphId(2), &mut Nop).unwrap().unwrap();
    assert_eq!(
        (b.x_min, b.y_min, b.x_max, b.y_max),
        (-300, -250, 350, 800),
        "englobant réel"
    );
    // 0,2 px par unité : deux carrés de 20 px de côté.
    let img = rasterize(&f, GlyphId(2), px(200), 0).unwrap().unwrap();
    assert!(total(&img).abs_diff(2 * 400 * 255) <= 20, "{}", total(&img));
    let (w, h) = (img.mask().width() as i32, img.mask().height() as i32);
    assert!(
        img.left() <= -60 && img.left() + w >= 70,
        "{} {w}",
        img.left()
    );
    assert!(
        img.top() <= -160 && img.top() + h >= 50,
        "{} {h}",
        img.top()
    );
}

/// `Font::ink` rend, sans destination de contour, exactement l'englobant
/// réel que rend `Font::outline` : glyphes simples et composites, polices
/// variables à deux graisses et police fixe, glyphes vides et absents.
#[test]
fn ink_equals_the_outline_bounds() {
    struct Nop;
    impl jaspe_text::OutlineSink for Nop {
        fn move_to(&mut self, _: i32, _: i32) {}
        fn line_to(&mut self, _: i32, _: i32) {}
        fn quad_to(&mut self, _: i32, _: i32, _: i32, _: i32) {}
        fn close(&mut self) {}
    }
    let a = Font::parse(ATKINSON).unwrap();
    let m = Font::parse(MONO).unwrap();
    let fonts = [a.with_weight(400), a.with_weight(600), m.with_weight(700)];
    // Sous Miri, un glyphe sur 97 (simples, composites et vides compris).
    let step = if cfg!(miri) { 97 } else { 1 };
    let mut seen = 0;
    for f in &fonts {
        let n = u16::try_from(f.glyph_count()).unwrap();
        for g in (0..n.saturating_add(2)).step_by(step) {
            let g = GlyphId(g);
            assert_eq!(f.ink(g), f.outline(g, &mut Nop), "glyphe {}", g.0);
            seen += 1;
        }
    }
    assert!(seen > 20);
    // Composite qui sort de son englobant déclaré.
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 300 });
    fb.glyph(Glyph::Simple {
        contours: vec![vec![
            (0, 0, true),
            (100, 0, true),
            (100, 100, true),
            (0, 100, true),
        ]],
        advance: 500,
    });
    fb.glyph(Glyph::Composite {
        parts: vec![(1, -300, -250, None), (1, 250, 700, None)],
        advance: 500,
    });
    let data = fb.build();
    let f = Font::parse(&data).unwrap();
    let b = f.ink(GlyphId(2)).unwrap().unwrap();
    assert_eq!((b.x_min, b.y_min, b.x_max, b.y_max), (-300, -250, 350, 800));
    assert_eq!(f.ink(GlyphId(0)), Ok(None));
    assert_eq!(f.ink(GlyphId(9)), Err(FontError::NoGlyph));
}

/// Oublié, le cache a mis à zéro chaque image et l'ordre d'emploi, qui dit
/// quels caractères ont été montrés en dernier ; il resert ensuite.
#[test]
fn a_forgotten_cache_leaves_no_image() {
    let font = Font::parse(MONO).unwrap();
    let mut cache = GlyphCache::new(1 << 20);
    let size = Fixed::from_int(13);
    let glyphs = ['s', 'W', '7'].map(|c| font.glyph_index(c).unwrap());
    let masks = glyphs.map(|g| {
        let img = cache.glyph(0, &font, g, size, 0).unwrap().unwrap();
        img.mask().data().to_vec()
    });
    jaspe_wipe::witness::reset();
    cache.forget();
    assert!(cache.is_empty() && cache.used_bytes() == 0);
    for mask in &masks {
        assert_eq!(jaspe_wipe::witness::count(mask), 1);
    }
    let again = cache.glyph(0, &font, glyphs[0], size, 0).unwrap().unwrap();
    assert_eq!(again.mask().data(), masks[0]);
}
