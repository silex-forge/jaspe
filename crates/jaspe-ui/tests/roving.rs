//! Focus itinérant : un groupe ([`Widget::roving`]) est un seul arrêt de
//! tabulation ; ses membres se parcourent aux flèches de son axe (en
//! miroir en droite-à-gauche), Début et Fin vont aux bouts, le dernier
//! membre focalisé est retenu.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(clippy::cast_possible_truncation)]

use jaspe_geom::{Fixed, Size};
use jaspe_text::Font;
use jaspe_ui::{
    Axis, Content, Dir, DisplayList, Event, EventCx, Fonts, Group, Input, Key, Kind,
    MemoryClipboard, Mods, PaintCx, Reply, Role, Roving, Style, Ui, Widget, WidgetId,
};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");

fn fonts() -> (Vec<Font<'static>>, Vec<Font<'static>>) {
    let f = Font::parse(ATKINSON).unwrap();
    (vec![f.with_weight(400)], vec![f.with_weight(600)])
}

/// Membre focalisable ; `eats_left` consomme la flèche gauche (comme un
/// champ de saisie qui déplace son curseur).
struct Member {
    eats_left: bool,
}

impl Widget for Member {
    fn role(&self) -> Role {
        Role::Button
    }
    fn focusable(&self) -> bool {
        true
    }
    fn event(&mut self, e: &Event, _cx: &mut EventCx<'_, '_, '_>) -> Reply {
        match e {
            Event::Key(Key::Left, _) if self.eats_left => Reply::HANDLED,
            _ => Reply::IGNORED,
        }
    }
    fn paint(&mut self, _cx: &mut PaintCx<'_, '_, '_>, _out: &mut DisplayList) {}
}

/// Conteneur à focus itinérant.
struct Bar(Roving);

impl Widget for Bar {
    fn role(&self) -> Role {
        Role::ToolBar
    }
    fn roving(&self) -> Option<Roving> {
        Some(self.0)
    }
    fn paint(&mut self, _cx: &mut PaintCx<'_, '_, '_>, _out: &mut DisplayList) {}
}

fn leaf() -> Style {
    Style::new(Kind::Leaf(Content::Fixed {
        width: Fixed::from_int(30),
        height: Fixed::from_int(30),
    }))
}

fn member(ui: &mut Ui<'_, '_>, parent: WidgetId) -> WidgetId {
    ui.add(parent, leaf(), Member { eats_left: false }).unwrap()
}

/// `a`, puis un groupe de trois membres `b`, `c`, `d`, puis `e`.
struct Scene<'f> {
    ui: Ui<'f, 'static>,
    a: WidgetId,
    group: WidgetId,
    m: [WidgetId; 3],
    e: WidgetId,
}

fn scene<'f>(f: &'f (Vec<Font<'static>>, Vec<Font<'static>>), roving: Roving) -> Scene<'f> {
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut ui = Ui::new(fonts, Style::new(Kind::Stack(Axis::Horizontal))).unwrap();
    let root = ui.root();
    let a = member(&mut ui, root);
    let group = ui
        .add(root, Style::new(Kind::Stack(roving.axis)), Bar(roving))
        .unwrap();
    let m = [
        member(&mut ui, group),
        member(&mut ui, group),
        member(&mut ui, group),
    ];
    let e = member(&mut ui, root);
    let mut work = ui.default_work();
    ui.frame(Size::new(400, 200), &mut work).unwrap();
    Scene { ui, a, group, m, e }
}

fn key(ui: &mut Ui<'_, '_>, k: Key, m: Mods) -> Option<WidgetId> {
    let mut work = ui.default_work();
    ui.dispatch(
        Input::KeyDown(k, m),
        &mut MemoryClipboard::default(),
        &mut work,
    )
    .unwrap();
    ui.focused()
}

fn press(ui: &mut Ui<'_, '_>, k: Key) -> Option<WidgetId> {
    key(ui, k, Mods::NONE)
}

const ROW: Roving = Roving {
    axis: Axis::Horizontal,
    wrap: false,
};

