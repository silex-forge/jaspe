//! Rastériseur anticrénelé par couverture exacte : images de référence,
//! propriétés et fuzzing structuré sur polygones hostiles.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::{ITER, SENTINEL, assert_untouched_outside, color, pan_near, r};
use silex_geom::{Fixed, PanRect, PointF, Rect};
use silex_raster::{FillRule, Mask, Rasterizer, Surface};
use silex_testkit::{Pnm, PnmKind, Rng, assert_reference};

/// Point en 1/256 px.
fn pf(x: i32, y: i32) -> PointF {
    PointF::new(Fixed::from_raw(x), Fixed::from_raw(y))
}

/// Point en pixels (virgule flottante de test, convertie en 24.8).
fn pp(x: f64, y: f64) -> PointF {
    pf((x * 256.0).round() as i32, (y * 256.0).round() as i32)
}

fn render(w: u32, h: u32, contours: &[impl AsRef<[PointF]>], rule: FillRule) -> Mask {
    let mut ras = Rasterizer::new();
    for c in contours {
        ras.polygon(c.as_ref());
    }
    let mut m = Mask::new(w, h).unwrap();
    m.fill_path(&mut ras, rule);
    m
}

fn to_pgm(m: &Mask) -> Pnm {
    let mut img = Pnm::new(PnmKind::Gray, m.width() as usize, m.height() as usize);
    img.data.copy_from_slice(m.data());
    img
}

fn at(m: &Mask, x: u32, y: u32) -> u8 {
    m.data()[(y * m.width() + x) as usize]
}

fn random_polygon(rng: &mut Rng, n: usize, w: f64, h: f64) -> Vec<PointF> {
    (0..n)
        .map(|_| {
            pf(
                rng.range_i32(0, (w * 256.0) as i32),
                rng.range_i32(0, (h * 256.0) as i32),
            )
        })
        .collect()
}

/// Polygone convexe : points pris sur une ellipse, dans l'ordre des angles.
fn random_convex(rng: &mut Rng, cx: f64, cy: f64, rad: f64) -> Vec<PointF> {
    let n = rng.range_i32(3, 12) as usize;
    let mut angles: Vec<f64> = (0..n)
        .map(|_| f64::from(rng.range_i32(0, 359_999)) / 360_000.0 * std::f64::consts::TAU)
        .collect();
    angles.sort_by(f64::total_cmp);
    angles
        .iter()
        .map(|a| pp(cx + rad * a.cos(), cy + rad * a.sin()))
        .collect()
}

// ---------------------------------------------------------------- cas exacts

#[test]
fn grid_aligned_square_is_exact() {
    for rule in [FillRule::NonZero, FillRule::EvenOdd] {
        let m = render(
            8,
            8,
            &[vec![pp(2., 2.), pp(6., 2.), pp(6., 5.), pp(2., 5.)]],
            rule,
        );
        for y in 0..8 {
            for x in 0..8 {
                let inside = (2..6).contains(&x) && (2..5).contains(&y);
                assert_eq!(at(&m, x, y), if inside { 255 } else { 0 }, "({x}, {y})");
            }
        }
    }
}

#[test]
fn half_pixel_edges_give_half_coverage() {
    let m = render(
        6,
        3,
        &[vec![pp(1.5, 0.), pp(4.5, 0.), pp(4.5, 3.), pp(1.5, 3.)]],
        FillRule::NonZero,
    );
    let row: Vec<u8> = (0..6).map(|x| at(&m, x, 1)).collect();
    assert_eq!(row, [0, 128, 255, 255, 128, 0]);
}

#[test]
fn orientation_does_not_matter() {
    let mut rng = Rng::from_env(0x7a5_1001);
    for _ in 0..ITER / 20 + 1 {
        let p = random_polygon(&mut rng, 7, 20., 14.);
        let rev: Vec<PointF> = p.iter().rev().copied().collect();
        for rule in [FillRule::NonZero, FillRule::EvenOdd] {
            assert_eq!(
                render(20, 14, &[&p], rule),
                render(20, 14, &[&rev], rule),
                "graine {:#x}",
                rng.seed()
            );
        }
    }
}

// ---------------------------------------------------------------- références

