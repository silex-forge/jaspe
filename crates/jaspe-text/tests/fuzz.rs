//! Fuzzing structuré du lecteur de polices : polices réelles et minimales
//! mutées octet par octet, tables échangées, décalages retournés ; aucune
//! panique, aucun travail démesuré.
#![allow(clippy::cast_possible_truncation)]

mod common;

use common::{FontBuilder, Glyph, Recorder};
use jaspe_testkit::Rng;
use jaspe_text::{Font, GlyphId};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");

const ITER: usize = if cfg!(miri) { 3 } else { 300 };

/// Exerce toute l'API sur une police acceptée.
fn exercise(f: &Font<'_>, rng: &mut Rng, glyphs: usize) {
    let n = f.glyph_count();
    for _ in 0..glyphs {
        let g = GlyphId(rng.below(n as u64 + 2) as u16);
        let mut rec = Recorder::default();
        let _ = f.outline(g, &mut rec);
        let _ = f.advance(g);
        let h = GlyphId(rng.below(n as u64 + 2) as u16);
        let _ = f.kerning(g, h);
    }
    for c in "AVTo éà€😀\u{FFFF}".chars() {
        let _ = f.glyph_index(c);
    }
    let _ = f.vmetrics();
}

fn mutate(rng: &mut Rng, b: &mut [u8]) {
    for _ in 0..rng.range_i32(1, 12) {
        let i = rng.below(b.len() as u64) as usize;
        b[i] = match rng.below(4) {
            0 => rng.next_u32() as u8,
            1 => b[i] ^ (1 << rng.below(8)),
            2 => b[i].wrapping_add(1),
            _ => [0, 0xff, 0x7f, 0x80][rng.below(4) as usize],
        };
    }
}

#[test]
fn mutated_real_font_never_panics() {
    let mut rng = Rng::from_env(0xf0_47);
    // Tables de structure : là où une mutation touche des décalages.
    let head_len = 12 + 16 * usize::from(u16::from_be_bytes([ATKINSON[4], ATKINSON[5]]));
    let mut accepted = 0;
    for k in 0..ITER {
        let mut b = ATKINSON.to_vec();
        if k % 2 == 0 {
            // Directement dans la table des tables.
            for _ in 0..rng.range_i32(1, 4) {
                let i = rng.below(head_len as u64) as usize;
                b[i] ^= 1 << rng.below(8);
            }
        } else {
            mutate(&mut rng, &mut b);
        }
        if let Ok(f) = Font::parse(&b) {
            accepted += 1;
            exercise(&f, &mut rng, if cfg!(miri) { 4 } else { 64 });
        }
    }
    assert!(
        accepted > 0,
        "aucune police mutée acceptée : le test ne lit rien"
    );
}

#[test]
fn mutated_glyph_data_never_panics() {
    // Mutations concentrées sur `glyf` d'une police minimale riche en
    // composites : chaque glyphe relu.
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 0 });
    fb.glyph(Glyph::Simple {
        contours: vec![
            vec![(0, 0, true), (50, 80, false), (100, 0, true)],
            vec![(10, 10, false), (20, 30, false), (40, 5, false)],
        ],
        advance: 500,
    });
    fb.glyph(Glyph::Composite {
        parts: vec![(1, 5, 5, None), (1, -5, 0, Some(1.5))],
        advance: 500,
    });
    fb.glyph(Glyph::Composite {
        parts: vec![(2, 0, 0, None), (2, 9, 9, None)],
        advance: 500,
    });
    fb.map('a', 1);
    fb.map('b', 3);
    fb.kern(1, 3, -20);
    let base = fb.build();
    let mut rng = Rng::from_env(0x91_7f);
    for _ in 0..ITER * 4 {
        let mut b = base.clone();
        mutate(&mut rng, &mut b);
        if let Ok(f) = Font::parse(&b) {
            for g in 0..f.glyph_count() as u16 + 1 {
                let _ = f.outline(GlyphId(g), &mut Recorder::default());
            }
            exercise(&f, &mut rng, 8);
        }
    }
}

#[test]
fn every_truncation_of_the_real_font_is_safe() {
    let step = if cfg!(miri) { 7919 } else { 97 };
    for n in (0..ATKINSON.len()).step_by(step) {
        assert!(
            Font::parse(&ATKINSON[..n]).is_err(),
            "tronquée à {n} acceptée"
        );
    }
}

