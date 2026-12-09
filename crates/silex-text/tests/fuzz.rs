//! Fuzzing structuré du lecteur de polices : polices réelles et minimales
//! mutées octet par octet, tables échangées, décalages retournés ; aucune
//! panique, aucun travail démesuré.
#![allow(clippy::cast_possible_truncation)]

mod common;

use common::{FontBuilder, Glyph, Recorder};
use silex_testkit::Rng;
use silex_text::{Font, GlyphId};

const ATKINSON: &[u8] = include_bytes!(
    "../../../../docs/design/desktop/mockups/fonts/AtkinsonHyperlegibleNext[wght].ttf"
);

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
