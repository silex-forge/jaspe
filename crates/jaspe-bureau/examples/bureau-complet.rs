//! Le bureau complet rendu sur l'hôte, comme il tournera dans Silex : la
//! boucle `Session::run` nourrie par des pilotes d'essai (événements bruts
//! d'un clavier français et d'une souris, écran en mémoire).
//!
//! ```sh
//! cargo run --release -p jaspe-bureau --example bureau-complet -- bureau.ppm
//! cargo run --release -p jaspe-bureau --example bureau-complet -- bureau.ppm --sombre
//! ```
//!
//! La scène : « À propos » lancé par la touche Silex et rangé à la souris,
//! « Notes » lancé, deux notes écrites. C'est celle du test
//! `the_whole_desktop_runs_from_raw_events_to_the_screen`.

#[path = "../tests/common/mod.rs"]
mod common;

use common::{Bench, pnm, setup};
use jaspe_theme::Theme;

fn main() {
    let mut out = None;
    let mut theme = Theme::Light;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--sombre" => theme = Theme::Dark,
            _ => out = Some(arg),
        }
    }
    let Some(out) = out else {
        eprintln!("usage : bureau-complet <image.ppm> [--sombre]");
        std::process::exit(2);
    };
    let mut bench = Bench::new();
    bench.scene();
    let events = bench.events.len();
    let start = std::time::Instant::now();
    let mut session = jaspe_bureau::session(setup(theme)).expect("session du bureau");
    session.run(&mut bench).expect("boucle du bureau");
    println!(
        "{events} événements, {} fenêtres, {:?}",
        session.windows(),
        start.elapsed()
    );
    std::fs::write(&out, pnm(&bench.display).to_binary()).expect("écriture de l'image");
    println!("{out}");
}
