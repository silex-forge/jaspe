//! Rendu des logos (dessins aux couleurs littérales) : ni facteur de trait
//! des icônes, ni épaisseur arrondie au pixel, ni calage sur la grille,
//! tailles libres jusqu'à 256 px (lanceur, connexion, « À propos »).
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use jaspe_icons::{IconError, IconSize, MAX_LOGO_SIDE, logo_planes, planes, render_logo};
use jaspe_raster::Color;
use jaspe_svg_subset::{parse, parse_literal};

fn svg(body: &str) -> Vec<u8> {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">{body}</svg>"#)
        .into_bytes()
}

/// Somme des poids du plan 0 dans la colonne `x` (255 = un pixel plein).
fn column(p: &jaspe_icons::Planes, x: usize) -> u32 {
    let s = p.size as usize;
    (0..s).map(|y| u32::from(p.data[y * s + x])).sum()
}

fn stroke(width: &str) -> jaspe_svg_subset::Icon {
    parse_literal(&svg(&format!(
        r##"<path d="M2,16L30,16" fill="none" stroke="#000" stroke-width="{width}"/>"##
    )))
    .unwrap()
}

/// Ajustement 1 : le contour de 2 unités fait 4 px à 64 px : pas de facteur 3/4.
#[test]
fn logo_strokes_are_not_thinned_like_icons() {
    let icon = stroke("2");
    let logo = logo_planes(&icon, 64, false).unwrap();
    assert_eq!(column(&logo, 32), 4 * 255);
    // Le rendu d'icône, lui, garde le facteur de la charte (3 px).
    let as_icon = planes(&icon, IconSize::S64, 1, false).unwrap();
    assert_eq!(column(&as_icon, 32), 3 * 255);
}

/// Ajustement 2 : à 16 px, un trait de 1,2 unité garde ses 0,6 px (anticrénelé), un
/// trait de 0,8 unité (0,4 px, sous le demi-pixel) est sauté, le contour de
/// 2 unités fait 1 px.
#[test]
fn thin_logo_strokes_keep_their_fraction_or_are_skipped() {
    let c = column(&logo_planes(&stroke("1.2"), 16, false).unwrap(), 8);
    assert!((145..=161).contains(&c), "0,6 px : {c}");
    assert_eq!(
        column(&logo_planes(&stroke("0.8"), 16, false).unwrap(), 8),
        0
    );
    let c = column(&logo_planes(&stroke("1"), 16, false).unwrap(), 8);
    assert!((120..=136).contains(&c), "0,5 px gardé : {c}");
    let c = column(&logo_planes(&stroke("2"), 16, false).unwrap(), 8);
    assert!((255..=256).contains(&c), "1 px : {c}");
}

/// Ajustement 3 : pas de calage sur la grille : un bord vertical à 3,25 px couvre les
/// trois quarts de sa colonne, comme dans le fichier.
#[test]
fn logo_edges_stay_where_the_file_puts_them() {
    let icon = parse_literal(&svg(r##"<path d="M3.25,4H20V28H3.25Z" fill="#000"/>"##)).unwrap();
    let p = logo_planes(&icon, 32, false).unwrap();
    let w = p.data[16 * 32 + 3];
    assert!((187..=195).contains(&w), "trois quarts : {w}");
    // Le même tracé en icône est calé : colonne vide ou pleine.
    let tpl = parse(&svg(r#"<path d="M3.25,4H20V28H3.25Z" fill="black"/>"#)).unwrap();
    let w = planes(&tpl, IconSize::S32, 1, false).unwrap().data[16 * 32 + 3];
    assert!(w == 0 || w == 255, "calé : {w}");
}

/// Ajustement 4 : tailles libres, bornées : 128 et 256 px se rendent, 0 et au-delà de
/// 256 sont refusées ; un dessin à gabarits n'est pas un logo.
#[test]
fn logos_render_beyond_64_px_within_a_bound() {
    let icon = stroke("2");
    // Sous Miri, les seules bornes (le rendu reste le même code).
    let sides: &[u32] = if cfg!(miri) {
        &[8, MAX_LOGO_SIDE]
    } else {
        &[8, 24, 100, 128, MAX_LOGO_SIDE]
    };
    for &side in sides {
        let p = logo_planes(&icon, side, false).unwrap();
        assert_eq!((p.size, p.data.len()), (side, (side * side) as usize));
        let img = render_logo(&icon, side, None).unwrap();
        assert_eq!(img.size(), side);
    }
    assert_eq!(
        column(&logo_planes(&icon, 256, false).unwrap(), 128),
        16 * 255
    );
    for side in [0, MAX_LOGO_SIDE + 1, u32::MAX] {
        assert_eq!(logo_planes(&icon, side, false), Err(IconError::BadScale));
        assert_eq!(render_logo(&icon, side, None), Err(IconError::BadScale));
    }
    let tpl = parse(&svg(r#"<path d="M3,4H20V28H3Z" fill="black"/>"#)).unwrap();
    assert_eq!(logo_planes(&tpl, 24, false), Err(IconError::BadIcon));
}

/// Couleurs du fichier, ou forme « trait » d'une seule couleur.
#[test]
fn logo_colors_are_its_own_or_the_line_color() {
    let icon = stroke("2");
    let img = render_logo(&icon, 64, None).unwrap();
    assert_eq!(img.data()[32 * 64 + 10], 0xff00_0000);
    let red = Color::from_argb(0xffff_0000);
    let img = render_logo(&icon, 64, Some(red)).unwrap();
    assert_eq!(img.data()[32 * 64 + 10], 0xffff_0000);
    // Deux couleurs : en forme « trait », toutes prennent la couleur du trait.
    let two = parse_literal(&svg(
        r##"<path d="M2,8L30,8" stroke="#000" stroke-width="2"/><path d="M2,24L30,24" stroke="#fff" stroke-width="2"/>"##,
    ))
    .unwrap();
    let img = render_logo(&two, 32, Some(red)).unwrap();
    assert_eq!(
        (img.data()[8 * 32 + 16], img.data()[24 * 32 + 16]),
        (0xffff_0000, 0xffff_0000)
    );
    let img = render_logo(&two, 32, None).unwrap();
    assert_eq!(
        (img.data()[8 * 32 + 16], img.data()[24 * 32 + 16]),
        (0xff00_0000, 0xffff_ffff)
    );
}

/// Les onze logos se rendent à toutes les tailles utiles, bornés.
#[test]
#[cfg_attr(
    miri,
    ignore = "onze logos rastérisés jusqu'à 256 px : trop long sous Miri"
)]
fn every_stone_logo_renders_up_to_256() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../design/logo");
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_none_or(|x| x != "svg") {
            continue;
        }
        let icon = parse_literal(&std::fs::read(&path).unwrap()).unwrap();
        for side in [16, 24, 48, 128, 256] {
            let p = logo_planes(&icon, side, false).unwrap();
            assert!(p.used(0) || p.count > 1, "{}", path.display());
            assert_eq!(p.data.len(), (side * side) as usize * p.count);
        }
    }
}
