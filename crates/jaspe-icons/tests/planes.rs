//! Couleurs littérales (dessins à couleurs fixes, les logos) et poids par
//! plan : le rendu pré-calculé à la construction puis teint sans allocation est identique
//! au pixel au rendu direct.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss
)]

use jaspe_geom::Point;
use jaspe_icons::{
    Atlas, IconError, IconId, IconSize, Paint, Planes, draw_planes, encode, planes, render,
};
use jaspe_raster::{Color, Surface};
use jaspe_svg_subset::{Icon, parse, parse_literal};

/// Dessin d'essai à couleurs littérales (simple donnée de test).
const LOGO: &[u8] = include_bytes!("../../../tests/data/couleurs-litterales.svg");

fn logo() -> Icon {
    parse_literal(LOGO).unwrap()
}

fn template() -> Icon {
    parse(br##"<svg viewBox="0 0 48 48" fill="none"><rect x="5" y="8" width="38" height="24" fill="#2F88FF" stroke="black" stroke-width="4"/><path d="M22 27H26" stroke="white" stroke-width="4"/></svg>"##).unwrap()
}

const PAINT4: Paint = Paint::Color([
    Color::rgb(10, 20, 30),
    Color::rgb(230, 150, 40),
    Color::rgb(6, 65, 128),
    Color::rgb(209, 231, 255),
]);

fn opaque(rgb: u32) -> Color {
    Color::from_argb(0xff00_0000 | rgb)
}

fn surface(bg: Color) -> Surface {
    Surface::new(40, 40, bg).unwrap()
}

#[test]
fn a_literal_drawing_keeps_its_own_colors_whatever_the_palette() {
    let icon = logo();
    let a = render(&icon, IconSize::S48, 1, &PAINT4).unwrap();
    let b = render(
        &icon,
        IconSize::S48,
        1,
        &Paint::Color([Color::rgb(1, 2, 3); 4]),
    )
    .unwrap();
    assert_eq!(a, b, "la palette n'entre pas dans le logo");
    // Centre du pan clair (8,8 17,3 26,6 16,14) : environ (16.75, 7.75) sur 32.
    let px = |x: f64, y: f64| a.data()[(y * 1.5) as usize * 48 + (x * 1.5) as usize];
    assert_eq!(px(16.75, 7.75), 0xffb0_b7bd);
    assert_eq!(px(9.0, 18.0), 0xff5e_646a);
    assert_eq!(px(20.0, 22.0), 0xff7b_8187);
    assert_eq!(px(1.0, 1.0), 0, "hors du silex : transparent");
    // Couleur permise à 16 px pour un dessin aux couleurs littérales ;
    // toujours refusée pour une icône à gabarits (charte 5.2).
    assert!(render(&icon, IconSize::S16, 1, &PAINT4).is_ok());
    assert_eq!(
        render(&template(), IconSize::S16, 1, &PAINT4).map(|_| ()),
        Err(IconError::ColorTooSmall)
    );
}

#[test]
fn planes_follow_the_colors() {
    let p = planes(&logo(), IconSize::S24, 1, false).unwrap();
    assert_eq!((p.size, p.count), (24, 5));
    assert_eq!(p.data.len(), 24 * 24 * 5);
    let t = planes(&template(), IconSize::S24, 1, false).unwrap();
    assert_eq!(t.count, 4);
    assert_eq!(planes(&logo(), IconSize::S24, 1, true).unwrap().count, 1);
    assert!(p.used(4) && !t.used(3), "plans vides repérés");
}

fn compare(icon: &Icon, size: IconSize, paint: &Paint, colors: &[Color], line: bool) {
    let direct = render(icon, size, 1, paint).unwrap();
    let p: Planes = planes(icon, size, 1, line).unwrap();
    for bg in [Color::rgb(250, 250, 250), Color::rgb(20, 24, 28)] {
        let mut a = surface(bg);
        direct.draw(&mut a.canvas(), Point::new(3, 5));
        let mut b = surface(bg);
        draw_planes(&mut b.canvas(), Point::new(3, 5), p.size, &p.data, colors);
        assert_eq!(a.data(), b.data(), "{size:?} sur {bg:?}");
    }
}

/// Un logo, deux peintures, à une taille. Un essai par taille (et un pour le
/// gabarit) : le tout est trop long sous Miri pour un seul, et ensemble ils
/// couvrent exactement les mêmes comparaisons.
fn compare_both_paints(size: IconSize) {
    let logo = logo();
    let lit: Vec<Color> = logo.colors.iter().map(|&c| opaque(c)).collect();
    compare(&logo, size, &PAINT4, &lit, false);
    compare(
        &logo,
        size,
        &Paint::Line(Color::rgb(90, 0, 0)),
        &[Color::rgb(90, 0, 0)],
        true,
    );
}

#[test]
fn drawn_planes_equal_the_direct_render_at_16_px() {
    compare_both_paints(IconSize::S16);
}

#[test]
fn drawn_planes_equal_the_direct_render_at_24_px() {
    compare_both_paints(IconSize::S24);
}

#[test]
fn drawn_planes_equal_the_direct_render_at_32_px() {
    compare_both_paints(IconSize::S32);
}

#[test]
fn drawn_planes_equal_the_direct_render_at_48_px() {
    compare_both_paints(IconSize::S48);
}

#[test]
fn drawn_planes_equal_the_direct_render_for_the_template() {
    let Paint::Color(c4) = PAINT4 else {
        unreachable!()
    };
    compare(&template(), IconSize::S24, &PAINT4, &c4, false);
}

#[test]
fn bad_plane_tables_draw_nothing() {
    let p = planes(&logo(), IconSize::S24, 1, false).unwrap();
    let lit: Vec<Color> = logo().colors.iter().map(|&c| opaque(c)).collect();
    let bg = Color::rgb(9, 9, 9);
    let blank = surface(bg);
    for (size, data, colors) in [
        (24, &p.data[..p.data.len() - 1], &lit[..]),
        (25, &p.data[..], &lit[..]),
        (0, &p.data[..], &lit[..]),
        (200, &p.data[..], &lit[..]),
        (24, &p.data[..], &lit[..0]),
    ] {
        let mut s = surface(bg);
        draw_planes(&mut s.canvas(), Point::new(0, 0), size, data, colors);
        assert_eq!(s.data(), blank.data(), "taille {size}");
    }
    // Moins de couleurs que de plans : seuls les premiers plans sont teints.
    let mut s = surface(bg);
    draw_planes(&mut s.canvas(), Point::new(0, 0), 24, &p.data, &lit[..2]);
    assert_ne!(s.data(), blank.data());
}

#[test]
fn literal_drawings_stay_out_of_atlases() {
    let logo = logo();
    assert_eq!(
        encode(&[("silex", &logo)]).map(|_| ()),
        Err(IconError::BadIcon)
    );
    let t = template();
    let bytes = encode(&[("Hardware/computer", &t)]).unwrap();
    let atlas = Atlas::parse(&bytes).unwrap();
    assert_eq!(
        atlas.id("Hardware/computer"),
        Some(IconId::of("Hardware/computer"))
    );
    assert_eq!(atlas.icon(IconId::of("Hardware/computer")).unwrap(), t);
}

/// Logos des pierres (`design/logo/*.svg`, charte § 5.7) : chacun se rend
/// à 16, 24, 32, 48, 64 et 128 px par `parse_literal` et `render_logo`. Les fichiers peuvent être retouchés : aucun rendu n'est figé ici, la planche
/// `target/raster-diff/logos_{clair,sombre}.ppm` n'est écrite (pour la charte,
/// convertie en PNG) qu'avec `JASPE_BLESS=1`. Coût d'un logo pré-rendu à
/// 24 px affiché (`--nocapture`) : un plan de 576 octets par couleur
/// utilisée.
#[test]
#[cfg_attr(miri, ignore = "quatorze logos rastérisés : trop long sous Miri")]
fn every_logo_renders_at_every_size() {
    use jaspe_theme::{Scheme, Theme, Token, app_palette};
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../design/logo");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let mut names: Vec<_> = entries
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "svg"))
        .collect();
    names.sort();
    if names.is_empty() {
        return;
    }
    let sizes = [16u32, 24, 32, 48, 64, 128];
    let (cw, ch) = (136u32, 136u32);
    for (theme, t) in [(Theme::Light, "clair"), (Theme::Dark, "sombre")] {
        let p = app_palette(Scheme::Galet, theme);
        let (w, h) = (cw * sizes.len() as u32, ch * names.len() as u32);
        let mut s = Surface::new(w, h, Color::from_argb(p.get(Token::Surface).argb())).unwrap();
        for (row, path) in names.iter().enumerate() {
            let icon = parse_literal(&std::fs::read(path).unwrap()).unwrap();
            let p24 = jaspe_icons::logo_planes(&icon, 24, false).unwrap();
            if theme == Theme::Light {
                let used = (0..p24.count).filter(|&k| p24.used(k)).count();
                println!(
                    "{} : {} o à 24 px",
                    path.file_stem().unwrap().to_str().unwrap(),
                    used * 576
                );
            }
            for (col, &size) in sizes.iter().enumerate() {
                let img = jaspe_icons::render_logo(&icon, size, None).unwrap();
                assert!(
                    img.data().iter().any(|&px| px >> 24 == 0xff),
                    "{path:?} {size:?} vide"
                );
                let off = (cw - size) / 2;
                img.draw(
                    &mut s.canvas(),
                    Point::new(
                        (col as u32 * cw + off) as i32,
                        (row as u32 * ch + (ch - size) / 2) as i32,
                    ),
                );
            }
        }
        if std::env::var_os("JASPE_BLESS").is_some_and(|v| v == "1") {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../target/raster-diff/logos_{t}.ppm"));
            std::fs::write(path, out_bytes(&s, w, h)).unwrap();
        }
    }
}

fn out_bytes(s: &Surface, w: u32, h: u32) -> Vec<u8> {
    let mut v = format!("P6\n{w} {h}\n255\n").into_bytes();
    for px in s.data() {
        v.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
    }
    v
}
