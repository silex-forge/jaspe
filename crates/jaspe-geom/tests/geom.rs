//! Tests de `jaspe-geom` : cas nommés, propriétés sur entrées aléatoires
//! et hostiles (graine affichée en cas d'échec, `JASPE_SEED` pour rejouer).
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use jaspe_geom::{Fixed, PanRect, Point, PointF, Rect, Region, Scale, Size, Span};
use jaspe_testkit::Rng;

const ITER: usize = if cfg!(miri) { 40 } else { 4000 };

fn r(x0: i32, y0: i32, x1: i32, y1: i32) -> Rect {
    Rect::from_ltrb(x0, y0, x1, y1)
}

fn small_rect(rng: &mut Rng) -> Rect {
    let x = rng.range_i32(-20, 20);
    let y = rng.range_i32(-20, 20);
    r(x, y, x + rng.range_i32(0, 15), y + rng.range_i32(0, 15))
}

fn hostile_rect(rng: &mut Rng) -> Rect {
    r(
        rng.hostile_i32(),
        rng.hostile_i32(),
        rng.hostile_i32(),
        rng.hostile_i32(),
    )
}

// ---------------------------------------------------------------- Rect

#[test]
fn what_remains_without_a_hole_is_exact_and_disjoint() {
    let mut rng = Rng::from_env(0x6e0_0860);
    for _ in 0..ITER {
        let (a, hole) = (small_rect(&mut rng), small_rect(&mut rng));
        let parts = a.without(&hole);
        for y in a.y0() - 1..=a.y1() {
            for x in a.x0() - 1..=a.x1() {
                let p = Point::new(x, y);
                let n = parts.iter().filter(|r| r.contains(p)).count();
                let want = usize::from(a.contains(p) && !hole.contains(p));
                assert_eq!(n, want, "{a:?} sans {hole:?} en {p:?}");
            }
        }
        // Bornes hostiles : ni débordement, ni morceau hors du rectangle.
        let (a, hole) = (hostile_rect(&mut rng), hostile_rect(&mut rng));
        for part in a.without(&hole) {
            assert!(part.is_empty() || part.intersect(&a) == part);
            assert!(!part.intersects(&hole));
        }
    }
}

#[test]
fn empty_rects_are_canonical() {
    assert!(Rect::EMPTY.is_empty());
    assert_eq!(r(5, 5, 5, 10), Rect::EMPTY);
    assert_eq!(r(5, 5, 2, 10), Rect::EMPTY);
    assert_eq!(r(0, 0, 3, 3).intersect(&r(3, 0, 6, 3)), Rect::EMPTY);
    assert_eq!(r(0, 0, 4, 4).inset(2), Rect::EMPTY);
    assert_eq!(r(0, 0, 4, 4).inset(3), Rect::EMPTY);
}

#[test]
fn rect_accessors() {
    let a = Rect::from_origin_size(Point::new(-3, 4), Size::new(10, 5));
    assert_eq!((a.x0(), a.y0(), a.x1(), a.y1()), (-3, 4, 7, 9));
    assert_eq!((a.width(), a.height(), a.area()), (10, 5, 50));
    assert_eq!(a.origin(), Point::new(-3, 4));
    assert_eq!(a.size(), Size::new(10, 5));
    assert!(a.contains(Point::new(-3, 4)));
    assert!(a.contains(Point::new(6, 8)));
    assert!(!a.contains(Point::new(7, 8)));
    assert!(!a.contains(Point::new(6, 9)));
}

#[test]
fn intersection_and_union() {
    let a = r(0, 0, 10, 10);
    let b = r(5, -5, 15, 5);
    assert_eq!(a.intersect(&b), r(5, 0, 10, 5));
    assert!(a.intersects(&b));
    assert_eq!(a.union(&b), r(0, -5, 15, 10));
    assert_eq!(a.union(&Rect::EMPTY), a);
    assert_eq!(Rect::EMPTY.union(&a), a);
    assert!(!a.intersects(&r(10, 0, 20, 10)));
    assert!(a.contains_rect(&r(2, 2, 3, 3)));
    assert!(a.contains_rect(&Rect::EMPTY));
    assert!(!a.contains_rect(&b));
}

