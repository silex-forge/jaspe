//! Atlas de démarrage : cohérence, données hostiles, fidélité au moteur de
//! polices (mise en page exacte, masques identiques au pixel, placement à
//! moins d'un demi-pixel).
// Tirages au hasard tronqués exprès aux types du format.
#![allow(clippy::cast_possible_truncation, clippy::type_complexity)]

use jaspe_atlas::{
    Atlas, AtlasError, BOOT, Face, GlyphKind, GlyphMask, Layout, Paragraph, Weight, Work,
};
use jaspe_geom::{Fixed, Point, Rect};
use jaspe_raster::{Canvas, Color};
use jaspe_testkit::{Rng, fnv1a64};
use jaspe_text::{Align, Font, GlyphCache, bidi::Direction, split_subpixel};
use jaspe_theme::font::{self, Type};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");

const FACES: [Type; 3] = [font::CORPS, font::CORPS_FORT, font::TITRE];

/// Moins de cas sous Miri (l'interprète est lent) : mêmes propriétés.
const CASES: u64 = if cfg!(miri) { 6 } else { 400 };

fn face_of(t: Type) -> usize {
    BOOT.face(
        u16::try_from(t.size).unwrap(),
        u16::try_from(t.weight).unwrap(),
    )
    .unwrap()
}

fn engine(weight: u32) -> Font<'static> {
    Font::parse(ATKINSON)
        .unwrap()
        .with_weight(i32::try_from(weight).unwrap())
}

fn layouts(
    t: Type,
    width: Option<i32>,
    lines: Option<usize>,
    rtl: bool,
) -> (Layout, jaspe_text::Layout) {
    let lh = Fixed::from_int(i32::try_from(t.line_height).unwrap());
    let max_width = width.map(Fixed::from_int);
    (
        Layout {
            max_width,
            max_lines: lines,
            rtl,
            line_height: lh,
        },
        jaspe_text::Layout {
            max_width,
            max_lines: lines,
            align: Align::Start,
            direction: if rtl { Direction::Rtl } else { Direction::Ltr },
            line_height: lh,
        },
    )
}

/// Mise en page de l'atlas et du moteur identiques : lignes (largeur,
/// alignement, haut, ligne de base, hauteur), glyphes (nature, octet,
/// avance) ; en gauche-à-droite, abscisse du premier glyphe aussi.
fn assert_same(t: Type, text: &[u8], width: Option<i32>, lines: Option<usize>, rtl: bool) {
    let (la, le) = layouts(t, width, lines, rtl);
    let font = engine(t.weight);
    let fonts = [font];
    let style = jaspe_text::Style::new(i32::try_from(t.size).unwrap());
    let e = jaspe_text::Paragraph::new(&fonts, text, &style, &le);
    let a = Paragraph::new(&BOOT, face_of(t), text, &la, &mut Work::new(u64::MAX)).unwrap();
    let ctx = || {
        format!(
            "{:?} {width:?} {lines:?} rtl={rtl} {t:?}",
            String::from_utf8_lossy(text)
        )
    };
    assert_eq!(a.width(), e.width(), "largeur {}", ctx());
    assert_eq!(a.height(), e.height(), "hauteur {}", ctx());
    assert_eq!(a.lines().len(), e.lines().len(), "lignes {}", ctx());
    for (la, le) in a.lines().iter().zip(e.lines()) {
        assert_eq!(la.width, le.width, "largeur de ligne {}", ctx());
        assert_eq!(la.x, le.x, "alignement {}", ctx());
        assert_eq!(la.top, le.top, "haut {}", ctx());
        assert_eq!(la.baseline, le.baseline, "ligne de base {}", ctx());
        assert_eq!(la.height, le.height, "hauteur de ligne {}", ctx());
        assert_eq!(
            la.glyphs.len(),
            le.glyphs.len(),
            "glyphes de ligne {}",
            ctx()
        );
        if rtl {
            continue;
        }
        assert_eq!(la.pen, le.pen, "plume {}", ctx());
        let ga = &a.glyphs()[la.glyphs.clone()];
        let ge = &e.glyphs()[le.glyphs.clone()];
        for (x, y) in ga.iter().zip(ge) {
            assert_eq!(x.cluster, y.cluster, "octet {}", ctx());
            assert_eq!(x.advance, y.advance, "avance {}", ctx());
            let same = matches!(
                (x.kind, y.kind),
                (GlyphKind::Glyph(_), jaspe_text::GlyphKind::Glyph(_))
                    | (GlyphKind::Missing, jaspe_text::GlyphKind::Missing(_))
                    | (GlyphKind::Blank, jaspe_text::GlyphKind::Blank)
            );
            assert!(same, "nature {:?} / {:?} {}", x.kind, y.kind, ctx());
        }
    }
}

