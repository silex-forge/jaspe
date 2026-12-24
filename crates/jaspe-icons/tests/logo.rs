//! Rendu des logos (dessins aux couleurs littérales) : ni facteur de trait
//! des icônes, ni épaisseur arrondie au pixel, ni calage sur la grille,
//! tailles libres jusqu'à 256 px (lanceur, connexion, « À propos »).
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use jaspe_geom::Work;
use jaspe_icons::{
    IconError, IconSize, MAX_LOGO_SIDE, MAX_RENDER_WORK, logo_planes, logo_planes_within, planes,
    render_logo,
};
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

/// Les quatorze logos se rendent à toutes les tailles utiles, bornés.
#[test]
#[cfg_attr(
    miri,
    ignore = "quatorze logos rastérisés jusqu'à 256 px : trop long sous Miri"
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

/// Luminance relative WCAG d'une couleur sRGB.
fn luminance(c: jaspe_theme::Rgb) -> f64 {
    let lin = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.040_45 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

fn contrast(a: jaspe_theme::Rgb, b: jaspe_theme::Rgb) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Une pierre posée sur l'interface (bouton-logo du panneau, lanceur)
/// repose sur un puits `champ` (charte 5.7) : son contour (couche peinte en
/// dernier) ou l'une de ses grandes masses (≥ 15 % de l'encre à 64 px) s'en détache
/// à 3:1 au moins, dans chaque schéma et chaque thème. Sur `systeme`
/// directement, Basalte et Obsidienne tombent sous 3:1 en sombre.
#[test]
#[cfg_attr(miri, ignore = "quatorze logos rastérisés : trop long sous Miri")]
fn every_stone_reads_on_its_well() {
    use jaspe_theme::{Rgb, Scheme, Theme, app_palette};
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../design/logo");
    let mut worst = (f64::MAX, String::new());
    let mut on_system = f64::MAX;
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_none_or(|x| x != "svg") {
            continue;
        }
        let icon = parse_literal(&std::fs::read(&path).unwrap()).unwrap();
        let rgb = |k: u8| Rgb::from_hex(icon.colors[usize::from(k)]);
        let contour = rgb(icon.layers.last().unwrap().color.unwrap());
        // Les grandes masses : chaque couleur qui couvre au moins 15 % de
        // l'encre du dessin à 64 px (la masse, l'ombre, le dessus éclairé).
        let p = logo_planes(&icon, 64, false).unwrap();
        let n = 64 * 64;
        let ink: Vec<u32> = (0..p.count)
            .map(|k| {
                p.data[k * n..(k + 1) * n]
                    .iter()
                    .map(|&w| u32::from(w))
                    .sum()
            })
            .collect();
        let total: u32 = ink.iter().sum();
        let masses: Vec<Rgb> = (0..p.count)
            .filter(|&k| ink[k] * 100 >= total * 15)
            .map(|k| Rgb::from_hex(icon.colors[k]))
            .collect();
        let reads = |bg: Rgb| {
            masses
                .iter()
                .map(|&m| contrast(m, bg))
                .fold(contrast(contour, bg), f64::max)
        };
        for scheme in Scheme::ALL {
            for theme in [Theme::Dark, Theme::Light] {
                let pal = app_palette(scheme, theme);
                let c = reads(pal.champ);
                let name = path.file_stem().unwrap().to_string_lossy().into_owned();
                assert!(c >= 3.0, "{name} {scheme:?} {theme:?} : {c:.2}:1 sur champ");
                if c < worst.0 {
                    worst = (c, format!("{name} {theme:?}"));
                }
                let s = reads(pal.systeme);
                on_system = on_system.min(s);
            }
        }
    }
    println!(
        "pierres sur champ : pire {:.2}:1 ({}) ; sur systeme : {on_system:.2}:1",
        worst.0, worst.1
    );
    assert!(
        on_system < 3.0,
        "le puits n'est plus nécessaire : revoir la charte 5.7"
    );
}

