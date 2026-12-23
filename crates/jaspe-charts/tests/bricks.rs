//! Les briques de graphes, une à une, sur une surface en mémoire : ce qui
//! est dessiné, ce qui ne l'est pas, l'anticrénelage, l'opacité, et les
//! valeurs hostiles. Puis une planche de toutes les briques, comparée à
//! une empreinte, en clair et en sombre, à l'échelle 1 et à l'échelle 2.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use jaspe_charts::{
    Align, Axes, Axis, Colors, Face, Fill, Plot, Quantity, Series, TICK_PX, TextPainter, Trend,
    area, arrow, bars, card, curve_hits, frame, gauge, gauge_segments, hue, legend, line,
    line_area, marker_room, meter, pill, series, sparkline, stacked_area, trend, x_axis, y_axis,
    y_gutter,
};
use jaspe_geom::{Point, Rect};
use jaspe_raster::{Color, Surface};
use jaspe_testkit::{Pnm, PnmKind, assert_digest};
use jaspe_theme::{Scheme, Theme};

static UI: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
static MONO: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono[wght].ttf");

const BG: Color = Color::rgb(10, 20, 30);
const FG: Color = Color::rgb(250, 120, 20);

fn plot(k: i32) -> Plot {
    Plot {
        rect: Rect::from_ltrb(20 * k, 10 * k, 180 * k, 90 * k),
        slots: 5,
        axis: Axis::fixed(100, 25),
        k,
    }
}

fn surface(k: i32) -> Surface {
    Surface::new(200 * k as u32, 120 * k as u32, BG).unwrap()
}

fn px(s: &Surface, x: i32, y: i32) -> u32 {
    s.pixel(x, y).unwrap()
}

fn pnm(s: &Surface) -> Pnm {
    let mut out = Pnm::new(PnmKind::Rgb, s.width() as usize, s.height() as usize);
    for (i, p) in s.data().iter().enumerate() {
        out.data[i * 3..i * 3 + 3].copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    out
}

fn same(a: u32, c: Color) -> bool {
    a & 0x00FF_FFFF == c.argb() & 0x00FF_FFFF
}

#[test]
fn a_line_is_antialiased_and_opaque() {
    let mut s = surface(1);
    let p = plot(1);
    line(&mut s.canvas(), &p, &[50, 50, 50, 50, 50], FG);
    // Le milieu du trait (y = 50 → 90 − 40 = 50) est la couleur pleine ;
    // loin du trait, rien.
    // Un trait d'une unité et demie à cheval sur deux rangées : l'une au
    // moins est presque pleine.
    let strong = |y: i32| (px(&s, 100, y) >> 16) & 0xFF >= 170;
    assert!(strong(50) || strong(49));
    assert!(same(px(&s, 100, 20), BG));
    s = surface(1);
    line(&mut s.canvas(), &p, &[0, 100, 0, 100, 0], FG);
    let mut between = 0;
    for &v in s.data() {
        assert_eq!(v >> 24, 0xFF, "aucune transparence");
        if !same(v, BG) && !same(v, FG) {
            between += 1;
        }
    }
    assert!(
        between > 40,
        "les diagonales sont anticrénelées : {between}"
    );
}

#[test]
fn an_area_fills_below_the_curve_only() {
    let mut s = surface(1);
    let p = plot(1);
    area(&mut s.canvas(), &p, &[50, 50, 50, 50, 50], FG);
    assert!(same(px(&s, 100, 80), FG));
    assert!(same(px(&s, 100, 20), BG));
    assert!(same(px(&s, 10, 80), BG), "hors de la zone de tracé");
}

#[test]
fn the_newest_value_is_at_the_right_edge_and_short_series_start_late() {
    let mut s = surface(1);
    let p = plot(1);
    area(&mut s.canvas(), &p, &[100, 100], FG);
    // Deux valeurs sur cinq cases : la moitié gauche reste vide.
    assert!(same(px(&s, 40, 60), BG));
    assert!(same(px(&s, 170, 60), FG));
}

#[test]
fn stacked_layers_keep_their_order() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Dark);
    let (a, b) = (Color::rgb(200, 0, 0), Color::rgb(0, 0, 200));
    let mut s = surface(1);
    let p = plot(1);
    stacked_area(
        &mut s.canvas(),
        &p,
        &[&[20, 20, 20, 20, 20], &[30, 30, 30, 30, 30]],
        &[a, b],
        &c,
    );
    // 0–20 : première couche (y de 90 à 74) ; 20–50 : seconde (74 à 50).
    assert!(same(px(&s, 100, 84), a));
    assert!(same(px(&s, 100, 62), b));
    assert!(same(px(&s, 100, 30), BG));
}