/// Caractères de l'atlas (glyphes et blancs).
fn charset() -> Vec<char> {
    BOOT.chars
        .iter()
        .chain(BOOT.blank_chars)
        .filter_map(|&c| char::from_u32(c))
        .collect()
}

#[test]
fn the_boot_atlas_is_consistent_and_has_its_faces() {
    assert_eq!(BOOT.check(), Ok(()));
    for t in FACES {
        let f = &BOOT.faces[face_of(t)];
        assert_eq!(u32::from(f.size), t.size);
        assert_eq!(u32::from(BOOT.weights[f.weight].weight), t.weight);
    }
    assert!(BOOT.face(15, 400).is_none());
    // Français et anglais : tout le latin-1, les ligatures et la
    // ponctuation typographique ont un glyphe.
    for c in "AZaz09àâäçéèêëîïôöùûüÿÀÂÄÇÉÈÊËÎÏÔÖÙÛÜŸæÆœŒ«»“”‘’…–—€ ¡¿ñÑß".chars()
    {
        assert!(BOOT.glyph(c).is_some(), "{c:?} absent");
    }
    // Espaces fines : blancs d'un cinquième d'em, comme le moteur.
    assert_eq!(BOOT.blank('\u{202F}'), Some(BOOT.upem / 5));
    assert_eq!(BOOT.blank('\u{200B}'), Some(0));
    assert_eq!(BOOT.glyph('µ'), None);
}

#[test]
fn the_boot_atlas_is_reproducible() {
    // Somme figée des tables : toute dérive de la police, du moteur ou du
    // générateur se voit (mettre à jour avec la raison dans le journal).
    let mut h = Vec::new();
    for &c in BOOT.chars {
        h.extend_from_slice(&c.to_le_bytes());
    }
    for w in BOOT.weights {
        for &a in w.advances {
            h.extend_from_slice(&a.to_le_bytes());
        }
        h.extend_from_slice(w.left);
        h.extend_from_slice(w.right);
        for &p in w.pairs {
            h.extend_from_slice(&p.to_le_bytes());
        }
        for &k in w.kerning {
            h.extend_from_slice(&k.to_le_bytes());
        }
    }
    for f in BOOT.faces {
        h.extend_from_slice(f.masks);
        for m in f.glyphs {
            h.extend_from_slice(&m.left.to_le_bytes());
            h.extend_from_slice(&m.top.to_le_bytes());
            h.extend_from_slice(&[m.width, m.height]);
        }
    }
    assert_eq!(
        fnv1a64(&h),
        0x2DFD_AAB4_785E_3A8B,
        "somme de l'atlas de démarrage"
    );
}

