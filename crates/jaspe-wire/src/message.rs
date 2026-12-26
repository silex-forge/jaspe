//! Codage des messages : quatre mots de 64 bits, petit-boutistes sur le
//! fil. Tout ce qui se décode vient d'un processus auquel on ne fait pas
//! confiance : un message hors du format est refusé, jamais interprété.

use jaspe_geom::{Point, Rect, Scale, Size};
use jaspe_theme::{Scheme, Theme};
use jaspe_ui::{Button, Dir, Input, Key, Mods};

/// Un message : quatre mots.
pub type Words = [u64; 4];

/// Version du protocole, annoncée par [`Request::Hello`] ; 2 : une touche
/// enfoncée dit si elle est répétée.
pub const VERSION: u8 = 2;
/// Plus grand côté d'une surface, en pixels.
pub const MAX_SIDE: u32 = 16_384;

const OP_HELLO: u64 = 1;
const OP_ATTACH: u64 = 2;
const OP_COMMIT: u64 = 3;
const OP_NEXT_EVENT: u64 = 4;
const OP_BYE: u64 = 5;

/// Deux entiers de 32 bits dans un mot : `a` en bas, `b` en haut.
const fn pair(a: u32, b: u32) -> u64 {
    (a as u64) | ((b as u64) << 32)
}

/// Les deux moitiés d'un mot.
#[allow(clippy::cast_possible_truncation, reason = "moitiés d'un mot")]
const fn halves(w: u64) -> (u32, u32) {
    (w as u32, (w >> 32) as u32)
}

/// Octet `n` d'un mot.
#[allow(clippy::cast_possible_truncation, reason = "un octet d'un mot")]
const fn byte(w: u64, n: u32) -> u8 {
    (w >> (8 * n)) as u8
}

/// Entier signé porté par 32 bits.
#[allow(clippy::cast_sign_loss, reason = "complément à deux sur le fil")]
const fn signed(v: i32) -> u32 {
    v as u32
}

#[allow(clippy::cast_possible_wrap, reason = "complément à deux sur le fil")]
const fn unsigned(v: u32) -> i32 {
    v as i32
}

fn size_of(w: u64) -> Option<Size> {
    let (width, height) = halves(w);
    (width <= MAX_SIDE && height <= MAX_SIDE).then_some(Size::new(width, height))
}

/// Demande de l'application au compositeur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Premier message : la version parlée. Réponse : la configuration de
    /// la fenêtre ([`Config`]).
    Hello {
        /// Version du protocole de l'application.
        version: u8,
    },
    /// Donne la surface : sa taille en pixels, et la poignée de sa mémoire
    /// (lecture seule chez le compositeur) à côté du message.
    Attach {
        /// Taille de la surface, en pixels.
        size: Size,
    },
    /// La partie `rect` de la surface (en pixels) est à montrer : le
    /// compositeur la copie avant de répondre.
    Commit {
        /// Partie redessinée, en pixels de la surface.
        rect: Rect,
    },
    /// Demande l'événement suivant ([`Status::Empty`] : aucun).
    NextEvent,
    /// L'application s'en va : sa fenêtre se ferme.
    Bye,
}

impl Request {
    /// Les quatre mots de la demande.
    #[must_use]
    pub const fn encode(self) -> Words {
        match self {
            Self::Hello { version } => [OP_HELLO | ((version as u64) << 8), 0, 0, 0],
            Self::Attach { size } => [OP_ATTACH, pair(size.width, size.height), 0, 0],
            Self::Commit { rect } => [
                OP_COMMIT,
                pair(signed(rect.x0()), signed(rect.y0())),
                pair(signed(rect.x1()), signed(rect.y1())),
                0,
            ],
            Self::NextEvent => [OP_NEXT_EVENT, 0, 0, 0],
            Self::Bye => [OP_BYE, 0, 0, 0],
        }
    }

