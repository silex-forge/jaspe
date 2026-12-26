//! Surface, aplats, formes de la charte, mélange, copie de bloc.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::{
    ITER, SENTINEL, assert_untouched_outside, color, hostile_rect, pan_near, r, rect_near, to_ppm,
};
use jaspe_geom::{PanRect, Point, Rect, Scale, Size};
use jaspe_raster::{Canvas, CanvasError, Color, Mask, Surface, blend};
use jaspe_testkit::{Rng, assert_reference};

// ---------------------------------------------------------------- format

#[test]
fn pixels_are_bgra_in_memory() {
    let c = Color::rgb(0x01, 0x02, 0x03);
    assert_eq!(c.argb(), 0xff01_0203);
    assert_eq!(c.argb().to_le_bytes(), [0x03, 0x02, 0x01, 0xff]);
    assert_eq!((c.r(), c.g(), c.b()), (1, 2, 3));
    assert_eq!(
        Color::from_argb(0x0012_3456).argb(),
        0xff12_3456,
        "toujours opaque"
    );
}

#[test]
fn canvas_checks_stride_and_length() {
    let mut buf = vec![0u32; 10 * 4];
    assert_eq!(
        Canvas::new(&mut buf, 10, 4, 9).err(),
        Some(CanvasError::StrideTooSmall)
    );
    assert_eq!(
        Canvas::new(&mut buf, 10, 5, 10).err(),
        Some(CanvasError::BufferTooSmall)
    );
    assert_eq!(
        Canvas::new(&mut buf, Canvas::MAX_DIM + 1, 1, 100_000).err(),
        Some(CanvasError::TooLarge)
    );
    assert_eq!(
        Canvas::new(&mut buf, 1, 2, usize::MAX).err(),
        Some(CanvasError::BufferTooSmall)
    );
    // Le dernier rang n'a pas besoin de son remplissage.
    let mut tight = vec![0u32; 12 * 3 + 10];
    let c = Canvas::new(&mut tight, 10, 4, 12).unwrap();
    assert_eq!((c.width(), c.height()), (10, 4));
    assert_eq!(c.bounds(), r(0, 0, 10, 4));
    let mut empty: Vec<u32> = Vec::new();
    assert!(Canvas::new(&mut empty, 0, 0, 0).is_ok());
    assert_eq!(
        Surface::new(Canvas::MAX_DIM + 1, 1, SENTINEL).err(),
        Some(CanvasError::TooLarge)
    );
}

#[test]
fn stride_padding_is_never_written() {
    let mut buf = vec![7u32; 6 * 4];
    let mut c = Canvas::new(&mut buf, 4, 4, 6).unwrap();
    c.fill_rect(r(-10, -10, 100, 100), Color::rgb(1, 1, 1));
    for (i, v) in buf.iter().enumerate() {
        let x = i % 6;
        assert_eq!(*v == 7, x >= 4, "indice {i}");
    }
}

// ---------------------------------------------------------------- aplats et formes

/// Applique une opération puis compare, pixel par pixel, à un modèle naïf.
fn check_against_model(
    seed: u64,
    w: u32,
    h: u32,
    clip: PanRect,
    op: impl Fn(&mut Canvas<'_>),
    model: impl Fn(Point) -> Option<Color>,
) {
    let mut s = Surface::new(w, h, SENTINEL).unwrap();
    {
        let mut c = s.canvas();
        c.set_clip(clip);
        op(&mut c);
    }
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let p = Point::new(x, y);
            let want = match model(p) {
                Some(c) if clip.contains(p) => c.argb(),
                _ => SENTINEL.argb(),
            };
            assert_eq!(s.pixel(x, y), Some(want), "({x}, {y}), graine {seed:#x}");
        }
    }
}

#[test]
fn fill_rect_matches_model_under_any_clip() {
    let mut rng = Rng::from_env(0x7a5_0001);
    for _ in 0..ITER / 10 {
        let (rect, clip, c) = (
            rect_near(&mut rng, 24, 16),
            pan_near(&mut rng, 24, 16),
            color(&mut rng),
        );
        check_against_model(
            rng.seed(),
            24,
            16,
            clip,
            |cv| cv.fill_rect(rect, c),
            |p| rect.contains(p).then_some(c),
        );
    }
}

