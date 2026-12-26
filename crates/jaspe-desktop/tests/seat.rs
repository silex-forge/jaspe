//! Le poste : routage du clavier et du pointeur, manœuvre des fenêtres,
//! raccourcis globaux jamais livrés aux applications, surfaces modales.
#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]

use jaspe_desktop::{
    Chrome, ClientEvent, Event, FrameButton, KEEP, KEY_STEP, KeyEvent, MAX_EVENTS, MIN_SIZE, Mode,
    RawInput, Seat, WindowId,
};
use jaspe_geom::{Point, Rect, Size};
use jaspe_testkit::Rng;
use jaspe_ui::{Button, Dir, GlobalAction, GlobalKeys, Input, Key, Mods, RawKey};

const SCREEN: Size = Size::new(1280, 720);

fn seat() -> Seat {
    Seat::new(SCREEN, Dir::Ltr)
}

fn open(s: &mut Seat, x: i32, y: i32, w: u32, h: u32) -> WindowId {
    let id = s.open(Size::new(w, h), Size::new(0, 0)).unwrap();
    // Placée par une saisie de la barre de titre, comme le ferait la main.
    let r = s.stack().rect(id).unwrap();
    let from = Point::new(r.x0() + 40, r.y0() + 10);
    s.handle(RawInput::PointerDown(from, Button::Primary));
    s.handle(RawInput::PointerMove(Point::new(x + 40, y + 10)));
    s.handle(RawInput::PointerUp(
        Point::new(x + 40, y + 10),
        Button::Primary,
    ));
    assert_eq!(s.stack().rect(id).unwrap().origin(), Point::new(x, y));
    let _ = events(s);
    id
}

fn events(s: &mut Seat) -> Vec<Event> {
    s.drain().collect()
}

fn to(window: WindowId, input: Input) -> Event {
    Event::Client {
        window,
        event: ClientEvent::Input(input),
    }
}

fn key(raw: RawKey, key: Option<Key>, pressed: bool) -> RawInput {
    RawInput::Key(KeyEvent {
        raw,
        key,
        pressed,
        mods: Mods::NONE,
    })
}

fn tap(s: &mut Seat, raw: RawKey, k: Option<Key>) {
    s.handle(key(raw, k, true));
    s.handle(key(raw, k, false));
}

fn click(s: &mut Seat, p: Point) {
    s.handle(RawInput::PointerDown(p, Button::Primary));
    s.handle(RawInput::PointerUp(p, Button::Primary));
}

#[test]
fn a_new_window_takes_the_keyboard_and_says_so() {
    let mut s = seat();
    assert_eq!(s.panel_rect(), Rect::from_ltrb(0, 0, 56, 720));
    assert_eq!(s.stack().area(), Rect::from_ltrb(56, 0, 1280, 720));
    let a = s.open(Size::new(400, 300), Size::new(0, 0)).unwrap();
    assert_eq!(
        events(&mut s),
        [Event::Client {
            window: a,
            event: ClientEvent::Focused
        }]
    );
    let b = s.open(Size::new(400, 300), Size::new(0, 0)).unwrap();
    assert_eq!(
        events(&mut s),
        [
            to(a, Input::Blur),
            Event::Client {
                window: b,
                event: ClientEvent::Focused
            }
        ]
    );
    assert!(s.chrome(b).unwrap().active && !s.chrome(a).unwrap().active);
    // Fermer l'active rend le clavier à l'autre, sans rien dire à la morte.
    assert!(s.close(b));
    assert_eq!(
        events(&mut s),
        [Event::Client {
            window: a,
            event: ClientEvent::Focused
        }]
    );
    assert_eq!(s.chrome(b), None);
    // Droite-à-gauche : le panneau passe à droite.
    s.set_screen(Size::new(1920, 1080), Dir::Rtl);
    assert_eq!(s.panel_rect(), Rect::from_ltrb(1864, 0, 1920, 1080));
    assert_eq!(s.stack().area(), Rect::from_ltrb(0, 0, 1864, 1080));
}

#[test]
fn a_click_raises_the_window_and_reaches_the_client_in_its_own_pixels() {
    let mut s = seat();
    let a = open(&mut s, 100, 100, 400, 300);
    let b = open(&mut s, 300, 200, 400, 300);
    assert_eq!(s.stack().focused(), Some(b));
    // Clic dans la zone cliente de `a` (visible à gauche de `b`).
    let p = Point::new(150, 250);
    s.handle(RawInput::PointerDown(p, Button::Primary));
    let local = Point::new(150 - 101, 250 - 136);
    assert_eq!(
        events(&mut s),
        [
            to(a, Input::PointerMove(local)),
            to(a, Input::PointerDown(local, Button::Primary)),
            to(b, Input::Blur),
            Event::Client {
                window: a,
                event: ClientEvent::Focused
            },
        ]
    );
    assert_eq!(s.stack().order().last(), Some(&a));
    // Saisie : la fenêtre suit le pointeur jusqu'au relâchement, même hors
    // d'elle et au-dessus d'une autre ou du panneau.
    s.handle(RawInput::PointerMove(Point::new(20, 700)));
    s.handle(RawInput::PointerUp(Point::new(20, 700), Button::Primary));
    let out = Point::new(20 - 101, 700 - 136);
    assert_eq!(
        events(&mut s),
        [
            to(a, Input::PointerMove(out)),
            to(a, Input::PointerUp(out, Button::Primary)),
            // Relâché au-dessus du panneau : la fenêtre est quittée.
            to(a, Input::PointerLeave),
            Event::Panel(Input::PointerMove(Point::new(20, 700))),
        ]
    );
    // Survol sans appui : la fenêtre sous le pointeur, active ou non.
    s.handle(RawInput::PointerMove(Point::new(650, 450)));
    assert_eq!(
        events(&mut s),
        [
            Event::Panel(Input::PointerLeave),
            to(b, Input::PointerMove(Point::new(650 - 301, 450 - 236)))
        ]
    );
    assert_eq!(
        s.stack().focused(),
        Some(a),
        "survoler ne donne pas le clavier"
    );
    // Molette : à la fenêtre survolée.
    s.handle(RawInput::Wheel {
        at: Point::new(650, 450),
        dx: 0,
        dy: 48,
    });
    assert_eq!(
        events(&mut s),
        [to(
            b,
            Input::Wheel {
                at: Point::new(349, 214),
                dx: 0,
                dy: 48
            }
        )]
    );
    // Le fond du bureau : rien, et le clavier ne bouge pas.
    click(&mut s, Point::new(1200, 700));
    assert_eq!(events(&mut s), [to(b, Input::PointerLeave)]);
    assert_eq!(s.stack().focused(), Some(a));
}

