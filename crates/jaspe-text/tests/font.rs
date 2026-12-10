//! Lecture des polices : vraies polices de la charte (Atkinson Hyperlegible
//! Next, JetBrains Mono, dans le dépôt), polices minimales construites ici
//! (cmap 12, composites, boucles, `kern`), entrées hostiles.
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

mod common;

use common::{FontBuilder, Glyph, Gpos, Recorder, Seg};
use jaspe_text::{Font, FontError, GlyphId, MAX_COMPOSITE_DEPTH};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
const MONO: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono[wght].ttf");

// ---------------------------------------------------------- vraies polices

#[test]
fn charter_fonts_load_with_their_metrics() {
    let a = Font::parse(ATKINSON).unwrap();
    assert_eq!(a.units_per_em(), 1000);
    assert_eq!(a.glyph_count(), 392);
    let m = Font::parse(MONO).unwrap();
    assert_eq!(m.units_per_em(), 1000);
    assert_eq!(m.glyph_count(), 1179);
    for f in [&a, &m] {
        let v = f.vmetrics();
        assert!(v.ascender > 0 && v.descender < 0, "{v:?}");
    }
}

#[test]
fn cmap_maps_latin_and_french_letters() {
    let a = Font::parse(ATKINSON).unwrap();
    for c in "AaZz09éèêàçœÉ«»…’€".chars() {
        let g = a.glyph_index(c).unwrap_or_else(|| panic!("{c} absent"));
        assert!(g.0 > 0 && usize::from(g.0) < a.glyph_count());
    }
    assert_eq!(a.glyph_index('\u{10FFFF}'), None);
    assert_ne!(a.glyph_index('a'), a.glyph_index('b'));
    let m = Font::parse(MONO).unwrap();
    // Filets et blocs du terminal (charte 3.1).
    for c in ['─', '│', '┼', '█', '▀'] {
        assert!(m.glyph_index(c).is_some(), "{c}");
    }
}

#[test]
fn monospace_advances_are_equal() {
    let m = Font::parse(MONO).unwrap();
    let w = m.advance(m.glyph_index('i').unwrap());
    for c in "MW0il.─".chars() {
        assert_eq!(m.advance(m.glyph_index(c).unwrap()), w, "{c}");
    }
    let a = Font::parse(ATKINSON).unwrap();
    let (i, mm) = (a.glyph_index('i').unwrap(), a.glyph_index('M').unwrap());
    assert!(a.advance(mm) > a.advance(i));
}

#[test]
fn outlines_are_closed_and_inside_their_bounds() {
    for data in [ATKINSON, MONO] {
        let f = Font::parse(data).unwrap();
        let step = if cfg!(miri) { 41 } else { 1 };
        for gid in (0..f.glyph_count() as u16).step_by(step) {
            let mut rec = Recorder::default();
            let bounds = f.outline(GlyphId(gid), &mut rec).unwrap();
            if rec.segs.is_empty() {
                continue;
            }
            let b = bounds.unwrap();
            // Chaque contour finit fermé ; tout point de passage dans
            // l'englobant déclaré (les contrôles peuvent en sortir).
            assert_eq!(
                rec.segs
                    .iter()
                    .filter(|s| matches!(s, Seg::Move(..)))
                    .count(),
                rec.closes
            );
            for (x, y) in rec.on_curve_points() {
                assert!(
                    x >= b.x_min - 1 && x <= b.x_max + 1 && y >= b.y_min - 1 && y <= b.y_max + 1,
                    "glyphe {gid} : ({x}, {y}) hors de {b:?}"
                );
            }
        }
    }
}

#[test]
fn accented_letters_use_composites() {
    let a = Font::parse(ATKINSON).unwrap();
    let mut plain = Recorder::default();
    let mut accented = Recorder::default();
    a.outline(a.glyph_index('e').unwrap(), &mut plain).unwrap();
    a.outline(a.glyph_index('é').unwrap(), &mut accented)
        .unwrap();
    // « é » = « e » + accent : plus de contours, ceux de « e » inclus.
    assert!(accented.closes > plain.closes);
}

