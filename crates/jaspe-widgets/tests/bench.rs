//! Image typique : 31 widgets (6 × étiquette longue, deux boutons, case,
//! champ), 800 × 1 400. Mesure chronométrée ignorée par défaut, à lancer en
//! optimisé :
//! `cargo test --release -p jaspe-widgets --test bench -- --ignored --nocapture`
//!
//! Le garde-fou de non-régression, lui, compte le travail (pas de mise en
//! forme et de mise en page, widgets placés et dessinés) : il ne dépend pas
//! de l'horloge ni de la charge de la machine.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(clippy::cast_precision_loss, clippy::arithmetic_side_effects)]

mod common;

use std::time::Instant;

use common::{Env, send};
use jaspe_geom::{Point, Size};
use jaspe_theme::{Theme, Token, font};
use jaspe_ui::{Axis, Input, Ui, WidgetId};
use jaspe_widgets::{Button, ButtonKind, CheckBox, Label, TextField};

const LONG: &str =
    "Un libellé assez long pour passer à la ligne dans une colonne étroite de la fenêtre";
const SIZE: Size = Size::new(800, 1400);

/// Construit l'image typique ; rend le dernier bouton « Enregistrer ».
fn typical(env: &Env) -> (Ui<'_, 'static>, WidgetId) {
    typical_n(env, 6)
}

/// `reps` rangées de l'image typique.
fn typical_n(env: &Env, reps: u32) -> (Ui<'_, 'static>, WidgetId) {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let mut last = root;
    for k in 0..reps {
        Label::add(&mut ui, root, LONG, font::CORPS, Token::Texte).unwrap();
        last = Button::add(&mut ui, root, "Enregistrer", ButtonKind::Normal, false).unwrap();
        Button::add(&mut ui, root, "Annuler", ButtonKind::Primary, k % 2 == 0).unwrap();
        CheckBox::add(&mut ui, root, "Garder une copie", false).unwrap();
        TextField::add(&mut ui, root, "Nom", "Indice", "Factures 2026").unwrap();
    }
    (ui, last)
}

