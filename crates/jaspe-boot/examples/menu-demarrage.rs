//! Menu de démarrage de Galet rendu sur l'hôte, au format du GOP, écrit en
//! PPM (docs/design/galet.md).
//!
//! ```sh
//! # texte par l'atlas pré-rendu (le profil de Galet)
//! cargo run --release -p jaspe-boot --no-default-features --features atlas \
//!     --example menu-demarrage -- menu.ppm [--sombre] [--touche] [--icones]
//! # texte par le moteur de polices (référence)
//! cargo run --release -p jaspe-boot --example menu-demarrage -- menu.ppm
//! ```
//!
//! `--touche` montre l'état après une flèche vers le bas (compte à rebours
//! arrêté, aide du clavier affichée) ; `--icones`, les icônes de tête
//! (logo de Silex pour les deux premières entrées, « autre système » pour
//! la troisième, aucune pour la console).
#![allow(clippy::cast_possible_truncation)]

use jaspe_boot::{BootIcon, BootMenu, GopFormat, Key};
use jaspe_geom::Size;
use jaspe_testkit::{Pnm, PnmKind};
use jaspe_theme::{Scheme, Theme, app_palette};

const W: u32 = 800;
const H: u32 = 480;
const ENTRIES: [&str; 4] = [
    "Silex",
    "Silex (sans échec)",
    "Windows Boot Manager",
    "Console UEFI",
];

#[cfg(feature = "engine")]
const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .cloned()
        .unwrap_or_else(|| "menu-demarrage.ppm".into());
    let theme = if args.iter().any(|a| a == "--sombre") {
        Theme::Dark
    } else {
        Theme::Light
    };
    #[cfg(feature = "engine")]
    let (regular, strong) = {
        let f = jaspe_text::Font::parse(ATKINSON).expect("police embarquée");
        (vec![f.with_weight(400)], vec![f.with_weight(600)])
    };
    #[cfg(feature = "engine")]
    let fonts = jaspe_ui::Fonts {
        regular: &regular,
        strong: &strong,
    };
    #[cfg(not(feature = "engine"))]
    let fonts = jaspe_ui::Fonts {
        atlas: &jaspe_atlas::BOOT,
    };
    let icons = if args.iter().any(|a| a == "--icones") {
        vec![
            Some(BootIcon::Silex),
            Some(BootIcon::Silex),
            Some(BootIcon::OtherSystem),
            None,
        ]
    } else {
        Vec::new()
    };
    let mut menu = BootMenu::with_icons(
        fonts,
        &ENTRIES,
        &icons,
        0,
        5,
        Size::new(W, H),
        app_palette(Scheme::Etincelle, theme),
    )
    .expect("menu");
    if args.iter().any(|a| a == "--touche") {
        menu.key(Key::Down).expect("touche");
    }
    // Le tampon d'image du GOP (ici en BGRX, l'ordre de Jaspe).
    let mut gop = vec![0u32; (W * H) as usize];
    let t = std::time::Instant::now();
    menu.render(&mut gop, W as usize, GopFormat::Bgrx)
        .expect("rendu");
    let spent = t.elapsed();
    let mut pnm = Pnm::new(PnmKind::Rgb, W as usize, H as usize);
    for (i, p) in gop.iter().enumerate() {
        pnm.data[i * 3..i * 3 + 3].copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    std::fs::write(&out, pnm.to_binary()).expect("écriture");
    eprintln!("{out} : {W} × {H}, premier rendu en {spent:?}");
}