#[test]
fn fill_pan_matches_model_under_any_clip() {
    let mut rng = Rng::from_env(0x7a5_0002);
    for _ in 0..ITER / 10 {
        let (shape, clip, c) = (
            pan_near(&mut rng, 24, 16),
            pan_near(&mut rng, 24, 16),
            color(&mut rng),
        );
        check_against_model(
            rng.seed(),
            24,
            16,
            clip,
            |cv| cv.fill_pan(&shape, c),
            |p| shape.contains(p).then_some(c),
        );
    }
}

#[test]
fn stroke_pan_is_outer_minus_inner() {
    let mut rng = Rng::from_env(0x7a5_0003);
    for _ in 0..ITER / 10 {
        let (shape, clip, c) = (
            pan_near(&mut rng, 24, 16),
            pan_near(&mut rng, 24, 16),
            color(&mut rng),
        );
        let width = rng.range_i32(0, 5) as u32;
        let inner = shape.inset(width as i32);
        check_against_model(
            rng.seed(),
            24,
            16,
            clip,
            |cv| cv.stroke_pan(&shape, width, c),
            |p| (width > 0 && shape.contains(p) && !inner.contains(p)).then_some(c),
        );
    }
}

/// La strate n'écrit que la bande que la surface ne recouvrira pas ;
/// strate puis surface = forme décalée puis surface (peintre complet).
#[test]
fn strate_paints_only_what_the_surface_leaves_visible() {
    let mut rng = Rng::from_env(0x7a5_0004);
    for _ in 0..ITER / 10 {
        let (shape, clip) = (pan_near(&mut rng, 24, 16), pan_near(&mut rng, 24, 16));
        let (sc, fc) = (color(&mut rng), color(&mut rng));
        let offset = rng.range_i32(0, 6) as u32;
        let shadow = shape.translate(0, offset as i32);
        check_against_model(
            rng.seed(),
            24,
            16,
            clip,
            |cv| cv.fill_strate(&shape, offset, sc),
            |p| (shadow.contains(p) && !shape.contains(p)).then_some(sc),
        );
        let mut fast = Surface::new(24, 16, SENTINEL).unwrap();
        let mut full = fast.clone();
        {
            let mut c = fast.canvas();
            c.set_clip(clip);
            c.fill_strate(&shape, offset, sc);
            c.fill_pan(&shape, fc);
        }
        {
            let mut c = full.canvas();
            c.set_clip(clip);
            c.fill_pan(&shadow, sc);
            c.fill_pan(&shape, fc);
        }
        assert_eq!(fast, full, "graine {:#x}", rng.seed());
    }
}

/// Une fenêtre de la charte (6.1) et ses contrôles, à 1× : strate de 4,
/// pans de 6, contour 1 px ; bouton à pans de 2 ; menu à pans de 4, strate
/// de 2. Image relue à l'œil (escaliers réguliers, strate sous la forme
/// seulement, aucun pixel oblique hors des pans).
#[test]
fn charter_shapes_match_reference() {
    let bureau = Color::from_argb(0x18_1c21);
    let surface = Color::from_argb(0x1f_2329);
    let eleve = Color::from_argb(0x28_2d32);
    let bordure = Color::from_argb(0x3f_444a);
    let bordure_forte = Color::from_argb(0x7b_8187);
    let strate = Color::from_argb(0x08_0d11);
    let champ = Color::from_argb(0x19_1d22);
    let mut s = Surface::new(64, 48, bureau).unwrap();
    let mut c = s.canvas();
    let window = PanRect::new(r(2, 2, 46, 40), 6);
    c.fill_strate(&window, 4, strate);
    c.fill_pan(&window, surface);
    c.stroke_pan(&window, 1, bordure);
    let button = PanRect::new(r(6, 8, 26, 16), 2);
    c.fill_pan(&button, champ);
    c.stroke_pan(&button, 1, bordure_forte);
    let menu = PanRect::new(r(30, 20, 60, 42), 4);
    c.fill_strate(&menu, 2, strate);
    c.fill_pan(&menu, eleve);
    c.stroke_pan(&menu, 1, bordure);
    assert_reference("charter_shapes", &to_ppm(&s));
}

