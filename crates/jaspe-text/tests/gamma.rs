//! Gamma du mélange des bords de glyphes : sRGB encodé (choix de
//! `jaspe_raster::blend`) contre mélange en lumière linéaire, mesurés sur
//! le texte de la charte (échelle 3.2) en clair sur sombre et en sombre sur
//! clair. La décision et ses chiffres sont dans `docs/architecture.md`
//! (« Gamma du texte ») ; `cargo test -p jaspe-text --test gamma --
//! --nocapture` les réimprime.
//!
//! Deux mesures :
//! - **luminance contre couverture** : écart, sur la luminance relative Y,
//!   entre le pixel obtenu et le mélange physique `α·Y(texte) + (1 − α)·
//!   Y(fond)` ;
//! - **épaisseur perçue des fûts** : somme, sur les pixels du texte, de la
//!   clarté CIE L* ramenée entre le fond (0) et le texte (1), divisée par
//!   la somme des couvertures ; 1 = un fût paraît aussi épais que sa
//!   géométrie. Le rapport entre les deux thèmes dit si changer de thème
//!   change la graisse apparente.

#![cfg(not(miri))]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap
)]

use jaspe_geom::{Fixed, Point};
use jaspe_raster::{Color, Surface, blend};
use jaspe_testkit::{Pnm, PnmKind, assert_digest};
use jaspe_text::{DEFAULT_GLYPH_CACHE_BYTES, Font, GlyphCache, Layout, Paragraph, Style};
use jaspe_theme::{Scheme, Theme, app_palette};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
const MONO: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono[wght].ttf");

/// Échelle de la charte (3.2) : (taille, interligne, graisse, chasse fixe).
const SCALE: [(i32, i32, i32, bool); 7] = [
    (12, 16, 400, false),
    (13, 20, 400, true),
    (14, 20, 400, false),
    (14, 20, 600, false),
    (16, 24, 600, false),
    (20, 28, 600, false),
    (28, 36, 600, false),
];

const SAMPLE: &str = "Réglages : fichiers, Jaspe 0123 — illumination";
const WIDTH: u32 = 520;

