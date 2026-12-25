//! Mise en page : cas précis, propriétés sur des arbres tirés au hasard,
//! calcul incrémental prouvé par compteurs, bornes, texte mesuré.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use std::collections::HashMap;

use jaspe_geom::{Fixed, Rect};
use jaspe_layout::{
    Align, Axis, Content, Dim, Dir, Edges, Frame, Justify, Kind, LayoutError, MAX_DEPTH, MAX_NODES,
    Measure, NodeId, Shed, Space, Stats, Style, Tree, Work,
};
use jaspe_testkit::Rng;

fn px(v: i32) -> Fixed {
    Fixed::from_int(v)
}

/// Mesure de test : clé → (largeur, hauteur) fixes, ou texte simulé
/// (clé ≥ 1000 : `clé − 1000` caractères de 8 px, coupés à la largeur,
/// 16 px par ligne). Compte ses appels.
#[derive(Default, Clone)]
struct Sizes {
    fixed: HashMap<u32, (i32, i32)>,
    calls: u32,
}

impl Measure for Sizes {
    fn measure(&mut self, key: u32, max_width: Option<Fixed>, work: &mut Work) -> (Fixed, Fixed) {
        self.calls += 1;
        work.spend(1);
        if key >= 1000 {
            let n = (key - 1000) as i32;
            let per_line = max_width.map_or(n.max(1), |w| (w.floor() / 8).max(1));
            let lines = if n == 0 {
                1
            } else {
                (n + per_line - 1) / per_line
            };
            return (px(n.min(per_line) * 8), px(lines * 16));
        }
        let (w, h) = self.fixed.get(&key).copied().unwrap_or((0, 0));
        (px(w), px(h))
    }
}

fn leaf(w: i32, h: i32) -> Style {
    Style::new(Kind::Leaf(Content::Fixed {
        width: px(w),
        height: px(h),
    }))
}

fn stack(axis: Axis) -> Style {
    Style::new(Kind::Stack(axis))
}

fn build(t: &mut Tree, parent: NodeId, styles: &[Style]) -> Vec<NodeId> {
    styles
        .iter()
        .map(|&s| {
            let id = t.add(s).unwrap();
            t.push_child(parent, id).unwrap();
            id
        })
        .collect()
}

fn f(x: i32, y: i32, w: i32, h: i32) -> Frame {
    Frame {
        x: px(x),
        y: px(y),
        width: px(w),
        height: px(h),
    }
}

fn compute(t: &mut Tree, root: NodeId, w: i32, h: i32, m: &mut Sizes) -> Stats {
    t.compute(root, px(w), px(h), m).unwrap()
}

// ------------------------------------------------------------ cas précis

#[test]
fn column_places_children_with_token_padding_and_gap() {
    let mut t = Tree::new();
    let mut s = stack(Axis::Vertical);
    s.padding = Edges::all(Space::L);
    s.gap = Space::S;
    s.align = Align::Start;
    let root = t.add(s).unwrap();
    let k = build(&mut t, root, &[leaf(40, 20), leaf(60, 10), leaf(10, 30)]);
    compute(&mut t, root, 200, 200, &mut Sizes::default());
    assert_eq!(t.absolute(k[0]), Some(f(16, 16, 40, 20)));
    assert_eq!(t.absolute(k[1]), Some(f(16, 44, 60, 10)));
    assert_eq!(t.absolute(k[2]), Some(f(16, 62, 10, 30)));
    assert_eq!(t.viewport(root), Some(f(16, 16, 168, 168)));
    assert_eq!(t.overflows(root), Some(false));
}

#[test]
fn row_shares_free_space_between_fill_children_by_weight() {
    let mut t = Tree::new();
    let root = t.add(stack(Axis::Horizontal)).unwrap();
    let mut a = leaf(0, 10);
    a.width = Dim::Fill(1);
    let mut b = leaf(0, 10);
    b.width = Dim::Fill(3);
    let mut c = leaf(20, 10);
    c.width = Dim::Px(px(20));
    let k = build(&mut t, root, &[a, b, c]);
    compute(&mut t, root, 100, 10, &mut Sizes::default());
    assert_eq!(t.absolute(k[0]), Some(f(0, 0, 20, 10)));
    assert_eq!(t.absolute(k[1]), Some(f(20, 0, 60, 10)));
    assert_eq!(t.absolute(k[2]), Some(f(80, 0, 20, 10)));
}

#[test]
fn fill_grows_from_its_content_and_respects_its_maximum() {
    let mut t = Tree::new();
    let root = t.add(stack(Axis::Horizontal)).unwrap();
    let mut a = leaf(30, 10);
    a.width = Dim::Fill(1);
    let mut b = leaf(10, 10);
    b.width = Dim::Fill(1);
    b.max_width = px(25);
    let k = build(&mut t, root, &[a, b]);
    compute(&mut t, root, 100, 10, &mut Sizes::default());
    // b plafonne à 25 ; a prend le reste (75).
    assert_eq!(t.absolute(k[0]).unwrap().width, px(75));
    assert_eq!(t.absolute(k[1]).unwrap().width, px(25));
}

#[test]
fn too_wide_rows_shrink_in_proportion_down_to_their_minimum() {
    let mut t = Tree::new();
    let root = t.add(stack(Axis::Horizontal)).unwrap();
    let mut b = leaf(100, 10);
    b.min_width = px(80);
    let k = build(&mut t, root, &[leaf(300, 10), b]);
    compute(&mut t, root, 200, 10, &mut Sizes::default());
    // 300 et 100 pour 200 : b s'arrête à 80, a prend 120.
    assert_eq!(t.absolute(k[0]).unwrap().width, px(120));
    assert_eq!(t.absolute(k[1]).unwrap(), f(120, 0, 80, 10));
    assert_eq!(t.overflows(root), Some(false));
    // Des minimums trop grands débordent, et le disent.
    let mut s = leaf(150, 10);
    s.min_width = px(150);
    t.set_style(k[0], s).unwrap();
    compute(&mut t, root, 200, 10, &mut Sizes::default());
    assert_eq!(t.overflows(root), Some(true));
}

#[test]
fn min_and_max_clamp_intrinsic_sizes() {
    let mut t = Tree::new();
    let mut s = stack(Axis::Vertical);
    s.align = Align::Start;
    let root = t.add(s).unwrap();
    let mut small = leaf(10, 10);
    small.min_width = px(30);
    small.min_height = px(20);
    let mut big = leaf(500, 500);
    big.max_width = px(50);
    big.max_height = px(40);
    let mut both = leaf(10, 10);
    both.min_width = px(60);
    both.max_width = px(20);
    let k = build(&mut t, root, &[small, big, both]);
    compute(&mut t, root, 300, 300, &mut Sizes::default());
    assert_eq!(t.absolute(k[0]), Some(f(0, 0, 30, 20)));
    assert_eq!(t.absolute(k[1]), Some(f(0, 20, 50, 40)));
    // Le minimum l'emporte sur le maximum.
    assert_eq!(t.absolute(k[2]).unwrap().width, px(60));
}