#[test]
fn layout_equals_the_engine_on_french_and_english() {
    let texts: [&[u8]; 9] = [
        b"Choisissez un syst\xC3\xA8me",
        "Démarrage dans 5\u{202F}s — appuyez sur une touche pour l’arrêter.".as_bytes(),
        "« Œuvre » : façade, naïve, Noël, cœur, ÉLÈVE, Ÿ".as_bytes(),
        b"Windows Boot Manager",
        b"The quick brown fox jumps over the lazy dog. AVA To Ty Wa",
        "porte-monnaie, États-Unis\u{2028}ligne\nparagraphe\r\nfin".as_bytes(),
        b"   espaces   de fin   ",
        b"invalide \xFF\xFE ici",
        "tabulation\tet\u{200B}sans\u{00A0}chasse \u{00AD} µ ‐".as_bytes(),
    ];
    // Sous Miri : une face, trois textes, deux largeurs.
    let (faces, texts, widths): (&[Type], &[&[u8]], &[Option<i32>]) = if cfg!(miri) {
        (&FACES[..1], &texts[..2], &[None, Some(90)])
    } else {
        (
            &FACES,
            &texts,
            &[None, Some(40), Some(90), Some(160), Some(400)],
        )
    };
    for &t in faces {
        for &text in texts {
            for &width in widths {
                for lines in [None, Some(1), Some(2)] {
                    assert_same(t, text, width, lines, false);
                }
            }
        }
        // Droite-à-gauche : sans bidirectionnel, l'atlas ne sait que les
        // lignes d'un seul niveau (lettres, chiffres, espaces internes) ;
        // une ponctuation qui sépare les niveaux casse le crénage du
        // moteur, l'atlas le garde.
        let rtl: [&[u8]; 2] = [texts[0], b"Ubuntu 24 LTS"];
        for text in rtl {
            for width in [None, Some(60), Some(400)] {
                for lines in [None, Some(1)] {
                    assert_same(t, text, width, lines, true);
                }
            }
        }
    }
}

#[test]
fn layout_equals_the_engine_on_random_text_of_the_charset() {
    let chars = charset();
    let mut rng = Rng::from_env(0xA71A5);
    for _ in 0..CASES {
        let n = rng.below(40) as usize;
        let s: String = (0..n)
            .map(|_| {
                if rng.below(5) == 0 {
                    ' '
                } else {
                    chars[rng.below(chars.len() as u64) as usize]
                }
            })
            .collect();
        let t = FACES[rng.below(3) as usize];
        let width = rng.coin().then(|| rng.range_i32(0, 300));
        let lines = rng.coin().then(|| rng.below(3) as usize);
        assert_same(t, s.as_bytes(), width, lines, false);
    }
}

/// Dessin d'un paragraphe par le moteur et par l'atlas, en blanc sur noir,
/// coin en (2, 2).
fn renders(t: Type, text: &str) -> (Vec<u32>, Vec<u32>, (u32, u32)) {
    let (la, le) = layouts(t, None, None, false);
    let fonts = [engine(t.weight)];
    let style = jaspe_text::Style::new(i32::try_from(t.size).unwrap());
    let e = jaspe_text::Paragraph::new(&fonts, text.as_bytes(), &style, &le);
    let a = Paragraph::new(
        &BOOT,
        face_of(t),
        text.as_bytes(),
        &la,
        &mut Work::new(u64::MAX),
    )
    .unwrap();
    let w = u32::try_from(e.width().ceil()).unwrap() + 8;
    let h = u32::try_from(e.height().ceil()).unwrap() + 8;
    let white = Color::from_argb(0xFFFF_FFFF);
    let soft = Color::from_argb(0xFF80_8080);
    let mut pe = vec![0xFF00_0000u32; (w * h) as usize];
    let mut pa = pe.clone();
    {
        let mut c = Canvas::new(&mut pe, w, h, w as usize).unwrap();
        let mut cache = GlyphCache::new(1 << 20);
        e.draw(&fonts, &mut cache, 0, &mut c, Point::new(2, 2), white, soft)
            .unwrap();
    }
    {
        let mut c = Canvas::new(&mut pa, w, h, w as usize).unwrap();
        a.draw(&BOOT, &mut c, Point::new(2, 2), white, soft);
        // L'encre couvre tout ce que l'atlas dessine.
        let ink = a.ink(&BOOT).translate(2, 2);
        for y in 0..h {
            for x in 0..w {
                let p = Point::new(i32::try_from(x).unwrap(), i32::try_from(y).unwrap());
                if !ink.contains(p) {
                    assert_eq!(pa[(y * w + x) as usize], 0xFF00_0000, "hors de l'encre");
                }
            }
        }
    }
    (pe, pa, (w, h))
}

