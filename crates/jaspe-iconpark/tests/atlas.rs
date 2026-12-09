//! Atlas IconPark : vérifié au chargement, complet, et chaque icône se rend
//! dans les deux formes (multicolore à 24 px, trait à 16 px).

use jaspe_iconpark::{ATLAS, NAMES, UNSUPPORTED};
use jaspe_icons::{Atlas, IconSize, Paint, render};
use jaspe_raster::Color;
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
fn unsupported_icons_are_absent_and_explained() {
    let atlas = Atlas::parse(ATLAS).unwrap();
    assert!(!UNSUPPORTED.is_empty());
    for (name, why) in UNSUPPORTED {
        assert!(atlas.id(name).is_none(), "{name} ne devrait pas être là");
        assert!(!why.is_empty());
        assert!(!NAMES.contains(&name));
    }
    // 73 SVG copiés d'IconPark (voir assets/icons/iconpark/NOTICE).
    assert_eq!(NAMES.len() + UNSUPPORTED.len(), 73);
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