    /// La demande de ces mots ; `None` hors du format (opération inconnue,
    /// bits réservés non nuls, taille hors bornes, rectangle à l'envers).
    #[must_use]
    pub fn decode(w: Words) -> Option<Self> {
        let [head, a, b, rest] = w;
        if rest != 0 {
            return None;
        }
        match head & 0xFF {
            OP_HELLO if head >> 16 == 0 && a == 0 && b == 0 => Some(Self::Hello {
                version: byte(head, 1),
            }),
            OP_ATTACH if head >> 8 == 0 && b == 0 => Some(Self::Attach { size: size_of(a)? }),
            OP_COMMIT if head >> 8 == 0 => {
                let ((x0, y0), (x1, y1)) = (halves(a), halves(b));
                let (x0, y0, x1, y1) = (unsigned(x0), unsigned(y0), unsigned(x1), unsigned(y1));
                (x0 <= x1 && y0 <= y1).then(|| Self::Commit {
                    rect: Rect::from_ltrb(x0, y0, x1, y1),
                })
            }
            OP_NEXT_EVENT if head >> 8 == 0 && a == 0 && b == 0 => Some(Self::NextEvent),
            OP_BYE if head >> 8 == 0 && a == 0 && b == 0 => Some(Self::Bye),
            _ => None,
        }
    }
}

/// État d'une réponse (octet bas du premier mot).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Servi.
    Ok,
    /// [`Request::NextEvent`] : aucun événement n'attend.
    Empty,
    /// Demande hors du format, ou venue avant [`Request::Hello`].
    BadRequest,
    /// Version que le compositeur ne parle pas.
    BadVersion,
    /// La surface n'a pas la taille de la fenêtre (elle vient de changer :
    /// un [`Event::Configure`] attend).
    BadSize,
    /// [`Request::Commit`] sans surface attachée.
    NoSurface,
    /// Poignée de mémoire absente, ou mémoire trop petite pour la taille.
    BadMemory,
    /// La fenêtre n'existe plus.
    Closed,
}

impl Status {
    const ALL: [Self; 8] = [
        Self::Ok,
        Self::Empty,
        Self::BadRequest,
        Self::BadVersion,
        Self::BadSize,
        Self::NoSurface,
        Self::BadMemory,
        Self::Closed,
    ];

    /// Numéro sur le fil.
    #[must_use]
    pub const fn number(self) -> u8 {
        self as u8
    }

    /// État de ce numéro.
    #[must_use]
    pub fn from_number(n: u8) -> Option<Self> {
        Self::ALL.get(usize::from(n)).copied()
    }

    /// Réponse de cet état, avec trois mots de charge.
    #[must_use]
    pub const fn reply(self, payload: [u64; 3]) -> Words {
        [self as u64, payload[0], payload[1], payload[2]]
    }

    /// État et charge d'une réponse ; `None` hors du format.
    #[must_use]
    pub fn of(reply: Words) -> Option<(Self, [u64; 3])> {
        let [head, a, b, c] = reply;
        if head >> 8 != 0 {
            return None;
        }
        Some((Self::from_number(byte(head, 0))?, [a, b, c]))
    }
}

/// Ce que la fenêtre impose à l'application : sa taille et son allure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// Zone cliente, en unités de l'interface.
    pub size: Size,
    /// Échelle : la surface a `size × scale` pixels.
    pub scale: Scale,
    /// Schéma de couleurs.
    pub scheme: Scheme,
    /// Thème, clair ou sombre.
    pub theme: Theme,
    /// Sens de l'écriture.
    pub dir: Dir,
}

impl Config {
    /// Taille de la surface que cette configuration attend, en pixels.
    #[must_use]
    pub const fn pixels(&self) -> Size {
        self.scale.size(self.size)
    }

    fn encode(&self) -> [u64; 2] {
        let index = |found: Option<usize>| u64::try_from(found.unwrap_or(0)).unwrap_or(0);
        let scheme = index(Scheme::ALL.iter().position(|s| *s == self.scheme));
        let theme = index(Theme::ALL.iter().position(|t| *t == self.theme));
        let dir = u64::from(self.dir == Dir::Rtl);
        [
            u64::from(self.scale.factor()) | (theme << 8) | (dir << 16) | (scheme << 24),
            pair(self.size.width, self.size.height),
        ]
    }

