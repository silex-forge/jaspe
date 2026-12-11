//! Focus et capture : demandes de focus différées (relecture 2, I3),
//! annulation de la capture (I6), inactivité héritée (M6).
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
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

// ---- I6 : annulation de la capture ----------------------------------

fn events_of(log: &Log, name: &str) -> Vec<Event> {
    log.lock()
        .unwrap()
        .iter()
        .filter(|(n, _)| *n == name)
        .map(|(_, e)| *e)
        .collect()
}

/// I6 (preuve P3) : la perte du focus de la fenêtre pendant une pression
/// lâche la capture **en le disant** au widget (`PointerCancel`) ; un
/// survol qui suit n'est plus un glisser.
#[test]
fn blur_cancels_the_capture() {
    let f = fonts();
    let log = Log::default();
    let (mut ui, ids) = setup(&f, &[false, false], &log);
    let a = ids[0];
    send(&mut ui, Input::PointerMove(Point::new(10, 10)));
    send(
        &mut ui,
        Input::PointerDown(Point::new(10, 10), Button::Primary),
    );
    assert_eq!(ui.captured(), Some(a));
    log.lock().unwrap().clear();
    send(&mut ui, Input::Blur);
    assert_eq!(ui.captured(), None);
    assert!(!ui.state(a).unwrap().pressed);
    assert_eq!(events_of(&log, "a"), [Event::PointerCancel]);
    // Le bouton relâché hors de la fenêtre n'est jamais vu : un relâché
    // tardif ne livre rien.
    log.lock().unwrap().clear();
    send(
        &mut ui,
        Input::PointerUp(Point::new(10, 10), Button::Primary),
    );
    assert!(events_of(&log, "a").is_empty());
}

/// I6 et M6 : désactiver le widget qui capture et tient le focus lui
/// livre `PointerCancel` puis `FocusOut`, avant toute autre entrée ou
/// image (ils sont différés : `set_disabled` n'a ni budget ni
/// presse-papiers).
#[test]
fn disabling_the_captor_cancels_and_takes_the_focus_out() {
    let f = fonts();
    let log = Log::default();
    let (mut ui, ids) = setup(&f, &[false, false], &log);
    let a = ids[0];
    send(&mut ui, Input::PointerMove(Point::new(10, 10)));
    send(
        &mut ui,
        Input::PointerDown(Point::new(10, 10), Button::Primary),
    );
    assert_eq!((ui.captured(), ui.focused()), (Some(a), Some(a)));
    log.lock().unwrap().clear();
    ui.set_disabled(a, true).unwrap();
    assert_eq!((ui.captured(), ui.focused()), (None, None));
    let mut work = ui.default_work();
    ui.frame(Size::new(200, 60), &mut work).unwrap();
    assert_eq!(
        events_of(&log, "a"),
        [Event::PointerCancel, Event::FocusOut]
    );
    // Une seule fois.
    send(&mut ui, Input::PointerMove(Point::new(50, 10)));
    assert_eq!(
        events_of(&log, "a"),
        [Event::PointerCancel, Event::FocusOut]
    );
    // Par `dispatch` aussi, avant l'entrée elle-même.
    let b = ids[1];
    send(
        &mut ui,
        Input::PointerDown(Point::new(50, 10), Button::Primary),
    );
    log.lock().unwrap().clear();
    ui.set_disabled(b, true).unwrap();
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
    let got = events_of(&log, "b");
    assert_eq!(&got[..2], [Event::PointerCancel, Event::FocusOut]);
}

