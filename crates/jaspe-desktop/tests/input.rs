//! Des événements des pilotes (usages HID, déplacements relatifs ou
//! absolus) aux entrées du poste.
#![allow(clippy::cast_possible_truncation)]

use jaspe_desktop::{
    DeviceEvent, Devices, KeyEvent, Layout, Mouse, REPEAT_DELAY_MS, REPEAT_INTERVAL_MS, RawInput,
    WHEEL_LINE, WHEEL_NOTCH,
};
use jaspe_geom::{Point, Size};
use jaspe_testkit::Rng;
use jaspe_ui::{Button, Key, Mods, RawKey};

const SCREEN: Size = Size::new(800, 600);

fn press(d: &mut Devices, usage: u8) -> Vec<RawInput> {
    d.feed(DeviceEvent::Key {
        usage,
        pressed: true,
    })
    .collect()
}

fn release(d: &mut Devices, usage: u8) -> Vec<RawInput> {
    d.feed(DeviceEvent::Key {
        usage,
        pressed: false,
    })
    .collect()
}

fn key(raw: RawKey, key: Option<Key>, pressed: bool, mods: Mods) -> RawInput {
    RawInput::Key(KeyEvent {
        raw,
        key,
        pressed,
        mods,
    })
}

/// Rien que la répétition.
const HELD: Mods = Mods {
    repeat: true,
    ..Mods::NONE
};

const SHIFT: Mods = Mods {
    shift: true,
    ..Mods::NONE
};

#[test]
fn letters_follow_the_layout_and_type_text() {
    // Usage 0x14 : la touche Q d'un clavier américain, A d'un AZERTY.
    let mut us = Devices::new(SCREEN, Layout::Us);
    assert_eq!(
        press(&mut us, 0x14),
        [
            key(RawKey::Other, Some(Key::Char('q')), true, Mods::NONE),
            RawInput::Text('q')
        ]
    );
    assert_eq!(
        release(&mut us, 0x14),
        [key(RawKey::Other, Some(Key::Char('q')), false, Mods::NONE)]
    );
    let mut fr = Devices::new(SCREEN, Layout::Fr);
    assert_eq!(press(&mut fr, 0x14).last(), Some(&RawInput::Text('a')));
    release(&mut fr, 0x14);
    // Maj : la majuscule ; la touche du raccourci reste la lettre.
    assert_eq!(
        press(&mut fr, 0xE1),
        [key(RawKey::Shift, None, true, SHIFT)]
    );
    assert_eq!(
        press(&mut fr, 0x14),
        [
            key(RawKey::Other, Some(Key::Char('a')), true, SHIFT),
            RawInput::Text('A')
        ]
    );
    // AZERTY : les chiffres sont en Maj, « é » sans.
    assert_eq!(press(&mut fr, 0x1F).last(), Some(&RawInput::Text('2')));
    release(&mut fr, 0xE1);
    assert_eq!(press(&mut fr, 0x1F).last(), Some(&RawInput::Text('é')));
    // AltGr (Alt de droite) : le troisième niveau, et ce n'est pas Alt.
    assert_eq!(
        press(&mut fr, 0xE6),
        [key(RawKey::Other, None, true, Mods::NONE)]
    );
    assert_eq!(press(&mut fr, 0x27).last(), Some(&RawInput::Text('@')));
    release(&mut fr, 0xE6);
    assert_eq!(press(&mut us, 0x27).last(), Some(&RawInput::Text('0')));
}

#[test]
fn caps_lock_turns_letters_only() {
    let mut d = Devices::new(SCREEN, Layout::Us);
    press(&mut d, 0x39);
    release(&mut d, 0x39);
    assert_eq!(press(&mut d, 0x04).last(), Some(&RawInput::Text('A')));
    assert_eq!(press(&mut d, 0x1E).last(), Some(&RawInput::Text('1')));
    press(&mut d, 0x39);
    assert_eq!(press(&mut d, 0x04).last(), Some(&RawInput::Text('a')));
}