#[test]
fn justify_and_align_place_children_along_both_axes() {
    let cases = [
        (Justify::Start, Align::Start, [(0, 0), (20, 0)]),
        (Justify::Center, Align::Center, [(30, 15), (50, 15)]),
        (Justify::End, Align::End, [(60, 30), (80, 30)]),
        (Justify::SpaceBetween, Align::Start, [(0, 0), (80, 0)]),
    ];
    for (justify, align, want) in cases {
        let mut t = Tree::new();
        let mut s = stack(Axis::Horizontal);
        s.justify = justify;
        s.align = align;
        let root = t.add(s).unwrap();
        let k = build(&mut t, root, &[leaf(20, 10), leaf(20, 10)]);
        compute(&mut t, root, 100, 40, &mut Sizes::default());
        for (id, (x, y)) in k.iter().zip(want) {
            assert_eq!(
                t.absolute(*id),
                Some(f(x, y, 20, 10)),
                "{justify:?} {align:?}"
            );
        }
    }
}

#[test]
fn stretch_fills_the_cross_axis_unless_the_size_is_fixed() {
    let mut t = Tree::new();
    let root = t.add(stack(Axis::Horizontal)).unwrap();
    let mut fixed_h = leaf(10, 10);
    fixed_h.height = Dim::Px(px(12));
    let k = build(&mut t, root, &[leaf(10, 10), fixed_h]);
    compute(&mut t, root, 100, 40, &mut Sizes::default());
    assert_eq!(t.absolute(k[0]).unwrap().height, px(40));
    assert_eq!(t.absolute(k[1]).unwrap().height, px(12));
}

#[test]
fn right_to_left_mirrors_start_and_end() {
    let mut t = Tree::new();
    let mut s = stack(Axis::Horizontal);
    s.padding = Edges {
        start: Space::L,
        end: Space::Xs,
        ..Edges::default()
    };
    let root = t.add(s).unwrap();
    let k = build(&mut t, root, &[leaf(20, 10), leaf(30, 10)]);
    compute(&mut t, root, 100, 10, &mut Sizes::default());
    assert_eq!(t.absolute(k[0]).unwrap().x, px(16));
    assert_eq!(t.absolute(k[1]).unwrap().x, px(36));
    t.set_direction(Dir::Rtl);
    // Le début est à droite : 100 − 16 − 20 = 64, puis 64 − 30 = 34.
    assert_eq!(t.absolute(k[0]).unwrap().x, px(64));
    assert_eq!(t.absolute(k[1]).unwrap().x, px(34));
    assert_eq!(t.viewport(root).unwrap().x, px(4));
}

#[test]
fn grid_fills_rows_of_equal_columns() {
    let mut t = Tree::new();
    let mut s = Style::new(Kind::Grid { columns: 3 });
    s.gap = Space::Xs;
    s.align = Align::Start;
    let root = t.add(s).unwrap();
    let k = build(
        &mut t,
        root,
        &[leaf(10, 10), leaf(10, 20), leaf(10, 10), leaf(50, 5)],
    );
    compute(&mut t, root, 100, 100, &mut Sizes::default());
    // Colonnes de (100 − 8) / 3 = 30,67 px ; rangées de 20 et 5 px.
    let col = Fixed::from_raw(px(92).raw() / 3);
    assert_eq!(t.absolute(k[0]).unwrap(), f(0, 0, 10, 10));
    assert!(t.absolute(k[1]).unwrap().x > col);
    assert_eq!(t.absolute(k[3]).unwrap().y, px(24));
    // Un enfant plus large que sa colonne y est ramené.
    assert!(t.absolute(k[3]).unwrap().width <= Fixed::from_raw(col.raw() + 1));
}

#[test]
fn overlay_stacks_children_on_the_same_box() {
    let mut t = Tree::new();
    let mut s = Style::new(Kind::Overlay);
    s.padding = Edges::all(Space::S);
    let root = t.add(s).unwrap();
    let mut centered = leaf(20, 10);
    centered.align_self = Some(Align::Center);
    let k = build(&mut t, root, &[leaf(5, 5), centered]);
    compute(&mut t, root, 100, 50, &mut Sizes::default());
    assert_eq!(t.absolute(k[0]), Some(f(8, 8, 84, 34)));
    assert_eq!(t.absolute(k[1]), Some(f(40, 20, 20, 10)));
}

#[test]
fn measured_text_wraps_to_the_width_it_is_given() {
    let mut t = Tree::new();
    let mut s = stack(Axis::Vertical);
    s.align = Align::Start;
    let root = t.add(s).unwrap();
    // 30 caractères de 8 px : 240 px sur une ligne.
    let text = t
        .add(Style::new(Kind::Leaf(Content::Measured(1030))))
        .unwrap();
    t.push_child(root, text).unwrap();
    compute(&mut t, root, 400, 400, &mut Sizes::default());
    assert_eq!(t.absolute(text), Some(f(0, 0, 240, 16)));
    // À 100 px : 12 caractères par ligne, 3 lignes.
    // La boîte prend la place offerte (100 px), le texte 96.
    compute(&mut t, root, 100, 400, &mut Sizes::default());
    assert_eq!(t.absolute(text), Some(f(0, 0, 100, 48)));
}

#[test]
fn text_in_a_row_wraps_when_the_row_is_too_narrow() {
    let mut t = Tree::new();
    let mut s = stack(Axis::Horizontal);
    s.align = Align::Start;
    let root = t.add(s).unwrap();
    let k = build(
        &mut t,
        root,
        &[
            leaf(40, 16),
            Style::new(Kind::Leaf(Content::Measured(1040))),
        ],
    );
    // 40 + 320 dans 200 : rétrécis en proportion, le texte passe à la ligne.
    compute(&mut t, root, 200, 400, &mut Sizes::default());
    let text = t.absolute(k[1]).unwrap();
    assert_eq!(
        t.absolute(k[0]).unwrap().width.saturating_add(text.width),
        px(200)
    );
    assert!(text.height > px(16), "{text:?}");
}

#[test]
fn real_paragraphs_are_measured_by_jaspe_text() {
    use jaspe_layout::text::TextMeasure;
    use jaspe_text::{Font, Layout};
    const ATKINSON: &[u8] =
        include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
    let fonts = [Font::parse(ATKINSON).unwrap()];
    let mut texts = TextMeasure::new(&fonts);
    let words = "Le texte décide de la taille : il passe à la ligne quand la place manque.";
    let key = texts
        .push(
            words.as_bytes(),
            jaspe_text::Style::new(14),
            Layout::new(20),
        )
        .unwrap();
    let mut t = Tree::new();
    let mut s = stack(Axis::Vertical);
    s.align = Align::Start;
    let root = t.add(s).unwrap();
    let p = t
        .add(Style::new(Kind::Leaf(Content::Measured(key))))
        .unwrap();
    t.push_child(root, p).unwrap();
    let mut work = Work::new(t.default_work() + texts.work());
    t.compute_with(root, px(2000), px(400), &mut texts, &mut work)
        .unwrap();
    let wide = t.absolute(p).unwrap();
    assert_eq!(wide.height, px(20));
    t.compute(root, px(150), px(400), &mut texts).unwrap();
    let narrow = t.absolute(p).unwrap();
    assert!(narrow.width <= px(150), "{narrow:?}");
    assert!(narrow.height >= px(60), "{narrow:?}");
    // Le texte change : la feuille salie est remesurée.
    assert!(texts.set_text(key, b"Court."));
    t.mark_dirty(p).unwrap();
    t.compute(root, px(150), px(400), &mut texts).unwrap();
    assert_eq!(t.absolute(p).unwrap().height, px(20));
}