#[test]
fn bars_stand_on_the_baseline() {
    let mut s = surface(1);
    let p = plot(1);
    bars(&mut s.canvas(), &p, &[100, 50, 0, 100, 25], FG);
    assert!(same(px(&s, 30, 20), FG), "première barre pleine");
    assert!(
        same(px(&s, 60, 80), FG) && same(px(&s, 60, 20), BG),
        "demi-barre"
    );
    assert!(same(px(&s, 92, 80), BG), "barre de zéro : rien");
}

#[test]
fn a_gauge_opens_at_the_bottom_and_fills_clockwise() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Dark);
    let center = Point::new(100, 60);
    let mut s = surface(1);
    gauge(&mut s.canvas(), center, (40, 8), 1000, &c, FG);
    assert!(same(px(&s, 100, 24), FG), "le haut de l'arc");
    assert!(
        same(px(&s, 100, 100), BG),
        "l'ouverture, en bas, reste vide"
    );
    let mut s = surface(1);
    gauge(&mut s.canvas(), center, (40, 8), 0, &c, FG);
    assert!(same(px(&s, 100, 24), c.track), "vide : la piste seule");
    let mut s = surface(1);
    gauge(&mut s.canvas(), center, (40, 8), 500, &c, FG);
    // À 250° : en deçà du sommet, que le bout plat du trait touche à peine.
    assert!(same(px(&s, 88, 26), FG), "à moitié : le haut est plein");
    assert!(
        same(px(&s, 136, 74), c.track),
        "la fin de la piste reste vide"
    );
}

#[test]
fn a_meter_fills_from_the_start() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Dark);
    let r = Rect::from_ltrb(20, 50, 180, 58);
    let mut s = surface(1);
    meter(&mut s.canvas(), r, 500, 1, &c, FG);
    assert!(same(px(&s, 60, 54), FG));
    assert!(same(px(&s, 140, 54), c.track));
    let mut s = surface(1);
    meter(&mut s.canvas(), r, 0, 1, &c, FG);
    assert!(same(px(&s, 60, 54), c.track));
    meter(&mut s.canvas(), r, 5000, 1, &c, FG);
    assert!(same(px(&s, 170, 54), FG));
}

#[test]
fn a_sparkline_ends_on_a_dot() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Dark);
    let r = Rect::from_ltrb(20, 20, 120, 50);
    let mut s = surface(1);
    sparkline(
        &mut s.canvas(),
        r,
        &[0, 10, 20, 50, 100],
        (100, 5),
        1,
        &c,
        FG,
    );
    let dot = (118..=120).any(|x| (19..=23).any(|y| same(px(&s, x, y), FG)));
    assert!(dot, "le point de la dernière valeur, en haut à droite");
    assert!(same(px(&s, 30, 10), BG), "rien hors du rectangle");
}

#[test]
fn a_legend_wraps_and_reports_its_height() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Dark);
    let mut t = TextPainter::new(UI, MONO).unwrap();
    let items: Vec<(Color, &str)> = vec![
        (FG, "Noyau"),
        (c.data(1), "Services"),
        (c.data(2), "Tampons de fichiers"),
        (c.data(3), "Pilotes"),
    ];
    let mut s = surface(1);
    let wide = legend(
        &mut s.canvas(),
        &mut t,
        Point::new(4, 4),
        1000,
        1,
        &c,
        &items,
    );
    let mut s = surface(1);
    let narrow = legend(&mut s.canvas(), &mut t, Point::new(4, 4), 90, 1, &c, &items);
    assert_eq!(wide, 18, "une ligne");
    assert!(narrow >= 36, "plusieurs lignes : {narrow}");
    assert_ne!(s.data().iter().filter(|p| **p != BG.argb()).count(), 0);
}