#[test]
fn every_glyph_and_the_missing_box_are_identical_to_the_engine() {
    // Seul en début de ligne, un glyphe est posé par le moteur à la
    // position 0 sous le pixel : l'atlas le dessine au pixel près.
    let mut list: Vec<char> = BOOT
        .chars
        .iter()
        .filter_map(|&c| char::from_u32(c))
        .collect();
    list.push('µ');
    if cfg!(miri) {
        list.truncate(8);
    }
    let faces: &[Type] = if cfg!(miri) { &FACES[..1] } else { &FACES };
    for &t in faces {
        for &c in &list {
            let (e, a, _) = renders(t, &c.to_string());
            assert_eq!(e, a, "{c:?} {t:?}");
        }
    }
}

#[test]
fn glyphs_are_placed_within_half_a_pixel_of_the_engine() {
    let text = "Démarrage dans 5\u{202F}s — Windows Boot Manager, AVA";
    let (la, le) = layouts(font::CORPS, None, None, false);
    let fonts = [engine(font::CORPS.weight)];
    let style = jaspe_text::Style::new(14);
    let e = jaspe_text::Paragraph::new(&fonts, text.as_bytes(), &style, &le);
    let a = Paragraph::new(
        &BOOT,
        face_of(font::CORPS),
        text.as_bytes(),
        &la,
        &mut Work::new(u64::MAX),
    )
    .unwrap();
    let mut pen = Fixed::ZERO;
    let mut exact = 0;
    for (g, x) in e.glyphs().iter().zip(a.glyphs()) {
        assert_eq!(g.advance, x.advance);
        let (px, sub) = split_subpixel(pen);
        let q = (i64::from(pen.raw()) + 32) >> 6;
        let atlas_px = i32::try_from((q + 2) >> 2).unwrap();
        if sub == 0 {
            assert_eq!(atlas_px, px);
            exact += 1;
        }
        // Écart au placement du moteur (pixel + quarts) : un demi-pixel au
        // plus.
        let engine_q = i64::from(px) * 4 + i64::from(sub);
        assert!((i64::from(atlas_px) * 4 - engine_q).abs() <= 2);
        pen = pen.saturating_add(g.advance);
    }
    assert!(exact >= 1);
    // Écart d'image mesuré et borné : même quantité d'encre à 1 % près
    // (les mêmes masques, décalés de moins d'un demi-pixel), écart moyen
    // par pixel d'encre sous un quart de l'échelle.
    let (pe, pa, _) = renders(font::CORPS, text);
    let level = |p: u32| i64::from(p & 0xFF);
    let (se, sa): (i64, i64) = (
        pe.iter().map(|&p| level(p)).sum(),
        pa.iter().map(|&p| level(p)).sum(),
    );
    let ink = pe
        .iter()
        .zip(&pa)
        .filter(|(x, y)| level(**x) + level(**y) > 0)
        .count();
    let diff: i64 = pe
        .iter()
        .zip(&pa)
        .map(|(&x, &y)| (level(x) - level(y)).abs())
        .sum();
    println!(
        "encre {se} / {sa}, {ink} pixels, écart moyen {}",
        diff / i64::try_from(ink).unwrap()
    );
    assert!((se - sa).abs() * 100 < se, "encre {se} / {sa}");
    assert!(
        diff * 4 < 255 * i64::try_from(ink).unwrap(),
        "écart {diff} sur {ink} pixels"
    );
}

