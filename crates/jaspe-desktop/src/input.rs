//! Des pilotes au poste : les événements bruts des périphériques
//! ([`DeviceEvent`] — usages HID du clavier, déplacements du pointeur)
//! deviennent les entrées du poste ([`RawInput`]).
//!
//! C'est ici, dans le compositeur, que la disposition du clavier
//! s'applique : un pilote ne livre que des usages HID (page 0x07, ceux de
//! `quartz-hid`), jamais des caractères.

use jaspe_geom::{Point, Size};
use jaspe_ui::{Button, Key, Mods, RawKey};

use crate::seat::{KeyEvent, RawInput};

/// Événement brut d'un périphérique d'entrée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceEvent {
    /// Touche du clavier : usage HID (page 0x07), appuyée ou relâchée.
    Key {
        /// Usage HID (0x04 = A d'un clavier américain… 0xE0 à 0xE7 : les
        /// modificateurs).
        usage: u8,
        /// Appuyée (`true`) ou relâchée.
        pressed: bool,
    },
    /// Une touche tenue que le clavier répète, dite telle par la plateforme.
    Repeat {
        /// Usage HID.
        usage: u8,
    },
    /// Déplacement relatif du pointeur (souris), en pixels.
    Motion {
        /// Vers la droite.
        dx: i32,
        /// Vers le bas.
        dy: i32,
    },
    /// Position absolue du pointeur (tablette), de 0 à `max_x` et `max_y`.
    Position {
        /// Abscisse.
        x: u32,
        /// Ordonnée.
        y: u32,
        /// Plus grande abscisse du périphérique.
        max_x: u32,
        /// Plus grande ordonnée du périphérique.
        max_y: u32,
    },
    /// Bouton du pointeur.
    Button {
        /// Lequel.
        button: Button,
        /// Appuyé (`true`) ou relâché.
        pressed: bool,
    },
    /// Molette, en crans (positif : vers le bas, vers la droite).
    Wheel {
        /// Crans horizontaux.
        dx: i32,
        /// Crans verticaux.
        dy: i32,
    },
    /// Le clavier a été perdu (débranché, pilote relancé) : plus aucune
    /// touche n'est tenue.
    KeyboardLost,
    /// Un périphérique d'entrée manque ou revient. Au démarrage, le bureau
    /// les croit tous là : les pilotes annoncent ceux qu'ils n'ont pas
    /// trouvés. Le panneau le dit ; sans souris, le curseur n'est pas
    /// dessiné ; un clavier qui s'en va relâche tout, comme
    /// [`DeviceEvent::KeyboardLost`].
    Presence {
        /// Lequel.
        device: Device,
        /// Là (`true`) ou absent.
        present: bool,
    },
}

/// Une ligne de défilement, en pixels : l'interligne du Terminal.
pub const WHEEL_LINE: i32 = 20;

/// Ce qu'un cran de molette fait défiler, en pixels, au réglage d'origine :
/// trois lignes ([`Mouse::lines`]). Le périphérique compte en crans
/// ([`DeviceEvent::Wheel`]), l'interface en pixels ([`RawInput::Wheel`]).
pub const WHEEL_NOTCH: i32 = 60;

/// Réglages de la souris et du pavé tactile, que le bureau applique à leurs
/// événements bruts. Les valeurs par défaut ne changent rien à ce que le
/// pilote dit : un pixel par point de déplacement, trois lignes par cran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mouse {
    /// Vitesse du pointeur, en pour cent, ramenée entre [`Mouse::SPEEDS`].
    pub speed: u16,
    /// Un geste vif porte plus loin qu'un geste lent (jusqu'au double).
    pub acceleration: bool,
    /// Le contenu suit le doigt, au lieu de la vue.
    pub natural: bool,
    /// Lignes par cran de molette, ramenées entre [`Mouse::LINES`].
    pub lines: u8,
    /// Boutons principal et secondaire échangés.
    pub left_handed: bool,
}

