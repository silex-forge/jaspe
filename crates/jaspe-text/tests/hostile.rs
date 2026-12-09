//! Polices forgées : chaque garde du lecteur face à une structure
//! incohérente précise (en-têtes, métriques, `loca`, `cmap`, glyphes,
//! composites explosifs, `kern`, GPOS).
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

mod common;

use common::{FontBuilder, Glyph, Recorder, Seg, table_range};
use jaspe_text::{Font, FontError, GlyphId};

fn square() -> Glyph {
    Glyph::Simple {
        contours: vec![vec![
            (0, 0, true),
            (100, 0, true),
            (100, 100, true),
            (0, 100, true),
        ]],
        advance: 500,
    }
}

fn base() -> FontBuilder {
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 100 });
    fb.glyph(square());
    fb.glyph(square());
    fb.map('A', 1);
    fb
}

fn patch16(data: &mut [u8], at: usize, v: u16) {
    data[at..at + 2].copy_from_slice(&v.to_be_bytes());
}

#[test]
fn header_guards() {
    let good = base().build();
    assert!(Font::parse(&good).is_ok());
    let head = table_range(&good, b"head").start;
    for upem in [0, 15, 16_385] {
        let mut d = good.clone();
        patch16(&mut d, head + 18, upem);
        assert_eq!(
            Font::parse(&d).unwrap_err(),
            FontError::BadTable,
            "upem {upem}"
        );
    }
    let mut d = good.clone();
    d[head + 12] ^= 1;
    assert_eq!(
        Font::parse(&d).unwrap_err(),
        FontError::BadTable,
        "nombre magique"
    );
    // `loca` décroissante : 0, 0, L, L' → 0, L + 2, L, L'.
    let mut d = good.clone();
    let loca = table_range(&good, b"loca").start;
    let second = u32::from_be_bytes(d[loca + 8..loca + 12].try_into().unwrap());
    d[loca + 4..loca + 8].copy_from_slice(&(second + 2).to_be_bytes());
    assert_eq!(Font::parse(&d).unwrap_err(), FontError::BadTable, "loca");
    // `hmtx` trop courte d'un octet.
    let mut fb = base();
    fb.table(*b"hmtx", vec![0; 11]);
    assert_eq!(Font::parse(&fb.build()).unwrap_err(), FontError::BadTable);
    // Métriques plus nombreuses que les glyphes.
    let mut fb = base();
    fb.short_metrics(4);
    assert_eq!(Font::parse(&fb.build()).unwrap_err(), FontError::BadTable);
}

#[test]
fn table_count_is_bounded() {
    let with = |n: usize| {
        let mut fb = base();
        for i in 0..n {
            fb.table(
                [b'z', b'z', b'0' + (i / 10) as u8, b'0' + (i % 10) as u8],
                Vec::new(),
            );
        }
        fb.build()
    };
    // 7 tables construites + 57 vides = 64 : accepté ; 65 : refusé.
    assert!(Font::parse(&with(57)).is_ok());
    assert_eq!(Font::parse(&with(58)).unwrap_err(), FontError::BadTable);
}

#[test]
fn short_metrics_repeat_the_last_advance() {
    let mut fb = base();
    fb.short_metrics(2);
    let data = fb.build();
    let f = Font::parse(&data).unwrap();
    assert_eq!(f.advance(GlyphId(0)), 100);
    assert_eq!(f.advance(GlyphId(1)), 500);
    assert_eq!(
        f.advance(GlyphId(2)),
        500,
        "avance du dernier glyphe métrique"
    );
    assert_eq!(f.advance(GlyphId(3)), 0);
}

#[test]
fn cmap_targets_outside_the_font_are_absent() {
    let mut fb = base();
    fb.map('Z', 99);
    let data = fb.build();
    let f = Font::parse(&data).unwrap();
    assert_eq!(f.glyph_index('Z'), None);
    assert_eq!(f.glyph_index('A'), Some(GlyphId(1)));
    assert_eq!(f.glyph_index('\u{10FFFF}'), None, "après le dernier groupe");
}

