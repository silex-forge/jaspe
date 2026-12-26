//! Scènes du banc de peinture : le bureau entier, ses vraies applications,
//! des événements bruts et un écran en mémoire, sans machine virtuelle.
//!
//! Une **image** est un tour du bureau : des événements, ce que les
//! applications en font, la composition et la copie vers l'écran.
#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use jaspe_bureau::fake::MemoryFiles;
use jaspe_bureau::terminal::{GridSize, TermSession};
use jaspe_bureau::{
    DeviceEvent, FILES, Layout, Look, NOTES, Services, Session, Setup, TERMINAL, Time,
};
use jaspe_desktop::{RenderStats, Screen, WindowSpec};
use jaspe_geom::{Point, Rect, Size};
use jaspe_raster::{Color, Pixels, Surface};
use jaspe_theme::{Scheme, Theme};
use jaspe_ui::{Button, Dir};

/// Les deux écrans mesurés.
pub const SCREENS: [Size; 2] = [Size::new(1360, 768), Size::new(3840, 2160)];

/// Touches (usages HID) que les scènes emploient.
const SILEX: u8 = 0xE3;
const BACKSPACE: u8 = 0x2A;
const KEY_J: u8 = 0x0D;

/// Ce qui se passe à l'écran, image après image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    /// Tout l'écran est à refaire, trois fenêtres ouvertes.
    Full,
    /// Une fenêtre glisse au-dessus des autres.
    Drag,
    /// La molette dans une liste de mille fichiers.
    List,
    /// La molette dans l'historique d'un terminal plein.
    History,
    /// Un programme écrit une ligne de plus dans ce terminal.
    Output,
    /// Le lanceur s'ouvre, puis se ferme (seule l'ouverture est comptée).
    Launcher,
    /// Une lettre dans une note, puis son effacement.
    Typing,
    /// Le pointeur descend le long du panneau.
    Hover,
}

impl Scene {
    /// Toutes, et leur nom.
    pub const ALL: [(Self, &'static str); 8] = [
        (Self::Full, "redessin complet"),
        (Self::Drag, "fenêtre déplacée"),
        (Self::List, "liste défilée"),
        (Self::History, "historique du terminal"),
        (Self::Output, "sortie du terminal"),
        (Self::Launcher, "ouverture du lanceur"),
        (Self::Typing, "frappe dans une note"),
        (Self::Hover, "survol du panneau"),
    ];

    const fn apps(self) -> &'static [usize] {
        match self {
            Self::Full | Self::Drag | Self::Launcher | Self::Hover => &[FILES, NOTES, TERMINAL],
            Self::List => &[FILES],
            Self::History | Self::Output => &[TERMINAL],
            Self::Typing => &[NOTES],
        }
    }
}

/// Ce que le programme du terminal écrira.
type Pipe = Rc<RefCell<Vec<u8>>>;

/// Un programme qui ne fait qu'écrire.
struct Writer(Pipe);

impl TermSession for Writer {
    fn read(&mut self, out: &mut [u8]) -> usize {
        let mut pipe = self.0.borrow_mut();
        let n = out.len().min(pipe.len());
        for (to, from) in out.iter_mut().zip(pipe.drain(..n)) {
            *to = from;
        }
        n
    }
    fn write(&mut self, _: &[u8]) {}
    fn resize(&mut self, _: GridSize) {}
    fn ended(&self) -> bool {
        false
    }
}

fn line(n: u32) -> String {
    format!(
        "\x1b[3{}mjournal\x1b[0m {n:05} : une ligne de texte ordinaire, assez longue\r\n",
        n % 7 + 1
    )
}

/// Un écran en mémoire, qui compte ses présentations : chacune est un appel
/// au pilote sur une machine.
pub struct Display {
    /// Ce qu'il montre.
    pub image: Surface,
    /// Appels de [`Screen::present`].
    pub presents: u32,
}

impl Screen for Display {
    fn size(&self) -> Size {
        Screen::size(&self.image)
    }

    fn present(&mut self, frame: &Pixels<'_>, rects: &[Rect]) {
        self.presents += 1;
        self.image.present(frame, rects);
    }
}

/// Un bureau prêt à être mesuré.
pub struct Bench {
    session: Session<'static, 'static>,
    /// L'écran.
    pub display: Display,
    scene: Scene,
    pipe: Pipe,
    pointer: Point,
    /// Images jouées.
    turn: u32,
}

/// Une image : sa durée, et ce qui a été présenté.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// Événements, applications, composition et copie à l'écran.
    pub took: Duration,
    /// Rectangles et pixels présentés.
    pub stats: RenderStats,
    /// Appels de [`Screen::present`] pour cette image.
    pub presents: u32,
}