/// Triangle et étoile à cinq branches (auto-intersection) : non-zéro remplit
/// le pentagone central, pair-impair le laisse vide. Images relues à l'œil.
#[test]
fn polygons_match_reference() {
    let tri = vec![pp(1.3, 1.0), pp(14.6, 4.2), pp(5.1, 14.7)];
    assert_reference(
        "aa_triangle",
        &to_pgm(&render(16, 16, &[tri], FillRule::NonZero)),
    );
    let star: Vec<PointF> = (0..5)
        .map(|i| {
            let a = -std::f64::consts::FRAC_PI_2 + f64::from(i * 2) * std::f64::consts::TAU / 5.0;
            pp(12.0 + 11.0 * a.cos(), 12.5 + 11.0 * a.sin())
        })
        .collect();
    assert_reference(
        "aa_star_nonzero",
        &to_pgm(&render(24, 24, &[&star], FillRule::NonZero)),
    );
    assert_reference(
        "aa_star_evenodd",
        &to_pgm(&render(24, 24, &[star], FillRule::EvenOdd)),
    );
}

// ---------------------------------------------------------------- propriétés

/// Somme des couvertures = aire × 255, à un demi-niveau près par pixel de
/// bord (arrondi de chaque pixel) plus l'imprécision de 1/256 px des
/// sommets.
#[test]
fn coverage_sum_matches_polygon_area() {
    let mut rng = Rng::from_env(0x7a5_1002);
    for _ in 0..ITER / 10 {
        let radius = f64::from(rng.range_i32(2, 10));
        let poly = random_convex(&mut rng, 16.0, 12.0, radius);
        let m = render(32, 24, &[&poly], FillRule::NonZero);
        let mut twice_area: i64 = 0;
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            twice_area += i64::from(a.x.raw()) * i64::from(b.y.raw())
                - i64::from(b.x.raw()) * i64::from(a.y.raw());
        }
        let area = (twice_area.abs() as f64) / 2.0 / 65536.0;
        let sum: f64 = m.data().iter().map(|&v| f64::from(v)).sum::<f64>() / 255.0;
        let edge_px = m.data().iter().filter(|&&v| v != 0 && v != 255).count() as f64;
        assert!(
            (sum - area).abs() <= edge_px * 0.6 / 255.0 + 0.05,
            "aire {area}, somme {sum}, graine {:#x}",
            rng.seed()
        );
    }
}

/// Pavage d'un rectangle par une grille déformée (sommets partagés) : en un
/// seul chemin, chaque pixel intérieur vaut exactement 255 (les arêtes
/// partagées s'annulent) ; rendues séparément, les tuiles somment à 255 à
/// l'arrondi près.
#[test]
fn tiling_covers_every_pixel_exactly_once() {
    let mut rng = Rng::from_env(0x7a5_1003);
    for _ in 0..ITER / 100 + 2 {
        let (nx, ny, cell) = (4usize, 3usize, 6 * 256);
        let mut v = vec![vec![pf(0, 0); nx + 1]; ny + 1];
        for (j, row) in v.iter_mut().enumerate() {
            for (i, p) in row.iter_mut().enumerate() {
                let jitter = |rng: &mut Rng, k: usize, n: usize| {
                    if k == 0 || k == n {
                        0
                    } else {
                        rng.range_i32(-500, 500)
                    }
                };
                *p = pf(
                    2 * 256 + i as i32 * cell + jitter(&mut rng, i, nx),
                    2 * 256 + j as i32 * cell + jitter(&mut rng, j, ny),
                );
            }
        }
        let tiles: Vec<Vec<PointF>> = (0..ny)
            .flat_map(|j| (0..nx).map(move |i| (i, j)))
            .map(|(i, j)| vec![v[j][i], v[j][i + 1], v[j + 1][i + 1], v[j + 1][i]])
            .collect();
        let whole = render(30, 24, &tiles, FillRule::NonZero);
        let sep: Vec<Mask> = tiles
            .iter()
            .map(|t| render(30, 24, &[&t], FillRule::NonZero))
            .collect();
        for y in 0..24 {
            for x in 0..30 {
                let inside = (2..26).contains(&x) && (2..20).contains(&y);
                assert_eq!(
                    at(&whole, x, y),
                    if inside { 255 } else { 0 },
                    "({x}, {y}), graine {:#x}",
                    rng.seed()
                );
                let touching = sep.iter().filter(|m| at(m, x, y) != 0).count() as i32;
                let sum: i32 = sep.iter().map(|m| i32::from(at(m, x, y))).sum();
                if inside {
                    assert!(
                        (sum - 255).abs() <= touching,
                        "({x}, {y}) somme {sum}, graine {:#x}",
                        rng.seed()
                    );
                }
            }
        }
    }
}