fn hostile_base() -> (
    Vec<u32>,
    Vec<u16>,
    Vec<u8>,
    Vec<i16>,
    Vec<GlyphMask>,
    Vec<u8>,
) {
    (
        vec![0x41, 0x42],
        vec![500, 600],
        vec![0, 0],
        vec![0],
        vec![
            GlyphMask {
                left: 0,
                top: -2,
                width: 2,
                height: 2,
                offset: 0,
                len: 2,
            },
            GlyphMask {
                left: 0,
                top: 0,
                width: 0,
                height: 0,
                offset: 2,
                len: 0,
            },
        ],
        // Plage de 4 fois 0x80 : 2 × 2 octets.
        vec![130, 0x80],
    )
}

#[test]
fn hostile_atlases_are_refused_and_never_panic() {
    let (chars, adv, cls, kern, glyphs, masks) = hostile_base();
    let mk = |chars: &[u32],
              adv: &[u16],
              pairs: &[u16],
              kern: &[i16],
              glyphs: &[GlyphMask],
              masks: &[u8],
              size: u16| {
        let weights = [Weight {
            weight: 400,
            advances: adv,
            left: &cls,
            right: &cls,
            pairs,
            kerning: kern,
            missing_advance: 500,
        }];
        let faces = [Face {
            size,
            weight: 0,
            glyphs,
            masks,
        }];
        let a = Atlas {
            upem: 1000,
            ascender: 800,
            descender: -200,
            chars,
            blank_chars: &[],
            blank_units: &[],
            weights: &weights,
            faces: &faces,
        };
        let r = a.check();
        // Même refusé, tout accès reste borné.
        let mut work = Work::new(1 << 20);
        if let Ok(p) = Paragraph::new(
            &a,
            0,
            b"ABC\xFFA",
            &Layout {
                max_width: Some(Fixed::from_int(3)),
                max_lines: Some(1),
                rtl: false,
                line_height: Fixed::from_int(20),
            },
            &mut work,
        ) {
            let mut px = vec![0u32; 64];
            let mut c = Canvas::new(&mut px, 8, 8, 8).unwrap();
            p.draw(
                &a,
                &mut c,
                Point::new(-3, 5),
                Color::from_argb(!0),
                Color::from_argb(!0),
            );
            let _ = p.ink(&a);
        }
        r
    };
    assert_eq!(mk(&chars, &adv, &[0], &kern, &glyphs, &masks, 14), Ok(()));
    assert_eq!(
        mk(&[0x42, 0x41], &adv, &[0], &kern, &glyphs, &masks, 14),
        Err(AtlasError::Unsorted)
    );
    assert_eq!(
        mk(&[0x41, 0xD800], &adv, &[0], &kern, &glyphs, &masks, 14),
        Err(AtlasError::Unsorted)
    );
    assert_eq!(
        mk(&chars, &adv[..1], &[0], &kern, &glyphs, &masks, 14),
        Err(AtlasError::Length)
    );
    assert_eq!(
        mk(&chars, &adv, &[1, 0], &[5, 5], &glyphs, &masks, 14),
        Err(AtlasError::Unsorted)
    );
    assert_eq!(
        mk(&chars, &adv, &[0], &[], &glyphs, &masks, 14),
        Err(AtlasError::Length)
    );
    assert_eq!(
        mk(&chars, &adv, &[0], &kern, &glyphs[..1], &masks, 14),
        Err(AtlasError::Length)
    );
    assert_eq!(
        mk(&chars, &adv, &[0], &kern, &glyphs, &masks, 0),
        Err(AtlasError::Face)
    );
    assert_eq!(
        mk(&chars, &adv, &[0], &kern, &glyphs, &masks, 513),
        Err(AtlasError::Face)
    );
    let mut far = glyphs.clone();
    far[0].offset = u32::MAX;
    assert_eq!(
        mk(&chars, &adv, &[0], &kern, &far, &masks, 14),
        Err(AtlasError::MaskRange)
    );
    // Plage qui déborde des données, données trop courtes, trop longues.
    assert_eq!(
        mk(&chars, &adv, &[0], &kern, &glyphs, &[130], 14),
        Err(AtlasError::MaskRange)
    );
    let mut short = glyphs.clone();
    short[0].len = 1;
    assert_eq!(
        mk(&chars, &adv, &[0], &kern, &short, &[130], 14),
        Err(AtlasError::MaskData)
    );
    assert_eq!(
        mk(&chars, &adv, &[0], &kern, &glyphs, &[131, 1], 14),
        Err(AtlasError::MaskData)
    );
    // Données au hasard : jamais de panique.
    let mut rng = Rng::from_env(0xBAD);
    for _ in 0..CASES {
        let m: Vec<u8> = (0..rng.below(12)).map(|_| rng.next_u32() as u8).collect();
        let mut g = glyphs.clone();
        for x in &mut g {
            x.width = rng.next_u32() as u8;
            x.height = rng.next_u32() as u8;
            x.left = rng.next_u32() as i16;
            x.top = rng.next_u32() as i16;
            x.offset = rng.below(14) as u32;
            x.len = rng.below(14) as u16;
        }
        let _ = mk(&chars, &adv, &[0], &kern, &g, &m, rng.below(600) as u16);
    }
}