/// Sous-table `cmap` de format 4 : (début, fin, delta, glyphes indirects).
fn format4(segs: &[(u16, u16, u16, Option<Vec<u16>>)]) -> Vec<u8> {
    let mut segs = segs.to_vec();
    segs.push((0xffff, 0xffff, 1, None));
    let n = segs.len();
    let mut t = Vec::new();
    let w = |t: &mut Vec<u8>, v: u16| t.extend_from_slice(&v.to_be_bytes());
    w(&mut t, 4);
    w(&mut t, 0);
    w(&mut t, 0);
    w(&mut t, (2 * n) as u16);
    for _ in 0..3 {
        w(&mut t, 0);
    }
    for s in &segs {
        w(&mut t, s.1);
    }
    w(&mut t, 0);
    for s in &segs {
        w(&mut t, s.0);
    }
    for s in &segs {
        w(&mut t, s.2);
    }
    let mut array: Vec<u16> = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        match &s.3 {
            Some(g) => {
                w(&mut t, (2 * (n - i) + 2 * array.len()) as u16);
                array.extend(g);
            }
            None => w(&mut t, 0),
        }
    }
    for g in array {
        w(&mut t, g);
    }
    let len = t.len() as u16;
    t[2..4].copy_from_slice(&len.to_be_bytes());
    t
}

#[test]
fn cmap_format4_and_record_choice() {
    // Deux enregistrements Unicode de format 4 : le premier gagne.
    let first = format4(&[
        (0x41, 0x42, 1, Some(vec![1, 0])),
        (0x61, 0x63, 0xffff - 0x5e, None),
    ]);
    let second = format4(&[(0x41, 0x42, 0, None)]);
    let mut cmap = Vec::new();
    for v in [0u16, 2, 0, 3] {
        cmap.extend_from_slice(&v.to_be_bytes());
    }
    cmap.extend_from_slice(&20u32.to_be_bytes());
    for v in [3u16, 1] {
        cmap.extend_from_slice(&v.to_be_bytes());
    }
    cmap.extend_from_slice(&(20 + first.len() as u32).to_be_bytes());
    cmap.extend(&first);
    cmap.extend(&second);
    let mut fb = base();
    fb.glyph(square());
    fb.table(*b"cmap", cmap);
    let data = fb.build();
    let f = Font::parse(&data).unwrap();
    // Indirect : 1 + delta 1 = 2 ; 0 indirect reste absent malgré le delta.
    assert_eq!(f.glyph_index('A'), Some(GlyphId(2)));
    assert_eq!(f.glyph_index('B'), None);
    // Direct : 'a' (0x61) + (0xffff − 0x5e) = 2 (mod 65 536).
    assert_eq!(f.glyph_index('a'), Some(GlyphId(2)));
    assert_eq!(f.glyph_index('b'), Some(GlyphId(3)));
    assert_eq!(f.glyph_index('d'), None, "entre deux segments");
    assert_eq!(f.glyph_index('@'), None, "avant le premier segment");
    assert_eq!(f.glyph_index('😀'), None, "hors du plan de base");
}

#[test]
fn contour_ending_on_its_start_is_not_closed_twice() {
    let mut fb = base();
    fb.glyph(Glyph::Simple {
        contours: vec![vec![(0, 0, true), (100, 0, true), (0, 0, true)]],
        advance: 0,
    });
    let data = fb.build();
    let f = Font::parse(&data).unwrap();
    let mut rec = Recorder::default();
    f.outline(GlyphId(3), &mut rec).unwrap();
    assert_eq!(
        rec.segs,
        vec![Seg::Move(0, 0), Seg::Line(100, 0), Seg::Line(0, 0)]
    );
}

