//! Un recul net de la peinture se voit ici. Chaque scène est jugée seule,
//! contre sa propre borne : aucune n'est comparée à une autre, dont le recul
//! cacherait le sien. L'unité est un étalon qui ne doit rien à Jaspe
//! ([`yardstick`]), mesuré avant et après chaque essai : il suit la vitesse
//! de la machine, pas celle du code. C'est la médiane des essais qui compte,
//! pas le meilleur. En optimisé seulement (`cargo test --release`) : sans, les
//! durées ne disent rien.
//!
//! Le rapport à l'étalon dépend pourtant du processeur (caches, largeur de la
//! mémoire) : une borne calée sur une machine ne vaut pas sur une autre, et un
//! essai de temps sur une machine partagée ne décide pas d'une publication à
//! dix pour cent près. Deux bornes, donc :
//!
//! - **large**, toujours : le double de la durée de référence ([`limits`]),
//!   mesurée sur le serveur d'intégration. Elle arrête un vrai recul, pas un
//!   écart de machine ;
//! - **serrée**, avec `JASPE_MESURE_STRICTE=1` : calée sur la machine de
//!   mesure, elle seule y a un sens.
//!
//! Ce que la borne large laisse passer : sur la machine de mesure, plus rapide
//! en étalons, un Terminal qui redessine toutes ses rangées fait 3,5 étalons
//! au lieu de 1,2, sous la borne large (4,12) et au-dessus de la serrée (2,1).
//! Avant de publier un changement de la peinture, lancer la serrée.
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
    let from: Vec<u32> = (0..).take(count).collect();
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

/// Durée de référence (serveur d'intégration, 27 décembre 2026) et borne
/// serrée de la machine de mesure, en étalons.
const fn limits(scene: Scene) -> (f64, f64) {
    match scene {
        Scene::Full => (7.80, 7.0),
        Scene::Drag => (3.50, 3.0),
        Scene::List => (1.90, 1.5),
        Scene::History => (2.50, 2.3),
        Scene::Output => (2.06, 2.1),
        Scene::Launcher => (5.23, 5.7),
        Scene::Typing => (0.218, 0.18),
        Scene::Hover => (0.065, 0.06),
    }
}

/// Six fenêtres sous une septième, de même.
const MANY: (f64, f64) = (3.82, 5.0);

/// La borne à tenir ici.
fn most((reference, strict): (f64, f64)) -> f64 {
    if std::env::var_os("JASPE_MESURE_STRICTE").is_some_and(|v| v == "1") {
        strict
    } else {
        2.0 * reference
    }
}

/// La médiane des essais tient-elle sous `most` étalons ?
fn holds(name: &str, most: f64, bench: &mut Bench) -> bool {
    let ratios = (0..TRIES).map(|_| {
        let before = yardstick();
        let took = image(bench);
        took / f64::midpoint(before, yardstick())
    });
    let ratio = median(ratios.collect());
    println!("{name} : {ratio:.3} étalon (au plus {most:.3})");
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
    held &= holds("sept fenêtres superposées", most(MANY), &mut many);
    for (scene, name) in Scene::ALL {
        let most = most(limits(scene));
        held &= holds(name, most, &mut Bench::new(scene, SCREENS[0]));
    }
    assert!(held, "une scène dépasse sa borne, voir plus haut");
}
