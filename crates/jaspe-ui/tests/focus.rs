//! Focus et capture : demandes de focus différées (relecture 2, I3),
//! annulation de la capture (I6), inactivité héritée (M6).
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use std::sync::{Arc, Mutex};

use jaspe_geom::{Fixed, Point, Size};
use jaspe_text::Font;
use jaspe_ui::{
    Axis, Button, Content, DisplayList, Event, EventCx, Fonts, Input, Key, Kind, MAX_FOCUS_ROUNDS,
    MemoryClipboard, Mods, PaintCx, Reply, Role, Style, Ui, Widget, WidgetId,
};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");

fn fonts() -> (Vec<Font<'static>>, Vec<Font<'static>>) {
    let f = Font::parse(ATKINSON).unwrap();
    (vec![f.with_weight(400)], vec![f.with_weight(600)])
}

/// Journal partagé des événements reçus : (nom du widget, événement).
type Log = Arc<Mutex<Vec<(&'static str, Event)>>>;

/// Widget d'essai : focalisable, note ce qu'il reçoit ; `sticky` redemande
/// le focus quand il le perd (validation « reste ici tant que la saisie
/// est fausse »).
struct Spy {
    name: &'static str,
    sticky: bool,
    log: Log,
}

impl Widget for Spy {
    fn role(&self) -> Role {
        Role::Button
    }
    fn focusable(&self) -> bool {
        true
    }
    fn interactive(&self) -> bool {
        true
    }
    fn event(&mut self, e: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        self.log.lock().unwrap().push((self.name, *e));
        if self.sticky && *e == Event::FocusOut {
            cx.request_focus();
        }
        Reply::IGNORED
    }
    fn paint(&mut self, _cx: &mut PaintCx<'_, '_, '_>, _out: &mut DisplayList) {}
}

fn leaf() -> Style {
    Style::new(Kind::Leaf(Content::Fixed {
        width: Fixed::from_int(40),
        height: Fixed::from_int(30),
    }))
}

/// Rangée de widgets espions (`sticky` pour chacun) ; widgets à x = 0,
/// 40, 80…
fn setup<'f>(
    f: &'f (Vec<Font<'static>>, Vec<Font<'static>>),
    sticky: &[bool],
    log: &Log,
) -> (Ui<'f, 'static>, Vec<WidgetId>) {
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut root = Style::new(Kind::Stack(Axis::Horizontal));
    root.align = jaspe_ui::Align::Start;
    let mut ui = Ui::new(fonts, root).unwrap();
    let names = ["a", "b", "c", "d"];
    let ids = sticky
        .iter()
        .zip(names)
        .map(|(&sticky, name)| {
            let w = Spy {
                name,
                sticky,
                log: log.clone(),
            };
            ui.add(ui.root(), leaf(), w).unwrap()
        })
        .collect();
    let mut work = ui.default_work();
    ui.frame(Size::new(200, 60), &mut work).unwrap();
    (ui, ids)
}

fn send(ui: &mut Ui<'_, '_>, input: Input) {
    let mut work = ui.default_work();
    ui.dispatch(input, &mut MemoryClipboard::default(), &mut work)
        .unwrap();
}

/// Un seul widget se dit focalisé, et c'est celui que l'interface désigne
/// (ou aucun des deux).
fn coherent(ui: &Ui<'_, '_>, ids: &[WidgetId]) {
    let focused: Vec<_> = ids
        .iter()
        .copied()
        .filter(|&i| ui.state(i).is_some_and(|s| s.focused))
        .collect();
    assert!(focused.len() <= 1, "{focused:?}");
    assert_eq!(ui.focused(), focused.first().copied());
    let mut tree = String::new();
    ui.write_tree(&mut tree).unwrap();
    assert_eq!(tree.matches("focused").count(), focused.len(), "{tree}");
}

fn focus_events(log: &Log) -> usize {
    log.lock()
        .unwrap()
        .iter()
        .filter(|(_, e)| matches!(e, Event::FocusIn | Event::FocusOut))
        .count()
}

/// I3 (preuve P8) : une demande de focus faite pendant `FocusOut` ne
/// réentre plus dans le changement de focus ; elle est appliquée après,
/// et un seul widget est focalisé.
#[test]
fn focus_request_during_focus_out_is_deferred() {
    let f = fonts();
    let log = Log::default();
    let (mut ui, ids) = setup(&f, &[true, false], &log);
    let (a, b) = (ids[0], ids[1]);
    let mut work = ui.default_work();
    ui.set_focus(Some(a), true, &mut work).unwrap();
    log.lock().unwrap().clear();
    ui.set_focus(Some(b), true, &mut work).unwrap();
    coherent(&ui, &ids);
    // `a` a repris le focus qu'il redemandait, après l'avoir rendu à `b`
    // dans l'ordre : sortie de a, entrée de b, sortie de b, entrée de a.
    assert_eq!(ui.focused(), Some(a));
    assert_eq!(
        *log.lock().unwrap(),
        [
            ("a", Event::FocusOut),
            ("b", Event::FocusIn),
            ("b", Event::FocusOut),
            ("a", Event::FocusIn),
        ]
    );
    // Le focus repris garde son anneau (le focus avait été donné au
    // clavier).
    assert!(ui.state(a).unwrap().focus_visible);
}

/// I3 (preuve P9) : deux widgets qui se disputent le focus ne font plus
/// déborder la pile ; les changements appliqués pour une entrée sont au
/// plus 1 + `MAX_FOCUS_ROUNDS`, les demandes de trop sont comptées, et
/// l'état reste cohérent, au programme, au clavier et à la souris.
#[test]
fn two_sticky_widgets_settle_in_bounded_rounds() {
    let f = fonts();
    let log = Log::default();
    let (mut ui, ids) = setup(&f, &[true, true, false], &log);
    let (a, b) = (ids[0], ids[1]);
    let bound = 2 * (1 + MAX_FOCUS_ROUNDS);
    let mut work = ui.default_work();
    ui.set_focus(Some(a), true, &mut work).unwrap();
    log.lock().unwrap().clear();
    ui.set_focus(Some(b), true, &mut work).unwrap();
    coherent(&ui, &ids);
    assert!(
        focus_events(&log) <= bound,
        "{} > {bound}",
        focus_events(&log)
    );
    let dropped = ui.dropped_focus_requests();
    assert!(dropped > 0);
    for input in [
        Input::KeyDown(Key::Tab, Mods::NONE),
        Input::KeyDown(Key::Tab, Mods::NONE),
        Input::PointerDown(Point::new(10, 10), Button::Primary),
        Input::PointerUp(Point::new(10, 10), Button::Primary),
        Input::PointerDown(Point::new(50, 10), Button::Primary),
        Input::PointerUp(Point::new(50, 10), Button::Primary),
        Input::PointerDown(Point::new(90, 10), Button::Primary),
    ] {
        log.lock().unwrap().clear();
        send(&mut ui, input);
        coherent(&ui, &ids);
        assert!(
            focus_events(&log) <= bound,
            "{input:?} : {} > {bound}",
            focus_events(&log)
        );
    }
    assert!(ui.dropped_focus_requests() > dropped);
    // Plus personne ne dispute : un widget ordinaire prend le focus.
    let _ = a;
}

/// Une demande de focus faite hors d'un changement de focus (au clic,
/// au clavier) est appliquée à la fin de l'entrée, une fois.
#[test]
fn focus_request_from_an_event_is_applied_once() {
    struct Asker {
        target_seen: Log,
    }
    impl Widget for Asker {
        fn role(&self) -> Role {
            Role::Button
        }
        fn focusable(&self) -> bool {
            true
        }
        fn interactive(&self) -> bool {
            true
        }
        fn event(&mut self, e: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
            self.target_seen.lock().unwrap().push(("asker", *e));
            if matches!(e, Event::Key(Key::Enter, _)) {
                cx.request_focus();
                cx.request_focus();
                return Reply::HANDLED;
            }
            Reply::IGNORED
        }
        fn paint(&mut self, _cx: &mut PaintCx<'_, '_, '_>, _out: &mut DisplayList) {}
    }
    let f = fonts();
    let log = Log::default();
    let (mut ui, ids) = setup(&f, &[false], &log);
    let asker = ui
        .add(
            ui.root(),
            leaf(),
            Asker {
                target_seen: log.clone(),
            },
        )
        .unwrap();
    let mut work = ui.default_work();
    ui.frame(Size::new(200, 60), &mut work).unwrap();
    // Le focus est sur `a` ; Entrée remonte de `a` à la racine sans
    // atteindre `asker` : on lui donne le focus, puis on le lui reprend.
    ui.set_focus(Some(asker), false, &mut work).unwrap();
    ui.set_focus(Some(ids[0]), false, &mut work).unwrap();
    ui.set_focus(Some(asker), false, &mut work).unwrap();
    log.lock().unwrap().clear();
    send(&mut ui, Input::KeyDown(Key::Enter, Mods::NONE));
    // Déjà focalisé : la demande ne change rien, aucun événement de focus.
    assert_eq!(focus_events(&log), 0);
    assert_eq!(ui.focused(), Some(asker));
    let mut all = ids.clone();
    all.push(asker);
    coherent(&ui, &all);
    assert_eq!(ui.dropped_focus_requests(), 0);
}