#[test]
fn pan_stairs_match_reference() {
    let mut s = Surface::new(40, 16, Color::rgb(0, 0, 0)).unwrap();
    let mut c = s.canvas();
    for (i, p) in [2u32, 4, 6].into_iter().enumerate() {
        let x = 1 + 13 * i as i32;
        c.fill_pan(
            &PanRect::new(r(x, 1, x + 12, 15), p),
            Color::rgb(255, 255, 255),
        );
    }
    assert_reference("pan_stairs", &to_ppm(&s));
}

// ---------------------------------------------------------------- mélange

fn blend_model(s: u8, d: u8, a: u8) -> u8 {
    let num = u32::from(s) * u32::from(a) + u32::from(d) * (255 - u32::from(a));
    ((num + 127) / 255) as u8
}

#[test]
fn blend_is_exactly_rounded_per_channel() {
    let step = if cfg!(miri) { 51 } else { 1 };
    for a in (0..=255u8).step_by(step) {
        for sv in (0..=255u8).step_by(step) {
            for dv in (0..=255u8).step_by(if cfg!(miri) { 85 } else { 3 }) {
                let src = Color::rgb(sv, 255 - sv, dv);
                let dst = Color::rgb(dv, sv, 255 - dv).argb();
                let out = blend(dst, src, a);
                let want = Color::rgb(
                    blend_model(sv, dv, a),
                    blend_model(255 - sv, sv, a),
                    blend_model(dv, 255 - dv, a),
                );
                assert_eq!(out, want.argb(), "a {a}, s {sv}, d {dv}");
            }
        }
    }
}

#[test]
fn blend_endpoints_are_exact() {
    let src = Color::rgb(10, 200, 30);
    assert_eq!(blend(0xff00_0000, src, 255), src.argb());
    assert_eq!(blend(0xff01_0203, src, 0), 0xff01_0203);
}

#[test]
fn blend_span_composites_coverage_and_respects_clip() {
    let mut rng = Rng::from_env(0x7a5_0005);
    for _ in 0..ITER / 10 {
        let clip = pan_near(&mut rng, 24, 16);
        let c = color(&mut rng);
        let x = rng.range_i32(-30, 30);
        let y = rng.range_i32(-3, 18);
        let cov: Vec<u8> = (0..rng.range_i32(0, 40))
            .map(|_| rng.next_u32() as u8)
            .collect();
        let mut s = Surface::new(24, 16, SENTINEL).unwrap();
        let before = s.clone();
        {
            let mut cv = s.canvas();
            cv.set_clip(clip);
            cv.blend_span(x, y, &cov, c);
        }
        assert_untouched_outside(&s, &clip, &before, rng.seed());
        for (i, a) in cov.iter().enumerate() {
            let p = Point::new(x + i as i32, y);
            if clip.contains(p) && s.bounds().contains(p) {
                assert_eq!(s.pixel(p.x, p.y), Some(blend(SENTINEL.argb(), c, *a)));
            }
        }
    }
}

#[test]
fn blend_mask_tints_and_clips() {
    let mut mask = Mask::new(3, 2).unwrap();
    mask.data_mut().copy_from_slice(&[0, 128, 255, 255, 64, 0]);
    let mut s = Surface::new(4, 3, Color::rgb(0, 0, 0)).unwrap();
    {
        let mut c = s.canvas();
        c.set_clip(PanRect::plain(r(0, 0, 4, 2)));
        c.blend_mask(&mask.view(), Point::new(1, 1), Color::rgb(255, 255, 255));
    }
    let row1: Vec<u32> = (0..4).map(|x| s.pixel(x, 1).unwrap() & 0xff).collect();
    assert_eq!(row1, [0, 0, 128, 255]);
    let row2: Vec<u32> = (0..4).map(|x| s.pixel(x, 2).unwrap() & 0xff).collect();
    assert_eq!(row2, [0, 0, 0, 0], "rang hors du rognage");
}

// ---------------------------------------------------------------- copie de bloc