#[test]
fn named_keys_and_modifiers_reach_the_seat_as_it_expects_them() {
    let mut d = Devices::new(SCREEN, Layout::Us);
    assert_eq!(
        press(&mut d, 0xE3),
        [key(
            RawKey::Silex,
            None,
            true,
            Mods {
                logo: true,
                ..Mods::NONE
            }
        )]
    );
    assert_eq!(
        release(&mut d, 0xE3),
        [key(RawKey::Silex, None, false, Mods::NONE)]
    );
    // La touche système de droite (dernier des huit modificateurs) aussi.
    assert_eq!(
        press(&mut d, 0xE7),
        [key(
            RawKey::Silex,
            None,
            true,
            Mods {
                logo: true,
                ..Mods::NONE
            }
        )]
    );
    assert_eq!(
        release(&mut d, 0xE7),
        [key(RawKey::Silex, None, false, Mods::NONE)]
    );
    let alt = Mods {
        alt: true,
        ..Mods::NONE
    };
    assert_eq!(press(&mut d, 0xE2), [key(RawKey::Alt, None, true, alt)]);
    assert_eq!(
        press(&mut d, 0x2B),
        [key(RawKey::Tab, Some(Key::Tab), true, alt)]
    );
    // Alt tenu : la lettre est une touche, pas du texte.
    assert_eq!(
        press(&mut d, 0x04),
        [key(RawKey::Other, Some(Key::Char('a')), true, alt)]
    );
    release(&mut d, 0xE2);
    for (usage, raw, k) in [
        (0x28, RawKey::Other, Key::Enter),
        (0x29, RawKey::Escape, Key::Escape),
        (0x2A, RawKey::Other, Key::Backspace),
        (0x4C, RawKey::Other, Key::Delete),
        (0x4F, RawKey::Other, Key::Right),
        (0x50, RawKey::Other, Key::Left),
        (0x51, RawKey::Other, Key::Down),
        (0x52, RawKey::Other, Key::Up),
        (0x4A, RawKey::Other, Key::Home),
        (0x4D, RawKey::Other, Key::End),
        (0x4B, RawKey::Other, Key::PageUp),
        (0x4E, RawKey::Other, Key::PageDown),
    ] {
        assert_eq!(
            press(&mut d, usage),
            [key(raw, Some(k), true, Mods::NONE)],
            "usage {usage:#x}"
        );
    }
    // Espace : la touche et son texte.
    assert_eq!(
        press(&mut d, 0x2C),
        [
            key(RawKey::Other, Some(Key::Space), true, Mods::NONE),
            RawInput::Text(' ')
        ]
    );
    // Contrôle : le raccourci, sans texte.
    let ctrl = Mods {
        ctrl: true,
        ..Mods::NONE
    };
    press(&mut d, 0xE0);
    assert_eq!(
        press(&mut d, 0x06),
        [key(RawKey::Other, Some(Key::Char('c')), true, ctrl)]
    );
    // Clavier perdu : plus aucun modificateur tenu.
    assert_eq!(
        d.feed(DeviceEvent::KeyboardLost).collect::<Vec<_>>(),
        [RawInput::KeyboardLost]
    );
    assert_eq!(d.mods(), Mods::NONE);
    // Usage inconnu : une touche sans nom, jamais de texte.
    assert_eq!(
        press(&mut d, 0xA5),
        [key(RawKey::Other, None, true, Mods::NONE)]
    );
}

