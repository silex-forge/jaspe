//! Mise en forme simple : décodage, repli, règles de la charte, GSUB,
//! crénage, marques ; polices forgées (valeurs exactes) et vraies
//! polices de la charte.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::otl::{self, ChainRule, Lookup, lookup};
use common::{FontBuilder, Glyph};
use jaspe_geom::Fixed;
use jaspe_testkit::Rng;
use jaspe_text::{Font, GlyphKind, ShapedGlyph, Style, shape, shape_bytes};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
const MONO: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono[wght].ttf");

// Glyphes de la police forgée.
const A: u16 = 1;
const B: u16 = 2;
const F: u16 = 3;
const I: u16 = 4;
const FI: u16 = 5;
const ACUTE: u16 = 6;
const X: u16 = 7;
const DOTLESS: u16 = 8;
const GRAVE: u16 = 9;

fn rect(x0: i16, y0: i16, x1: i16, y1: i16) -> Vec<(i16, i16, bool)> {
    vec![
        (x0, y0, true),
        (x1, y0, true),
        (x1, y1, true),
        (x0, y1, true),
    ]
}

/// Police forgée (1 000 unités par em) et ses tables de mise en forme.
fn forged(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut fb = FontBuilder::new(1000);
    let simple = |c: Vec<(i16, i16, bool)>, advance: u16| Glyph::Simple {
        contours: vec![c],
        advance,
    };
    fb.glyph(Glyph::Empty { advance: 500 });
    fb.glyph(simple(rect(0, 0, 500, 500), 500)); // a
    fb.glyph(simple(rect(0, 0, 400, 700), 400)); // b
    fb.glyph(simple(rect(0, 0, 300, 700), 300)); // f
    fb.glyph(simple(rect(0, 0, 200, 600), 200)); // i
    fb.glyph(simple(rect(0, 0, 550, 700), 550)); // fi
    fb.glyph(simple(rect(-200, 600, -100, 700), 300)); // aigu
    fb.glyph(simple(rect(0, 0, 600, 500), 600)); // x
    fb.glyph(simple(rect(0, 0, 200, 450), 200)); // ı
    fb.glyph(simple(rect(-180, 600, -120, 700), 300)); // grave
    for (c, g) in [
        ('a', A),
        ('b', B),
        ('f', F),
        ('i', I),
        ('\u{0301}', ACUTE),
        ('x', X),
        ('\u{0131}', DOTLESS),
        ('\u{0300}', GRAVE),
    ] {
        fb.map(c, g);
    }
    for (tag, t) in tables {
        fb.table(**tag, t.clone());
    }
    fb.build()
}

fn gsub(features: &[(&[u8; 4], Vec<u16>)], lookups: &[Lookup]) -> (&'static [u8; 4], Vec<u8>) {
    (b"GSUB", otl::table(features, lookups, None))
}

fn style(px: i32) -> Style {
    Style::new(px)
}

fn ids(glyphs: &[ShapedGlyph]) -> Vec<u16> {
    glyphs
        .iter()
        .map(|g| match g.kind {
            GlyphKind::Glyph(id) => id.0,
            _ => u16::MAX,
        })
        .collect()
}

fn clusters(glyphs: &[ShapedGlyph]) -> Vec<u32> {
    glyphs.iter().map(|g| g.cluster).collect()
}

fn run(data: &[u8], text: &str) -> Vec<ShapedGlyph> {
    let f = Font::parse(data).unwrap();
    shape(&[f], text, &style(100))
}

/// 1 unité à 100 px pour 1 000 unités = 0,1 px.
fn units(u: i32) -> Fixed {
    Fixed::from_raw(u * 256 / 10)
}

#[test]
fn plain_text_uses_advances_and_byte_clusters() {
    let data = forged(&[]);
    let g = run(&data, "aéb");
    // « é » n'est pas dans la police : glyphe manquant, grappe en octets.
    assert_eq!(clusters(&g), [0, 1, 3]);
    assert_eq!(g[0].advance, units(500));
    assert!(matches!(g[1].kind, GlyphKind::Missing('é')));
    assert_eq!(g[2].advance, units(400));
}

#[test]
fn invalid_utf8_becomes_replacement_characters() {
    let data = forged(&[]);
    let f = Font::parse(&data).unwrap();
    let g = shape_bytes(&[f], b"a\xFFb\xE2\x82", &style(20));
    let kinds: Vec<GlyphKind> = g.iter().map(|g| g.kind).collect();
    assert_eq!(clusters(&g), [0, 1, 2, 3]);
    assert!(matches!(kinds[1], GlyphKind::Missing('\u{FFFD}')));
    assert!(matches!(kinds[3], GlyphKind::Missing('\u{FFFD}')));
}

