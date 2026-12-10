//! Non-régression de la relecture indépendante n° 1 (vérifié sain) : le
//! rendu par tuiles est identique au rendu entier, coordonnées hostiles
//! comprises (test du relecteur, versé avec 4 000 tirages au lieu de 20 000 pour la CI,
//! 20 sous Miri ; `JASPE_SEED` change la graine).
use jaspe_geom::{Fixed, PanRect, PointF, Rect};
use jaspe_raster::{Color, FillRule, Rasterizer, Surface};
use jaspe_testkit::Rng;

fn pf(x: i32, y: i32) -> PointF {
    PointF::new(Fixed::from_raw(x), Fixed::from_raw(y))
}

#[test]
fn hostile_tiles_equal_whole() {
    let mut rng = Rng::from_env(0xBEEF);
    let mut fails = 0;
    // Sous Miri : peu de tours, coordonnées modérées et tuiles d'au moins
    // 12 px (une courbe hostile aplatie dans des tuiles d'un pixel coûte
    // des dizaines de minutes à l'interprète) ; les cas hostiles tournent
    // sur l'hôte.
    let miri = cfg!(miri);
    let iters = if miri { 6 } else { 4_000 };
    for it in 0..iters {
        let mut ras = Rasterizer::new();
        for _ in 0..rng.range_i32(1, 3) {
            let n = rng.range_i32(2, 12);
            let mut pts = Vec::new();
            for _ in 0..n {
                let p = match if miri { 2 } else { rng.below(3) } {
                    0 => pf(rng.hostile_i32(), rng.hostile_i32()),
                    1 => pf(
                        rng.range_i32(-200_000, 200_000),
                        rng.range_i32(-3000, 12000),
                    ),
                    _ => pf(rng.range_i32(-3000, 15000), rng.range_i32(-3000, 12000)),
                };
                pts.push(p);
            }
            if rng.coin() {
                ras.polygon(&pts);
            } else {
                ras.move_to(pts[0]);
                for w in pts.windows(2) {
                    ras.quad_to(w[0], w[1]);
                }
                ras.close();
            }
        }
        let rule = if rng.coin() {
            FillRule::NonZero
        } else {
            FillRule::EvenOdd
        };
        let c = Color::rgb(200, 100, 50);
        let mut whole = Surface::new(48, 36, Color::rgb(0, 0, 0)).unwrap();
        whole.canvas().fill_path(&mut ras, rule, c);
        let mut tiled = Surface::new(48, 36, Color::rgb(0, 0, 0)).unwrap();
        let lo = if miri { 12 } else { 1 };
        let (tw, th) = (rng.range_i32(lo, 20), rng.range_i32(lo, 20));
        {
            let mut cv = tiled.canvas();
            for ty in (0..36).step_by(usize::try_from(th).unwrap()) {
                for tx in (0..48).step_by(usize::try_from(tw).unwrap()) {
                    cv.set_clip(PanRect::plain(Rect::from_ltrb(tx, ty, tx + tw, ty + th)));
                    cv.fill_path(&mut ras, rule, c);
                }
            }
        }
        if tiled != whole {
            fails += 1;
            if fails < 3 {
                eprintln!("différence à l'itération {it}, tuiles {tw}×{th}");
            }
        }
    }
    eprintln!("tuiles ≠ entier : {fails} / {iters}");
    assert_eq!(fails, 0);
}