#[test]
fn the_title_bar_moves_and_the_edges_resize() {
    let mut s = seat();
    let a = open(&mut s, 100, 100, 400, 300);
    // Barre de titre : la fenêtre suit, l'application ne voit rien.
    s.handle(RawInput::PointerDown(Point::new(200, 110), Button::Primary));
    s.handle(RawInput::PointerMove(Point::new(260, 150)));
    assert_eq!(
        s.stack().rect(a).unwrap(),
        Rect::from_ltrb(160, 140, 560, 440)
    );
    s.handle(RawInput::PointerMove(Point::new(260, -400)));
    assert_eq!(s.stack().rect(a).unwrap().y0(), 0, "ramenée à portée");
    assert!(
        events(&mut s).is_empty(),
        "une manœuvre n'est pas une entrée"
    );
    s.handle(RawInput::PointerUp(Point::new(260, 150), Button::Primary));
    // Relâchée : elle ne suit plus.
    s.handle(RawInput::PointerMove(Point::new(900, 600)));
    assert_eq!(s.stack().rect(a).unwrap().origin(), Point::new(160, 0));
    let _ = events(&mut s);
    // Coin bas-droit : la zone cliente change, l'application l'apprend.
    let r = s.stack().rect(a).unwrap();
    let corner = Point::new(r.x1() - 2, r.y1() - 2);
    s.handle(RawInput::PointerDown(corner, Button::Primary));
    s.handle(RawInput::PointerMove(corner.offset(100, 50)));
    assert_eq!(s.stack().rect(a).unwrap().size(), Size::new(500, 350));
    assert_eq!(
        events(&mut s),
        [Event::Client {
            window: a,
            event: ClientEvent::Resized(Size::new(498, 350 - 37))
        }]
    );
    s.handle(RawInput::PointerMove(corner.offset(100, 50)));
    assert!(events(&mut s).is_empty(), "même taille : rien à dire");
    s.handle(RawInput::PointerUp(corner.offset(100, 50), Button::Primary));
    // Le bouton secondaire ne déplace rien.
    let before = s.stack().rect(a).unwrap();
    s.handle(RawInput::PointerDown(
        Point::new(300, 10),
        Button::Secondary,
    ));
    s.handle(RawInput::PointerMove(Point::new(400, 200)));
    s.handle(RawInput::PointerUp(Point::new(400, 200), Button::Secondary));
    assert_eq!(s.stack().rect(a).unwrap(), before);
}

#[test]
fn the_three_buttons_minimize_maximize_and_ask_to_close() {
    let mut s = seat();
    let a = open(&mut s, 100, 100, 400, 300);
    let b = open(&mut s, 600, 100, 400, 300);
    let at = |s: &Seat, id, button| {
        let r = s.stack().button_rect(id, button).unwrap();
        Point::new(r.x0() + 16, r.y0() + 14)
    };
    // Survol, appui, sortie du bouton, retour.
    let p = at(&s, b, FrameButton::Close);
    s.handle(RawInput::PointerMove(p));
    let chrome = |s: &Seat| s.chrome(b).unwrap();
    assert_eq!(
        chrome(&s),
        Chrome {
            active: true,
            maximized: false,
            fixed: false,
            help: false,
            hover: Some(FrameButton::Close),
            pressed: None
        }
    );
    s.handle(RawInput::PointerDown(p, Button::Primary));
    assert_eq!(chrome(&s).pressed, Some(FrameButton::Close));
    s.handle(RawInput::PointerMove(Point::new(p.x, p.y + 100)));
    assert_eq!(chrome(&s).pressed, None, "le bouton se relève hors de lui");
    // Relâché hors du bouton : rien.
    s.handle(RawInput::PointerUp(
        Point::new(p.x, p.y + 100),
        Button::Primary,
    ));
    let _ = events(&mut s);
    assert!(s.stack().contains(b));
    // Fermer : le compositeur demande, l'application décide.
    click(&mut s, p);
    assert_eq!(
        events(&mut s),
        [
            // Le pointeur revient de la zone cliente sur le bouton.
            to(b, Input::PointerLeave),
            Event::Client {
                window: b,
                event: ClientEvent::CloseRequested
            }
        ]
    );
    assert!(s.stack().contains(b));
    // Agrandir : toute la zone des fenêtres ; l'application est prévenue.
    let _ = s.take_damage();
    let p = at(&s, b, FrameButton::Maximize);
    click(&mut s, p);
    assert_eq!(
        s.stack().rect(b).unwrap(),
        Rect::from_ltrb(56, 0, 1280, 720)
    );
    assert!(chrome(&s).maximized);
    assert_eq!(
        events(&mut s),
        [
            Event::Client {
                window: b,
                event: ClientEvent::Resized(Size::new(1222, 720 - 37))
            },
            // La fenêtre a grandi sous le pointeur immobile : il la survole.
            to(b, Input::PointerMove(Point::new(p.x - 57, p.y - 36))),
        ]
    );
    assert!(!s.take_damage().is_empty());
    let p = at(&s, b, FrameButton::Maximize);
    click(&mut s, p);
    assert_eq!(s.stack().rect(b).unwrap().origin(), Point::new(600, 100));
    let _ = events(&mut s);
    // Réduire : la fenêtre disparaît, le clavier va à l'autre.
    let p = at(&s, b, FrameButton::Minimize);
    click(&mut s, p);
    assert!(s.stack().is_minimized(b));
    assert_eq!(
        events(&mut s),
        [
            to(b, Input::Blur),
            Event::Client {
                window: a,
                event: ClientEvent::Focused
            }
        ]
    );
    // Un clic sur le bouton d'une fenêtre inactive la passe aussi devant.
    s.focus(b);
    let _ = events(&mut s);
    s.handle(RawInput::PointerDown(
        at(&s, a, FrameButton::Maximize),
        Button::Primary,
    ));
    assert_eq!(s.stack().focused(), Some(a));
}

