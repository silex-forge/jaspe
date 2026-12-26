//! Pilotes d'essai du bureau : une file d'événements écrite à l'avance et
//! un écran en mémoire. Commun au test et à l'exemple `bureau-complet`.
#![allow(
    dead_code,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use std::collections::VecDeque;

use jaspe_bureau::{DeviceEvent, Layout, Look, Platform, Request, Scale, Screen, Setup, Time};
use jaspe_desktop::{Devices, RawInput};
use jaspe_geom::{Point, Rect, Size};
use jaspe_raster::{Color, Pixels, Surface};
use jaspe_testkit::{Pnm, PnmKind};
use jaspe_theme::{Scheme, Theme};
use jaspe_ui::{Button, Dir};

/// Écran de la scène.
pub const SCREEN: Size = Size::new(1280, 720);

/// Réglages de la scène : clavier français.
pub fn setup(theme: Theme) -> Setup {
    setup_for(SCREEN, theme)
}

/// Réglages d'un bureau sur un écran de taille `screen`.
pub fn setup_for(screen: Size, theme: Theme) -> Setup {
    Setup {
        screen,
        look: Look {
            scheme: Scheme::DEFAULT,
            theme,
            dir: Dir::Ltr,
            scale: None,
        },
        layout: Layout::Fr,
        autostart: &[],
    }
}

/// Pilotes d'essai.
pub struct Bench {
    pub events: VecDeque<DeviceEvent>,
    pub display: Surface,
    pub waits: u32,
    /// Images présentées.
    pub presents: u32,
    /// La plateforme ne déclare ni relâchement ni répétition.
    pub silent: bool,
    /// Images présentées à l'attente d'avant.
    seen: u32,
    /// L'échéance de la dernière attente demandée par le bureau.
    pub deadline: Option<u64>,
    /// L'heure que les pilotes donnent.
    pub time: Time,
    /// Demandes reçues du bureau.
    pub requests: Vec<Request>,
    /// Où les événements écrits laisseront le pointeur.
    pointer: Point,
}

impl Platform for Bench {
    fn next_event(&mut self) -> Option<DeviceEvent> {
        self.events.pop_front()
    }
    fn screen(&mut self) -> &mut dyn Screen {
        self
    }
    fn time(&mut self) -> Time {
        self.time
    }
    fn request(&mut self, request: Request) {
        self.requests.push(request);
    }
    fn sends_releases(&self) -> bool {
        !self.silent
    }
    fn wait(&mut self, deadline: Option<u64>) -> bool {
        assert!(self.presents - self.seen <= 1, "un lot par image");
        self.seen = self.presents;
        self.waits += 1;
        self.deadline = deadline;
        false
    }
}

/// Un pilote qui garde l'image d'avant : ce qu'il montre après un lot est
/// l'image entière, sinon il manquait une zone.
impl Screen for Bench {
    fn size(&self) -> Size {
        Screen::size(&self.display)
    }
    fn present(&mut self, frame: &Pixels<'_>, rects: &[Rect]) {
        self.presents += 1;
        self.display.present(frame, rects);
        let shown = self.display.pixels();
        let rows = 0..i32::try_from(self.display.height()).unwrap();
        for y in rows.map(|y| y.try_into().unwrap()) {
            assert!(shown.pixel_row(y) == frame.pixel_row(y), "rangée {y}");
        }
    }
}

impl Bench {
    /// La touche `usage` enfoncée puis répétée par le clavier, sans être
    /// relâchée.
    pub fn hold(&mut self, usage: u8) {
        for _ in 0..12 {
            self.events.push_back(DeviceEvent::Key {
                usage,
                pressed: true,
            });
        }
    }

    /// Relâche `usage`.
    pub fn release(&mut self, usage: u8) {
        self.events.push_back(DeviceEvent::Key {
            usage,
            pressed: false,
        });
    }

    pub fn new() -> Self {
        Self::sized(SCREEN)
    }

    /// Pilotes d'un écran de `screen` pixels, à l'échelle que le bureau en
    /// déduit.
    pub fn sized(screen: Size) -> Self {
        Self::dense(screen, None)
    }

    /// Pilotes d'un écran de `screen` pixels dont la plateforme choisit
    /// l'échelle (`None` : déduite). Le pointeur part du milieu du bureau,
    /// en unités de l'interface.
    pub fn dense(screen: Size, scale: Option<Scale>) -> Self {
        let k = u32::from(
            scale
                .unwrap_or_else(|| jaspe_bureau::scale_for(screen))
                .factor(),
        );
        let desk = Size::new(screen.width / k, screen.height / k);
        Self {
            events: VecDeque::new(),
            display: Surface::new(screen.width, screen.height, Color::from_argb(0xFF00_FF00))
                .unwrap(),
            waits: 0,
            presents: 0,
            silent: false,
            seen: 0,
            deadline: None,
            time: Time::default(),
            requests: Vec::new(),
            pointer: Point::new((desk.width / 2) as i32, (desk.height / 2) as i32),
        }
    }

    /// Appui puis relâchement d'une touche.
    pub fn tap(&mut self, usage: u8) {
        for pressed in [true, false] {
            self.events.push_back(DeviceEvent::Key { usage, pressed });
        }
    }

