//! Mesures chronométrées, ignorées par défaut. À lancer en optimisé :
//! `cargo test --release -p jaspe-layout --test bench -- --ignored --nocapture`
#![allow(clippy::cast_precision_loss)]

use std::hint::black_box;
use std::time::Instant;

use jaspe_geom::Fixed;
use jaspe_layout::text::TextMeasure;
use jaspe_layout::{Axis, Content, Dim, Kind, Measure, NodeId, Space, Style, Tree, Work};
use jaspe_text::{Font, Layout};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");

/// Temps processeur du fil courant (secondes), l'horloge murale à défaut.
fn thread_time() -> f64 {
    use std::sync::OnceLock;
    static START: OnceLock<Instant> = OnceLock::new();
    std::fs::read_to_string("/proc/thread-self/schedstat")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<u64>().ok())
        .map_or_else(
            || START.get_or_init(Instant::now).elapsed().as_secs_f64(),
            |ns| ns as f64 * 1e-9,
        )
}

/// Meilleur, médiane et pire de 20 échantillons de `rounds` tours (ms).
fn time(label: &str, rounds: u32, mut f: impl FnMut()) {
    f();
    let mut samples: Vec<f64> = (0..20)
        .map(|_| {
            let t = thread_time();
            for _ in 0..rounds {
                f();
            }
            (thread_time() - t) * 1e3 / f64::from(rounds)
        })
        .collect();
    samples.sort_by(f64::total_cmp);
    println!(
        "{label:<58} meilleur {:>8.3} ms, médiane {:>8.3} ms, pire {:>8.3} ms",
        samples[0], samples[10], samples[19]
    );
}

struct NoText;

impl Measure for NoText {
    fn measure(&mut self, _: u32, _: Option<Fixed>, _: &mut Work) -> (Fixed, Fixed) {
        (Fixed::ZERO, Fixed::ZERO)
    }
}

/// 10 001 nœuds : une colonne de 100 rangées de 99 feuilles, marges et
/// écarts des jetons, une feuille sur trois extensible.
fn big_tree() -> (Tree, NodeId, Vec<NodeId>) {
    let mut t = Tree::new();
    let mut col = Style::new(Kind::Stack(Axis::Vertical));
    col.gap = Space::Xs;
    col.padding = jaspe_layout::Edges::all(Space::M);
    let root = t.add(col).unwrap();
    let mut leaves = Vec::new();
    for _ in 0..100 {
        let mut row = Style::new(Kind::Stack(Axis::Horizontal));
        row.gap = Space::Xs;
        let r = t.add(row).unwrap();
        t.push_child(root, r).unwrap();
        for k in 0..99 {
            let mut s = Style::new(Kind::Leaf(Content::Fixed {
                width: Fixed::from_int(4 + k % 5),
                height: Fixed::from_int(12),
            }));
            if k % 3 == 0 {
                s.width = Dim::Fill(1);
            }
            let l = t.add(s).unwrap();
            t.push_child(r, l).unwrap();
            leaves.push(l);
        }
    }
    (t, root, leaves)
}

#[test]
#[ignore = "mesure, à lancer en --release"]
fn bench_ten_thousand_nodes() {
    let (w, h) = (Fixed::from_int(1600), Fixed::from_int(2000));
    time("10 001 nœuds, construction seule", 5, || {
        black_box(big_tree());
    });
    time("10 001 nœuds, construction et calcul complet", 5, || {
        let (mut t, root, _) = big_tree();
        black_box(t.compute(root, w, h, &mut NoText).unwrap());
    });
    let (mut t, root, leaves) = big_tree();
    t.compute(root, w, h, &mut NoText).unwrap();
    let mut flip = false;
    time(
        "10 001 nœuds, une feuille change de largeur",
        2_000,
        || {
            flip = !flip;
            let mut s = t.style(leaves[4321]).unwrap();
            s.kind = Kind::Leaf(Content::Fixed {
                width: Fixed::from_int(if flip { 30 } else { 6 }),
                height: Fixed::from_int(12),
            });
            t.set_style(leaves[4321], s).unwrap();
            black_box(t.compute(root, w, h, &mut NoText).unwrap());
        },
    );
    time("10 001 nœuds, rien n'a changé", 20_000, || {
        black_box(t.compute(root, w, h, &mut NoText).unwrap());
    });
}

#[test]
#[ignore = "mesure, à lancer en --release"]
fn bench_text_column() {
    // 200 paragraphes de français dans une colonne de 600 px.
    let fonts = [Font::parse(ATKINSON).unwrap()];
    let words = "Le texte décide de la taille des boîtes : il passe à la ligne quand la place manque, et la colonne suit. ";
    let mut texts = TextMeasure::new(&fonts);
    let mut t = Tree::new();
    let mut col = Style::new(Kind::Stack(Axis::Vertical));
    col.gap = Space::S;
    let root = t.add(col).unwrap();
    let mut first = None;
    for k in 0..200 {
        let key = texts
            .push(
                words.repeat(1 + k % 4).as_bytes(),
                jaspe_text::Style::new(14),
                Layout::new(20),
            )
            .unwrap();
        let p = t
            .add(Style::new(Kind::Leaf(Content::Measured(key))))
            .unwrap();
        t.push_child(root, p).unwrap();
        first.get_or_insert(p);
    }
    let (w, h) = (Fixed::from_int(600), Fixed::from_int(20_000));
    time("200 paragraphes, calcul complet", 3, || {
        let mut fresh = t.clone();
        fresh.mark_dirty(root).unwrap();
        for &c in fresh.children(root).unwrap().to_vec().iter() {
            fresh.mark_dirty(c).unwrap();
        }
        // Textes neufs : aucune taille gardée d'un tour à l'autre.
        let mut cold = texts.clone();
        let mut work = Work::new(fresh.default_work() + cold.work());
        black_box(
            fresh
                .compute_with(root, w, h, &mut cold, &mut work)
                .unwrap(),
        );
    });
    let mut work = Work::new(t.default_work() + texts.work());
    t.compute_with(root, w, h, &mut texts, &mut work).unwrap();
    let p = first.unwrap();
    time("200 paragraphes, un texte change", 2_000, || {
        t.mark_dirty(p).unwrap();
        let mut work = Work::new(t.default_work() + texts.work());
        black_box(t.compute_with(root, w, h, &mut texts, &mut work).unwrap());
    });
}