#[test]
fn a_roving_group_is_one_tab_stop_that_remembers_its_member() {
    let f = fonts();
    let mut s = scene(&f, ROW);
    let [b, c, _] = s.m;
    assert_eq!(press(&mut s.ui, Key::Tab), Some(s.a));
    assert_eq!(press(&mut s.ui, Key::Tab), Some(b), "premier membre");
    assert_eq!(
        press(&mut s.ui, Key::Tab),
        Some(s.e),
        "le groupe est un arrêt"
    );
    assert_eq!(key(&mut s.ui, Key::Tab, Mods::SHIFT), Some(b));
    assert_eq!(press(&mut s.ui, Key::Right), Some(c));
    assert!(s.ui.state(c).unwrap().focus_visible, "anneau au clavier");
    assert_eq!(press(&mut s.ui, Key::Tab), Some(s.e));
    assert_eq!(
        key(&mut s.ui, Key::Tab, Mods::SHIFT),
        Some(c),
        "membre retenu"
    );
    assert_eq!(key(&mut s.ui, Key::Tab, Mods::SHIFT), Some(s.a));
    // Le tour complet, en boucle.
    assert_eq!(key(&mut s.ui, Key::Tab, Mods::SHIFT), Some(s.e));
    assert_eq!(press(&mut s.ui, Key::Tab), Some(s.a));
}

#[test]
fn arrows_follow_the_axis_without_wrapping_and_home_end_reach_the_ends() {
    let f = fonts();
    let mut s = scene(&f, ROW);
    let [b, c, d] = s.m;
    s.ui.set_focus(Some(b), true, &mut s.ui.default_work())
        .unwrap();
    assert_eq!(press(&mut s.ui, Key::Left), Some(b), "pas de bouclage");
    assert_eq!(press(&mut s.ui, Key::Down), Some(b), "hors de l'axe");
    assert_eq!(press(&mut s.ui, Key::Right), Some(c));
    assert_eq!(press(&mut s.ui, Key::Right), Some(d));
    assert_eq!(press(&mut s.ui, Key::Right), Some(d));
    assert_eq!(press(&mut s.ui, Key::Home), Some(b));
    assert_eq!(press(&mut s.ui, Key::End), Some(d));
    assert_eq!(press(&mut s.ui, Key::Left), Some(c));
    // Avec un modificateur, la flèche n'est pas au groupe.
    for m in [Mods::CTRL, Mods::SHIFT] {
        assert_eq!(key(&mut s.ui, Key::Right, m), Some(c), "{m:?}");
    }
    // Hors d'un groupe, les flèches ne bougent rien.
    s.ui.set_focus(Some(s.a), true, &mut s.ui.default_work())
        .unwrap();
    assert_eq!(press(&mut s.ui, Key::Right), Some(s.a));
}

#[test]
fn right_to_left_mirrors_the_arrows_and_columns_use_up_down() {
    let f = fonts();
    let mut s = scene(&f, ROW);
    let [b, c, _] = s.m;
    s.ui.set_direction(Dir::Rtl);
    s.ui.set_focus(Some(b), true, &mut s.ui.default_work())
        .unwrap();
    assert_eq!(press(&mut s.ui, Key::Left), Some(c), "gauche = suivant");
    assert_eq!(press(&mut s.ui, Key::Right), Some(b));

    let mut s = scene(
        &f,
        Roving {
            axis: Axis::Vertical,
            wrap: true,
        },
    );
    let [b, c, d] = s.m;
    s.ui.set_focus(Some(b), true, &mut s.ui.default_work())
        .unwrap();
    assert_eq!(press(&mut s.ui, Key::Right), Some(b), "hors de l'axe");
    assert_eq!(press(&mut s.ui, Key::Down), Some(c));
    assert_eq!(press(&mut s.ui, Key::Up), Some(b));
    assert_eq!(press(&mut s.ui, Key::Up), Some(d), "bouclage");
    assert_eq!(press(&mut s.ui, Key::Down), Some(b), "bouclage");
}