#[test]
fn single_multiple_and_delta_substitutions() {
    let data = forged(&[gsub(
        &[(b"ccmp", vec![0, 1]), (b"rlig", vec![2])],
        &[
            lookup(1, vec![otl::single(&[(A, B)])]),
            lookup(2, vec![otl::multiple(&[(X, vec![F, I, A])])]),
            lookup(1, vec![otl::single_delta(&[I], 4)]),
        ],
    )]);
    let g = run(&data, "axb");
    // Chaque recherche passe une fois, dans l'ordre : le « a » produit
    // par la substitution multiple n'est pas repris par la première.
    assert_eq!(ids(&g), [B, F, DOTLESS, A, B]);
    assert_eq!(clusters(&g), [0, 1, 1, 1, 2]);
}

#[test]
fn features_outside_the_set_are_not_applied() {
    let data = forged(&[gsub(
        &[(b"smcp", vec![0]), (b"calt", vec![0])],
        &[lookup(1, vec![otl::single(&[(A, B)])])],
    )]);
    assert_eq!(ids(&run(&data, "a")), [A]);
}

#[test]
fn ligatures_merge_clusters_and_respect_ignore_marks() {
    let mut lig = lookup(
        4,
        vec![otl::ligatures(&[(vec![F, I, A], X), (vec![F, I], FI)])],
    );
    lig.flag = 0x0008;
    let gdef = (b"GDEF", otl::gdef(&[(ACUTE, 3), (GRAVE, 3)], &[]));
    let data = forged(&[gsub(&[(b"liga", vec![0])], &[lig]), gdef]);
    let g = run(&data, "fib");
    assert_eq!(ids(&g), [FI, B]);
    assert_eq!(clusters(&g), [0, 2]);
    assert_eq!(g[0].advance, units(550));
    // La marque est sautée : la ligature se fait, la marque reste après.
    let g = run(&data, "f\u{0301}ia");
    assert_eq!(ids(&g), [X, ACUTE]);
    // Première ligature de la liste qui convient.
    assert_eq!(ids(&run(&data, "fia")), [X]);
    assert_eq!(ids(&run(&data, "fb")), [F, B]);
}

#[test]
fn ligature_without_ignore_flag_is_blocked_by_a_mark() {
    let data = forged(&[gsub(
        &[(b"liga", vec![0])],
        &[lookup(4, vec![otl::ligatures(&[(vec![F, I], FI)])])],
    )]);
    assert_eq!(ids(&run(&data, "f\u{0301}i")), [F, ACUTE, I]);
}

/// « i » devient « ı » devant une marque haute (comme le `ccmp`
/// d'Atkinson), en format 3, avec un jeu de marques.
#[test]
fn chain_format3_with_mark_filtering_set() {
    let mut chain = lookup(
        6,
        vec![otl::chain3(&[], &[vec![I]], &[vec![ACUTE]], &[(0, 1)])],
    );
    chain.flag = 0x0010;
    chain.mark_set = Some(0);
    let gdef = (
        b"GDEF",
        otl::gdef(&[(ACUTE, 3), (GRAVE, 3)], &[vec![ACUTE]]),
    );
    let data = forged(&[
        gsub(
            &[(b"ccmp", vec![0])],
            &[chain, lookup(1, vec![otl::single(&[(I, DOTLESS)])])],
        ),
        gdef,
    ]);
    assert_eq!(ids(&run(&data, "i\u{0301}")), [DOTLESS, ACUTE]);
    // Le grave n'est pas dans le jeu : sauté, l'aigu suivant compte.
    assert_eq!(
        ids(&run(&data, "i\u{0300}\u{0301}")),
        [DOTLESS, GRAVE, ACUTE]
    );
    assert_eq!(ids(&run(&data, "i\u{0300}")), [I, GRAVE]);
    assert_eq!(ids(&run(&data, "ia")), [I, A]);
}