fn to_linear(v: u8) -> f64 {
    let c = f64::from(v) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(l: f64) -> u8 {
    let c = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round().clamp(0.0, 255.0) as u8
}

fn luminance(c: [u8; 3]) -> f64 {
    0.2126 * to_linear(c[0]) + 0.7152 * to_linear(c[1]) + 0.0722 * to_linear(c[2])
}

/// Clarté CIE L* (0 à 100) d'une luminance relative.
fn lightness(y: f64) -> f64 {
    if y <= 216.0 / 24_389.0 {
        y * 24_389.0 / 27.0
    } else {
        116.0 * y.cbrt() - 16.0
    }
}

fn rgb(c: Color) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mix {
    Srgb,
    Linear,
}

fn mix(m: Mix, fg: [u8; 3], bg: [u8; 3], a: u8) -> [u8; 3] {
    match m {
        Mix::Srgb => {
            let px = blend(
                Color::rgb(bg[0], bg[1], bg[2]).argb(),
                Color::rgb(fg[0], fg[1], fg[2]),
                a,
            );
            rgb(Color::from_argb(px))
        }
        Mix::Linear => {
            let t = f64::from(a) / 255.0;
            core::array::from_fn(|k| to_srgb(t * to_linear(fg[k]) + (1.0 - t) * to_linear(bg[k])))
        }
    }
}

/// Couvertures du texte de l'échelle, une bande par taille (blanc sur noir :
/// `blend` exact donne la couverture elle-même).
fn coverage() -> (u32, u32, Vec<u8>) {
    let atk = Font::parse(ATKINSON).unwrap();
    let mono = Font::parse(MONO).unwrap();
    let h: u32 = SCALE.iter().map(|s| s.1 as u32 + 8).sum::<u32>() + 8;
    let mut s = Surface::new(WIDTH, h, Color::rgb(0, 0, 0)).unwrap();
    let mut cache = GlyphCache::new(DEFAULT_GLYPH_CACHE_BYTES);
    let mut y = 8;
    for (id, &(size, line, weight, fixed)) in SCALE.iter().enumerate() {
        let f = if fixed { &mono } else { &atk }.with_weight(weight);
        let fonts = [f];
        let mut l = Layout::new(line);
        l.max_width = Some(Fixed::from_int(WIDTH as i32 - 16));
        l.max_lines = Some(1);
        let p = Paragraph::new(&fonts, SAMPLE.as_bytes(), &Style::new(size), &l);
        p.draw(
            &fonts,
            &mut cache,
            id as u32,
            &mut s.canvas(),
            Point::new(8, y),
            Color::rgb(255, 255, 255),
            Color::rgb(255, 255, 255),
        )
        .unwrap();
        y += line + 8;
    }
    let cov = s.data().iter().map(|p| (p & 0xff) as u8).collect();
    (WIDTH, h, cov)
}

struct Measures {
    /// Plus grand écart |Y obtenu − Y physique| sur α = 0 à 255.
    max_y_error: f64,
    /// Épaisseur perçue des fûts / épaisseur géométrique.
    stem_ratio: f64,
}

fn measure(m: Mix, fg: [u8; 3], bg: [u8; 3], cov: &[u8]) -> Measures {
    let (yf, yb) = (luminance(fg), luminance(bg));
    let max_y_error = (0..=255u8)
        .map(|a| {
            let ideal = f64::from(a) / 255.0 * yf + (1.0 - f64::from(a) / 255.0) * yb;
            (luminance(mix(m, fg, bg, a)) - ideal).abs()
        })
        .fold(0.0, f64::max);
    let (lf, lb) = (lightness(yf), lightness(yb));
    let mut perceived = 0.0;
    let mut geometric = 0.0;
    for &a in cov.iter().filter(|&&a| a > 0) {
        perceived += (lightness(luminance(mix(m, fg, bg, a))) - lb) / (lf - lb);
        geometric += f64::from(a) / 255.0;
    }
    Measures {
        max_y_error,
        stem_ratio: perceived / geometric,
    }
}

/// Planche : quatre colonnes (sombre sRGB, sombre linéaire, clair sRGB,
/// clair linéaire), l'échelle de la charte dans chacune.
fn board(w: u32, h: u32, cov: &[u8], themes: &[([u8; 3], [u8; 3]); 2]) -> Pnm {
    let cols = 4usize;
    let (w, h) = (w as usize, h as usize);
    let mut out = Pnm::new(PnmKind::Rgb, w * cols, h);
    for (col, (theme, m)) in [
        (0, Mix::Srgb),
        (0, Mix::Linear),
        (1, Mix::Srgb),
        (1, Mix::Linear),
    ]
    .into_iter()
    .enumerate()
    {
        let (fg, bg) = themes[theme];
        for y in 0..h {
            for x in 0..w {
                let c = mix(m, fg, bg, cov[y * w + x]);
                let at = (y * w * cols + col * w + x) * 3;
                out.data[at..at + 3].copy_from_slice(&c);
            }
        }
    }
    out
}

#[test]
fn srgb_mixing_keeps_stem_weight_equal_across_themes() {
    let (w, h, cov) = coverage();
    let mut themes = [([0u8; 3], [0u8; 3]); 2];
    for (k, theme) in [Theme::Dark, Theme::Light].into_iter().enumerate() {
        let p = app_palette(Scheme::Etincelle, theme);
        themes[k] = (
            rgb(Color::from_argb(p.texte.argb())),
            rgb(Color::from_argb(p.surface.argb())),
        );
    }
    let mut r = [[0.0f64; 2]; 2];
    for (mi, m) in [Mix::Srgb, Mix::Linear].into_iter().enumerate() {
        for (ti, (fg, bg)) in themes.iter().enumerate() {
            let me = measure(m, *fg, *bg, &cov);
            println!(
                "{m:?} {} : écart max de Y {:.4}, fût perçu / géométrique {:.3}",
                ["sombre", "clair"][ti],
                me.max_y_error,
                me.stem_ratio
            );
            r[mi][ti] = me.stem_ratio;
            if m == Mix::Linear {
                // Au quantum de 8 bits près (un pas de sRGB vaut jusqu'à 0,009 de Y).
                assert!(me.max_y_error < 0.005, "le linéaire est physique");
            } else {
                assert!(me.max_y_error > 0.05, "le sRGB s'écarte du physique");
            }
        }
    }
    let spread = |x: [f64; 2]| (x[0] / x[1]).ln().abs();
    println!(
        "rapport sombre / clair : sRGB {:.3}, linéaire {:.3}",
        r[0][0] / r[0][1],
        r[1][0] / r[1][1]
    );
    // Le choix : en sRGB la graisse perçue change peu d'un thème à l'autre ;
    // en linéaire le texte clair sur sombre épaissit et le texte sombre sur
    // clair s'amincit.
    assert!(spread(r[0]) < 0.06, "sRGB : {:?}", r[0]);
    assert!(spread(r[1]) > 3.0 * spread(r[0]), "linéaire : {:?}", r[1]);
    assert!(r[1][0] > r[0][0] && r[1][1] < r[0][1]);
    assert_digest("gamma_texte_comparaison", &board(w, h, &cov, &themes));
}