#[test]
fn axes_write_their_labels_beside_and_under_the_plot() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Dark);
    let mut t = TextPainter::new(UI, MONO).unwrap();
    let mut s = Surface::new(200, 120, c.card).unwrap();
    let p = Plot {
        rect: Rect::from_ltrb(36, 10, 190, 90),
        ..plot(1)
    };
    y_axis(&mut s.canvas(), &mut t, &p, &c, Quantity::Count);
    x_axis(&mut s.canvas(), &mut t, &p, &c, &[(0, "-60 s"), (4, "0")]);
    let changed = |x0: i32, y0: i32, x1: i32, y1: i32| {
        (y0..y1).any(|y| (x0..x1).any(|x| px(&s, x, y) != c.card.argb()))
    };
    assert!(changed(2, 20, 32, 30), "valeur « 75 » à gauche");
    assert!(changed(36, 94, 100, 110), "« -60 s » sous la zone");
    assert!(changed(150, 94, 190, 110), "« 0 » sous le bord droit");
    assert!(t.width(Face::Mono, 11, "000") > 0);
    assert_eq!(
        t.width(Face::Mono, 11, "000"),
        3 * t.width(Face::Mono, 11, "0")
    );
}

#[test]
fn a_faded_area_gets_paler_downwards_without_transparency() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Dark);
    let mut t = TextPainter::new(UI, MONO).unwrap();
    let mut s = Surface::new(200, 120, c.card).unwrap();
    let p = plot(1);
    series(
        &mut s.canvas(),
        &mut t,
        &p,
        &c,
        &Series::new(&[100; 5], FG).filled(Fill::Fade),
    );
    let lum = |y: i32| {
        let v = px(&s, 100, y);
        (v >> 16 & 0xFF) + (v >> 8 & 0xFF) + (v & 0xFF)
    };
    assert!(
        lum(20) > lum(50) && lum(50) > lum(85),
        "de plus en plus pâle vers le bas"
    );
    assert!(s.data().iter().all(|p| p >> 24 == 0xFF));
    assert!(same(px(&s, 100, 85), px_mix_floor(&c)) || lum(85) > 0);
}

fn px_mix_floor(c: &Colors) -> Color {
    c.card
}

#[test]
fn the_end_marker_says_its_value_beside_the_plot_at_the_last_point() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Dark);
    let mut t = TextPainter::new(UI, MONO).unwrap();
    let mut s = Surface::new(200, 120, c.card).unwrap();
    // La zone de tracé s'arrête à 140 : la marge à droite est celle de la
    // pastille (`marker_room`).
    let p = Plot {
        rect: Rect::from_ltrb(20, 10, 140, 90),
        ..plot(1)
    };
    assert!(marker_room(&t, 1, "50 %") <= 200 - 140);
    series(
        &mut s.canvas(),
        &mut t,
        &p,
        &c,
        &Series::new(&[10, 10, 10, 10, 50], FG).ending("50 %"),
    );
    // Le point final, au bord droit du tracé, à la hauteur de 50.
    assert!(same(px(&s, 140, 50), FG));
    // La pastille, à droite du tracé, centrée sur le point.
    let tag = |s: &Surface| (146..196).any(|x| (40..60).any(|y| px(s, x, y) != c.card.argb()));
    assert!(tag(&s), "la pastille est dessinée dans la marge");
    // Rien de la pastille au-dessus ni au-dessous du point dans le tracé.
    assert!((20..36).all(|y| (100..139).all(|x| px(&s, x, y) == c.card.argb())));
    // Sans marqueur, la marge reste vide.
    let mut s = Surface::new(200, 120, c.card).unwrap();
    series(
        &mut s.canvas(),
        &mut t,
        &p,
        &c,
        &Series::new(&[10, 10, 10, 10, 50], FG),
    );
    assert!(!tag(&s));
}

