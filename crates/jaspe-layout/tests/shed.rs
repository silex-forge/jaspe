//! Nœuds repliés (`Style::collapsed`), délestage d'une pile horizontale
//! trop étroite (`Style::shed`, `Shed::Drop` et `Shed::Marker`) et racine
//! à sa taille naturelle (`Tree::compute_fit`).

use jaspe_geom::Fixed;
use jaspe_layout::{Axis, Content, Dim, Dir, Frame, Kind, Shed, Space, Style, Tree, Work};

fn px(v: i32) -> Fixed {
    Fixed::from_int(v)
}

fn leaf(w: i32, h: i32) -> Style {
    Style::new(Kind::Leaf(Content::Fixed {
        width: px(w),
        height: px(h),
    }))
}

struct NoText;

impl jaspe_layout::Measure for NoText {
    fn measure(&mut self, _: u32, _: Option<Fixed>, _: &mut Work) -> (Fixed, Fixed) {
        (Fixed::ZERO, Fixed::ZERO)
    }
}

fn frame_x(t: &Tree, id: jaspe_layout::NodeId) -> (i32, i32) {
    let f = t.frame(id).unwrap();
    (f.x.floor(), f.width.floor())
}

#[test]
fn a_collapsed_child_takes_neither_room_nor_gap() {
    let mut t = Tree::new();
    let mut row = Style::new(Kind::Stack(Axis::Horizontal));
    row.gap = Space::Xs;
    let root = t.add(row).unwrap();
    let ids: Vec<_> = [leaf(40, 20), leaf(30, 20), leaf(50, 20)]
        .into_iter()
        .map(|s| {
            let id = t.add(s).unwrap();
            t.push_child(root, id).unwrap();
            id
        })
        .collect();
    t.compute(root, px(300), px(40), &mut NoText).unwrap();
    assert_eq!(frame_x(&t, ids[2]), (78, 50));
    let mut s = t.style(ids[1]).unwrap();
    s.collapsed = true;
    t.set_style(ids[1], s).unwrap();
    t.compute(root, px(300), px(40), &mut NoText).unwrap();
    // Ni place, ni écart : le troisième suit le premier.
    assert_eq!(frame_x(&t, ids[2]), (44, 50));
    assert_eq!(t.shown(ids[1]), Some(false));
    assert_eq!(t.shown(ids[0]), Some(true));
    let f = t.frame(ids[1]).unwrap();
    assert_eq!((f.width, f.height), (Fixed::ZERO, Fixed::ZERO));
    // Taille naturelle de la pile sans lui.
    assert_eq!(t.content_size(root).unwrap().0, px(94));
    s.collapsed = false;
    t.set_style(ids[1], s).unwrap();
    t.compute(root, px(300), px(40), &mut NoText).unwrap();
    assert_eq!(frame_x(&t, ids[2]), (78, 50));
    assert_eq!(t.shown(ids[1]), Some(true));
}

/// Barre : A, B (délestables), place extensible, C (délestable), M
/// (marque de débordement), 4 px d'écart.
fn bar() -> (Tree, jaspe_layout::NodeId, Vec<jaspe_layout::NodeId>) {
    let mut t = Tree::new();
    let mut row = Style::new(Kind::Stack(Axis::Horizontal));
    row.gap = Space::Xs;
    let root = t.add(row).unwrap();
    let drop = |w| Style {
        shed: Shed::Drop,
        ..leaf(w, 32)
    };
    let space = Style {
        width: Dim::Fill(1),
        ..leaf(0, 0)
    };
    let marker = Style {
        shed: Shed::Marker,
        ..leaf(32, 32)
    };
    let ids = [drop(40), drop(40), space, drop(40), marker]
        .into_iter()
        .map(|s| {
            let id = t.add(s).unwrap();
            t.push_child(root, id).unwrap();
            id
        })
        .collect();
    (t, root, ids)
}

fn shown(t: &Tree, ids: &[jaspe_layout::NodeId]) -> Vec<bool> {
    ids.iter().map(|&i| t.shown(i).unwrap()).collect()
}

#[test]
fn a_narrow_row_sheds_from_the_end_and_shows_its_marker() {
    let (mut t, root, ids) = bar();
    // Tout tient (40 × 3 + 3 écarts = 132 ≤ 150) : la marque est repliée.
    t.compute(root, px(150), px(44), &mut NoText).unwrap();
    assert_eq!(shown(&t, &ids), [true, true, true, true, false]);
    assert_eq!(frame_x(&t, ids[3]), (110, 40));
    assert!(!t.overflows(root).unwrap());
    // 100 px : C puis B partent, la marque vient au bout.
    t.compute(root, px(100), px(44), &mut NoText).unwrap();
    assert_eq!(shown(&t, &ids), [true, false, true, false, true]);
    assert_eq!(frame_x(&t, ids[0]), (0, 40));
    assert_eq!(frame_x(&t, ids[4]), (68, 32));
    assert!(!t.overflows(root).unwrap(), "la barre ne déborde plus");
    // 124 px : seul C part.
    t.compute(root, px(124), px(44), &mut NoText).unwrap();
    assert_eq!(shown(&t, &ids), [true, true, true, false, true]);
    // Trop étroit même pour la marque seule : tout ce qui se déleste
    // part, le reste déborde.
    t.compute(root, px(20), px(44), &mut NoText).unwrap();
    assert_eq!(shown(&t, &ids), [false, false, true, false, true]);
    // De nouveau large : tout revient.
    t.compute(root, px(400), px(44), &mut NoText).unwrap();
    assert_eq!(shown(&t, &ids), [true, true, true, true, false]);
}

#[test]
fn shedding_follows_the_width_and_matches_a_fresh_tree() {
    for dir in [Dir::Ltr, Dir::Rtl] {
        let (mut t, root, ids) = bar();
        t.set_direction(dir);
        for w in [400, 100, 124, 60, 150, 99, 400] {
            t.compute(root, px(w), px(44), &mut NoText).unwrap();
            let (mut fresh, froot, fids) = bar();
            fresh.set_direction(dir);
            fresh.compute(froot, px(w), px(44), &mut NoText).unwrap();
            for (&a, &b) in ids.iter().zip(&fids) {
                assert_eq!(t.absolute(a), fresh.absolute(b), "{dir:?} à {w} px");
                assert_eq!(t.shown(a), fresh.shown(b), "{dir:?} à {w} px");
            }
        }
    }
}

#[test]
fn a_root_can_take_its_natural_size() {
    let mut t = Tree::new();
    let mut col = Style::new(Kind::Stack(Axis::Vertical));
    col.padding = jaspe_layout::Edges::all(Space::Xs);
    let root = t.add(col).unwrap();
    for s in [leaf(120, 32), leaf(80, 32)] {
        let id = t.add(s).unwrap();
        t.push_child(root, id).unwrap();
    }
    let mut work = Work::new(t.default_work());
    t.compute_fit(root, px(300), px(500), &mut NoText, &mut work)
        .unwrap();
    assert_eq!(
        t.frame(root).unwrap(),
        Frame {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            width: px(128),
            height: px(72),
        }
    );
    // Bornée par la place offerte.
    t.compute_fit(root, px(100), px(50), &mut NoText, &mut work)
        .unwrap();
    let f = t.frame(root).unwrap();
    assert_eq!((f.width, f.height), (px(100), px(50)));
}