/// Zigzag de `points` sommets sur toute la vue (relecture 3, I1).
fn zigzag(points: usize, attrs: &str) -> Vec<u8> {
    let mut d = String::from("M1 1");
    for i in 1..points {
        let x = 1 + (i % 30);
        let y = if i % 2 == 0 { 1 } else { 30 };
        d += &format!("L{x} {y}");
    }
    svg(&format!(
        r##"<path d="{d}" fill="none" stroke="#123456" {attrs}/>"##
    ))
}

/// I1 : le rendu d'un logo compte son travail (arêtes, rangées et colonnes
/// traversées, pixels) et s'arrête au budget, sans horloge. Les logos du
/// dépôt en dépensent moins du tiers à 256 px, en couleurs comme en
/// trait.
#[test]
#[cfg_attr(
    miri,
    ignore = "quatorze logos à 256 px, deux fois : trop long sous Miri ; sous Miri, a_hostile_logo_is_refused_by_its_work"
)]
fn every_stone_logo_costs_a_fraction_of_the_budget() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/logo");
    let mut worst = (0u64, String::new());
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "svg") {
            continue;
        }
        seen += 1;
        let icon = parse_literal(&std::fs::read(&path).unwrap()).unwrap();
        for line in [false, true] {
            let mut work = Work::new(MAX_RENDER_WORK);
            logo_planes_within(&icon, MAX_LOGO_SIDE, line, &mut work).unwrap();
            if work.spent() > worst.0 {
                worst = (work.spent(), format!("{}", path.display()));
            }
        }
    }
    assert_eq!(seen, 14, "les quatorze pierres");
    println!(
        "I1 : logo le plus coûteux à 256 px : {} pas ({})",
        worst.0, worst.1
    );
    assert!(worst.0 > 0, "le travail est compté");
    assert!(
        worst.0 * 3 <= MAX_RENDER_WORK,
        "{} pas : plus du tiers du budget {MAX_RENDER_WORK}",
        worst.0
    );
}

/// I1 : un dessin hostile de la taille admise (8 000 points, trait épais,
/// jointures rondes : 0,86 s à 256 px avant) est refusé par son travail ;
/// le même tracé court est rendu, et son coût croît avec lui.
#[test]
fn a_hostile_logo_is_refused_by_its_work() {
    const ROUND: &str = r#"stroke-width="30" stroke-linejoin="round" stroke-linecap="round""#;
    // Sous Miri, à 32 px (le compte ne dépend pas de l'horloge).
    let side = if cfg!(miri) { 32 } else { MAX_LOGO_SIDE };
    let cost = |points: usize| {
        let icon = parse_literal(&zigzag(points, ROUND)).unwrap();
        let mut work = Work::new(u64::MAX);
        logo_planes_within(&icon, side, false, &mut work).unwrap();
        work.spent()
    };
    let (small, double) = (cost(20), cost(40));
    println!("I1 : zigzag de 20 points : {small} pas ; de 40 : {double} pas");
    assert!(double > small, "le coût croît avec le tracé");
    // Refusé avant tout remplissage quand le budget ne suffit pas.
    let mut work = Work::new(small);
    let longer = parse_literal(&zigzag(40, ROUND)).unwrap();
    assert_eq!(
        logo_planes_within(&longer, side, false, &mut work).err(),
        Some(IconError::TooComplex)
    );
    // Sous Miri, le compte et le refus suffisent : le tracé hostile entier
    // y coûterait des minutes.
    if cfg!(miri) {
        return;
    }
    // Le tracé hostile est refusé par le budget par défaut, et de loin.
    let hostile = parse_literal(&zigzag(8000, ROUND)).unwrap();
    assert_eq!(
        logo_planes(&hostile, side, false).err(),
        Some(IconError::TooComplex)
    );
    let mut free = Work::new(u64::MAX);
    logo_planes_within(&hostile, side, false, &mut free).unwrap();
    println!(
        "I1 : zigzag de 8 000 points sans budget : {} pas",
        free.spent()
    );
    assert!(
        free.spent() / 2 > MAX_RENDER_WORK,
        "refus net, pas à la marge"
    );
}