#[test]
fn gpos_kerning_is_read() {
    let a = Font::parse(ATKINSON).unwrap();
    let g = |c| a.glyph_index(c).unwrap();
    // Valeurs relevées indépendamment (FontForge, classes de crénage de
    // la recherche 0) : paires classes contre classes, format 2.
    let pairs = [
        (('A', 'V'), -40),
        (('T', 'o'), -80),
        (('V', 'a'), -23),
        (('L', 'T'), -70),
        (('l', 'l'), -5),
        (('o', 'o'), 3),
    ];
    for ((l, r), v) in pairs {
        assert_eq!(a.kerning(g(l), g(r)), v, "{l}{r}");
    }
    assert_eq!(a.kerning(g('A'), g('A')), 20);
    // Une police à chasse fixe ne crène pas les lettres.
    let m = Font::parse(MONO).unwrap();
    let gm = |c| m.glyph_index(c).unwrap();
    assert_eq!(m.kerning(gm('A'), gm('V')), 0);
}

// ------------------------------------------------------- polices minimales

fn square(x: i16) -> Glyph {
    Glyph::Simple {
        contours: vec![vec![
            (x, 0, true),
            (x + 100, 0, true),
            (x + 100, 100, true),
            (x, 100, true),
        ]],
        advance: 500,
    }
}

#[test]
fn minimal_font_with_cmap12_and_quadratics() {
    let mut fb = FontBuilder::new(1024);
    fb.glyph(Glyph::Empty { advance: 300 }); // .notdef
    fb.glyph(square(0));
    // Contour tout en points hors courbe : milieux implicites.
    fb.glyph(Glyph::Simple {
        contours: vec![vec![
            (0, 0, false),
            (200, 0, false),
            (200, 200, false),
            (0, 200, false),
        ]],
        advance: 600,
    });
    fb.map('A', 1);
    fb.map('😀', 2); // hors du plan de base : format 12
    let data = fb.build();
    let f = Font::parse(&data).unwrap();
    assert_eq!(f.units_per_em(), 1024);
    assert_eq!(f.glyph_index('A'), Some(GlyphId(1)));
    assert_eq!(f.glyph_index('😀'), Some(GlyphId(2)));
    assert_eq!(f.glyph_index('B'), None);
    assert_eq!(f.advance(GlyphId(2)), 600);
    let mut rec = Recorder::default();
    f.outline(GlyphId(2), &mut rec).unwrap();
    assert_eq!(
        rec.segs,
        vec![
            // Départ au milieu du dernier et du premier point (hors courbe).
            Seg::Move(0, 100),
            Seg::Quad(0, 0, 100, 0),
            Seg::Quad(200, 0, 200, 100),
            Seg::Quad(200, 200, 100, 200),
            Seg::Quad(0, 200, 0, 100),
        ]
    );
    assert_eq!(rec.closes, 1);
    let mut empty = Recorder::default();
    assert_eq!(f.outline(GlyphId(0), &mut empty).unwrap(), None);
    assert!(
        f.outline(GlyphId(3), &mut empty).is_err(),
        "hors de la police"
    );
}

