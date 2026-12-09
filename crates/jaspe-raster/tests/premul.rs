//! Pose d'images prémultipliées (icônes teintées) : formule exacte,
//! cas limites, rognage, entrées hostiles.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::{ITER, SENTINEL, assert_untouched_outside, pan_near, r};
use jaspe_geom::{Point, Rect};
use jaspe_raster::{Color, Pixels, Surface, blend_premultiplied};
use jaspe_testkit::Rng;

fn argb(a: u32, r: u32, g: u32, b: u32) -> u32 {
    (a << 24) | (r << 16) | (g << 8) | b
}

#[test]
fn formula_is_exact_on_every_alpha() {
    let mut rng = Rng::from_env(0x9e_e1);
    for a in 0..=255u32 {
        for _ in 0..if cfg!(miri) { 2 } else { 64 } {
            let d = rng.next_u32() | 0xff00_0000;
            // Source prémultipliée valide : chaque canal ≤ alpha.
            let c = |rng: &mut Rng| {
                if a == 0 {
                    0
                } else {
                    rng.below(u64::from(a) + 1) as u32
                }
            };
            let (sr, sg, sb) = (c(&mut rng), c(&mut rng), c(&mut rng));
            let out = blend_premultiplied(d, argb(a, sr, sg, sb));
            for (shift, s) in [(16, sr), (8, sg), (0, sb)] {
                let dc = f64::from((d >> shift) & 0xff);
                let expected = (f64::from(s) + dc * f64::from(255 - a) / 255.0).round() as u32;
                let got = (out >> shift) & 0xff;
                assert!(
                    got.abs_diff(expected) <= 1 && got <= 255,
                    "a {a}, {got} contre {expected}"
                );
                if a == 255 {
                    assert_eq!(got, s, "opaque : la source");
                }
                if a == 0 {
                    assert_eq!(got, (d >> shift) & 0xff, "transparent : la destination");
                }
            }
            assert_eq!(out >> 24, 0xff, "la destination reste opaque");
        }
    }
}

#[test]
fn hostile_sources_saturate() {
    // Canal au-delà de l'alpha (source mal prémultipliée) : saturé, pas
    // d'enroulement.
    assert_eq!(
        blend_premultiplied(0xffff_ffff, argb(0, 255, 255, 255)),
        0xffff_ffff
    );
    assert_eq!(
        blend_premultiplied(0xff80_8080, argb(10, 250, 0, 0)) >> 16 & 0xff,
        255
    );
}

#[test]
fn premultiplied_blit_respects_the_clip() {
    let mut rng = Rng::from_env(0xb1_17);
    for _ in 0..ITER / 10 {
        let (w, h) = (rng.range_i32(1, 24) as u32, rng.range_i32(1, 24) as u32);
        let (sw, sh) = (rng.range_i32(1, 12) as u32, rng.range_i32(1, 12) as u32);
        let src: Vec<u32> = (0..sw * sh)
            .map(|_| {
                let a = rng.below(256) as u32;
                let c = a / 2;
                argb(a, c, c, c)
            })
            .collect();
        let pixels = Pixels::new(&src, sw, sh, sw as usize).unwrap();
        let mut s = Surface::new(w, h, SENTINEL).unwrap();
        let before = s.clone();
        let clip = pan_near(&mut rng, w as i32, h as i32);
        let at = Point::new(rng.range_i32(-14, 26), rng.range_i32(-14, 26));
        let sr = r(
            rng.range_i32(-3, 4),
            rng.range_i32(-3, 4),
            rng.range_i32(0, 16),
            rng.range_i32(0, 16),
        );
        {
            let mut cv = s.canvas();
            cv.set_clip(clip);
            cv.blend_premultiplied(&pixels, sr, at);
        }
        assert_untouched_outside(&s, &clip, &before, rng.seed());
        // Chaque pixel touché vaut le mélange de sa source.
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let (sx, sy) = (x - at.x + sr.x0(), y - at.y + sr.y0());
                let inside = clip.contains(Point::new(x, y))
                    && sr
                        .intersect(&Rect::from_ltrb(0, 0, sw as i32, sh as i32))
                        .contains(Point::new(sx, sy));
                let expected = if inside {
                    blend_premultiplied(SENTINEL.argb(), src[(sy as u32 * sw + sx as u32) as usize])
                } else {
                    SENTINEL.argb()
                };
                assert_eq!(
                    s.pixel(x, y),
                    Some(expected),
                    "({x}, {y}), graine {:#x}",
                    rng.seed()
                );
            }
        }
    }
}

#[test]
fn opaque_premultiplied_equals_copy() {
    let src: Vec<u32> = (0..16).map(|i| argb(255, i * 9, 255 - i, i)).collect();
    let pixels = Pixels::new(&src, 4, 4, 4).unwrap();
    let mut a = Surface::new(6, 6, Color::rgb(1, 2, 3)).unwrap();
    let mut b = a.clone();
    a.canvas()
        .blend_premultiplied(&pixels, r(0, 0, 4, 4), Point::new(1, 2));
    b.canvas().blit(&pixels, r(0, 0, 4, 4), Point::new(1, 2));
    assert_eq!(a.data(), b.data());
}
