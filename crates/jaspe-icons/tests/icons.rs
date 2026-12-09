//! Icônes : jeu d'origine lu et encodé, atlas vérifié (et hostile),
//! alignement sur la grille, poids, teinte, cache, images de référence.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use jaspe_geom::Point;
use jaspe_icons::{
    Atlas, IconCache, IconError, IconImage, IconSize, Paint, encode, name_hash, render,
};
use jaspe_raster::{Color, Surface};
use jaspe_svg_subset::{Icon, parse};
use jaspe_testkit::{Pnm, PnmKind, Rng, assert_reference};
use jaspe_theme::{Scheme, Theme, app_palette};

const ITER: usize = if cfg!(miri) { 8 } else { 600 };

/// Les icônes de test dessinées à la main (`icons/`).
const SET: [(&str, &str); 9] = [
    ("folder", include_str!("../../../icons/folder.svg")),
    ("file", include_str!("../../../icons/file.svg")),
    ("terminal", include_str!("../../../icons/terminal.svg")),
    ("settings", include_str!("../../../icons/settings.svg")),
    ("network", include_str!("../../../icons/network.svg")),
    ("close", include_str!("../../../icons/close.svg")),
    ("minimize", include_str!("../../../icons/minimize.svg")),
    ("maximize", include_str!("../../../icons/maximize.svg")),
    ("search", include_str!("../../../icons/search.svg")),
];

fn icons() -> Vec<(&'static str, Icon)> {
    SET.iter()
        .map(|(n, s)| {
            (
                *n,
                parse(s.as_bytes()).unwrap_or_else(|e| panic!("{n} : {e:?}")),
            )
        })
        .collect()
}

fn atlas_bytes() -> Vec<u8> {
    let icons = icons();
    let refs: Vec<(&str, &Icon)> = icons.iter().map(|(n, i)| (*n, i)).collect();
    encode(&refs).unwrap()
}