    /// Frappe `usage` pendant que les touches `held` sont tenues.
    pub fn chord(&mut self, held: &[u8], usage: u8) {
        for &m in held {
            self.events.push_back(DeviceEvent::Key {
                usage: m,
                pressed: true,
            });
        }
        self.tap(usage);
        for &m in held.iter().rev() {
            self.events.push_back(DeviceEvent::Key {
                usage: m,
                pressed: false,
            });
        }
    }

    /// Tape `text` sur un clavier français : cherche pour chaque caractère
    /// la touche (et Maj ou AltGr) qui le donne.
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let (usage, held) = find_key(c).unwrap_or_else(|| panic!("« {c} » introuvable"));
            if let Some(m) = held {
                self.events.push_back(DeviceEvent::Key {
                    usage: m,
                    pressed: true,
                });
            }
            self.tap(usage);
            if let Some(m) = held {
                self.events.push_back(DeviceEvent::Key {
                    usage: m,
                    pressed: false,
                });
            }
        }
    }

    /// Amène le pointeur en `to`.
    pub fn point_at(&mut self, to: Point) {
        self.events.push_back(DeviceEvent::Motion {
            dx: to.x - self.pointer.x,
            dy: to.y - self.pointer.y,
        });
        self.pointer = to;
    }

    /// Glisse du point `from` au point `to`, bouton principal tenu.
    pub fn drag(&mut self, from: Point, to: Point) {
        self.point_at(from);
        self.button(true);
        self.point_at(to);
        self.button(false);
    }

    pub fn button(&mut self, pressed: bool) {
        self.events.push_back(DeviceEvent::Button {
            button: Button::Primary,
            pressed,
        });
    }

    /// La scène : « À propos » lancé au clavier et rangé à droite, puis
    /// « Notes » lancé, deux notes écrites.
    pub fn scene(&mut self) {
        self.tap(0xE3);
        self.type_text("pro");
        self.tap(0x28);
        // Première fenêtre de la cascade : coin en (88, 32).
        self.drag(Point::new(300, 50), Point::new(980, 420));
        self.tap(0xE3);
        self.type_text("notes");
        self.tap(0x28);
        self.type_text("Acheter du pain");
        self.tap(0x28);
        self.type_text(" et 2 kg de café");
        self.tap(0x28);
        self.point_at(Point::new(700, 260));
    }
}

/// Réglages de la scène des écrans de toutes tailles : les deux
/// applications ouvertes au démarrage.
pub fn small_setup(screen: Size, theme: Theme) -> Setup {
    Setup {
        autostart: &[jaspe_bureau::ABOUT, jaspe_bureau::NOTES],
        ..setup_for(screen, theme)
    }
}

/// [`small_setup`] sur un écran dense dont la plateforme choisit l'échelle
/// (`None` : déduite de sa hauteur).
pub fn dense_setup(screen: Size, theme: Theme, scale: Option<Scale>) -> Setup {
    let mut setup = small_setup(screen, theme);
    setup.look.scale = scale;
    setup
}

/// Ce que montre la scène des écrans de toutes tailles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// « Notes » devant « À propos ».
    Desktop,
    /// Le lanceur ouvert.
    Launcher,
    /// Le sélecteur Alt-Tab ouvert.
    Switcher,
    /// « À propos » devant « Notes ».
    About,
}

impl View {
    /// Les vues et leur nom dans les images de référence.
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Desktop, "bureau"),
        (Self::Launcher, "lanceur"),
        (Self::Switcher, "selecteur"),
        (Self::About, "apropos"),
    ];
}

impl Bench {
    /// La scène des écrans de toutes tailles (après [`small_setup`]) : une
    /// note écrite dans « Notes », puis la vue demandée.
    pub fn small_scene(&mut self, view: View) {
        self.type_text("Acheter du pain");
        self.tap(0x28);
        let key = |usage, pressed| DeviceEvent::Key { usage, pressed };
        match view {
            View::Desktop => {}
            View::Launcher => self.tap(0xE3),
            // Alt tenu, Tab : le sélecteur reste ouvert.
            View::Switcher => {
                self.events.push_back(key(0xE2, true));
                self.tap(0x2B);
            }
            // Alt-Tab : « À propos » passe devant.
            View::About => {
                self.events.push_back(key(0xE2, true));
                self.tap(0x2B);
                self.events.push_back(key(0xE2, false));
            }
        }
    }
}

/// Touche (et modificateur à tenir) qui tape `c` en disposition française.
pub fn find_key(c: char) -> Option<(u8, Option<u8>)> {
    for held in [None, Some(0xE1), Some(0xE6)] {
        for usage in 0x04..=0x64 {
            let mut d = Devices::new(SCREEN, Layout::Fr);
            if let Some(m) = held {
                d.feed(DeviceEvent::Key {
                    usage: m,
                    pressed: true,
                })
                .for_each(drop);
            }
            let typed = d
                .feed(DeviceEvent::Key {
                    usage,
                    pressed: true,
                })
                .any(|i| i == RawInput::Text(c));
            if typed {
                return Some((usage, held));
            }
        }
    }
    None
}

/// Image d'une surface.
pub fn pnm(s: &Surface) -> Pnm {
    let mut out = Pnm::new(PnmKind::Rgb, s.width() as usize, s.height() as usize);
    for (i, p) in s.data().iter().enumerate() {
        out.data[i * 3..i * 3 + 3].copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    out
}
