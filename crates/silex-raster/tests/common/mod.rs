//! Aides partagées des tests du rastériseur.
#![allow(
    dead_code,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use silex_geom::{PanRect, Point, Rect};
use silex_raster::{Color, Surface};
use silex_testkit::{Pnm, PnmKind, Rng};

/// Itérations des tests de propriétés (réduites sous Miri).
pub const ITER: usize = if cfg!(miri) { 12 } else { 1500 };

/// Couleur sentinelle : tout pixel qui la perd a été écrit.
pub const SENTINEL: Color = Color::rgb(0x12, 0x34, 0x56);

pub fn r(x0: i32, y0: i32, x1: i32, y1: i32) -> Rect {
    Rect::from_ltrb(x0, y0, x1, y1)
}

pub fn color(rng: &mut Rng) -> Color {
    let v = rng.next_u32();
    Color::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Rectangle aléatoire autour d'une surface de `w × h` (déborde parfois).
pub fn rect_near(rng: &mut Rng, w: i32, h: i32) -> Rect {
    let x = rng.range_i32(-8, w + 4);
    let y = rng.range_i32(-8, h + 4);
    r(
        x,
        y,
        x + rng.range_i32(0, w + 8),
        y + rng.range_i32(0, h + 8),
    )
}

pub fn pan_near(rng: &mut Rng, w: i32, h: i32) -> PanRect {
    PanRect::new(rect_near(rng, w, h), rng.range_i32(0, 8) as u32)
}

pub fn hostile_rect(rng: &mut Rng) -> Rect {
    r(
        rng.hostile_i32(),
        rng.hostile_i32(),
        rng.hostile_i32(),
        rng.hostile_i32(),
    )
}

/// Surface en image PPM (R, V, B).
pub fn to_ppm(s: &Surface) -> Pnm {
    let mut img = Pnm::new(PnmKind::Rgb, s.width() as usize, s.height() as usize);
    for y in 0..s.height() as i32 {
        for x in 0..s.width() as i32 {
            let c = s.pixel(x, y).unwrap();
            let i = (y as usize * s.width() as usize + x as usize) * 3;
            img.data[i..i + 3].copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
        }
    }
    img
}

/// Vérifie que seuls les pixels du rognage ont pu changer.
pub fn assert_untouched_outside(s: &Surface, clip: &PanRect, before: &Surface, seed: u64) {
    for y in 0..s.height() as i32 {
        for x in 0..s.width() as i32 {
            if !clip.contains(Point::new(x, y)) {
                assert_eq!(
                    s.pixel(x, y),
                    before.pixel(x, y),
                    "pixel ({x}, {y}) écrit hors du rognage, graine {seed:#x}"
                );
            }
        }
    }
}