#[test]
fn keys_go_to_the_focused_window_only() {
    let mut s = seat();
    let a = open(&mut s, 100, 100, 400, 300);
    let b = open(&mut s, 600, 100, 400, 300);
    s.handle(key(RawKey::Other, Some(Key::Char('a')), true));
    s.handle(RawInput::Text('a'));
    s.handle(key(RawKey::Other, Some(Key::Char('a')), false));
    assert_eq!(
        events(&mut s),
        [
            to(b, Input::KeyDown(Key::Char('a'), Mods::NONE)),
            to(b, Input::Text('a'))
        ],
        "le relâchement n'est pas livré"
    );
    // Un modificateur seul n'est pas une touche pour un widget ; tenu, il
    // accompagne la touche suivante.
    s.handle(key(RawKey::Shift, None, true));
    s.handle(RawInput::Key(KeyEvent {
        raw: RawKey::Tab,
        key: Some(Key::Tab),
        pressed: true,
        mods: Mods::SHIFT,
    }));
    assert_eq!(
        events(&mut s),
        [to(b, Input::KeyDown(Key::Tab, Mods::SHIFT))]
    );
    s.handle(key(RawKey::Shift, None, false));
    // Échap hors du sélecteur est une touche ordinaire.
    tap(&mut s, RawKey::Escape, Some(Key::Escape));
    assert_eq!(
        events(&mut s),
        [to(b, Input::KeyDown(Key::Escape, Mods::NONE))]
    );
    s.focus(a);
    let _ = events(&mut s);
    s.handle(RawInput::Text('é'));
    assert_eq!(events(&mut s), [to(a, Input::Text('é'))]);
    // Sans fenêtre, les touches ne vont nulle part.
    s.close(a);
    s.close(b);
    let _ = events(&mut s);
    s.handle(key(RawKey::Other, Some(Key::Enter), true));
    s.handle(RawInput::Text('x'));
    assert!(events(&mut s).is_empty());
}

#[test]
fn the_silex_key_opens_a_modal_launcher_and_reaches_no_application() {
    let mut s = seat();
    let a = open(&mut s, 100, 100, 400, 300);
    s.handle(RawInput::PointerMove(Point::new(300, 300)));
    let _ = events(&mut s);
    s.handle(key(RawKey::Silex, None, true));
    assert!(events(&mut s).is_empty(), "rien à l'appui");
    s.handle(key(RawKey::Silex, None, false));
    assert_eq!(s.mode(), Mode::Launcher);
    assert_eq!(
        events(&mut s),
        [
            // Le pointeur quitte la fenêtre, qui perd le clavier.
            to(a, Input::PointerLeave),
            Event::Overlay(Input::PointerMove(Point::new(300, 300))),
            to(a, Input::Blur),
            Event::Global(GlobalAction::ToggleLauncher),
        ]
    );
    assert!(!s.chrome(a).unwrap().active);
    // Tout va au lanceur : touches, texte, pointeur, molette — même sur le
    // panneau ou sur une fenêtre.
    s.handle(key(RawKey::Other, Some(Key::Char('t')), true));
    s.handle(RawInput::Text('t'));
    s.handle(RawInput::PointerDown(Point::new(20, 20), Button::Primary));
    s.handle(RawInput::PointerUp(Point::new(300, 300), Button::Primary));
    s.handle(RawInput::Wheel {
        at: Point::new(300, 300),
        dx: 0,
        dy: 48,
    });
    assert_eq!(
        events(&mut s),
        [
            Event::Overlay(Input::KeyDown(Key::Char('t'), Mods::NONE)),
            Event::Overlay(Input::Text('t')),
            Event::Overlay(Input::PointerMove(Point::new(20, 20))),
            Event::Overlay(Input::PointerDown(Point::new(20, 20), Button::Primary)),
            Event::Overlay(Input::PointerUp(Point::new(300, 300), Button::Primary)),
            Event::Overlay(Input::PointerMove(Point::new(300, 300))),
            Event::Overlay(Input::Wheel {
                at: Point::new(300, 300),
                dx: 0,
                dy: 48
            }),
        ]
    );
    assert_eq!(s.stack().rect(a).unwrap().origin(), Point::new(100, 100));
    // La touche Silex le referme ; la fenêtre retrouve pointeur et clavier.
    tap(&mut s, RawKey::Silex, None);
    assert_eq!(s.mode(), Mode::Normal);
    assert_eq!(
        events(&mut s),
        [
            Event::Overlay(Input::PointerLeave),
            to(a, Input::PointerMove(Point::new(300 - 101, 300 - 136))),
            Event::Client {
                window: a,
                event: ClientEvent::Focused
            },
            Event::Global(GlobalAction::ToggleLauncher),
        ]
    );
    // Silex tenue avec une autre touche : un accord du système, ni lanceur
    // ni livraison.
    s.handle(key(RawKey::Silex, None, true));
    s.handle(key(RawKey::Other, Some(Key::Char('e')), true));
    s.handle(RawInput::Text('e'));
    s.handle(key(RawKey::Other, Some(Key::Char('e')), false));
    s.handle(key(RawKey::Silex, None, false));
    assert!(events(&mut s).is_empty());
    assert_eq!(s.mode(), Mode::Normal);
    // Silex puis un clic : pas de lanceur non plus.
    s.handle(key(RawKey::Silex, None, true));
    s.handle(RawInput::PointerDown(
        Point::new(1200, 700),
        Button::Primary,
    ));
    s.handle(RawInput::PointerUp(Point::new(1200, 700), Button::Primary));
    s.handle(key(RawKey::Silex, None, false));
    assert_eq!(s.mode(), Mode::Normal);
    // Le lanceur congédié par lui-même (Échap, clic à côté).
    tap(&mut s, RawKey::Silex, None);
    s.set_mode(Mode::Normal);
    assert_eq!(s.mode(), Mode::Normal);
    let _ = events(&mut s);
    s.handle(key(RawKey::Other, Some(Key::Char('z')), true));
    assert_eq!(
        events(&mut s),
        [to(a, Input::KeyDown(Key::Char('z'), Mods::NONE))]
    );
}