#[test]
fn contour_ends_must_increase() {
    let mut fb = base();
    fb.glyph(Glyph::Simple {
        contours: vec![vec![(0, 0, true), (100, 0, true), (0, 50, true)], vec![]],
        advance: 0,
    });
    let data = fb.build();
    let f = Font::parse(&data).unwrap();
    assert_eq!(
        f.outline(GlyphId(3), &mut Recorder::default()),
        Err(FontError::BadGlyph)
    );
}

/// Composite brut : (drapeaux, glyphe, arguments en mots).
fn raw_composite(parts: &[(u16, u16, i16, i16)]) -> Glyph {
    let mut b = vec![0xff, 0xff, 0, 0, 0, 0, 0, 0, 0, 0];
    for (i, &(flags, g, x, y)) in parts.iter().enumerate() {
        let more = if i + 1 < parts.len() { 0x20 } else { 0 };
        b.extend_from_slice(&(flags | more).to_be_bytes());
        b.extend_from_slice(&g.to_be_bytes());
        b.extend_from_slice(&x.to_be_bytes());
        b.extend_from_slice(&y.to_be_bytes());
    }
    Glyph::Raw(b, 0)
}

#[test]
fn point_matching_components_stay_in_place() {
    let mut fb = base();
    // Mots, sans ARGS_ARE_XY_VALUES : (5, 5) désignent des points.
    fb.glyph(raw_composite(&[(0x0001, 1, 5, 5)]));
    let data = fb.build();
    let f = Font::parse(&data).unwrap();
    let mut rec = Recorder::default();
    f.outline(GlyphId(3), &mut rec).unwrap();
    assert_eq!(rec.segs.first(), Some(&Seg::Move(0, 0)));
}

#[test]
#[cfg_attr(
    miri,
    ignore = "70 000 composants : trop lent sous Miri, logique couverte sur l'hôte"
)]
fn exploding_composites_are_cut() {
    // Composants seulement : 16 fils vides par niveau, 5 niveaux.
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 0 });
    for level in 0..5u16 {
        fb.glyph(raw_composite(&[(0x0003, level, 0, 0); 16]));
    }
    let data = fb.build();
    let f = Font::parse(&data).unwrap();
    // 16 + 16² + 16³ = 4 368 composants : accepté ; 69 904 : coupé.
    assert!(f.outline(GlyphId(3), &mut Recorder::default()).is_ok());
    assert_eq!(
        f.outline(GlyphId(4), &mut Recorder::default()),
        Err(FontError::TooComplex)
    );
    // Points seulement : 14 copies d'un glyphe de 5 000 points.
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 0 });
    let pts: Vec<_> = (0..5000)
        .map(|i| ((i % 100) as i16, (i / 100) as i16, true))
        .collect();
    fb.glyph(Glyph::Simple {
        contours: vec![pts],
        advance: 0,
    });
    fb.glyph(raw_composite(&[(0x0003, 1, 0, 0); 13]));
    fb.glyph(raw_composite(&[(0x0003, 1, 0, 0); 14]));
    let data = fb.build();
    let f = Font::parse(&data).unwrap();
    assert!(
        f.outline(GlyphId(2), &mut Recorder::default()).is_ok(),
        "65 000 points"
    );
    assert_eq!(
        f.outline(GlyphId(3), &mut Recorder::default()),
        Err(FontError::TooComplex)
    );
}

#[test]
fn kern_subtables_other_than_horizontal_format0_are_skipped() {
    let mut fb = base();
    fb.kern(1, 2, -80);
    let good = fb.build();
    assert_eq!(
        Font::parse(&good).unwrap().kerning(GlyphId(1), GlyphId(2)),
        -80
    );
    let k = table_range(&good, b"kern").start;
    for coverage in [0x0003u16, 0x0005, 0x0101, 0x0000] {
        let mut d = good.clone();
        patch16(&mut d, k + 8, coverage);
        let f = Font::parse(&d).unwrap();
        assert_eq!(
            f.kerning(GlyphId(1), GlyphId(2)),
            0,
            "couverture {coverage:#x}"
        );
    }
}
