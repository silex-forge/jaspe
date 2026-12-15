//! Côté compositeur : une [`Window`] par fenêtre d'application distante.
//! Elle garde la file des événements que l'application viendra chercher,
//! et sert ses demandes sans jamais attendre : une application muette ne
//! perd que ses propres entrées.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use jaspe_geom::{Point, Rect, Scale, Size};
use jaspe_raster::{Pixels, Surface};
use jaspe_ui::Input;

use crate::message::{Config, Event, Request, Status, VERSION, Words};

/// Événements gardés pour une application, au plus.
pub const MAX_QUEUE: usize = 64;
/// Demandes servies par appel de [`Window::serve`], au plus : une
/// application bavarde ne retient pas le compositeur.
const MAX_SERVED: usize = 256;

/// Mémoire partagée, vue du compositeur : lecture seule.
pub trait SharedRead {
    /// Nombre de pixels de 32 bits.
    fn len(&self) -> usize;

    /// Vide ?
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Lit `out.len()` pixels à partir du rang `first` ; `false` hors de
    /// la mémoire.
    fn read(&self, first: usize, out: &mut [u32]) -> bool;
}

/// Ce que le noyau offre au compositeur pour une application.
pub trait Port {
    /// Mémoire partagée reçue de l'application.
    type Memory: SharedRead;

    /// Demande en attente, s'il y en a une, avec la mémoire qui
    /// l'accompagne. Ne bloque jamais.
    fn receive(&mut self) -> Option<(Words, Option<Self::Memory>)>;

    /// Répond à la demande reçue.
    fn reply(&mut self, words: Words);

    /// Signale à l'application qu'un événement l'attend.
    fn signal(&mut self);
}

/// Une fenêtre servie à une application distante.
pub struct Window<P: Port> {
    port: P,
    config: Config,
    queue: VecDeque<Event>,
    /// La surface attachée et sa taille en pixels.
    surface: Option<(P::Memory, Size)>,
    greeted: bool,
    closed: bool,
    lost: u32,
    row: Vec<u32>,
}

impl<P: Port> core::fmt::Debug for Window<P> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Window")
            .field("config", &self.config)
            .field("queued", &self.queue.len())
            .field("closed", &self.closed)
            .finish_non_exhaustive()
    }
}

impl<P: Port> Window<P> {
    /// Fenêtre de configuration `config`, jointe par `port`.
    pub const fn new(port: P, config: Config) -> Self {
        Self {
            port,
            config,
            queue: VecDeque::new(),
            surface: None,
            greeted: false,
            closed: false,
            lost: 0,
            row: Vec::new(),
        }
    }

    /// L'application est-elle partie ([`Request::Bye`]) ?
    pub const fn closed(&self) -> bool {
        self.closed
    }

    /// Entrées perdues faute de place dans la file.
    pub const fn lost(&self) -> u32 {
        self.lost
    }

    /// Événements en attente.
    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    /// La fenêtre change de taille ou d'allure : la surface attachée ne
    /// vaut plus, et l'application en est prévenue. Une configuration
    /// encore en file est remplacée, jamais perdue.
    pub fn configure(&mut self, config: Config) {
        self.config = config;
        self.surface = None;
        self.queue.retain(|e| !matches!(e, Event::Configure(_)));
        if self.greeted {
            self.queue.push_back(Event::Configure(config));
            self.port.signal();
        }
    }

    /// Met un événement en file pour l'application. Deux déplacements du
    /// pointeur de suite n'en font qu'un ; file pleine, une entrée est
    /// perdue et comptée ; le focus et la demande de fermeture, eux,
    /// entrent toujours (une fois chacun).
    pub fn push(&mut self, event: Event) {
        match event {
            Event::Configure(config) => return self.configure(config),
            Event::Input(Input::PointerMove(_)) => {
                if let Some(last @ Event::Input(Input::PointerMove(_))) = self.queue.back_mut() {
                    *last = event;
                    return;
                }
            }
            Event::Focused | Event::CloseRequested => {
                if self.queue.contains(&event) {
                    return;
                }
            }
            Event::Input(_) => {}
        }
        if matches!(event, Event::Input(_)) && self.queue.len() >= MAX_QUEUE {
            self.lost = self.lost.saturating_add(1);
            return;
        }
        self.queue.push_back(event);
        self.port.signal();
    }

