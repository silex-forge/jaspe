//! Courbes de Bézier quadratiques et cubiques : aplatissement borné
//! (tolérance, nombre de segments), propriétés (aire d'un disque,
//! symétries, orientation, tuiles), entrées hostiles, image de référence.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss
)]

mod common;

use common::{ITER, SENTINEL, assert_untouched_outside, color, pan_near};
use silex_geom::{Fixed, PanRect, PointF, Rect};
use silex_raster::{
    DEFAULT_TOLERANCE, FillRule, MAX_CURVE_SEGMENTS, Mask, Rasterizer, Surface, flatten_cubic,
    flatten_quad,
};
use silex_testkit::{Pnm, PnmKind, Rng, assert_reference};

fn pf(x: i32, y: i32) -> PointF {
    PointF::new(Fixed::from_raw(x), Fixed::from_raw(y))
}

fn pp(x: f64, y: f64) -> PointF {
    pf((x * 256.0).round() as i32, (y * 256.0).round() as i32)
}

fn xy(p: PointF) -> (f64, f64) {
    (f64::from(p.x.raw()), f64::from(p.y.raw()))
}

/// Constante des cercles en quatre cubiques.
const KAPPA: f64 = 0.552_284_749_830_793_4;

/// Cercle en quatre cubiques (sens horaire à l'écran).
fn circle_cubic(ras: &mut Rasterizer, cx: f64, cy: f64, r: f64) {
    let k = r * KAPPA;
    ras.move_to(pp(cx + r, cy));
    ras.cubic_to(pp(cx + r, cy + k), pp(cx + k, cy + r), pp(cx, cy + r));
    ras.cubic_to(pp(cx - k, cy + r), pp(cx - r, cy + k), pp(cx - r, cy));
    ras.cubic_to(pp(cx - r, cy - k), pp(cx - k, cy - r), pp(cx, cy - r));
    ras.cubic_to(pp(cx + k, cy - r), pp(cx + r, cy - k), pp(cx + r, cy));
    ras.close();
}

/// Cercle en huit quadratiques (contrôles sur l'octogone circonscrit).
fn circle_quad(ras: &mut Rasterizer, cx: f64, cy: f64, r: f64) {
    let step = std::f64::consts::TAU / 8.0;
    let rc = r / (step / 2.0).cos();
    ras.move_to(pp(cx + r, cy));
    for i in 0..8 {
        let a0 = f64::from(i) * step;
        let am = a0 + step / 2.0;
        let a1 = a0 + step;
        ras.quad_to(
            pp(cx + rc * am.cos(), cy + rc * am.sin()),
            pp(cx + r * a1.cos(), cy + r * a1.sin()),
        );
    }
    ras.close();
}

fn mask_of(w: u32, h: u32, rule: FillRule, f: impl FnOnce(&mut Rasterizer)) -> Mask {
    let mut ras = Rasterizer::new();
    f(&mut ras);
    let mut m = Mask::new(w, h).unwrap();
    m.fill_path(&mut ras, rule);
    m
}

fn at(m: &Mask, x: u32, y: u32) -> u8 {
    m.data()[(y * m.width() + x) as usize]
}

fn area(m: &Mask) -> f64 {
    m.data().iter().map(|&v| f64::from(v)).sum::<f64>() / 255.0
}

fn quad_at(p: [(f64, f64); 3], t: f64) -> (f64, f64) {
    let u = 1.0 - t;
    (
        u * u * p[0].0 + 2.0 * u * t * p[1].0 + t * t * p[2].0,
        u * u * p[0].1 + 2.0 * u * t * p[1].1 + t * t * p[2].1,
    )
}

fn cubic_at(p: [(f64, f64); 4], t: f64) -> (f64, f64) {
    let u = 1.0 - t;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    (
        a * p[0].0 + b * p[1].0 + c * p[2].0 + d * p[3].0,
        a * p[0].1 + b * p[1].1 + c * p[2].1 + d * p[3].1,
    )
}