#[test]
fn the_pointer_stays_on_the_screen() {
    let mut d = Devices::new(SCREEN, Layout::Us);
    assert_eq!(d.pointer(), Point::new(400, 300));
    let moved = |d: &mut Devices, e| d.feed(e).collect::<Vec<_>>();
    assert_eq!(
        moved(&mut d, DeviceEvent::Motion { dx: 10, dy: -20 }),
        [RawInput::PointerMove(Point::new(410, 280))]
    );
    assert_eq!(
        moved(
            &mut d,
            DeviceEvent::Motion {
                dx: i32::MAX,
                dy: i32::MIN
            }
        ),
        [RawInput::PointerMove(Point::new(799, 0))]
    );
    // Sans déplacement réel, rien n'est dit.
    assert!(moved(&mut d, DeviceEvent::Motion { dx: 5, dy: -5 }).is_empty());
    // Position absolue (tablette) : ramenée à l'écran.
    assert_eq!(
        moved(
            &mut d,
            DeviceEvent::Position {
                x: 16384,
                y: 32767,
                max_x: 32767,
                max_y: 32767
            }
        ),
        [RawInput::PointerMove(Point::new(399, 599))]
    );
    assert_eq!(
        moved(
            &mut d,
            DeviceEvent::Button {
                button: Button::Primary,
                pressed: true
            }
        ),
        [RawInput::PointerDown(Point::new(399, 599), Button::Primary)]
    );
    assert_eq!(
        moved(
            &mut d,
            DeviceEvent::Button {
                button: Button::Primary,
                pressed: false
            }
        ),
        [RawInput::PointerUp(Point::new(399, 599), Button::Primary)]
    );
    assert_eq!(
        moved(&mut d, DeviceEvent::Wheel { dx: 1, dy: -3 }),
        [RawInput::Wheel {
            at: Point::new(399, 599),
            dx: 60,
            dy: -180
        }],
        "le périphérique compte en crans, l'interface en pixels"
    );
    assert_eq!(
        moved(
            &mut d,
            DeviceEvent::Wheel {
                dx: i32::MIN,
                dy: i32::MAX
            }
        ),
        [RawInput::Wheel {
            at: Point::new(399, 599),
            dx: i32::MIN,
            dy: i32::MAX
        }]
    );
    // L'écran rétrécit : le pointeur y est ramené.
    d.set_screen(Size::new(100, 50));
    assert_eq!(d.pointer(), Point::new(99, 49));
    d.set_screen(Size::new(0, 0));
    assert_eq!(d.pointer(), Point::ORIGIN);
}

#[test]
fn any_event_gives_bounded_sane_inputs() {
    let mut rng = Rng::from_env(7);
    let mut d = Devices::new(SCREEN, Layout::Fr);
    for _ in 0..if cfg!(miri) { 300 } else { 100_000 } {
        let e = match rng.below(6) {
            0 | 1 => DeviceEvent::Key {
                usage: rng.next_u32() as u8,
                pressed: rng.coin(),
            },
            2 => DeviceEvent::Motion {
                dx: rng.hostile_i32(),
                dy: rng.hostile_i32(),
            },
            3 => DeviceEvent::Position {
                x: rng.next_u32(),
                y: rng.next_u32(),
                max_x: rng.next_u32() >> rng.below(32),
                max_y: rng.next_u32() >> rng.below(32),
            },
            4 => DeviceEvent::Wheel {
                dx: rng.hostile_i32(),
                dy: rng.hostile_i32(),
            },
            _ => DeviceEvent::KeyboardLost,
        };
        // Au plus : la touche, l'accent d'une touche morte restée seule,
        // le caractère.
        assert!(d.feed(e).count() <= 3);
        // Le temps passe n'importe comment : une répétition au plus, qui
        // n'est jamais qu'un appui.
        if rng.below(4) == 0 {
            let repeated: Vec<RawInput> = d.tick(rng.next_u64()).collect();
            assert!(repeated.len() <= 3);
            assert!(repeated.iter().all(|i| match i {
                RawInput::Key(k) => k.pressed,
                RawInput::Text(_) => true,
                _ => false,
            }));
        }
        let p = d.pointer();
        assert!((0..800).contains(&p.x) && (0..600).contains(&p.y), "{p:?}");
    }
}