impl Default for Mouse {
    fn default() -> Self {
        Self {
            speed: 100,
            acceleration: false,
            natural: false,
            lines: 3,
            left_handed: false,
        }
    }
}

impl Mouse {
    /// Vitesses admises : hors d'elles, le pointeur ne se conduit plus.
    pub const SPEEDS: (u16, u16) = (50, 300);
    /// Lignes par cran admises.
    pub const LINES: (u8, u8) = (1, 10);

    /// Pour dix mille : ce que vaut un point du déplacement `(dx, dy)`.
    /// L'accélération monte de 10 % par point au-delà de quatre dans un
    /// même événement, et s'arrête au double.
    fn gain(&self, dx: i32, dy: i32) -> i64 {
        let boost = if self.acceleration {
            let fast = dx.unsigned_abs().max(dy.unsigned_abs()).saturating_sub(4);
            i64::from(fast.min(10)).saturating_mul(10)
        } else {
            0
        };
        i64::from(self.speed.clamp(Self::SPEEDS.0, Self::SPEEDS.1))
            .saturating_mul(boost.saturating_add(100))
    }

    /// Pixels par cran de molette, signés selon le sens du défilement.
    fn notch(&self) -> i32 {
        let px =
            i32::from(self.lines.clamp(Self::LINES.0, Self::LINES.1)).saturating_mul(WHEEL_LINE);
        if self.natural {
            px.saturating_neg()
        } else {
            px
        }
    }
}

/// `delta` points à `gain` pour dix mille, en pixels entiers ; `rest` garde
/// la fraction pour la suite : un geste lent n'est jamais perdu.
fn scaled(delta: i32, gain: i64, rest: &mut i64) -> i64 {
    const ONE: i64 = 10_000;
    let total = i64::from(delta).saturating_mul(gain).saturating_add(*rest);
    *rest = total.checked_rem(ONE).unwrap_or(0);
    total.checked_div(ONE).unwrap_or(0)
}

/// Périphérique d'entrée dont le bureau suit la présence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    /// Le clavier.
    Keyboard,
    /// La souris, le pavé ou la tablette.
    Pointer,
}

/// Disposition du clavier.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// Américaine (QWERTY).
    #[default]
    Us,
    /// Française (AZERTY) ; l'Alt de droite y est AltGr.
    Fr,
}

/// Les entrées du poste qu'un événement donne : deux au plus (la touche,
/// puis son texte).
#[derive(Clone, Copy, Debug, Default)]
pub struct Inputs {
    items: [Option<RawInput>; 3],
    next: usize,
}

impl Iterator for Inputs {
    type Item = RawInput;

    fn next(&mut self) -> Option<RawInput> {
        let item = self.items.get_mut(self.next)?.take();
        self.next = self.next.saturating_add(1);
        item
    }
}

const fn one(input: RawInput) -> Inputs {
    Inputs {
        items: [Some(input), None, None],
        next: 0,
    }
}

/// Délai avant la première répétition d'une touche tenue (ms).
pub const REPEAT_DELAY_MS: u64 = 500;
/// Intervalle entre deux répétitions (ms) : 25 par seconde.
pub const REPEAT_INTERVAL_MS: u64 = 40;

/// Touche tenue que le bureau répète.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Repeat {
    usage: u8,
    /// Instant de la prochaine répétition ; `None` : l'appui n'est pas
    /// encore daté (aucun [`Devices::tick`] depuis).
    next: Option<u64>,
}

