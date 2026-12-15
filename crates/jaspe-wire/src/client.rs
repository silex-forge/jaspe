//! Côté application : une [`App`] dessine dans une surface locale,
//! [`Remote`] la recopie dans la mémoire partagée et parle au compositeur.

use alloc::vec::Vec;

use jaspe_geom::{Point, Rect, Size};
use jaspe_raster::{Color, Surface};

use crate::message::{Config, Event, Request, Status, VERSION, Words};

/// Le lien avec le compositeur est perdu (il a fermé, ou le noyau refuse).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lost;

/// Mémoire partagée, vue de l'application qui l'a créée : elle y écrit.
pub trait SharedWrite {
    /// Écrit `pixels` à partir du pixel de rang `first` ; `false` hors de
    /// la mémoire (rien n'est écrit).
    fn write(&mut self, first: usize, pixels: &[u32]) -> bool;
}

/// Ce que le noyau offre à l'application pour joindre le compositeur.
pub trait Transport {
    /// Mémoire partagée créée par l'application.
    type Memory: SharedWrite;

    /// Crée une mémoire de `pixels` pixels de 32 bits.
    ///
    /// # Errors
    /// [`Lost`] si la mémoire est refusée.
    fn share(&mut self, pixels: usize) -> Result<Self::Memory, Lost>;

    /// Appel synchrone : envoie `words` — et, avec `memory`, un double en
    /// lecture seule de sa poignée — puis attend la réponse.
    ///
    /// # Errors
    /// [`Lost`] si le compositeur ne répond plus.
    fn call(&mut self, words: Words, memory: Option<&Self::Memory>) -> Result<Words, Lost>;

    /// Attend que le compositeur signale un événement.
    ///
    /// # Errors
    /// [`Lost`] si le lien est rompu.
    fn wait(&mut self) -> Result<(), Lost>;
}

/// Échec du côté de l'application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    /// Lien perdu.
    Lost,
    /// Le compositeur refuse la demande.
    Refused(Status),
    /// Réponse hors du format.
    Malformed,
    /// Plus de mémoire pour la surface.
    Memory,
}

impl From<Lost> for WireError {
    fn from(_: Lost) -> Self {
        Self::Lost
    }
}

/// Une application, vue du protocole : elle reçoit les événements de sa
/// fenêtre et dessine dans `buffer`, à la taille et à l'échelle de la
/// dernière configuration. Rend la zone redessinée, en unités de
/// l'interface ([`Rect::EMPTY`] : rien). Sur [`Event::Configure`] le tampon
/// est neuf et l'application le redessine en entier.
pub trait App {
    /// Traite un événement.
    fn event(&mut self, event: Event, buffer: &mut Surface) -> Rect;
}

/// Ce qu'un pas a fait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Un événement a été traité : en demander un autre.
    Handled,
    /// Aucun événement : attendre ([`Transport::wait`]).
    Idle,
    /// La fenêtre est fermée : l'application s'arrête.
    Closed,
}

/// Fait tourner une [`App`] chez le compositeur.
pub struct Remote<T: Transport, A: App> {
    link: T,
    app: A,
    config: Config,
    buffer: Surface,
    memory: T::Memory,
    /// Rangée en transit vers la mémoire partagée.
    row: Vec<u32>,
}

impl<T: Transport, A: App> core::fmt::Debug for Remote<T, A> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Remote")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

fn ask<T: Transport>(
    link: &mut T,
    request: Request,
    memory: Option<&T::Memory>,
) -> Result<(Status, [u64; 3]), WireError> {
    let reply = link.call(request.encode(), memory)?;
    Status::of(reply).ok_or(WireError::Malformed)
}

/// Surface locale et mémoire partagée d'une configuration.
fn surface<T: Transport>(link: &mut T, config: &Config) -> Result<(Surface, T::Memory), WireError> {
    let buffer = Surface::scaled(config.size, config.scale, Color::from_argb(0xFF00_0000))
        .map_err(|_| WireError::Memory)?;
    let pixels =
        usize::try_from(u64::from(buffer.width()).saturating_mul(u64::from(buffer.height())))
            .map_err(|_| WireError::Memory)?;
    let memory = link.share(pixels)?;
    Ok((buffer, memory))
}