/// Caractères tapés par `inputs`.
fn text(inputs: &[RawInput]) -> Vec<char> {
    inputs
        .iter()
        .filter_map(|i| match i {
            RawInput::Text(c) => Some(*c),
            _ => None,
        })
        .collect()
}

/// Appui puis relâchement ; rend ce que l'appui a tapé.
fn tap_text(d: &mut Devices, usage: u8) -> Vec<char> {
    let typed = text(&press(d, usage));
    release(d, usage);
    typed
}

#[test]
fn dead_keys_compose_accented_letters() {
    let mut fr = Devices::new(SCREEN, Layout::Fr);
    // « ^ » ne tape rien : il attend la lettre. La touche du raccourci
    // reste « ^ ».
    assert_eq!(
        press(&mut fr, 0x2F),
        [key(RawKey::Other, Some(Key::Char('^')), true, Mods::NONE)]
    );
    release(&mut fr, 0x2F);
    // « e » (usage 0x08) : « ê », un seul caractère.
    assert_eq!(
        press(&mut fr, 0x08),
        [
            key(RawKey::Other, Some(Key::Char('e')), true, Mods::NONE),
            RawInput::Text('ê')
        ]
    );
    release(&mut fr, 0x08);
    // L'accent est consommé.
    assert_eq!(tap_text(&mut fr, 0x08), ['e']);
    // Chaque voyelle, en minuscule.
    for (usage, composed) in [(0x14, 'â'), (0x0C, 'î'), (0x12, 'ô'), (0x18, 'û')] {
        assert_eq!(tap_text(&mut fr, 0x2F), []);
        assert_eq!(tap_text(&mut fr, usage), [composed]);
    }
    // Maj + « ^ » : le tréma ; Maj relâchée puis « i » : « ï ».
    press(&mut fr, 0xE1);
    assert_eq!(tap_text(&mut fr, 0x2F), []);
    release(&mut fr, 0xE1);
    assert_eq!(tap_text(&mut fr, 0x0C), ['ï']);
    // « ^ » puis Maj + « e » : « Ê » (un modificateur n'annule rien).
    assert_eq!(tap_text(&mut fr, 0x2F), []);
    press(&mut fr, 0xE1);
    assert_eq!(tap_text(&mut fr, 0x08), ['Ê']);
    // Tréma puis Maj + « u » : « Ü ».
    assert_eq!(tap_text(&mut fr, 0x2F), []);
    assert_eq!(tap_text(&mut fr, 0x18), ['Ü']);
    release(&mut fr, 0xE1);
    // « ^ » puis Espace : l'accent seul.
    assert_eq!(tap_text(&mut fr, 0x2F), []);
    assert_eq!(tap_text(&mut fr, 0x2C), ['^']);
    // « ^ » deux fois : l'accent seul, une fois.
    assert_eq!(tap_text(&mut fr, 0x2F), []);
    assert_eq!(tap_text(&mut fr, 0x2F), ['^']);
    assert_eq!(tap_text(&mut fr, 0x08), ['e']);
    // « ^ » puis une lettre sans accent circonflexe : l'accent, puis la
    // lettre — rien n'est perdu.
    assert_eq!(tap_text(&mut fr, 0x2F), []);
    assert_eq!(tap_text(&mut fr, 0x0E), ['^', 'k']);
    // Une touche qui ne tape rien (flèche) laisse l'accent en attente ;
    // Échap l'annule ; la perte du clavier aussi.
    assert_eq!(tap_text(&mut fr, 0x2F), []);
    assert_eq!(tap_text(&mut fr, 0x4F), []);
    assert_eq!(tap_text(&mut fr, 0x08), ['ê']);
    assert_eq!(tap_text(&mut fr, 0x2F), []);
    assert_eq!(tap_text(&mut fr, 0x29), []);
    assert_eq!(tap_text(&mut fr, 0x08), ['e']);
    assert_eq!(tap_text(&mut fr, 0x2F), []);
    fr.feed(DeviceEvent::KeyboardLost).for_each(drop);
    assert_eq!(tap_text(&mut fr, 0x08), ['e']);
    // Ctrl + « ^ » n'arme rien (c'est un raccourci, pas une frappe).
    press(&mut fr, 0xE0);
    assert_eq!(tap_text(&mut fr, 0x2F), []);
    release(&mut fr, 0xE0);
    assert_eq!(tap_text(&mut fr, 0x08), ['e']);
    // Clavier américain : la même touche tape « [ », aucune touche morte.
    let mut us = Devices::new(SCREEN, Layout::Us);
    assert_eq!(tap_text(&mut us, 0x2F), ['[']);
    assert_eq!(tap_text(&mut us, 0x08), ['e']);
}