/// Accents des touches mortes, notés par leur caractère combinant dans les
/// tables des dispositions : (combinant, accent seul, lettres nues,
/// lettres accentuées).
const DEAD: [(char, char, &str, &str); 2] = [
    ('\u{0302}', '^', "aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
    ('\u{0308}', '¨', "aeiouyAEIOU", "äëïöüÿÄËÏÖÜ"),
];

/// L'accent seul d'une touche morte, si `mark` en est une.
fn dead(mark: char) -> Option<char> {
    DEAD.iter().find(|d| d.0 == mark).map(|d| d.1)
}

/// La lettre `c` sous l'accent de la touche morte `mark`.
fn compose(mark: char, c: char) -> Option<char> {
    let (_, _, plain, accented) = DEAD.iter().find(|d| d.0 == mark)?;
    accented.chars().nth(plain.chars().position(|p| p == c)?)
}

// Bits de `Devices::held`, dans l'ordre des usages 0xE0 à 0xE7.
const CTRL: u8 = 0b0001_0001;
const SHIFT: u8 = 0b0010_0010;
const LEFT_ALT: u8 = 0b0000_0100;
const RIGHT_ALT: u8 = 0b0100_0000;
const GUI: u8 = 0b1000_1000;

/// État des périphériques d'entrée : modificateurs tenus, verrouillage des
/// majuscules, touche morte en attente, touche tenue qui répète, position
/// du pointeur.
#[derive(Clone, Copy, Debug)]
pub struct Devices {
    screen: Size,
    layout: Layout,
    /// Modificateurs tenus, un bit par usage de 0xE0 à 0xE7.
    held: u8,
    caps: bool,
    /// Touche morte en attente de sa lettre (son caractère combinant).
    dead: Option<char>,
    repeat: Option<Repeat>,
    /// Le clavier répète lui-même (il a renvoyé l'appui d'une touche
    /// tenue) : le bureau s'abstient, jusqu'à la perte du clavier.
    self_repeating: bool,
    /// La plateforme déclare qu'elle dit chaque relâchement
    /// ([`Devices::set_releases`]).
    releases: bool,
    /// Touches enfoncées, un bit par usage (modificateurs à part : `held`).
    down: Keys,
    /// Parmi elles, celles qui l'étaient quand le clavier a changé de
    /// destinataire : muettes jusqu'à leur relâchement.
    muted: Keys,
    pointer: Point,
    mouse: Mouse,
    /// Fractions de pixel que la vitesse a laissées (dix-millièmes).
    rest: (i64, i64),
    /// Boutons principal et secondaire pressés échangés : leur relâchement
    /// l'est aussi, même si le réglage a changé entre les deux.
    swapped: [bool; 2],
}

/// Ensemble de touches, un bit par usage HID.
#[derive(Clone, Copy, Debug, Default)]
struct Keys([u128; 2]);

impl Keys {
    fn bit(usage: u8) -> (usize, u128) {
        let mask = 1u128.checked_shl(u32::from(usage & 0x7F)).unwrap_or(0);
        (usize::from(usage >> 7), mask)
    }

    fn has(&self, usage: u8) -> bool {
        let (i, mask) = Self::bit(usage);
        self.0.get(i).is_some_and(|w| w & mask != 0)
    }

    fn set(&mut self, usage: u8, on: bool) {
        let (i, mask) = Self::bit(usage);
        if let Some(w) = self.0.get_mut(i) {
            *w = if on { *w | mask } else { *w & !mask };
        }
    }
}

/// Les mêmes entrées, dites répétées ([`Mods::repeat`]).
fn again(mut inputs: Inputs) -> Inputs {
    for item in inputs.items.iter_mut().flatten() {
        if let RawInput::Key(k) = item {
            k.mods.repeat = true;
        }
    }
    inputs
}

impl Devices {
    /// Périphériques d'un écran de taille `screen`, pointeur au milieu.
    #[must_use]
    pub fn new(screen: Size, layout: Layout) -> Self {
        let mut d = Self {
            screen,
            layout,
            held: 0,
            caps: false,
            dead: None,
            repeat: None,
            self_repeating: false,
            releases: false,
            down: Keys::default(),
            muted: Keys::default(),
            pointer: Point::ORIGIN,
            mouse: Mouse::default(),
            rest: (0, 0),
            swapped: [false; 2],
        };
        d.pointer = d.clamp(i64::from(screen.width / 2), i64::from(screen.height / 2));
        d
    }

    /// Disposition du clavier.
    #[must_use]
    pub const fn layout(&self) -> Layout {
        self.layout
    }

    /// Change la disposition du clavier.
    pub const fn set_layout(&mut self, layout: Layout) {
        self.layout = layout;
    }

    /// Réglages de la souris.
    #[must_use]
    pub const fn mouse(&self) -> Mouse {
        self.mouse
    }

    /// Change les réglages de la souris, dès le prochain événement.
    pub const fn set_mouse(&mut self, mouse: Mouse) {
        self.mouse = mouse;
        self.rest = (0, 0);
    }

    /// Le bouton que l'interface reçoit pour `button`.
    fn button(&mut self, button: Button, pressed: bool) -> Button {
        let (i, other) = match button {
            Button::Primary => (0, Button::Secondary),
            Button::Secondary => (1, Button::Primary),
            Button::Middle => return button,
        };
        let Some(swapped) = self.swapped.get_mut(i) else {
            return button;
        };
        if pressed {
            *swapped = self.mouse.left_handed;
        }
        if *swapped { other } else { button }
    }

    /// L'écran change de taille : le pointeur y est ramené.
    pub fn set_screen(&mut self, screen: Size) {
        self.screen = screen;
        self.pointer = self.clamp(i64::from(self.pointer.x), i64::from(self.pointer.y));
    }

    /// Position du pointeur, toujours sur l'écran.
    #[must_use]
    pub const fn pointer(&self) -> Point {
        self.pointer
    }

    /// Modificateurs tenus (AltGr n'est pas Alt).
    #[must_use]
    pub const fn mods(&self) -> Mods {
        Mods {
            shift: self.held & SHIFT != 0,
            ctrl: self.held & CTRL != 0,
            alt: self.held & self.alt_bits() != 0,
            logo: self.held & GUI != 0,
            repeat: false,
        }
    }

    const fn alt_bits(&self) -> u8 {
        match self.layout {
            Layout::Us => LEFT_ALT | RIGHT_ALT,
            Layout::Fr => LEFT_ALT,
        }
    }

    const fn alt_gr(&self) -> bool {
        matches!(self.layout, Layout::Fr) && self.held & RIGHT_ALT != 0
    }

    fn clamp(&self, x: i64, y: i64) -> Point {
        let last = |side: u32| i64::from(side.saturating_sub(1));
        let fit = |v: i64, side: u32| i32::try_from(v.clamp(0, last(side))).unwrap_or(0);
        Point::new(fit(x, self.screen.width), fit(y, self.screen.height))
    }

    fn move_to(&mut self, to: Point) -> Inputs {
        if to == self.pointer {
            return Inputs::default();
        }
        self.pointer = to;
        one(RawInput::PointerMove(to))
    }

    /// Traduit un événement : les entrées à donner au poste, dans l'ordre.
    pub fn feed(&mut self, event: DeviceEvent) -> Inputs {
        match event {
            DeviceEvent::Key { usage, pressed } => self.key(usage, pressed, false),
            // Une touche dont l'appui n'a pas été vu (clavier revenu) ne dit
            // rien : pour qui a-t-elle été pressée ?
            DeviceEvent::Repeat { usage } if !self.down.has(usage) => Inputs::default(),
            DeviceEvent::Repeat { usage } => self.key(usage, true, true),
            DeviceEvent::Motion { dx, dy } => {
                let gain = self.mouse.gain(dx, dy);
                let right = scaled(dx, gain, &mut self.rest.0);
                let down = scaled(dy, gain, &mut self.rest.1);
                let to = self.clamp(
                    i64::from(self.pointer.x).saturating_add(right),
                    i64::from(self.pointer.y).saturating_add(down),
                );
                self.move_to(to)
            }
            DeviceEvent::Position { x, y, max_x, max_y } => {
                let scale = |v: u32, max: u32, side: u32| {
                    u64::from(v.min(max))
                        .saturating_mul(u64::from(side.saturating_sub(1)))
                        .checked_div(u64::from(max))
                        .and_then(|p| i64::try_from(p).ok())
                        .unwrap_or(0)
                };
                let to = self.clamp(
                    scale(x, max_x, self.screen.width),
                    scale(y, max_y, self.screen.height),
                );
                self.move_to(to)
            }
            DeviceEvent::Button { button, pressed } => {
                let button = self.button(button, pressed);
                one(if pressed {
                    RawInput::PointerDown(self.pointer, button)
                } else {
                    RawInput::PointerUp(self.pointer, button)
                })
            }
            DeviceEvent::Wheel { dx, dy } => one(RawInput::Wheel {
                at: self.pointer,
                dx: dx.saturating_mul(self.mouse.notch()),
                dy: dy.saturating_mul(self.mouse.notch()),
            }),
            DeviceEvent::KeyboardLost
            | DeviceEvent::Presence {
                device: Device::Keyboard,
                present: false,
            } => {
                self.held = 0;
                self.dead = None;
                self.repeat = None;
                self.self_repeating = false;
                self.down = Keys::default();
                self.muted = Keys::default();
                one(RawInput::KeyboardLost)
            }
            DeviceEvent::Presence { .. } => Inputs::default(),
        }
    }

    /// La plateforme dit-elle chaque relâchement ? Alors l'appui d'une touche
    /// encore enfoncée la répète. Sinon, seule la marque
    /// ([`DeviceEvent::Repeat`]) le dit, et le bureau ne répète rien de
    /// lui-même. Faux au départ : cela se déclare.
    pub const fn set_releases(&mut self, releases: bool) {
        self.releases = releases;
    }

    /// Le clavier change de destinataire : la répétition et la touche morte
    /// en attente sont oubliées, et une touche encore enfoncée ne dit plus
    /// rien avant d'avoir été relâchée — ce qui se tapait pour l'un (une
    /// phrase secrète) ne va jamais à l'autre. Les modificateurs tenus
    /// restent tenus.
    pub fn hand_over(&mut self) {
        self.repeat = None;
        self.dead = None;
        self.muted = self.down;
    }

    /// Instant de la prochaine répétition de la touche tenue, à donner à
    /// l'attente des pilotes. `None` : rien ne répète (ou l'appui n'est
    /// pas encore daté par [`Devices::tick`]).
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        self.repeat.and_then(|r| r.next)
    }

    /// Le temps a passé (`now`, horloge monotone en millisecondes) : date
    /// un appui récent, ou répète la touche tenue si son heure est venue —
    /// une répétition au plus par appel, la suivante comptée d'ici. Une
    /// répétition est un nouvel appui, avec les modificateurs du moment.
    pub fn tick(&mut self, now: u64) -> Inputs {
        let Some(mut repeat) = self.repeat else {
            return Inputs::default();
        };
        match repeat.next {
            None => {
                repeat.next = Some(now.saturating_add(REPEAT_DELAY_MS));
                self.repeat = Some(repeat);
                Inputs::default()
            }
            Some(at) if now >= at => {
                repeat.next = Some(now.saturating_add(REPEAT_INTERVAL_MS));
                self.repeat = Some(repeat);
                again(self.translate(repeat.usage, true))
            }
            Some(_) => Inputs::default(),
        }
    }

    fn key(&mut self, usage: u8, pressed: bool, marked: bool) -> Inputs {
        let down = pressed && usage < 0xE0 && self.down.has(usage);
        let held = down && (marked || self.releases);
        if usage < 0xE0 {
            // Le clavier qui répète renvoie l'appui d'une touche muette.
            if pressed && self.muted.has(usage) {
                return Inputs::default();
            }
            self.down.set(usage, pressed);
            self.muted.set(usage, false);
        }
        let mut inputs = self.translate(usage, pressed);
        // Le clavier qui répète de lui-même.
        if held {
            inputs = again(inputs);
        }
        // Seule une touche qui dit quelque chose répète : ni modificateur,
        // ni verrouillage, ni touche morte, ni touche inconnue. Et seulement
        // si son relâchement sera dit : rien d'autre ne l'arrêterait.
        let mortal = named(usage).is_none()
            && levels(self.layout, usage)
                .is_some_and(|(base, shifted, _)| dead(base).or(dead(shifted)).is_some());
        let speaks = !mortal
            && inputs
                .items
                .iter()
                .flatten()
                .any(|i| matches!(i, RawInput::Key(k) if k.key.is_some()));
        match (pressed, self.repeat) {
            // Appui d'une touche déjà tenue : le clavier répète lui-même.
            (true, Some(r)) if r.usage == usage => {
                self.self_repeating = true;
                self.repeat = None;
            }
            (true, _) if speaks && self.releases && !self.self_repeating => {
                self.repeat = Some(Repeat { usage, next: None });
            }
            (false, Some(r)) if r.usage == usage => self.repeat = None,
            _ => {}
        }
        inputs
    }

    /// Traduit une touche par la disposition et l'état du clavier.
    fn translate(&mut self, usage: u8, pressed: bool) -> Inputs {
        // Modificateurs : 0xE0 à 0xE7, un bit chacun.
        if let Some(bit) = usage.checked_sub(0xE0).filter(|b| *b < 8) {
            let mask = 1u8.checked_shl(u32::from(bit)).unwrap_or(0);
            if pressed {
                self.held |= mask;
            } else {
                self.held &= !mask;
            }
            let raw = if mask & GUI != 0 {
                RawKey::Silex
            } else if mask & self.alt_bits() != 0 {
                RawKey::Alt
            } else if mask & SHIFT != 0 {
                RawKey::Shift
            } else {
                RawKey::Other
            };
            return one(RawInput::Key(KeyEvent {
                raw,
                key: None,
                pressed,
                mods: self.mods(),
            }));
        }
        if usage == 0x39 {
            if pressed {
                self.caps = !self.caps;
            }
            return one(RawInput::Key(KeyEvent {
                raw: RawKey::Other,
                key: None,
                pressed,
                mods: self.mods(),
            }));
        }
        let mods = self.mods();
        let (raw, key, text) = match named(usage) {
            Some((raw, key)) => (raw, Some(key), (key == Key::Space).then_some(' ')),
            None => match levels(self.layout, usage) {
                Some((base, shifted, third)) => {
                    let upper = mods.shift != (self.caps && base.is_alphabetic());
                    let text = if self.alt_gr() {
                        third
                    } else if upper {
                        Some(shifted)
                    } else {
                        Some(base)
                    };
                    // La touche d'un raccourci est l'accent seul, jamais
                    // le caractère combinant.
                    let shortcut = dead(base).unwrap_or(base);
                    (RawKey::Other, Some(Key::Char(shortcut)), text)
                }
                None => (RawKey::Other, None, None),
            },
        };
        if pressed && raw == RawKey::Escape {
            self.dead = None;
        }
        let typed = text.filter(|_| pressed && !mods.ctrl && !mods.alt && !mods.logo);
        let (first, second) = typed.map_or((None, None), |c| self.accent(c));
        Inputs {
            items: [
                Some(RawInput::Key(KeyEvent {
                    raw,
                    key,
                    pressed,
                    mods,
                })),
                first.map(RawInput::Text),
                second.map(RawInput::Text),
            ],
            next: 0,
        }
    }

    /// Ce que tape le caractère `c`, compte tenu de la touche morte en
    /// attente : rien (une touche morte s'arme), la lettre accentuée,
    /// l'accent seul (Espace, ou la même touche morte deux fois), ou
    /// l'accent puis le caractère quand ils ne se composent pas.
    fn accent(&mut self, c: char) -> (Option<char>, Option<char>) {
        let Some(mark) = self.dead.take() else {
            if dead(c).is_some() {
                self.dead = Some(c);
                return (None, None);
            }
            return (Some(c), None);
        };
        let alone = dead(mark);
        if c == ' ' || c == mark {
            return (alone, None);
        }
        match compose(mark, c) {
            Some(composed) => (Some(composed), None),
            // Une autre touche morte : l'accent en attente est tapé, la
            // nouvelle s'arme.
            None if dead(c).is_some() => {
                self.dead = Some(c);
                (alone, None)
            }
            None => (alone, Some(c)),
        }
    }
}

