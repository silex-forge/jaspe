//! Traits convertis en polygones de remplissage : aires exactes des
//! jointures et des bouts, symétries, entrées hostiles, référence.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss
)]

mod common;

use common::{ITER, SENTINEL, assert_untouched_outside, color, pan_near};
use silex_geom::{Fixed, PointF};
use silex_raster::{FillRule, LineCap, LineJoin, Mask, Rasterizer, StrokeStyle, Surface};
use silex_testkit::{Pnm, PnmKind, Rng, assert_reference};

fn pf(x: i32, y: i32) -> PointF {
    PointF::new(Fixed::from_raw(x), Fixed::from_raw(y))
}

fn pp(x: f64, y: f64) -> PointF {
    pf((x * 256.0).round() as i32, (y * 256.0).round() as i32)
}

fn style(width: f64, join: LineJoin, cap: LineCap) -> StrokeStyle {
    StrokeStyle {
        width: Fixed::from_raw((width * 256.0) as i32),
        join,
        cap,
        miter_limit: Fixed::from_int(4),
    }
}

fn stroked(w: u32, h: u32, pts: &[PointF], closed: bool, st: &StrokeStyle) -> Mask {
    let mut ras = Rasterizer::new();
    ras.stroke_polyline(pts, closed, st);
    let mut m = Mask::new(w, h).unwrap();
    m.fill_path(&mut ras, FillRule::NonZero);
    m
}

fn area(m: &Mask) -> f64 {
    m.data().iter().map(|&v| f64::from(v)).sum::<f64>() / 255.0
}

fn at(m: &Mask, x: u32, y: u32) -> u8 {
    m.data()[(y * m.width() + x) as usize]
}

const PI: f64 = std::f64::consts::PI;

// ------------------------------------------------------------- bouts

#[test]
fn butt_line_is_an_exact_rectangle() {
    let m = stroked(
        40,
        20,
        &[pp(5.0, 10.0), pp(35.0, 10.0)],
        false,
        &style(4.0, LineJoin::Miter, LineCap::Butt),
    );
    for y in 0..20 {
        for x in 0..40 {
            let inside = (5..35).contains(&x) && (8..12).contains(&y);
            assert_eq!(at(&m, x, y), if inside { 255 } else { 0 }, "({x}, {y})");
        }
    }
}

#[test]
fn square_cap_extends_by_half_the_width() {
    let m = stroked(
        40,
        20,
        &[pp(5.0, 10.0), pp(35.0, 10.0)],
        false,
        &style(4.0, LineJoin::Miter, LineCap::Square),
    );
    assert_eq!(area(&m), 34.0 * 4.0);
    assert_eq!(at(&m, 3, 9), 255);
    assert_eq!(at(&m, 36, 10), 255);
    assert_eq!(at(&m, 2, 9), 0);
}

#[test]
fn round_cap_adds_a_disk() {
    let m = stroked(
        60,
        30,
        &[pp(15.0, 15.0), pp(45.0, 15.0)],
        false,
        &style(16.0, LineJoin::Round, LineCap::Round),
    );
    let expected = 30.0 * 16.0 + PI * 64.0;
    assert!((area(&m) - expected).abs() < 2.0, "aire {}", area(&m));
}

#[test]
fn zero_length_subpath_draws_a_dot_only_with_caps() {
    let dot = [pp(10.0, 10.0), pp(10.0, 10.0)];
    let round = stroked(
        20,
        20,
        &dot,
        false,
        &style(8.0, LineJoin::Round, LineCap::Round),
    );
    assert!((area(&round) - PI * 16.0).abs() < 1.0, "{}", area(&round));
    let square = stroked(
        20,
        20,
        &dot,
        false,
        &style(8.0, LineJoin::Miter, LineCap::Square),
    );
    assert_eq!(area(&square), 64.0);
    let butt = stroked(
        20,
        20,
        &dot,
        false,
        &style(8.0, LineJoin::Miter, LineCap::Butt),
    );
    assert_eq!(area(&butt), 0.0);
    let single = stroked(
        20,
        20,
        &dot[..1],
        false,
        &style(8.0, LineJoin::Round, LineCap::Round),
    );
    assert_eq!(round.data(), single.data());
}

