//! Le bureau montré par une carte graphique, sans dépendre d'un noyau ni
//! d'un pilote :
//!
//! - ce que le compositeur attend du pilote, derrière le trait [`Card`] :
//!   ce qu'il offre ([`Offer`] : définition, capacités, génération),
//!   l'image de balayage prêtée (`acquire`, `write`, `release`), les zones
//!   présentées, le curseur matériel ;
//! - la conduite de l'écran ([`Output`]) : composer dans l'image de la
//!   carte au lieu du tampon du micrologiciel (GOP), ne présenter que les
//!   zones abîmées, tenir le curseur matériel (sa forme envoyée une fois,
//!   puis seulement sa place), tout recomposer à une génération nouvelle
//!   (définition changée, pilote relancé), et revenir au tampon du
//!   micrologiciel quand la carte se tait, puis la reprendre quand elle
//!   répond de nouveau ;
//! - la voie vers un moteur de rendu accéléré ([`engine`]), facultatif ;
//! - un faux pilote et un faux moteur pour les essais ([`fake::FakeCard`],
//!   [`fake_engine::FakeEngine`]).
//!
//! Sans moteur, le rendu est sur processeur et opaque : la carte ne fait
//! que montrer l'image qu'on lui donne, sans aucun effet.
//!
//! Chaque décision rend un [`Switch`] : rester, passer à la carte (tout
//! redessiner à sa taille) ou revenir au micrologiciel (tout redessiner).

#![no_std]

extern crate alloc;

pub mod engine;
pub mod fake;
pub mod fake_engine;

use alloc::vec::Vec;

use jaspe_geom::{Point, Rect, Size};
use jaspe_raster::Pixels;

use crate::engine::BlobFault;

/// Capacité : une image de balayage.
pub const CAP_SCANOUT: u64 = 1;
/// Capacité : un curseur matériel.
pub const CAP_CURSOR: u64 = 2;
/// Côté de l'image d'un curseur matériel, en pixels.
pub const CURSOR_SIDE: u32 = 64;
/// Zones présentées d'un coup, au plus : au-delà, elles sont fondues en
/// une seule qui les couvre toutes.
pub const MAX_RECTS: usize = 16;

/// Ce que la carte offre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offer {
    /// Définition, nulle sans carte.
    pub size: Size,
    /// Capacités ([`CAP_SCANOUT`], [`CAP_CURSOR`]).
    pub caps: u64,
    /// Génération de l'image : elle change avec la définition et quand le
    /// pilote est relancé.
    pub generation: u64,
}

/// Pourquoi la carte n'a pas servi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// L'image tenue est périmée ou n'est plus tenue (définition changée,
    /// pilote relancé) : la reprendre et tout présenter.
    Stale,
    /// Le pilote ne répond plus, ou la carte est en panne : revenir au
    /// tampon du micrologiciel.
    Lost,
}

/// Le pilote de la carte, vu du compositeur.
pub trait Card {
    /// Ce que le pilote offre.
    ///
    /// # Errors
    /// [`Fault`].
    fn hello(&mut self) -> Result<Offer, Fault>;

    /// Prend l'image de balayage et la rend accessible à [`Card::write`].
    ///
    /// # Errors
    /// [`Fault`] : aucune image n'est tenue.
    fn acquire(&mut self) -> Result<Offer, Fault>;

    /// Rend l'image tenue ; sans image, rien.
    fn release(&mut self);

    /// Écrit `pixels` (`0xAARRGGBB`, opaques) dans l'image tenue, rangée
    /// `y`, à partir de la colonne `x` ; ce qui sort de l'image est ignoré.
    fn write(&mut self, x: u32, y: u32, pixels: &[u32]);

    /// Montre `rects` de l'image : la réponse vient une fois les pixels à
    /// l'écran.
    ///
    /// # Errors
    /// [`Fault`].
    fn present(&mut self, rects: &[Rect]) -> Result<(), Fault>;

    /// Montre l'image `resource` du moteur de rendu à la place de l'image de
    /// balayage : les zones `rects` seulement, ou tout si aucune. Une
    /// présentation ordinaire ([`Card::present`]) ramène l'image de balayage
    /// **entière**. Par défaut : aucune image de moteur.
    ///
    /// # Errors
    /// [`BlobFault`].
    fn show_blob(&mut self, _resource: u32, _rects: &[Rect]) -> Result<(), BlobFault> {
        Err(BlobFault::Gone)
    }

