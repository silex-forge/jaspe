//! Polices variables : `fvar`, `avar`, `gvar` (tuples, régions
//! intermédiaires, points partagés et propres, interpolation des points
//! non touchés, points fantômes, composites), `HVAR` ; vraies polices de
//! la charte à la graisse 600, vérifiées contre une instance statique.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::var::{self, GlyphVar, Peak, Tuple, tuple};
use common::{FontBuilder, Glyph, Recorder};
use jaspe_geom::Fixed;
use jaspe_testkit::Rng;
use jaspe_text::{Axis, Font, GlyphCache, GlyphId, OutlineSink, Style, rasterize, shape};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
const MONO: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono[wght].ttf");

const ONE: i16 = 16384;
const HALF: i16 = 8192;
const WGHT: [u8; 4] = *b"wght";

/// Carré 0..100 (glyphe 1), contour de cinq points (glyphe 2), composite
/// du carré décalé de (200, 0) (glyphe 3) ; axe `wght` 100 / 400 / 700.
fn font(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 500 });
    fb.glyph(Glyph::Simple {
        contours: vec![vec![
            (0, 0, true),
            (100, 0, true),
            (100, 100, true),
            (0, 100, true),
        ]],
        advance: 300,
    });
    fb.glyph(Glyph::Simple {
        contours: vec![vec![
            (0, 0, true),
            (50, 0, true),
            (100, 0, true),
            (100, 100, true),
            (0, 100, true),
        ]],
        advance: 300,
    });
    fb.glyph(Glyph::Composite {
        parts: vec![(1, 200, 0, None)],
        advance: 600,
    });
    fb.map('a', 1);
    fb.map('b', 2);
    fb.map('c', 3);
    fb.table(*b"fvar", var::fvar(&[(WGHT, 100, 400, 700)]));
    for (tag, t) in tables {
        fb.table(**tag, t.clone());
    }
    fb.build()
}

fn gvar(glyphs: Vec<GlyphVar>) -> (&'static [u8; 4], Vec<u8>) {
    (b"gvar", var::gvar(1, &[], &glyphs))
}

/// Variations du glyphe 1 seulement.
fn on_square(tuples: Vec<Tuple>) -> Vec<GlyphVar> {
    vec![
        GlyphVar::default(),
        GlyphVar {
            shared_points: None,
            tuples,
        },
    ]
}

fn points(f: &Font<'_>, g: u16) -> Vec<(i32, i32)> {
    let mut rec = Recorder::default();
    f.outline(GlyphId(g), &mut rec).unwrap();
    let mut p = rec.on_curve_points();
    // Le retour au point de départ n'est pas un point du glyphe.
    if p.len() > 1 && p.first() == p.last() {
        p.pop();
    }
    p
}

fn square(dx: i32, dy: i32) -> Vec<(i32, i32)> {
    vec![
        (dx, dy),
        (100 + dx, dy),
        (100 + dx, 100 + dy),
        (dx, 100 + dy),
    ]
}

#[test]
fn axes_are_listed_and_default_instance_is_unchanged() {
    let data = font(&[gvar(on_square(vec![tuple(&[ONE], &[10; 8], &[0; 8])]))]);
    let f = Font::parse(&data).unwrap();
    assert_eq!(
        f.axes(),
        [Axis {
            tag: WGHT,
            min: 100,
            default: 400,
            max: 700
        }]
    );
    assert_eq!(points(&f, 1), square(0, 0));
    assert_eq!(points(&f.with_variation(WGHT, 400), 1), square(0, 0));
    assert_eq!(f.with_variation(WGHT, 400).coords(), [0]);
}

