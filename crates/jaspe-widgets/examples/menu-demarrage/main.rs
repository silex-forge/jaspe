//! Menu de démarrage de Galet rendu sur l'hôte dans un tampon d'image au
//! format du GOP (docs/design/galet.md), écrit en PPM.
//!
//! ```sh
//! cargo run --release -p jaspe-widgets --example menu-demarrage -- menu.ppm
//! cargo run --release -p jaspe-widgets --example menu-demarrage -- menu.ppm --sombre --touche
//! ```
//!
//! `--touche` montre l'état après une flèche vers le bas (compte à rebours
//! arrêté, aide du clavier affichée).

#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]

// L'exemple ne montre qu'un état ; le test du clavier se sert du reste.
#[allow(dead_code)]
mod scene;

use jaspe_raster::Canvas;
use jaspe_testkit::{Pnm, PnmKind};
use jaspe_text::{Font, GlyphCache};
use jaspe_theme::{Scheme, Theme, app_palette};
use scene::{BootMenu, GopFormat, Key};

const FONT: &[u8] = include_bytes!("../../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
const W: u32 = 800;
const H: u32 = 480;
const ENTRIES: [&str; 4] = [
    "Silex",
    "Silex (sans échec)",
    "Windows Boot Manager",
    "Console UEFI",
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .cloned()
        .unwrap_or("menu-demarrage.ppm".into());
    let theme = if args.iter().any(|a| a == "--sombre") {
        Theme::Dark
    } else {
        Theme::Light
    };
    let face = Font::parse(FONT).expect("police embarquée");
    let (regular, strong) = (face.with_weight(400), face.with_weight(600));
    let mut menu = BootMenu::new(ENTRIES.len(), 0, 5);
    if args.iter().any(|a| a == "--touche") {
        menu.key(Key::Down);
    }
    // Le tampon d'image du GOP : un seul tampon, dessiné en place (pas de
    // double tampon : un écran par touche suffit à un chargeur).
    let mut px = vec![0u32; (W * H) as usize];
    let mut cache = GlyphCache::new(256 * 1024);
    let mut canvas = Canvas::new(&mut px, W, H, W as usize).expect("tampon");
    let palette = app_palette(Scheme::Etincelle, theme);
    let t = std::time::Instant::now();
    scene::draw(
        &mut canvas,
        (W as i32, H as i32),
        &palette,
        &regular,
        &strong,
        &mut cache,
        &ENTRIES,
        &menu,
    );
    let spent = t.elapsed();
    scene::to_gop(&mut px, GopFormat::Bgrx);
    let mut pnm = Pnm::new(PnmKind::Rgb, W as usize, H as usize);
    for (i, p) in px.iter().enumerate() {
        pnm.data[i * 3..i * 3 + 3].copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    std::fs::write(&out, pnm.to_binary()).expect("écriture");
    eprintln!("{out} : {W} × {H}, dessiné en {spent:?} (cache de glyphes froid)");
}