#[test]
fn inactive_members_are_skipped_and_a_lost_member_falls_back_to_the_first() {
    let f = fonts();
    let mut s = scene(&f, ROW);
    let [b, c, d] = s.m;
    s.ui.set_disabled(c, true).unwrap();
    s.ui.set_focus(Some(b), true, &mut s.ui.default_work())
        .unwrap();
    assert_eq!(
        press(&mut s.ui, Key::Right),
        Some(d),
        "membre inactif sauté"
    );
    s.ui.set_disabled(c, false).unwrap();
    assert_eq!(press(&mut s.ui, Key::Left), Some(c));
    // Le membre retenu devient inactif : l'arrêt revient au premier.
    s.ui.set_focus(Some(s.a), true, &mut s.ui.default_work())
        .unwrap();
    s.ui.set_disabled(c, true).unwrap();
    assert_eq!(press(&mut s.ui, Key::Tab), Some(b));
    // Retiré : de même (son indice peut resservir à un autre widget).
    assert_eq!(press(&mut s.ui, Key::End), Some(d));
    s.ui.set_focus(Some(s.e), true, &mut s.ui.default_work())
        .unwrap();
    s.ui.remove(d).unwrap();
    let root = s.ui.root();
    let stranger = member(&mut s.ui, root);
    let mut work = s.ui.default_work();
    s.ui.frame(Size::new(400, 200), &mut work).unwrap();
    assert_eq!(key(&mut s.ui, Key::Tab, Mods::SHIFT), Some(b));
    // Groupe entièrement inactif : il n'est plus un arrêt.
    s.ui.set_focus(Some(s.a), true, &mut s.ui.default_work())
        .unwrap();
    s.ui.set_disabled(s.group, true).unwrap();
    assert_eq!(press(&mut s.ui, Key::Tab), Some(s.e));
    assert_eq!(press(&mut s.ui, Key::Tab), Some(stranger));
    assert_eq!(press(&mut s.ui, Key::Tab), Some(s.a));
}

#[test]
fn a_member_that_handles_an_arrow_keeps_it() {
    let f = fonts();
    let mut s = scene(&f, ROW);
    let [b, _, _] = s.m;
    let eater =
        s.ui.add(s.group, leaf(), Member { eats_left: true })
            .unwrap();
    let mut work = s.ui.default_work();
    s.ui.frame(Size::new(400, 200), &mut work).unwrap();
    s.ui.set_focus(Some(eater), true, &mut s.ui.default_work())
        .unwrap();
    assert_eq!(press(&mut s.ui, Key::Left), Some(eater), "flèche consommée");
    assert_eq!(press(&mut s.ui, Key::Home), Some(b));
}

#[test]
fn a_pointer_focus_is_remembered_and_nested_groups_are_separate() {
    let f = fonts();
    let mut s = scene(&f, ROW);
    let [b, c, d] = s.m;
    // Groupe imbriqué en colonne après `d` : ses membres ne sont pas ceux
    // du groupe extérieur.
    let inner =
        s.ui.add(
            s.group,
            Style::new(Kind::Stack(Axis::Vertical)),
            Bar(Roving {
                axis: Axis::Vertical,
                wrap: false,
            }),
        )
        .unwrap();
    let x = member(&mut s.ui, inner);
    let y = member(&mut s.ui, inner);
    let plain = s.ui.add(s.group, leaf(), Group::default()).unwrap();
    let _ = plain;
    let mut work = s.ui.default_work();
    s.ui.frame(Size::new(400, 200), &mut work).unwrap();
    // Focus posé sans clavier (pointeur) : retenu de même.
    s.ui.set_focus(Some(c), false, &mut s.ui.default_work())
        .unwrap();
    assert_eq!(
        press(&mut s.ui, Key::Tab),
        Some(x),
        "le groupe intérieur est un arrêt"
    );
    assert_eq!(
        press(&mut s.ui, Key::Right),
        Some(x),
        "hors de l'axe intérieur"
    );
    assert_eq!(press(&mut s.ui, Key::Down), Some(y));
    assert_eq!(press(&mut s.ui, Key::Tab), Some(s.e));
    assert_eq!(key(&mut s.ui, Key::Tab, Mods::SHIFT), Some(y));
    assert_eq!(key(&mut s.ui, Key::Tab, Mods::SHIFT), Some(c));
    assert_eq!(
        press(&mut s.ui, Key::End),
        Some(d),
        "le dernier membre direct"
    );
    let _ = b;
}