    /// Sert les demandes en attente ; les parties validées sont copiées
    /// dans `buffer`, le tampon de la fenêtre. Rend la zone à montrer, en
    /// unités de l'interface.
    pub fn serve(&mut self, buffer: &mut Surface) -> Rect {
        let mut shown = Rect::EMPTY;
        for _ in 0..MAX_SERVED {
            let Some((words, memory)) = self.port.receive() else {
                break;
            };
            let reply = self.answer(words, memory, buffer, &mut shown);
            self.port.reply(reply);
        }
        shown
    }

    fn answer(
        &mut self,
        words: Words,
        memory: Option<P::Memory>,
        buffer: &mut Surface,
        shown: &mut Rect,
    ) -> Words {
        let none = [0; 3];
        if self.closed {
            return Status::Closed.reply(none);
        }
        let Some(request) = Request::decode(words) else {
            return Status::BadRequest.reply(none);
        };
        match request {
            Request::Hello { version } => {
                if version != VERSION {
                    return Status::BadVersion.reply(none);
                }
                self.greeted = true;
                // La réponse porte la configuration : celle de la file,
                // s'il y en avait une, est dite du même coup.
                self.queue.retain(|e| !matches!(e, Event::Configure(_)));
                let [_, look, size] = Event::Configure(self.config).encode();
                Status::Ok.reply([look, size, 0])
            }
            _ if !self.greeted => Status::BadRequest.reply(none),
            Request::Attach { size } => {
                let Some(memory) = memory else {
                    return Status::BadMemory.reply(none);
                };
                if size != self.config.pixels()
                    || size != Size::new(buffer.width(), buffer.height())
                {
                    return Status::BadSize.reply(none);
                }
                let pixels = u64::from(size.width).saturating_mul(u64::from(size.height));
                if u64::try_from(memory.len()).unwrap_or(u64::MAX) < pixels {
                    return Status::BadMemory.reply(none);
                }
                self.surface = Some((memory, size));
                Status::Ok.reply(none)
            }
            Request::Commit { rect } => {
                let Some((memory, size)) = &self.surface else {
                    return Status::NoSurface.reply(none);
                };
                if *size != Size::new(buffer.width(), buffer.height()) {
                    return Status::BadSize.reply(none);
                }
                let part = rect.intersect(&buffer.bounds());
                if !copy(memory, *size, part, buffer, &mut self.row) {
                    return Status::BadMemory.reply(none);
                }
                *shown = shown.union(&units(part, self.config.scale));
                Status::Ok.reply(none)
            }
            Request::NextEvent => match self.queue.pop_front() {
                Some(event) => Status::Ok.reply(event.encode()),
                None => Status::Empty.reply(none),
            },
            Request::Bye => {
                self.closed = true;
                self.surface = None;
                self.queue.clear();
                Status::Ok.reply(none)
            }
        }
    }
}

/// Plus petit rectangle d'unités qui couvre `part`, en pixels.
fn units(part: Rect, scale: Scale) -> Rect {
    if part.is_empty() {
        return Rect::EMPTY;
    }
    let k = i32::from(scale.factor());
    let down = |v: i32| v.div_euclid(k);
    let up = |v: i32| v.saturating_add(k.saturating_sub(1)).div_euclid(k);
    Rect::from_ltrb(
        down(part.x0()),
        down(part.y0()),
        up(part.x1()),
        up(part.y1()),
    )
}

/// Copie la partie `part` (pixels) de la mémoire partagée dans `buffer`,
/// rangée par rangée, opaque. `false` si la mémoire ne se lit pas.
fn copy<M: SharedRead>(
    memory: &M,
    size: Size,
    part: Rect,
    buffer: &mut Surface,
    row: &mut Vec<u32>,
) -> bool {
    if part.is_empty() {
        return true;
    }
    let span = |v: i32| usize::try_from(v).unwrap_or(0);
    let width = usize::try_from(size.width).unwrap_or(0);
    let len = span(part.x1().saturating_sub(part.x0()));
    row.clear();
    row.resize(len, 0);
    let mut canvas = buffer.canvas();
    canvas.set_scale(Scale::ONE);
    for y in part.y0()..part.y1() {
        let first = span(y)
            .saturating_mul(width)
            .saturating_add(span(part.x0()));
        if !memory.read(first, row) {
            return false;
        }
        // Une application ne rend pas sa fenêtre translucide.
        for p in row.iter_mut() {
            *p |= 0xFF00_0000;
        }
        let Ok(pixels) = Pixels::new(row, u32::try_from(len).unwrap_or(0), 1, len) else {
            return false;
        };
        canvas.blit(
            &pixels,
            Rect::from_ltrb(0, 0, i32::try_from(len).unwrap_or(0), 1),
            Point::new(part.x0(), y),
        );
    }
    true
}