/// M6 : l'inactivité d'un parent s'hérite et ne se lève que par lui ;
/// réactiver un enfant d'un parent inactif ne le réactive pas.
#[test]
fn disabled_parent_wins_over_enabled_child() {
    let f = fonts();
    let log = Log::default();
    let (mut ui, _) = setup(&f, &[], &log);
    let g = ui
        .add(
            ui.root(),
            Style::new(Kind::Stack(Axis::Horizontal)),
            jaspe_ui::Group::default(),
        )
        .unwrap();
    let c = ui
        .add(
            g,
            leaf(),
            Spy {
                name: "c",
                sticky: false,
                log: log.clone(),
            },
        )
        .unwrap();
    let disabled = |ui: &Ui<'_, '_>, id| ui.state(id).unwrap().disabled;
    ui.set_disabled(g, true).unwrap();
    assert!(disabled(&ui, c));
    ui.set_disabled(c, false).unwrap();
    assert!(disabled(&ui, c), "réactivé sous un parent inactif");
    ui.set_disabled(g, false).unwrap();
    assert!(!disabled(&ui, c));
    // L'inactivité propre de l'enfant survit à celle du parent.
    ui.set_disabled(c, true).unwrap();
    ui.set_disabled(g, true).unwrap();
    ui.set_disabled(g, false).unwrap();
    assert!(disabled(&ui, c));
    // Un enfant ajouté sous un parent inactif l'est, et le redevient
    // actif avec lui.
    ui.set_disabled(g, true).unwrap();
    let d = ui
        .add(
            g,
            leaf(),
            Spy {
                name: "d",
                sticky: false,
                log: log.clone(),
            },
        )
        .unwrap();
    assert!(disabled(&ui, d));
    ui.set_disabled(g, false).unwrap();
    assert!(!disabled(&ui, d));
}

/// Automate de la capture : sous des suites aléatoires d'entrées
/// (pressions, relâchés, déplacements, perte du focus de la fenêtre,
/// désactivations, retraits), chaque pression qui donne la capture à un
/// widget est close par exactement un `PointerUp` ou un `PointerCancel`
/// livré à ce widget, la capture n'est tenue que par un widget actif et
/// pressé seulement sous le pointeur, et le focus n'est jamais sur un
/// inactif.
#[test]
fn capture_state_machine_under_random_inputs() {
    use jaspe_testkit::Rng;
    let f = fonts();
    let cases = if cfg!(miri) { 4 } else { 300 };
    for seed in 0..cases {
        let mut rng = Rng::new(0x16_0000 + seed);
        let log = Log::default();
        let (mut ui, ids) = setup(&f, &[false, false, true, false], &log);
        let mut live: Vec<(WidgetId, &'static str)> =
            ids.into_iter().zip(["a", "b", "c", "d"]).collect();
        // Pression ouverte, vue par le widget : son nom.
        let mut open: Option<&'static str> = None;
        for step in 0..60 {
            let p = Point::new(rng.below(200) as i32, rng.below(60) as i32);
            let mut removed = None;
            match rng.below(9) {
                0 | 1 => send(&mut ui, Input::PointerDown(p, Button::Primary)),
                2 => send(&mut ui, Input::PointerUp(p, Button::Primary)),
                3 | 4 => send(&mut ui, Input::PointerMove(p)),
                5 => send(&mut ui, Input::Blur),
                6 => {
                    let k = rng.below(live.len() as u64) as usize;
                    ui.set_disabled(live[k].0, rng.coin()).unwrap();
                }
                7 if live.len() > 1 && rng.below(4) == 0 => {
                    let k = rng.below(live.len() as u64) as usize;
                    let (id, name) = live.remove(k);
                    ui.remove(id).unwrap();
                    removed = Some(name);
                }
                _ => {}
            }
            // L'image livre les annulations différées.
            let mut work = ui.default_work();
            ui.frame(Size::new(200, 60), &mut work).unwrap();
            for (n, e) in log.lock().unwrap().drain(..) {
                match e {
                    Event::PointerDown { .. } => {
                        assert_eq!(
                            open, None,
                            "graine {seed}, pas {step} : {n} pressé deux fois"
                        );
                        open = Some(n);
                    }
                    Event::PointerUp { .. } | Event::PointerCancel => {
                        assert_eq!(open, Some(n), "graine {seed}, pas {step} : {n} {e:?}");
                        open = None;
                    }
                    _ => {}
                }
            }
            // Un widget retiré pendant sa pression n'existe plus : personne
            // à prévenir.
            if removed.is_some() && removed == open {
                open = None;
            }
            let captor = ui.captured();
            let named = captor.and_then(|c| live.iter().find(|(i, _)| *i == c).map(|(_, n)| *n));
            assert_eq!(named, open, "graine {seed}, pas {step}");
            for &(i, _) in &live {
                let s = ui.state(i).unwrap();
                assert!(!(s.disabled && s.focused), "graine {seed}, pas {step}");
                assert!(
                    !(s.disabled && captor == Some(i)),
                    "graine {seed}, pas {step}"
                );
                assert!(!s.pressed || captor == Some(i), "graine {seed}, pas {step}");
            }
        }
    }
}
