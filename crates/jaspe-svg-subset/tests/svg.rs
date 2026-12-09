//! Sous-ensemble SVG des icônes : éléments, chemins absolus et relatifs,
//! peintures par emplacement, transformations, héritage, refus.
#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]

use jaspe_geom::{Fixed, PointF};
use jaspe_raster::{FillRule, LineCap, LineJoin, Mask, Rasterizer};
use jaspe_svg_subset::{Contour, ErrorKind, Icon, LayerKind, Slot, parse};

fn svg(body: &str) -> String {
    format!(
        r#"<svg width="48" height="48" viewBox="0 0 48 48" fill="none" xmlns="http://www.w3.org/2000/svg">{body}</svg>"#
    )
}

fn ok(body: &str) -> Icon {
    match parse(svg(body).as_bytes()) {
        Ok(i) => i,
        Err(e) => panic!("{body} : {e:?}"),
    }
}

fn err(text: &str) -> ErrorKind {
    match parse(text.as_bytes()) {
        Ok(_) => panic!("accepté à tort : {text}"),
        Err(e) => e.kind,
    }
}

fn pts(c: &Contour) -> Vec<(f64, f64)> {
    c.vertices
        .iter()
        .map(|v| {
            (
                f64::from(v.point.x.raw()) / 256.0,
                f64::from(v.point.y.raw()) / 256.0,
            )
        })
        .collect()
}

/// Couverture totale (en pixels) des contours d'une couche remplie, à
/// l'échelle 1 (une unité = un pixel).
fn filled_area(icon: &Icon, layer: usize) -> f64 {
    let l = &icon.layers[layer];
    let rule = match l.kind {
        LayerKind::Fill(r) => r,
        LayerKind::Stroke(_) => FillRule::NonZero,
    };
    let mut ras = Rasterizer::new();
    for c in &l.contours {
        let p: Vec<PointF> = c.vertices.iter().map(|v| v.point).collect();
        match l.kind {
            LayerKind::Fill(_) => ras.polygon(&p),
            LayerKind::Stroke(st) => ras.stroke_polyline(&p, c.closed, &st),
        }
    }
    let mut m = Mask::new(64, 64).unwrap();
    m.fill_path(&mut ras, rule);
    m.data().iter().map(|&v| f64::from(v)).sum::<f64>() / 255.0
}

// ----------------------------------------------------------------- base