// ---------------------------------------------------------- jointures

/// Carré fermé de côté 20 (milieu du trait), trait de 4.
fn square_ring(join: LineJoin) -> Mask {
    stroked(
        40,
        40,
        &[
            pp(10.0, 10.0),
            pp(30.0, 10.0),
            pp(30.0, 30.0),
            pp(10.0, 30.0),
        ],
        true,
        &style(4.0, join, LineCap::Butt),
    )
}

#[test]
fn miter_square_ring_is_exact() {
    let m = square_ring(LineJoin::Miter);
    // 24² − 16² ; les coins pleins sont des pixels entiers.
    assert_eq!(area(&m), 24.0 * 24.0 - 16.0 * 16.0);
    assert_eq!(at(&m, 8, 8), 255);
    assert_eq!(at(&m, 12, 12), 0);
}

#[test]
fn bevel_cuts_each_outer_corner_by_a_half_square() {
    let m = square_ring(LineJoin::Bevel);
    // Chaque coin perd un triangle de 2 × 2 / 2.
    assert!(
        (area(&m) - (320.0 - 4.0 * 2.0)).abs() < 0.05,
        "{}",
        area(&m)
    );
}

#[test]
fn round_corners_lie_between_bevel_and_miter() {
    let m = area(&square_ring(LineJoin::Round));
    // Coin arrondi : quart de disque de rayon 2 au lieu d'un carré de 2 × 2.
    let expected = 320.0 - 4.0 * (4.0 - PI);
    // Corde à 1/16 px près sur quatre quarts de cercle de rayon 2.
    let slack = 4.0 * PI / 16.0;
    assert!(
        m <= expected + 0.05 && m >= expected - slack,
        "{m} contre {expected}"
    );
    assert!(m > 312.0 && m < 320.0);
}

#[test]
fn miter_limit_falls_back_to_bevel() {
    // Angle très aigu : la pointe dépasserait la limite.
    let pts = [pp(5.0, 10.0), pp(55.0, 13.0), pp(5.0, 16.0)];
    let mut st = style(4.0, LineJoin::Miter, LineCap::Butt);
    let limited = stroked(80, 30, &pts, false, &st);
    let bevel = stroked(
        80,
        30,
        &pts,
        false,
        &style(4.0, LineJoin::Bevel, LineCap::Butt),
    );
    assert_eq!(limited.data(), bevel.data(), "limite 4 : biseau");
    st.miter_limit = Fixed::from_int(100);
    let long = stroked(80, 30, &pts, false, &st);
    assert!(area(&long) > area(&bevel) + 2.0, "limite 100 : pointe");
    assert!(at(&long, 70, 13) > 0 && at(&bevel, 70, 13) == 0);
}

#[test]
fn collinear_points_do_not_change_a_line() {
    let st = style(3.0, LineJoin::Miter, LineCap::Butt);
    let plain = stroked(40, 10, &[pp(4.0, 5.0), pp(36.0, 5.0)], false, &st);
    let split = stroked(
        40,
        10,
        &[pp(4.0, 5.0), pp(10.0, 5.0), pp(10.0, 5.0), pp(36.0, 5.0)],
        false,
        &st,
    );
    assert_eq!(plain.data(), split.data());
    // Jointure ronde entre segments alignés : aucune pièce de plus (le
    // pair-impair creuserait tout recouvrement).
    let round = style(3.0, LineJoin::Round, LineCap::Butt);
    let mut ras = Rasterizer::new();
    ras.stroke_polyline(&[pp(4.0, 5.0), pp(10.0, 5.0), pp(36.0, 5.0)], false, &round);
    let mut even_odd = Mask::new(40, 10).unwrap();
    even_odd.fill_path(&mut ras, FillRule::EvenOdd);
    assert_eq!(plain.data(), even_odd.data());
}