#[test]
fn text_measure_pays_in_the_same_budget() {
    use jaspe_layout::text::TextMeasure;
    use jaspe_text::{Font, Layout};
    const ATKINSON: &[u8] =
        include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
    let fonts = [Font::parse(ATKINSON).unwrap()];
    let mut texts = TextMeasure::new(&fonts);
    let long = "mot ".repeat(if cfg!(miri) { 50 } else { 2_000 });
    let key = texts
        .push(long.as_bytes(), jaspe_text::Style::new(14), Layout::new(20))
        .unwrap();
    let mut t = Tree::new();
    let mut s = stack(Axis::Vertical);
    s.align = Align::Start;
    let root = t.add(s).unwrap();
    let p = t
        .add(Style::new(Kind::Leaf(Content::Measured(key))))
        .unwrap();
    t.push_child(root, p).unwrap();
    // Un budget qui couvre les deux nœuds mais pas le texte : erreur
    // typée (sur l'hôte, le budget par défaut de l'arbre ne suffit pas non
    // plus pour 8 000 octets).
    let mut tiny = Work::new(64);
    assert_eq!(
        t.compute_with(root, px(300), px(300), &mut texts, &mut tiny),
        Err(LayoutError::Exhausted)
    );
    let mut small = Work::new(if cfg!(miri) { 64 } else { t.default_work() });
    assert_eq!(
        t.compute_with(root, px(300), px(300), &mut texts, &mut small),
        Err(LayoutError::Exhausted)
    );
    // Avec la part du texte, le calcul passe (rien de l'échec n'est gardé).
    let mut enough = Work::new(t.default_work() + texts.work());
    let st = t
        .compute_with(root, px(300), px(300), &mut texts, &mut enough)
        .unwrap();
    assert_eq!(st.arranged, 2);
    assert!(enough.spent() <= enough.limit());
    // La mesure manquée (largeur nulle) n'a pas été gardée.
    assert_eq!(t.absolute(p).unwrap().width, px(300));
}

/// Une zone défilante qui remplit la pile cède la place qui manque ; ses
/// voisins gardent leur taille, tant qu'ils tiennent à eux seuls.
#[test]
fn a_scrolling_child_gives_way_before_its_neighbours() {
    let heights = |room: i32| {
        let mut t = Tree::new();
        let root = t.add(stack(Axis::Vertical)).unwrap();
        let title = t.add(leaf(50, 30)).unwrap();
        let mut s = stack(Axis::Vertical);
        s.scroll = true;
        s.height = Dim::Fill(1);
        let panel = t.add(s).unwrap();
        let long = t.add(leaf(50, 1000)).unwrap();
        t.push_child(root, title).unwrap();
        t.push_child(root, panel).unwrap();
        t.push_child(panel, long).unwrap();
        compute(&mut t, root, 50, room, &mut Sizes::default());
        (
            t.frame(title).unwrap().height,
            t.frame(panel).unwrap().height,
        )
    };
    assert_eq!(heights(200), (px(30), px(170)));
    assert_eq!(heights(30), (px(30), px(0)));
    let (title, panel) = heights(10);
    assert!(
        title < px(30) && title.saturating_add(panel) <= px(10),
        "plus rien ne tient"
    );
}

#[test]
fn scrolling_stack_exposes_viewport_and_content() {
    let mut t = Tree::new();
    let mut s = stack(Axis::Vertical);
    s.scroll = true;
    s.padding = Edges::all(Space::Xs);
    let root = t.add(s).unwrap();
    let k = build(&mut t, root, &[leaf(10, 60), leaf(10, 60), leaf(10, 60)]);
    compute(&mut t, root, 100, 108, &mut Sizes::default());
    assert_eq!(t.content_size(root), Some((px(92), px(180))));
    assert_eq!(t.viewport(root), Some(f(4, 4, 92, 100)));
    assert_eq!(t.absolute(k[2]).unwrap().y, px(124));
    // Défiler ne recalcule rien et borne le décalage.
    t.set_scroll(root, px(50)).unwrap();
    assert_eq!(t.absolute(k[2]).unwrap().y, px(74));
    t.set_scroll(root, px(500)).unwrap();
    assert_eq!(t.scroll(root), Some(px(80)));
    t.set_scroll(root, px(-5)).unwrap();
    assert_eq!(t.scroll(root), Some(Fixed::ZERO));
    let st = compute(&mut t, root, 100, 108, &mut Sizes::default());
    assert_eq!(st.arranged, 0);
    assert_eq!(t.overflows(root), Some(false));
}

#[test]
fn structural_errors_are_typed() {
    let mut t = Tree::new();
    let root = t.add(stack(Axis::Vertical)).unwrap();
    let l = t.add(leaf(1, 1)).unwrap();
    let other = t.add(leaf(1, 1)).unwrap();
    t.push_child(root, l).unwrap();
    assert_eq!(t.push_child(l, other), Err(LayoutError::NotAContainer));
    assert_eq!(t.push_child(root, l), Err(LayoutError::HasParent));
    let inner = t.add(stack(Axis::Vertical)).unwrap();
    t.push_child(root, inner).unwrap();
    assert_eq!(t.push_child(inner, root), Err(LayoutError::Cycle));
    let mut m = Sizes::default();
    assert_eq!(
        t.compute(inner, px(1), px(1), &mut m),
        Err(LayoutError::HasParent)
    );
    assert_eq!(
        t.set_style(root, leaf(1, 1)),
        Err(LayoutError::NotAContainer)
    );
    t.remove(inner).unwrap();
    assert_eq!(t.style(inner), Err(LayoutError::UnknownNode));
    assert_eq!(t.remove(inner), Err(LayoutError::UnknownNode));
    // Une case réutilisée ne ressuscite pas l'ancien identifiant.
    let again = t.add(leaf(2, 2)).unwrap();
    assert_eq!(t.style(inner), Err(LayoutError::UnknownNode));
    assert!(t.style(again).is_ok());
    assert_eq!(t.len(), 4);
}

#[test]
fn depth_is_capped() {
    let mut t = Tree::new();
    let root = t.add(stack(Axis::Vertical)).unwrap();
    let mut last = root;
    for _ in 1..MAX_DEPTH {
        let n = t.add(stack(Axis::Vertical)).unwrap();
        t.push_child(last, n).unwrap();
        last = n;
    }
    let extra = t.add(leaf(1, 1)).unwrap();
    assert_eq!(t.push_child(last, extra), Err(LayoutError::TooDeep));
    // Un sous-arbre de deux niveaux ne passe pas non plus à l'avant-dernier.
    let sub = t.add(stack(Axis::Vertical)).unwrap();
    let below = t.add(leaf(1, 1)).unwrap();
    t.push_child(sub, below).unwrap();
    let parent = t.parent(last).unwrap().unwrap();
    assert_eq!(t.push_child(parent, sub), Err(LayoutError::TooDeep));
    compute(&mut t, root, 100, 100, &mut Sizes::default());
}

#[test]
#[cfg_attr(
    miri,
    ignore = "65 536 ajouts : 142 s sous Miri ; sous Miri, a_node_quota_caps_the_tree (même contrôle)"
)]
fn node_count_is_capped() {
    let mut t = Tree::new();
    assert_eq!(t.max_nodes(), MAX_NODES);
    for _ in 0..MAX_NODES {
        t.add(leaf(1, 1)).unwrap();
    }
    assert_eq!(t.add(leaf(1, 1)), Err(LayoutError::TooManyNodes));
}

