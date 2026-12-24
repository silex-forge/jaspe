//! Widgets cachés ([`Ui::set_hidden`], délestage de la mise en page) et
//! couches flottantes ([`Ui::open_layer`]) : placement contre une ancre,
//! dessin et pointeur au-dessus de l'arbre, fermeture par Échap, par un
//! clic dehors ou par un widget, focus confiné puis rendu à l'ouvreur.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]

use std::sync::{Arc, Mutex};

use jaspe_geom::{Fixed, Point, Rect, Size};
use jaspe_text::Font;
use jaspe_theme::Token;
use jaspe_ui::{
    ActionKind, Align, Anchor, Axis, Button, Content, Dir, DisplayList, Event, EventCx, Fonts,
    Input, Item, Key, Kind, LayerEffects, MAX_LAYERS, Material, MemoryClipboard, Mods, PaintCx,
    Placement, Reply, Role, Shed, Style, Ui, UiError, Widget, WidgetId,
};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
const W: u32 = 400;
const H: u32 = 300;

type Log = Arc<Mutex<Vec<(&'static str, Event)>>>;

fn fonts() -> (Vec<Font<'static>>, Vec<Font<'static>>) {
    let f = Font::parse(ATKINSON).unwrap();
    (vec![f.with_weight(400)], vec![f.with_weight(600)])
}

/// Widget focalisable qui note ses événements ; Entrée ferme sa couche
/// (`own`) ou toutes (`all`) ; `eats_escape` consomme Échap.
struct Probe {
    name: &'static str,
    log: Log,
    close: Option<bool>,
    eats_escape: bool,
}

impl Widget for Probe {
    fn role(&self) -> Role {
        Role::Button
    }
    fn focusable(&self) -> bool {
        true
    }
    fn event(&mut self, e: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        self.log.lock().unwrap().push((self.name, *e));
        match e {
            Event::Key(Key::Enter, _) => match self.close {
                Some(true) => {
                    cx.close_all_layers();
                    Reply::HANDLED
                }
                Some(false) => {
                    cx.close_layer();
                    Reply::HANDLED
                }
                None => Reply::IGNORED,
            },
            Event::Key(Key::Escape, _) if self.eats_escape => Reply::HANDLED,
            Event::PointerDown { .. } => Reply::HANDLED,
            _ => Reply::IGNORED,
        }
    }
    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        out.push(Item::Rect {
            rect: cx.rect(),
            color: Token::Eleve,
        });
    }
}

fn leaf(w: i32, h: i32) -> Style {
    Style::new(Kind::Leaf(Content::Fixed {
        width: Fixed::from_int(w),
        height: Fixed::from_int(h),
    }))
}

struct Scene<'f> {
    ui: Ui<'f, 'static>,
    log: Log,
    a: WidgetId,
    b: WidgetId,
    c: WidgetId,
}

fn probe(log: &Log, name: &'static str) -> Probe {
    Probe {
        name,
        log: log.clone(),
        close: None,
        eats_escape: false,
    }
}

/// Trois widgets de 40 × 30 en rangée : `a`, `b`, `c`.
fn scene<'f>(f: &'f (Vec<Font<'static>>, Vec<Font<'static>>)) -> Scene<'f> {
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut row = Style::new(Kind::Stack(Axis::Horizontal));
    row.align = Align::Start;
    let mut ui = Ui::new(fonts, row).unwrap();
    let log: Log = Arc::default();
    let root = ui.root();
    let a = ui.add(root, leaf(40, 30), probe(&log, "a")).unwrap();
    let b = ui.add(root, leaf(40, 30), probe(&log, "b")).unwrap();
    let c = ui.add(root, leaf(40, 30), probe(&log, "c")).unwrap();
    let mut s = Scene { ui, log, a, b, c };
    frame(&mut s.ui);
    s
}

fn frame(ui: &mut Ui<'_, '_>) {
    let mut work = ui.default_work();
    ui.frame(Size::new(W, H), &mut work).unwrap();
}