#[test]
fn alt_tab_drives_the_switcher_and_its_keys_reach_no_application() {
    let mut s = seat();
    let a = open(&mut s, 100, 100, 400, 300);
    let b = open(&mut s, 600, 100, 400, 300);
    let alt = Mods {
        alt: true,
        ..Mods::NONE
    };
    let tab = |pressed| {
        RawInput::Key(KeyEvent {
            raw: RawKey::Tab,
            key: Some(Key::Tab),
            pressed,
            mods: alt,
        })
    };
    s.handle(key(RawKey::Alt, None, true));
    assert!(events(&mut s).is_empty(), "Alt seul : rien encore");
    s.handle(tab(true));
    assert_eq!(s.mode(), Mode::Switcher);
    assert_eq!(
        events(&mut s),
        [
            // Le pointeur, resté sur une barre de titre, passe au sélecteur.
            Event::Overlay(Input::PointerMove(Point::new(640, 110))),
            to(b, Input::Blur),
            Event::Global(GlobalAction::SwitcherOpen { backward: false })
        ]
    );
    s.handle(tab(false));
    s.handle(tab(true));
    s.handle(tab(false));
    // Tant que le sélecteur est ouvert, aucune touche ne va ailleurs.
    s.handle(key(RawKey::Other, Some(Key::Char('q')), true));
    s.handle(RawInput::Text('q'));
    assert_eq!(events(&mut s), [Event::Global(GlobalAction::SwitcherNext)]);
    // Le relâchement d'Alt valide : l'appelant lit le sélecteur et choisit.
    s.handle(key(RawKey::Alt, None, false));
    assert_eq!(s.mode(), Mode::Normal);
    assert_eq!(
        events(&mut s),
        [
            Event::Overlay(Input::PointerLeave),
            Event::Client {
                window: b,
                event: ClientEvent::Focused
            },
            Event::Global(GlobalAction::SwitcherCommit)
        ]
    );
    assert!(s.focus(a));
    assert_eq!(s.stack().recent(), [a, b]);
    let _ = events(&mut s);
    // Échap annule ; le clavier perdu aussi.
    s.handle(key(RawKey::Alt, None, true));
    s.handle(tab(true));
    s.handle(key(RawKey::Escape, Some(Key::Escape), true));
    assert_eq!(s.mode(), Mode::Normal);
    assert_eq!(
        events(&mut s).last(),
        Some(&Event::Global(GlobalAction::SwitcherCancel))
    );
    s.handle(key(RawKey::Alt, None, false));
    s.handle(key(RawKey::Alt, None, true));
    s.handle(tab(true));
    assert_eq!(s.mode(), Mode::Switcher);
    s.handle(RawInput::KeyboardLost);
    assert_eq!(s.mode(), Mode::Normal);
    assert_eq!(
        events(&mut s).last(),
        Some(&Event::Global(GlobalAction::SwitcherCancel))
    );
}

#[test]
fn the_panel_gets_its_pointer_in_its_own_pixels() {
    let mut s = Seat::new(SCREEN, Dir::Rtl);
    assert_eq!(s.panel_rect(), Rect::from_ltrb(1224, 0, 1280, 720));
    let a = s.open(Size::new(400, 300), Size::new(0, 0)).unwrap();
    let _ = events(&mut s);
    let p = Point::new(1250, 30);
    click(&mut s, p);
    let local = Point::new(26, 30);
    assert_eq!(
        events(&mut s),
        [
            Event::Panel(Input::PointerMove(local)),
            Event::Panel(Input::PointerDown(local, Button::Primary)),
            Event::Panel(Input::PointerUp(local, Button::Primary)),
            Event::Panel(Input::PointerMove(local)),
        ]
    );
    assert_eq!(
        s.stack().focused(),
        Some(a),
        "le panneau ne prend pas le clavier"
    );
    s.handle(RawInput::Wheel {
        at: p,
        dx: 0,
        dy: 16,
    });
    s.handle(RawInput::PointerMove(Point::new(600, 600)));
    assert_eq!(
        events(&mut s),
        [
            Event::Panel(Input::Wheel {
                at: local,
                dx: 0,
                dy: 16
            }),
            Event::Panel(Input::PointerLeave)
        ]
    );
}

#[test]
fn the_event_queue_is_bounded() {
    let mut s = seat();
    let a = open(&mut s, 100, 100, 400, 300);
    for i in 0..(MAX_EVENTS as i32 + 40) {
        s.handle(RawInput::PointerMove(Point::new(150 + i % 200, 300)));
    }
    assert_eq!(s.lost_events(), 40);
    let got = events(&mut s);
    assert_eq!(got.len(), MAX_EVENTS);
    assert!(
        got.iter()
            .all(|e| matches!(e, Event::Client { window, .. } if *window == a))
    );
}