#[test]
fn intersection_union_properties() {
    let mut rng = Rng::from_env(0x6e0_0001);
    for _ in 0..ITER {
        let (a, b) = (small_rect(&mut rng), small_rect(&mut rng));
        let i = a.intersect(&b);
        let u = a.union(&b);
        assert_eq!(i, b.intersect(&a), "graine {:#x}", rng.seed());
        assert_eq!(u, b.union(&a), "graine {:#x}", rng.seed());
        assert!(a.contains_rect(&i) && b.contains_rect(&i));
        assert!(u.contains_rect(&a) && u.contains_rect(&b));
        for _ in 0..8 {
            let p = Point::new(rng.range_i32(-25, 40), rng.range_i32(-25, 40));
            assert_eq!(
                i.contains(p),
                a.contains(p) && b.contains(p),
                "graine {:#x}",
                rng.seed()
            );
        }
    }
}

#[test]
fn hostile_rect_operations_never_panic() {
    let mut rng = Rng::from_env(0x6e0_0002);
    for _ in 0..ITER {
        let a = hostile_rect(&mut rng);
        let b = hostile_rect(&mut rng);
        let d = rng.hostile_i32();
        let _ = (a.width(), a.height(), a.area());
        let i = a.intersect(&b);
        let u = a.union(&b);
        assert!(i.is_empty() || (i.x0() < i.x1() && i.y0() < i.y1()));
        assert!(u.is_empty() || (u.x0() < u.x1() && u.y0() < u.y1()));
        let t = a.translate(d, rng.hostile_i32());
        assert!(t.is_empty() || (t.x0() < t.x1() && t.y0() < t.y1()));
        let _ = a.inset(d);
        let _ = a.mirror_x(&b);
        let _ = Rect::from_origin_size(
            Point::new(rng.hostile_i32(), rng.hostile_i32()),
            Size::new(rng.next_u32(), rng.next_u32()),
        );
        let _ = a.contains(Point::new(rng.hostile_i32(), rng.hostile_i32()));
        let _ = Scale::new(2).unwrap().rect(&a);
    }
}