#[test]
fn composites_are_transformed_and_bounded() {
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 0 });
    fb.glyph(square(0));
    // 2 = 1 décalé de (200, 50) puis 1 à l'échelle 0,5.
    fb.glyph(Glyph::Composite {
        parts: vec![(1, 200, 50, None), (1, 0, 0, Some(0.5))],
        advance: 700,
    });
    // 3 se contient lui-même : boucle.
    fb.glyph(Glyph::Composite {
        parts: vec![(3, 10, 0, None)],
        advance: 0,
    });
    // 4 → 5 → … : chaîne plus profonde que la borne.
    let base = 4u16;
    for k in 0..=MAX_COMPOSITE_DEPTH as u16 + 1 {
        fb.glyph(Glyph::Composite {
            parts: vec![(base + k + 1, 1, 0, None)],
            advance: 0,
        });
    }
    fb.glyph(square(0));
    let data = fb.build();
    let f = Font::parse(&data).unwrap();
    let mut rec = Recorder::default();
    f.outline(GlyphId(2), &mut rec).unwrap();
    let pts = rec.on_curve_points();
    assert!(
        pts.contains(&(200, 50)) && pts.contains(&(300, 150)),
        "{pts:?}"
    );
    assert!(
        pts.contains(&(50, 50)) && !pts.contains(&(100, 100)),
        "{pts:?}"
    );
    assert_eq!(
        f.outline(GlyphId(3), &mut Recorder::default()),
        Err(FontError::TooDeep)
    );
    assert_eq!(
        f.outline(GlyphId(base), &mut Recorder::default()),
        Err(FontError::TooDeep)
    );
    // Exactement MAX_COMPOSITE_DEPTH composites emboîtés : accepté ; un de
    // plus : refusé.
    assert!(
        f.outline(GlyphId(base + 2), &mut Recorder::default())
            .is_ok()
    );
    assert_eq!(
        f.outline(GlyphId(base + 1), &mut Recorder::default()),
        Err(FontError::TooDeep)
    );
}

#[test]
fn kern_table_is_used_without_gpos() {
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 0 });
    fb.glyph(square(0));
    fb.glyph(square(0));
    fb.kern(1, 2, -80);
    let data = fb.build();
    let f = Font::parse(&data).unwrap();
    assert_eq!(f.kerning(GlyphId(1), GlyphId(2)), -80);
    assert_eq!(f.kerning(GlyphId(2), GlyphId(1)), 0);
}

#[test]
fn malformed_headers_are_refused() {
    let data = {
        let mut fb = FontBuilder::new(1000);
        fb.glyph(Glyph::Empty { advance: 0 });
        fb.build()
    };
    assert_eq!(Font::parse(&[]).unwrap_err(), FontError::Truncated);
    assert_eq!(
        Font::parse(b"OTTO\0\0\0\0\0\0\0\0").unwrap_err(),
        FontError::Unsupported
    );
    let mut bad = data.clone();
    bad[0] = 9;
    assert_eq!(Font::parse(&bad).unwrap_err(), FontError::Unsupported);
    for n in 0..data.len() {
        assert!(Font::parse(&data[..n]).is_err(), "tronquée à {n} acceptée");
    }
}

#[test]
fn gpos_pairs_classes_and_extensions_are_read() {
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 0 });
    for _ in 1..9 {
        fb.glyph(square(0));
    }
    fb.gpos(Gpos {
        pairs: vec![(1, 2, -50), (1, 3, -30), (4, 2, 15), (4, 6, 1), (5, 3, 7)],
        extra: vec![8],
        class1: vec![(1, 1), (3, 0), (5, 2), (6, 2), (7, 0)],
        class2: vec![(2, 1), (3, 1), (5, 2), (7, 3)],
        values: vec![vec![0, 4, 0], vec![0, -7, 11], vec![2, 0, -9]],
        shadow: vec![(1, 2, -1000), (4, 4, -3)],
        ignored: vec![(3, 3, -99)],
        single: (1, -500),
    });
    // Ignorée dès qu'un GPOS crène.
    fb.kern(3, 4, -1);
    let data = fb.build();
    let f = Font::parse(&data).unwrap();
    let k = |l, r| f.kerning(GlyphId(l), GlyphId(r));
    // Format 1 sous extension, plus format 2 (classes) : les recherches
    // s'additionnent ; l'ajustement simple et la doublure ne comptent pas.
    assert_eq!(k(1, 2), -57);
    assert_eq!(k(1, 3), -37);
    assert_eq!(k(4, 2), 15, "4 hors de la couverture des classes");
    assert_eq!(k(4, 6), 1);
    assert_eq!(k(4, 5), 0, "paire absente du format 1");
    assert_eq!(
        k(4, 4),
        -3,
        "seconde sous-table : les classes ne couvrent pas 4"
    );
    // 5 dans une plage de couverture (5 à 7) : son jeu de paires est le 3ᵉ.
    assert_eq!(k(5, 3), 7);
    // Classes : 5 et 6 → classe 1 n° 2 ; 6 sans classe 2 → classe 0.
    assert_eq!(k(5, 5), -9);
    assert_eq!(k(6, 5), -9);
    assert_eq!(k(5, 6), 2);
    assert_eq!(k(1, 5), 11);
    // 3 et 7 couverts, classe 1 n° 0 (7 après la fin de la table).
    assert_eq!(k(3, 2), 4);
    assert_eq!(k(7, 5), 0);
    // Classe 2 n° 3 hors du tableau : la sous-table ne s'applique pas.
    assert_eq!(k(1, 7), 0);
    // 8 couvert sans jeu de paires.
    assert_eq!(k(8, 2), 0);
    assert_eq!(k(2, 1), 0, "2 non couvert");
    assert_eq!(k(3, 3), 4, "la fonction mkmk ne compte pas");
    assert_eq!(k(3, 4), 0, "table kern ignorée");
}