/// Touches nommées, les mêmes dans toutes les dispositions.
const fn named(usage: u8) -> Option<(RawKey, Key)> {
    Some(match usage {
        0x28 | 0x58 => (RawKey::Other, Key::Enter),
        0x29 => (RawKey::Escape, Key::Escape),
        0x2A => (RawKey::Other, Key::Backspace),
        0x2B => (RawKey::Tab, Key::Tab),
        0x2C => (RawKey::Other, Key::Space),
        0x3B => (RawKey::Other, Key::F2),
        0x4A => (RawKey::Other, Key::Home),
        0x4B => (RawKey::Other, Key::PageUp),
        0x4C => (RawKey::Other, Key::Delete),
        0x4D => (RawKey::Other, Key::End),
        0x4E => (RawKey::Other, Key::PageDown),
        0x4F => (RawKey::Other, Key::Right),
        0x50 => (RawKey::Other, Key::Left),
        0x51 => (RawKey::Other, Key::Down),
        0x52 => (RawKey::Other, Key::Up),
        _ => return None,
    })
}

/// Caractères d'une touche : niveau de base, avec Maj, avec AltGr.
fn levels(layout: Layout, usage: u8) -> Option<(char, char, Option<char>)> {
    match layout {
        Layout::Us => us(usage).map(|(a, b)| (a, b, None)),
        Layout::Fr => fr(usage),
    }
}