/// Distance du point `q` au segment `[a, b]`.
fn dist_seg(q: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((q.0 - a.0) * dx + (q.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    let (px, py) = (a.0 + t * dx - q.0, a.1 + t * dy - q.1);
    (px * px + py * py).sqrt()
}

/// Écart maximal entre la courbe `eval` et la ligne brisée `pts` (le
/// premier point est le départ) : la courbe est échantillonnée finement et
/// chaque échantillon est comparé au segment de son paramètre.
fn max_deviation(pts: &[(f64, f64)], eval: impl Fn(f64) -> (f64, f64)) -> f64 {
    let n = pts.len() - 1;
    let mut worst: f64 = 0.0;
    for i in 0..n {
        for k in 0..=16 {
            let t = (i as f64 + f64::from(k) / 16.0) / n as f64;
            worst = worst.max(dist_seg(eval(t), pts[i], pts[i + 1]));
        }
    }
    worst
}

fn random_point(rng: &mut Rng, span: i32) -> PointF {
    pf(rng.range_i32(-span, span), rng.range_i32(-span, span))
}

// ------------------------------------------------------- aplatissement borné

#[test]
fn flat_curves_give_one_segment() {
    let mut n = 0;
    flatten_quad(
        pf(0, 0),
        pf(512, 512),
        pf(1024, 1024),
        DEFAULT_TOLERANCE,
        |_| n += 1,
    );
    assert_eq!(n, 1, "contrôle au milieu : une droite");
    let mut pts = Vec::new();
    flatten_cubic(
        pf(0, 0),
        pf(100, 0),
        pf(200, 0),
        pf(300, 0),
        DEFAULT_TOLERANCE,
        |p| pts.push(p),
    );
    assert_eq!(pts, vec![pf(300, 0)], "cubique alignée : une droite");
}

#[test]
fn flattening_ends_exactly_on_the_end_point() {
    let mut rng = Rng::from_env(0xc0_b1);
    for _ in 0..ITER {
        let (a, b, c, d) = (
            random_point(&mut rng, 1 << 16),
            random_point(&mut rng, 1 << 16),
            random_point(&mut rng, 1 << 16),
            random_point(&mut rng, 1 << 16),
        );
        let mut last = None;
        flatten_quad(a, b, c, DEFAULT_TOLERANCE, |p| last = Some(p));
        assert_eq!(last, Some(c), "graine {:#x}", rng.seed());
        flatten_cubic(a, b, c, d, DEFAULT_TOLERANCE, |p| last = Some(p));
        assert_eq!(last, Some(d), "graine {:#x}", rng.seed());
    }
}

#[test]
fn quadratic_stays_within_tolerance() {
    let mut rng = Rng::from_env(0x9a_d0);
    for _ in 0..ITER / 4 {
        let tol = rng.range_i32(4, 128);
        let p = [
            random_point(&mut rng, 40 << 8),
            random_point(&mut rng, 40 << 8),
            random_point(&mut rng, 40 << 8),
        ];
        let mut pts = vec![xy(p[0])];
        flatten_quad(p[0], p[1], p[2], tol, |q| pts.push(xy(q)));
        let fp = [xy(p[0]), xy(p[1]), xy(p[2])];
        let dev = max_deviation(&pts, |t| quad_at(fp, t));
        // Une unité d'arrondi par point (1/256 px) s'ajoute à la tolérance.
        assert!(
            dev <= f64::from(tol) + 1.0,
            "écart {dev} > tolérance {tol}, graine {:#x}",
            rng.seed()
        );
    }
}

#[test]
fn cubic_stays_within_tolerance() {
    let mut rng = Rng::from_env(0xc0_b1c);
    for _ in 0..ITER / 4 {
        let tol = rng.range_i32(4, 128);
        let p = [
            random_point(&mut rng, 40 << 8),
            random_point(&mut rng, 40 << 8),
            random_point(&mut rng, 40 << 8),
            random_point(&mut rng, 40 << 8),
        ];
        let mut pts = vec![xy(p[0])];
        flatten_cubic(p[0], p[1], p[2], p[3], tol, |q| pts.push(xy(q)));
        let fp = [xy(p[0]), xy(p[1]), xy(p[2]), xy(p[3])];
        let dev = max_deviation(&pts, |t| cubic_at(fp, t));
        assert!(
            dev <= f64::from(tol) + 1.0,
            "écart {dev} > tolérance {tol}, graine {:#x}",
            rng.seed()
        );
    }
}

#[test]
fn segment_count_adapts_to_curvature() {
    // Un arc quatre fois plus grand demande deux fois plus de segments
    // (l'écart d'une corde croît comme le carré de sa longueur).
    let count = |s: i32| {
        let mut n = 0u32;
        flatten_quad(
            pf(0, 0),
            pf(s, 2 * s),
            pf(2 * s, 0),
            DEFAULT_TOLERANCE,
            |_| {
                n += 1;
            },
        );
        n
    };
    let (small, big) = (count(10 << 8), count(40 << 8));
    assert!(small >= 2, "un arc de 10 px n'est pas une droite ({small})");
    assert!(
        (2 * small - 1..=2 * small + 1).contains(&big),
        "petit {small}, grand {big}"
    );
    // Tolérance plus fine : plus de segments.
    let mut fine = 0;
    flatten_quad(pf(0, 0), pf(10 << 8, 20 << 8), pf(20 << 8, 0), 1, |_| {
        fine += 1
    });
    assert!(fine > small);
}

#[test]
fn segment_count_is_bounded_on_hostile_curves() {
    let mut rng = Rng::from_env(0xb0_4e);
    for _ in 0..ITER {
        let p: Vec<PointF> = (0..4)
            .map(|_| pf(rng.hostile_i32(), rng.hostile_i32()))
            .collect();
        let tol = rng.hostile_i32();
        let mut n = 0u32;
        flatten_quad(p[0], p[1], p[2], tol, |_| n += 1);
        assert!(
            (1..=MAX_CURVE_SEGMENTS).contains(&n),
            "graine {:#x}",
            rng.seed()
        );
        n = 0;
        flatten_cubic(p[0], p[1], p[2], p[3], tol, |_| n += 1);
        assert!(
            (1..=MAX_CURVE_SEGMENTS).contains(&n),
            "graine {:#x}",
            rng.seed()
        );
    }
}

// ------------------------------------------------------------- propriétés

#[test]
fn disk_area_matches_pi_r_squared() {
    for r in [3.0, 7.5, 20.0, 45.0] {
        let expected = std::f64::consts::PI * r * r;
        let cubic = mask_of(100, 100, FillRule::NonZero, |ras| {
            circle_cubic(ras, 50.0, 50.0, r);
        });
        let quad = mask_of(100, 100, FillRule::NonZero, |ras| {
            circle_quad(ras, 50.0, 50.0, r);
        });
        for (name, m) in [("cubiques", &cubic), ("quadratiques", &quad)] {
            let a = area(m);
            // Corde ≤ 1/16 px : l'aire perdue est au plus périmètre × 1/16,
            // plus l'erreur de la constante (≤ 0,03 %) et l'arrondi 8 bits.
            let slack = 2.0 * std::f64::consts::PI * r / 16.0 + 0.001 * expected + 0.5;
            assert!(
                (a - expected).abs() <= slack,
                "{name}, r = {r} : aire {a}, attendue {expected} ± {slack}"
            );
        }
        assert_eq!(at(&cubic, 50, 50), 255);
        assert_eq!(at(&cubic, 0, 0), 0);
    }
}

#[test]
fn disk_is_symmetric() {
    let m = mask_of(64, 64, FillRule::NonZero, |ras| {
        circle_cubic(ras, 32.0, 32.0, 23.3);
    });
    for y in 0..64 {
        for x in 0..64 {
            let v = i32::from(at(&m, x, y));
            for (name, w) in [
                ("miroir vertical", at(&m, 63 - x, y)),
                ("miroir horizontal", at(&m, x, 63 - y)),
                ("transposition", at(&m, y, x)),
            ] {
                assert!(
                    (v - i32::from(w)).abs() <= 1,
                    "{name} en ({x}, {y}) : {v} contre {w}"
                );
            }
        }
    }
}

#[test]
fn reversed_curves_give_the_same_mask() {
    let mut rng = Rng::from_env(0x5e_e5);
    for _ in 0..ITER / 10 {
        let p: Vec<PointF> = (0..7)
            .map(|_| pf(rng.range_i32(0, 40 << 8), rng.range_i32(0, 40 << 8)))
            .collect();
        let forward = mask_of(40, 40, FillRule::NonZero, |ras| {
            ras.move_to(p[0]);
            ras.quad_to(p[1], p[2]);
            ras.cubic_to(p[3], p[4], p[5]);
            ras.line_to(p[6]);
            ras.close();
        });
        let backward = mask_of(40, 40, FillRule::NonZero, |ras| {
            ras.move_to(p[6]);
            ras.line_to(p[5]);
            ras.cubic_to(p[4], p[3], p[2]);
            ras.quad_to(p[1], p[0]);
            ras.close();
        });
        assert_eq!(forward.data(), backward.data(), "graine {:#x}", rng.seed());
    }
}

#[test]
fn tiled_curves_equal_whole_render() {
    let mut ras = Rasterizer::new();
    circle_cubic(&mut ras, 30.3, 28.7, 21.9);
    circle_quad(&mut ras, 30.0, 30.0, 11.2);
    let mut whole = Mask::new(61, 59).unwrap();
    whole.fill_path(&mut ras, FillRule::EvenOdd);
    let mut tiled = vec![0u8; 61 * 59];
    for ty in (0..59).step_by(16) {
        for tx in (0..61).step_by(13) {
            ras.render(
                Rect::from_ltrb(tx, ty, (tx + 13).min(61), (ty + 16).min(59)),
                FillRule::EvenOdd,
                |x, y, cov| {
                    let i = (y * 61 + x) as usize;
                    tiled[i..i + cov.len()].copy_from_slice(cov);
                },
            );
        }
    }
    assert_eq!(whole.data(), &tiled[..]);
}

#[test]
fn curve_without_current_point_starts_a_contour() {
    let triangle = mask_of(20, 20, FillRule::NonZero, |ras| {
        ras.move_to(pp(19.0, 0.0));
        ras.line_to(pp(19.0, 19.0));
        ras.line_to(pp(0.0, 19.0));
    });
    assert!(area(&triangle) > 150.0);
    let q = mask_of(20, 20, FillRule::NonZero, |ras| {
        ras.quad_to(pp(3.0, 3.0), pp(19.0, 0.0));
        ras.line_to(pp(19.0, 19.0));
        ras.line_to(pp(0.0, 19.0));
    });
    let c = mask_of(20, 20, FillRule::NonZero, |ras| {
        ras.cubic_to(pp(3.0, 3.0), pp(5.0, 1.0), pp(19.0, 0.0));
        ras.line_to(pp(19.0, 19.0));
        ras.line_to(pp(0.0, 19.0));
    });
    assert_eq!(
        q.data(),
        triangle.data(),
        "sans point courant, la courbe = un départ"
    );
    assert_eq!(
        c.data(),
        triangle.data(),
        "sans point courant, la courbe = un départ"
    );
}

// ------------------------------------------------------- entrées hostiles

#[test]
fn hostile_curves_never_panic_nor_escape_the_clip() {
    let mut rng = Rng::from_env(0xc_a05);
    let mut ras = Rasterizer::new();
    for _ in 0..ITER / 4 {
        let (w, h) = (rng.range_i32(1, 40) as u32, rng.range_i32(1, 40) as u32);
        let mut s = Surface::new(w, h, SENTINEL).unwrap();
        let before = s.clone();
        ras.clear();
        for _ in 0..rng.range_i32(0, 6) {
            let kind = rng.below(4);
            let p: Vec<PointF> = (0..3)
                .map(|_| {
                    if rng.coin() {
                        pf(rng.hostile_i32(), rng.hostile_i32())
                    } else {
                        pf(
                            rng.range_i32(-512, (w as i32 + 2) << 8),
                            rng.range_i32(-512, (h as i32 + 2) << 8),
                        )
                    }
                })
                .collect();
            match kind {
                0 => ras.move_to(p[0]),
                1 => ras.line_to(p[0]),
                2 => ras.quad_to(p[0], p[1]),
                _ => ras.cubic_to(p[0], p[1], p[2]),
            }
        }
        let clip: PanRect = pan_near(&mut rng, w as i32, h as i32);
        let c = color(&mut rng);
        let rule = if rng.coin() {
            FillRule::NonZero
        } else {
            FillRule::EvenOdd
        };
        {
            let mut cv = s.canvas();
            cv.set_clip(clip);
            cv.fill_path(&mut ras, rule, c);
        }
        assert_untouched_outside(&s, &clip, &before, rng.seed());
    }
}

// ------------------------------------------------------ image de référence

#[test]
fn curves_match_reference() {
    // Anneau (pair-impair) et goutte : une cubique en S et une quadratique.
    let m = mask_of(32, 24, FillRule::EvenOdd, |ras| {
        circle_cubic(ras, 11.5, 12.0, 9.5);
        circle_quad(ras, 11.5, 12.0, 5.0);
        ras.move_to(pp(23.0, 2.0));
        ras.cubic_to(pp(33.0, 2.0), pp(22.0, 22.0), pp(30.5, 22.0));
        ras.quad_to(pp(22.0, 22.0), pp(23.0, 2.0));
        ras.close();
    });
    let mut img = Pnm::new(PnmKind::Gray, 32, 24);
    img.data.copy_from_slice(m.data());
    assert_reference("aa_curves", &img);
}
