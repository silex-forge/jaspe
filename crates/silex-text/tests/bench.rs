//! Mesures chronométrées, ignorées par défaut. À lancer en optimisé :
//! `cargo test --release -p silex-text --test bench -- --ignored --nocapture`
#![allow(clippy::cast_possible_truncation)]

mod common;

use std::hint::black_box;
use std::time::Instant;

use common::Recorder;
use silex_text::{Font, GlyphId};

const ATKINSON: &[u8] = include_bytes!(
    "../../../../docs/design/desktop/mockups/fonts/AtkinsonHyperlegibleNext[wght].ttf"
);
const MONO: &[u8] =
    include_bytes!("../../../../docs/design/desktop/mockups/fonts/JetBrainsMono[wght].ttf");

fn time(label: &str, rounds: u32, mut f: impl FnMut()) {
    f();
    let t = Instant::now();
    for _ in 0..rounds {
        f();
    }
    let us = t.elapsed().as_secs_f64() * 1e6 / f64::from(rounds);
    println!("{label:<55} {us:>10.1} µs");
}

#[test]
#[ignore = "mesure, à lancer en --release"]
fn bench_font() {
    for (name, data) in [("Atkinson", ATKINSON), ("JetBrains Mono", MONO)] {
        time(&format!("ouverture vérifiée de {name}"), 200, || {
            black_box(Font::parse(data).unwrap());
        });
        let f = Font::parse(data).unwrap();
        let n = f.glyph_count() as u16;
        time(&format!("contours des {n} glyphes de {name}"), 20, || {
            for g in 0..n {
                let mut rec = Recorder::default();
                black_box(f.outline(GlyphId(g), &mut rec).unwrap());
            }
        });
        let text: Vec<GlyphId> = "Le vif renard brun saute par-dessus le chien paresseux."
            .chars()
            .filter_map(|c| f.glyph_index(c))
            .collect();
        time(
            &format!("cmap + crénage, 1 000 phrases ({name})"),
            20,
            || {
                for _ in 0..1000 {
                    let mut sum = 0i32;
                    for w in text.windows(2) {
                        sum += f.kerning(w[0], w[1]);
                    }
                    black_box(sum);
                }
            },
        );
    }
}