#[test]
fn a_held_key_repeats_after_a_delay() {
    let a = [
        key(RawKey::Other, Some(Key::Char('a')), true, Mods::NONE),
        RawInput::Text('a'),
    ];
    // Répété, l'appui le dit.
    let again = [
        key(RawKey::Other, Some(Key::Char('a')), true, HELD),
        RawInput::Text('a'),
    ];
    let mut d = Devices::new(SCREEN, Layout::Us);
    d.set_releases(true);
    assert_eq!(d.deadline(), None);
    assert_eq!(d.tick(0).count(), 0);
    assert_eq!(press(&mut d, 0x04), a);
    // Le premier passage du temps après l'appui date l'appui.
    assert_eq!(d.tick(1_000).count(), 0);
    assert_eq!(d.deadline(), Some(1_000 + REPEAT_DELAY_MS));
    assert_eq!(d.tick(1_000 + REPEAT_DELAY_MS - 1).count(), 0);
    let first = 1_000 + REPEAT_DELAY_MS;
    assert_eq!(d.tick(first).collect::<Vec<_>>(), again);
    assert_eq!(d.deadline(), Some(first + REPEAT_INTERVAL_MS));
    assert_eq!(d.tick(first + 1).count(), 0);
    assert_eq!(
        d.tick(first + REPEAT_INTERVAL_MS).collect::<Vec<_>>(),
        again
    );
    // En retard : une seule répétition, la suivante comptée d'ici.
    assert_eq!(d.tick(9_000).collect::<Vec<_>>(), again);
    assert_eq!(d.deadline(), Some(9_000 + REPEAT_INTERVAL_MS));
    // Maj enfoncée en route : la répétition suit (« A »), Maj ne répète pas.
    press(&mut d, 0xE1);
    assert_eq!(text(&d.tick(10_000).collect::<Vec<_>>()), ['A']);
    release(&mut d, 0xE1);
    // Une autre touche : c'est elle qui répète, après un nouveau délai.
    press(&mut d, 0x05);
    assert_eq!(d.tick(11_000).count(), 0);
    assert_eq!(d.deadline(), Some(11_000 + REPEAT_DELAY_MS));
    assert_eq!(
        text(&d.tick(11_000 + REPEAT_DELAY_MS).collect::<Vec<_>>()),
        ['b']
    );
    // Relâcher l'ancienne ne l'arrête pas ; relâcher celle qui répète, si.
    release(&mut d, 0x04);
    assert_eq!(text(&d.tick(20_000).collect::<Vec<_>>()), ['b']);
    release(&mut d, 0x05);
    assert_eq!(d.deadline(), None);
    assert_eq!(d.tick(30_000).count(), 0);
    // Un modificateur seul ne répète pas.
    press(&mut d, 0xE0);
    assert_eq!(d.tick(31_000).count(), 0);
    assert_eq!(d.deadline(), None);
    release(&mut d, 0xE0);
    // Une flèche répète (sans texte).
    press(&mut d, 0x4F);
    d.tick(40_000).for_each(drop);
    assert_eq!(
        d.tick(40_000 + REPEAT_DELAY_MS).collect::<Vec<_>>(),
        [key(RawKey::Other, Some(Key::Right), true, HELD)]
    );
    // La perte du clavier arrête tout.
    d.feed(DeviceEvent::KeyboardLost).for_each(drop);
    assert_eq!(d.deadline(), None);
    assert_eq!(d.tick(50_000).count(), 0);
    // Le temps qui recule ou déborde ne fait rien de travers.
    press(&mut d, 0x04);
    d.tick(u64::MAX - 1).for_each(drop);
    assert_eq!(d.deadline(), Some(u64::MAX));
    assert_eq!(d.tick(0).count(), 0);
    assert_eq!(d.tick(u64::MAX).count(), 2);
}