#[test]
fn a_peak_tuple_scales_with_the_coordinate() {
    let data = font(&[gvar(on_square(vec![
        tuple(
            &[ONE],
            &[10, 10, 10, 10, 0, 0, 0, 0],
            &[0, 0, 0, 0, 0, 0, 0, 0],
        ),
        tuple(&[-ONE], &[0; 8], &[-20, -20, -20, -20, 0, 0, 0, 0]),
    ]))]);
    let f = Font::parse(&data).unwrap();
    assert_eq!(points(&f.with_variation(WGHT, 700), 1), square(10, 0));
    assert_eq!(points(&f.with_variation(WGHT, 550), 1), square(5, 0));
    assert_eq!(points(&f.with_variation(WGHT, 250), 1), square(0, -10));
    assert_eq!(points(&f.with_variation(WGHT, 100), 1), square(0, -20));
    // Hors des bornes de l'axe : ramené au maximum.
    assert_eq!(points(&f.with_variation(WGHT, 5000), 1), square(10, 0));
    assert_eq!(f.with_variation(WGHT, 700).coords(), [ONE]);
    assert_eq!(f.with_weight(550).coords(), [HALF]);
}

#[test]
fn normalisation_uses_each_side_of_the_default() {
    let data = font(&[(b"fvar", var::fvar(&[(WGHT, 200, 400, 1000)]))]);
    let f = Font::parse(&data).unwrap();
    assert_eq!(f.with_weight(300).coords(), [-HALF]);
    assert_eq!(f.with_weight(700).coords(), [HALF]);
    assert_eq!(f.with_weight(0).coords(), [-ONE]);
    assert_eq!(f.with_weight(9999).coords(), [ONE]);
}

/// Contour de 300 points : numéros de points en mots (écarts ≥ 256).
#[test]
fn point_numbers_in_words() {
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 500 });
    let contour: Vec<(i16, i16, bool)> = (0..300)
        .map(|i| (i as i16, (i % 2) as i16 * 10, true))
        .collect();
    fb.glyph(Glyph::Simple {
        contours: vec![contour],
        advance: 300,
    });
    fb.table(*b"fvar", var::fvar(&[(WGHT, 100, 400, 700)]));
    let mut t = tuple(&[ONE], &[0, 50], &[0, 0]);
    t.points = Some(vec![0, 299]);
    let g = vec![
        GlyphVar::default(),
        GlyphVar {
            shared_points: None,
            tuples: vec![t],
        },
    ];
    fb.table(*b"gvar", var::gvar(1, &[], &g));
    let data = fb.build();
    let f = Font::parse(&data).unwrap().with_weight(700);
    let p = points(&f, 1);
    assert_eq!(p[299], (349, 10));
    assert_eq!(p[0], (0, 0));
}

#[test]
fn intermediate_regions_and_shared_tuples() {
    let mut t = tuple(&[HALF], &[40, 40, 40, 40, 0, 0, 0, 0], &[0; 8]);
    t.inter = Some((vec![0], vec![ONE]));
    let shared = Tuple {
        peak: Peak::Shared(0),
        inter: None,
        points: None,
        dx: vec![0; 8],
        dy: vec![8, 8, 8, 8, 0, 0, 0, 0],
    };
    let g = vec![
        GlyphVar::default(),
        GlyphVar {
            shared_points: None,
            tuples: vec![t, shared],
        },
    ];
    let data = font(&[(b"gvar", var::gvar(1, &[vec![ONE]], &g))]);
    let f = Font::parse(&data).unwrap();
    // 0,5 : sommet de la région ; 0,75 : à mi-pente ; 1 : fin.
    assert_eq!(points(&f.with_variation(WGHT, 550), 1), square(40, 4));
    assert_eq!(points(&f.with_variation(WGHT, 625), 1), square(20, 6));
    assert_eq!(points(&f.with_variation(WGHT, 700), 1), square(0, 8));
    // 0,25 : montée de la région.
    assert_eq!(points(&f.with_variation(WGHT, 475), 1), square(20, 2));
}

#[test]
fn avar_remaps_normalised_coordinates() {
    let data = font(&[
        gvar(on_square(vec![tuple(
            &[ONE],
            &[20, 20, 20, 20, 0, 0, 0, 0],
            &[0; 8],
        )])),
        (
            b"avar",
            var::avar(&[vec![(-ONE, -ONE), (0, 0), (HALF, 4096), (ONE, ONE)]]),
        ),
    ]);
    let f = Font::parse(&data).unwrap();
    assert_eq!(f.with_variation(WGHT, 550).coords(), [4096]);
    assert_eq!(points(&f.with_variation(WGHT, 550), 1), square(5, 0));
    // 0,75 → milieu de (0,5 → 0,25 ; 1 → 1) = 0,625.
    assert_eq!(f.with_variation(WGHT, 625).coords(), [10240]);
}

