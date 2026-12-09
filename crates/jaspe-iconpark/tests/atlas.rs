//! Atlas IconPark : vérifié au chargement, complet, et chaque icône se rend
//! dans les deux formes (multicolore à 24 px, trait à 16 px).

#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]

use jaspe_geom::Point;
use jaspe_iconpark::{ATLAS, NAMES};
use jaspe_icons::{Atlas, IconSize, Paint, render};
use jaspe_raster::{Color, Surface};
use jaspe_svg_subset::Slot;
use jaspe_testkit::{Pnm, PnmKind, assert_digest};
use jaspe_theme::{Scheme, Theme, app_palette};

#[test]
fn atlas_parses_and_holds_every_name() {
    let atlas = Atlas::parse(ATLAS).unwrap();
    assert_eq!(atlas.len(), NAMES.len());
    for name in NAMES {
        assert!(atlas.id(name).is_some(), "{name} absente de l'atlas");
    }
}

#[test]
fn all_73_icons_are_in_the_atlas() {
    // 73 SVG copiés d'IconPark (voir assets/icons/iconpark/NOTICE), tous
    // acceptés par le sous-ensemble SVG.
    assert_eq!(NAMES.len(), 73);
    for name in ["camera", "earth", "cpu", "file-zip", "terminal", "info"] {
        assert!(NAMES.contains(&name), "{name}");
    }
}

#[test]
fn derived_icons_carry_the_three_scheme_colors() {
    // Retouchées (notepad, earth, file-zip) ou couvertes par la règle du
    // cœur (terminal, folder-close) : corps B, traits C et cœur D.
    let atlas = Atlas::parse(ATLAS).unwrap();
    for name in ["notepad", "earth", "file-zip", "terminal", "folder-close"] {
        let icon = atlas.icon(atlas.id(name).unwrap()).unwrap();
        for slot in [Slot::B, Slot::C, Slot::D] {
            assert!(
                icon.layers.iter().any(|l| l.slot == slot),
                "{name} sans {slot:?}"
            );
        }
    }
}

#[test]
fn every_icon_renders_in_both_forms() {
    let atlas = Atlas::parse(ATLAS).unwrap();
    let color = Paint::from_palette(&app_palette(Scheme::Etincelle, Theme::Dark));
    let line = Paint::Line(Color::rgb(230, 230, 230));
    // Sous Miri, un échantillon suffit : le rendu est couvert par jaspe-icons.
    let step = if cfg!(miri) { 18 } else { 1 };
    for name in NAMES.iter().step_by(step) {
        let icon = atlas.icon(atlas.id(name).unwrap()).unwrap();
        for (size, paint) in [(IconSize::S24, &color), (IconSize::S16, &line)] {
            let img = render(&icon, size, 1, paint).unwrap();
            assert!(
                img.data().iter().any(|&p| p >> 24 != 0),
                "{name} à {} px : image vide",
                size.px()
            );
        }
    }
}

// ------------------------------------------------------ planches de référence

/// Colonnes d'une planche : 73 icônes en quatre rangées.
const COLUMNS: usize = 19;

/// Planche des 73 icônes aux tailles de la charte (§ 5.3) : 16 et 24 px en
/// trait, puis 24, 32, 48 et 64 px en multicolore, sur `surface`.
fn planche(theme: Theme) -> Pnm {
    let p = app_palette(Scheme::Etincelle, theme);
    let bg = Color::from_argb(p.surface.argb());
    let line = Paint::Line(Color::from_argb(p.texte.argb()));
    let color = Paint::from_palette(&p);
    let rows: [(IconSize, &Paint); 6] = [
        (IconSize::S16, &line),
        (IconSize::S24, &line),
        (IconSize::S24, &color),
        (IconSize::S32, &color),
        (IconSize::S48, &color),
        (IconSize::S64, &color),
    ];
    let lines = NAMES.len().div_ceil(COLUMNS);
    let w = COLUMNS * (64 + 8) + 8;
    let h: usize = 8 + rows
        .iter()
        .map(|(s, _)| lines * (s.px() as usize + 8) + 8)
        .sum::<usize>();
    let mut s = Surface::new(w as u32, h as u32, bg).unwrap();
    let atlas = Atlas::parse(ATLAS).unwrap();
    let mut y = 8;
    for (size, paint) in rows {
        let cell = size.px() as usize + 8;
        for (i, name) in NAMES.iter().enumerate() {
            let icon = atlas.icon(atlas.id(name).unwrap()).unwrap();
            let img = render(&icon, size, 1, paint).unwrap();
            let (cx, cy) = (8 + (i % COLUMNS) * cell, y + (i / COLUMNS) * cell);
            img.draw(&mut s.canvas(), Point::new(cx as i32, cy as i32));
        }
        y += lines * cell + 8;
    }
    let mut out = Pnm::new(PnmKind::Rgb, w, h);
    for (i, px) in s.data().iter().enumerate() {
        out.data[i * 3..i * 3 + 3].copy_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
    }
    out
}

#[test]
#[cfg_attr(
    miri,
    ignore = "planche entière : trop lente sous Miri, rendu couvert par jaspe-icons"
)]
fn planches_match_their_digest() {
    assert_digest("iconpark_planche_etincelle_sombre", &planche(Theme::Dark));
    assert_digest("iconpark_planche_etincelle_clair", &planche(Theme::Light));
}