/// Un clavier qui répète lui-même (PS/2) envoie un nouvel appui d'une
/// touche déjà tenue : il est livré, et le bureau ne répète pas en plus.
#[test]
fn a_keyboard_that_repeats_by_itself_is_not_repeated_twice() {
    let mut d = Devices::new(SCREEN, Layout::Us);
    d.set_releases(true);
    press(&mut d, 0x04);
    d.tick(0).for_each(drop);
    assert_eq!(d.deadline(), Some(REPEAT_DELAY_MS));
    // Répétition du matériel, avant celle du bureau : dite répétée.
    let again = key(RawKey::Other, Some(Key::Char('a')), true, HELD);
    assert_eq!(press(&mut d, 0x04), [again, RawInput::Text('a')]);
    assert_eq!(d.deadline(), None);
    assert_eq!(d.tick(10_000).count(), 0);
    assert_eq!(text(&press(&mut d, 0x04)), ['a']);
    // Ce clavier répète : le bureau ne répète plus aucune de ses touches.
    release(&mut d, 0x04);
    let fresh = key(RawKey::Other, Some(Key::Char('b')), true, Mods::NONE);
    assert_eq!(press(&mut d, 0x05), [fresh, RawInput::Text('b')]);
    d.tick(20_000).for_each(drop);
    assert_eq!(d.deadline(), None);
    assert_eq!(d.tick(30_000).count(), 0);
    release(&mut d, 0x05);
    // Un autre clavier (le premier est perdu) : tout recommence.
    d.feed(DeviceEvent::KeyboardLost).for_each(drop);
    press(&mut d, 0x04);
    d.tick(40_000).for_each(drop);
    assert_eq!(d.deadline(), Some(40_000 + REPEAT_DELAY_MS));
    // Une touche morte ne répète pas.
    let mut fr = Devices::new(SCREEN, Layout::Fr);
    fr.set_releases(true);
    press(&mut fr, 0x2F);
    fr.tick(0).for_each(drop);
    assert_eq!(fr.deadline(), None);
}

/// Le clavier change de destinataire : la touche tenue ne répète plus, ne
/// dit rien si le clavier la renvoie, et compte à nouveau une fois
/// relâchée ; la touche morte est oubliée, les modificateurs restent tenus.
#[test]
fn a_held_key_says_nothing_to_the_next_receiver() {
    let mut d = Devices::new(SCREEN, Layout::Fr);
    d.set_releases(true);
    let key = |usage, pressed| DeviceEvent::Key { usage, pressed };
    let texts = |i: jaspe_desktop::Inputs| -> Vec<char> {
        i.filter_map(|r| match r {
            RawInput::Text(c) => Some(c),
            _ => None,
        })
        .collect()
    };
    d.feed(key(0x2F, true));
    d.feed(key(0x2F, false));
    d.feed(key(0xE1, true));
    d.hand_over();
    assert!(d.mods().shift, "Maj reste tenue");
    // Sans accent en attente : « E », pas « Ê ».
    assert_eq!(texts(d.feed(key(0x08, true))), ['E']);
    d.tick(0);
    assert!(d.deadline().is_some());
    d.hand_over();
    assert_eq!(d.deadline(), None);
    assert_eq!(d.tick(10_000).count(), 0);
    assert_eq!(d.feed(key(0x08, true)).count(), 0, "renvoyée");
    // Une autre touche compte tout de suite.
    assert_eq!(texts(d.feed(key(0x64, true))), ['>']);
    d.feed(key(0x08, false));
    assert_eq!(texts(d.feed(key(0x08, true))), ['E']);
    // Clavier perdu : plus rien n'est tenu.
    d.hand_over();
    d.feed(DeviceEvent::KeyboardLost);
    assert_eq!(texts(d.feed(key(0x08, true))), ['e']);
}

