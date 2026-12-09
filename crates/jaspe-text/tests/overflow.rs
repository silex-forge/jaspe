//! Débordements d'entiers (constat I4 de la relecture n° 1) : positions
//! extrêmes saturées, jamais enroulées ni paniquées ; tailles bornées.

mod common;

use common::{FontBuilder, Glyph, table_range};
use jaspe_geom::{Fixed, Point};
use jaspe_raster::{Color, Surface};
use jaspe_text::{Font, GlyphCache, Layout, MAX_PX_PER_EM, Paragraph, Style, split_subpixel};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");

/// Sous Miri, des tailles réduites.
fn n(full: usize) -> usize {
    if cfg!(miri) { full / 1_000 } else { full }
}

/// Lignes rangées de haut en bas, ligne de base dans sa ligne.
fn assert_ordered(p: &Paragraph) {
    let mut prev = Fixed::ZERO;
    for (i, l) in p.lines().iter().enumerate() {
        assert!(l.top >= prev, "ligne {i} : top {:?} < {:?}", l.top, prev);
        assert!(
            l.baseline >= l.top,
            "ligne {i} : base {:?} < top {:?}",
            l.baseline,
            l.top
        );
        prev = l.top;
    }
}

#[test]
fn many_lines_saturate_without_wrapping() {
    // Cas de la relecture : 430 000 sauts de ligne de 20 px dépassent les
    // 8 388 607 px d'un 24.8.
    let f = [Font::parse(ATKINSON).unwrap()];
    let text = "\n".repeat(n(430_000));
    let p = Paragraph::new(&f, text.as_bytes(), &Style::new(14), &Layout::new(20));
    assert_eq!(p.lines().len(), n(430_000) + 1);
    assert_ordered(&p);
    // Même chose en trois lignes, par une hauteur de ligne énorme.
    let mut lay = Layout::new(20);
    lay.line_height = Fixed::from_raw(i32::MAX / 2);
    let p = Paragraph::new(&f, b"a\nb\nc\nd", &Style::new(14), &lay);
    assert_ordered(&p);
}

#[test]
fn line_height_and_size_are_bounded() {
    let f = [Font::parse(ATKINSON).unwrap()];
    let mut lay = Layout::new(20);
    lay.line_height = Fixed::from_raw(i32::MAX);
    let mut style = Style::new(14);
    style.size = Fixed::from_raw(i32::MAX);
    let p = Paragraph::new(&f, b"a\nb", &style, &lay);
    assert_eq!(p.style().size, Fixed::from_int(MAX_PX_PER_EM));
    assert_eq!(
        p.lines()[0].height,
        Fixed::from_int(jaspe_text::MAX_LINE_HEIGHT)
    );
    style.size = Fixed::from_raw(-5);
    lay.line_height = Fixed::from_raw(-5);
    let p = Paragraph::new(&f, b"a\nb", &style, &lay);
    assert_eq!(p.style().size, Fixed::ZERO);
    assert_ordered(&p);
}

#[test]
fn drawing_at_the_edges_does_not_overflow() {
    // Glyphes manquants (cadres) et glyphes dessinés aux bords du plan.
    let f = [Font::parse(ATKINSON).unwrap()];
    let mut style = Style::new(14);
    style.size = Fixed::from_raw(i32::MAX);
    let p = Paragraph::new(&f, "a\u{5d0}b".as_bytes(), &style, &Layout::new(20));
    let mut s = Surface::new(8, 8, Color::rgb(0, 0, 0)).unwrap();
    let mut cache = GlyphCache::new(1 << 16);
    for origin in [
        Point::new(i32::MAX, i32::MAX),
        Point::new(i32::MIN, i32::MIN),
        Point::new(i32::MAX, i32::MIN),
    ] {
        let mut c = s.canvas();
        p.draw(
            &f,
            &mut cache,
            0,
            &mut c,
            origin,
            Color::rgb(255, 255, 255),
            Color::rgb(255, 0, 0),
        )
        .unwrap();
    }
}

#[test]
fn hostile_vertical_metrics_do_not_overflow() {
    // Police forgée : 16 unités par em, ascendante de -32 768 unités ; la
    // ligne de base tombe à des millions de pixels au-dessus du haut.
    let mut fb = FontBuilder::new(16);
    fb.glyph(Glyph::Empty { advance: 8 });
    let mut data = fb.build();
    let hhea = table_range(&data, b"hhea");
    data[hhea.start + 4..hhea.start + 6].copy_from_slice(&i16::MIN.to_be_bytes());
    let f = [Font::parse(&data).unwrap()];
    let mut style = Style::new(14);
    style.size = Fixed::from_int(MAX_PX_PER_EM);
    // « x » n'est pas dans la police : un cadre de glyphe manquant.
    let p = Paragraph::new(&f, b"x\nx", &style, &Layout::new(20));
    let mut s = Surface::new(8, 8, Color::rgb(0, 0, 0)).unwrap();
    let mut cache = GlyphCache::new(1 << 16);
    for origin in [
        Point::new(0, i32::MIN),
        Point::new(0, i32::MAX),
        Point::new(0, 0),
    ] {
        let mut c = s.canvas();
        p.draw(
            &f,
            &mut cache,
            0,
            &mut c,
            origin,
            Color::rgb(255, 255, 255),
            Color::rgb(255, 0, 0),
        )
        .unwrap();
    }
}

#[test]
fn split_subpixel_saturates() {
    assert_eq!(split_subpixel(Fixed::from_raw(i32::MAX)), (8_388_608, 0));
    assert_eq!(split_subpixel(Fixed::from_raw(i32::MIN)), (-8_388_608, 0));
    assert_eq!(split_subpixel(Fixed::from_raw(-32)), (0, 0));
    assert_eq!(split_subpixel(Fixed::from_raw(-33)), (-1, 3));
    assert_eq!(split_subpixel(Fixed::from_raw(96)), (0, 2));
}

#[test]
fn fixed_round_is_nearest_and_saturates() {
    assert_eq!(Fixed::from_raw(127).round(), 0);
    assert_eq!(Fixed::from_raw(128).round(), 1);
    assert_eq!(Fixed::from_raw(-128).round(), 0);
    assert_eq!(Fixed::from_raw(-129).round(), -1);
    assert_eq!(Fixed::from_raw(i32::MAX).round(), 8_388_608);
    assert_eq!(Fixed::from_raw(i32::MIN).round(), -8_388_608);
}