#[test]
fn reversed_and_mirrored_strokes_match() {
    let mut rng = Rng::from_env(0x57_0e);
    for _ in 0..ITER / 20 {
        let n = rng.range_i32(2, 7) as usize;
        let pts: Vec<(i32, i32)> = (0..n)
            .map(|_| (rng.range_i32(8, 40) * 32, rng.range_i32(8, 40) * 32))
            .collect();
        let join = [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel][rng.below(3) as usize];
        let cap = [LineCap::Butt, LineCap::Round, LineCap::Square][rng.below(3) as usize];
        let st = style(f64::from(rng.range_i32(1, 6)), join, cap);
        let closed = rng.coin();
        let fwd: Vec<PointF> = pts.iter().map(|&(x, y)| pf(x, y)).collect();
        let rev: Vec<PointF> = fwd.iter().rev().copied().collect();
        let a = stroked(48, 48, &fwd, closed, &st);
        let b = stroked(48, 48, &rev, closed, &st);
        let mir: Vec<PointF> = pts.iter().map(|&(x, y)| pf(48 * 256 - x, y)).collect();
        let c = stroked(48, 48, &mir, closed, &st);
        for y in 0..48 {
            for x in 0..48 {
                let (va, vb, vc) = (at(&a, x, y), at(&b, x, y), at(&c, 47 - x, y));
                assert!(
                    va.abs_diff(vb) <= 2 && va.abs_diff(vc) <= 2,
                    "({x}, {y}) : {va} {vb} {vc}, graine {:#x}",
                    rng.seed()
                );
            }
        }
    }
}

// ------------------------------------------------------- entrées hostiles

#[test]
fn hostile_strokes_never_panic_nor_escape_the_clip() {
    let mut rng = Rng::from_env(0x5_7a0);
    let mut ras = Rasterizer::new();
    for _ in 0..ITER / 6 {
        let (w, h) = (rng.range_i32(1, 32) as u32, rng.range_i32(1, 32) as u32);
        let mut s = Surface::new(w, h, SENTINEL).unwrap();
        let before = s.clone();
        let pts: Vec<PointF> = (0..rng.range_i32(0, 6))
            .map(|_| {
                if rng.coin() {
                    pf(rng.hostile_i32(), rng.hostile_i32())
                } else {
                    pf(rng.range_i32(-1024, 9000), rng.range_i32(-1024, 9000))
                }
            })
            .collect();
        let st = StrokeStyle {
            width: Fixed::from_raw(if rng.coin() {
                rng.hostile_i32()
            } else {
                rng.range_i32(0, 4096)
            }),
            join: [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel][rng.below(3) as usize],
            cap: [LineCap::Butt, LineCap::Round, LineCap::Square][rng.below(3) as usize],
            miter_limit: Fixed::from_raw(rng.hostile_i32()),
        };
        ras.clear();
        ras.stroke_polyline(&pts, rng.coin(), &st);
        let clip = pan_near(&mut rng, w as i32, h as i32);
        let c = color(&mut rng);
        {
            let mut cv = s.canvas();
            cv.set_clip(clip);
            cv.fill_path(&mut ras, FillRule::NonZero, c);
        }
        assert_untouched_outside(&s, &clip, &before, rng.seed());
    }
}

// ------------------------------------------------------ image de référence

#[test]
fn strokes_match_reference() {
    let mut ras = Rasterizer::new();
    let zig = [pp(3.0, 20.0), pp(9.0, 6.0), pp(15.0, 20.0), pp(21.0, 6.0)];
    ras.stroke_polyline(&zig, false, &style(2.5, LineJoin::Miter, LineCap::Butt));
    let zig2: Vec<PointF> = zig
        .iter()
        .map(|p| PointF::new(p.x.saturating_add(Fixed::from_int(22)), p.y))
        .collect();
    ras.stroke_polyline(&zig2, false, &style(2.5, LineJoin::Round, LineCap::Round));
    let tri = [pp(48.0, 5.0), pp(58.0, 21.0), pp(47.0, 19.0)];
    ras.stroke_polyline(&tri, true, &style(2.0, LineJoin::Bevel, LineCap::Butt));
    let mut m = Mask::new(62, 26).unwrap();
    m.fill_path(&mut ras, FillRule::NonZero);
    let mut img = Pnm::new(PnmKind::Gray, 62, 26);
    img.data.copy_from_slice(m.data());
    assert_reference("aa_strokes", &img);
}