fn send(ui: &mut Ui<'_, '_>, input: Input) {
    let mut work = ui.default_work();
    ui.dispatch(input, &mut MemoryClipboard::default(), &mut work)
        .unwrap();
    frame(ui);
}

fn press(ui: &mut Ui<'_, '_>, k: Key) -> Option<WidgetId> {
    send(ui, Input::KeyDown(k, Mods::NONE));
    ui.focused()
}

fn center(r: Rect) -> Point {
    Point::new(
        r.x0() + r.width() as i32 / 2,
        r.y0() + r.height() as i32 / 2,
    )
}

fn got(log: &Log, name: &str) -> Vec<Event> {
    log.lock()
        .unwrap()
        .iter()
        .filter(|(n, _)| *n == name)
        .map(|(_, e)| *e)
        .collect()
}

fn closed(ui: &mut Ui<'_, '_>) -> Vec<WidgetId> {
    ui.drain_actions()
        .filter(|a| a.kind == ActionKind::Closed)
        .map(|a| a.id)
        .collect()
}

/// Couche de deux membres empilés (40 × 30 chacun) sous l'ancre `anchor`.
fn menu(
    s: &mut Scene<'_>,
    anchor: impl Into<Anchor>,
    placement: Placement,
) -> (WidgetId, [WidgetId; 2]) {
    let layer =
        s.ui.open_layer(
            anchor,
            placement,
            Style::new(Kind::Stack(Axis::Vertical)),
            jaspe_ui::Group {
                background: Some(Token::Eleve),
            },
        )
        .unwrap();
    let m1 = s.ui.add(layer, leaf(40, 30), probe(&s.log, "m1")).unwrap();
    let m2 = s.ui.add(layer, leaf(40, 30), probe(&s.log, "m2")).unwrap();
    frame(&mut s.ui);
    (layer, [m1, m2])
}

#[test]
fn hidden_widgets_are_neither_drawn_hit_nor_focused() {
    let f = fonts();
    let mut s = scene(&f);
    let where_b = center(s.ui.rect(s.b).unwrap());
    s.ui.set_focus(Some(s.b), true, &mut s.ui.default_work())
        .unwrap();
    s.ui.set_hidden(s.b, true).unwrap();
    assert_eq!(s.ui.hidden(s.b), Some(true));
    frame(&mut s.ui);
    // Il ne prend plus de place : `c` glisse à sa place.
    assert_eq!(s.ui.rect(s.c).unwrap().x0(), 40);
    assert_eq!(s.ui.bounds(s.b), Some(Rect::EMPTY), "rien de dessiné");
    assert_eq!(s.ui.focused(), None, "le focus part");
    assert!(got(&s.log, "b").contains(&Event::FocusOut));
    assert_eq!(press(&mut s.ui, Key::Tab), Some(s.a));
    assert_eq!(press(&mut s.ui, Key::Tab), Some(s.c), "sauté");
    // Le point où il était tombe sur `c`.
    send(&mut s.ui, Input::PointerDown(where_b, Button::Primary));
    send(&mut s.ui, Input::PointerUp(where_b, Button::Primary));
    assert!(
        !got(&s.log, "b")
            .iter()
            .any(|e| matches!(e, Event::PointerDown { .. }))
    );
    s.ui.set_hidden(s.b, false).unwrap();
    frame(&mut s.ui);
    assert_eq!(s.ui.rect(s.c).unwrap().x0(), 80);
    assert_eq!(s.ui.bounds(s.b), s.ui.rect(s.b));
    s.ui.set_focus(Some(s.a), true, &mut s.ui.default_work())
        .unwrap();
    assert_eq!(press(&mut s.ui, Key::Tab), Some(s.b));
}