#[test]
fn untouched_points_are_interpolated_within_their_contour() {
    // Points 0 (0, 0) et 2 (100, 0) touchés ; 1 (50, 0) entre eux en x ;
    // en y, références de même coordonnée mais d'écarts différents : 0 ;
    // 3 et 4 hors de la plage en x : écart de la référence la plus proche.
    let mut t = tuple(&[ONE], &[10, 30], &[0, 20]);
    t.points = Some(vec![0, 2]);
    let g = vec![
        GlyphVar::default(),
        GlyphVar::default(),
        GlyphVar {
            shared_points: None,
            tuples: vec![t],
        },
    ];
    let data = font(&[gvar(g)]);
    let f = Font::parse(&data).unwrap().with_variation(WGHT, 700);
    assert_eq!(
        points(&f, 2),
        [(10, 0), (70, 0), (130, 20), (130, 100), (10, 100)]
    );
    // Un seul point touché : tout le contour suit.
    let mut t = tuple(&[ONE], &[7], &[-3]);
    t.points = Some(vec![3]);
    let g = vec![
        GlyphVar::default(),
        GlyphVar::default(),
        GlyphVar {
            shared_points: None,
            tuples: vec![t],
        },
    ];
    let data = font(&[gvar(g)]);
    let f = Font::parse(&data).unwrap().with_variation(WGHT, 700);
    assert_eq!(
        points(&f, 2),
        [(7, -3), (57, -3), (107, -3), (107, 97), (7, 97)]
    );
}

/// Arrondi au plus proche, moitié vers le haut, d'un rationnel exact :
/// la référence indépendante, calculée sans le 16.16 de la police (comme
/// fontTools, qui interpole en flottants et n'arrondit qu'à la fin).
fn exact_round(num: i128, den: i128) -> i128 {
    (2 * num + den).div_euclid(2 * den)
}

/// L'écart interpolé d'un point non touché garde son arrondi au 1/65 536
/// près : deux tuples s'additionnent tout contre la moitié d'unité, et une
/// interpolation tronquée vers zéro passerait de l'autre côté.
///
/// Contour (0, 0), (1, 0), (7, 0), (7, 100), (0, 100) ; axe 0 / 0 / 16 384
/// (la valeur de l'axe est la coordonnée normalisée). À la coordonnée `c` :
/// le tuple A, de sommet 1, déplace tout le contour de `dx` (facteur
/// c / 16 384) ; le tuple B, de sommet `c` (facteur 1), touche les points 0
/// (écart 0) et 2 (écart −2), et le point 1 reçoit −2 × 1/7 par
/// interpolation. Écart exact du point 1 : dx × c / 16 384 − 2/7.
/// - dx = 1, c = 12 873 : 0,499 991… → 0 (tronqué : 1) ;
/// - dx = −1, c = 3 511 : −0,500 008… → −1 (tronqué : 0).
#[test]
fn interpolated_deltas_keep_their_rounding() {
    for (dx, c) in [(1i16, 12_873i16), (-1, 3_511)] {
        let mut fb = FontBuilder::new(1000);
        fb.glyph(Glyph::Empty { advance: 500 });
        fb.glyph(Glyph::Simple {
            contours: vec![vec![
                (0, 0, true),
                (1, 0, true),
                (7, 0, true),
                (7, 100, true),
                (0, 100, true),
            ]],
            advance: 300,
        });
        fb.table(*b"fvar", var::fvar(&[(WGHT, 0, 0, i32::from(ONE))]));
        // Cinq points et quatre points fantômes, immobiles.
        let a = tuple(&[ONE], &[dx, dx, dx, dx, dx, 0, 0, 0, 0], &[0; 9]);
        let mut b = tuple(&[c], &[0, -2], &[0, 0]);
        b.points = Some(vec![0, 2]);
        let g = vec![
            GlyphVar::default(),
            GlyphVar {
                shared_points: None,
                tuples: vec![a, b],
            },
        ];
        fb.table(*b"gvar", var::gvar(1, &[], &g));
        let data = fb.build();
        let f = Font::parse(&data)
            .unwrap()
            .with_variation(WGHT, i32::from(c));
        assert_eq!(f.coords(), [c]);
        // Écarts exacts : dx × c / 16 384 plus la part du tuple B (0 au
        // point 0, −2/7 au point 1, −2 aux points 2 et 3, 0 au point 4).
        let at = |b_num: i128, b_den: i128| {
            let (dx, c) = (i128::from(dx), i128::from(c));
            exact_round(dx * c * b_den + b_num * 16_384, 16_384 * b_den) as i32
        };
        let expected = [
            (at(0, 1), 0),
            (1 + at(-2, 7), 0),
            (7 + at(-2, 1), 0),
            (7 + at(-2, 1), 100),
            (at(0, 1), 100),
        ];
        assert_eq!(points(&f, 1), expected, "dx = {dx}, c = {c}");
    }
    // Valeurs attendues écrites à la main, pour que la référence elle-même
    // soit vérifiée : le point 1 reste en x = 1 puis passe en x = 0.
    assert_eq!(exact_round(12_873 * 7 - 2 * 16_384, 16_384 * 7), 0);
    assert_eq!(exact_round(-3_511 * 7 - 2 * 16_384, 16_384 * 7), -1);
}