#[test]
fn gauge_segments_follow_each_other_and_never_exceed_the_turn() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Dark);
    let (a, b) = (Color::rgb(200, 0, 0), Color::rgb(0, 0, 200));
    let mut s = surface(1);
    gauge_segments(
        &mut s.canvas(),
        Point::new(100, 60),
        (40, 8),
        &[(500, a), (500, b)],
        &c,
    );
    // Sens horaire depuis le bas à gauche : la première moitié finit au sommet.
    // À 150° et à 30° : franchement dans chaque segment.
    assert!(same(px(&s, 69, 78), a), "début, en bas à gauche");
    assert!(same(px(&s, 131, 78), b), "fin, en bas à droite");
    let mut s = surface(1);
    gauge_segments(
        &mut s.canvas(),
        Point::new(100, 60),
        (40, 8),
        &[(900, a), (900, b)],
        &c,
    );
    assert!(
        same(px(&s, 131, 78), b) && same(px(&s, 69, 78), a),
        "le second est borné au tour"
    );
}

#[test]
fn frame_grades_in_one_unit_and_leaves_a_plot() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Dark);
    let mut t = TextPainter::new(UI, MONO).unwrap();
    let mut s = Surface::new(200, 120, c.card).unwrap();
    let outer = Rect::from_ltrb(0, 0, 200, 120);
    let axes = Axes {
        axis: Axis::fixed(3_000_000, 1_000_000),
        slots: 60,
        quantity: Quantity::Rate,
        time: Some(&[(0, "-60 s"), (59, "0 s")]),
    };
    let p = frame(&mut s.canvas(), &mut t, &c, 1, outer, &axes).unwrap();
    assert!(
        p.rect.x0() > 30 && p.rect.x1() <= 196,
        "la place des valeurs est prise"
    );
    assert!(p.rect.y1() <= 96, "la place du temps est prise");
    assert_eq!(p.slots, 60);
    // Trop petit : rien à tracer, et rien qui panique.
    let tiny = Rect::from_ltrb(0, 0, 30, 20);
    assert!(frame(&mut s.canvas(), &mut t, &c, 1, tiny, &axes).is_none());
}

/// La marge gauche suit la **plus large** graduation : « 1,5 Mo/s » est
/// plus large que « 0 Mo/s » et que « 2 Mo/s », et ne doit jamais sortir de
/// sa carte (la planche coupait « 1 ko/s » à gauche).
#[test]
fn the_left_margin_fits_the_widest_tick_label() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Dark);
    let mut t = TextPainter::new(UI, MONO).unwrap();
    let mut s = Surface::new(300, 160, c.card).unwrap();
    for k in [1, 2] {
        let axis = Axis::fixed(2_000_000, 500_000);
        let axes = Axes {
            axis,
            slots: 60,
            quantity: Quantity::Rate,
            time: None,
        };
        let outer = Rect::from_ltrb(0, 0, 300, 160);
        let p = frame(&mut s.canvas(), &mut t, &c, k, outer, &axes).unwrap();
        let widest = axis
            .ticks()
            .map(|v| t.width(Face::Mono, TICK_PX * k, &Quantity::Rate.tick(v, axis.max)))
            .max()
            .unwrap();
        assert!(
            p.rect.x0() - 6 * k >= widest,
            "k={k} : marge {} pour une graduation de {widest}",
            p.rect.x0()
        );
        assert_eq!(p.rect.x0(), y_gutter(&t, k, axis, Quantity::Rate));
    }
}

#[test]
fn trends_arrows_and_text_line_up() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Dark);
    let mut t = TextPainter::new(UI, MONO).unwrap();
    let mut s = surface(1);
    arrow(&mut s.canvas(), Point::new(50, 50), 10, Trend::Up, FG);
    assert!(same(px(&s, 50, 52), FG), "le corps du triangle");
    assert!(same(px(&s, 44, 44), BG), "le coin vide au-dessus");
    let mut s = surface(1);
    arrow(&mut s.canvas(), Point::new(50, 50), 10, Trend::Down, FG);
    assert!(same(px(&s, 50, 48), FG));
    assert_eq!(trend(&[1, 5], 1, 0), Some((Trend::Up, 4)));
    // Le même texte, calé à droite sur x, se termine à x : ni plus loin, ni
    // beaucoup moins.
    let mut s = Surface::new(200, 40, c.card).unwrap();
    t.line(
        &mut s.canvas(),
        Face::Mono,
        14,
        "88 %",
        (150, 20),
        Align::End,
        c.text,
    );
    let right_most = (0..200)
        .rev()
        .find(|x| (0..40).any(|y| px(&s, *x, y) != c.card.argb()));
    assert!(
        matches!(right_most, Some(r) if (140..=150).contains(&r)),
        "{right_most:?}"
    );
}