    /// Donne la forme du curseur (`image`, [`CURSOR_SIDE`]²
    /// pixels `0xAARRGGBB`, point actif `hot`) et le montre.
    ///
    /// # Errors
    /// [`Fault`].
    fn cursor_shape(&mut self, image: &[u32], hot: Point) -> Result<(), Fault>;

    /// Place le curseur, sans rien recomposer.
    ///
    /// # Errors
    /// [`Fault`].
    fn cursor_move(&mut self, at: Point) -> Result<(), Fault>;

    /// Cache le curseur.
    ///
    /// # Errors
    /// [`Fault`].
    fn cursor_hide(&mut self) -> Result<(), Fault>;
}

/// Ce que le compositeur fait après une décision de [`Output`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// Rien ne change.
    Stay,
    /// Composer désormais dans l'image de la carte, de cette taille, et
    /// tout redessiner ; le curseur est matériel si
    /// [`Output::hardware_cursor`].
    Card(Size),
    /// La carte est perdue : composer de nouveau dans le tampon du
    /// micrologiciel, tout redessiner, curseur dessiné.
    Firmware,
}

/// Le curseur matériel tel que la carte le tient.
#[derive(Debug, Default)]
struct Cursor {
    /// Forme donnée à l'image actuelle ; vide : aucune.
    image: Vec<u32>,
    /// Place donnée.
    at: Option<Point>,
    /// Montré.
    shown: bool,
}

/// La conduite de l'écran : carte ou tampon du micrologiciel.
#[derive(Debug)]
pub struct Output {
    /// Plus grande définition que le compositeur sait tenir ; une carte
    /// plus grande n'est pas prise.
    limit: Size,
    /// L'image tenue, s'il y en a une.
    held: Option<Offer>,
    /// Zones écrites depuis la dernière présentation.
    damage: Vec<Rect>,
    cursor: Cursor,
    /// La carte vient d'être perdue : le battement qui suit la laisse,
    /// pour que le micrologiciel montre une image entière avant qu'un
    /// pilote relancé aussitôt ne la reprenne.
    rest: bool,
}

impl Output {
    /// Commence sur le tampon du micrologiciel ; ne prendra pas de carte
    /// plus grande que `limit`.
    #[must_use]
    pub const fn new(limit: Size) -> Self {
        Self {
            limit,
            held: None,
            damage: Vec::new(),
            cursor: Cursor {
                image: Vec::new(),
                at: None,
                shown: false,
            },
            rest: false,
        }
    }

    /// Définition de l'image tenue ; `None` : sur le micrologiciel.
    #[must_use]
    pub fn card(&self) -> Option<Size> {
        self.held.map(|offer| offer.size)
    }

    /// Le curseur est tenu par la carte : le compositeur ne le dessine
    /// pas.
    #[must_use]
    pub fn hardware_cursor(&self) -> bool {
        self.held.is_some_and(|offer| offer.caps & CAP_CURSOR != 0)
    }

    fn usable(&self, offer: &Offer) -> bool {
        offer.caps & CAP_SCANOUT != 0
            && offer.size.width > 0
            && offer.size.height > 0
            && offer.size.width <= self.limit.width
            && offer.size.height <= self.limit.height
    }

    /// Un battement : demande au pilote ce qu'il offre. Sur le
    /// micrologiciel, une carte qui répond est prise ; sur la carte, une
    /// génération nouvelle fait reprendre l'image, un pilote muet fait
    /// revenir au micrologiciel. Le battement qui suit une perte ne
    /// reprend rien.
    pub fn tick<C: Card + ?Sized>(&mut self, card: &mut C) -> Switch {
        if core::mem::take(&mut self.rest) {
            return Switch::Stay;
        }
        let offer = card.hello();
        match (self.held, offer) {
            (Some(held), Ok(offer))
                if offer.generation == held.generation && self.usable(&offer) =>
            {
                Switch::Stay
            }
            (Some(_), Ok(_) | Err(Fault::Stale)) => self.retake(card),
            (Some(_), Err(Fault::Lost)) => self.lose(card),
            (None, Ok(offer)) if self.usable(&offer) => self.take(card),
            (None, _) => Switch::Stay,
        }
    }

