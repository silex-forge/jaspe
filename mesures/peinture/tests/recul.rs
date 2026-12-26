//! Un recul net de la peinture se voit ici. Chaque scène est jugée seule,
//! contre sa propre borne : aucune n'est comparée à une autre, dont le recul
//! cacherait le sien. L'unité est un étalon qui ne doit rien à Jaspe
//! ([`yardstick`]), mesuré avant et après chaque essai : il suit la vitesse
//! de la machine, pas celle du code. La borne vaut environ le double de ce
//! qui est mesuré, et c'est la médiane des essais qui compte, pas le
//! meilleur. En optimisé seulement (`cargo test --release`) : sans, les
//! durées ne disent rien.
#![cfg(not(debug_assertions))]

use std::hint::black_box;
use std::time::Instant;

use jaspe_mesure_peinture::{Bench, SCREENS, Scene};

const FRAMES: usize = 30;
const TRIES: usize = 9;

fn median(mut took: Vec<f64>) -> f64 {
    took.sort_by(f64::total_cmp);
    took[took.len() / 2]
}

/// Durée médiane d'une image de `bench`.
fn image(bench: &mut Bench) -> f64 {
    median(
        (0..FRAMES)
            .map(|_| bench.step().took.as_secs_f64())
            .collect(),
    )
}

/// L'étalon : recopier un écran de pixels en mêlant chacun à une couleur,
/// par du code d'ici seulement.
fn yardstick() -> f64 {
    let size = SCREENS[0];
    let count = (size.width * size.height) as usize;
    let from: Vec<u32> = (0..count as u32).collect();
    let mut to = vec![0_u32; count];
    median(
        (0..FRAMES)
            .map(|_| {
                let start = Instant::now();
                for (to, from) in to.iter_mut().zip(black_box(&from)) {
                    let half = (from >> 1) & 0x7F7F_7F7F;
                    *to = half + ((*to >> 1) & 0x7F7F_7F7F);
                }
                black_box(&mut to);
                start.elapsed().as_secs_f64()
            })
            .collect(),
    )
}

/// La médiane des essais tient-elle sous `most` étalons ?
fn holds(name: &str, most: f64, bench: &mut Bench) -> bool {
    let ratios = (0..TRIES).map(|_| {
        let before = yardstick();
        let took = image(bench);
        took / f64::midpoint(before, yardstick())
    });
    let ratio = median(ratios.collect());
    println!("{name} : {ratio:.3} étalon (au plus {most})");
    ratio <= most
}

/// Présenter coûte bien plus que peindre quand c'est un appel au pilote.
#[test]
fn an_image_is_presented_in_one_call_at_most() {
    for (scene, name) in Scene::ALL {
        let mut bench = Bench::new(scene, SCREENS[0]);
        let calls: Vec<u32> = (0..FRAMES).map(|_| bench.step().presents).collect();
        assert!(calls.iter().all(|n| *n <= 1), "{name} : {calls:?}");
        assert!(calls.contains(&1), "{name} : rien n'est montré");
    }
}

#[test]
fn painting_does_not_step_back() {
    let mut held = true;
    // Six fenêtres cachées par une septième ne se peignent pas.
    let mut many = Bench::new(Scene::Full, SCREENS[0]);
    many.cover(7);
    held &= holds("sept fenêtres superposées", 5.0, &mut many);
    for (scene, name) in Scene::ALL {
        let most = match scene {
            Scene::Full => 7.0,
            Scene::Drag => 3.0,
            Scene::List => 1.5,
            Scene::History => 2.3,
            Scene::Output => 2.1,
            Scene::Launcher => 5.7,
            Scene::Typing => 0.18,
            Scene::Hover => 0.06,
        };
        held &= holds(name, most, &mut Bench::new(scene, SCREENS[0]));
    }
    assert!(held, "une scène dépasse sa borne, voir plus haut");
}
