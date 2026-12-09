//! Mesures chronométrées, ignorées par défaut. À lancer en optimisé :
//! `cargo test --release -p silex-text --test bench -- --ignored --nocapture`
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

mod common;

use std::hint::black_box;
use std::time::Instant;

use common::Recorder;
use silex_geom::{Fixed, Point};
use silex_raster::{Color, Surface};
use silex_text::{DEFAULT_GLYPH_CACHE_BYTES, Font, GlyphCache, GlyphId, split_subpixel};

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

/// Pose 8 000 glyphes (80 lignes de 100) à 14 px sur un écran 1080p :
/// avances, crénage, quatre positions sous le pixel, cache de 1 Mio.
fn screen(f: &Font<'_>, cache: &mut GlyphCache, s: &mut Surface, glyphs: &[GlyphId]) -> usize {
    let size = Fixed::from_int(14);
    let upem = i32::from(f.units_per_em());
    let scale = |u: i32| Fixed::from_raw(u * 14 * 256 / upem);
    let mut drawn = 0;
    for row in 0..80 {
        let mut x = Fixed::from_int(4);
        let y = 16 + row * 13;
        let line = &glyphs[(row as usize * 37) % 200..][..100];
        let mut prev: Option<GlyphId> = None;
        for &g in line {
            if let Some(p) = prev {
                x = x.saturating_add(scale(f.kerning(p, g)));
            }
            let (ix, sub) = split_subpixel(x);
            if let Some(img) = cache.glyph(0, f, g, size, sub).unwrap() {
                let mut cv = s.canvas();
                img.draw(&mut cv, Point::new(ix, y), Color::rgb(231, 238, 245));
            }
            x = x.saturating_add(scale(i32::from(f.advance(g))));
            prev = Some(g);
            drawn += 1;
        }
    }
    drawn
}

#[test]
#[ignore = "mesure, à lancer en --release"]
fn bench_8000_glyphs() {
    let text = "Silex est un système d'exploitation écrit en Rust : sûreté, performance, légèreté. \
Le bureau se dessine sur le processeur, sans carte graphique ; chaque fenêtre a son tampon. ";
    for (name, data, weight) in [
        ("Atkinson 400", ATKINSON, 400),
        ("Atkinson 600", ATKINSON, 600),
        ("JetBrains Mono 400", MONO, 400),
    ] {
        let f = Font::parse(data).unwrap().with_weight(weight);
        let glyphs: Vec<GlyphId> = text
            .chars()
            .cycle()
            .take(400)
            .filter_map(|c| f.glyph_index(c))
            .collect();
        let mut s = Surface::new(1920, 1080, Color::rgb(31, 35, 41)).unwrap();
        time(
            &format!("8 000 glyphes 14 px, cache froid ({name})"),
            20,
            || {
                let mut cache = GlyphCache::new(DEFAULT_GLYPH_CACHE_BYTES);
                black_box(screen(&f, &mut cache, &mut s, &glyphs));
            },
        );
        let mut cache = GlyphCache::new(DEFAULT_GLYPH_CACHE_BYTES);
        screen(&f, &mut cache, &mut s, &glyphs);
        println!(
            "  cache chaud : {} entrées, {} octets",
            cache.len(),
            cache.used_bytes()
        );
        time(
            &format!("8 000 glyphes 14 px, cache chaud ({name})"),
            50,
            || {
                black_box(screen(&f, &mut cache, &mut s, &glyphs));
            },
        );
    }
}

#[test]
#[ignore = "mesure, à lancer en --release"]
fn bench_paragraph_8000_chars() {
    use silex_text::{Layout, Paragraph, Style};
    let unit =
        "Silex est un système d'exploitation écrit en Rust : sûreté, performance, légèreté. ";
    let text: String = unit.chars().cycle().take(8000).collect();
    let fonts = [Font::parse(ATKINSON).unwrap(), Font::parse(MONO).unwrap()];
    let mut layout = Layout::new(20);
    layout.max_width = Some(silex_geom::Fixed::from_int(1900));
    time(
        "paragraphe de 8 000 caractères, 14 px, coupé à 1 900 px",
        20,
        || {
            black_box(Paragraph::new(
                &fonts,
                text.as_bytes(),
                &Style::new(14),
                &layout,
            ));
        },
    );
}