impl Bench {
    /// Ouvre le bureau de `scene` sur un écran de `screen` pixels et dessine
    /// sa première image.
    ///
    /// # Panics
    /// Si le bureau refuse de s'ouvrir : le banc n'a alors rien à mesurer.
    #[must_use]
    pub fn new(scene: Scene, screen: Size) -> Self {
        let mut files = MemoryFiles::sample();
        for n in 0..900 {
            files
                .write(&format!("fichier {n:04}.txt"), b"x")
                .expect("place pour les fichiers d'essai");
        }
        let pipe: Pipe = Rc::default();
        let shared = Rc::clone(&pipe);
        let services = Services {
            files: Some(Rc::new(RefCell::new(files))),
            terminal: Some(Box::new(move || {
                Some(Box::new(Writer(Rc::clone(&shared))) as Box<dyn TermSession>)
            })),
            ..Services::default()
        };
        let setup = Setup {
            screen,
            look: Look {
                scheme: Scheme::DEFAULT,
                theme: Theme::Dark,
                dir: Dir::Ltr,
                scale: None,
            },
            layout: Layout::Fr,
            autostart: scene.apps(),
        };
        let session = jaspe_bureau::session_with(setup, services).expect("session du bureau");
        let image =
            Surface::new(screen.width, screen.height, Color::rgb(0, 0, 0)).expect("écran d'essai");
        let display = Display { image, presents: 0 };
        let mut bench = Self {
            pointer: session.pointer(),
            session,
            display,
            scene,
            pipe,
            turn: 0,
        };
        for n in 0..600 {
            bench.pipe.borrow_mut().extend(line(n).bytes());
        }
        // Le terminal lit par tranches : assez de tours pour tout avaler.
        for _ in 0..64 {
            bench.frame(&[]);
        }
        bench.settle();
        bench.frame(&[]);
        bench
    }

    /// Ouvre par-dessus `count` fenêtres aussi grandes que l'écran le permet :
    /// presque tout ce qui était là est caché.
    ///
    /// # Panics
    /// Si le bureau refuse une fenêtre.
    pub fn cover(&mut self, count: usize) {
        let desktop = self.session.desktop_mut();
        let size = Screen::size(&self.display);
        for _ in 0..count {
            let spec = WindowSpec {
                app: "Essai",
                title: "",
                icon: None,
                size,
                min: size,
            };
            desktop.open_window(&spec).expect("fenêtre d'essai");
        }
    }

    /// Met le pointeur et les fenêtres là où la scène commence.
    fn settle(&mut self) {
        let stack = self.session.desktop().seat().stack();
        let front = stack.order().last().and_then(|id| stack.rect(*id));
        let Some(front) = front else { return };
        match self.scene {
            Scene::Drag => {
                self.point(Point::new(front.x0() + 120, front.y0() + 14));
                self.button(true);
            }
            Scene::Hover => self.point(Point::new(30, 80)),
            _ => {
                let middle = |a: i32, b: i32| a + (b - a) / 2;
                self.point(Point::new(
                    middle(front.x0(), front.x1()),
                    middle(front.y0(), front.y1()),
                ));
            }
        }
    }

    fn point(&mut self, to: Point) {
        let (dx, dy) = (to.x - self.pointer.x, to.y - self.pointer.y);
        self.pointer = to;
        self.frame(&[DeviceEvent::Motion { dx, dy }]);
    }

    fn button(&mut self, pressed: bool) {
        let button = Button::Primary;
        self.frame(&[DeviceEvent::Button { button, pressed }]);
    }

    /// Joue un tour avec ces événements.
    fn frame(&mut self, events: &[DeviceEvent]) -> Frame {
        let before = self.display.presents;
        let start = Instant::now();
        for event in events {
            self.session.feed(*event).expect("événement");
        }
        self.session.tick(Time::default()).expect("battement");
        self.session.poll().expect("applications");
        let stats = self.session.render(&mut self.display).expect("image");
        Frame {
            took: start.elapsed(),
            stats,
            presents: self.display.presents - before,
        }
    }

    /// L'image suivante de la scène.
    pub fn step(&mut self) -> Frame {
        let turn = self.turn;
        self.turn += 1;
        // Aller et retour, trente images dans chaque sens.
        let back = turn / 30 % 2 == 1;
        let sign = if back { -1 } else { 1 };
        let key = |usage| [true, false].map(|pressed| DeviceEvent::Key { usage, pressed });
        match self.scene {
            Scene::Full => {
                self.session.desktop_mut().damage_all();
                self.frame(&[])
            }
            Scene::Drag => self.frame(&[DeviceEvent::Motion {
                dx: 7 * sign,
                dy: 5 * sign,
            }]),
            Scene::List => self.frame(&[DeviceEvent::Wheel { dx: 0, dy: sign }]),
            Scene::History => self.frame(&[DeviceEvent::Wheel { dx: 0, dy: -sign }]),
            Scene::Output => {
                self.pipe.borrow_mut().extend(line(turn).bytes());
                self.frame(&[])
            }
            Scene::Launcher => {
                let open = self.frame(&key(SILEX));
                self.frame(&key(SILEX));
                open
            }
            Scene::Typing => {
                let usage = if turn.is_multiple_of(2) {
                    KEY_J
                } else {
                    BACKSPACE
                };
                self.frame(&key(usage))
            }
            Scene::Hover => self.frame(&[DeviceEvent::Motion {
                dx: 0,
                dy: 6 * sign,
            }]),
        }
    }

    /// Empreinte de ce que l'écran montre (FNV-1a, 64 bits).
    #[must_use]
    pub fn digest(&self) -> u64 {
        self.display
            .image
            .data()
            .iter()
            .fold(0xCBF2_9CE4_8422_2325, |h, p| {
                (h ^ u64::from(*p)).wrapping_mul(0x0100_0000_01B3)
            })
    }
}