/// Tirage d'une entrée quelconque.
fn random_input(rng: &mut Rng) -> RawInput {
    let p = Point::new(rng.range_i32(-20, 1300), rng.range_i32(-20, 740));
    let button = [Button::Primary, Button::Secondary, Button::Middle][rng.below(3) as usize];
    match rng.below(10) {
        0 | 1 => RawInput::PointerMove(p),
        2 => RawInput::PointerDown(p, button),
        3 => RawInput::PointerUp(p, button),
        4 => RawInput::Wheel {
            at: p,
            dx: 0,
            dy: rng.range_i32(-96, 96),
        },
        5 => RawInput::Text(['a', 'é', '\t', ' '][rng.below(4) as usize]),
        6 if rng.below(50) == 0 => RawInput::KeyboardLost,
        _ => {
            let (raw, k) = [
                (RawKey::Silex, None),
                (RawKey::Alt, None),
                (RawKey::Shift, None),
                (RawKey::Tab, Some(Key::Tab)),
                (RawKey::Escape, Some(Key::Escape)),
                (RawKey::Other, Some(Key::Char('a'))),
                (RawKey::Other, Some(Key::Enter)),
                (RawKey::Other, Some(Key::Char('q'))),
                (RawKey::Other, Some(Key::Char('r'))),
                (RawKey::Other, Some(Key::Right)),
                (RawKey::Other, Some(Key::Up)),
            ][rng.below(11) as usize];
            RawInput::Key(KeyEvent {
                raw,
                key: k,
                pressed: rng.coin(),
                // Modificateurs quelconques, touche système comprise : un
                // pilote menteur ne doit rien obtenir.
                mods: Mods {
                    shift: rng.coin(),
                    ctrl: rng.coin(),
                    alt: rng.coin(),
                    logo: rng.coin(),
                    repeat: false,
                },
            })
        }
    }
}

#[test]
fn global_shortcuts_are_never_delivered_whatever_the_input() {
    let mut rng = Rng::from_env(0x00a1_7ab5);
    let mut s = seat();
    // Automate témoin, nourri des mêmes touches : il dit ce qui peut être
    // livré.
    let mut oracle = GlobalKeys::new();
    let mut ids: Vec<WindowId> = Vec::new();
    let rounds = if cfg!(miri) { 400 } else { 200_000 };
    let (mut keys, mut swallowed, mut globals, mut powers) = (0u32, 0u32, 0u32, 0u32);
    for _ in 0..rounds {
        // De temps en temps, le bureau change sous les entrées.
        match rng.below(40) {
            0 if ids.len() < 6 => {
                let size = Size::new(200 + rng.below(600) as u32, 150 + rng.below(400) as u32);
                ids.extend(s.open(size, Size::new(0, 0)));
            }
            1 if !ids.is_empty() => {
                let w = ids.swap_remove(rng.below(ids.len() as u64) as usize);
                s.close(w);
            }
            2 => {
                if s.mode() == Mode::Switcher {
                    oracle.end_switching();
                }
                s.set_mode(Mode::Normal);
            }
            _ => {}
        }
        let _ = events(&mut s);
        let input = random_input(&mut rng);
        let mode = s.mode();
        let focused = s.stack().focused();
        // Une manœuvre au clavier ne vient que d'une touche appuyée, la
        // touche Silex tenue selon l'automate (pas selon le pilote).
        let managing = matches!(input, RawInput::Key(k) if k.pressed && k.raw == RawKey::Other)
            && oracle.silex_held()
            && mode == Mode::Normal;
        let deliverable = match input {
            RawInput::Key(k) => {
                let v = oracle.key(k.raw, k.pressed);
                Some(v.deliver && k.pressed && k.key.is_some())
            }
            RawInput::Text(_) => Some(!oracle.switching() && !oracle.silex_held()),
            RawInput::KeyboardLost => {
                oracle.reset();
                None
            }
            RawInput::PointerDown(..) => {
                oracle.pointer();
                None
            }
            _ => None,
        };
        s.handle(input);
        assert_eq!(*s.keys(), oracle, "le poste nourrit l'automate de tout");
        for e in events(&mut s) {
            match e {
                Event::Global(_) => globals += 1,
                Event::PowerOff => {
                    assert!(managing, "{input:?} demande l'arrêt");
                    powers += 1;
                }
                Event::Lock => {
                    assert!(matches!(input, RawInput::Key(k) if k.pressed));
                    assert!(oracle.silex_held(), "{input:?} verrouille");
                }
                Event::Help(w) => panic!("{w:?} n'a pas d'aide"),
                Event::Client { window, event } => {
                    assert!(s.stack().contains(window), "livré à une fenêtre morte");
                    if event == ClientEvent::CloseRequested
                        && !matches!(input, RawInput::PointerUp(..))
                    {
                        assert!(managing, "{input:?} demande une fermeture");
                    }
                    if let ClientEvent::Input(Input::KeyDown(_, m)) = event {
                        assert_eq!(deliverable, Some(true), "{input:?} livrée");
                        assert!(
                            !m.logo,
                            "la touche système n'est jamais un modificateur livré"
                        );
                        assert_eq!((mode, focused), (Mode::Normal, Some(window)));
                        keys += 1;
                    }
                    if let ClientEvent::Input(Input::Text(_)) = event {
                        assert_eq!(deliverable, Some(true), "{input:?} livré");
                        assert_eq!((mode, focused), (Mode::Normal, Some(window)));
                    }
                    if let ClientEvent::Input(
                        Input::PointerDown(..) | Input::PointerMove(_) | Input::Wheel { .. },
                    ) = event
                    {
                        assert_eq!(s.mode(), Mode::Normal, "surface modale traversée");
                    }
                }
                Event::Overlay(Input::KeyDown(k, m)) => {
                    // Le sélecteur reçoit en plus ses touches de déplacement,
                    // que le moteur avale tant qu'il est ouvert.
                    let moves = matches!(
                        k,
                        Key::Left | Key::Right | Key::Home | Key::End | Key::Enter
                    );
                    assert!(deliverable == Some(true) || (mode == Mode::Switcher && moves));
                    assert!(!m.logo);
                }
                Event::Overlay(_) | Event::Panel(_) => {}
            }
        }
        if deliverable == Some(false) {
            swallowed += 1;
        }
        // La pile reste saine sous les saisies.
        if let Some(f) = s.stack().focused() {
            assert_eq!(s.stack().order().last(), Some(&f));
        }
    }
    if !cfg!(miri) {
        assert!(
            keys > 1000 && swallowed > 1000 && globals > 1000 && powers > 10,
            "{keys} {swallowed} {globals} {powers}"
        );
    }
}