    /// Recopie la zone `rect` de `frame` (le tampon arrière, de la taille
    /// de l'image) dans l'image de la carte et la note à présenter ; rognée
    /// à l'image. Faux sans image tenue : au compositeur de présenter au
    /// tampon du micrologiciel.
    pub fn write<C: Card + ?Sized>(
        &mut self,
        card: &mut C,
        frame: &Pixels<'_>,
        rect: Rect,
    ) -> bool {
        let Some(offer) = self.held else {
            return false;
        };
        let bounds = Rect::from_origin_size(Point::ORIGIN, offer.size).intersect(&frame.bounds());
        let zone = rect.intersect(&bounds);
        if zone.is_empty() {
            return true;
        }
        let (x0, x1) = (index(zone.x0()), index(zone.x1()));
        let columns = (x0 as usize)..(x1 as usize);
        for y in index(zone.y0())..index(zone.y1()) {
            if let Some(part) = frame.pixel_row(y).and_then(|row| row.get(columns.clone())) {
                card.write(x0, y, part);
            }
        }
        self.damaged(zone);
        true
    }

    /// Présente à la carte les zones écrites depuis la dernière fois.
    pub fn finish<C: Card + ?Sized>(&mut self, card: &mut C) -> Switch {
        if self.held.is_none() || self.damage.is_empty() {
            self.damage.clear();
            return Switch::Stay;
        }
        let rects = core::mem::take(&mut self.damage);
        let done = card.present(&rects);
        self.damage = rects;
        self.damage.clear();
        self.settle(card, done)
    }

    /// Le curseur matériel montré en `at` (pixels de l'écran), de forme
    /// `image`, ou caché (`None`). La forme n'est envoyée que si elle
    /// change (ou à une image nouvelle), la place que si elle change.
    /// Sans curseur matériel, rien.
    pub fn cursor<C: Card + ?Sized>(
        &mut self,
        card: &mut C,
        image: &[u32],
        at: Option<Point>,
    ) -> Switch {
        if !self.hardware_cursor() {
            return Switch::Stay;
        }
        let done = match at {
            None if self.cursor.shown => card.cursor_hide().map(|()| {
                self.cursor.shown = false;
            }),
            None => Ok(()),
            Some(at) => self.show_cursor(card, image, at),
        };
        self.settle(card, done)
    }

    fn show_cursor<C: Card + ?Sized>(
        &mut self,
        card: &mut C,
        image: &[u32],
        at: Point,
    ) -> Result<(), Fault> {
        let fresh = !self.cursor.shown || self.cursor.image != image;
        if fresh {
            card.cursor_shape(image, Point::ORIGIN)?;
            self.cursor.image.clear();
            self.cursor.image.extend_from_slice(image);
            self.cursor.shown = true;
        }
        if fresh || self.cursor.at != Some(at) {
            card.cursor_move(at)?;
            self.cursor.at = Some(at);
        }
        Ok(())
    }

    /// Ce que devient l'écran après un appel à la carte.
    fn settle<C: Card + ?Sized>(&mut self, card: &mut C, done: Result<(), Fault>) -> Switch {
        match done {
            Ok(()) => Switch::Stay,
            Err(Fault::Stale) => self.retake(card),
            Err(Fault::Lost) => self.lose(card),
        }
    }

    /// Prend l'image de la carte ; `Card` si elle est utilisable. Le
    /// curseur est à redonner : une image nouvelle ne le connaît pas.
    fn take<C: Card + ?Sized>(&mut self, card: &mut C) -> Switch {
        let was = self.held.take().is_some();
        self.damage.clear();
        self.cursor = Cursor::default();
        match card.acquire() {
            Ok(offer) if self.usable(&offer) => {
                self.held = Some(offer);
                Switch::Card(offer.size)
            }
            Ok(_) => {
                card.release();
                if was { Switch::Firmware } else { Switch::Stay }
            }
            Err(_) if was => Switch::Firmware,
            Err(_) => Switch::Stay,
        }
    }

    /// Rend l'image périmée et en reprend une.
    fn retake<C: Card + ?Sized>(&mut self, card: &mut C) -> Switch {
        card.release();
        self.take(card)
    }

    /// La carte s'est tue : retour au micrologiciel.
    fn lose<C: Card + ?Sized>(&mut self, card: &mut C) -> Switch {
        card.release();
        self.held = None;
        self.damage.clear();
        self.cursor = Cursor::default();
        self.rest = true;
        Switch::Firmware
    }

    /// Note la zone `rect`, écrite dans l'image.
    fn damaged(&mut self, rect: Rect) {
        self.damage.push(rect);
        if self.damage.len() > MAX_RECTS {
            let all = self
                .damage
                .iter()
                .fold(Rect::from_ltrb(0, 0, 0, 0), |acc, r| {
                    if acc.is_empty() { *r } else { acc.union(r) }
                });
            self.damage.clear();
            self.damage.push(all);
        }
    }
}

/// Une coordonnée positive en index ; négative : 0.
fn index(value: i32) -> u32 {
    u32::try_from(value).unwrap_or(0)
}
