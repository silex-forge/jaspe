//! Menu de démarrage de Galet (exemple `menu-demarrage`) : images de
//! référence dans les deux thèmes, clavier, compte à rebours, formats de
//! pixels du GOP (les couples de couleurs sont ceux des menus, vérifiés
//! dans les douze palettes par `jaspe-theme`).

#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]

#[allow(dead_code)]
#[path = "../examples/menu-demarrage/scene.rs"]
mod scene;

use jaspe_raster::Canvas;
use jaspe_testkit::{Pnm, PnmKind, assert_digest};
use jaspe_text::{Font, GlyphCache};
use jaspe_theme::{Scheme, Theme, app_palette};
use scene::{Action, BootMenu, GopFormat, Key};

const FONT: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
const ENTRIES: [&str; 4] = [
    "Silex",
    "Silex (sans échec)",
    "Windows Boot Manager",
    "Console UEFI",
];
const W: u32 = 640;
const H: u32 = 400;

fn shot(theme: Theme, menu: &BootMenu) -> Pnm {
    let face = Font::parse(FONT).unwrap();
    let (regular, strong) = (face.with_weight(400), face.with_weight(600));
    let mut px = vec![0u32; (W * H) as usize];
    let mut cache = GlyphCache::new(256 * 1024);
    let mut canvas = Canvas::new(&mut px, W, H, W as usize).unwrap();
    let palette = app_palette(Scheme::Etincelle, theme);
    scene::draw(
        &mut canvas,
        (W as i32, H as i32),
        &palette,
        &regular,
        &strong,
        &mut cache,
        &ENTRIES,
        menu,
    );
    let mut out = Pnm::new(PnmKind::Rgb, W as usize, H as usize);
    for (i, p) in px.iter().enumerate() {
        out.data[i * 3..i * 3 + 3].copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    out
}

#[test]
fn boot_menu_sheets_in_both_themes() {
    let waiting = BootMenu::new(ENTRIES.len(), 0, 5);
    let mut touched = waiting;
    touched.key(Key::Down);
    // Sous Miri, un seul dessin, dans un tampon réduit (le panneau y est
    // rogné), sans empreinte : un rendu entier y dépasse le plafond.
    if cfg!(miri) {
        let face = Font::parse(FONT).unwrap();
        let (regular, strong) = (face.with_weight(400), face.with_weight(600));
        let mut px = vec![0u32; 160 * 120];
        let mut cache = GlyphCache::new(64 * 1024);
        let mut canvas = Canvas::new(&mut px, 160, 120, 160).unwrap();
        let palette = app_palette(Scheme::Etincelle, Theme::Dark);
        scene::draw(
            &mut canvas,
            (160, 120),
            &palette,
            &regular,
            &strong,
            &mut cache,
            &ENTRIES[..1],
            &touched,
        );
        return;
    }
    let cases = [(Theme::Light, "clair"), (Theme::Dark, "sombre")];
    for (theme, name) in cases {
        assert_digest(&format!("menu_demarrage_{name}"), &shot(theme, &waiting));
        assert_digest(
            &format!("menu_demarrage_touche_{name}"),
            &shot(theme, &touched),
        );
    }
}

#[test]
fn arrows_wrap_and_enter_boots_the_chosen_entry() {
    let mut m = BootMenu::new(4, 0, 5);
    assert_eq!(m.key(Key::Up), None);
    assert_eq!(m.selected, 3, "la flèche vers le haut boucle");
    assert_eq!(m.key(Key::Down), None);
    assert_eq!(m.selected, 0, "la flèche vers le bas boucle");
    m.key(Key::Down);
    assert_eq!(m.selected, 1);
    m.key(Key::End);
    assert_eq!(m.selected, 3);
    m.key(Key::Home);
    assert_eq!(m.selected, 0);
    m.key(Key::Down);
    assert_eq!(m.key(Key::Enter), Some(Action::Boot(1)));
    assert_eq!(m.key(Key::Escape), Some(Action::Console));
    let mut empty = BootMenu::new(0, 3, 5);
    assert_eq!(
        (empty.selected, empty.key(Key::Enter)),
        (0, None),
        "sans entrée, rien ne démarre"
    );
}

#[test]
fn the_countdown_boots_the_default_unless_a_key_stops_it() {
    let mut m = BootMenu::new(4, 2, 3);
    assert_eq!((m.tick(), m.tick()), (None, None));
    assert_eq!(m.countdown, Some(1));
    assert_eq!(m.tick(), Some(Action::Boot(2)));
    let mut stopped = BootMenu::new(4, 2, 3);
    stopped.key(Key::Other);
    assert_eq!((stopped.countdown, stopped.selected), (None, 2));
    assert_eq!(stopped.tick(), None);
    assert_eq!(stopped.tick(), None);
}

#[test]
fn gop_formats_keep_or_swap_red_and_blue() {
    let mut px = [0x0012_3456u32, 0xff00_ff00];
    scene::to_gop(&mut px, GopFormat::Bgrx);
    assert_eq!(px, [0x0012_3456, 0xff00_ff00], "BGRX : l'ordre de Jaspe");
    scene::to_gop(&mut px, GopFormat::Rgbx);
    assert_eq!(
        px,
        [0x0056_3412, 0x0000_ff00],
        "RGBX : rouge et bleu échangés, octet réservé à zéro"
    );
}