#[test]
fn work_is_bounded_by_the_text() {
    let text = "Démarrage dans 5 s ".repeat(40);
    let (la, _) = layouts(font::CORPS, Some(120), None, false);
    let mut work = Work::for_text(text.len());
    assert!(Paragraph::new(&BOOT, face_of(font::CORPS), text.as_bytes(), &la, &mut work).is_ok());
    let mut tiny = Work::new(10);
    assert!(Paragraph::new(&BOOT, face_of(font::CORPS), text.as_bytes(), &la, &mut tiny).is_err());
    // Face inconnue : paragraphe vide, rien à dessiner.
    let p = Paragraph::new(&BOOT, 99, b"abc", &la, &mut Work::new(100)).unwrap();
    assert!(p.lines().is_empty());
    assert_eq!(p.ink(&BOOT), Rect::EMPTY);
}

#[test]
fn tight_line_heights_grow_like_the_engine() {
    for lh in [0, 4, 12] {
        for t in FACES {
            let t = Type {
                line_height: lh,
                ..t
            };
            assert_same(t, "Ligne une\nligne deux".as_bytes(), None, None, false);
        }
    }
}

#[test]
fn glyphs_land_on_the_nearest_pixel() {
    // Paires dont le second glyphe tombe, chez le moteur, à chaque position
    // sous le pixel : l'atlas le pose au pixel le plus proche (vu par
    // l'encre, dont le bord droit est celui de son masque).
    let f = face_of(font::CORPS);
    let face = &BOOT.faces[f];
    let la = layouts(font::CORPS, None, None, false).0;
    let mut seen = [false; 4];
    for a in ['i', 'l', 'r', 'f', 't', 'j', 'v'] {
        for b in ['l', 'i', 'I', '|'] {
            let s = format!("{a}{b}");
            let p = Paragraph::new(&BOOT, f, s.as_bytes(), &la, &mut Work::new(1 << 20)).unwrap();
            let pen = p.glyphs()[0].advance;
            let (px, sub) = split_subpixel(pen);
            seen[usize::from(sub)] = true;
            let m = face.glyphs[BOOT.glyph(b).unwrap()];
            let x = px + i32::from(sub >= 2);
            let first = face.glyphs[BOOT.glyph(a).unwrap()];
            let right = (x + i32::from(m.left) + i32::from(m.width))
                .max(i32::from(first.left) + i32::from(first.width));
            assert_eq!(p.ink(&BOOT).x1(), right, "{s}");
        }
    }
    assert!(seen[2] || seen[3], "aucune position haute : {seen:?}");
}