#[test]
fn chain_backtrack_and_lookahead() {
    let data = forged(&[gsub(
        &[(b"ccmp", vec![0])],
        &[
            lookup(
                6,
                vec![otl::chain3(
                    &[vec![A], vec![B]],
                    &[vec![I]],
                    &[vec![F]],
                    &[(0, 1)],
                )],
            ),
            lookup(1, vec![otl::single(&[(I, DOTLESS)])]),
        ],
    )]);
    // Arrière : le plus proche d'abord (« a » juste avant, « b » avant lui).
    assert_eq!(ids(&run(&data, "baif")), [B, A, DOTLESS, F]);
    assert_eq!(ids(&run(&data, "abif")), [A, B, I, F]);
    assert_eq!(ids(&run(&data, "bai")), [B, A, I]);
    assert_eq!(ids(&run(&data, "ifa")), [I, F, A]);
}

#[test]
fn chain_formats_1_and_2() {
    let rule = |input: Vec<u16>, ahead: Vec<u16>| ChainRule {
        back: vec![],
        input,
        ahead,
        recs: vec![(1, 2)],
    };
    // Format 1 : « f i » suivi de « a » : le « i » (position 1) change.
    let data = forged(&[gsub(
        &[(b"ccmp", vec![0])],
        &[
            lookup(6, vec![otl::chain1(&[(F, rule(vec![I], vec![A]))])]),
            lookup(1, vec![]),
            lookup(1, vec![otl::single(&[(I, DOTLESS)])]),
        ],
    )]);
    assert_eq!(ids(&run(&data, "fia")), [F, DOTLESS, A]);
    assert_eq!(ids(&run(&data, "fib")), [F, I, B]);
    // Format 2 : classes (f = 1, i = 2, a = 3).
    let classes: &[(u16, u16)] = &[(F, 1), (I, 2), (A, 3)];
    let data = forged(&[gsub(
        &[(b"ccmp", vec![0])],
        &[
            lookup(
                6,
                vec![otl::chain2(
                    &[F],
                    [classes, classes, classes],
                    &[(1, rule(vec![2], vec![3]))],
                )],
            ),
            lookup(1, vec![]),
            lookup(1, vec![otl::single(&[(I, DOTLESS)])]),
        ],
    )]);
    assert_eq!(ids(&run(&data, "fia")), [F, DOTLESS, A]);
    assert_eq!(ids(&run(&data, "fii")), [F, I, I]);
}

#[test]
fn extension_lookups_are_followed() {
    let data = forged(&[(
        b"GSUB",
        otl::table(
            &[(b"liga", vec![0])],
            &[lookup(4, vec![otl::ligatures(&[(vec![F, I], FI)])])],
            Some(7),
        ),
    )]);
    assert_eq!(ids(&run(&data, "fi")), [FI]);
}

#[test]
fn self_recursive_chain_is_bounded() {
    let data = forged(&[gsub(
        &[(b"ccmp", vec![0])],
        &[lookup(
            6,
            vec![otl::chain3(&[], &[vec![A]], &[], &[(0, 0)])],
        )],
    )]);
    assert_eq!(ids(&run(&data, &"a".repeat(200))), vec![A; 200]);
}

fn gpos_marks(base_anchor: (i16, i16), mark_anchor: (i16, i16)) -> (&'static [u8; 4], Vec<u8>) {
    let mb = otl::mark_base(
        &[(ACUTE, 0, mark_anchor.0, mark_anchor.1)],
        &[(A, vec![Some(base_anchor)]), (B, vec![None])],
        1,
    );
    let mm = otl::mark_base(&[(GRAVE, 0, 0, 0)], &[(ACUTE, vec![Some((50, 200))])], 1);
    (
        b"GPOS",
        otl::table(
            &[(b"mark", vec![0]), (b"mkmk", vec![1])],
            &[lookup(4, vec![mb]), lookup(6, vec![mm])],
            None,
        ),
    )
}

#[test]
fn marks_attach_to_bases_and_marks() {
    let gdef = (
        b"GDEF",
        otl::gdef(&[(A, 1), (B, 1), (ACUTE, 3), (GRAVE, 3)], &[]),
    );
    let data = forged(&[gpos_marks((250, 600), (100, 500)), gdef]);
    let g = run(&data, "a\u{0301}\u{0300}");
    assert_eq!(ids(&g), [A, ACUTE, GRAVE]);
    // Marques sans chasse (GDEF), même si `hmtx` leur en donne.
    assert_eq!(g[1].advance, Fixed::ZERO);
    assert_eq!(g[2].advance, Fixed::ZERO);
    // Aigu : 0 + 250 − 100 − 500 (stylo après « a ») = −350 ; 600 − 500
    // = 100 vers le haut.
    assert_eq!(g[1].x_offset, units(-350));
    assert_eq!(g[1].y_offset, units(-100));
    // Grave sur l'aigu : (−350 + 500 + 50) − 500, (100 + 200) vers le haut.
    assert_eq!(g[2].x_offset, units(-300));
    assert_eq!(g[2].y_offset, units(-300));
    assert_eq!(clusters(&g), [0, 0, 0]);
}

