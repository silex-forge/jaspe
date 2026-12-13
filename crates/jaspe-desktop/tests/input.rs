//! Des événements des pilotes (usages HID, déplacements relatifs ou
//! absolus) aux entrées du poste.
#![allow(clippy::cast_possible_truncation)]

use jaspe_desktop::{DeviceEvent, Devices, KeyEvent, Layout, RawInput};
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
        moved(&mut d, DeviceEvent::Wheel { dx: 0, dy: -3 }),
        [RawInput::Wheel {
            at: Point::new(399, 599),
            dx: 0,
            dy: -3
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
        assert!(d.feed(e).count() <= 2);
        let p = d.pointer();
        assert!((0..800).contains(&p.x) && (0..600).contains(&p.y), "{p:?}");
    }
}