#[test]
fn blit_copies_the_clipped_intersection() {
    let mut rng = Rng::from_env(0x7a5_0006);
    let mut src = Surface::new(20, 12, SENTINEL).unwrap();
    for y in 0..12 {
        for x in 0..20 {
            src.canvas()
                .fill_rect(r(x, y, x + 1, y + 1), Color::rgb(x as u8, y as u8, 99));
        }
    }
    for _ in 0..ITER / 10 {
        let clip = pan_near(&mut rng, 24, 16);
        let src_rect = rect_near(&mut rng, 20, 12);
        let at = Point::new(rng.range_i32(-25, 30), rng.range_i32(-15, 20));
        check_against_model(
            rng.seed(),
            24,
            16,
            clip,
            |cv| cv.blit(&src.pixels(), src_rect, at),
            |p| {
                let sp = Point::new(p.x - at.x + src_rect.x0(), p.y - at.y + src_rect.y0());
                (src_rect.contains(sp) && src.bounds().contains(sp))
                    .then(|| Color::from_argb(src.pixel(sp.x, sp.y).unwrap()))
            },
        );
    }
}

// ---------------------------------------------------------------- entrées hostiles

#[test]
fn hostile_geometry_never_panics_nor_writes_outside_clip() {
    let mut rng = Rng::from_env(0x7a5_0007);
    let src = Surface::new(8, 8, Color::rgb(1, 2, 3)).unwrap();
    let mut mask = Mask::new(5, 5).unwrap();
    mask.data_mut().fill(200);
    for _ in 0..ITER {
        let clip = if rng.coin() {
            PanRect::new(hostile_rect(&mut rng), rng.next_u32())
        } else {
            pan_near(&mut rng, 16, 12)
        };
        let shape = PanRect::new(hostile_rect(&mut rng), rng.next_u32());
        let c = color(&mut rng);
        let mut s = Surface::new(16, 12, SENTINEL).unwrap();
        let before = s.clone();
        {
            let mut cv = s.canvas();
            cv.set_clip(clip);
            cv.fill_rect(hostile_rect(&mut rng), c);
            cv.fill_pan(&shape, c);
            cv.stroke_pan(&shape, rng.next_u32(), c);
            cv.fill_strate(&shape, rng.next_u32(), c);
            let at = Point::new(rng.hostile_i32(), rng.hostile_i32());
            cv.blit(&src.pixels(), hostile_rect(&mut rng), at);
            cv.blend_mask(&mask.view(), at, c);
            cv.blend_span(rng.hostile_i32(), rng.hostile_i32(), &[255; 7], c);
        }
        assert_untouched_outside(&s, &clip, &before, rng.seed());
    }
}

#[test]
fn clip_is_reset_to_the_whole_canvas() {
    let mut s = Surface::new(4, 4, SENTINEL).unwrap();
    let mut c = s.canvas();
    c.set_clip(PanRect::plain(Rect::EMPTY));
    c.fill_rect(r(0, 0, 4, 4), Color::rgb(0, 0, 0));
    c.reset_clip();
    assert_eq!(c.clip(), PanRect::plain(r(0, 0, 4, 4)));
    c.fill_rect(r(0, 0, 1, 1), Color::rgb(0, 0, 0));
    assert_eq!(s.pixel(0, 0), Some(0xff00_0000));
    assert_eq!(s.pixel(1, 0), Some(SENTINEL.argb()));
}

/// Un pilote d'écran lit les pixels rangée par rangée, sans passer par un
/// canevas : largeur, hauteur, et la rangée `y` (rien hors de l'image).
#[test]
fn pixels_can_be_read_row_by_row() {
    let data: Vec<u32> = (0..12).collect();
    // 3 × 2 pixels dans des rangées de 5 : le reste de chaque rangée
    // n'appartient pas à l'image.
    let px = jaspe_raster::Pixels::new(&data, 3, 2, 5).unwrap();
    assert_eq!((px.width(), px.height()), (3, 2));
    assert_eq!(px.pixel_row(0), Some(&[0, 1, 2][..]));
    assert_eq!(px.pixel_row(1), Some(&[5, 6, 7][..]));
    assert_eq!(px.pixel_row(2), None);
    assert_eq!(px.pixel_row(u32::MAX), None);
}