#[test]
fn kerning_skips_marks_and_marks_follow_their_base() {
    // Paire (a, b) de −50 par la table `kern` (le GPOS n'a pas de `kern`).
    let gdef = (
        b"GDEF",
        otl::gdef(&[(A, 1), (B, 1), (ACUTE, 3), (GRAVE, 3)], &[]),
    );
    let data = forged(&[
        gpos_marks((250, 600), (100, 500)),
        gdef,
        (b"kern", kern_table(A, B, -50)),
    ]);
    let g = run(&data, "a\u{0301}b");
    assert_eq!(g[0].advance, units(450));
    // La marque suit sa base, crénage compris : stylo après « a » = 450.
    assert_eq!(g[1].x_offset, units(-300));
}

fn kern_table(l: u16, r: u16, v: i16) -> Vec<u8> {
    let mut k = otl::Blob::default();
    k.u16(0)
        .u16(1)
        .u16(0)
        .u16(20)
        .u16(1)
        .u16(1)
        .u16(0)
        .u16(0)
        .u16(0);
    k.u16(l).u16(r).i16(v);
    k.b
}

#[test]
fn marks_without_gpos_are_centred_on_their_base() {
    let data = forged(&[]);
    let g = run(&data, "a\u{0301}");
    // Sans GDEF : marque Unicode sans chasse.
    assert_eq!(g[1].advance, Fixed::ZERO);
    // Centre de « a » : 250 ; centre de l'aigu : −150 ; origine de la
    // marque = origine de « a » + 400, soit 400 − 500 = −100.
    assert_eq!(g[1].x_offset, units(-100));
    assert_eq!(g[1].y_offset, Fixed::ZERO);
}

#[test]
fn a_cluster_prefers_the_font_that_covers_it_whole() {
    let mut fb = FontBuilder::new(1000);
    fb.glyph(Glyph::Empty { advance: 500 });
    fb.glyph(Glyph::Empty { advance: 700 });
    fb.map('a', 1);
    let only_a = fb.build();
    let full = forged(&[]);
    let fonts = [Font::parse(&only_a).unwrap(), Font::parse(&full).unwrap()];
    let g = shape(&fonts, "aa\u{0301}", &style(10));
    let font_of: Vec<u8> = g.iter().map(|g| g.font).collect();
    assert_eq!(font_of, [0, 1, 1]);
}

#[test]
fn hostile_layout_tables_never_panic() {
    let mut rng = Rng::from_env(0x5EED_0007);
    let gdef = otl::gdef(&[(A, 1), (ACUTE, 3), (GRAVE, 3)], &[vec![ACUTE]]);
    let mut chain = lookup(
        6,
        vec![otl::chain3(
            &[vec![A]],
            &[vec![I]],
            &[vec![ACUTE]],
            &[(0, 1)],
        )],
    );
    chain.flag = 0x0010;
    chain.mark_set = Some(0);
    let sub = otl::table(
        &[(b"ccmp", vec![0, 1]), (b"liga", vec![2, 3])],
        &[
            chain,
            lookup(1, vec![otl::single(&[(I, DOTLESS)])]),
            lookup(4, vec![otl::ligatures(&[(vec![F, I], FI)])]),
            lookup(2, vec![otl::multiple(&[(X, vec![A, B, A])])]),
        ],
        None,
    );
    let (_, pos) = gpos_marks((250, 600), (100, 500));
    let texts = [
        "fi\u{0301}xa\u{0301}\u{0300}b",
        "ai\u{0301}",
        "xxxxfif\u{0300}",
    ];
    for round in 0..if cfg!(miri) { 6 } else { 300 } {
        let (mut s, mut p, mut d) = (sub.clone(), pos.clone(), gdef.clone());
        for t in [&mut s, &mut p, &mut d] {
            for _ in 0..rng.range_i32(1, 6) {
                let i = rng.below(t.len() as u64) as usize;
                t[i] = rng.below(256) as u8;
            }
            if rng.coin() {
                let n = rng.below(t.len() as u64) as usize;
                t.truncate(n);
            }
        }
        let data = forged(&[(b"GSUB", s), (b"GPOS", p), (b"GDEF", d)]);
        let f = Font::parse(&data).unwrap();
        let g = shape(&[f], texts[round % texts.len()], &style(14));
        assert!(g.len() <= 64, "tampon borné");
    }
}