/// Horloge murale (secondes) : le temps processeur du fil
/// (`/proc/thread-self/schedstat`) n'avance qu'aux bascules et aux
/// battements, trop grossier pour une image de l'ordre de la milliseconde.
/// Le banc se lance sur des cœurs réservés (`lourd 8-11`).
fn thread_time() -> f64 {
    use std::sync::OnceLock;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Meilleur et médiane de `n` échantillons (µs) ; `f` rend la durée d'un
/// échantillon en secondes.
fn best_median(n: usize, mut f: impl FnMut() -> f64) -> (f64, f64) {
    let mut s: Vec<f64> = (0..n).map(|_| f() * 1e6).collect();
    s.sort_by(f64::total_cmp);
    (s[0], s[n / 2])
}

#[test]
#[ignore = "mesure chronométrée : à lancer en --release"]
fn typical_frame_cost() {
    let env = Env::new();
    let first = best_median(41, || {
        let (mut ui, _) = typical(&env);
        let mut work = ui.default_work();
        let t = thread_time();
        ui.frame(SIZE, &mut work).unwrap();
        thread_time() - t
    });
    let render = best_median(41, || {
        let (mut ui, _) = typical(&env);
        let mut work = ui.default_work();
        ui.frame(SIZE, &mut work).unwrap();
        let mut rd = env.renderer(SIZE.width, SIZE.height, Theme::Light);
        let t = thread_time();
        rd.draw(&mut ui);
        thread_time() - t
    });
    let (mut ui, last) = typical(&env);
    let mut work = ui.default_work();
    ui.frame(SIZE, &mut work).unwrap();
    let mut rd = env.renderer(SIZE.width, SIZE.height, Theme::Light);
    rd.draw(&mut ui);
    let idle = best_median(41, || {
        let mut work = ui.default_work();
        let t = thread_time();
        ui.frame(SIZE, &mut work).unwrap();
        thread_time() - t
    });
    let r = ui.rect(last).unwrap();
    let mut inside = false;
    let hover = best_median(41, || {
        inside = !inside;
        let p = if inside {
            Point::new(r.x0() + 5, r.y0() + 5)
        } else {
            Point::new(r.x0() - 4, r.y0() - 4)
        };
        let t = thread_time();
        send(&mut ui, Input::PointerMove(p));
        let mut work = ui.default_work();
        ui.frame(SIZE, &mut work).unwrap();
        rd.draw(&mut ui);
        thread_time() - t
    });
    // Redimensionnement : 240 px puis retour à 800 px, étiquettes repliées
    // et dépliées (mise en page et listes refaites, sans rendu).
    let resize = best_median(41, || {
        let t = thread_time();
        for w in [240, 800] {
            let mut work = ui.default_work();
            ui.frame(Size::new(w, 1400), &mut work).unwrap();
        }
        thread_time() - t
    });
    eprintln!(
        "redimensionnement 800 → 240 → 800 px — meilleur / médiane, µs : {:.0} / {:.0}",
        resize.0, resize.1
    );
    eprintln!(
        "image typique ({} widgets) — meilleur / médiane, µs : premier passage {:.0} / {:.0} ; \
         rendu entier {:.0} / {:.0} ; passage à vide {:.2} / {:.2} ; survol {:.1} / {:.1}",
        ui.len(),
        first.0,
        first.1,
        render.0,
        render.1,
        idle.0,
        idle.1,
        hover.0,
        hover.1
    );
}

/// Garde-fou de non-régression du premier passage, par compteurs de
/// travail : une mise en forme par texte, un cache de mise en forme par
/// graisse pour toute la fenêtre, un contour lu par glyphe distinct pour
/// l'encre, et un budget dépensé borné. Puis une fenêtre rétrécie : les
/// étiquettes repliées sont remises en page sans nouvelle mise en forme.
#[test]
fn first_pass_work_is_bounded() {
    let env = Env::new();
    // Sous Miri, une rangée de cinq widgets ; six sur l'hôte.
    let reps = if cfg!(miri) { 1 } else { 6 };
    let (mut ui, _) = typical_n(&env, reps);
    let mut work = ui.default_work();
    let st = ui.frame(SIZE, &mut work).unwrap();
    let n = 5 * reps + 1;
    assert_eq!((st.placed, st.painted), (n, n));
    let t = ui.texts();
    assert_eq!(
        t.shaped(),
        u64::from(5 * reps),
        "une mise en forme par texte"
    );
    assert_eq!(t.rewrapped(), 0);
    assert!(
        t.shaping_resets() <= 2,
        "un cache par graisse, pas par texte"
    );
    // 35 glyphes distincts dans les deux graisses (mesuré en 0.27.0).
    assert!(t.ink_outlines() <= 35, "{}", t.ink_outlines());
    // Une recherche d'englobant par glyphe distinct de chaque paragraphe :
    // 60 par rangée, contre 147 glyphes dessinés.
    assert_eq!(t.ink_lookups(), 60 * u64::from(reps));
    // 20 777 pas pour six rangées en 0.27.0, 3 477 pour une (20 022 en
    // 0.21.1, sans l'encre).
    assert!(
        work.spent() <= 3_460 * u64::from(reps) + 20,
        "{} pas",
        work.spent()
    );
    // Fenêtre étroite : les étiquettes passent à la ligne.
    let before = t.shaped() - t.rewrapped();
    let mut work = ui.default_work();
    ui.frame(Size::new(240, 1400), &mut work).unwrap();
    let t = ui.texts();
    assert!(t.rewrapped() >= u64::from(reps), "{}", t.rewrapped());
    assert_eq!(
        t.shaped() - t.rewrapped(),
        before,
        "aucune mise en forme neuve"
    );
}