// ---------------------------------------------------------------- échelle

fn scale(f: u8) -> Scale {
    Scale::new(f).expect("échelle valide")
}

/// Pixels de `s` qui ne valent pas `back`, en (x, y).
fn painted(s: &Surface, back: Color) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    for y in 0..s.height() as i32 {
        for x in 0..s.width() as i32 {
            if s.pixel(x, y) != Some(back.argb()) {
                out.push((x, y));
            }
        }
    }
    out
}

#[test]
fn a_canvas_starts_at_scale_one_and_a_surface_gives_its_own() {
    let back = Color::rgb(0, 0, 0);
    let mut plain = Surface::new(9, 7, back).unwrap();
    assert_eq!(plain.scale(), Scale::ONE);
    assert_eq!(plain.canvas().scale(), Scale::ONE);
    assert_eq!(plain.logical_size(), Size::new(9, 7));
    let mut s = plain.with_scale(scale(2));
    assert_eq!(s.scale(), scale(2));
    assert_eq!((s.width(), s.height()), (9, 7), "dimensions en pixels");
    assert_eq!(s.logical_size(), Size::new(4, 3), "arrondi vers le bas");
    let c = s.canvas();
    assert_eq!(c.scale(), scale(2));
    assert_eq!(c.logical_size(), Size::new(4, 3));
    assert_eq!((c.width(), c.height()), (9, 7));
    assert_eq!(c.clip(), PanRect::plain(r(0, 0, 9, 7)), "rognage en pixels");
    let s = Surface::scaled(Size::new(5, 4), scale(3), back).unwrap();
    assert_eq!((s.width(), s.height()), (15, 12));
    assert_eq!(s.logical_size(), Size::new(5, 4));
    assert_eq!(
        Surface::scaled(Size::new(Canvas::MAX_DIM, 1), scale(2), back).err(),
        Some(CanvasError::TooLarge)
    );
}

#[test]
fn a_scaled_canvas_multiplies_a_rectangle() {
    let (back, ink) = (Color::rgb(0, 0, 0), Color::rgb(255, 0, 0));
    for f in 1..=4u8 {
        let n = i32::from(f);
        let mut s = Surface::scaled(Size::new(6, 5), scale(f), back).unwrap();
        s.canvas().fill_rect(r(1, 2, 3, 4), ink);
        let mut want = Vec::new();
        for y in 2 * n..4 * n {
            for x in n..3 * n {
                want.push((x, y));
            }
        }
        assert_eq!(painted(&s, back), want, "échelle {f}");
    }
}

/// Une forme dessinée à l'échelle `f` donne les pixels de la même forme,
/// multipliée d'avance, sur un canevas à l'échelle 1 : pans, traits et
/// décalage de la strate compris.
#[test]
fn scaled_shapes_match_shapes_scaled_beforehand() {
    let (back, ink) = (Color::rgb(10, 20, 30), Color::rgb(200, 100, 50));
    let shape = PanRect::new(r(2, 1, 14, 11), 3);
    for f in 2..=3u8 {
        let sc = scale(f);
        let big = sc.pan_rect(&shape);
        let size = Size::new(18, 16);
        let pair = |draw: &dyn Fn(&mut Canvas<'_>, &PanRect, u32)| {
            let mut scaled = Surface::scaled(size, sc, back).unwrap();
            draw(&mut scaled.canvas(), &shape, 1);
            let mut plain = Surface::new(scaled.width(), scaled.height(), back).unwrap();
            draw(&mut plain.canvas(), &big, u32::from(f));
            assert_ne!(painted(&plain, back), Vec::new());
            assert_eq!(scaled.data(), plain.data(), "échelle {f}");
        };
        pair(&|c, p, _| c.fill_pan(p, ink));
        pair(&|c, p, unit| c.stroke_pan(p, 2 * unit, ink));
        pair(&|c, p, unit| c.fill_strate(p, 2 * unit, ink));
    }
}