// --- Vraies polices de la charte -------------------------------------

fn charter() -> (Font<'static>, Font<'static>) {
    (Font::parse(ATKINSON).unwrap(), Font::parse(MONO).unwrap())
}

#[test]
fn fallback_is_per_cluster_and_missing_has_digit_width() {
    let (a, m) = charter();
    let zero = a.advance(a.glyph_index('0').unwrap());
    let fonts = [a, m];
    let g = shape(&fonts, "aЖ\u{4E00}b", &style(14));
    let font_of: Vec<u8> = g.iter().map(|g| g.font).collect();
    assert_eq!(font_of[0], 0);
    assert_eq!(font_of[1], 1, "Ж vient de JetBrains Mono");
    assert!(matches!(g[2].kind, GlyphKind::Missing('\u{4E00}')));
    let upem = i32::from(fonts[0].units_per_em());
    let want = (i32::from(zero) * 14 * 256 + upem / 2) / upem;
    assert_eq!(g[2].advance, Fixed::from_raw(want));
    assert_eq!(g[3].font, 0);
}

#[test]
fn charter_space_rules() {
    let (a, _) = charter();
    let upem = i32::from(a.units_per_em());
    let hyphen = a.glyph_index('-').unwrap();
    assert!(a.glyph_index('\u{202F}').is_none() && a.glyph_index('\u{2011}').is_none());
    let fonts = [a];
    let g = shape(
        &fonts,
        "1\u{202F}000\u{2009}x\u{2011}y\u{200B}z",
        &style(14),
    );
    let blank = Fixed::from_raw(((upem / 5) * 14 * 256 + upem / 2) / upem);
    assert_eq!(g[1].kind, GlyphKind::Blank);
    assert_eq!(g[1].advance, blank);
    // U+2009 est dans Atkinson : son glyphe sert.
    assert!(matches!(g[5].kind, GlyphKind::Glyph(_)));
    assert_eq!(g[7].kind, GlyphKind::Glyph(hyphen));
    // U+200B : format invisible, sans chasse.
    assert_eq!(g[9].kind, GlyphKind::Blank);
    assert_eq!(g[9].advance, Fixed::ZERO);
    assert!(g.iter().all(|g| !matches!(g.kind, GlyphKind::Missing(_))));
}

#[test]
fn atkinson_ccmp_dotless_i_and_capital_accents() {
    let (a, _) = charter();
    let dotless = a.glyph_index('\u{0131}').unwrap();
    let acute = a.glyph_index('\u{0301}').unwrap();
    let fonts = [a];
    let g = shape(&fonts, "i\u{0301}", &style(14));
    assert_eq!(g[0].kind, GlyphKind::Glyph(dotless));
    let g = shape(&fonts, "E\u{0301}", &style(14));
    assert_ne!(g[1].kind, GlyphKind::Glyph(acute), "variante .case");
    let g = shape(&fonts, "e\u{0301}", &style(14));
    assert_eq!(g[1].kind, GlyphKind::Glyph(acute));
}

/// La marque posée par GPOS tombe au même endroit que l'accent du
/// caractère précomposé « é » (composite e + aigu).
#[test]
fn atkinson_combining_acute_matches_precomposed() {
    let (a, _) = charter();
    let fonts = [a];
    let px = 100;
    let g = shape(&fonts, "e\u{0301}", &style(px));
    let GlyphKind::Glyph(mark) = g[1].kind else {
        panic!()
    };
    let f = &fonts[0];
    let mb = f.bounds(mark).unwrap().unwrap();
    let upem = i32::from(f.units_per_em());
    let to_units = |v: Fixed| (v.raw() * upem + px * 128) / (px * 256);
    let left = to_units(g[0].advance.saturating_add(g[1].x_offset)) + mb.x_min;
    let top = mb.y_max - to_units(g[1].y_offset);
    // Accent du précomposé : points au-dessus de la hauteur d'x.
    let mut rec = common::Recorder::default();
    f.outline(f.glyph_index('é').unwrap(), &mut rec).unwrap();
    let accent: Vec<(i32, i32)> = rec
        .on_curve_points()
        .into_iter()
        .filter(|p| p.1 > 560)
        .collect();
    let want_left = accent.iter().map(|p| p.0).min().unwrap();
    let want_top = accent.iter().map(|p| p.1).max().unwrap();
    assert!((left - want_left).abs() <= 1, "{left} {want_left}");
    assert!((top - want_top).abs() <= 1, "{top} {want_top}");
}