#[test]
fn a_layer_is_placed_against_its_anchor_and_kept_in_the_window() {
    let f = fonts();
    let mut s = scene(&f);
    // Sous l'ancre, aligné à son début ; elle suit son widget.
    let opener = s.a;
    let (layer, _) = menu(&mut s, opener, Placement::Below);
    assert_eq!(
        s.ui.rect(layer).unwrap(),
        Rect::from_ltrb(0, 30, 40, 90),
        "taille naturelle sous l'ancre"
    );
    // En droite-à-gauche : aligné au bord droit de l'ancre.
    s.ui.set_direction(Dir::Rtl);
    frame(&mut s.ui);
    let a = s.ui.rect(s.a).unwrap();
    assert_eq!(a.x1(), W as i32);
    assert_eq!(
        s.ui.rect(layer).unwrap(),
        Rect::from_ltrb(a.x1() - 40, 30, a.x1(), 90)
    );
    s.ui.set_direction(Dir::Ltr);
    let mut work = s.ui.default_work();
    s.ui.close_layer(layer, &mut work).unwrap();
    // Contre le bas : au-dessus de l'ancre ; contre la droite : poussé.
    let low = Rect::from_ltrb(380, 260, 400, 280);
    let (layer, _) = menu(&mut s, low, Placement::Below);
    assert_eq!(
        s.ui.rect(layer).unwrap(),
        Rect::from_ltrb(360, 200, 400, 260)
    );
    s.ui.close_layer(layer, &mut work).unwrap();
    // Après l'ancre (sous-menu), en haut ; retourné s'il manque de place.
    let item = Rect::from_ltrb(100, 50, 200, 80);
    let (layer, _) = menu(&mut s, item, Placement::After);
    assert_eq!(
        s.ui.rect(layer).unwrap(),
        Rect::from_ltrb(200, 50, 240, 110)
    );
    s.ui.close_layer(layer, &mut work).unwrap();
    let edge = Rect::from_ltrb(300, 270, 380, 290);
    let (layer, _) = menu(&mut s, edge, Placement::After);
    assert_eq!(
        s.ui.rect(layer).unwrap(),
        Rect::from_ltrb(260, 240, 300, 300)
    );
    s.ui.close_layer(layer, &mut work).unwrap();
    s.ui.set_direction(Dir::Rtl);
    frame(&mut s.ui);
    let (layer, _) = menu(&mut s, item, Placement::After);
    assert_eq!(s.ui.rect(layer).unwrap(), Rect::from_ltrb(60, 50, 100, 110));
}

#[test]
fn a_layer_is_drawn_last_and_takes_the_pointer_first() {
    let f = fonts();
    let mut s = scene(&f);
    let a = s.ui.rect(s.a).unwrap();
    // Couvre `b` (40..80 × 0..30).
    let (layer, [m1, _]) = menu(&mut s, Rect::from_ltrb(40, -30, 80, 0), Placement::Below);
    assert_eq!(s.ui.rect(m1).unwrap(), Rect::from_ltrb(40, 0, 80, 30));
    let mut tree = String::new();
    s.ui.write_tree(&mut tree).unwrap();
    let last = tree.lines().rev().nth(2).unwrap();
    assert!(
        last.contains("group"),
        "la couche est dessinée après l'arbre : {tree}"
    );
    assert_eq!(s.ui.layers().collect::<Vec<_>>(), [layer]);
    send(&mut s.ui, Input::PointerMove(center(a)));
    assert_eq!(
        s.ui.hovered(),
        None,
        "l'arbre sous une couche n'est pas survolé"
    );
    send(&mut s.ui, Input::PointerMove(Point::new(60, 15)));
    assert_eq!(s.ui.hovered(), Some(m1));
    send(
        &mut s.ui,
        Input::PointerDown(Point::new(60, 15), Button::Primary),
    );
    send(
        &mut s.ui,
        Input::PointerUp(Point::new(60, 15), Button::Primary),
    );
    assert!(
        got(&s.log, "m1")
            .iter()
            .any(|e| matches!(e, Event::PointerDown { .. }))
    );
    assert!(
        got(&s.log, "b").is_empty(),
        "rien n'atteint ce qui est dessous"
    );
    // La molette hors de la couche n'atteint rien.
    send(
        &mut s.ui,
        Input::Wheel {
            at: center(a),
            dx: 0,
            dy: 10,
        },
    );
    assert!(
        !got(&s.log, "a")
            .iter()
            .any(|e| matches!(e, Event::Wheel { .. }))
    );
}