    fn decode(look: u64, size: u64) -> Option<Self> {
        if look >> 32 != 0 {
            return None;
        }
        Some(Self {
            size: size_of(size)?,
            scale: Scale::new(byte(look, 0))?,
            theme: *Theme::ALL.get(usize::from(byte(look, 1)))?,
            dir: match byte(look, 2) {
                0 => Dir::Ltr,
                1 => Dir::Rtl,
                _ => return None,
            },
            scheme: *Scheme::ALL.get(usize::from(byte(look, 3)))?,
        })
    }
}

/// Événement de la fenêtre, livré à l'application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// La fenêtre change de taille ou d'allure : l'application refait sa
    /// surface, l'attache et redessine tout.
    Configure(Config),
    /// Entrée de l'utilisateur, en unités de l'interface.
    Input(Input),
    /// La fenêtre reçoit le clavier.
    Focused,
    /// L'utilisateur demande la fermeture.
    CloseRequested,
}

const EV_CONFIGURE: u64 = 1;
const EV_INPUT: u64 = 2;
const EV_FOCUSED: u64 = 3;
const EV_CLOSE: u64 = 4;

const IN_MOVE: u64 = 1;
const IN_DOWN: u64 = 2;
const IN_UP: u64 = 3;
const IN_LEAVE: u64 = 4;
const IN_WHEEL: u64 = 5;
const IN_KEY: u64 = 6;
const IN_TEXT: u64 = 7;
const IN_BLUR: u64 = 8;

/// Touches nommées, dans l'ordre de leur numéro (à partir de 1) ; la
/// touche de caractère prend le numéro suivant.
const KEYS: [Key; 14] = [
    Key::Tab,
    Key::Enter,
    Key::Space,
    Key::Escape,
    Key::Left,
    Key::Right,
    Key::Up,
    Key::Down,
    Key::Home,
    Key::End,
    Key::PageUp,
    Key::PageDown,
    Key::Backspace,
    Key::Delete,
];
const KEY_CHAR: u64 = 15;

const BUTTONS: [Button; 3] = [Button::Primary, Button::Secondary, Button::Middle];

fn point(w: u64) -> Point {
    let (x, y) = halves(w);
    Point::new(unsigned(x), unsigned(y))
}

const fn point_word(p: Point) -> u64 {
    pair(signed(p.x), signed(p.y))
}

impl Event {
    /// Les trois mots de charge de l'événement.
    #[must_use]
    pub fn encode(&self) -> [u64; 3] {
        let input = |kind: u64, button: u64, mods: u64, key: u64, a: u64, b: u64| {
            [
                EV_INPUT | (kind << 8) | (button << 16) | (mods << 24) | (key << 32),
                a,
                b,
            ]
        };
        let button = |b: Button| {
            u64::try_from(BUTTONS.iter().position(|x| *x == b).unwrap_or(0)).unwrap_or(0)
        };
        match *self {
            Self::Configure(config) => {
                let [look, size] = config.encode();
                [EV_CONFIGURE, look, size]
            }
            Self::Focused => [EV_FOCUSED, 0, 0],
            Self::CloseRequested => [EV_CLOSE, 0, 0],
            Self::Input(i) => match i {
                Input::PointerMove(p) => input(IN_MOVE, 0, 0, 0, point_word(p), 0),
                Input::PointerDown(p, b) => input(IN_DOWN, button(b), 0, 0, point_word(p), 0),
                Input::PointerUp(p, b) => input(IN_UP, button(b), 0, 0, point_word(p), 0),
                Input::PointerLeave => input(IN_LEAVE, 0, 0, 0, 0, 0),
                Input::Wheel { at, dx, dy } => input(
                    IN_WHEEL,
                    0,
                    0,
                    0,
                    point_word(at),
                    pair(signed(dx), signed(dy)),
                ),
                Input::KeyDown(key, mods) => {
                    let bits = u64::from(mods.shift)
                        | (u64::from(mods.ctrl) << 1)
                        | (u64::from(mods.alt) << 2)
                        | (u64::from(mods.logo) << 3)
                        | (u64::from(mods.repeat) << 4);
                    let (number, c) = match key {
                        Key::Char(c) => (KEY_CHAR, u64::from(u32::from(c))),
                        named => (
                            u64::try_from(KEYS.iter().position(|k| *k == named).unwrap_or(0))
                                .unwrap_or(0)
                                .saturating_add(1),
                            0,
                        ),
                    };
                    input(IN_KEY, 0, bits, number, c, 0)
                }
                Input::Text(c) => input(IN_TEXT, 0, 0, 0, u64::from(u32::from(c)), 0),
                Input::Blur => input(IN_BLUR, 0, 0, 0, 0, 0),
            },
        }
    }

