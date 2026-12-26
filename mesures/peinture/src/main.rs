//! `cargo run --release -p jaspe-mesure-peinture [-- images]` : la durée
//! d'une image, par scène et par écran, et l'empreinte de la dernière (deux
//! versions du bureau qui dessinent la même chose ont la même). La dernière
//! colonne est le plus grand nombre d'appels à `present` d'une image.
//!
//! La durée est la meilleure des médianes de trois passes, ramenée à une
//! vitesse de processeur fixe : une boucle d'étalonnage encadre chaque passe,
//! et celle où la fréquence a changé est rejouée. Elle compare deux versions ;
//! elle ne promet rien d'une autre machine.
#![forbid(unsafe_code)]

use std::time::Instant;

use jaspe_mesure_peinture::{Bench, SCREENS, Scene};

const PASSES: usize = 3;
/// Passes rejouées au plus, par scène.
const RETRIES: usize = 12;

/// Durée de l'étalon à la vitesse de référence, en secondes.
const REFERENCE: f64 = 3.15e-3;

/// Durée d'un calcul fixe, qui ne dépend que de la fréquence du processeur.
fn spin() -> f64 {
    let start = Instant::now();
    let mut x = 1_u64;
    for _ in 0..4_000_000 {
        x = std::hint::black_box(x.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1));
    }
    std::hint::black_box(x);
    start.elapsed().as_secs_f64()
}

fn main() {
    let frames = std::env::args()
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or(120_usize)
        .max(10);
    // Le temps que le processeur monte à sa fréquence.
    for _ in 0..100 {
        spin();
    }
    let mut slow = 0;
    for screen in SCREENS {
        println!("{} × {}", screen.width, screen.height);
        for (scene, name) in Scene::ALL {
            let mut best = [f64::INFINITY; 2];
            let (mut pixels, mut presents, mut digest) = (0, 0, 0);
            let (mut kept, mut tries) = (0, 0);
            while kept < PASSES && tries < RETRIES {
                tries += 1;
                let mut bench = Bench::new(scene, screen);
                let mut took = Vec::with_capacity(frames);
                let before = spin();
                pixels = 0;
                for _ in 0..frames {
                    let frame = bench.step();
                    took.push(frame.took);
                    pixels += frame.stats.pixels;
                    presents = frame.presents.max(presents);
                }
                let after = spin();
                if (before / after - 1.0).abs() > 0.05 && tries < RETRIES {
                    slow += 1;
                    continue;
                }
                let speed = 2.0 * REFERENCE / (before + after);
                kept += 1;
                digest = bench.digest();
                took.sort_unstable();
                for (best, at) in best.iter_mut().zip([frames / 2, frames * 9 / 10]) {
                    *best = best.min(took[at].as_secs_f64() * 1e3 * speed);
                }
            }
            println!(
                "  {name:<24} {:>8.3} ms  {:>8.3} ms  {:>9} px  {digest:016x}  {presents}",
                best[0],
                best[1],
                pixels / frames as u64,
            );
        }
    }
    eprintln!("{slow} passes rejouées");
}