const MONO: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono[wght].ttf");

/// Constat I6 : mutations ciblées sur les tables de mise en forme et de
/// variation des deux polices de la charte (modèle : `targeted_table_fuzz`
/// de la relecture n° 1), chaque police acceptée passant par toute la
/// chaîne — instances 400, 600 et 1000, mise en forme et mise en page
/// (`Paragraph`, bidi, marques, crochets), curseur, dessin et
/// rastérisation. Aucune panique ; travail compté et borné par le budget
/// de l'appel, épuisement rendu en erreur typée.
fn targeted_shaping_and_variation_fuzz_part(seed: u64, parity: usize) {
    use jaspe_geom::{Fixed, Point};
    use jaspe_raster::{Color, Surface};
    use jaspe_text::{GlyphCache, Layout, Paragraph, Style, Work, rasterize};

    let mut rng = Rng::from_env(seed);
    let tags: [&[u8; 4]; 9] = [
        b"GSUB", b"GPOS", b"GDEF", b"gvar", b"HVAR", b"avar", b"fvar", b"cmap", b"glyf",
    ];
    let text = "Silex ffi fl Àé ñ̃ x\u{301}\u{302}\u{323} AVTo 0123 «שלום» عربي (a[b]c) \u{202E}abc\u{202C}";
    let mut surface = Surface::new(64, 24, Color::rgb(0, 0, 0)).unwrap();
    let iters = if cfg!(miri) { 2 } else { 400 };
    for k in (parity..iters).step_by(2) {
        let mut b = if k % 2 == 0 { ATKINSON } else { MONO }.to_vec();
        let tag = tags[rng.below(tags.len() as u64) as usize];
        let r = common::table_range(&b, tag);
        if r.is_empty() {
            continue;
        }
        // Mutations proches du début de la table (en-têtes, décalages).
        for _ in 0..rng.range_i32(1, 8) {
            let span = if rng.coin() {
                r.len().min(512)
            } else {
                r.len()
            };
            let i = r.start + rng.below(span as u64) as usize;
            b[i] = match rng.below(4) {
                0 => rng.next_u32() as u8,
                1 => b[i] ^ (1 << rng.below(8)),
                2 => b[i].wrapping_add(1),
                _ => [0, 0xff, 0x7f, 0x80][rng.below(4) as usize],
            };
        }
        let Ok(f) = Font::parse(&b) else { continue };
        // Sous Miri, une graisse par police (l'instance par défaut pour
        // l'une, une instance variable pour l'autre) : les deux chemins
        // des variations restent parcourus.
        let weights: &[i32] = match (cfg!(miri), k % 2) {
            (false, _) => &[400, 600, 1000],
            (true, 0) => &[1000],
            (true, _) => &[400],
        };
        for &w in weights {
            let fonts = [f.with_weight(w)];
            let mut work = Work::for_text(text.len());
            let limit = work.limit();
            let p = Paragraph::with_work(
                &fonts,
                text.as_bytes(),
                &Style::new(14),
                &Layout::new(20),
                &mut work,
            );
            assert!(
                work.spent() <= limit.saturating_add(1 << 16),
                "{k} {w} : {} pas",
                work.spent()
            );
            if let Ok(p) = p {
                let _ = p.caret(5);
                let mut cache = GlyphCache::new(1 << 16);
                let white = Color::rgb(255, 255, 255);
                p.draw(
                    &fonts,
                    &mut cache,
                    0,
                    &mut surface.canvas(),
                    Point::new(2, 2),
                    white,
                    white,
                )
                .unwrap();
            }
            for g in [1u16, 2, 3, 50, 200, 400] {
                let _ = rasterize(&fonts[0], GlyphId(g), Fixed::from_int(14), 1);
            }
        }
    }
}

/// Les polices Atkinson (itérations paires), puis Mono (impaires) : deux
/// essais, chacun assez court pour tenir sous Miri, qui couvrent ensemble
/// toutes les itérations d'avant.
#[test]
fn targeted_shaping_and_variation_fuzz() {
    targeted_shaping_and_variation_fuzz_part(0x5EED_0001, 0);
}

#[test]
fn targeted_shaping_and_variation_fuzz_on_the_mono_font() {
    targeted_shaping_and_variation_fuzz_part(0x5EED_0011, 1);
}