#[test]
fn malformed_gpos_falls_back_or_skips() {
    let build = || {
        let mut fb = FontBuilder::new(1000);
        fb.glyph(Glyph::Empty { advance: 0 });
        for _ in 1..5 {
            fb.glyph(square(0));
        }
        fb.gpos(Gpos {
            pairs: vec![(1, 2, -50)],
            extra: vec![],
            class1: vec![(1, 1)],
            class2: vec![(2, 1)],
            values: vec![vec![0, 0], vec![0, -7]],
            shadow: vec![],
            ignored: vec![],
            single: (1, -500),
        });
        fb.kern(3, 4, -1);
        fb.build()
    };
    let good = build();
    let gpos = common::table_range(&good, b"GPOS").start;
    let u16_at = |d: &[u8], o: usize| usize::from(u16::from_be_bytes([d[o], d[o + 1]]));
    let k = |d: &[u8], l, r| Font::parse(d).unwrap().kerning(GlyphId(l), GlyphId(r));
    assert_eq!(k(&good, 1, 2), -57);
    assert_eq!(k(&good, 3, 4), 0);
    // Extension (première sous-table de la recherche 0).
    let ll = gpos + u16_at(&good, gpos + 8);
    let l0 = ll + u16_at(&good, ll + 2);
    let ext = l0 + u16_at(&good, l0 + 6);
    // Extension d'un autre type : sous-table ignorée.
    let mut d = good.clone();
    d[ext + 3] = 1;
    assert_eq!(k(&d, 1, 2), -7);
    // Extension de format inconnu : GPOS rejeté, table `kern` utilisée.
    let mut d = good.clone();
    d[ext + 1] = 2;
    assert_eq!((k(&d, 1, 2), k(&d, 3, 4)), (0, -1));
    // Recherche hors de la liste : GPOS rejeté.
    let mut d = good.clone();
    let fl = gpos + u16_at(&good, gpos + 6);
    let kern_feature = fl + u16_at(&good, fl + 6);
    d[kern_feature + 5] = 4;
    assert_eq!((k(&d, 1, 2), k(&d, 3, 4)), (0, -1));
}

/// Les polices et les paragraphes passent d'un fil à l'autre : le rendu en
/// bandes de `jaspe-ui` les partage entre les fils de rastérisation (la
/// mémoire des classes GDEF est en `AtomicU8`, et non en `Cell`).
#[test]
fn fonts_and_paragraphs_are_send_and_sync() {
    fn shared<T: Send + Sync>() {}
    shared::<Font<'static>>();
    shared::<jaspe_text::Paragraph>();
    shared::<jaspe_text::GlyphCache>();
}
