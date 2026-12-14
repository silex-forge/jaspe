//! L'application « Matériel » : l'inventaire de la machine, lu chez la
//! plateforme, montré dans une liste qu'on parcourt au clavier.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{Bench, pnm, setup_for};
use jaspe_bureau::fake::SampleInventory;
use jaspe_bureau::{HARDWARE, Inventory, Section, Services};
use jaspe_geom::Size;
use jaspe_testkit::assert_digest;
use jaspe_theme::Theme;

const SMALL: Size = Size::new(800, 600);

fn hardware(theme: Theme) -> jaspe_bureau::Session<'static, 'static> {
    let mut setup = setup_for(SMALL, theme);
    setup.autostart = &[HARDWARE];
    let session = jaspe_bureau::session_with(
        setup,
        Services {
            inventory: Some(Box::new(SampleInventory)),
            ..Services::default()
        },
    )
    .unwrap();
    assert_eq!(session.windows(), 1);
    session
}

/// L'inventaire d'essai de l'hôte ressemble à celui d'un portable : chaque
/// section que Quartz sert aujourd'hui y est, avec ses libellés.
#[test]
fn the_sample_inventory_reads_like_a_laptop() {
    let mut lines = Vec::new();
    SampleInventory.read(&mut |section, label, value| {
        lines.push((section, label.to_owned(), value.to_owned()));
    });
    let has = |section: Section, label: &str| {
        lines
            .iter()
            .any(|l| l.0 == section && l.1 == label && !l.2.is_empty())
    };
    for (section, label) in [
        (Section::Processor, "vendor"),
        (Section::Processor, "brand"),
        (Section::Processor, "threads"),
        (Section::Memory, "total"),
        (Section::Screen, "mode"),
        (Section::Input, "keyboard"),
        (Section::Acpi, "tables"),
    ] {
        assert!(has(section, label), "{section:?} {label}");
    }
    assert!(lines.iter().filter(|l| l.0 == Section::Pci).count() >= 4);
    assert!(lines.iter().all(|l| l.1.len() <= 96 && l.2.len() <= 96));
    assert!(lines.iter().all(|l| l.1.is_ascii() && l.2.is_ascii()));
}

/// L'application à l'écran du portable, du haut de la liste à sa fin
/// (touche Fin : tout se lit au clavier) ; relancée, elle ne s'ouvre pas
/// deux fois.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, comparé à des images ; sur l'hôte ; sous Miri, les tests de inventory.rs parcourent les lignes et a_small_desktop_composes_every_layer (jaspe-desktop) la composition"
)]
fn the_hardware_list_is_drawn_and_read_from_the_keyboard() {
    for (theme, suffix) in [(Theme::Dark, "sombre"), (Theme::Light, "clair")] {
        let mut session = hardware(theme);
        let mut bench = Bench::sized(SMALL);
        session.run(&mut bench).unwrap();
        assert!(bench.display.data().iter().all(|p| *p != 0xFF00_FF00));
        assert_digest(&format!("materiel_800x600_{suffix}"), &pnm(&bench.display));
        let top = bench.display.data().to_vec();
        bench.tap(0x4D);
        session.run(&mut bench).unwrap();
        assert!(bench.display.data() != top.as_slice(), "la liste défile");
        if theme == Theme::Dark {
            assert_digest("materiel_800x600_fin_sombre", &pnm(&bench.display));
        }
        let window = session.desktop().seat().stack().order()[0];
        assert_eq!(session.launch(HARDWARE).unwrap(), Some(window));
        assert_eq!(session.windows(), 1);
    }
}

/// Sans service d'inventaire, l'application le dit.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (jaspe-desktop) parcourt la même composition"
)]
fn without_an_inventory_the_application_says_so() {
    let mut setup = setup_for(SMALL, Theme::Dark);
    setup.autostart = &[HARDWARE];
    let mut session = jaspe_bureau::session(setup).unwrap();
    assert_eq!(session.windows(), 1);
    let mut bench = Bench::sized(SMALL);
    bench.tap(0x4D);
    session.run(&mut bench).unwrap();
    assert_digest("materiel_800x600_sans_service_sombre", &pnm(&bench.display));
}