#[test]
fn aliases_and_bad_tables_follow_the_engine() {
    // Atlas sans espace insécable ni trait d'union insécable : le moteur
    // leur prête l'espace et le trait d'union.
    let chars = [0x20, 0x2D];
    let adv = [300, 400];
    let cls = [0, 0];
    let glyphs = [GlyphMask {
        offset: 0,
        left: 0,
        top: 0,
        len: 0,
        width: 0,
        height: 0,
    }; 2];
    let weights = [Weight {
        weight: 400,
        advances: &adv,
        left: &cls,
        right: &cls,
        pairs: &[],
        kerning: &[],
        missing_advance: 500,
    }];
    let faces = [Face {
        size: 10,
        weight: 0,
        glyphs: &glyphs,
        masks: &[],
    }];
    let a = Atlas {
        upem: 1000,
        ascender: 800,
        descender: -200,
        chars: &chars,
        blank_chars: &[],
        blank_units: &[],
        weights: &weights,
        faces: &faces,
    };
    assert_eq!(a.check(), Ok(()));
    let layout = Layout {
        max_width: None,
        max_lines: None,
        rtl: false,
        line_height: Fixed::from_int(12),
    };
    let p = Paragraph::new(
        &a,
        0,
        "\u{A0}\u{2011}".as_bytes(),
        &layout,
        &mut Work::new(1000),
    )
    .unwrap();
    let kinds: Vec<GlyphKind> = p.glyphs().iter().map(|g| g.kind).collect();
    assert_eq!(kinds, [GlyphKind::Glyph(0), GlyphKind::Glyph(1)]);
    assert!(!p.rtl());
    let rtl = Layout {
        rtl: true,
        ..layout
    };
    assert!(
        Paragraph::new(&a, 0, b"-", &rtl, &mut Work::new(1000))
            .unwrap()
            .rtl()
    );
    // Doublon de point de code, blancs sans avances.
    let mut dup = BOOT.chars.to_vec();
    dup[1] = dup[0];
    assert_eq!(
        Atlas {
            chars: &dup,
            ..BOOT
        }
        .check(),
        Err(AtlasError::Unsorted)
    );
    assert_eq!(
        Atlas {
            blank_units: &BOOT.blank_units[1..],
            ..BOOT
        }
        .check(),
        Err(AtlasError::Length)
    );
}

/// À l'échelle `k`, l'atlas n'a pas de glyphe plus grand : chaque pixel
/// de son masque devient un carré de `k` pixels, posé à `k` fois sa
/// place — l'image est l'agrandissement exact de celle de l'échelle 1,
/// cadre du glyphe manquant compris.
#[test]
fn a_scaled_canvas_enlarges_the_atlas_glyphs() {
    let t = font::CORPS;
    let (la, _) = layouts(t, None, None, false);
    let a = Paragraph::new(
        &BOOT,
        face_of(t),
        "Démarrer Silex \u{10FFFD}".as_bytes(),
        &la,
        &mut Work::new(u64::MAX),
    )
    .unwrap();
    let (w, h) = (160u32, 32u32);
    let draw = |k: u8| -> Vec<u32> {
        let n = u32::from(k);
        let mut px = vec![0xFF00_0000u32; (w * n * h * n) as usize];
        let mut c = Canvas::new(&mut px, w * n, h * n, (w * n) as usize).unwrap();
        c.set_scale(jaspe_geom::Scale::new(k).unwrap());
        a.draw(
            &BOOT,
            &mut c,
            Point::new(3, 4),
            Color::from_argb(0xFFFF_FFFF),
            Color::from_argb(0xFF80_8080),
        );
        px
    };
    let plain = draw(1);
    assert!(plain.iter().any(|p| *p != 0xFF00_0000), "texte dessiné");
    for k in [2u8, 3] {
        let n = u32::from(k);
        let scaled = draw(k);
        for y in 0..h * n {
            for x in 0..w * n {
                assert_eq!(
                    scaled[(y * w * n + x) as usize],
                    plain[((y / n) * w + x / n) as usize],
                    "échelle {k}, ({x}, {y})"
                );
            }
        }
    }
}