/// Touche appuyée, la touche Silex tenue (et Maj, si `shift`).
fn with_silex(k: Key, shift: bool) -> RawInput {
    RawInput::Key(KeyEvent {
        raw: RawKey::Other,
        key: Some(k),
        pressed: true,
        mods: Mods {
            logo: true,
            shift,
            ..Mods::NONE
        },
    })
}

/// Le « ? » n'existe que pour une fenêtre qui a une aide, à gauche de
/// « réduire », et jamais sur une surface du système ; le bouton et Silex + H
/// demandent la même chose, sans rien livrer à l'application.
#[test]
fn the_help_button_is_only_there_when_asked() {
    let mut s = seat();
    let a = open(&mut s, 200, 100, 400, 300);
    let rect = |s: &Seat, b| s.stack().button_rect(a, b);
    assert_eq!(rect(&s, FrameButton::Help), None);
    s.handle(key(RawKey::Silex, None, true));
    s.handle(with_silex(Key::Char('h'), false));
    s.handle(key(RawKey::Silex, None, false));
    assert_eq!(events(&mut s), [], "sans aide, rien");

    s.set_help(a, true);
    assert!(s.chrome(a).unwrap().help);
    let mark = rect(&s, FrameButton::Help).unwrap();
    assert_eq!(mark.x1(), rect(&s, FrameButton::Minimize).unwrap().x0());
    s.handle(key(RawKey::Silex, None, true));
    s.handle(with_silex(Key::Char('h'), false));
    s.handle(key(RawKey::Silex, None, false));
    assert_eq!(events(&mut s), [Event::Help(a)]);
    click(&mut s, Point::new(mark.x0() + 16, mark.y0() + 14));
    assert!(events(&mut s).contains(&Event::Help(a)));

    let system = s.open_fixed(Size::new(300, 200), Size::new(0, 0)).unwrap();
    s.set_help(system, true);
    assert_eq!(s.stack().button_rect(system, FrameButton::Help), None);
}

/// Tout le bureau sans souris : la touche Silex tenue, les flèches
/// déplacent la fenêtre qui a le clavier, Maj + flèches la redimensionnent,
/// Entrée l'agrandit, R la réduit, Q demande sa fermeture, Maj + Q demande
/// l'arrêt. Rien de tout cela n'arrive à l'application.
#[test]
fn the_keyboard_alone_moves_resizes_and_closes_the_focused_window() {
    let mut s = seat();
    let back = open(&mut s, 700, 300, 300, 200);
    let a = open(&mut s, 200, 100, 400, 300);
    let rect = |s: &Seat, id| s.stack().rect(id).unwrap();
    s.handle(key(RawKey::Silex, None, true));
    // Déplacer.
    s.handle(with_silex(Key::Right, false));
    assert_eq!(rect(&s, a).origin(), Point::new(200 + KEY_STEP, 100));
    s.handle(with_silex(Key::Down, false));
    assert_eq!(
        rect(&s, a).origin(),
        Point::new(200 + KEY_STEP, 100 + KEY_STEP)
    );
    s.handle(with_silex(Key::Left, false));
    s.handle(with_silex(Key::Up, false));
    assert_eq!(rect(&s, a), Rect::from_ltrb(200, 100, 600, 400));
    assert_eq!(rect(&s, back).origin(), Point::new(700, 300), "elle seule");
    assert_eq!(events(&mut s), [], "rien à l'application");
    // Jamais hors de portée : la barre de titre reste saisissable.
    for _ in 0..200 {
        s.handle(with_silex(Key::Left, false));
        s.handle(with_silex(Key::Up, false));
    }
    let r = rect(&s, a);
    let area = s.stack().area();
    assert!(r.x1() >= area.x0() + KEEP && r.y0() >= area.y0(), "{r:?}");
    for _ in 0..200 {
        s.handle(with_silex(Key::Right, false));
        s.handle(with_silex(Key::Down, false));
    }
    let r = rect(&s, a);
    assert!(r.x0() <= area.x1() - KEEP && r.y0() < area.y1(), "{r:?}");
    s.handle(key(RawKey::Silex, None, false));
    assert_eq!(s.mode(), Mode::Normal, "pas de lanceur après un raccourci");
    let _ = events(&mut s);
    // Redimensionner : le coin bas côté fin suit les flèches.
    let a = open(&mut s, 200, 100, 400, 300);
    s.handle(key(RawKey::Silex, None, true));
    s.handle(key(RawKey::Shift, None, true));
    s.handle(with_silex(Key::Right, true));
    s.handle(with_silex(Key::Down, true));
    assert_eq!(
        rect(&s, a),
        Rect::from_ltrb(200, 100, 600 + KEY_STEP, 400 + KEY_STEP)
    );
    // L'application apprend sa nouvelle taille, et rien d'autre.
    let told = events(&mut s);
    assert!(!told.is_empty());
    assert!(told.iter().all(|e| matches!(
        e,
        Event::Client {
            window,
            event: ClientEvent::Resized(_)
        } if *window == a
    )));
    for _ in 0..200 {
        s.handle(with_silex(Key::Left, true));
        s.handle(with_silex(Key::Up, true));
    }
    let r = rect(&s, a);
    assert_eq!(
        r.origin(),
        Point::new(200, 100),
        "le coin haut ne bouge pas"
    );
    assert_eq!((r.width(), r.height()), MIN_SIZE);
    s.handle(key(RawKey::Shift, None, false));
    let _ = events(&mut s);
    // Entrée : agrandir, puis restaurer.
    s.handle(with_silex(Key::Enter, false));
    assert!(s.stack().is_maximized(a));
    assert_eq!(rect(&s, a), area);
    // Agrandie, elle ne se déplace pas.
    s.handle(with_silex(Key::Right, false));
    assert_eq!(rect(&s, a), area);
    s.handle(with_silex(Key::Enter, false));
    assert!(!s.stack().is_maximized(a));
    assert_eq!(rect(&s, a), r);
    let _ = events(&mut s);
    // Q : la fermeture est demandée à l'application, pas imposée.
    s.handle(with_silex(Key::Char('q'), false));
    assert_eq!(
        events(&mut s),
        [Event::Client {
            window: a,
            event: ClientEvent::CloseRequested
        }]
    );
    assert!(s.stack().contains(a));
    // R : réduire ; le clavier passe à la fenêtre suivante.
    s.handle(with_silex(Key::Char('r'), false));
    assert!(s.stack().is_minimized(a));
    assert_ne!(s.stack().focused(), Some(a));
    let _ = events(&mut s);
    // Maj + Q : la demande d'arrêt, même sans fenêtre.
    s.handle(with_silex(Key::Char('q'), true));
    assert_eq!(events(&mut s), [Event::PowerOff]);
    // Une autre lettre : rien.
    s.handle(with_silex(Key::Char('x'), false));
    assert_eq!(events(&mut s), []);
    // La touche Silex relâchée après un raccourci n'ouvre pas le lanceur.
    s.handle(key(RawKey::Silex, None, false));
    assert_eq!(s.mode(), Mode::Normal);
    // Sans la touche Silex, les mêmes touches vont à l'application.
    let front = s.stack().focused().unwrap();
    let _ = events(&mut s);
    tap(&mut s, RawKey::Other, Some(Key::Right));
    assert_eq!(
        events(&mut s),
        [to(front, Input::KeyDown(Key::Right, Mods::NONE))]
    );
    // Lanceur ouvert : les raccourcis de fenêtre ne font rien.
    tap(&mut s, RawKey::Silex, None);
    assert_eq!(s.mode(), Mode::Launcher);
    let before = rect(&s, front);
    s.handle(key(RawKey::Silex, None, true));
    s.handle(with_silex(Key::Right, false));
    assert_eq!(rect(&s, front), before);
}

