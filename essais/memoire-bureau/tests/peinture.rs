//! Une fenêtre se peint pour le moteur de rendu, et la mémoire manque en
//! route : une image de bord refusée après une première, ou la bande de
//! travail. Le bureau doit vivre, montrer l'image du processeur au même tour,
//! puis rendre l'écran au moteur ; et rien de peint ne doit rester en mémoire.
#![allow(
    dead_code,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use jaspe_desktop::EngineState;

#[path = "../../../crates/jaspe-desktop/tests/common/mod.rs"]
mod common;
#[path = "../../../crates/jaspe-desktop/tests/engine/mod.rs"]
mod engine;

use common::Env;
use engine::{Bench, Orders, SMALL, assert_true_image, session};

/// Pixels d'une zone cliente de 300 × 200 que l'application n'écrit pas
/// seule : une colonne à gauche, une à droite, cinq rangées en bas. Puis la
/// bande : seize mille pixels, à une rangée près. En octets.
const SIDE: usize = 195 * 4;
const FOOT: usize = 300 * 5 * 4;
const BAND: usize = ((16 << 10) + 300) * 4;
const WATCHED: [usize; 3] = [SIDE, FOOT, BAND];

/// On regarde les blocs de ces tailles ; celui de `SIZE` est refusé après
/// `SKIP` autres.
static WATCH: AtomicBool = AtomicBool::new(false);
static SIZE: AtomicUsize = AtomicUsize::new(0);
static SKIP: AtomicUsize = AtomicUsize::new(0);
static REFUSED: AtomicUsize = AtomicUsize::new(0);
/// Rendus à zéro, et rendus avec des pixels.
static CLEAN: AtomicUsize = AtomicUsize::new(0);
static DIRTY: AtomicUsize = AtomicUsize::new(0);

struct Refusing;

#[global_allocator]
static ALLOCATOR: Refusing = Refusing;

fn watched(layout: Layout) -> bool {
    layout.align() == 4 && WATCHED.contains(&layout.size())
}

// SAFETY: délègue à `System`, ou refuse par un pointeur nul, ce que le contrat
// de `GlobalAlloc` permet ; `realloc` garde sa forme par défaut.
unsafe impl GlobalAlloc for Refusing {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !watched(layout) {
            // SAFETY: même contrat que l'appelant.
            return unsafe { System.alloc(layout) };
        }
        let size = layout.size();
        if SIZE.load(Ordering::Relaxed) == size {
            if SKIP.load(Ordering::Relaxed) == 0 {
                SIZE.store(0, Ordering::Relaxed);
                REFUSED.fetch_add(1, Ordering::Relaxed);
                return std::ptr::null_mut();
            }
            SKIP.fetch_sub(1, Ordering::Relaxed);
        }
        // À zéro, pour pouvoir être relu en entier au retour.
        // SAFETY: même contrat que l'appelant.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if watched(layout) && WATCH.load(Ordering::Relaxed) {
            // SAFETY: le bloc vit encore, a `size` octets, et `alloc` les a
            // tous initialisés.
            let dirty = (0..layout.size()).any(|i| unsafe { ptr.add(i).read_volatile() } != 0);
            let count = if dirty { &DIRTY } else { &CLEAN };
            count.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: `ptr` vient de `System` avec ce `layout`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

/// Variable qui dit au processus fils quel cas jouer.
const CHILD: &str = "ESSAI_PEINTURE";

/// Ce qui est refusé, après combien d'autres de sa taille, et si la fenêtre
/// est partagée ou copiée.
const CASES: [(&str, usize, usize, bool); 8] = [
    ("gauche, en place", SIDE, 0, true),
    ("droite après gauche, en place", SIDE, 1, true),
    ("bas après les côtés, en place", FOOT, 0, true),
    ("bande, en place", BAND, 0, true),
    ("gauche, copiée", SIDE, 0, false),
    ("droite après gauche, copiée", SIDE, 1, false),
    ("bas après les côtés, copiée", FOOT, 0, false),
    ("bande, copiée", BAND, 0, false),
];

fn play((what, size, skip, shares): (&str, usize, usize, bool)) {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = Bench::new(SMALL, 160).script(move |b, wait| match wait {
        40 => {
            assert!(b.card.shows_engine(), "avant");
            assert_eq!(b.sharing > 0, shares);
            WATCH.store(true, Ordering::Relaxed);
            SKIP.store(skip, Ordering::Relaxed);
            SIZE.store(size, Ordering::Relaxed);
            o.color.set(wait);
        }
        41 => {
            assert_eq!(REFUSED.load(Ordering::Relaxed), 1, "rien de refusé");
            assert!(!b.card.shows_engine(), "au processeur");
            assert!(b.is_current(&o), "et à jour");
        }
        100 => {
            assert!(b.card.shows_engine(), "reprise");
            o.color.set(wait);
        }
        _ => {}
    });
    if shares {
        bench.engine().sharing();
    }
    s.run(&mut bench).unwrap();
    WATCH.store(false, Ordering::Relaxed);
    assert!(bench.card.shows_engine() && bench.news.is_empty());
    assert_eq!(orders.engine.get(), EngineState::Ready);
    assert_true_image(&bench, &mut s, SMALL, what);
    let (clean, dirty) = (CLEAN.load(Ordering::Relaxed), DIRTY.load(Ordering::Relaxed));
    assert!(clean > 3, "{clean}");
    assert_eq!(dirty, 0, "rendus avec des pixels, sur {}", clean + dirty);
}

#[test]
fn a_refused_draft_or_band_is_an_image_of_the_processor() {
    if let Some(case) = std::env::var_os(CHILD) {
        let case: usize = case.to_str().unwrap().parse().unwrap();
        return play(CASES[case]);
    }
    let mut failed = Vec::new();
    for (rank, case) in CASES.iter().enumerate() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .env(CHILD, rank.to_string())
            .args([
                "--exact",
                "a_refused_draft_or_band_is_an_image_of_the_processor",
            ])
            .arg("--nocapture")
            .output()
            .unwrap();
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            let said: Vec<&str> = said.lines().filter(|l| !l.is_empty()).take(4).collect();
            failed.push(format!("{} : {}, {said:?}", case.0, out.status));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}