    /// L'événement de ces trois mots ; `None` hors du format.
    #[must_use]
    pub fn decode(w: [u64; 3]) -> Option<Self> {
        let [head, a, b] = w;
        let none = |ok: bool, event: Self| (ok && a == 0 && b == 0).then_some(event);
        match head & 0xFF {
            EV_CONFIGURE if head >> 8 == 0 => Config::decode(a, b).map(Self::Configure),
            EV_FOCUSED => none(head >> 8 == 0, Self::Focused),
            EV_CLOSE => none(head >> 8 == 0, Self::CloseRequested),
            EV_INPUT if head >> 48 == 0 => Self::input(head, a, b).map(Self::Input),
            _ => None,
        }
    }

    fn input(head: u64, a: u64, b: u64) -> Option<Input> {
        let (kind, button, mods) = (
            u64::from(byte(head, 1)),
            usize::from(byte(head, 2)),
            byte(head, 3),
        );
        let key = head >> 32;
        let character = || u32::try_from(a).ok().and_then(char::from_u32);
        // Seuls les champs que le genre emploie peuvent être non nuls.
        let only = |button_used: bool, mods_used: bool, key_used: bool, b_used: bool| {
            (button_used || button == 0)
                && (mods_used || mods == 0)
                && (key_used || key == 0)
                && (b_used || b == 0)
        };
        match kind {
            IN_MOVE if only(false, false, false, false) => Some(Input::PointerMove(point(a))),
            IN_DOWN if only(true, false, false, false) => {
                Some(Input::PointerDown(point(a), *BUTTONS.get(button)?))
            }
            IN_UP if only(true, false, false, false) => {
                Some(Input::PointerUp(point(a), *BUTTONS.get(button)?))
            }
            IN_LEAVE if only(false, false, false, false) && a == 0 => Some(Input::PointerLeave),
            IN_WHEEL if only(false, false, false, true) => {
                let (dx, dy) = halves(b);
                Some(Input::Wheel {
                    at: point(a),
                    dx: unsigned(dx),
                    dy: unsigned(dy),
                })
            }
            IN_KEY if only(false, true, true, false) && mods >> 5 == 0 => {
                let mods = Mods {
                    shift: mods & 1 != 0,
                    ctrl: mods & 2 != 0,
                    alt: mods & 4 != 0,
                    logo: mods & 8 != 0,
                    repeat: mods & 16 != 0,
                };
                let key = if key == KEY_CHAR {
                    Key::Char(character()?)
                } else {
                    let index = usize::try_from(key.checked_sub(1)?).ok()?;
                    if a != 0 {
                        return None;
                    }
                    *KEYS.get(index)?
                };
                Some(Input::KeyDown(key, mods))
            }
            IN_TEXT if only(false, false, false, false) => Some(Input::Text(character()?)),
            IN_BLUR if only(false, false, false, false) && a == 0 => Some(Input::Blur),
            _ => None,
        }
    }
}