#[test]
fn rect_gives_a_closed_snapped_contour() {
    let icon = ok(r##"<rect x="4" y="6" width="40" height="30" fill="#2F88FF"/>"##);
    assert_eq!(
        (icon.width, icon.height),
        (Fixed::from_int(48), Fixed::from_int(48))
    );
    assert_eq!(icon.layers.len(), 1);
    let l = &icon.layers[0];
    assert_eq!(l.slot, Slot::B);
    assert_eq!(l.kind, LayerKind::Fill(FillRule::NonZero));
    let c = &l.contours[0];
    assert!(c.closed);
    assert_eq!(
        pts(c),
        vec![(4.0, 6.0), (44.0, 6.0), (44.0, 36.0), (4.0, 36.0)]
    );
    assert!(c.vertices.iter().all(|v| v.snap_x && v.snap_y));
    assert_eq!(filled_area(&icon, 0), 1200.0);
}

#[test]
fn slots_follow_the_iconpark_template_colors() {
    let icon = ok(r##"
        <path d="M4 4H44" stroke="black"/>
        <path d="M4 4H44" stroke="#000"/>
        <path d="M4 4H44" stroke="#2f88ff"/>
        <path d="M4 4H44" stroke="white"/>
        <path d="M4 4H44" stroke="#FFFFFF"/>
        <path d="M4 4H44" stroke="#43CCF8"/>"##);
    let slots: Vec<Slot> = icon.layers.iter().map(|l| l.slot).collect();
    assert_eq!(
        slots,
        [Slot::A, Slot::A, Slot::B, Slot::C, Slot::C, Slot::D]
    );
}

#[test]
fn fill_then_stroke_with_svg_defaults() {
    // Remplissage hérité de la racine (`none`) remplacé ; trait par défaut
    // d'épaisseur 1, jointure en pointe, bout plat, limite 4.
    let icon = ok(r##"<path d="M4 4H20V20Z" fill="#43CCF8" stroke="black"/>"##);
    assert_eq!(icon.layers.len(), 2);
    assert_eq!(icon.layers[0].slot, Slot::D);
    let LayerKind::Stroke(st) = icon.layers[1].kind else {
        panic!("trait attendu")
    };
    assert_eq!(st.width, Fixed::ONE);
    assert_eq!((st.join, st.cap), (LineJoin::Miter, LineCap::Butt));
    assert_eq!(st.miter_limit, Fixed::from_int(4));
    // Sans `fill="none"` à la racine, le remplissage par défaut est noir (A).
    let bare = parse(br#"<svg viewBox="0 0 48 48"><path d="M0 0H8V8Z"/></svg>"#).unwrap();
    assert_eq!(bare.layers[0].slot, Slot::A);
}

#[test]
fn stroke_attributes_are_read_and_inherited() {
    let icon = ok(
        r#"<g stroke="white" stroke-width="4" stroke-linecap="round" stroke-linejoin="round">
        <path d="M4 4L20 20"/>
        <path d="M4 4L20 20" stroke-linejoin="bevel" stroke-linecap="square" stroke-miterlimit="2"/>
    </g>"#,
    );
    let LayerKind::Stroke(a) = icon.layers[0].kind else {
        panic!()
    };
    let LayerKind::Stroke(b) = icon.layers[1].kind else {
        panic!()
    };
    assert_eq!(a.width, Fixed::from_int(4));
    assert_eq!((a.join, a.cap), (LineJoin::Round, LineCap::Round));
    assert_eq!((b.join, b.cap), (LineJoin::Bevel, LineCap::Square));
    assert_eq!(b.miter_limit, Fixed::from_int(2));
    assert_eq!(icon.layers[0].slot, Slot::C);
}

#[test]
fn fill_rule_evenodd() {
    let icon =
        ok(r##"<path fill-rule="evenodd" fill="#2F88FF" d="M0 0H40V40H0Z M10 10H30V30H10Z"/>"##);
    assert_eq!(icon.layers[0].kind, LayerKind::Fill(FillRule::EvenOdd));
    assert_eq!(icon.layers[0].contours.len(), 2);
    assert_eq!(filled_area(&icon, 0), 1600.0 - 400.0);
}

#[test]
fn invisible_iconpark_frame_is_skipped() {
    let icon = ok(
        r#"<rect width="48" height="48" fill="white" fill-opacity="0.01"/><path d="M1 1H9" stroke="black"/>"#,
    );
    assert_eq!(icon.layers.len(), 1);
    assert_eq!(icon.layers[0].slot, Slot::A);
}

#[test]
fn comments_and_declaration_are_accepted() {
    let text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- dessin -->\n{}\n<!-- fin -->\n",
        svg("<!-- dedans --><path d='M0 0H4' stroke='black'/>")
    );
    assert_eq!(parse(text.as_bytes()).unwrap().layers.len(), 1);
}

// --------------------------------------------------------------- chemins

#[test]
fn relative_commands_equal_absolute_ones() {
    let pairs = [
        ("M10 10 L20 10 L20 30 Z", "m10 10 l10 0 l0 20 z"),
        ("M10 10 H30 V30 H10 Z", "m10 10 h20 v20 h-20 z"),
        (
            "M4 4 C10 0 20 0 24 4 S40 10 44 4",
            "m4 4 c6 -4 16 -4 20 0 s16 6 20 0",
        ),
        ("M4 40 Q14 20 24 40 T44 40", "m4 40 q10 -20 20 0 t20 0"),
        ("M4 24 A10 10 0 0 1 24 24", "m4 24 a10 10 0 0 1 20 0"),
        ("M2 2 L6 2 M14 10 L24 10", "m2 2 l4 0 m8 8 l10 0"),
        ("M2 2 L6 2 L6 6 L10 6", "m2 2 4 0 l0 4 4 0"),
    ];
    for (abs, rel) in pairs {
        let a = ok(&format!(r#"<path d="{abs}" stroke="black"/>"#));
        let r = ok(&format!(r#"<path d="{rel}" stroke="black"/>"#));
        assert_eq!(a.layers, r.layers, "{abs} / {rel}");
    }
}

#[test]
fn implicit_repetition_and_compact_numbers() {
    let a = ok(r#"<path d="M1.5.5-2e1,3 4 5" stroke="black"/>"#);
    let b = ok(r#"<path d="M 1.5 0.5 L -20 3 L 4 5" stroke="black"/>"#);
    assert_eq!(a.layers, b.layers);
    assert_eq!(
        pts(&a.layers[0].contours[0]),
        vec![(1.5, 0.5), (-20.0, 3.0), (4.0, 5.0)]
    );
    // Drapeaux d'arc collés.
    let c = ok(r#"<path d="M4 24a10 10 0 0120 0" stroke="black"/>"#);
    let d = ok(r#"<path d="M4 24 a10 10 0 0 1 20 0" stroke="black"/>"#);
    assert_eq!(c.layers, d.layers);
}

#[test]
fn smooth_curves_reflect_the_previous_control() {
    let s = ok(r#"<path d="M4 4 C10 0 20 0 24 4 S40 10 44 4" stroke="black"/>"#);
    let c = ok(r#"<path d="M4 4 C10 0 20 0 24 4 C28 8 40 10 44 4" stroke="black"/>"#);
    assert_eq!(s.layers, c.layers);
    let t = ok(r#"<path d="M4 40 Q14 20 24 40 T44 40" stroke="black"/>"#);
    let q = ok(r#"<path d="M4 40 Q14 20 24 40 Q34 60 44 40" stroke="black"/>"#);
    assert_eq!(t.layers, q.layers);
    // Une droite entre deux : le contrôle réfléchi est le point courant.
    let sl = ok(r#"<path d="M4 4 C10 0 20 0 24 4 L30 4 S40 10 44 4" stroke="black"/>"#);
    let cl = ok(r#"<path d="M4 4 C10 0 20 0 24 4 L30 4 C30 4 40 10 44 4" stroke="black"/>"#);
    assert_eq!(sl.layers, cl.layers);
    let tl = ok(r#"<path d="M4 40 Q14 20 24 40 L30 40 T44 40" stroke="black"/>"#);
    let ql = ok(r#"<path d="M4 40 Q14 20 24 40 L30 40 Q30 40 44 40" stroke="black"/>"#);
    assert_eq!(tl.layers, ql.layers);
    // Sans courbe précédente, le contrôle réfléchi est le point courant.
    let s0 = ok(r#"<path d="M4 4 S40 10 44 4" stroke="black"/>"#);
    let c0 = ok(r#"<path d="M4 4 C4 4 40 10 44 4" stroke="black"/>"#);
    assert_eq!(s0.layers, c0.layers);
}

#[test]
fn arcs_follow_the_ellipse() {
    // Demi-cercle de rayon 10 centré en (24, 24), par le haut (balayage 1).
    let icon = ok(r#"<path d="M14 24 A10 10 0 0 1 34 24" stroke="black"/>"#);
    let p = pts(&icon.layers[0].contours[0]);
    assert_eq!(p.first(), Some(&(14.0, 24.0)));
    assert_eq!(p.last(), Some(&(34.0, 24.0)));
    for (x, y) in &p {
        let r = ((x - 24.0).powi(2) + (y - 24.0).powi(2)).sqrt();
        assert!((r - 10.0).abs() < 0.02, "({x}, {y}) à {r}");
        assert!(*y <= 24.0 + 1e-9, "balayage 1 : par le haut ({x}, {y})");
    }
    // Quart de cercle : petit arc autour de (24, 24), grand arc autour de
    // (34, 14).
    for (large, center) in [(0, (24.0, 24.0)), (1, (34.0, 14.0))] {
        let i = ok(&format!(
            r#"<path d="M24 14 A10 10 0 {large} 1 34 24" stroke="black"/>"#
        ));
        let p = pts(&i.layers[0].contours[0]);
        for (x, y) in &p {
            let r = ((x - center.0).powi(2) + (y - center.1).powi(2)).sqrt();
            assert!(
                (r - 10.0).abs() < 0.02,
                "grand arc {large} : ({x}, {y}) à {r}"
            );
        }
    }
    // Extrémité exacte même sur une égalité d'arrondi (1/512 d'unité).
    for k in 0..8 {
        let x = 30.0 + f64::from(k) + 1.0 / 512.0;
        let i = ok(&format!(
            r#"<path d="M14 24 A{r} {r} 17 0 1 {x} 24.5" stroke="black"/>"#,
            r = 3 + k
        ));
        let last = *pts(&i.layers[0].contours[0]).last().unwrap();
        assert_eq!(last, ((x * 256.0).round() / 256.0, 24.5), "arc {k}");
    }
    // Rayon trop petit : agrandi jusqu'à joindre les extrémités.
    let small = ok(r#"<path d="M14 24 A2 2 0 0 0 34 24" stroke="black"/>"#);
    let p = pts(&small.layers[0].contours[0]);
    assert!(
        p.iter().all(|(_, y)| *y >= 24.0 - 1e-9),
        "balayage 0 : par le bas"
    );
    assert!(p.iter().any(|(_, y)| *y > 33.9));
    // Rayon nul : une droite.
    let flat = ok(r#"<path d="M14 24 A0 5 0 0 1 34 24" stroke="black"/>"#);
    assert_eq!(
        pts(&flat.layers[0].contours[0]),
        vec![(14.0, 24.0), (34.0, 24.0)]
    );
}

#[test]
fn circles_and_ellipses_have_the_right_area() {
    let icon = ok(
        r##"<circle cx="24" cy="24" r="20" fill="#2F88FF"/><ellipse cx="24" cy="24" rx="20" ry="10" fill="#2F88FF"/>"##,
    );
    let pi = std::f64::consts::PI;
    for (i, expected) in [(0, pi * 400.0), (1, pi * 200.0)] {
        let a = filled_area(&icon, i);
        assert!(
            (a - expected).abs() < expected * 0.003,
            "{a} contre {expected}"
        );
    }
}

#[test]
fn rounded_rects_follow_svg_rules() {
    // Aire d'un rectangle arrondi : w·h − (4 − π)·rx·ry.
    let pi = std::f64::consts::PI;
    let icon = ok(
        r##"<rect x="4" y="8" width="40" height="30" rx="6" ry="3" fill="#2F88FF"/>
        <rect x="4" y="8" width="40" height="30" rx="5" fill="#2F88FF"/>
        <rect x="4" y="8" width="40" height="30" ry="5" fill="#2F88FF"/>
        <rect x="4" y="8" width="40" height="30" rx="100" ry="100" fill="#2F88FF"/>
        <rect x="4" y="8" width="40" height="30" rx="0" ry="7" fill="#2F88FF"/>"##,
    );
    let cases = [
        (0, 1200.0 - (4.0 - pi) * 18.0),
        // ry absent : vaut rx, et réciproquement.
        (1, 1200.0 - (4.0 - pi) * 25.0),
        (2, 1200.0 - (4.0 - pi) * 25.0),
        // Rayons ramenés à la moitié des côtés : une ellipse pleine.
        (3, pi * 20.0 * 15.0),
        // Un rayon nul : coins droits.
        (4, 1200.0),
    ];
    for (i, expected) in cases {
        let a = filled_area(&icon, i);
        assert!(
            (a - expected).abs() < expected * 0.003,
            "rect {i} : {a} contre {expected}"
        );
    }
    // Le contour part de (x + rx, y), comme le chemin équivalent de SVG.
    let p = pts(&icon.layers[0].contours[0]);
    assert_eq!(p[0], (10.0, 8.0));
    assert!(icon.layers[0].contours[0].closed);
    // Les droites gardent leur calage sur la grille, pas les coins.
    let c = &icon.layers[0].contours[0];
    assert!(c.vertices[0].snap_y && !c.vertices[0].snap_x);
    for layer in &icon.layers {
        let p = pts(&layer.contours[0]);
        assert!(
            p.iter()
                .all(|&(x, y)| (4.0..=44.0).contains(&x) && (8.0..=38.0).contains(&y)),
            "contour hors du rectangle : {p:?}"
        );
    }
}

#[test]
fn clip_rule_is_accepted_and_checked() {
    // Sans `clipPath` (hors du sous-ensemble), `clip-rule` n'a aucun effet :
    // il est lu, vérifié, et ne change pas le dessin.
    let with = ok(r##"<path d="M4 4H44V44H4Z" fill="#2F88FF" clip-rule="evenodd"/>"##);
    let without = ok(r##"<path d="M4 4H44V44H4Z" fill="#2F88FF"/>"##);
    assert_eq!(with, without);
    ok(r##"<g clip-rule="nonzero"><path d="M4 4H44V44H4Z" fill="#2F88FF"/></g>"##);
    assert_eq!(
        err(&svg(r#"<path d="M0 0" clip-rule="odd"/>"#)),
        ErrorKind::BadValue
    );
}

#[test]
fn lines_polylines_and_polygons() {
    let icon = ok(r#"<line x1="4" y1="4" x2="44" y2="4" stroke="black"/>
        <polyline points="4,10 20,10 20,30" stroke="black"/>
        <polygon points="4 40 44 40 24 44" stroke="black"/>"#);
    assert_eq!(icon.layers.len(), 3);
    assert!(!icon.layers[0].contours[0].closed);
    assert!(!icon.layers[1].contours[0].closed);
    assert!(icon.layers[2].contours[0].closed);
    assert_eq!(
        pts(&icon.layers[1].contours[0]),
        vec![(4.0, 10.0), (20.0, 10.0), (20.0, 30.0)]
    );
}

#[test]
fn snapping_marks_only_straight_axis_aligned_segments() {
    let icon = ok(r#"<path d="M4 4 H20 L30 14 V30 C30 40 20 40 10 40" stroke="black"/>"#);
    let c = &icon.layers[0].contours[0];
    let flags: Vec<(bool, bool)> = c.vertices.iter().map(|v| (v.snap_x, v.snap_y)).collect();
    assert_eq!(flags[0], (false, true), "début du segment horizontal");
    assert_eq!(flags[1], (false, true), "fin du segment horizontal");
    assert_eq!(flags[2], (true, false), "début du segment vertical");
    assert_eq!(
        flags[3],
        (true, false),
        "fin du segment vertical, début de la courbe"
    );
    assert!(
        flags[4..].iter().all(|f| *f == (false, false)),
        "points de courbe libres"
    );
}

#[test]
fn closing_on_a_curve_does_not_snap() {
    // La quadratique finale est droite mais n'est pas un segment droit :
    // la fermeture qui la remplace ne marque pas ses bouts.
    let icon = ok(r#"<path d="M4 4 H20 V20 H4 Q4 12 4 4 Z" stroke="black"/>"#);
    let c = &icon.layers[0].contours[0];
    assert!(c.closed);
    assert_eq!(c.vertices.len(), 4);
    assert!(!c.vertices[3].snap_x && c.vertices[3].snap_y);
    assert!(!c.vertices[0].snap_x && c.vertices[0].snap_y);
}

// -------------------------------------------------------- transformations

#[test]
fn transforms_compose_from_the_root() {
    let icon = ok(
        r#"<g transform="translate(10 0)"><g transform="scale(2)"><path d="M1 1L3 1" stroke="black" stroke-width="2"/></g></g>"#,
    );
    assert_eq!(
        pts(&icon.layers[0].contours[0]),
        vec![(12.0, 2.0), (16.0, 2.0)]
    );
    let LayerKind::Stroke(st) = icon.layers[0].kind else {
        panic!()
    };
    assert_eq!(st.width, Fixed::from_int(4), "épaisseur mise à l'échelle");
    let m = ok(r#"<path transform="matrix(0 1 -1 0 48 0)" d="M4 8L20 8" stroke="black"/>"#);
    assert_eq!(
        pts(&m.layers[0].contours[0]),
        vec![(40.0, 4.0), (40.0, 20.0)]
    );
    let r = ok(r#"<path transform="rotate(90 24 24)" d="M4 8L20 8" stroke="black"/>"#);
    assert_eq!(
        pts(&r.layers[0].contours[0]),
        vec![(40.0, 4.0), (40.0, 20.0)]
    );
    let one = ok(r#"<path transform="translate(5)" d="M1 1L2 2" stroke="black"/>"#);
    assert_eq!(
        pts(&one.layers[0].contours[0]),
        vec![(6.0, 1.0), (7.0, 2.0)]
    );
    let list = ok(r#"<path transform="translate(1,2) scale(3 4)" d="M1 1L2 2" stroke="black"/>"#);
    assert_eq!(
        pts(&list.layers[0].contours[0]),
        vec![(4.0, 6.0), (7.0, 10.0)]
    );
}

#[test]
fn view_box_origin_is_moved_to_zero() {
    let icon =
        parse(br#"<svg viewBox="-4 2 49 48"><path d="M-4 2L45 2" stroke="black"/></svg>"#).unwrap();
    assert_eq!(icon.width, Fixed::from_int(49));
    assert_eq!(
        pts(&icon.layers[0].contours[0]),
        vec![(0.0, 0.0), (49.0, 0.0)]
    );
}

// ----------------------------------------------------------------- refus

#[test]
fn unknown_or_unsupported_input_is_refused() {
    let cases: &[(&str, ErrorKind)] = &[
        (&svg("<script/>"), ErrorKind::UnknownElement),
        (
            &svg("<path d='M0 0'><g/></path>"),
            ErrorKind::UnknownElement,
        ),
        (&svg("<title>x</title>"), ErrorKind::UnknownElement),
        (
            &svg(r#"<path d="M0 0" onload="x"/>"#),
            ErrorKind::UnknownAttribute,
        ),
        (
            &svg(r#"<path d="M0 0" style="fill:red"/>"#),
            ErrorKind::UnknownAttribute,
        ),
        (&svg(r#"<path d="M0 0" fill="red"/>"#), ErrorKind::BadPaint),
        (
            &svg(r#"<path d="M0 0" fill="currentColor"/>"#),
            ErrorKind::BadPaint,
        ),
        (
            &svg(r#"<path d="M0 0" stroke="black" fill-opacity="0.5"/>"#),
            ErrorKind::BadValue,
        ),
        (
            &svg(r#"<path d="M0 0" stroke-linejoin="arcs"/>"#),
            ErrorKind::BadValue,
        ),
        (
            &svg(r#"<path d="M0 0" stroke-width="-1"/>"#),
            ErrorKind::BadValue,
        ),
        (
            &svg(r#"<rect width="4" height="4" rx="-1"/>"#),
            ErrorKind::BadValue,
        ),
        (
            &svg(r#"<rect width="4" height="4" ry="-1"/>"#),
            ErrorKind::BadValue,
        ),
        (&svg(r#"<path d="L0 0"/>"#), ErrorKind::BadPathData),
        (&svg(r#"<path d="M0 0 Z 4 4"/>"#), ErrorKind::BadPathData),
        (&svg(r#"<path d="M0 0 X 4 4"/>"#), ErrorKind::BadPathData),
        (
            &svg(r#"<path d="M0 0 A 1 1 0 2 0 4 4"/>"#),
            ErrorKind::BadPathData,
        ),
        (&svg(r#"<path d="M0 0 L1e400 0"/>"#), ErrorKind::BadNumber),
        (
            &svg(r#"<path d="M0 0 L 1 0" transform="skewX(10)"/>"#),
            ErrorKind::BadTransform,
        ),
        (
            &svg(r#"<path d="M0 0 L 1 0" transform="scale()"/>"#),
            ErrorKind::BadTransform,
        ),
        (
            &svg(r#"<path d="M0 0 L5000 0" stroke="black"/>"#),
            ErrorKind::OutOfRange,
        ),
        (&svg(r#"<path d="M0 0" fill="&amp;"/>"#), ErrorKind::Syntax),
        (&svg(r#"<path d="M0 0" d="M1 1"/>"#), ErrorKind::Syntax),
        (&svg("<g></path>"), ErrorKind::Syntax),
        (&svg("du texte"), ErrorKind::Syntax),
        (&svg("<path d='M0 0'"), ErrorKind::Syntax),
        (
            r#"<!DOCTYPE svg><svg viewBox="0 0 48 48"/>"#,
            ErrorKind::Syntax,
        ),
        (
            r#"<svg viewBox="0 0 48 48"/><svg viewBox="0 0 48 48"/>"#,
            ErrorKind::Syntax,
        ),
        (r#"<svg width="48"/>"#, ErrorKind::BadViewBox),
        (r#"<svg viewBox="0 0 0 48"/>"#, ErrorKind::BadViewBox),
        (r#"<svg viewBox="0 0 48"/>"#, ErrorKind::BadViewBox),
        (r#"<g/>"#, ErrorKind::UnknownElement),
        ("", ErrorKind::Syntax),
    ];
    for (text, kind) in cases {
        assert_eq!(err(text), *kind, "{text}");
    }
}

#[test]
fn error_offsets_point_into_the_input() {
    let text = svg(r#"<path d="M0 0"/><blink/>"#);
    let e = parse(text.as_bytes()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::UnknownElement);
    assert!(
        text[e.offset..].starts_with("<blink"),
        "décalage {}",
        e.offset
    );
}