/// Lettre de rang `usage - 0x04` de `row`, et sa majuscule.
fn letter(row: &[u8; 26], usage: u8) -> Option<(char, char)> {
    let c = char::from(*row.get(usize::from(usage.checked_sub(0x04)?))?);
    Some((c, c.to_ascii_uppercase()))
}

fn us(usage: u8) -> Option<(char, char)> {
    if let Some(l) = letter(b"abcdefghijklmnopqrstuvwxyz", usage) {
        return Some(l);
    }
    let pair = |row: &[u8], shifted: &[u8], first: u8| {
        let i = usize::from(usage.checked_sub(first)?);
        Some((char::from(*row.get(i)?), char::from(*shifted.get(i)?)))
    };
    pair(b"1234567890", b"!@#$%^&*()", 0x1E)
        .or_else(|| pair(b"-=[]\\\\;'`,./", b"_+{}||:\"~<>?", 0x2D))
}

fn fr(usage: u8) -> Option<(char, char, Option<char>)> {
    // Les lettres à la place des usages a…z : A et Q, Z et W échangés,
    // M une touche plus à droite (usage 0x33), la virgule à sa place.
    if usage == 0x10 {
        return Some((',', '?', None));
    }
    if let Some((c, upper)) = letter(b"qbcdefghijkl,noparstuvzxyw", usage) {
        return Some((c, upper, (c == 'e').then_some('€')));
    }
    const DIGITS: [(char, char, Option<char>); 10] = [
        ('&', '1', None),
        ('é', '2', Some('~')),
        ('"', '3', Some('#')),
        ('\'', '4', Some('{')),
        ('(', '5', Some('[')),
        ('-', '6', Some('|')),
        ('è', '7', Some('`')),
        ('_', '8', Some('\\')),
        ('ç', '9', Some('^')),
        ('à', '0', Some('@')),
    ];
    if let Some(d) = usage
        .checked_sub(0x1E)
        .and_then(|i| DIGITS.get(usize::from(i)))
    {
        return Some(*d);
    }
    Some(match usage {
        0x2D => (')', '°', Some(']')),
        0x2E => ('=', '+', Some('}')),
        // Touches mortes : accent circonflexe, tréma.
        0x2F => ('\u{0302}', '\u{0308}', None),
        0x30 => ('$', '£', Some('¤')),
        0x31 | 0x32 => ('*', 'µ', None),
        0x33 => ('m', 'M', None),
        0x34 => ('ù', '%', None),
        0x35 => ('²', '²', None),
        0x36 => (';', '.', None),
        0x37 => (':', '/', None),
        0x38 => ('!', '§', None),
        0x64 => ('<', '>', None),
        _ => return None,
    })
}