fn mouse(set: impl FnOnce(&mut Mouse)) -> Devices {
    let mut d = Devices::new(Size::new(2000, 2000), Layout::Us);
    let mut m = Mouse::default();
    set(&mut m);
    d.set_mouse(m);
    d
}

/// Où `n` déplacements identiques mènent le pointeur, depuis le milieu.
fn moved(d: &mut Devices, n: u32, dx: i32, dy: i32) -> (i32, i32) {
    let from = d.pointer();
    for _ in 0..n {
        d.feed(DeviceEvent::Motion { dx, dy }).for_each(drop);
    }
    (d.pointer().x - from.x, d.pointer().y - from.y)
}

/// Sans réglage, un point du pilote est un pixel : le comportement d'avant.
#[test]
fn the_default_mouse_changes_nothing() {
    let mut d = Devices::new(Size::new(2000, 2000), Layout::Us);
    assert_eq!(d.mouse(), Mouse::default());
    assert_eq!(moved(&mut d, 3, 40, -7), (120, -21));
    assert_eq!(WHEEL_NOTCH, 3 * WHEEL_LINE);
}

/// La vitesse multiplie ; un geste lent s'accumule au lieu de se perdre ;
/// hors bornes, elle est ramenée dedans : le pointeur bouge toujours.
#[test]
fn the_pointer_speed_scales_and_keeps_the_fractions() {
    let at = |speed| mouse(|m| m.speed = speed);
    assert_eq!(moved(&mut at(200), 1, 10, -10), (20, -20));
    assert_eq!(moved(&mut at(50), 10, 1, -1), (5, -5));
    assert_eq!(moved(&mut at(125), 4, 1, 0), (5, 0));
    assert_eq!(moved(&mut at(0), 1, 10, 0), (5, 0), "50 % au moins");
    assert_eq!(moved(&mut at(u16::MAX), 1, 10, 0), (30, 0), "300 % au plus");
    let mut d = at(300);
    moved(&mut d, 3, i32::MAX, i32::MIN);
    assert_eq!((d.pointer().x, d.pointer().y), (1999, 0), "borné à l'écran");
}

/// L'accélération laisse un geste lent tel quel et double au plus un geste
/// vif ; les deux axes gardent leur rapport.
#[test]
fn acceleration_only_stretches_fast_moves() {
    let mut d = mouse(|m| m.acceleration = true);
    assert_eq!(moved(&mut d, 1, 4, 2), (4, 2));
    assert_eq!(moved(&mut d, 1, 9, 0), (13, 0), "150 %");
    let mut d = mouse(|m| m.acceleration = true);
    assert_eq!(moved(&mut d, 1, 100, 50), (200, 100));
}

/// Lignes par cran et sens naturel, sur les deux axes.
#[test]
fn the_wheel_follows_its_lines_and_direction() {
    let wheel = |mut d: Devices| match d.feed(DeviceEvent::Wheel { dx: 1, dy: -2 }).next() {
        Some(RawInput::Wheel { dx, dy, .. }) => (dx, dy),
        other => panic!("{other:?}"),
    };
    assert_eq!(wheel(mouse(|m| m.lines = 1)), (20, -40));
    assert_eq!(wheel(mouse(|m| m.natural = true)), (-60, 120));
    assert_eq!(wheel(mouse(|m| m.lines = 0)), (20, -40), "une au moins");
    assert_eq!(wheel(mouse(|m| m.lines = 255)), (200, -400), "dix au plus");
}