#[test]
fn integer_translation_is_exact() {
    let mut rng = Rng::from_env(0x7a5_1004);
    for _ in 0..ITER / 20 + 1 {
        let p = random_polygon(&mut rng, 6, 12., 10.);
        let (dx, dy) = (rng.range_i32(0, 10), rng.range_i32(0, 8));
        let q: Vec<PointF> = p
            .iter()
            .map(|a| a.offset(Fixed::from_int(dx), Fixed::from_int(dy)))
            .collect();
        let rule = if rng.coin() {
            FillRule::NonZero
        } else {
            FillRule::EvenOdd
        };
        let (a, b) = (render(24, 20, &[p], rule), render(24, 20, &[q], rule));
        for y in 0..20 {
            for x in 0..24 {
                let want = if x >= dx as u32 && y >= dy as u32 {
                    at(&a, x - dx as u32, y - dy as u32)
                } else {
                    0
                };
                assert_eq!(at(&b, x, y), want, "({x}, {y}), graine {:#x}", rng.seed());
            }
        }
    }
}

/// Miroir horizontal : même image retournée, à deux unités près par arête
/// qui traverse le pixel. Les intersections sont arrondies vers −∞ (à
/// 1/256 px près), ce qui devient +∞ dans l'image miroir : l'écart d'aire
/// atteint 2/256 de pixel par arête.
#[test]
fn horizontal_mirror_is_symmetric() {
    let mut rng = Rng::from_env(0x7a5_1005);
    for _ in 0..ITER / 20 + 1 {
        // Triangles : au plus deux arêtes par pixel hors des sommets.
        let p = random_polygon(&mut rng, 3, 20., 12.);
        let q: Vec<PointF> = p
            .iter()
            .map(|a| pf(20 * 256 - a.x.raw(), a.y.raw()))
            .collect();
        let (a, b) = (
            render(20, 12, &[p], FillRule::NonZero),
            render(20, 12, &[q], FillRule::NonZero),
        );
        for y in 0..12 {
            for x in 0..20 {
                let (u, v) = (at(&a, x, y), at(&b, 19 - x, y));
                assert!(
                    u.abs_diff(v) <= 6,
                    "({x}, {y}) {u} ≠ {v}, graine {:#x}",
                    rng.seed()
                );
            }
        }
    }
}

/// Un rectangle qui grandit ne perd de couverture nulle part.
#[test]
fn coverage_is_monotonic_in_the_shape() {
    let mut rng = Rng::from_env(0x7a5_1006);
    for _ in 0..ITER / 20 + 1 {
        let x0 = rng.range_i32(0, 2000);
        let y0 = rng.range_i32(0, 1500);
        let x1 = x0 + rng.range_i32(0, 2000);
        let y1 = y0 + rng.range_i32(0, 1500);
        let rect = |x0, y0, x1, y1| vec![pf(x0, y0), pf(x1, y0), pf(x1, y1), pf(x0, y1)];
        let g = rng.range_i32(0, 300);
        let small = render(20, 16, &[rect(x0, y0, x1, y1)], FillRule::NonZero);
        let big = render(
            20,
            16,
            &[rect(x0 - g, y0 - g, x1 + g, y1 + g)],
            FillRule::NonZero,
        );
        for (s, b) in small.data().iter().zip(big.data()) {
            assert!(s <= b, "graine {:#x}", rng.seed());
        }
    }
}

/// Rendu par tuiles = rendu entier, octet pour octet.
#[test]
fn tiled_render_equals_whole_render() {
    let mut rng = Rng::from_env(0x7a5_1007);
    for _ in 0..ITER / 20 + 1 {
        let p = random_polygon(&mut rng, 8, 40., 30.);
        let rule = if rng.coin() {
            FillRule::NonZero
        } else {
            FillRule::EvenOdd
        };
        let c = color(&mut rng);
        let mut ras = Rasterizer::new();
        ras.polygon(&p);
        let mut whole = Surface::new(36, 26, SENTINEL).unwrap();
        whole.canvas().fill_path(&mut ras, rule, c);
        let mut tiled = Surface::new(36, 26, SENTINEL).unwrap();
        let (tw, th) = (rng.range_i32(1, 16), rng.range_i32(1, 16));
        let mut cv = tiled.canvas();
        for ty in (0..26).step_by(th as usize) {
            for tx in (0..36).step_by(tw as usize) {
                cv.set_clip(PanRect::plain(r(tx, ty, tx + tw, ty + th)));
                ras.clear();
                ras.polygon(&p);
                cv.fill_path(&mut ras, rule, c);
            }
        }
        assert_eq!(tiled, whole, "graine {:#x}", rng.seed());
    }
}