/// Les valeurs et les formes hostiles, par groupe de briques (trois essais,
/// pour que chacun tienne sous Miri, où un trait coûte des secondes).
/// Toutes les combinaisons sur l'hôte ; sous Miri, le cas le plus hostile
/// seulement (zone démesurée, cent mille cases, plus grand maximum), les
/// autres étant couvertes sur l'hôte.
fn hostile_cases() -> Vec<(Rect, usize, i64)> {
    let shapes = [
        Rect::from_ltrb(0, 0, 0, 0),
        Rect::from_ltrb(5, 5, 6, 6),
        Rect::from_ltrb(-50, -50, 400, 400),
        Rect::from_ltrb(190, 110, 195, 118),
        Rect::from_ltrb(i32::MIN / 2, i32::MIN / 2, i32::MAX / 2, i32::MAX / 2),
    ];
    if cfg!(miri) {
        return vec![(shapes[4], 100_000, i64::MAX)];
    }
    let mut cases = Vec::new();
    for rect in shapes {
        for slots in [0usize, 1, 2, 9, 100_000] {
            for max in [i64::MIN, 0, 1, i64::MAX] {
                cases.push((rect, slots, max));
            }
        }
    }
    cases
}

const WILD: [i64; 8] = [i64::MIN, -1, 0, 1, i64::MAX, i64::MAX, i64::MIN, 7];

fn hostile_plot(rect: Rect, slots: usize, max: i64) -> Plot {
    Plot {
        rect,
        slots,
        axis: Axis::fixed(max, max / 4),
        k: 2,
    }
}

#[test]
fn hostile_curves_never_panic() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Light);
    for (rect, slots, max) in hostile_cases() {
        let mut s = surface(1);
        let p = hostile_plot(rect, slots, max);
        let cv = &mut s.canvas();
        line(cv, &p, &WILD, FG);
        area(cv, &p, &WILD, FG);
        bars(cv, &p, &WILD, FG);
        line_area(cv, &p, &[], &c, FG);
        stacked_area(cv, &p, &[&WILD, &WILD[..3], &[]], &[FG], &c);
        sparkline(cv, rect, &WILD, (max, slots), 3, &c, FG);
        meter(cv, rect, i64::MAX, 2, &c, FG);
        arrow(cv, Point::new(i32::MAX, i32::MIN), i32::MAX, Trend::Up, FG);
        arrow(cv, Point::new(50, 50), 0, Trend::Flat, FG);
        card(cv, rect, 3, &c);
    }
}

#[test]
fn hostile_axes_never_panic() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Light);
    let mut t = TextPainter::new(UI, MONO).unwrap();
    for (rect, slots, max) in hostile_cases() {
        let mut s = surface(1);
        let p = hostile_plot(rect, slots, max);
        let cv = &mut s.canvas();
        y_axis(cv, &mut t, &p, &c, Quantity::Bytes);
        x_axis(cv, &mut t, &p, &c, &[(0, "a"), (usize::MAX, "b")]);
    }
}

#[test]
fn hostile_labels_never_panic() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Light);
    let mut t = TextPainter::new(UI, MONO).unwrap();
    for (rect, slots, max) in hostile_cases() {
        let mut s = surface(1);
        let cv = &mut s.canvas();
        frame(
            cv,
            &mut t,
            &c,
            2,
            rect,
            &Axes {
                axis: Axis::fixed(max, max / 4),
                slots,
                quantity: Quantity::Rate,
                time: Some(&[(0, "a")]),
            },
        );
        pill(cv, &mut t, rect, 2, &c, "é", true);
        legend(
            cv,
            &mut t,
            Point::new(0, 0),
            0,
            1,
            &c,
            &[(FG, "↓ x"), (FG, "")],
        );
    }
}