#[test]
fn shared_point_numbers_apply_to_every_tuple() {
    let g = vec![
        GlyphVar::default(),
        GlyphVar {
            shared_points: Some(vec![1, 3]),
            tuples: vec![
                tuple(&[ONE], &[10, 10], &[0, 0]),
                tuple(&[-ONE], &[0, 0], &[6, 6]),
            ],
        },
    ];
    let data = font(&[gvar(g)]);
    let f = Font::parse(&data).unwrap();
    // Points 1 et 3 touchés, d'écarts égaux : 0 et 2 suivent.
    assert_eq!(
        points(&f.with_variation(WGHT, 700), 1),
        [(10, 0), (110, 0), (110, 100), (10, 100)]
    );
    assert_eq!(
        points(&f.with_variation(WGHT, 100), 1),
        [(0, 6), (100, 6), (100, 106), (0, 106)]
    );
}

#[test]
fn phantom_points_or_hvar_vary_the_advance() {
    // Fantômes : 4 points du carré puis gauche, droite, haut, bas.
    let data = font(&[gvar(on_square(vec![tuple(
        &[ONE],
        &[0, 0, 0, 0, -10, 30, 0, 0],
        &[0; 8],
    )]))]);
    let f = Font::parse(&data).unwrap();
    assert_eq!(f.advance(GlyphId(1)), 300);
    assert_eq!(f.with_variation(WGHT, 700).advance(GlyphId(1)), 340);
    assert_eq!(f.with_variation(WGHT, 550).advance(GlyphId(1)), 320);
    // HVAR présent : il l'emporte sur les fantômes.
    let hvar = var::hvar(
        &[vec![(0, ONE, ONE)]],
        &[vec![0], vec![50], vec![0], vec![-20]],
    );
    let data = font(&[
        gvar(on_square(vec![tuple(
            &[ONE],
            &[0, 0, 0, 0, -10, 30, 0, 0],
            &[0; 8],
        )])),
        (b"HVAR", hvar),
    ]);
    let f = Font::parse(&data).unwrap();
    assert_eq!(f.with_variation(WGHT, 700).advance(GlyphId(1)), 350);
    assert_eq!(f.with_variation(WGHT, 550).advance(GlyphId(1)), 325);
    assert_eq!(f.with_variation(WGHT, 700).advance(GlyphId(3)), 580);
    assert_eq!(f.with_variation(WGHT, 100).advance(GlyphId(1)), 300);
}