#[test]
fn a_scaled_canvas_multiplies_its_clip() {
    let (back, ink) = (Color::rgb(0, 0, 0), Color::rgb(0, 255, 0));
    let mut s = Surface::scaled(Size::new(8, 8), scale(2), back).unwrap();
    let mut c = s.canvas();
    c.set_clip(PanRect::new(r(1, 1, 7, 7), 2));
    assert_eq!(c.clip(), PanRect::new(r(2, 2, 14, 14), 4));
    c.fill_rect(r(0, 0, 8, 8), ink);
    c.reset_clip();
    assert_eq!(c.clip(), PanRect::plain(r(0, 0, 16, 16)));
    let mut plain = Surface::new(16, 16, back).unwrap();
    plain
        .canvas()
        .fill_pan(&PanRect::new(r(2, 2, 14, 14), 4), ink);
    assert_eq!(s.data(), plain.data());
}

/// Les pixels (copies, masques, plages) ne sont pas multipliés : un
/// glyphe ou une image rendus à l'échelle se posent au pixel.
#[test]
fn a_scaled_canvas_leaves_pixel_operations_alone() {
    let (back, ink) = (Color::rgb(0, 0, 0), Color::rgb(255, 255, 255));
    let src = Surface::new(2, 2, ink).unwrap();
    let mut s = Surface::scaled(Size::new(4, 4), scale(2), back).unwrap();
    let mut c = s.canvas();
    c.blit(&src.pixels(), src.bounds(), Point::new(1, 1));
    c.blend_span(5, 6, &[255, 255], ink);
    assert_eq!(
        painted(&s, back),
        vec![(1, 1), (2, 1), (1, 2), (2, 2), (5, 6), (6, 6)]
    );
    // Changer l'échelle en route ne déplace pas le rognage posé.
    let mut s = Surface::scaled(Size::new(4, 4), scale(2), back).unwrap();
    let mut c = s.canvas();
    c.set_clip(PanRect::plain(r(1, 1, 2, 2)));
    c.set_scale(Scale::ONE);
    assert_eq!(c.clip(), PanRect::plain(r(2, 2, 4, 4)));
    c.fill_rect(r(0, 0, 8, 8), ink);
    assert_eq!(painted(&s, back), vec![(2, 2), (3, 2), (2, 3), (3, 3)]);
}

/// Un tampon qui a porté un secret montré est mis à zéro avant d'être lâché.
#[test]
fn a_wiped_surface_holds_only_zeros() {
    let mut s = Surface::new(8, 4, Color::from_argb(0xFF33_6699)).unwrap();
    assert!(s.data().iter().any(|p| *p != 0));
    s.wipe();
    assert!(s.data().iter().all(|p| *p == 0));
}

#[test]
fn moved_rows_match_a_copy_made_apart() {
    let mut rng = Rng::from_env(0x7a5_0860);
    for _ in 0..60 {
        let (w, h) = (17_i32, 13_i32);
        let mut s = Surface::new(17, 13, Color::rgb(0, 0, 0)).unwrap();
        for y in 0..h {
            for x in 0..w {
                let c = Color::rgb(x as u8, y as u8, 7);
                s.canvas().fill_rect(Rect::from_ltrb(x, y, x + 1, y + 1), c);
            }
        }
        let before = s.data().to_vec();
        let (rect, dy) = if rng.range_i32(0, 4) == 0 {
            (hostile_rect(&mut rng), rng.hostile_i32())
        } else {
            let (x, y) = (rng.range_i32(-3, w), rng.range_i32(-3, h));
            let (dx, dh) = (rng.range_i32(0, 20), rng.range_i32(0, 16));
            (Rect::from_ltrb(x, y, x + dx, y + dh), rng.range_i32(-h, h))
        };
        s.canvas().move_rows(rect, dy);
        for y in 0..h {
            for x in 0..w {
                let from = i64::from(y) - i64::from(dy);
                let moved =
                    (0..i64::from(h)).contains(&from) && rect.contains(Point::new(x, from as i32));
                let from = if moved { from as i32 } else { y };
                assert_eq!(
                    s.data()[(y * w + x) as usize],
                    before[(from * w + x) as usize],
                    "{rect:?} de {dy} en ({x}, {y})"
                );
            }
        }
    }
}
