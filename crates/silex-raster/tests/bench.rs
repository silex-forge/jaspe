//! Mesures chronométrées, ignorées par défaut. À lancer en optimisé :
//! `cargo test --release -p silex-raster --test bench -- --ignored --nocapture --test-threads 1`
//! Chiffres d'un seul fil, à comparer au budget de l'architecture (16,7 ms
//! par image ; fenêtre pleine < 6 ms sur 1 fil en 1920 × 1080).
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss
)]

use std::hint::black_box;
use std::time::Instant;

use silex_geom::{Fixed, PanRect, Point, PointF, Rect};
use silex_raster::{Color, FillRule, Mask, Rasterizer, Surface};

/// Durée moyenne d'un tour, en microsecondes (après un tour d'échauffement).
fn time(label: &str, rounds: u32, mut f: impl FnMut(u32)) -> f64 {
    f(0);
    let t = Instant::now();
    for i in 0..rounds {
        f(i);
    }
    let us = t.elapsed().as_secs_f64() * 1e6 / f64::from(rounds);
    println!("{label:<55} {us:>10.1} µs");
    us
}

fn pf(x: f64, y: f64) -> PointF {
    PointF::new(
        Fixed::from_raw((x * 256.0) as i32),
        Fixed::from_raw((y * 256.0) as i32),
    )
}

#[test]
#[ignore = "mesure, à lancer en --release"]
fn bench_raster() {
    let (w, h) = (1920u32, 1080u32);
    let mut s = Surface::new(w, h, Color::rgb(0x18, 0x1c, 0x21)).unwrap();
    let c1 = Color::rgb(0x1f, 0x23, 0x29);
    let c2 = Color::rgb(0x3f, 0x44, 0x4a);

    time("aplat plein écran 1920 × 1080", 200, |i| {
        let c = if i % 2 == 0 { c1 } else { c2 };
        s.canvas().fill_rect(Rect::from_ltrb(0, 0, 1920, 1080), c);
    });

    time(
        "fenêtre type 1040 × 720 (strate, pans 6, contour, 40 contrôles)",
        200,
        |i| {
            let mut cv = s.canvas();
            let off = (i % 7) as i32;
            let win = PanRect::new(Rect::from_ltrb(200 + off, 120, 1240 + off, 840), 6);
            cv.fill_strate(&win, 4, Color::rgb(8, 13, 17));
            cv.fill_pan(&win, c1);
            cv.stroke_pan(&win, 1, c2);
            cv.set_clip(win);
            for k in 0..40 {
                let x = 220 + (k % 4) * 250 + off;
                let y = 160 + (k / 4) * 64;
                let b = PanRect::new(Rect::from_ltrb(x, y, x + 220, y + 32), 2);
                cv.fill_pan(&b, Color::rgb(0x19, 0x1d, 0x22));
                cv.stroke_pan(&b, 1, Color::rgb(0x7b, 0x81, 0x87));
            }
        },
    );

    let src = Surface::new(w, h, c2).unwrap();
    time("copie de bloc plein écran", 200, |_| {
        s.canvas().blit(
            &src.pixels(),
            Rect::from_ltrb(0, 0, 1920, 1080),
            Point::ORIGIN,
        );
    });

    // Glyphe type : masque 9 × 13 de couvertures variées (≈ 13 px).
    let mut glyph = Mask::new(9, 13).unwrap();
    for (k, v) in glyph.data_mut().iter_mut().enumerate() {
        *v = [0, 0, 40, 255, 255, 180, 0, 255, 90][k % 9];
    }
    time("8 000 glyphes 9 × 13 teintés (texte dense)", 50, |i| {
        let mut cv = s.canvas();
        let view = glyph.view();
        for g in 0..8000 {
            let x = 10 + (g % 200) * 9 + (i % 3) as i32;
            let y = 10 + (g / 200) * 26;
            cv.blend_mask(&view, Point::new(x, y), Color::rgb(0xe6, 0xe8, 0xea));
        }
    });

    let mut ras = Rasterizer::new();
    let star: Vec<PointF> = (0..5)
        .map(|k| {
            let a = -std::f64::consts::FRAC_PI_2 + f64::from(k * 2) * std::f64::consts::TAU / 5.0;
            pf(960.0 + 500.0 * a.cos(), 540.0 + 500.0 * a.sin())
        })
        .collect();
    time(
        "étoile anticrénelée de 1000 px (non nul, 5 arêtes)",
        100,
        |_| {
            ras.clear();
            ras.polygon(&star);
            s.canvas().fill_path(&mut ras, FillRule::NonZero, c2);
        },
    );

    let circle: Vec<PointF> = (0..64)
        .map(|k| {
            let a = f64::from(k) * std::f64::consts::TAU / 64.0;
            pf(24.0 + 22.5 * a.cos(), 24.0 + 22.5 * a.sin())
        })
        .collect();
    let mut icon = Mask::new(48, 48).unwrap();
    time(
        "masque d'icône 48 × 48 (polygone de 64 côtés)",
        2000,
        |_| {
            ras.clear();
            ras.polygon(&circle);
            icon.fill_path(&mut ras, FillRule::NonZero);
        },
    );
    black_box(&s);
    black_box(&icon);
}