/// Une surface du système s'ouvre au centre, sans réduire, agrandir ni
/// redimensionner : seul le bouton de fermeture répond.
#[test]
fn a_system_surface_is_centered_and_only_closes() {
    let mut s = seat();
    let id = s
        .open_fixed(Size::new(400, 300), Size::new(300, 200))
        .unwrap();
    let area = s.stack().area();
    let r = s.stack().rect(id).unwrap();
    let (cx, cy) = ((area.x0() + area.x1()) / 2, (area.y0() + area.y1()) / 2);
    assert!(
        (r.x0() + r.x1()) / 2 - cx <= 1 && (cx - (r.x0() + r.x1()) / 2) <= 1,
        "{r:?}"
    );
    assert!(
        (r.y0() + r.y1()) / 2 - cy <= 1 && (cy - (r.y0() + r.y1()) / 2) <= 1,
        "{r:?}"
    );
    assert!(s.chrome(id).unwrap().fixed);
    // Ni réduire ni agrandir : sans effet.
    assert!(s.stack().button_rect(id, FrameButton::Minimize).is_none());
    assert!(s.stack().button_rect(id, FrameButton::Maximize).is_none());
    assert!(s.stack().button_rect(id, FrameButton::Close).is_some());
    s.minimize(id);
    s.toggle_maximize(id);
    assert_eq!(s.stack().rect(id), Some(r));
    assert!(!s.stack().is_minimized(id) && !s.stack().is_maximized(id));
    // Pas de poignée : le bord ne redimensionne pas.
    let edge = Point::new(r.x1() - 1, r.y0() + 100);
    s.handle(RawInput::PointerDown(edge, Button::Primary));
    s.handle(RawInput::PointerMove(Point::new(edge.x + 60, edge.y)));
    s.handle(RawInput::PointerUp(
        Point::new(edge.x + 60, edge.y),
        Button::Primary,
    ));
    assert_eq!(s.stack().rect(id), Some(r));
    // Une fenêtre ordinaire garde ses trois boutons.
    let w = s.open(Size::new(400, 300), Size::new(0, 0)).unwrap();
    assert!(!s.chrome(w).unwrap().fixed);
    assert!(s.stack().button_rect(w, FrameButton::Minimize).is_some());
}

/// Une surface du système reste devant et garde le clavier, quoi que
/// fassent les applications.
#[test]
fn a_system_window_is_never_covered_and_keeps_the_keyboard() {
    let mut s = seat();
    let a = open(&mut s, 100, 100, 400, 300);
    let first = s
        .open_fixed(Size::new(400, 300), Size::new(300, 200))
        .unwrap();
    let second = s
        .open_fixed(Size::new(400, 300), Size::new(300, 200))
        .unwrap();
    assert_eq!(s.stack().order(), [a, first, second]);
    assert_eq!(s.stack().focused(), Some(second));
    let b = open(&mut s, 600, 100, 400, 300);
    assert!(s.focus(a));
    assert_eq!(s.stack().order(), [b, a, first, second]);
    assert_eq!(s.stack().focused(), Some(second));
    assert_eq!(s.stack().recent()[0], a, "l'usage récent suit la demande");
    assert!(s.close(second));
    assert_eq!(s.stack().focused(), Some(first));
    assert!(s.close(first));
    assert!(s.focus(b));
    assert_eq!(s.stack().focused(), Some(b));
}