/// Quota d'un arbre (application confinée) : `max` nœuds vivants, un
/// retrait rend une place ; jamais plus que [`MAX_NODES`].
#[test]
fn a_node_quota_caps_the_tree() {
    let mut t = Tree::with_max_nodes(64);
    assert_eq!(t.max_nodes(), 64);
    let ids: Vec<_> = (0..64).map(|_| t.add(leaf(1, 1)).unwrap()).collect();
    assert_eq!(t.add(leaf(1, 1)), Err(LayoutError::TooManyNodes));
    t.remove(ids[10]).unwrap();
    t.add(leaf(1, 1)).unwrap();
    assert_eq!(t.add(leaf(1, 1)), Err(LayoutError::TooManyNodes));
    assert_eq!(Tree::with_max_nodes(usize::MAX).max_nodes(), MAX_NODES);
    assert_eq!(
        Tree::with_max_nodes(0).add(leaf(1, 1)),
        Err(LayoutError::TooManyNodes)
    );
}

#[test]
fn tree_is_shared_between_threads() {
    fn check<T: Send + Sync>() {}
    check::<Tree>();
    let handles: Vec<_> = (0..2)
        .map(|i| {
            std::thread::spawn(move || {
                let mut t = Tree::new();
                let root = t.add(stack(Axis::Vertical)).unwrap();
                let k = build(&mut t, root, &[leaf(10, 10 + i)]);
                compute(&mut t, root, 50, 50, &mut Sizes::default());
                t.absolute(k[0]).unwrap().height
            })
        })
        .collect();
    let h: Vec<Fixed> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(h, [px(10), px(11)]);
}

// ------------------------------------------------------------ propriétés

/// Arbre tiré au hasard : (arbre, racine, mesure). `flexible` : ni taille
/// fixe, ni minimum, ni grille, ni défilement (tout peut tenir).
fn random_tree(rng: &mut Rng, max_nodes: usize, flexible: bool) -> (Tree, NodeId, Sizes) {
    let mut t = Tree::new();
    let mut sizes = Sizes::default();
    let root = t.add(random_container(rng, flexible)).unwrap();
    let mut containers = vec![(root, 1usize)];
    for _ in 0..max_nodes {
        let (p, depth) = containers[rng.below(containers.len() as u64) as usize];
        let style = if depth < 6 && rng.below(3) == 0 {
            random_container(rng, flexible)
        } else {
            random_leaf(rng, &mut sizes, flexible)
        };
        let id = t.add(style).unwrap();
        t.push_child(p, id).unwrap();
        if !matches!(style.kind, Kind::Leaf(_)) {
            containers.push((id, depth + 1));
        }
    }
    (t, root, sizes)
}

fn random_space(rng: &mut Rng) -> Space {
    [
        Space::Zero,
        Space::Xs,
        Space::S,
        Space::M,
        Space::L,
        Space::Xl,
    ][rng.below(6) as usize]
}

fn random_dims(rng: &mut Rng, s: &mut Style, flexible: bool) {
    for d in [&mut s.width, &mut s.height] {
        *d = match rng.below(5) {
            0 if !flexible => Dim::Px(px(rng.range_i32(0, 120))),
            1 => Dim::Fill(rng.below(4) as u16),
            _ => Dim::Auto,
        };
    }
    if !flexible && rng.below(4) == 0 {
        s.min_width = px(rng.range_i32(0, 60));
    }
    if rng.below(4) == 0 {
        s.max_width = px(rng.range_i32(0, 200));
    }
    if !flexible && rng.below(4) == 0 {
        s.min_height = px(rng.range_i32(0, 60));
    }
    if rng.below(4) == 0 {
        s.max_height = px(rng.range_i32(0, 200));
    }
    if rng.below(3) == 0 {
        s.align_self =
            Some([Align::Start, Align::Center, Align::End, Align::Stretch][rng.below(4) as usize]);
    }
}

fn random_container(rng: &mut Rng, flexible: bool) -> Style {
    let kind = match rng.below(if flexible { 3 } else { 4 }) {
        0 => Kind::Stack(Axis::Horizontal),
        1 => Kind::Stack(Axis::Vertical),
        2 => Kind::Overlay,
        _ => Kind::Grid {
            columns: rng.below(4) as u16 + 1,
        },
    };
    let mut s = Style::new(kind);
    random_dims(rng, &mut s, flexible);
    s.padding = Edges {
        start: random_space(rng),
        end: random_space(rng),
        top: random_space(rng),
        bottom: random_space(rng),
    };
    s.gap = random_space(rng);
    s.align = [Align::Start, Align::Center, Align::End, Align::Stretch][rng.below(4) as usize];
    s.justify = [
        Justify::Start,
        Justify::Center,
        Justify::End,
        Justify::SpaceBetween,
    ][rng.below(4) as usize];
    s.scroll = !flexible && matches!(kind, Kind::Stack(_)) && rng.below(5) == 0;
    s
}

fn random_leaf(rng: &mut Rng, sizes: &mut Sizes, flexible: bool) -> Style {
    let content = match rng.below(3) {
        0 => Content::Fixed {
            width: px(rng.range_i32(0, 100)),
            height: px(rng.range_i32(0, 60)),
        },
        1 => {
            let key = rng.below(50) as u32;
            sizes
                .fixed
                .entry(key)
                .or_insert((rng.range_i32(0, 90), rng.range_i32(0, 50)));
            Content::Measured(key)
        }
        _ => Content::Measured(1000 + rng.below(60) as u32),
    };
    let mut s = Style::new(Kind::Leaf(content));
    random_dims(rng, &mut s, flexible);
    s
}

/// Tous les nœuds vivants sous `root`, en largeur.
fn nodes(t: &Tree, root: NodeId) -> Vec<NodeId> {
    let mut out = vec![root];
    let mut k = 0;
    while k < out.len() {
        out.extend_from_slice(t.children(out[k]).unwrap());
        k += 1;
    }
    out
}

fn contains(outer: Frame, inner: Frame) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.width >= Fixed::ZERO
        && inner.height >= Fixed::ZERO
        && inner.x.saturating_add(inner.width) <= outer.x.saturating_add(outer.width)
        && inner.y.saturating_add(inner.height) <= outer.y.saturating_add(outer.height)
}

fn cases(n: usize) -> usize {
    if cfg!(miri) { 3 } else { n }
}

#[test]
fn children_fit_and_stacks_do_not_overlap() {
    let mut rng = Rng::from_env(0x1A70_0F17);
    for case in 0..cases(400) {
        // Un cas sur deux sans contrainte qui puisse déborder : tout doit
        // tenir. Sinon, le débordement est permis mais signalé.
        let flexible = case % 2 == 0;
        let (mut t, root, mut m) = random_tree(&mut rng, 40, flexible);
        let (w, h) = (rng.range_i32(0, 400), rng.range_i32(0, 400));
        t.set_direction(if rng.coin() { Dir::Ltr } else { Dir::Rtl });
        let dir = t.direction();
        compute(&mut t, root, w, h, &mut m);
        assert_eq!(t.absolute(root), Some(f(0, 0, w, h)));
        for n in nodes(&t, root) {
            let style = t.style(n).unwrap();
            let kids = t.children(n).unwrap();
            if kids.is_empty() || style.scroll {
                continue;
            }
            let vp = t.viewport(n).unwrap();
            assert!(contains(t.absolute(n).unwrap(), vp));
            let frames: Vec<Frame> = kids.iter().map(|&k| t.absolute(k).unwrap()).collect();
            let fits = frames.iter().all(|fr| contains(vp, *fr));
            assert_eq!(
                !fits,
                t.overflows(n).unwrap(),
                "{style:?} {vp:?} {frames:?}"
            );
            if flexible {
                assert!(fits, "cas {case} : {style:?} {vp:?} ⊉ {frames:?}");
            }
            if let Kind::Stack(axis) = style.kind {
                // Ordre du début à la fin, sans chevauchement.
                let span = |fr: &Frame| match axis {
                    Axis::Vertical => (fr.y, fr.y.saturating_add(fr.height)),
                    Axis::Horizontal if dir == Dir::Ltr => (fr.x, fr.x.saturating_add(fr.width)),
                    Axis::Horizontal => (
                        Fixed::from_raw(-fr.x.saturating_add(fr.width).raw()),
                        Fixed::from_raw(-fr.x.raw()),
                    ),
                };
                for w in frames.windows(2) {
                    assert!(span(&w[0]).1 <= span(&w[1]).0, "{w:?}");
                }
            }
        }
    }
}