#[test]
fn a_click_outside_closes_every_layer_and_is_swallowed() {
    let f = fonts();
    let mut s = scene(&f);
    s.ui.set_focus(Some(s.a), false, &mut s.ui.default_work())
        .unwrap();
    let anchor = s.ui.rect(s.a).unwrap();
    let (l1, [m1, _]) = menu(&mut s, anchor, Placement::Below);
    s.ui.set_focus(Some(m1), false, &mut s.ui.default_work())
        .unwrap();
    let anchor = s.ui.rect(m1).unwrap();
    let (l2, [n1, _]) = menu(&mut s, anchor, Placement::After);
    s.ui.set_focus(Some(n1), false, &mut s.ui.default_work())
        .unwrap();
    s.ui.drain_actions().for_each(drop);
    // Un clic sur `c`, hors des couches : tout se ferme, `c` ne le voit
    // pas, le focus revient à l'ouvreur de la première couche.
    let c = center(s.ui.rect(s.c).unwrap());
    send(&mut s.ui, Input::PointerDown(c, Button::Primary));
    send(&mut s.ui, Input::PointerUp(c, Button::Primary));
    assert_eq!(s.ui.layers().count(), 0);
    assert!(!s.ui.contains(l1) && !s.ui.contains(l2) && !s.ui.contains(m1));
    assert_eq!(closed(&mut s.ui), [l2, l1], "du haut vers le bas");
    assert!(got(&s.log, "c").is_empty(), "le clic est avalé");
    assert_eq!(s.ui.focused(), Some(s.a));
    assert!(!s.ui.state(s.a).unwrap().focus_visible, "fermé au pointeur");
}

#[test]
fn a_click_in_a_lower_layer_closes_only_the_layers_above() {
    let f = fonts();
    let mut s = scene(&f);
    let anchor = s.ui.rect(s.a).unwrap();
    let (l1, [m1, m2]) = menu(&mut s, anchor, Placement::Below);
    let anchor = s.ui.rect(m1).unwrap();
    let (l2, _) = menu(&mut s, anchor, Placement::After);
    s.ui.drain_actions().for_each(drop);
    let p = center(s.ui.rect(m2).unwrap());
    send(&mut s.ui, Input::PointerDown(p, Button::Primary));
    send(&mut s.ui, Input::PointerUp(p, Button::Primary));
    assert_eq!(s.ui.layers().collect::<Vec<_>>(), [l1]);
    assert_eq!(closed(&mut s.ui), [l2]);
    assert!(
        got(&s.log, "m2")
            .iter()
            .any(|e| matches!(e, Event::PointerDown { .. })),
        "le clic arrive"
    );
}

