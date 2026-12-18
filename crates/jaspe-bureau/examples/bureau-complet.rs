//! Le bureau complet rendu sur l'hôte, comme il tournera dans Silex : la
//! boucle `Session::run` nourrie par des pilotes d'essai (événements bruts
//! d'un clavier français et d'une souris, écran en mémoire).
//!
//! ```sh
//! cargo run --release -p jaspe-bureau --example bureau-complet -- bureau.ppm
//! cargo run --release -p jaspe-bureau --example bureau-complet -- bureau.ppm --sombre
//! ```
//!
//! Avec `--taille LxH` (par exemple `800x600`), la scène des petits écrans :
//! les deux applications ouvertes au démarrage, une note écrite ; `--vue`
//! choisit ce qui est montré ensuite : `bureau` (par défaut), `lanceur`,
//! `selecteur` (Alt-Tab tenu) ou `apropos` (« À propos » devant).
//!
//! La scène : « À propos » lancé par la touche Silex et rangé à la souris,
//! « Notes » lancé, deux notes écrites. C'est celle du test
//! `the_whole_desktop_runs_from_raw_events_to_the_screen`.

#[path = "../tests/common/mod.rs"]
mod common;

use common::{Bench, pnm, setup};
use jaspe_theme::Theme;

/// Les faux de l'hôte derrière « Fichiers » et « Matériel » : des fichiers
/// en mémoire et un inventaire d'exemple.
fn services() -> jaspe_bureau::Services {
    use jaspe_bureau::fake::{MemoryFiles, SampleInventory};
    jaspe_bureau::Services {
        files: Some(std::rc::Rc::new(std::cell::RefCell::new(
            MemoryFiles::sample(),
        ))),
        inventory: Some(Box::new(SampleInventory)),
        files_note: Some(String::from(
            "Volume en mémoire : rien ne survit à l'arrêt.",
        )),
        ..jaspe_bureau::Services::default()
    }
}

fn main() {
    let mut out = None;
    let mut theme = Theme::Light;
    let mut size = None;
    let mut view = common::View::Desktop;
    let mut scale = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--sombre" => theme = Theme::Dark,
            "--vue" => {
                let name = args.next();
                match common::View::ALL
                    .iter()
                    .find(|v| Some(v.1) == name.as_deref())
                {
                    Some(v) => view = v.0,
                    None => {
                        out = None;
                        break;
                    }
                }
            }
            "--echelle" => {
                scale = args
                    .next()
                    .and_then(|v| jaspe_bureau::Scale::new(v.parse().ok()?));
                if scale.is_none() {
                    out = None;
                    break;
                }
            }
            "--taille" => {
                size = args.next().and_then(|v| {
                    let (w, h) = v.split_once('x')?;
                    Some(jaspe_geom::Size::new(w.parse().ok()?, h.parse().ok()?))
                });
                if size.is_none() {
                    out = None;
                    break;
                }
            }
            _ => out = Some(arg),
        }
    }
    let Some(out) = out else {
        eprintln!(
            "usage : bureau-complet <image.ppm> [--sombre] [--taille LxH [--vue bureau|lanceur|selecteur|apropos] [--echelle 1|2|3]]"
        );
        std::process::exit(2);
    };
    let start = std::time::Instant::now();
    let (bench, windows, events) = match size {
        None => {
            let mut bench = Bench::new();
            bench.scene();
            let events = bench.events.len();
            let mut session =
                jaspe_bureau::session_with(setup(theme), services()).expect("session du bureau");
            session.run(&mut bench).expect("boucle du bureau");
            (bench, session.windows(), events)
        }
        Some(size) => {
            let mut bench = Bench::dense(size, scale);
            bench.small_scene(view);
            let events = bench.events.len();
            let mut session =
                jaspe_bureau::session_with(common::dense_setup(size, theme, scale), services())
                    .expect("session du bureau");
            session.run(&mut bench).expect("boucle du bureau");
            (bench, session.windows(), events)
        }
    };
    println!(
        "{events} événements, {windows} fenêtres, {:?}",
        start.elapsed()
    );
    std::fs::write(&out, pnm(&bench.display).to_binary()).expect("écriture de l'image");
    println!("{out}");
}