#[test]
fn right_to_left_is_the_exact_mirror() {
    let mut rng = Rng::from_env(0x0B1D_0A11);
    for _ in 0..cases(200) {
        let flexible = rng.coin();
        let (mut t, root, mut m) = random_tree(&mut rng, 40, flexible);
        let (w, h) = (rng.range_i32(0, 400), rng.range_i32(0, 400));
        compute(&mut t, root, w, h, &mut m);
        let ltr: Vec<(Frame, Option<Rect>)> = nodes(&t, root)
            .iter()
            .map(|&n| (t.absolute(n).unwrap(), t.rect(n)))
            .collect();
        t.set_direction(Dir::Rtl);
        let st = compute(&mut t, root, w, h, &mut m);
        assert_eq!(st, Stats::default(), "changer de sens ne recalcule rien");
        for (n, (l, lr)) in nodes(&t, root).into_iter().zip(ltr) {
            let r = t.absolute(n).unwrap();
            assert_eq!((r.y, r.width, r.height), (l.y, l.width, l.height));
            assert_eq!(
                r.x,
                px(w).saturating_sub(l.x.saturating_add(l.width)),
                "{n:?}"
            );
            // Au pixel : le miroir du rectangle arrondi, quand les bords
            // tombent sur des pixels entiers.
            if l.x.frac() == 0 && l.width.frac() == 0 {
                assert_eq!(
                    t.rect(n),
                    lr.map(|x| Rect::from_ltrb(w - x.x1(), x.y0(), w - x.x0(), x.y1())),
                    "{n:?} {l:?} {r:?} {lr:?} w={w}"
                );
            }
        }
    }
}

/// `place` de haut en bas (un pas par nœud, sans allocation, ce que fait
/// `jaspe-ui`) donne les cadres de `absolute`, défilements et sens
/// compris ; `viewport_at` ceux de `viewport`.
#[test]
fn placing_top_down_equals_absolute() {
    let mut rng = Rng::from_env(0x91AC_E0FF);
    for _ in 0..cases(200) {
        let flexible = rng.coin();
        let (mut t, root, mut m) = random_tree(&mut rng, 40, flexible);
        compute(
            &mut t,
            root,
            rng.range_i32(0, 400),
            rng.range_i32(0, 400),
            &mut m,
        );
        for n in nodes(&t, root) {
            t.set_scroll(n, px(rng.range_i32(-50, 400))).unwrap();
        }
        for dir in [Dir::Ltr, Dir::Rtl] {
            t.set_direction(dir);
            let mut placed: HashMap<NodeId, Frame> = HashMap::new();
            for n in nodes(&t, root) {
                let abs = match t.parent(n).unwrap() {
                    None => {
                        assert_eq!(
                            t.place_child(Frame::default(), n),
                            None,
                            "une racine n'a pas de parent"
                        );
                        t.absolute(n).unwrap()
                    }
                    Some(p) => t.place_child(placed[&p], n).unwrap(),
                };
                assert_eq!(Some(abs), t.absolute(n), "{n:?}");
                assert_eq!(t.viewport_at(abs, n), t.viewport(n));
                placed.insert(n, abs);
            }
        }
    }
}

#[test]
fn computing_twice_changes_nothing() {
    let mut rng = Rng::from_env(0x1DE4_9073);
    for _ in 0..cases(100) {
        let flexible = rng.coin();
        let (mut t, root, mut m) = random_tree(&mut rng, 60, flexible);
        let first = compute(&mut t, root, 300, 200, &mut m);
        assert_eq!(first.arranged as usize, nodes(&t, root).len());
        let before: Vec<Frame> = nodes(&t, root)
            .iter()
            .map(|&n| t.absolute(n).unwrap())
            .collect();
        let calls = m.calls;
        let again = compute(&mut t, root, 300, 200, &mut m);
        assert_eq!(again, Stats::default());
        assert_eq!(m.calls, calls);
        let after: Vec<Frame> = nodes(&t, root)
            .iter()
            .map(|&n| t.absolute(n).unwrap())
            .collect();
        assert_eq!(before, after);
    }
}

/// Copie de l'arbre par l'API publique : un calcul complet, sans cache.
fn rebuild(t: &Tree, root: NodeId) -> (Tree, Vec<NodeId>) {
    let mut fresh = Tree::new();
    fresh.set_direction(t.direction());
    let mut map: Vec<(NodeId, NodeId)> = Vec::new();
    let r = fresh.add(t.style(root).unwrap()).unwrap();
    map.push((root, r));
    let mut k = 0;
    while k < map.len() {
        let (old, new) = map[k];
        for &c in t.children(old).unwrap() {
            let n = fresh.add(t.style(c).unwrap()).unwrap();
            fresh.push_child(new, n).unwrap();
            map.push((c, n));
        }
        k += 1;
    }
    let order = map.iter().map(|m| m.1).collect();
    (fresh, order)
}