#[test]
fn composite_offsets_vary() {
    let g = vec![
        GlyphVar::default(),
        on_square(vec![tuple(&[ONE], &[10, 10, 10, 10, 0, 0, 0, 0], &[0; 8])])
            .pop()
            .unwrap(),
        GlyphVar::default(),
        GlyphVar {
            shared_points: None,
            tuples: vec![tuple(&[ONE], &[50, 0, 0, 0, 0], &[-4, 0, 0, 0, 0])],
        },
    ];
    let data = font(&[gvar(g)]);
    let f = Font::parse(&data).unwrap().with_variation(WGHT, 700);
    // Carré varié (+10) puis composant décalé de (200 + 50, −4).
    assert_eq!(points(&f, 3), square(260, -4));
}

#[test]
fn varied_glyphs_render_with_their_varied_bounds() {
    let data = font(&[gvar(on_square(vec![tuple(
        &[ONE],
        &[0, 400, 400, 0, 0, 0, 0, 0],
        &[0, 0, 300, 300, 0, 0, 0, 0],
    )]))]);
    let f = Font::parse(&data).unwrap().with_variation(WGHT, 700);
    let b = f.bounds(GlyphId(1)).unwrap().unwrap();
    assert_eq!((b.x_min, b.y_min, b.x_max, b.y_max), (0, 0, 500, 400));
    // 10 px par em : 5 × 4 px pleins.
    let img = rasterize(&f, GlyphId(1), Fixed::from_int(10), 0)
        .unwrap()
        .unwrap();
    let total: u32 = img.mask().data().iter().map(|&v| u32::from(v)).sum();
    assert_eq!(total, 20 * 255);
    // Le cache distingue les instances.
    let regular = Font::parse(&data).unwrap();
    let mut cache = GlyphCache::new(1 << 20);
    let a = cache
        .glyph(0, &regular, GlyphId(1), Fixed::from_int(10), 0)
        .unwrap()
        .cloned();
    let b = cache
        .glyph(0, &f, GlyphId(1), Fixed::from_int(10), 0)
        .unwrap()
        .cloned();
    assert_ne!(a, b);
    assert_eq!(cache.len(), 2);
}

#[test]
fn hostile_variation_tables_never_panic() {
    let mut rng = Rng::from_env(0x5EED_0010);
    let mut t = tuple(&[HALF], &[3, -300, 5, 7, 1, 2], &[9, 8, 7, 6, 5, 4]);
    t.inter = Some((vec![0], vec![ONE]));
    t.points = Some(vec![0, 1, 2, 3, 4, 5]);
    let g = vec![
        GlyphVar::default(),
        GlyphVar {
            shared_points: Some(vec![0, 2]),
            tuples: vec![t.clone(), tuple(&[ONE], &[1, 2], &[3, 4])],
        },
        GlyphVar {
            shared_points: None,
            tuples: vec![t],
        },
        GlyphVar {
            shared_points: None,
            tuples: vec![tuple(&[ONE], &[50, 0, 0, 0, 0], &[-4, 0, 0, 0, 0])],
        },
    ];
    let base = [
        (*b"gvar", var::gvar(1, &[vec![ONE]], &g)),
        (*b"fvar", var::fvar(&[(WGHT, 100, 400, 700)])),
        (
            *b"avar",
            var::avar(&[vec![(-ONE, -ONE), (0, 0), (ONE, ONE)]]),
        ),
        (
            *b"HVAR",
            var::hvar(
                &[vec![(0, ONE, ONE)]],
                &[vec![0], vec![50], vec![0], vec![-20]],
            ),
        ),
    ];
    for _ in 0..if cfg!(miri) { 8 } else { 600 } {
        let mut tables = base.clone();
        for (_, t) in &mut tables {
            for _ in 0..rng.range_i32(0, 4) {
                let i = rng.below(t.len() as u64) as usize;
                t[i] = rng.below(256) as u8;
            }
            if rng.below(4) == 0 {
                let n = rng.below(t.len() as u64) as usize;
                t.truncate(n);
            }
        }
        let refs: Vec<(&[u8; 4], Vec<u8>)> = tables.iter().map(|(k, v)| (k, v.clone())).collect();
        let data = font(&refs);
        let Ok(f) = Font::parse(&data) else { continue };
        for w in [100, 250, 400, 550, 700] {
            let v = f.with_variation(WGHT, w);
            for g in 0..4 {
                let _ = v.outline(GlyphId(g), &mut Recorder::default());
                let _ = v.advance(GlyphId(g));
                let _ = rasterize(&v, GlyphId(g), Fixed::from_int(12), 1);
            }
        }
    }
}