fn alt_tab(s: &mut Seat) {
    s.handle(key(RawKey::Alt, None, true));
    tap(s, RawKey::Tab, Some(Key::Tab));
}

/// Tant qu'une surface du système est là, rien ne s'ouvre par-dessus elle et
/// tout ce qui se tape lui revient : ni la touche Silex, ni Alt-Tab, ni une
/// demande du panneau ([`Seat::set_mode`]), ni un agrandissement.
#[test]
fn nothing_opens_over_a_system_surface_and_it_gets_every_key() {
    let mut s = seat();
    let a = open(&mut s, 100, 100, 400, 300);
    let prompt = s
        .open_fixed(Size::new(400, 300), Size::new(300, 200))
        .unwrap();
    let _ = events(&mut s);
    let typed = |s: &mut Seat, why: &str| {
        let _ = events(s);
        s.handle(key(RawKey::Other, Some(Key::Enter), true));
        s.handle(RawInput::Text('x'));
        assert_eq!(
            events(s),
            [
                to(prompt, Input::KeyDown(Key::Enter, Mods::NONE)),
                to(prompt, Input::Text('x')),
            ],
            "{why}"
        );
    };
    tap(&mut s, RawKey::Silex, None);
    assert_eq!(s.mode(), Mode::Normal, "touche Silex");
    typed(&mut s, "touche Silex");
    for mode in [Mode::Launcher, Mode::Switcher] {
        s.set_mode(mode);
        assert_eq!(s.mode(), Mode::Normal, "{mode:?}");
        typed(&mut s, "set_mode");
    }
    alt_tab(&mut s);
    assert_eq!(s.mode(), Mode::Normal, "Alt-Tab");
    assert!(
        !events(&mut s).iter().any(|e| matches!(e, Event::Global(_))),
        "un raccourci refusé n'est pas annoncé"
    );
    // Alt encore tenu, puis relâché : aucun choix périmé n'est validé.
    typed(&mut s, "Alt tenu");
    s.handle(key(RawKey::Alt, None, false));
    assert!(!events(&mut s).iter().any(|e| matches!(e, Event::Global(_))));
    let before = s.stack().rect(a);
    s.toggle_maximize(a);
    assert_eq!(s.stack().rect(a), before, "agrandie sous l'invite");
    // L'invite partie, tout revient.
    s.close(prompt);
    tap(&mut s, RawKey::Silex, None);
    assert_eq!(s.mode(), Mode::Launcher);
}

/// Le lanceur ou le sélecteur ouvert se ferme dès qu'une surface du système
/// s'ouvre ; Alt encore tenu ne valide rien.
#[test]
fn a_system_surface_closes_what_was_open_over_the_desktop() {
    for switcher in [false, true] {
        let mut s = seat();
        open(&mut s, 100, 100, 400, 300);
        if switcher {
            alt_tab(&mut s);
        } else {
            tap(&mut s, RawKey::Silex, None);
        }
        assert_ne!(s.mode(), Mode::Normal);
        let prompt = s
            .open_fixed(Size::new(400, 300), Size::new(300, 200))
            .unwrap();
        assert_eq!(s.mode(), Mode::Normal);
        let _ = events(&mut s);
        s.handle(RawInput::Text('x'));
        assert_eq!(events(&mut s), [to(prompt, Input::Text('x'))]);
        s.handle(key(RawKey::Alt, None, false));
        assert!(!events(&mut s).iter().any(|e| matches!(e, Event::Global(_))));
    }
}

/// Une fenêtre qu'on déplace ou qu'on étire, bouton tenu, ne suit plus le
/// pointeur dès qu'une surface du système s'ouvre ; le bouton relâché n'agit
/// sur rien.
#[test]
fn a_system_surface_drops_the_window_being_dragged() {
    for resize in [false, true] {
        let mut s = seat();
        let a = open(&mut s, 100, 100, 400, 300);
        let from = if resize {
            Point::new(498, 250)
        } else {
            Point::new(200, 110)
        };
        s.handle(RawInput::PointerDown(from, Button::Primary));
        s.handle(RawInput::PointerMove(Point::new(from.x + 20, from.y)));
        let held = s.stack().rect(a).unwrap();
        assert_ne!(held, Rect::from_ltrb(100, 100, 500, 400), "saisie");
        assert_eq!(s.mode(), Mode::Normal);
        let prompt = s
            .open_fixed(Size::new(400, 300), Size::new(300, 200))
            .unwrap();
        s.handle(RawInput::PointerMove(Point::new(from.x + 200, from.y)));
        s.handle(RawInput::PointerUp(
            Point::new(from.x + 200, from.y),
            Button::Primary,
        ));
        assert_eq!(s.stack().rect(a), Some(held), "lâchée");
        assert_eq!(s.stack().focused(), Some(prompt));
    }
}

/// Une surface du système reste tout entière à l'écran, au pointeur comme au
/// clavier : son champ et ses boutons ne se glissent pas dehors.
#[test]
fn a_system_surface_is_never_dragged_out_of_the_screen() {
    let mut s = seat();
    let id = s
        .open_fixed(Size::new(400, 300), Size::new(300, 200))
        .unwrap();
    let area = s.stack().area();
    for to in [(5000, 5000), (-5000, -5000), (5000, -5000), (-5000, 5000)] {
        let r = s.stack().rect(id).unwrap();
        let title = Point::new(r.x0() + 40, r.y0() + 10);
        s.handle(RawInput::PointerDown(title, Button::Primary));
        s.handle(RawInput::PointerMove(Point::new(to.0, to.1)));
        s.handle(RawInput::PointerUp(Point::new(to.0, to.1), Button::Primary));
        let moved = s.stack().rect(id).unwrap();
        assert_ne!(moved, r, "elle se déplace encore");
        assert_eq!(moved.size(), r.size());
        assert_eq!(area.union(&moved), area, "{moved:?} hors de {area:?}");
    }
}