#[test]
fn incremental_equals_full_under_random_mutations() {
    let mut rng = Rng::from_env(0x14C2_E3E7);
    // Calculs à court de budget tentés, et ceux qui se sont épuisés.
    let (mut attempts, mut exhausted) = (0u32, 0u32);
    for _ in 0..cases(150) {
        let flexible = rng.coin();
        // Sous Miri, des arbres plus petits : mêmes mutations, même
        // comparaison, moins de nœuds à interpréter.
        let size = if cfg!(miri) { 16 } else { 50 };
        let (mut t, root, mut m) = random_tree(&mut rng, size, flexible);
        // Trois tailles par cas : on y revient souvent, comme une fenêtre
        // agrandie puis restaurée (relecture 3, N1).
        let sizes: [(Fixed, Fixed); 3] =
            core::array::from_fn(|_| (px(rng.range_i32(50, 400)), px(rng.range_i32(50, 400))));
        let (w, h) = sizes[0];
        t.set_direction(if rng.coin() { Dir::Ltr } else { Dir::Rtl });
        t.compute(root, w, h, &mut m).unwrap();
        for _ in 0..8 {
            let all = nodes(&t, root);
            let n = all[rng.below(all.len() as u64) as usize];
            match rng.below(6) {
                0 => {
                    // Nouveau style, de même genre (feuille ou conteneur).
                    let s = if matches!(t.style(n).unwrap().kind, Kind::Leaf(_)) {
                        random_leaf(&mut rng, &mut m, false)
                    } else {
                        random_container(&mut rng, false)
                    };
                    t.set_style(n, s).unwrap();
                }
                1 if n != root => {
                    t.remove(n).unwrap();
                }
                2 => {
                    if !matches!(t.style(n).unwrap().kind, Kind::Leaf(_)) {
                        let c = t.add(random_leaf(&mut rng, &mut m, false)).unwrap();
                        t.push_child(n, c).unwrap();
                    }
                }
                3 => {
                    // Le contenu mesuré change : ses feuilles sont salies.
                    if let Kind::Leaf(Content::Measured(key)) = t.style(n).unwrap().kind
                        && key < 1000
                    {
                        m.fixed
                            .insert(key, (rng.range_i32(0, 90), rng.range_i32(0, 50)));
                        for x in nodes(&t, root) {
                            if t.style(x).unwrap().kind == Kind::Leaf(Content::Measured(key)) {
                                t.mark_dirty(x).unwrap();
                            }
                        }
                    }
                }
                4 => {
                    t.set_scroll(n, px(rng.range_i32(-20, 300))).unwrap();
                }
                5 => {
                    // Replié ou montré, délestable ou marque de débordement.
                    let mut st = t.style(n).unwrap();
                    if rng.coin() {
                        st.collapsed = !st.collapsed;
                    } else {
                        st.shed = [Shed::Keep, Shed::Drop, Shed::Marker][rng.below(3) as usize];
                    }
                    t.set_style(n, st).unwrap();
                }
                _ => {}
            }
            // L'arbre est sale : des calculs à court de budget, à l'une des
            // tailles du cas. Le budget est tiré sous le nombre de nœuds,
            // pour qu'au moins la moitié s'épuise (compté plus bas) : un
            // calcul épuisé ne doit rien laisser de partiel, à aucune
            // taille.
            for _ in 0..rng.below(4) {
                let (aw, ah) = sizes[rng.below(3) as usize];
                let count = nodes(&t, root).len() as u64;
                let mut small = Work::new(rng.below(count * 5) + 1);
                attempts += 1;
                match t.compute_with(root, aw, ah, &mut m, &mut small) {
                    Ok(_) => {}
                    Err(LayoutError::Exhausted) => exhausted += 1,
                    Err(e) => panic!("{e:?}"),
                }
            }
            let (w, h) = sizes[rng.below(3) as usize];
            t.compute(root, w, h, &mut m).unwrap();
            let (mut full, order) = rebuild(&t, root);
            for (&old, &new) in nodes(&t, root).iter().zip(&order) {
                full.set_scroll(new, t.scroll(old).unwrap()).unwrap();
            }
            full.compute(order[0], w, h, &mut m).unwrap();
            // Les nœuds cachés par un ancêtre gardent leur dernier cadre :
            // seuls les nœuds montrés jusqu'à la racine sont comparés.
            let visible = |t: &Tree, x: NodeId| {
                let mut cur = Some(x);
                while let Some(c) = cur {
                    if t.shown(c) != Some(true) {
                        return false;
                    }
                    cur = t.parent(c).unwrap();
                }
                true
            };
            let got: Vec<(Frame, bool, bool)> = nodes(&t, root)
                .iter()
                .map(|&x| {
                    let v = visible(&t, x);
                    (
                        if v {
                            t.absolute(x).unwrap()
                        } else {
                            Frame::default()
                        },
                        v && t.overflows(x).unwrap(),
                        v,
                    )
                })
                .collect();
            let want: Vec<(Frame, bool, bool)> = order
                .iter()
                .map(|&x| {
                    let v = visible(&full, x);
                    (
                        if v {
                            full.absolute(x).unwrap()
                        } else {
                            Frame::default()
                        },
                        v && full.overflows(x).unwrap(),
                        v,
                    )
                })
                .collect();
            assert_eq!(got, want);
        }
    }
    println!("calculs à court de budget : {exhausted} épuisés sur {attempts}");
    assert!(
        cfg!(miri) || (attempts >= 1000 && exhausted * 2 >= attempts),
        "la propriété doit s'épuiser souvent : {exhausted} sur {attempts}"
    );
}

/// Relecture 3, N1 : un nœud propre placé à une taille, replacé à une autre
/// par un calcul qui s'épuise après avoir écrit les cadres de ses enfants,
/// puis remis à la première taille, gardait les cadres de l'autre. À tous
/// les budgets : le calcul complet qui suit donne l'arbre neuf.
#[test]
fn exhausted_at_another_size_then_back_leaves_no_stale_frame() {
    let build = || {
        let mut t = Tree::new();
        let mut root = Style::new(Kind::Overlay);
        root.align = Align::End;
        root.max_width = px(116);
        root.min_height = px(45);
        root.padding = Edges {
            start: Space::Xl,
            end: Space::S,
            top: Space::M,
            bottom: Space::M,
        };
        let r = t.add(root).unwrap();
        let mut row = stack(Axis::Horizontal);
        row.height = Dim::Px(px(21));
        row.min_width = px(11);
        row.justify = Justify::SpaceBetween;
        row.gap = Space::Xs;
        row.padding = Edges {
            start: Space::Xs,
            end: Space::S,
            top: Space::Xs,
            bottom: Space::S,
        };
        let mut fill = leaf(96, 55);
        fill.height = Dim::Fill(3);
        fill.max_width = px(96);
        fill.max_height = px(172);
        fill.align_self = Some(Align::Stretch);
        let kids = build(&mut t, r, &[row, fill]);
        (t, r, kids)
    };
    let mut m = Sizes::default();
    let (mut fresh, fr, fkids) = build();
    compute(&mut fresh, fr, 300, 200, &mut m);
    let want: Vec<Frame> = fkids.iter().map(|&k| fresh.absolute(k).unwrap()).collect();
    let mut exhausted = 0;
    // Sous Miri, les douze premiers budgets : ceux qui s'épuisent.
    for budget in 1..=if cfg!(miri) { 12u64 } else { 64 } {
        let (mut t, r, kids) = build();
        compute(&mut t, r, 300, 200, &mut m);
        let mut small = Work::new(budget);
        match t.compute_with(r, px(98), px(297), &mut m, &mut small) {
            Ok(_) => {}
            Err(LayoutError::Exhausted) => exhausted += 1,
            Err(e) => panic!("{e:?}"),
        }
        compute(&mut t, r, 300, 200, &mut m);
        let got: Vec<Frame> = kids.iter().map(|&k| t.absolute(k).unwrap()).collect();
        assert_eq!(got, want, "budget {budget}");
    }
    assert!(exhausted >= 2, "{exhausted} budgets épuisés seulement");
}