// --- Vraies polices : graisse 600 contre une instance statique ---------

/// Empreinte FNV-1a 64 du contour (segments émis) et de l'avance de
/// chaque glyphe.
struct Fnv(u64);

impl Fnv {
    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.0 = (self.0 ^ u64::from(x)).wrapping_mul(0x0100_0000_01B3);
        }
    }
    fn tok(&mut self, t: u8, v: &[i32]) {
        self.bytes(&[t]);
        for x in v {
            self.bytes(&x.to_le_bytes());
        }
    }
}

impl OutlineSink for Fnv {
    fn move_to(&mut self, x: i32, y: i32) {
        self.tok(b'M', &[x, y]);
    }
    fn line_to(&mut self, x: i32, y: i32) {
        self.tok(b'L', &[x, y]);
    }
    fn quad_to(&mut self, cx: i32, cy: i32, x: i32, y: i32) {
        self.tok(b'Q', &[cx, cy, x, y]);
    }
    fn close(&mut self) {
        self.tok(b'Z', &[]);
    }
}

fn fingerprint(f: &Font<'_>) -> u64 {
    fingerprint_of(f, 0..f.glyph_count() as u16)
}

/// Empreinte des glyphes `ids` seulement (avances et contours).
fn fingerprint_of(f: &Font<'_>, ids: impl IntoIterator<Item = u16>) -> u64 {
    let mut h = Fnv(0xCBF2_9CE4_8422_2325);
    for g in ids {
        h.tok(b'A', &[i32::from(f.advance(GlyphId(g)))]);
        if f.outline(GlyphId(g), &mut h).is_err() {
            h.tok(b'E', &[]);
        }
    }
    h.0
}

/// Empreintes calculées par fontTools 4.69.1
/// (`design/outils/references_fonttools.py`) : instance statique
/// (`varLib.instancer`, `wght` = 600) enregistrée puis relue (coordonnées
/// entières), contours parcourus comme `glyf::contour`. L'instance par
/// défaut (400) contrôle l'émulation elle-même.
const ATKINSON_400: u64 = 0x25e1_3f94_30df_931a;
const ATKINSON_600: u64 = 0x8b89_62c8_c05f_c7ad;
const MONO_400: u64 = 0x5a6b_ee97_f34f_d72f;
const MONO_600: u64 = 0xc72c_c138_dcda_8edc;

#[test]
#[cfg_attr(
    miri,
    ignore = "deux polices entières : trop lent sous Miri ; sous Miri, sampled_glyphs_at_600_match_the_checked_instance"
)]
fn charter_fonts_at_600_match_a_static_instance() {
    let a = Font::parse(ATKINSON).unwrap();
    let m = Font::parse(MONO).unwrap();
    assert_eq!(fingerprint(&a), ATKINSON_400, "émulation de référence");
    assert_eq!(fingerprint(&m), MONO_400, "émulation de référence");
    assert_eq!(fingerprint(&a.with_weight(600)), ATKINSON_600);
    assert_eq!(fingerprint(&m.with_weight(600)), MONO_600);
}