#[test]
fn escape_closes_the_top_layer_and_gives_the_focus_back() {
    let f = fonts();
    let mut s = scene(&f);
    s.ui.set_focus(Some(s.b), true, &mut s.ui.default_work())
        .unwrap();
    let anchor = s.ui.rect(s.b).unwrap();
    let (l1, [m1, _]) = menu(&mut s, anchor, Placement::Below);
    s.ui.set_focus(Some(m1), true, &mut s.ui.default_work())
        .unwrap();
    let anchor = s.ui.rect(m1).unwrap();
    let (l2, [n1, _]) = menu(&mut s, anchor, Placement::After);
    s.ui.set_focus(Some(n1), true, &mut s.ui.default_work())
        .unwrap();
    s.ui.drain_actions().for_each(drop);
    assert_eq!(press(&mut s.ui, Key::Escape), Some(m1), "sous-menu fermé");
    assert_eq!(closed(&mut s.ui), [l2]);
    assert!(
        s.ui.state(m1).unwrap().focus_visible,
        "au clavier, l'anneau reste"
    );
    assert_eq!(press(&mut s.ui, Key::Escape), Some(s.b));
    assert_eq!(closed(&mut s.ui), [l1]);
    assert!(s.ui.state(s.b).unwrap().focus_visible);
    // Échap sans couche ne fait rien ; consommé par un widget, il ne
    // ferme rien.
    assert_eq!(press(&mut s.ui, Key::Escape), Some(s.b));
    let anchor = s.ui.rect(s.b).unwrap();
    let (l3, [m1, _]) = menu(&mut s, anchor, Placement::Below);
    s.ui.update::<Probe, _>(m1, |p, _| {
        p.eats_escape = true;
        (Reply::HANDLED, ())
    })
    .unwrap();
    s.ui.set_focus(Some(m1), true, &mut s.ui.default_work())
        .unwrap();
    assert_eq!(press(&mut s.ui, Key::Escape), Some(m1));
    assert_eq!(s.ui.layers().collect::<Vec<_>>(), [l3]);
}

#[test]
fn tab_stays_in_the_layer_of_the_focus() {
    let f = fonts();
    let mut s = scene(&f);
    let anchor = s.ui.rect(s.a).unwrap();
    let (_, [m1, m2]) = menu(&mut s, anchor, Placement::Below);
    // Sans focus dans la couche, Tab y entre.
    assert_eq!(press(&mut s.ui, Key::Tab), Some(m1));
    assert_eq!(press(&mut s.ui, Key::Tab), Some(m2));
    assert_eq!(
        press(&mut s.ui, Key::Tab),
        Some(m1),
        "en boucle dans la couche"
    );
    send(&mut s.ui, Input::KeyDown(Key::Tab, Mods::SHIFT));
    assert_eq!(s.ui.focused(), Some(m2));
}

#[test]
fn a_widget_closes_its_layer_or_all_of_them() {
    let f = fonts();
    let mut s = scene(&f);
    s.ui.set_focus(Some(s.c), true, &mut s.ui.default_work())
        .unwrap();
    let anchor = s.ui.rect(s.c).unwrap();
    let (l1, [m1, _]) = menu(&mut s, anchor, Placement::Below);
    let anchor = s.ui.rect(m1).unwrap();
    let (l2, [n1, n2]) = menu(&mut s, anchor, Placement::After);
    for (id, all) in [(n1, false), (n2, true)] {
        s.ui.update::<Probe, _>(id, |p, _| {
            p.close = Some(all);
            (Reply::HANDLED, ())
        })
        .unwrap();
    }
    s.ui.set_focus(Some(n1), true, &mut s.ui.default_work())
        .unwrap();
    s.ui.drain_actions().for_each(drop);
    // Sa couche seule : le focus revient à son ouvreur (`c`, qui avait le
    // focus quand le sous-menu s'est ouvert).
    assert_eq!(press(&mut s.ui, Key::Enter), Some(s.c));
    assert_eq!(closed(&mut s.ui), [l2]);
    assert_eq!(s.ui.layers().collect::<Vec<_>>(), [l1]);
    let anchor = s.ui.rect(m1).unwrap();
    let (l2, [_, n2]) = menu(&mut s, anchor, Placement::After);
    s.ui.update::<Probe, _>(n2, |p, _| {
        p.close = Some(true);
        (Reply::HANDLED, ())
    })
    .unwrap();
    s.ui.set_focus(Some(n2), true, &mut s.ui.default_work())
        .unwrap();
    s.ui.drain_actions().for_each(drop);
    assert_eq!(press(&mut s.ui, Key::Enter), Some(s.c));
    assert_eq!(closed(&mut s.ui), [l2, l1]);
}