/// Relecture 3, S1 : le même défaut sans changer la taille de la fenêtre.
/// Un voisin mesuré grandit (le conteneur d'à côté rétrécit), un calcul
/// s'épuise après avoir écrit des cadres dans ce conteneur, puis le voisin
/// reprend sa valeur : le conteneur retrouve une taille déjà placée. À
/// tous les budgets, le calcul complet qui suit donne l'arbre neuf.
#[test]
fn exhausted_inside_the_tree_then_back_leaves_no_stale_frame() {
    let build = || {
        let mut t = Tree::new();
        t.set_direction(Dir::Rtl);
        let r = t.add(stack(Axis::Horizontal)).unwrap();
        let neighbour = Style::new(Kind::Leaf(Content::Measured(1)));
        let mut c = stack(Axis::Horizontal);
        c.width = Dim::Fill(1);
        let top = build(&mut t, r, &[neighbour, c]);
        let mut d = stack(Axis::Horizontal);
        d.width = Dim::Fill(1);
        let inner = build(&mut t, top[1], &[leaf(20, 10), d]);
        let last = build(&mut t, inner[1], &[leaf(5, 5)]);
        (t, r, vec![top[0], top[1], inner[0], inner[1], last[0]])
    };
    let mut m = Sizes::default();
    m.fixed.insert(1, (50, 10));
    let (mut fresh, fr, fids) = build();
    compute(&mut fresh, fr, 300, 200, &mut m);
    let want: Vec<Frame> = fids.iter().map(|&k| fresh.absolute(k).unwrap()).collect();
    let mut exhausted = 0;
    // Sous Miri, les douze premiers budgets : ceux qui s'épuisent.
    for budget in 1..=if cfg!(miri) { 12u64 } else { 64 } {
        let (mut t, r, ids) = build();
        m.fixed.insert(1, (50, 10));
        compute(&mut t, r, 300, 200, &mut m);
        m.fixed.insert(1, (120, 10));
        t.mark_dirty(ids[0]).unwrap();
        let mut small = Work::new(budget);
        match t.compute_with(r, px(300), px(200), &mut m, &mut small) {
            Ok(_) => {}
            Err(LayoutError::Exhausted) => exhausted += 1,
            Err(e) => panic!("{e:?}"),
        }
        m.fixed.insert(1, (50, 10));
        t.mark_dirty(ids[0]).unwrap();
        compute(&mut t, r, 300, 200, &mut m);
        let got: Vec<Frame> = ids.iter().map(|&k| t.absolute(k).unwrap()).collect();
        assert_eq!(got, want, "budget {budget}");
    }
    assert!(exhausted >= 2, "{exhausted} budgets épuisés seulement");
}

/// Une colonne de `rows` rangées de `cols` feuilles (10 001 nœuds pour
/// 100 × 99).
fn big_tree(rows: usize, cols: i32) -> (Tree, NodeId, Vec<NodeId>) {
    let mut t = Tree::new();
    let root = t.add(stack(Axis::Vertical)).unwrap();
    let mut leaves = Vec::new();
    for _ in 0..rows {
        let row = t.add(stack(Axis::Horizontal)).unwrap();
        t.push_child(root, row).unwrap();
        for k in 0..cols {
            let l = t.add(leaf(4 + k % 5, 12)).unwrap();
            t.push_child(row, l).unwrap();
            leaves.push(l);
        }
    }
    (t, root, leaves)
}

/// Sous Miri, 12 rangées de 11 feuilles (145 nœuds) : mêmes chemins (une
/// feuille changée ne refait que son chemin), même rapport de travail
/// exigé à l'échelle de l'arbre.
#[test]
fn changing_one_leaf_recomputes_only_its_path() {
    let (rows, cols) = if cfg!(miri) { (12, 11) } else { (100, 99) };
    let (mut t, root, leaves) = big_tree(rows, cols);
    let n = rows * cols as usize + rows;
    assert_eq!(t.len(), n + 1);
    let mut m = Sizes::default();
    let mut work = Work::new(t.default_work());
    let full = t
        .compute_with(root, px(1200), px(1400), &mut m, &mut work)
        .unwrap();
    assert_eq!(
        full,
        // Chaque nœud une fois ; la racine n'a ni largeur intrinsèque ni
        // hauteur à calculer (sa taille est donnée).
        Stats {
            intrinsic: n as u32,
            heights: n as u32,
            arranged: n as u32 + 1,
            measured: 0
        }
    );
    let full_work = work.spent();
    // Une feuille au milieu de l'arbre, pas la dernière de sa rangée.
    let mid = leaves.len() * 43 / 100;
    t.set_style(leaves[mid], leaf(30, 12)).unwrap();
    let mut work = Work::new(t.default_work());
    let st = t
        .compute_with(root, px(1200), px(1400), &mut m, &mut work)
        .unwrap();
    // La racine, la rangée, la feuille : leurs largeurs et hauteurs sont
    // recalculées, et eux seuls sont replacés ; les autres feuilles ont la
    // même taille et glissent sans être recalculées.
    assert_eq!(
        st,
        Stats {
            intrinsic: 2,
            heights: 2,
            arranged: 3,
            measured: 0
        }
    );
    let next = t.absolute(leaves[mid + 1]).unwrap();
    let me = t.absolute(leaves[mid]).unwrap();
    assert_eq!(next.x, me.x.saturating_add(me.width));
    // Travail : la rangée et la colonne (leurs enfants comptés), pas
    // l'arbre entier : moins d'un vingtième pour 100 × 99, d'un huitième pour
    // 12 × 11 (une rangée et la colonne y pèsent plus).
    eprintln!(
        "complet : {full_work} pas ; une feuille : {} pas",
        work.spent()
    );
    let factor = if cfg!(miri) { 8 } else { 20 };
    assert!(work.spent() * factor < full_work, "{} pas", work.spent());
}

#[test]
fn work_is_linear_in_the_number_of_nodes() {
    // Arbres de n puis 4 n nœuds (pile plate, grilles, chaînes profondes) :
    // au plus 5 fois plus de pas (la répartition d'une pile de k enfants
    // coûte k log k ; un coût quadratique en donnerait 16), et sous le
    // budget par défaut.
    for shape in 0..3 {
        let make = |n: usize| {
            let mut t = Tree::new();
            let root = t.add(stack(Axis::Vertical)).unwrap();
            match shape {
                // Une pile plate de n feuilles extensibles.
                0 => {
                    for k in 0..n {
                        let mut s = leaf(5 + (k % 7) as i32, 10);
                        s.width = Dim::Fill(1 + (k % 3) as u16);
                        s.max_width = px(9);
                        let l = t.add(s).unwrap();
                        t.push_child(root, l).unwrap();
                    }
                }
                // Des grilles de 8 colonnes.
                1 => {
                    let mut g = root;
                    for k in 0..n {
                        if k % 64 == 0 {
                            g = t.add(Style::new(Kind::Grid { columns: 8 })).unwrap();
                            t.push_child(root, g).unwrap();
                        }
                        let l = t.add(leaf(3, 3)).unwrap();
                        t.push_child(g, l).unwrap();
                    }
                }
                // Des chaînes de piles alternées, 32 de profondeur.
                _ => {
                    let mut last = root;
                    for k in 0..n {
                        let axis = if k % 2 == 0 {
                            Axis::Horizontal
                        } else {
                            Axis::Vertical
                        };
                        let mut s = stack(axis);
                        s.padding = Edges::all(Space::Xs);
                        let x = t.add(s).unwrap();
                        let parent = if k % 32 == 0 { root } else { last };
                        t.push_child(parent, x).unwrap();
                        let l = t.add(leaf(2, 2)).unwrap();
                        t.push_child(x, l).unwrap();
                        last = x;
                    }
                }
            }
            let mut work = Work::new(t.default_work());
            t.compute_with(root, px(800), px(800), &mut Sizes::default(), &mut work)
                .unwrap();
            work.spent()
        };
        let n = if cfg!(miri) { 24 } else { 2_048 };
        let (a, b) = (make(n), make(4 * n));
        eprintln!(
            "forme {shape} : {a} → {b} pas (×{:.2})",
            b as f64 / a as f64
        );
        assert!(b <= a * 5, "forme {shape} : {a} → {b}");
    }
}