/// Main gauche : les deux boutons s'échangent, celui du milieu non ; un
/// bouton tenu pendant le changement se relâche comme il a été pressé.
#[test]
fn left_handed_swaps_the_buttons_and_never_sticks_one() {
    use jaspe_ui::Button::{Middle, Primary, Secondary};
    let mut d = mouse(|m| m.left_handed = true);
    let tell = |d: &mut Devices, button, pressed| match d
        .feed(DeviceEvent::Button { button, pressed })
        .next()
    {
        Some(RawInput::PointerDown(_, b)) => (b, true),
        Some(RawInput::PointerUp(_, b)) => (b, false),
        other => panic!("{other:?}"),
    };
    assert_eq!(tell(&mut d, Primary, true), (Secondary, true));
    assert_eq!(tell(&mut d, Secondary, true), (Primary, true));
    assert_eq!(tell(&mut d, Middle, true), (Middle, true));
    d.set_mouse(Mouse::default());
    assert_eq!(tell(&mut d, Primary, false), (Secondary, false));
    assert_eq!(tell(&mut d, Primary, true), (Primary, true));
}

/// « Tenue » n'est jamais deviné : c'est la marque de la plateforme, ou un
/// second appui quand elle déclare dire les relâchements. Sans l'un ni
/// l'autre, l'appui passe pour neuf (les confirmations n'en dépendent pas).
/// Dans tous les cas, si tard que ce soit, rien ne passe à un autre
/// destinataire avant un relâchement.
#[test]
fn a_held_key_is_told_never_guessed() {
    const ENTER: u8 = 0x28;
    let repeated = |inputs: Vec<RawInput>| match inputs.first() {
        Some(RawInput::Key(k)) => k.mods.repeat,
        other => panic!("{other:?}"),
    };
    let marked = |d: &mut Devices| -> Vec<RawInput> {
        d.feed(DeviceEvent::Repeat { usage: ENTER }).collect()
    };
    for releases in [false, true] {
        let mut d = Devices::new(SCREEN, Layout::Us);
        d.set_releases(releases);
        assert!(marked(&mut d).is_empty(), "jamais pressée");
        assert!(!repeated(press(&mut d, ENTER)), "la première");
        for now in [0, 40, 10_000, 60_000] {
            d.tick(now).for_each(drop);
            assert_eq!(repeated(press(&mut d, ENTER)), releases);
            assert!(repeated(marked(&mut d)));
        }
        d.hand_over();
        for now in [60_040, 70_000, 900_000] {
            assert_eq!(d.tick(now).count(), 0);
            assert!(press(&mut d, ENTER).is_empty(), "muette");
            assert!(marked(&mut d).is_empty(), "muette");
        }
        release(&mut d, ENTER);
        assert!(!repeated(press(&mut d, ENTER)));
    }
}

/// Sans relâchement déclaré, le bureau ne répète rien : il ne saurait pas
/// quand s'arrêter, et un appui isolé répéterait sans fin.
#[test]
fn nothing_repeats_when_releases_are_not_declared() {
    let mut d = Devices::new(SCREEN, Layout::Us);
    assert_eq!(text(&press(&mut d, 0x04)), ['a']);
    for now in [0, REPEAT_DELAY_MS, 10_000, u64::MAX] {
        assert_eq!(d.tick(now).count(), 0);
        assert_eq!(d.deadline(), None);
    }
    d.set_releases(true);
    press(&mut d, 0x05);
    d.tick(0).for_each(drop);
    assert_eq!(text(&d.tick(REPEAT_DELAY_MS).collect::<Vec<_>>()), ['b']);
}