#[test]
fn fill_path_respects_pan_clip() {
    let mut rng = Rng::from_env(0x7a5_1008);
    for _ in 0..ITER / 20 + 1 {
        let clip = pan_near(&mut rng, 24, 16);
        let mut ras = Rasterizer::new();
        ras.polygon(&random_polygon(&mut rng, 5, 30., 20.));
        let mut s = Surface::new(24, 16, SENTINEL).unwrap();
        let before = s.clone();
        let mut cv = s.canvas();
        cv.set_clip(clip);
        cv.fill_path(&mut ras, FillRule::NonZero, color(&mut rng));
        assert_untouched_outside(&s, &clip, &before, rng.seed());
    }
}

// ---------------------------------------------------------------- hostiles

fn hostile_point(rng: &mut Rng) -> PointF {
    match rng.below(3) {
        0 => pf(rng.hostile_i32(), rng.hostile_i32()),
        1 => pf(rng.range_i32(-4000, 12000), rng.hostile_i32()),
        _ => pf(rng.range_i32(-4000, 12000), rng.range_i32(-4000, 9000)),
    }
}

/// Polygones hostiles : coordonnées extrêmes, sommets confondus, arêtes
/// horizontales ou verticales, auto-intersections, contours ouverts, beaucoup
/// de sommets. Jamais de panique (tests avec vérification de débordement),
/// rien hors du rognage, couvertures valides.
#[test]
fn hostile_polygons_never_panic_nor_escape_the_clip() {
    let mut rng = Rng::from_env(0x7a5_1009);
    let mut ras = Rasterizer::new();
    for _ in 0..ITER {
        ras.clear();
        for _ in 0..rng.range_i32(0, 3) {
            let n = rng.range_i32(0, 40);
            let first = hostile_point(&mut rng);
            ras.move_to(first);
            for _ in 0..n {
                let p = match rng.below(4) {
                    0 => first,
                    _ => hostile_point(&mut rng),
                };
                ras.line_to(p);
            }
            if rng.coin() {
                ras.close();
            }
        }
        let clip = if rng.coin() {
            PanRect::new(common::hostile_rect(&mut rng), rng.next_u32())
        } else {
            pan_near(&mut rng, 32, 24)
        };
        let mut s = Surface::new(32, 24, SENTINEL).unwrap();
        let before = s.clone();
        {
            let mut cv = s.canvas();
            cv.set_clip(clip);
            let rule = if rng.coin() {
                FillRule::NonZero
            } else {
                FillRule::EvenOdd
            };
            cv.fill_path(&mut ras, rule, color(&mut rng));
        }
        assert_untouched_outside(&s, &clip, &before, rng.seed());
        let mut m = Mask::new(9, 7).unwrap();
        m.fill_path(&mut ras, FillRule::NonZero);
    }
}

/// Un chemin entièrement hors de la surface n'écrit rien ; un chemin qui la
/// couvre largement la remplit entièrement.
#[test]
fn far_away_and_huge_paths() {
    let mut ras = Rasterizer::new();
    ras.polygon(&[pp(-1e6, -1e6), pp(-1e6 + 5., -1e6), pp(-1e6, -1e6 + 5.)]);
    let mut m = Mask::new(8, 8).unwrap();
    m.fill_path(&mut ras, FillRule::NonZero);
    assert!(m.data().iter().all(|&v| v == 0));
    ras.clear();
    ras.polygon(&[
        pf(i32::MIN, i32::MIN),
        pf(i32::MAX, i32::MIN),
        pf(i32::MAX, i32::MAX),
        pf(i32::MIN, i32::MAX),
    ]);
    m.fill_path(&mut ras, FillRule::NonZero);
    assert!(m.data().iter().all(|&v| v == 255));
    // Le chemin reste après un rendu (on le rend tuile par tuile) ; le
    // masque est remplacé, pas accumulé.
    m.fill_path(&mut ras, FillRule::NonZero);
    assert!(m.data().iter().all(|&v| v == 255));
    ras.clear();
    m.fill_path(&mut ras, FillRule::NonZero);
    assert!(m.data().iter().all(|&v| v == 0));
    let _ = Rect::EMPTY;
}