#[test]
fn hostile_styles_are_bounded() {
    let mut rng = Rng::from_env(0x0405_711E);
    for _ in 0..cases(300) {
        let (mut t, root, mut m) = random_tree(&mut rng, 30, false);
        for n in nodes(&t, root) {
            let mut s = t.style(n).unwrap();
            if rng.coin() {
                s.width = Dim::Px(Fixed::from_raw(rng.hostile_i32()));
            }
            s.min_width = Fixed::from_raw(rng.hostile_i32());
            s.max_height = Fixed::from_raw(rng.hostile_i32());
            if rng.coin() {
                s.height = Dim::Fill(u16::MAX);
            }
            t.set_style(n, s).unwrap();
        }
        let (w, h) = (
            Fixed::from_raw(rng.hostile_i32()),
            Fixed::from_raw(rng.hostile_i32()),
        );
        t.set_direction(Dir::Rtl);
        t.compute(root, w, h, &mut m).unwrap();
        for n in nodes(&t, root) {
            let fr = t.absolute(n).unwrap();
            assert!(fr.width >= Fixed::ZERO && fr.height >= Fixed::ZERO);
            let _ = t.rect(n);
        }
    }
}

#[test]
fn natural_text_size_is_reused_exactly() {
    use jaspe_layout::text::TextMeasure;
    use jaspe_text::{Font, Layout};
    const ATKINSON: &[u8] =
        include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
    let fonts = [Font::parse(ATKINSON).unwrap()];
    let samples = [
        "Enregistrer",
        "Deux mots  ",
        "Première ligne\nseconde, plus longue que la première",
        "e\u{301}te\u{301} — fin. ",
        "א ב ג, puis du français",
        "",
    ];
    for text in samples {
        let mut cached = TextMeasure::new(&fonts);
        let key = cached
            .push(text.as_bytes(), jaspe_text::Style::new(14), Layout::new(20))
            .unwrap();
        let mut work = Work::new(1 << 20);
        let natural = cached.measure(key, None, &mut work);
        // Rendu sans travail à toute largeur au moins égale.
        let spent = work.spent();
        for extra in [0, 1, 500] {
            let w = natural.0.saturating_add(px(extra));
            assert_eq!(cached.measure(key, Some(w), &mut work), natural, "{text:?}");
        }
        assert_eq!(work.spent(), spent);
        // Et c'est bien la taille qu'une mesure fraîche donne à cette largeur.
        let mut fresh = TextMeasure::new(&fonts);
        let k = fresh
            .push(text.as_bytes(), jaspe_text::Style::new(14), Layout::new(20))
            .unwrap();
        assert_eq!(
            fresh.measure(k, Some(natural.0), &mut work),
            natural,
            "{text:?}"
        );
        // Plus étroit : remesuré.
        if natural.0 > px(30) {
            assert_ne!(cached.measure(key, Some(px(30)), &mut work), natural);
            assert!(work.spent() > spent);
        }
    }
}

#[test]
fn exhausted_computations_keep_nothing_partial() {
    // Budgets tirés au hasard, souvent trop petits : l'erreur est typée,
    // et le calcul suivant, avec assez de budget, donne exactement le
    // calcul complet d'une copie neuve.
    let mut rng = Rng::from_env(0xB0D6_E7ED);
    let mut exhausted = 0;
    for _ in 0..cases(200) {
        let flexible = rng.coin();
        let (mut t, root, mut m) = random_tree(&mut rng, 50, flexible);
        let (w, h) = (px(rng.range_i32(50, 400)), px(rng.range_i32(50, 400)));
        for _ in 0..3 {
            let mut small = Work::new(rng.below(t.default_work() / 64) + 1);
            match t.compute_with(root, w, h, &mut m, &mut small) {
                Err(LayoutError::Exhausted) => exhausted += 1,
                r => assert!(r.is_ok(), "{r:?}"),
            }
            // Une mutation entre deux essais, parfois.
            if rng.coin() {
                let all = nodes(&t, root);
                let n = all[rng.below(all.len() as u64) as usize];
                if !matches!(t.style(n).unwrap().kind, Kind::Leaf(_)) {
                    let c = t.add(random_leaf(&mut rng, &mut m, flexible)).unwrap();
                    t.push_child(n, c).unwrap();
                }
            }
        }
        t.compute(root, w, h, &mut m).unwrap();
        let (mut full, order) = rebuild(&t, root);
        full.compute(order[0], w, h, &mut m).unwrap();
        let got: Vec<Frame> = nodes(&t, root)
            .iter()
            .map(|&x| t.absolute(x).unwrap())
            .collect();
        let want: Vec<Frame> = order.iter().map(|&x| full.absolute(x).unwrap()).collect();
        assert_eq!(got, want);
    }
    assert!(exhausted >= cases(200) / 4, "{exhausted} échecs seulement");
}

#[test]
fn exhausted_then_changed_leaf_refreshes_every_ancestor() {
    // Relecture 2, I1 : racine (colonne alignée au début) > G > P > L. Un
    // calcul épuisé laisse en cache la largeur de G calculée sur l'ancien
    // contenu de L ; L grandit et est salie : G doit être recalculé, à
    // tous les budgets.
    let chain = || {
        let mut t = Tree::new();
        let mut rs = stack(Axis::Vertical);
        rs.align = Align::Start;
        let root = t.add(rs).unwrap();
        let g = t.add(stack(Axis::Horizontal)).unwrap();
        let p = t.add(stack(Axis::Horizontal)).unwrap();
        let l = t.add(Style::new(Kind::Leaf(Content::Measured(1)))).unwrap();
        t.push_child(root, g).unwrap();
        t.push_child(g, p).unwrap();
        t.push_child(p, l).unwrap();
        (t, root, g, l)
    };
    let mut exhausted = 0;
    for budget in 1..60u64 {
        let (mut t, root, g, l) = chain();
        let mut m = Sizes::default();
        m.fixed.insert(1, (50, 10));
        let mut small = Work::new(budget);
        if t.compute_with(root, px(400), px(400), &mut m, &mut small) != Err(LayoutError::Exhausted)
        {
            continue;
        }
        exhausted += 1;
        m.fixed.insert(1, (200, 10));
        t.mark_dirty(l).unwrap();
        t.compute(root, px(400), px(400), &mut m).unwrap();
        let (mut f, froot, fg, _) = chain();
        f.compute(froot, px(400), px(400), &mut m).unwrap();
        assert_eq!(
            t.absolute(g).unwrap(),
            f.absolute(fg).unwrap(),
            "budget {budget}"
        );
    }
    assert!(exhausted > 20, "{exhausted} budgets épuisés seulement");
}

#[test]
fn layout_work_alone_is_bounded() {
    // Sans texte : le travail propre de la mise en page s'épuise aussi.
    let (mut t, root, _) = big_tree_small();
    let mut tiny = Work::new(100);
    assert_eq!(
        t.compute_with(root, px(500), px(500), &mut Sizes::default(), &mut tiny),
        Err(LayoutError::Exhausted)
    );
    assert!(tiny.is_exhausted());
    let mut enough = Work::new(t.default_work());
    t.compute_with(root, px(500), px(500), &mut Sizes::default(), &mut enough)
        .unwrap();
}

/// 1 + 10 + 100 nœuds.
fn big_tree_small() -> (Tree, NodeId, Vec<NodeId>) {
    let mut t = Tree::new();
    let root = t.add(stack(Axis::Vertical)).unwrap();
    let mut leaves = Vec::new();
    for _ in 0..10 {
        let row = t.add(stack(Axis::Horizontal)).unwrap();
        t.push_child(root, row).unwrap();
        leaves.extend(build(&mut t, row, &[leaf(3, 3); 10]));
    }
    (t, root, leaves)
}