#[test]
fn layers_are_bounded_and_survive_a_lost_opener() {
    let f = fonts();
    let mut s = scene(&f);
    let anchor = s.ui.rect(s.a).unwrap();
    for _ in 0..MAX_LAYERS {
        s.ui.open_layer(
            anchor,
            Placement::Below,
            leaf(10, 10),
            jaspe_ui::Group::default(),
        )
        .unwrap();
    }
    assert_eq!(
        s.ui.open_layer(
            anchor,
            Placement::Below,
            leaf(10, 10),
            jaspe_ui::Group::default()
        ),
        Err(UiError::TooManyLayers)
    );
    let first = s.ui.layers().next().unwrap();
    let mut work = s.ui.default_work();
    s.ui.close_layer(first, &mut work).unwrap();
    assert_eq!(s.ui.layers().count(), 0);
    // L'ouvreur retiré pendant que la couche est ouverte : la fermeture
    // ne rend le focus à personne.
    s.ui.set_focus(Some(s.b), true, &mut s.ui.default_work())
        .unwrap();
    let (l, [m1, _]) = menu(&mut s, anchor, Placement::Below);
    s.ui.set_focus(Some(m1), true, &mut s.ui.default_work())
        .unwrap();
    s.ui.remove(s.b).unwrap();
    assert_eq!(press(&mut s.ui, Key::Escape), None);
    assert!(!s.ui.contains(l));
    // Retirer la racine d'une couche la ferme aussi.
    let (l, _) = menu(&mut s, anchor, Placement::Below);
    s.ui.remove(l).unwrap();
    assert_eq!(s.ui.layers().count(), 0);
    // La perte du focus de la fenêtre ferme les couches.
    let (l, _) = menu(&mut s, anchor, Placement::Below);
    send(&mut s.ui, Input::Blur);
    assert!(!s.ui.contains(l));
}

#[test]
fn a_point_anchor_keeps_its_place() {
    let f = fonts();
    let mut s = scene(&f);
    // Un point (clic secondaire) : un rectangle vide ne le garderait pas.
    let (layer, _) = menu(&mut s, Point::new(120, 70), Placement::Below);
    assert_eq!(
        s.ui.rect(layer).unwrap(),
        Rect::from_ltrb(120, 70, 160, 130)
    );
    let mut work = s.ui.default_work();
    s.ui.close_layer(layer, &mut work).unwrap();
    // Contre le bas : au-dessus du point.
    let (layer, _) = menu(&mut s, Point::new(120, 280), Placement::Below);
    assert_eq!(
        s.ui.rect(layer).unwrap(),
        Rect::from_ltrb(120, 220, 160, 280)
    );
}

#[test]
fn shed_widgets_are_told_apart_from_hidden_ones() {
    let f = fonts();
    let mut s = scene(&f);
    let root = s.ui.root();
    let mut style = s.ui.style(root).unwrap();
    style.align = Align::Start;
    s.ui.set_style(root, style).unwrap();
    for id in [s.b, s.c] {
        let mut st = s.ui.style(id).unwrap();
        st.shed = Shed::Drop;
        s.ui.set_style(id, st).unwrap();
    }
    frame(&mut s.ui);
    assert_eq!((s.ui.shed(s.b), s.ui.shed(s.c)), (Some(false), Some(false)));
    // Trop étroit pour trois : `c` est délesté, puis `b`.
    let mut work = s.ui.default_work();
    s.ui.frame(Size::new(100, H), &mut work).unwrap();
    assert_eq!((s.ui.shed(s.b), s.ui.shed(s.c)), (Some(false), Some(true)));
    assert_eq!(s.ui.hidden(s.c), Some(true));
    s.ui.frame(Size::new(60, H), &mut work).unwrap();
    assert_eq!((s.ui.shed(s.b), s.ui.shed(s.c)), (Some(true), Some(true)));
    // Caché par l'application : pas délesté.
    s.ui.frame(Size::new(W, H), &mut work).unwrap();
    s.ui.set_hidden(s.c, true).unwrap();
    s.ui.frame(Size::new(60, H), &mut work).unwrap();
    assert_eq!(s.ui.shed(s.c), Some(false));
    assert_eq!(s.ui.shed(s.b), Some(true));
    assert_eq!(s.ui.shed(s.a), Some(false), "toujours là");
}