impl<T: Transport, A: App> Remote<T, A> {
    /// Salue le compositeur, attache la première surface et y fait
    /// dessiner l'application.
    ///
    /// # Errors
    /// [`WireError`] si le compositeur refuse ou ne répond pas.
    pub fn connect(mut link: T, app: A) -> Result<Self, WireError> {
        let (status, payload) = ask(&mut link, Request::Hello { version: VERSION }, None)?;
        if status != Status::Ok {
            return Err(WireError::Refused(status));
        }
        let [look, size, _] = payload;
        let Some(Event::Configure(config)) = Event::decode([1, look, size]) else {
            return Err(WireError::Malformed);
        };
        let (buffer, memory) = surface(&mut link, &config)?;
        let mut remote = Self {
            link,
            app,
            config,
            buffer,
            memory,
            row: Vec::new(),
        };
        remote.attach()?;
        Ok(remote)
    }

    /// L'application.
    pub const fn app(&self) -> &A {
        &self.app
    }

    /// Configuration courante de la fenêtre.
    pub const fn config(&self) -> Config {
        self.config
    }

    /// Attache la surface courante et la fait redessiner en entier. Une
    /// taille refusée n'est pas une faute : la fenêtre vient de changer,
    /// la configuration suivante attend dans la file.
    fn attach(&mut self) -> Result<(), WireError> {
        let size = Size::new(self.buffer.width(), self.buffer.height());
        let (status, _) = ask(&mut self.link, Request::Attach { size }, Some(&self.memory))?;
        let attached = match status {
            Status::Ok => true,
            Status::BadSize => false,
            other => return Err(WireError::Refused(other)),
        };
        let _ = self
            .app
            .event(Event::Configure(self.config), &mut self.buffer);
        if attached {
            let whole = Rect::from_origin_size(Point::ORIGIN, self.config.size);
            self.commit(whole)?;
        }
        Ok(())
    }

    /// Recopie `rect` (en unités) dans la mémoire partagée et le signale.
    fn commit(&mut self, rect: Rect) -> Result<(), WireError> {
        let part = self
            .config
            .scale
            .rect(&rect)
            .intersect(&self.buffer.bounds());
        if part.is_empty() {
            return Ok(());
        }
        let width = usize::try_from(self.buffer.width()).unwrap_or(0);
        let span = |v: i32| usize::try_from(v).unwrap_or(0);
        for y in part.y0()..part.y1() {
            self.row.clear();
            for x in part.x0()..part.x1() {
                self.row.push(self.buffer.pixel(x, y).unwrap_or(0));
            }
            let first = span(y)
                .saturating_mul(width)
                .saturating_add(span(part.x0()));
            if !self.memory.write(first, &self.row) {
                return Err(WireError::Memory);
            }
        }
        match ask(&mut self.link, Request::Commit { rect: part }, None)?.0 {
            // Taille périmée : la configuration suivante fera tout refaire.
            Status::Ok | Status::BadSize | Status::NoSurface => Ok(()),
            other => Err(WireError::Refused(other)),
        }
    }

    /// Demande un événement et le traite.
    ///
    /// # Errors
    /// [`WireError`] si le compositeur refuse ou ne répond pas.
    pub fn step(&mut self) -> Result<Step, WireError> {
        let (status, payload) = ask(&mut self.link, Request::NextEvent, None)?;
        match status {
            Status::Ok => {}
            Status::Empty => return Ok(Step::Idle),
            Status::Closed => return Ok(Step::Closed),
            other => return Err(WireError::Refused(other)),
        }
        let event = Event::decode(payload).ok_or(WireError::Malformed)?;
        match event {
            Event::Configure(config) => {
                let (buffer, memory) = surface(&mut self.link, &config)?;
                self.config = config;
                self.buffer = buffer;
                self.memory = memory;
                self.attach()?;
            }
            Event::CloseRequested => {
                let _ = self.app.event(event, &mut self.buffer);
                // Premier protocole : la fermeture demandée est accordée.
                let _ = ask(&mut self.link, Request::Bye, None)?;
                return Ok(Step::Closed);
            }
            Event::Input(_) | Event::Focused => {
                let drawn = self.app.event(event, &mut self.buffer);
                self.commit(drawn)?;
            }
        }
        Ok(Step::Handled)
    }

    /// Tourne jusqu'à la fermeture de la fenêtre.
    ///
    /// # Errors
    /// Celles de [`Remote::step`].
    pub fn run(mut self) -> Result<(), WireError> {
        loop {
            match self.step()? {
                Step::Handled => {}
                Step::Idle => self.link.wait()?,
                Step::Closed => return Ok(()),
            }
        }
    }
}