#[test]
fn jetbrains_mark_ligature_is_applied() {
    let (_, m) = charter();
    let circ = m.glyph_index('\u{0302}').unwrap();
    let fonts = [m];
    let g = shape(&fonts, "a\u{0302}\u{0301}", &style(13));
    assert_eq!(g.len(), 2, "circonflexe + aigu ligaturés");
    assert_ne!(g[1].kind, GlyphKind::Glyph(circ));
    assert_eq!(clusters(&g), [0, 0]);
}

#[test]
fn tabular_digits_have_equal_advances() {
    let (a, _) = charter();
    let fonts = [a];
    let mut st = style(14);
    let prop = shape(&fonts, "0123456789", &st);
    assert!(prop.iter().any(|g| g.advance != prop[0].advance));
    st.tabular = true;
    let tab = shape(&fonts, "0123456789", &st);
    assert!(tab.iter().all(|g| g.advance == tab[0].advance));
}

#[test]
fn kerning_is_applied_between_letters() {
    let (a, _) = charter();
    let fonts = [a];
    let av = shape(&fonts, "AV", &style(100));
    let alone = shape(&fonts, "A", &style(100));
    assert!(av[0].advance < alone[0].advance);
}

#[test]
fn random_text_never_panics_and_keeps_clusters_ordered() {
    let (a, m) = charter();
    let fonts = [a, m];
    let mut rng = Rng::from_env(0x5EED_0008);
    let pool: Vec<char> = "aeiouAVfiΩЖ\u{0301}\u{0300}\u{0302}\u{200D}\u{202F}\u{2011} \u{4E00}\u{FFFD}\u{05D0}\u{0627}\t\u{7}"
        .chars()
        .collect();
    for _ in 0..if cfg!(miri) { 8 } else { 400 } {
        let n = rng.below(40) as usize;
        let s: String = (0..n)
            .map(|_| pool[rng.below(pool.len() as u64) as usize])
            .collect();
        let g = shape(&fonts, &s, &style(14));
        assert!(g.windows(2).all(|w| w[0].cluster <= w[1].cluster));
        assert!(g.iter().all(|g| (g.cluster as usize) < s.len().max(1)));
        let mut bytes = s.into_bytes();
        if !bytes.is_empty() {
            let i = rng.below(bytes.len() as u64) as usize;
            bytes[i] = rng.below(256) as u8;
        }
        let _ = shape_bytes(&fonts, &bytes, &style(14));
    }
}

/// Le cache de crénage d'un appel (1 024 cases à correspondance directe)
/// rend exactement [`Font::kerning`] : 3 844 paires distinctes, bien plus
/// que de cases, donc des collisions, aux graisses 400 et 600.
#[test]
fn kerning_cache_is_exact() {
    let letters: Vec<char> = ('a'..='z').chain('A'..='Z').chain('0'..='9').collect();
    let mut text = String::new();
    for &a in &letters {
        for &b in &letters {
            text.push(a);
            text.push(b);
        }
    }
    let text: String = if cfg!(miri) {
        text.chars().take(160).collect()
    } else {
        text
    };
    let size = Fixed::from_int(16);
    for weight in [400, 600] {
        let font = Font::parse(ATKINSON).unwrap().with_weight(weight);
        let out = shape(core::slice::from_ref(&font), &text, &Style::new(16));
        let ids: Vec<u16> = out
            .iter()
            .map(|g| match g.kind {
                GlyphKind::Glyph(id) => id.0,
                k => panic!("glyphe inattendu : {k:?}"),
            })
            .collect();
        assert_eq!(ids.len(), text.chars().count());
        let upem = i64::from(font.units_per_em());
        let mut kerned = 0;
        for (i, g) in out.iter().enumerate() {
            let id = jaspe_text::GlyphId(ids[i]);
            let kern = ids
                .get(i + 1)
                .map_or(0, |&r| font.kerning(id, jaspe_text::GlyphId(r)));
            kerned += usize::from(kern != 0);
            let units = i64::from(font.advance(id)) + i64::from(kern);
            let raw = (units * i64::from(size.raw()) + upem / 2).div_euclid(upem);
            assert_eq!(
                g.advance.raw(),
                i32::try_from(raw).unwrap(),
                "graisse {weight}, glyphe {i}"
            );
        }
        assert!(
            kerned > if cfg!(miri) { 5 } else { 100 },
            "trop peu de paires crénées : {kerned}"
        );
    }
}