#[test]
fn translation_saturates_instead_of_overflowing() {
    let a = r(i32::MAX - 4, 0, i32::MAX, 3);
    assert_eq!(a.translate(10, 0), Rect::EMPTY);
    assert_eq!(a.translate(2, 1), r(i32::MAX - 2, 1, i32::MAX, 4));
    let full = r(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
    assert_eq!(full.width(), u32::MAX);
    assert_eq!(full.area(), u64::from(u32::MAX) * u64::from(u32::MAX));
}

#[test]
fn inset_shrinks_and_grows() {
    assert_eq!(r(0, 0, 10, 8).inset(1), r(1, 1, 9, 7));
    assert_eq!(r(0, 0, 10, 8).inset(-2), r(-2, -2, 12, 10));
}

#[test]
fn mirror_is_an_involution_inside_its_container() {
    let c = r(0, 0, 100, 50);
    assert_eq!(r(10, 5, 30, 9).mirror_x(&c), r(70, 5, 90, 9));
    let mut rng = Rng::from_env(0x6e0_0003);
    for _ in 0..ITER {
        let c = small_rect(&mut rng);
        let a = small_rect(&mut rng).intersect(&c);
        let m = a.mirror_x(&c);
        assert!(c.contains_rect(&m), "graine {:#x}", rng.seed());
        assert_eq!(m.mirror_x(&c), a, "graine {:#x}", rng.seed());
        assert_eq!((m.width(), m.height()), (a.width(), a.height()));
    }
}

// ---------------------------------------------------------------- Point, Size

#[test]
fn point_offset_saturates() {
    assert_eq!(Point::new(1, 2).offset(3, -4), Point::new(4, -2));
    assert_eq!(
        Point::new(i32::MAX, i32::MIN).offset(1, -1),
        Point::new(i32::MAX, i32::MIN)
    );
    assert_eq!(Size::new(3, 4).area(), 12);
    assert!(Size::new(0, 4).is_empty());
}

// ---------------------------------------------------------------- Fixed

#[test]
fn fixed_is_24_8() {
    assert_eq!(Fixed::ONE.raw(), 256);
    assert_eq!(Fixed::from_int(3).raw(), 768);
    assert_eq!(Fixed::from_raw(-1).floor(), -1);
    assert_eq!(Fixed::from_raw(-1).ceil(), 0);
    assert_eq!(Fixed::from_raw(-1).frac(), 255);
    assert_eq!(Fixed::from_raw(513).floor(), 2);
    assert_eq!(Fixed::from_raw(513).ceil(), 3);
    assert_eq!(Fixed::from_raw(512).ceil(), 2);
    assert_eq!(
        Fixed::from_raw(384).mul(Fixed::from_int(2)),
        Fixed::from_int(3)
    );
    assert_eq!(Fixed::from_int(i32::MAX), Fixed::MAX);
    assert_eq!(Fixed::from_int(i32::MIN), Fixed::MIN);
    assert_eq!(Fixed::MAX.saturating_add(Fixed::ONE), Fixed::MAX);
    assert_eq!(Fixed::MIN.saturating_sub(Fixed::ONE), Fixed::MIN);
    assert_eq!(Fixed::MAX.mul(Fixed::MAX), Fixed::MAX);
    assert_eq!(Fixed::MIN.mul(Fixed::MAX), Fixed::MIN);
    assert_eq!(Fixed::from_ratio(1, 3).raw(), 85);
    // Arrondi vers −∞, pas vers zéro.
    assert_eq!(Fixed::from_ratio(-1, 3).raw(), -86);
    assert_eq!(Fixed::from_ratio(1, -3).raw(), -86);
    assert_eq!(Fixed::from_ratio(7, 0), Fixed::MAX);
    assert_eq!(Fixed::from_ratio(-7, 0), Fixed::MIN);
    let p = PointF::from_point(Point::new(2, -1));
    assert_eq!((p.x.raw(), p.y.raw()), (512, -256));
    assert_eq!(
        p.offset(Fixed::ONE, Fixed::ONE),
        PointF::new(Fixed::from_int(3), Fixed::ZERO)
    );
}

#[test]
fn fixed_floor_ceil_bracket_the_value() {
    let mut rng = Rng::from_env(0x6e0_0004);
    for _ in 0..ITER {
        let f = Fixed::from_raw(rng.hostile_i32());
        let raw = i64::from(f.raw());
        assert!(i64::from(f.floor()) * 256 <= raw);
        assert!(i64::from(f.ceil()) * 256 >= raw);
        assert!(i64::from(f.ceil()) - i64::from(f.floor()) <= 1);
        assert_eq!(i64::from(f.floor()) * 256 + i64::from(f.frac()), raw);
        let _ = f.mul(Fixed::from_raw(rng.hostile_i32()));
        let _ = Fixed::from_ratio(rng.hostile_i32(), rng.hostile_i32());
    }
}

// ---------------------------------------------------------------- Span, PanRect

#[test]
fn span_minus_gives_up_to_two_pieces() {
    let s = Span::new(0, 10).unwrap();
    assert_eq!(
        s.minus(&Span::new(3, 5).unwrap()),
        [Span::new(0, 3), Span::new(5, 10)]
    );
    assert_eq!(
        s.minus(&Span::new(-2, 4).unwrap()),
        [None, Span::new(4, 10)]
    );
    assert_eq!(s.minus(&Span::new(-2, 40).unwrap()), [None, None]);
    assert_eq!(
        s.minus(&Span::new(20, 40).unwrap()),
        [Span::new(0, 10), None]
    );
    assert_eq!(Span::new(4, 4), None);
    assert_eq!(s.intersect(&Span::new(8, 12).unwrap()), Span::new(8, 10));
    assert_eq!(s.len(), 10);
}

/// Les rangées d'un pan de 4 sur un 12 × 10 : l'escalier exact de la charte
/// (4.2) — la rangée `y < p` commence à `x0 + (p - y)`.
#[test]
fn pan_stairs_match_reference() {
    let pr = PanRect::new(r(0, 0, 12, 10), 4);
    let rows: Vec<(i32, i32)> = (0..10)
        .map(|y| pr.row_span(y).map(|s| (s.x0, s.x1)).unwrap())
        .collect();
    assert_eq!(
        rows,
        [
            (4, 8),
            (3, 9),
            (2, 10),
            (1, 11),
            (0, 12),
            (0, 12),
            (1, 11),
            (2, 10),
            (3, 9),
            (4, 8)
        ]
    );
    assert_eq!(pr.row_span(-1), None);
    assert_eq!(pr.row_span(10), None);
}

#[test]
fn pan_removes_p_p_plus_1_over_2_pixels_per_corner() {
    for p in [0u32, 1, 2, 4, 6, 12] {
        let rect = r(-7, 3, 33, 43);
        let pr = PanRect::new(rect, p);
        let mut covered = 0u64;
        for y in rect.y0()..rect.y1() {
            if let Some(s) = pr.row_span(y) {
                covered += u64::from(s.len());
            }
        }
        let p = u64::from(p);
        assert_eq!(rect.area() - covered, 4 * p * (p + 1) / 2, "pan {p}");
    }
}

#[test]
fn oversized_pan_is_clamped_to_half_the_short_side() {
    let pr = PanRect::new(r(0, 0, 10, 4), 99);
    assert_eq!(pr.effective_pan(), 2);
    assert_eq!(pr.row_span(0), Span::new(2, 8));
    assert_eq!(pr.row_span(1), Span::new(1, 9));
    // Un rectangle de 1 px de haut ne peut pas porter de pan.
    assert_eq!(
        PanRect::new(r(0, 0, 10, 1), 6).row_span(0),
        Span::new(0, 10)
    );
}

#[test]
fn pan_rect_contains_agrees_with_row_spans() {
    let pr = PanRect::new(r(2, 2, 14, 11), 3);
    for y in 0..14 {
        for x in 0..16 {
            let by_span = pr.row_span(y).is_some_and(|s| s.x0 <= x && x < s.x1);
            assert_eq!(pr.contains(Point::new(x, y)), by_span, "({x}, {y})");
        }
    }
}

#[test]
fn ring_inner_pan_keeps_a_diagonal_of_the_stroke_width() {
    let outer = PanRect::new(r(0, 0, 20, 20), 6);
    let inner = outer.inset(2);
    assert_eq!(inner.rect, r(2, 2, 18, 18));
    assert_eq!(inner.pan, 4);
    assert_eq!(PanRect::new(r(0, 0, 20, 20), 1).inset(2).pan, 0);
}

#[test]
fn hostile_pan_rects_never_panic() {
    let mut rng = Rng::from_env(0x6e0_0005);
    for _ in 0..ITER {
        let pr = PanRect::new(hostile_rect(&mut rng), rng.next_u32());
        for _ in 0..4 {
            let y = rng.hostile_i32();
            if let Some(s) = pr.row_span(y) {
                assert!(s.x0 < s.x1);
                assert!(pr.rect.x0() <= s.x0 && s.x1 <= pr.rect.x1());
            }
        }
        let _ = pr.inset(rng.hostile_i32());
        let _ = pr.translate(rng.hostile_i32(), rng.hostile_i32());
        let _ = pr.contains(Point::new(rng.hostile_i32(), rng.hostile_i32()));
    }
}

// ---------------------------------------------------------------- Scale

#[test]
fn scale_is_an_integer_factor() {
    assert!(Scale::new(0).is_none());
    assert!(Scale::new(9).is_none());
    let s2 = Scale::new(2).unwrap();
    assert_eq!(s2.units(Size::new(9, 7)), Size::new(4, 3));
    assert_eq!(
        Scale::new(3).unwrap().units(Size::new(9, 8)),
        Size::new(3, 2)
    );
    assert_eq!(Scale::ONE.units(Size::new(9, 7)), Size::new(9, 7));
    assert_eq!(
        Scale::new(8).unwrap().units(Size::new(7, 0)),
        Size::new(0, 0)
    );
    assert_eq!(s2.factor(), 2);
    assert_eq!(s2.rect(&r(1, -2, 3, 4)), r(2, -4, 6, 8));
    assert_eq!(s2.point(Point::new(3, -1)), Point::new(6, -2));
    assert_eq!(s2.size(Size::new(3, 7)), Size::new(6, 14));
    assert_eq!(s2.length(6), 12);
    assert_eq!(s2.pan_rect(&PanRect::new(r(0, 0, 10, 10), 2)).pan, 4);
    assert_eq!(
        s2.point(Point::new(i32::MAX, i32::MIN)),
        Point::new(i32::MAX, i32::MIN)
    );
    assert_eq!(s2.length(u32::MAX), u32::MAX);
}

// ---------------------------------------------------------------- Region

#[test]
fn region_ignores_empty_and_contained_rects() {
    let mut reg = Region::new();
    assert!(reg.is_empty());
    reg.add(Rect::EMPTY);
    assert!(reg.is_empty());
    reg.add(r(0, 0, 10, 10));
    reg.add(r(2, 2, 5, 5));
    assert_eq!(reg.rects(), &[r(0, 0, 10, 10)]);
    reg.add(r(-5, -5, 20, 20));
    assert_eq!(reg.rects(), &[r(-5, -5, 20, 20)]);
    reg.clear();
    assert!(reg.is_empty());
}

#[test]
fn region_merges_adjacent_rects_without_waste() {
    let mut reg = Region::new();
    reg.add(r(0, 0, 10, 10));
    reg.add(r(10, 0, 20, 10));
    assert_eq!(reg.rects(), &[r(0, 0, 20, 10)]);
    reg.add(r(100, 100, 110, 110));
    assert_eq!(reg.len(), 2);
    assert_eq!(reg.bounds(), r(0, 0, 110, 110));
}

#[test]
fn region_stays_bounded_and_covers_everything_added() {
    let mut rng = Rng::from_env(0x6e0_0006);
    for _ in 0..ITER / 20 {
        let mut reg = Region::new();
        let mut added: Vec<Rect> = Vec::new();
        let mut bounds = Rect::EMPTY;
        for _ in 0..rng.range_i32(1, 60) {
            let x = rng.range_i32(0, 300);
            let y = rng.range_i32(0, 300);
            let a = r(x, y, x + rng.range_i32(0, 30), y + rng.range_i32(0, 30));
            reg.add(a);
            added.push(a);
            bounds = bounds.union(&a);
            assert!(reg.len() <= Region::MAX_RECTS, "graine {:#x}", rng.seed());
            assert!(reg.rects().iter().all(|q| !q.is_empty()));
        }
        assert_eq!(reg.bounds(), bounds, "graine {:#x}", rng.seed());
        for a in &added {
            for _ in 0..4 {
                if a.is_empty() {
                    break;
                }
                let p = Point::new(
                    rng.range_i32(a.x0(), a.x1() - 1),
                    rng.range_i32(a.y0(), a.y1() - 1),
                );
                assert!(reg.contains(p), "graine {:#x}, {p:?} perdu", rng.seed());
            }
        }
    }
}

#[test]
fn region_clip_and_translate() {
    let mut reg = Region::new();
    reg.add(r(0, 0, 10, 10));
    reg.add(r(50, 50, 60, 60));
    reg.clip(&r(5, 5, 55, 55));
    assert_eq!(reg.rects(), &[r(5, 5, 10, 10), r(50, 50, 55, 55)]);
    reg.translate(1, -1);
    assert_eq!(reg.rects(), &[r(6, 4, 11, 9), r(51, 49, 56, 54)]);
    reg.clip(&r(0, 0, 1, 1));
    assert!(reg.is_empty());
}

#[test]
fn hostile_region_never_panics() {
    let mut rng = Rng::from_env(0x6e0_0007);
    for _ in 0..ITER / 10 {
        let mut reg = Region::new();
        for _ in 0..40 {
            reg.add(hostile_rect(&mut rng));
            assert!(reg.len() <= Region::MAX_RECTS);
        }
        reg.translate(rng.hostile_i32(), rng.hostile_i32());
        reg.clip(&hostile_rect(&mut rng));
        let _ = reg.bounds();
    }
}

/// `cover` rend le plus petit rectangle en unités qui contient les pixels
/// demandés, coordonnées négatives comprises.
#[test]
fn cover_is_the_smallest_logical_rect_around_the_pixels() {
    let mut rng = Rng::from_env(0x6e0_0008);
    for k in 1..=3 {
        let scale = Scale::new(k).unwrap();
        for _ in 0..ITER / 100 {
            let (x, y) = (rng.range_i32(-500, 500), rng.range_i32(-500, 500));
            let px = r(x, y, x + rng.range_i32(1, 60), y + rng.range_i32(1, 60));
            let units = scale.cover(&px);
            assert!(scale.rect(&units).contains_rect(&px), "{px:?} × {k}");
            // Une unité de moins d'un côté, et un pixel manque.
            let k = i32::from(k);
            assert!((units.x0() + 1) * k > px.x0() && (units.y0() + 1) * k > px.y0());
            assert!((units.x1() - 1) * k < px.x1() && (units.y1() - 1) * k < px.y1());
        }
    }
}