/// Échantillon des glyphes de la charte : ceux de lettres à diacritiques
/// (composites), de ligatures et de chiffres, plus un glyphe sur 97.
fn sample(f: &Font<'_>) -> Vec<u16> {
    let mut ids: Vec<u16> = "AaÉéĈçŒœ1ﬁ→Жў"
        .chars()
        .filter_map(|c| f.glyph_index(c))
        .map(|g| g.0)
        .chain((0..f.glyph_count() as u16).step_by(97))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// Empreintes de l'échantillon, prises sur l'hôte quand
/// `charter_fonts_at_600_match_a_static_instance` passe (polices entières
/// comparées à fontTools) : sous Miri, les mêmes chemins (`gvar` des
/// glyphes simples et composites, `avar`, `HVAR`, interpolation des points
/// non touchés) sur une quarantaine de glyphes par police.
const SAMPLE_ATKINSON_400: u64 = 0x7519_11d7_d9c6_3f86;
const SAMPLE_ATKINSON_600: u64 = 0x0d91_3a4a_b5da_2d12;
const SAMPLE_MONO_400: u64 = 0x3541_c44d_eab9_6486;
const SAMPLE_MONO_600: u64 = 0x7bd5_c688_2ae3_c1a0;

#[test]
fn sampled_glyphs_at_600_match_the_checked_instance() {
    let a = Font::parse(ATKINSON).unwrap();
    let m = Font::parse(MONO).unwrap();
    let got = [
        fingerprint_of(&a, sample(&a)),
        fingerprint_of(&a.with_weight(600), sample(&a)),
        fingerprint_of(&m, sample(&m)),
        fingerprint_of(&m.with_weight(600), sample(&m)),
    ];
    assert_eq!(
        got,
        [
            SAMPLE_ATKINSON_400,
            SAMPLE_ATKINSON_600,
            SAMPLE_MONO_400,
            SAMPLE_MONO_600
        ]
    );
    // Des composites sont dans l'échantillon (« é » au moins).
    let e = a.glyph_index('é').unwrap();
    assert!(sample(&a).contains(&e.0));
}

#[test]
fn weight_600_is_wider_and_darker() {
    let a = Font::parse(ATKINSON).unwrap();
    let bold = a.with_weight(600);
    let g = a.glyph_index('o').unwrap();
    assert!(bold.advance(g) > a.advance(g));
    let cover = |f: &Font<'_>| -> u32 {
        let img = rasterize(f, g, Fixed::from_int(40), 0).unwrap().unwrap();
        img.mask().data().iter().map(|&v| u32::from(v)).sum()
    };
    assert!(cover(&bold) > cover(&a) * 11 / 10);
    // La mise en forme suit l'instance.
    let w400: i32 = shape(std::slice::from_ref(&a), "Silex", &Style::new(14))
        .iter()
        .map(|g| g.advance.raw())
        .sum();
    let w600: i32 = shape(&[bold], "Silex", &Style::new(14))
        .iter()
        .map(|g| g.advance.raw())
        .sum();
    assert!(w600 > w400);
}

/// Échelle de la charte (3.2) aux graisses 400 et 600, clair sur sombre.
#[test]
#[cfg_attr(
    miri,
    ignore = "six lignes dont quatre à 600 : trop lent sous Miri ; dessin couvert par text_lines, variation par weight_600_is_wider_and_darker"
)]
fn charter_scale_matches_reference() {
    use jaspe_geom::Point;
    use jaspe_raster::{Color, Surface};
    use jaspe_testkit::{Pnm, PnmKind, assert_reference};
    use jaspe_text::{DEFAULT_GLYPH_CACHE_BYTES, Layout, Paragraph};
    let regular = Font::parse(ATKINSON).unwrap();
    let mono = Font::parse(MONO).unwrap();
    let bold = [regular.with_weight(600), mono.with_weight(600)];
    let normal = [regular, mono];
    let (w, h) = (420u32, 196u32);
    let mut s = Surface::new(w, h, Color::rgb(31, 35, 41)).unwrap();
    let mut cache = GlyphCache::new(DEFAULT_GLYPH_CACHE_BYTES);
    let ink = Color::rgb(231, 238, 245);
    let mut y = 4;
    for (id, fonts, px, lh, text) in [
        (0u32, &normal, 12, 16, "légende 12/16 — 400"),
        (0, &normal, 14, 20, "corps 14/20 — Silex taille la pierre"),
        (
            1,
            &bold,
            14,
            20,
            "corps_fort 14/20 — Silex taille la pierre",
        ),
        (1, &bold, 16, 24, "titre 16/24 — Réglages réseau"),
        (1, &bold, 20, 28, "entête 20/28 — Réglages"),
        (1, &bold, 28, 36, "affichage 28/36 — Bonjour"),
    ] {
        let p = Paragraph::new(fonts, text.as_bytes(), &Style::new(px), &Layout::new(lh));
        let mut cv = s.canvas();
        p.draw(fonts, &mut cache, id, &mut cv, Point::new(8, y), ink, ink)
            .unwrap();
        y += lh + 8;
    }
    let mut out = Pnm::new(PnmKind::Gray, w as usize, h as usize);
    for (i, p) in s.data().iter().enumerate() {
        out.data[i] = (p >> 8) as u8;
    }
    assert_reference("text_weights", &out);
}