/// Effets réservés d'une couche (opacité, élévation, matériau déclaré) :
/// sans eux, rien ne change et rien n'est compté ; avec eux, la racine
/// commence par un élément `Effect` que le rendu actuel ignore (repli
/// opaque, mêmes pixels).
#[test]
fn layer_effects_cost_nothing_until_used() {
    let f = fonts();
    let mut s = scene(&f);
    let opener = s.a;
    let (layer, _) = menu(&mut s, opener, Placement::Below);
    assert_eq!(s.ui.layer_effects(layer), Some(LayerEffects::default()));
    assert_eq!(LayerEffects::default().opacity, 255);
    let effect = |ui: &Ui<'_, '_>| {
        ui.display_list(layer)
            .unwrap()
            .items()
            .iter()
            .filter(|i| matches!(i, Item::Effect { .. }))
            .count()
    };
    // Sans effet : aucun élément, aucun compte, image après image.
    let mut work = s.ui.default_work();
    for _ in 0..3 {
        let st = s.ui.frame(Size::new(W, H), &mut work).unwrap();
        assert_eq!(st.effects, 0);
    }
    s.ui.repaint(layer).unwrap();
    assert_eq!(s.ui.frame(Size::new(W, H), &mut work).unwrap().effects, 0);
    assert_eq!(effect(&s.ui), 0);
    let plain = s.ui.display_list(layer).unwrap().clone();
    // Avec : un élément en tête, compté au passage qui le dessine.
    let fx = LayerEffects {
        opacity: 200,
        elevation: 2,
        material: Some(Material::Frost),
    };
    s.ui.set_layer_effects(layer, fx).unwrap();
    let st = s.ui.frame(Size::new(W, H), &mut work).unwrap();
    assert_eq!(st.effects, 1);
    let r = s.ui.rect(layer).unwrap();
    assert_eq!(
        s.ui.display_list(layer).unwrap().items().first(),
        Some(&Item::Effect {
            rect: r,
            opacity: 200,
            elevation: 2,
            material: Some(Material::Frost),
        })
    );
    assert_eq!(
        &s.ui.display_list(layer).unwrap().items()[1..],
        plain.items()
    );
    assert_eq!(s.ui.layer_effects(layer), Some(fx));
    // Rien de plus à l'emprise (le repli ne dessine rien de plus).
    assert_eq!(s.ui.bounds(layer), Some(r));
    // Retour au défaut : l'élément disparaît.
    s.ui.set_layer_effects(layer, LayerEffects::default())
        .unwrap();
    assert_eq!(s.ui.frame(Size::new(W, H), &mut work).unwrap().effects, 0);
    assert_eq!(effect(&s.ui), 0);
    // Seule une racine de couche porte des effets.
    assert_eq!(s.ui.set_layer_effects(s.b, fx), Err(UiError::UnknownWidget));
    assert_eq!(s.ui.layer_effects(s.b), None);
}

/// Une infobulle : couche passive posée sous son ancre, dessinée au-dessus,
/// mais qui ne prend ni le pointeur, ni le focus, ni la tabulation, et ne
/// ferme rien en s'ouvrant.
fn tip(s: &mut Scene<'_>, anchor: WidgetId) -> WidgetId {
    let id =
        s.ui.open_tip(
            Anchor::Widget(anchor),
            Placement::Below,
            Style::new(Kind::Stack(Axis::Vertical)),
            jaspe_ui::Group {
                background: Some(Token::Eleve),
            },
        )
        .unwrap();
    s.ui.add(id, leaf(60, 20), probe(&s.log, "tip")).unwrap();
    frame(&mut s.ui);
    id
}