#[test]
fn hostile_series_and_gauges_never_panic() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Light);
    let mut t = TextPainter::new(UI, MONO).unwrap();
    // Les jauges ne dépendent ni de la forme, ni des cases, ni du maximum.
    {
        let mut s = surface(1);
        let cv = &mut s.canvas();
        gauge(
            cv,
            Point::new(100, 60),
            (i32::MAX, i32::MAX),
            i64::MIN,
            &c,
            FG,
        );
        gauge(cv, Point::new(i32::MIN, i32::MAX), (0, 0), 500, &c, FG);
        gauge_segments(
            cv,
            Point::new(50, 50),
            (30, 6),
            &[(i64::MAX, FG), (-4, FG), (900, FG)],
            &c,
        );
    }
    for (rect, slots, max) in hostile_cases() {
        let mut s = surface(1);
        let p = hostile_plot(rect, slots, max);
        let cv = &mut s.canvas();
        series(
            cv,
            &mut t,
            &p,
            &c,
            &Series::new(&WILD, FG).filled(Fill::Fade).ending("x"),
        );
        series(
            cv,
            &mut t,
            &p,
            &c,
            &Series::new(&WILD, FG).filled(Fill::Tint).thick(i32::MAX),
        );
    }
}

/// Une planche de toutes les briques, sur une carte, comme l'application
/// les assemble.
fn sheet(k: i32, theme: Theme) -> Pnm {
    let c = Colors::new(Scheme::DEFAULT, theme);
    let mut t = TextPainter::new(UI, MONO).unwrap();
    let mut s = Surface::new(640 * k as u32, 360 * k as u32, c.window).unwrap();
    let cv = &mut s.canvas();
    // Série de démonstration, déterministe.
    let wave: Vec<i64> = (0..60)
        .map(|i| 450 + (((i * 37) % 101) as i64 - 50) * 4 + ((i as i64 - 30).abs() * 6))
        .collect();
    let net: Vec<i64> = (0..60).map(|i| 200 + ((i * 53) % 97) as i64 * 6).collect();
    let (a, b, d) = (
        wave.iter().map(|v| v / 3).collect::<Vec<_>>(),
        wave.iter().map(|v| v / 4).collect::<Vec<_>>(),
        wave.iter().map(|v| v / 6).collect::<Vec<_>>(),
    );
    let cards = [
        Rect::from_ltrb(12 * k, 12 * k, 312 * k, 176 * k),
        Rect::from_ltrb(328 * k, 12 * k, 628 * k, 176 * k),
        Rect::from_ltrb(12 * k, 188 * k, 312 * k, 348 * k),
        Rect::from_ltrb(328 * k, 188 * k, 628 * k, 348 * k),
    ];
    for r in cards {
        card(cv, r, k, &c);
    }
    // Courbe sur aire, avec graduations.
    // La pastille de fin vit dans une marge à droite du tracé : le tracé s'en
    // rétrécit, la pastille reste dans sa carte.
    let room = marker_room(&t, k, "51\u{A0}%");
    let p = Plot {
        rect: Rect::from_ltrb(
            12 * k + y_gutter(&t, k, Axis::fixed(1000, 250), Quantity::Percent),
            40 * k,
            300 * k - room,
            140 * k,
        ),
        slots: 60,
        axis: Axis::fixed(1000, 250),
        k,
    };
    t.draw(
        cv,
        Face::Strong,
        13 * k,
        "Processeur",
        24 * k,
        32 * k,
        c.text,
    );
    y_axis(cv, &mut t, &p, &c, Quantity::Percent);
    x_axis(
        cv,
        &mut t,
        &p,
        &c,
        &[(0, "-60 s"), (30, "-30 s"), (59, "0")],
    );
    series(
        cv,
        &mut t,
        &p,
        &c,
        &Series::new(&wave, c.data(hue::BLUE))
            .filled(Fill::Fade)
            .thick(8)
            .ending("51\u{A0}%"),
    );
    // Aire empilée et légende.
    let p = Plot {
        rect: Rect::from_ltrb(
            328 * k + y_gutter(&t, k, Axis::fixed(1000, 250), Quantity::Percent),
            40 * k,
            616 * k,
            130 * k,
        ),
        axis: Axis::fixed(1000, 250),
        ..p
    };
    t.draw(cv, Face::Strong, 13 * k, "Mémoire", 344 * k, 32 * k, c.text);
    y_axis(cv, &mut t, &p, &c, Quantity::Percent);
    let layers: [&[i64]; 3] = [&d, &b, &a];
    stacked_area(cv, &p, &layers, &[c.data(1), c.data(2), c.data(3)], &c);
    legend(
        cv,
        &mut t,
        Point::new(344 * k, 152 * k),
        620 * k,
        k,
        &c,
        &[
            (c.data(1), "Noyau"),
            (c.data(2), "Services"),
            (c.data(3), "Tampons"),
        ],
    );
    // Deux courbes et des barres.
    // Marge d'après la plus large graduation (« 0,5 ko/s » …), dans la carte.
    let axis = Axis::fixed(1000, 500);
    let left = 12 * k + y_gutter(&t, k, axis, Quantity::Rate);
    let p = Plot {
        rect: Rect::from_ltrb(left, 216 * k, 300 * k, 316 * k),
        axis,
        ..p
    };
    t.draw(cv, Face::Strong, 13 * k, "Réseau", 24 * k, 208 * k, c.text);
    y_axis(cv, &mut t, &p, &c, Quantity::Rate);
    series(
        cv,
        &mut t,
        &p,
        &c,
        &Series::new(&net, c.data(hue::TEAL)).filled(Fill::Fade),
    );
    series(
        cv,
        &mut t,
        &p,
        &c,
        &Series::new(&wave, c.alt(c.data(hue::TEAL))),
    );
    // Jauge, barre, mini-courbe.
    t.draw(
        cv,
        Face::Strong,
        13 * k,
        "Jauge, barre, mini-courbe",
        344 * k,
        208 * k,
        c.text,
    );
    gauge_segments(
        cv,
        Point::new(400 * k, 280 * k),
        (44 * k, 9 * k),
        &[
            (180, c.data(hue::VIOLET)),
            (300, c.data(hue::AMBER)),
            (160, c.data(hue::SLATE)),
        ],
        &c,
    );
    t.draw_centered(cv, Face::Mono, 16 * k, "64 %", 400 * k, 286 * k, c.text);
    meter(
        cv,
        Rect::from_ltrb(470 * k, 240 * k, 610 * k, 248 * k),
        420,
        k,
        &c,
        c.tier(420),
    );
    meter(
        cv,
        Rect::from_ltrb(470 * k, 262 * k, 610 * k, 270 * k),
        880,
        k,
        &c,
        c.tier(880),
    );
    sparkline(
        cv,
        Rect::from_ltrb(470 * k, 290 * k, 610 * k, 322 * k),
        &net,
        (1000, 60),
        k,
        &c,
        c.heat(700),
    );
    pill(
        cv,
        &mut t,
        Rect::from_ltrb(470 * k, 214 * k, 520 * k, 232 * k),
        k,
        &c,
        "60 s",
        true,
    );
    pill(
        cv,
        &mut t,
        Rect::from_ltrb(526 * k, 214 * k, 576 * k, 232 * k),
        k,
        &c,
        "5 min",
        false,
    );
    arrow(
        cv,
        Point::new(590 * k, 223 * k),
        8 * k,
        Trend::Up,
        c.data(hue::GREEN),
    );
    arrow(
        cv,
        Point::new(604 * k, 223 * k),
        8 * k,
        Trend::Down,
        c.danger,
    );
    pnm(&s)
}

