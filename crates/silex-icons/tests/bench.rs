//! Mesures chronométrées, ignorées par défaut. À lancer en optimisé :
//! `cargo test --release -p silex-icons --test bench -- --ignored --nocapture`
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap
)]

use std::hint::black_box;
use std::time::Instant;

use silex_geom::Point;
use silex_icons::{Atlas, IconCache, IconSize, Paint, encode, render};
use silex_raster::{Color, Surface};
use silex_svg_subset::{Icon, parse};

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
fn bench_icons() {
    let names = [
        "folder", "file", "terminal", "settings", "network", "close", "minimize", "maximize",
        "search",
    ];
    let icons: Vec<Icon> = names
        .iter()
        .map(|n| {
            let path = format!("{}/../../icons/{n}.svg", env!("CARGO_MANIFEST_DIR"));
            parse(&std::fs::read(path).unwrap()).unwrap()
        })
        .collect();
    let refs: Vec<(&str, &Icon)> = names.iter().copied().zip(icons.iter()).collect();
    let bytes = encode(&refs).unwrap();
    println!("atlas des 9 icônes : {} octets", bytes.len());
    let paint = Paint::Color([
        Color::rgb(240, 230, 220),
        Color::rgb(230, 150, 40),
        Color::rgb(6, 65, 128),
        Color::rgb(209, 231, 255),
    ]);
    time("lecture SVG des 9 icônes", 200, || {
        for n in &names {
            let path = format!("{}/../../icons/{n}.svg", env!("CARGO_MANIFEST_DIR"));
            black_box(parse(&std::fs::read(path).unwrap()).unwrap());
        }
    });
    time("vérification de l'atlas (9 icônes)", 2000, || {
        black_box(Atlas::parse(&bytes).unwrap());
    });
    for size in [IconSize::S24, IconSize::S48, IconSize::S64] {
        time(
            &format!("rendu froid des 9 icônes à {} px", size.px()),
            200,
            || {
                for i in &icons {
                    black_box(render(i, size, 1, &paint).unwrap());
                }
            },
        );
    }
    let atlas = Atlas::parse(&bytes).unwrap();
    let mut cache = IconCache::new(1 << 20);
    let mut s = Surface::new(1920, 1080, Color::rgb(30, 30, 30)).unwrap();
    let ids: Vec<_> = names.iter().map(|n| atlas.id(n).unwrap()).collect();
    time("100 icônes 24 px posées depuis le cache", 500, || {
        for k in 0..100 {
            let img = cache
                .image(&atlas, ids[k % 9], IconSize::S24, 1, &paint)
                .unwrap();
            let mut cv = s.canvas();
            img.draw(
                &mut cv,
                Point::new((k as i32 % 40) * 40, (k as i32 / 40) * 40),
            );
        }
    });
}