fn svg(body: &str) -> Icon {
    parse(format!(r#"<svg viewBox="0 0 48 48" fill="none">{body}</svg>"#).as_bytes()).unwrap()
}

const RED: Color = Color::rgb(200, 30, 30);
const PAINT4: Paint = Paint::Color([
    Color::rgb(10, 20, 30),
    Color::rgb(230, 150, 40),
    Color::rgb(6, 65, 128),
    Color::rgb(209, 231, 255),
]);

fn alpha(img: &IconImage, x: u32, y: u32) -> u32 {
    img.data()[(y * img.size() + x) as usize] >> 24
}

// ------------------------------------------------------------ jeu d'origine

#[test]
fn the_original_set_uses_the_four_slots_where_it_should() {
    for (name, icon) in icons() {
        let slots: std::collections::BTreeSet<_> = icon.layers.iter().map(|l| l.slot).collect();
        let objects = [
            "folder", "file", "terminal", "settings", "network", "search",
        ];
        if objects.contains(&name) {
            // Règle des trois couleurs (charte 5.2) : B, C, D et le contour A.
            let expected = if name == "search" { 3 } else { 4 };
            assert_eq!(slots.len(), expected, "{name} : {slots:?}");
        }
        assert!(!icon.layers.is_empty(), "{name}");
    }
}

#[test]
fn atlas_round_trips_every_icon() {
    let bytes = atlas_bytes();
    let atlas = Atlas::parse(&bytes).unwrap();
    assert_eq!(atlas.len(), SET.len());
    for (name, icon) in icons() {
        let id = atlas.id(name).unwrap();
        assert_eq!(atlas.icon(id).unwrap(), icon, "{name}");
    }
    assert!(atlas.id("absent").is_none());
    // Compact : l'atlas entier tient dans quelques kilooctets.
    assert!(bytes.len() < 16 * 1024, "{} octets", bytes.len());
}

#[test]
fn encode_refuses_duplicates() {
    let i = svg(r#"<path d="M0 0H4" stroke="black"/>"#);
    assert_eq!(encode(&[("a", &i), ("a", &i)]), Err(IconError::Duplicate));
    assert_eq!(name_hash("a"), 0xaf63_dc4c_8601_ec8c);
}

// ------------------------------------------------------------ atlas hostile

#[test]
fn truncated_or_mutated_atlases_never_panic() {
    let bytes = atlas_bytes();
    let step = if cfg!(miri) { 97 } else { 1 };
    for n in (0..bytes.len()).step_by(step) {
        assert!(Atlas::parse(&bytes[..n]).is_err(), "tronqué à {n} accepté");
    }
    let mut rng = Rng::from_env(0xa7_1a5);
    let paint = Paint::Line(RED);
    for _ in 0..ITER {
        let mut b = bytes.clone();
        for _ in 0..rng.range_i32(1, 6) {
            let i = rng.below(b.len() as u64) as usize;
            b[i] = match rng.below(3) {
                0 => rng.next_u32() as u8,
                1 => b[i] ^ (1 << rng.below(8)),
                _ => [0, 0xff, 0x7f, 0x80][rng.below(4) as usize],
            };
        }
        if let Ok(atlas) = Atlas::parse(&b) {
            // Ce qui passe la vérification se rend sans panique.
            for (name, _) in SET {
                if let Some(id) = atlas.id(name) {
                    let icon = atlas.icon(id).unwrap();
                    render(&icon, IconSize::S16, 1, &paint).unwrap();
                }
            }
        }
    }
}

#[test]
fn bad_headers_are_named() {
    let bytes = atlas_bytes();
    let mut b = bytes.clone();
    b[0] = b'X';
    assert_eq!(Atlas::parse(&b).unwrap_err(), IconError::BadHeader);
    let mut b = bytes.clone();
    b[4] = 2;
    assert_eq!(Atlas::parse(&b).unwrap_err(), IconError::BadHeader);
    let mut b = bytes.clone();
    b.push(0);
    assert_eq!(Atlas::parse(&b).unwrap_err(), IconError::BadIndex);
    // Deux entrées échangées : index non trié.
    let mut b = bytes;
    let (e0, e1) = (8..24, 24..40);
    let first: Vec<u8> = b[e0.clone()].to_vec();
    let second: Vec<u8> = b[e1.clone()].to_vec();
    b[e0].copy_from_slice(&second);
    b[e1].copy_from_slice(&first);
    assert_eq!(Atlas::parse(&b).unwrap_err(), IconError::BadIndex);
}

/// Atlas d'une seule icône, à retoucher octet par octet.
fn single() -> Vec<u8> {
    let i = svg(r#"<path d="M4 4H44" stroke="black"/>"#);
    encode(&[("seule", &i)]).unwrap()
}

#[test]
fn crafted_indexes_are_refused() {
    let one = single();
    let payload = one[24..].to_vec();
    let entry = |h: u64, off: u32, len: u32| {
        let mut e = h.to_le_bytes().to_vec();
        e.extend_from_slice(&off.to_le_bytes());
        e.extend_from_slice(&len.to_le_bytes());
        e
    };
    let header = |n: u8| vec![b'J', b'P', b'I', b'C', 1, 0, n, 0];
    let len = payload.len() as u32;
    // Deux entrées de même empreinte, icônes contiguës.
    let mut dup = header(2);
    dup.extend(entry(7, 40, len));
    dup.extend(entry(7, 40 + len, len));
    dup.extend(&payload);
    dup.extend(&payload);
    assert_eq!(Atlas::parse(&dup).unwrap_err(), IconError::BadIndex);
    // Deux entrées sur la même icône (recouvrement).
    let mut overlap = header(2);
    overlap.extend(entry(7, 40, len));
    overlap.extend(entry(8, 40, len));
    overlap.extend(&payload);
    assert_eq!(Atlas::parse(&overlap).unwrap_err(), IconError::BadIndex);
    // Icône suivie d'un octet de trop compté dans sa longueur.
    let mut long = header(1);
    long.extend(entry(7, 24, len + 1));
    long.extend(&payload);
    long.push(0);
    assert_eq!(Atlas::parse(&long).unwrap_err(), IconError::BadIcon);
    // La version saine passe.
    let mut ok = header(1);
    ok.extend(entry(7, 24, len));
    ok.extend(&payload);
    assert!(Atlas::parse(&ok).is_ok());
}

#[test]
fn encoded_icons_are_verified() {
    use jaspe_geom::Fixed;
    use jaspe_svg_subset::LayerKind;
    let mut empty = svg(r#"<path d="M4 4H44" stroke="black"/>"#);
    empty.layers[0].contours[0].vertices.clear();
    assert_eq!(encode(&[("x", &empty)]), Err(IconError::BadIcon));
    for (width, miter) in [(-1, 1024), (1024, 0), (1024, 300_000)] {
        let mut bad = svg(r#"<path d="M4 4H44" stroke="black"/>"#);
        let LayerKind::Stroke(ref mut st) = bad.layers[0].kind else {
            unreachable!()
        };
        st.width = Fixed::from_raw(width);
        st.miter_limit = Fixed::from_raw(miter);
        assert_eq!(
            encode(&[("x", &bad)]),
            Err(IconError::BadIcon),
            "{width} {miter}"
        );
    }
}

#[test]
fn narrow_view_boxes_are_centered() {
    let icon =
        parse(br##"<svg viewBox="0 0 24 48"><rect width="24" height="48" fill="#2F88FF"/></svg>"##)
            .unwrap();
    let img = render(&icon, IconSize::S48, 1, &PAINT4).unwrap();
    for x in 0..48 {
        let expected = if (12..36).contains(&x) { 255 } else { 0 };
        assert_eq!(alpha(&img, x, 20), expected, "x = {x}");
    }
}

// ----------------------------------------------------- grille et épaisseur

#[test]
fn square_strokes_land_on_whole_pixels_at_every_size() {
    let icon = svg(r#"<path d="M4 4H44V44H4Z" stroke="black" stroke-width="4"/>"#);
    for size in IconSize::ALL {
        // Sous Miri, l'échelle 2 n'est vérifiée qu'à 16 px (le plus coûteux
        // est le nombre de pixels).
        let scales: &[u32] = if cfg!(miri) && size != IconSize::S16 {
            &[1]
        } else {
            &[1, 2]
        };
        for &scale in scales {
            let img = render(&icon, size, scale, &Paint::Line(RED)).unwrap();
            let px = size.px() * scale;
            assert_eq!(img.size(), px);
            for y in 0..px {
                for x in 0..px {
                    let a = alpha(&img, x, y);
                    assert!(a == 0 || a == 255, "{px} px : ({x}, {y}) = {a}");
                }
            }
            // Épaisseur attendue de la charte : 1, 2, 2, 4, 4 px (× échelle).
            let expected = match size {
                IconSize::S16 => 1,
                IconSize::S24 | IconSize::S32 => 2,
                IconSize::S48 | IconSize::S64 => 4,
            } * scale;
            let mid = px / 2;
            let row: u32 = (0..px / 2)
                .map(|x| u32::from(alpha(&img, x, mid) == 255))
                .sum();
            assert_eq!(row, expected, "{px} px");
        }
    }
}

#[test]
fn fills_snap_to_pixel_edges_but_curves_do_not() {
    // Rectangle à 4,5 unités : à 16 px (1/3 px par unité), ses bords
    // tombent sur des pixels entiers.
    let rect = svg(r##"<rect x="4.5" y="7" width="31" height="20" fill="#2F88FF"/>"##);
    let img = render(&rect, IconSize::S24, 1, &PAINT4).unwrap();
    assert!(img.data().iter().all(|p| matches!(p >> 24, 0 | 255)));
    let disk = svg(r##"<circle cx="24" cy="24" r="17" fill="#2F88FF"/>"##);
    let img = render(&disk, IconSize::S24, 1, &PAINT4).unwrap();
    assert!(
        img.data().iter().any(|p| !matches!(p >> 24, 0 | 255)),
        "bord anticrénelé"
    );
}

#[test]
fn color_form_is_refused_below_24_px_and_scales_are_checked() {
    let icon = svg(r#"<path d="M4 4H44" stroke="black"/>"#);
    assert_eq!(
        render(&icon, IconSize::S16, 1, &PAINT4),
        Err(IconError::ColorTooSmall)
    );
    assert!(render(&icon, IconSize::S16, 2, &Paint::Line(RED)).is_ok());
    for scale in [0, 3] {
        assert_eq!(
            render(&icon, IconSize::S24, scale, &PAINT4),
            Err(IconError::BadScale)
        );
    }
}

// ------------------------------------------------------------ poids, teinte

#[test]
fn later_layers_cover_earlier_ones() {
    let icon = svg(
        r##"<rect x="0" y="0" width="48" height="48" fill="#2F88FF"/><rect x="12" y="12" width="24" height="24" fill="#43CCF8"/>"##,
    );
    let img = render(&icon, IconSize::S48, 1, &PAINT4).unwrap();
    let Paint::Color(c) = PAINT4 else {
        unreachable!()
    };
    assert_eq!(img.data()[0], c[1].argb(), "corps B");
    assert_eq!(img.data()[24 * 48 + 24], c[3].argb(), "cœur D par-dessus");
}

#[test]
fn line_form_drops_body_and_heart() {
    let icon = svg(
        r##"<rect x="0" y="0" width="48" height="48" fill="#2F88FF"/><path d="M4 24H44" stroke="white" stroke-width="4"/>"##,
    );
    let img = render(&icon, IconSize::S24, 1, &Paint::Line(RED)).unwrap();
    assert_eq!(img.data()[0], 0, "B vide en forme trait");
    assert_eq!(
        img.data()[12 * 24 + 12],
        RED.argb(),
        "C dans la couleur du trait"
    );
}

#[test]
fn weights_never_exceed_full_coverage() {
    // Toutes les icônes, toutes les tailles : canaux ≤ alpha (prémultiplié
    // valide), donc la pose ne sature jamais.
    let white = Paint::Color([Color::rgb(255, 255, 255); 4]);
    for (name, icon) in icons() {
        // Sous Miri, une seule taille : la pose est la même à toutes.
        let sizes = IconSize::ALL
            .into_iter()
            .filter(|s| s.allows_color() && (!cfg!(miri) || *s == IconSize::S24));
        for size in sizes {
            let img = render(&icon, size, 1, &white).unwrap();
            for &p in img.data() {
                let a = p >> 24;
                for sh in [0, 8, 16] {
                    assert!((p >> sh) & 0xff <= a, "{name} {size:?} : {p:#x}");
                }
            }
        }
    }
}

#[test]
fn theme_palette_gives_the_four_icon_tokens() {
    let p = app_palette(Scheme::Etincelle, Theme::Dark);
    let Paint::Color(c) = Paint::from_palette(&p) else {
        panic!("forme multicolore attendue")
    };
    assert_eq!(c[0].argb(), p.icone_encre.argb());
    assert_eq!(c[1].argb(), p.icone_1.argb());
    assert_eq!(c[2].argb(), p.icone_2.argb());
    assert_eq!(c[3].argb(), p.icone_3.argb());
}

// -------------------------------------------------------------------- cache

#[test]
fn cache_serves_hits_and_evicts_the_least_recent() {
    let bytes = atlas_bytes();
    let atlas = Atlas::parse(&bytes).unwrap();
    let id = |n| atlas.id(n).unwrap();
    // Une image de 24 px = 2 304 octets ; budget pour deux.
    let mut cache = IconCache::new(2 * 2304);
    let a = cache
        .image(&atlas, id("folder"), IconSize::S24, 1, &PAINT4)
        .unwrap()
        .clone();
    let again = cache
        .image(&atlas, id("folder"), IconSize::S24, 1, &PAINT4)
        .unwrap();
    assert_eq!(&a, again);
    assert_eq!(cache.len(), 1);
    cache
        .image(&atlas, id("file"), IconSize::S24, 1, &PAINT4)
        .unwrap();
    // Le dossier resservi devient le plus récent.
    cache
        .image(&atlas, id("folder"), IconSize::S24, 1, &PAINT4)
        .unwrap();
    cache
        .image(&atlas, id("terminal"), IconSize::S24, 1, &PAINT4)
        .unwrap();
    assert_eq!(cache.len(), 2);
    assert!(cache.used_bytes() <= 2 * 2304);
    assert!(
        cache.contains(id("folder"), IconSize::S24, 1, &PAINT4),
        "resservi : gardé"
    );
    assert!(
        !cache.contains(id("file"), IconSize::S24, 1, &PAINT4),
        "le moins récent : évincé"
    );
    // Le fichier a été évincé : le redemander le rend à nouveau et évince
    // le dossier, devenu le plus ancien.
    cache
        .image(&atlas, id("file"), IconSize::S24, 1, &PAINT4)
        .unwrap();
    assert_eq!(cache.len(), 2);
    // Couleurs différentes : une autre image.
    let other = cache
        .image(&atlas, id("file"), IconSize::S24, 1, &Paint::Line(RED))
        .unwrap();
    assert_ne!(other.data(), a.data());
    let red = other.clone();
    let blue = cache
        .image(
            &atlas,
            id("file"),
            IconSize::S24,
            1,
            &Paint::Line(Color::rgb(0, 0, 255)),
        )
        .unwrap();
    assert_ne!(
        blue.data(),
        red.data(),
        "chaque couleur de trait a son image"
    );
    let mut rng = Rng::from_env(0xca_c4e);
    for _ in 0..ITER / 10 {
        let (n, _) = SET[rng.below(SET.len() as u64) as usize];
        let size = IconSize::ALL[1 + rng.below(4) as usize];
        cache
            .image(&atlas, id(n), size, 1 + rng.below(2) as u32, &PAINT4)
            .unwrap();
        assert!(cache.used_bytes() <= 2 * 2304 || cache.len() == 1);
    }
}

// ------------------------------------------------------ images de référence

fn sheet(size: IconSize, paint: &Paint, background: Color) -> Pnm {
    let px = size.px();
    let (w, h) = (px * 9 + 4 * 10, px + 8);
    let mut s = Surface::new(w, h, background).unwrap();
    for (i, (_, icon)) in icons().iter().enumerate() {
        let img = render(icon, size, 1, paint).unwrap();
        let mut cv = s.canvas();
        img.draw(&mut cv, Point::new(4 + i as i32 * (px as i32 + 4), 4));
    }
    let mut out = Pnm::new(PnmKind::Rgb, w as usize, h as usize);
    for (i, p) in s.data().iter().enumerate() {
        out.data[i * 3..i * 3 + 3].copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    out
}

#[test]
fn icon_sheets_match_reference() {
    let dark = app_palette(Scheme::Etincelle, Theme::Dark);
    let light = app_palette(Scheme::Malachite, Theme::Light);
    let bg = |p: &jaspe_theme::AppPalette| Color::from_argb(p.surface.argb());
    // Sous Miri (cinq minutes pour les trois planches), seule la planche de
    // 16 px passe ; les formes multicolores y sont couvertes par les tests
    // de couches et de poids.
    if !cfg!(miri) {
        assert_reference(
            "icons_48_etincelle_sombre",
            &sheet(IconSize::S48, &Paint::from_palette(&dark), bg(&dark)),
        );
        assert_reference(
            "icons_24_malachite_clair",
            &sheet(IconSize::S24, &Paint::from_palette(&light), bg(&light)),
        );
    }
    let text = Color::from_argb(dark.texte.argb());
    assert_reference(
        "icons_16_trait",
        &sheet(IconSize::S16, &Paint::Line(text), bg(&dark)),
    );
}