/// Empreinte du crénage de toutes les paires de glyphes des caractères
/// ASCII imprimables (comme `kerning_fingerprint` du script fontTools).
fn kerning_fingerprint(f: &Font<'_>) -> u64 {
    kerning_fingerprint_of(f, (0x20u8..0x7F).map(char::from))
}

/// Empreinte du crénage des paires de glyphes des caractères `chars`.
fn kerning_fingerprint_of(f: &Font<'_>, chars: impl IntoIterator<Item = char>) -> u64 {
    let mut ids: Vec<u16> = chars
        .into_iter()
        .filter_map(|c| f.glyph_index(c))
        .map(|g| g.0)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let mut h = Fnv(0xCBF2_9CE4_8422_2325);
    for &l in &ids {
        for &r in &ids {
            let k = f.kerning(GlyphId(l), GlyphId(r));
            h.tok(b'K', &[i32::from(l), i32::from(r), k]);
        }
    }
    h.0
}

/// Constat M8 : le crénage GPOS d'Atkinson porte des tables de variation
/// (format de valeur 0x44, avance et sa variation) ; à 600, les paires
/// doivent suivre l'instance, comme dans la police statique de fontTools.
const ATKINSON_KERN_400: u64 = 0x398c_1bc5_fa42_8128;
const ATKINSON_KERN_600: u64 = 0xb400_2232_14c6_cf21;
const MONO_KERN: u64 = 0x2426_3f59_1cdb_09e6;

#[test]
#[cfg_attr(
    miri,
    ignore = "9 000 paires : trop lent sous Miri ; sous Miri, sampled_kerning_at_600_matches_the_checked_instance"
)]
fn charter_kerning_at_600_matches_a_static_instance() {
    let a = Font::parse(ATKINSON).unwrap();
    let m = Font::parse(MONO).unwrap();
    assert_eq!(
        kerning_fingerprint(&a),
        ATKINSON_KERN_400,
        "émulation de référence"
    );
    assert_eq!(kerning_fingerprint(&m), MONO_KERN);
    assert_eq!(kerning_fingerprint(&m.with_weight(600)), MONO_KERN);
    assert_eq!(kerning_fingerprint(&a.with_weight(600)), ATKINSON_KERN_600);
}

/// Paires des lettres qui se crénent le plus (« AV », « To », « y. »…) :
/// empreintes prises sur l'hôte quand
/// `charter_kerning_at_600_matches_a_static_instance` passe (toutes les
/// paires ASCII comparées à fontTools). Sous Miri, les mêmes chemins (GPOS
/// par classes et par paires, variation du crénage par le magasin de GDEF)
/// sur 169 paires.
const KERN_PAIRS: &str = "AVTWYLPaovy.,";
const SAMPLE_KERN_400: u64 = 0x957b_6f95_27c2_1f26;
const SAMPLE_KERN_600: u64 = 0xa456_8cf8_5247_0e1e;
const SAMPLE_KERN_MONO: u64 = 0x4409_13d3_7e89_13da;

#[test]
fn sampled_kerning_at_600_matches_the_checked_instance() {
    let a = Font::parse(ATKINSON).unwrap();
    let m = Font::parse(MONO).unwrap();
    let got = [
        kerning_fingerprint_of(&a, KERN_PAIRS.chars()),
        kerning_fingerprint_of(&a.with_weight(600), KERN_PAIRS.chars()),
        kerning_fingerprint_of(&m.with_weight(600), KERN_PAIRS.chars()),
    ];
    assert_eq!(got, [SAMPLE_KERN_400, SAMPLE_KERN_600, SAMPLE_KERN_MONO]);
    assert_ne!(got[0], got[1], "le crénage suit la graisse");
}