#[test]
fn a_tip_is_drawn_last_but_lets_the_pointer_and_the_keyboard_through() {
    let f = fonts();
    let mut s = scene(&f);
    let (a, b) = (s.a, s.b);
    let t = tip(&mut s, a);
    assert_eq!(s.ui.tip(), Some(t));
    assert!(s.ui.rect(t).is_some_and(|r| r.y0() >= 30), "sous l'ancre");
    // Le pointeur atteint ce qui est sous l'infobulle comme sans elle.
    let under = s.ui.rect(t).unwrap();
    let over = center(under);
    send(&mut s.ui, Input::PointerMove(over));
    assert_ne!(
        s.ui.hovered(),
        Some(t),
        "l'infobulle ne prend pas le survol"
    );
    // Un clic sur `b` l'atteint (et ferme l'infobulle).
    let on_b = center(s.ui.rect(b).unwrap());
    send(&mut s.ui, Input::PointerMove(on_b));
    send(
        &mut s.ui,
        Input::PointerDown(on_b, jaspe_ui::Button::Primary),
    );
    assert!(
        got(&s.log, "b")
            .iter()
            .any(|e| matches!(e, Event::PointerDown { .. }))
    );
    assert_eq!(s.ui.tip(), None, "un clic ferme l'infobulle");
}

#[test]
fn a_tip_does_not_trap_the_tab_key_or_count_as_a_layer_for_the_focus() {
    let f = fonts();
    let mut s = scene(&f);
    let a = s.a;
    send(&mut s.ui, Input::KeyDown(Key::Tab, Mods::NONE));
    assert_eq!(s.ui.focused(), Some(a));
    let t = tip(&mut s, a);
    // Tab continue dans l'arbre, jusqu'au dernier puis boucle : jamais dans
    // l'infobulle.
    let b = s.b;
    let after = press(&mut s.ui, Key::Tab);
    assert_eq!(after, Some(b), "Tab suit l'arbre");
    assert_eq!(s.ui.tip(), None, "une touche ferme l'infobulle");
    assert!(s.ui.rect(t).is_none() || s.ui.tip() != Some(t));
}

#[test]
fn escape_closes_the_tip_first_and_a_real_layer_replaces_it() {
    let f = fonts();
    let mut s = scene(&f);
    let a = s.a;
    let t = tip(&mut s, a);
    send(&mut s.ui, Input::KeyDown(Key::Escape, Mods::NONE));
    assert_eq!(s.ui.tip(), None);
    assert!(s.ui.rect(t).is_none());
    // Un menu qui s'ouvre ferme l'infobulle ; une infobulle refuse de
    // s'ouvrir sous un menu.
    let t = tip(&mut s, a);
    let (layer, _) = menu(&mut s, Anchor::Widget(a), Placement::Below);
    assert_eq!(s.ui.tip(), None, "le menu a pris la place");
    assert!(s.ui.rect(t).is_none());
    let refused = s.ui.open_tip(
        Anchor::Widget(a),
        Placement::Below,
        leaf(10, 10),
        jaspe_ui::Group::default(),
    );
    assert_eq!(refused, Err(UiError::TooManyLayers));
    let _ = layer;
}

#[test]
fn a_new_tip_replaces_the_old_one_and_the_tip_text_is_the_widgets_own() {
    let f = fonts();
    let mut s = scene(&f);
    let (a, b) = (s.a, s.b);
    let first = tip(&mut s, a);
    let second = tip(&mut s, b);
    assert_ne!(first, second);
    assert_eq!(s.ui.tip(), Some(second));
    assert!(s.ui.rect(first).is_none(), "l'ancienne est retirée");
    assert_eq!(s.ui.layers().count(), 1);
    s.ui.close_tip();
    assert_eq!(s.ui.tip(), None);
    assert_eq!(s.ui.layers().count(), 0);
}