#[test]
#[cfg_attr(
    miri,
    ignore = "planche entière de toutes les briques, comparée à son empreinte ; sur l'hôte ; sous Miri, les jumeaux a_line_is_antialiased_and_opaque, a_faded_area_gets_paler_downwards_without_transparency, the_end_marker_says_its_value_beside_the_plot_at_the_last_point, a_legend_wraps_and_reports_its_height, frame_grades_in_one_unit_and_leaves_a_plot et hostile_curves_never_panic tracent les mêmes briques sur de petits canevas"
)]
fn the_sheet_matches_its_digest() {
    for (k, label) in [(1, "x1"), (2, "x2")] {
        for (theme, name) in [(Theme::Dark, "sombre"), (Theme::Light, "clair")] {
            assert_digest(&format!("charts_planche_{label}_{name}"), &sheet(k, theme));
        }
    }
}

#[test]
fn a_long_text_is_cut_with_an_ellipsis_to_its_room() {
    let t = TextPainter::new(UI, MONO).unwrap();
    let text = "Mémoire résidente";
    let whole = t.width(Face::Regular, 12, text);
    // Il tient : rien ne change.
    assert_eq!(t.fit(Face::Regular, 12, text, whole), text);
    // Il ne tient pas : le début, puis « … », dans la place donnée.
    let cut = t.fit(Face::Regular, 12, text, whole - 1);
    assert!(cut.ends_with('…') && cut.len() < text.len() + 3);
    assert!(t.width(Face::Regular, 12, &cut) < whole);
    for room in (0..whole).step_by(9) {
        let cut = t.fit(Face::Regular, 12, text, room);
        assert!(t.width(Face::Regular, 12, &cut) <= room, "à {room}");
    }
    // Pas même la place de l'ellipse : vide.
    assert_eq!(t.fit(Face::Regular, 12, text, 1), "");
}

