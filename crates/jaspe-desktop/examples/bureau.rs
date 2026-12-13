//! Le bureau de Jaspe rendu sur l'hôte, sans fenêtre ni dépendance : le
//! panneau, deux fenêtres décorées, puis le sélecteur Alt-Tab et le lanceur
//! d'applications ouverts, écrits en PPM dans le dossier donné.
//!
//! ```sh
//! cargo run --release -p jaspe-desktop --example bureau -- target/bureau
//! cargo run --release -p jaspe-desktop --example bureau -- target/bureau --sombre --rtl
//! ```
//!
//! C'est la scène de `tests/desktop.rs` (`desktop_scenes_match_their_digest`),
//! qui en compare les images à leurs références `tests/ref/bureau_*.fnv`.
//! Rendu sur processeur : opaque et immédiat, sans aucun effet.

#[path = "../tests/common/mod.rs"]
mod common;

use std::path::PathBuf;
use std::time::Instant;

use common::{Env, SCREEN, hold_alt_tab, key, look, pnm, release_alt, screen, tap_silex};
use jaspe_theme::Theme;
use jaspe_ui::{Dir, Key, Mods, RawKey};

fn main() {
    let mut out = None;
    let (mut theme, mut dir) = (Theme::Light, Dir::Ltr);
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--sombre" => theme = Theme::Dark,
            "--rtl" => dir = Dir::Rtl,
            _ => out = Some(PathBuf::from(arg)),
        }
    }
    let Some(out) = out else {
        eprintln!("usage : bureau <dossier> [--sombre] [--rtl]");
        std::process::exit(2);
    };
    std::fs::create_dir_all(&out).expect("création du dossier");
    let env = Env::new();
    let (mut desktop, _) = env.scene(look(theme, dir));
    let mut display = screen(SCREEN);
    let mut shot = |desktop: &mut jaspe_desktop::Desktop<'_, '_>, name: &str| {
        let start = Instant::now();
        let stats = desktop.render(&mut display).expect("rendu du bureau");
        let path = out.join(format!("{name}.ppm"));
        std::fs::write(&path, pnm(&display).to_binary()).expect("écriture de l'image");
        println!(
            "{} : {} zone(s), {} px recomposés en {:?}",
            path.display(),
            stats.rects,
            stats.pixels,
            start.elapsed()
        );
    };
    shot(&mut desktop, "bureau");
    hold_alt_tab(&mut desktop);
    shot(&mut desktop, "bureau-selecteur");
    desktop
        .handle(key(RawKey::Escape, Some(Key::Escape), true, Mods::NONE))
        .expect("Échap");
    release_alt(&mut desktop);
    tap_silex(&mut desktop);
    shot(&mut desktop, "bureau-lanceur");
}
