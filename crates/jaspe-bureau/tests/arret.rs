//! « Éteindre » : le bouton d'alimentation (ou Silex + Maj + Q) demande
//! confirmation ; seule la surface du système « Éteindre » peut demander
//! l'arrêt ; l'écran au pixel près en 1360 × 768 et en 2560 × 1600 à
//! l'échelle 2, en clair et en sombre.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{Bench, pnm, setup_for};
use jaspe_bureau::{Scale, Services, Session};
use jaspe_desktop::Request;
use jaspe_geom::Size;
use jaspe_testkit::assert_digest;
use jaspe_theme::Theme;

const TAB: u8 = 0x2B;
const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const LOGO: u8 = 0xE3;
const SHIFT: u8 = 0xE1;
// Le clavier des essais est français : la touche « q » y est celle de « a » en US.
const Q: u8 = 0x04;

fn desk(screen: Size, scale: u8, theme: Theme) -> (Session<'static, 'static>, Bench) {
    let mut setup = setup_for(screen, theme);
    setup.look.scale = Scale::new(scale);
    setup.autostart = &[];
    let session = jaspe_bureau::session_with(setup, Services::default()).unwrap();
    (session, Bench::dense(screen, Scale::new(scale)))
}

fn settle(session: &mut Session<'static, 'static>, bench: &mut Bench) {
    session.run(bench).unwrap();
    session.run(bench).unwrap();
}

fn ask_to_power_off(session: &mut Session<'static, 'static>, bench: &mut Bench) {
    bench.chord(&[LOGO, SHIFT], Q);
    settle(session, bench);
}

fn check(name: &str, bench: &Bench) {
    assert_digest(name, &pnm(&bench.display));
    if let Ok(dir) = std::env::var("JASPE_SHOTS") {
        let (w, h) = (bench.display.width(), bench.display.height());
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        for p in bench.display.data() {
            let [_, r, g, b] = p.to_be_bytes();
            out.extend_from_slice(&[r, g, b]);
        }
        std::fs::write(format!("{dir}/{name}.ppm"), out).unwrap();
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768 ; sur l'hôte ; sous Miri, power::tests::the_confirmation_cancels_by_default_and_only_its_button_powers_off et jaspe-desktop (test session) the_power_button_asks_first_and_only_the_system_surface_can_confirm tracent le même chemin"
)]
fn the_power_button_asks_and_cancel_keeps_everything() {
    let (mut session, mut bench) = desk(Size::new(1360, 768), 1, Theme::Dark);
    session.run(&mut bench).unwrap();
    ask_to_power_off(&mut session, &mut bench);
    assert_eq!(session.windows(), 1, "la confirmation s'ouvre");
    assert!(bench.requests.is_empty(), "rien n'est éteint d'un clic");
    // Entrée sur « Annuler » (le clavier y est) : fermée, rien éteint.
    bench.tap(ENTER);
    settle(&mut session, &mut bench);
    assert_eq!(session.windows(), 0);
    assert!(bench.requests.is_empty());
    // Échap annule aussi.
    ask_to_power_off(&mut session, &mut bench);
    bench.tap(ESCAPE);
    settle(&mut session, &mut bench);
    assert_eq!(session.windows(), 0);
    assert!(bench.requests.is_empty());
    // Tab mène à « Éteindre » : alors seulement l'arrêt part.
    ask_to_power_off(&mut session, &mut bench);
    bench.tap(TAB);
    bench.tap(ENTER);
    settle(&mut session, &mut bench);
    assert_eq!(bench.requests, [Request::PowerOff]);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur 1360 × 768 et 2560 × 1600 ; sur l'hôte ; sous Miri, power::tests::the_confirmation_cancels_by_default_and_only_its_button_powers_off trace le même écran, sans le comparer à une image"
)]
fn the_confirmation_matches_its_digest_in_both_sizes_and_both_themes() {
    for (screen, scale, label) in [
        (Size::new(1360, 768), 1u8, "1360x768"),
        (Size::new(2560, 1600), 2, "2560x1600"),
    ] {
        for (theme, suffix) in [(Theme::Light, "clair"), (Theme::Dark, "sombre")] {
            let (mut session, mut bench) = desk(screen, scale, theme);
            session.run(&mut bench).unwrap();
            ask_to_power_off(&mut session, &mut bench);
            check(&format!("arret_{label}_confirmation_{suffix}"), &bench);
        }
    }
}