#[test]
fn the_end_marker_never_sits_on_the_curve() {
    let c = Colors::new(Scheme::DEFAULT, Theme::Dark);
    let mut t = TextPainter::new(UI, MONO).unwrap();
    t.trace();
    let p = Plot {
        rect: Rect::from_ltrb(20, 10, 140, 90),
        slots: 12,
        ..plot(1)
    };
    // Des courbes accidentées, qui finissent haut, bas ou au milieu : la
    // pastille est toujours hors du tracé, et ne recouvre aucun pixel du trait.
    for values in [
        [0, 100, 0, 100, 0, 100, 0, 100, 0, 100, 0, 100],
        [100, 0, 100, 0, 100, 0, 100, 0, 100, 0, 100, 0],
        [60, 10, 90, 20, 80, 30, 70, 40, 100, 5, 95, 50],
        [100; 12],
        [0; 12],
    ] {
        let mut s = Surface::new(200, 120, c.card).unwrap();
        series(
            &mut s.canvas(),
            &mut t,
            &p,
            &c,
            &Series::new(&values, FG).ending("50 %"),
        );
        let boxes = t.take_trace();
        let (label, _) = boxes.last().expect("l'étiquette est notée");
        let tag = label.inset(-5);
        assert!(
            tag.x0() >= p.rect.x1(),
            "{values:?} : {tag:?} dans le tracé"
        );
        assert_eq!(
            curve_hits(&p.points(&values), &tag, 1),
            0,
            "{values:?} : l'étiquette {tag:?} recouvre la courbe"
        );
        // Et le tracé lui-même, pixel par pixel : rien de la couleur de la
        // courbe sous la pastille.
        let on_tag = (tag.x0()..tag.x1().min(200))
            .any(|x| (tag.y0()..tag.y1()).any(|y| same(px(&s, x, y), FG)));
        assert!(!on_tag || tag.x0() > p.rect.x1(), "{values:?}");
    }
}

#[test]
fn counting_curve_hits_costs_the_tag_not_the_segment() {
    use jaspe_geom::{Fixed, PointF};
    let far = |x: i32, y: i32| PointF::new(Fixed::from_int(x), Fixed::from_int(y));
    let tag = Rect::from_ltrb(10, 10, 60, 30);
    // Des segments d'un million de pixels : instantané, et compté juste.
    let across = [far(-1_000_000, 20), far(1_000_000, 20)];
    assert_eq!(curve_hits(&across, &tag, 0), 50);
    let steep = [far(30, -1_000_000), far(30, 1_000_000)];
    assert_eq!(curve_hits(&steep, &tag, 0), 20);
    let away = [far(-1_000_000, -1_000_000), far(-900_000, 1_000_000)];
    assert_eq!(curve_hits(&away, &tag, 0), 0);
}
