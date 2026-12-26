//! Un faux pilote de carte graphique pour les essais : il prête une
//! image, ne montre que les zones présentées, tient un curseur, change de
//! définition, meurt et renaît sur commande, comme le pilote virtio-gpu
//! de Quartz.

use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;

use jaspe_geom::{Point, Rect, Size};

use crate::engine::BlobFault;
use crate::fake_engine::{Offers, PRESENTED, SHOWN};
use crate::{CAP_CURSOR, CAP_SCANOUT, CURSOR_SIDE, Card, Fault, Offer};

/// Ce que le faux pilote a reçu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Calls {
    /// Demandes de ce qu'il offre.
    pub hello: u32,
    /// Images prises.
    pub acquire: u32,
    /// Présentations faites.
    pub presents: u32,
    /// Pixels montrés par ces présentations.
    pub pixels: u64,
    /// Formes du curseur reçues.
    pub shapes: u32,
    /// Places du curseur reçues.
    pub moves: u32,
    /// Curseur caché.
    pub hides: u32,
}

/// Le faux pilote.
#[derive(Debug)]
pub struct FakeCard {
    /// Définition, `None` : pas de carte.
    mode: Option<Size>,
    caps: u64,
    generation: u64,
    alive: bool,
    /// Génération de l'image prêtée, si le client en tient une.
    held: Option<u64>,
    /// L'image prêtée, où le client compose.
    lent: Vec<u32>,
    /// Ce que l'écran montre.
    shown: Vec<u32>,
    cursor: Vec<u32>,
    cursor_at: Option<Point>,
    cursor_shown: bool,
    /// Meurt à cette présentation (comptée depuis 1), sans répondre.
    die_at: Option<u32>,
    calls: Calls,
    /// Ce qu'un moteur de rendu lui offre.
    offers: Option<Rc<RefCell<Offers>>>,
    /// L'écran montre une image du moteur.
    blob: bool,
}

impl FakeCard {
    /// Une carte de définition `mode` (`None` : aucune carte), avec image
    /// de balayage et curseur matériel.
    #[must_use]
    pub fn new(mode: Option<Size>) -> Self {
        let pixels = mode.map_or(0, area);
        Self {
            mode,
            caps: if mode.is_some() {
                CAP_SCANOUT | CAP_CURSOR
            } else {
                0
            },
            generation: 1,
            alive: true,
            held: None,
            lent: Vec::new(),
            shown: vec![0; pixels],
            cursor: Vec::new(),
            cursor_at: None,
            cursor_shown: false,
            die_at: None,
            calls: Calls::default(),
            offers: None,
            blob: false,
        }
    }

    /// Sans curseur matériel.
    #[must_use]
    pub const fn without_cursor(mut self) -> Self {
        self.caps &= !CAP_CURSOR;
        self
    }

    /// Montre aussi les images de ce moteur.
    #[must_use]
    pub fn with_engine(mut self, offers: Rc<RefCell<Offers>>) -> Self {
        self.offers = Some(offers);
        self
    }

    /// L'écran montre-t-il une image du moteur ?
    #[must_use]
    pub const fn shows_engine(&self) -> bool {
        self.blob
    }

    /// Le moteur mort ou la séance fermée, son image quitte l'écran : noir.
    pub fn follow_engine(&mut self) {
        if self.blob && self.offers.as_ref().is_none_or(|o| !o.borrow().open) {
            self.blob = false;
            self.shown.fill(0);
        }
    }

    fn trace(&self, event: u64) {
        if let Some(offers) = &self.offers {
            offers.borrow_mut().trace.push(event);
        }
    }

    /// Ce que l'écran montre, rangée par rangée.
    #[must_use]
    pub fn screen(&self) -> &[u32] {
        &self.shown
    }

    /// Ce que le pilote a reçu.
    #[must_use]
    pub const fn calls(&self) -> Calls {
        self.calls
    }

    /// Forme du curseur tenue ; vide : aucune.
    #[must_use]
    pub fn cursor(&self) -> &[u32] {
        &self.cursor
    }

    /// Place du curseur s'il est montré.
    #[must_use]
    pub fn cursor_at(&self) -> Option<Point> {
        self.cursor_at.filter(|_| self.cursor_shown)
    }

    /// Génération de l'image.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// La définition change (ou la carte disparaît) : nouvelle
    /// génération, l'image prêtée est périmée, l'écran repart noir.
    pub fn set_mode(&mut self, mode: Option<Size>) {
        self.mode = mode;
        self.generation += 1;
        self.shown = vec![0; mode.map_or(0, area)];
    }

    /// Le pilote meurt : plus de réponse.
    pub fn die(&mut self) {
        self.alive = false;
        self.held = None;
        self.cursor.clear();
        self.cursor_at = None;
        self.cursor_shown = false;
    }

    /// Le pilote est relancé : il remet la carte à zéro, tire une autre
    /// génération et ne connaît plus personne.
    pub fn restart(&mut self) {
        self.alive = true;
        self.generation += 1000;
        self.shown = vec![0; self.mode.map_or(0, area)];
    }

    /// Le pilote meurt à la `n`-ième présentation (comptée depuis 1),
    /// sans répondre, comme `quartz-gpud/essai-mort`.
    pub const fn die_at_present(&mut self, n: u32) {
        self.die_at = Some(n);
    }

    fn offer(&self) -> Offer {
        Offer {
            size: self.mode.unwrap_or(Size::new(0, 0)),
            caps: self.caps,
            generation: self.generation,
        }
    }

    /// Une demande réservée au détenteur d'une image à jour.
    fn holder(&self) -> Result<Size, Fault> {
        if !self.alive {
            return Err(Fault::Lost);
        }
        match (self.held, self.mode) {
            (Some(generation), Some(mode)) if generation == self.generation => Ok(mode),
            (_, None) => Err(Fault::Lost),
            _ => Err(Fault::Stale),
        }
    }
}

fn area(size: Size) -> usize {
    size.width as usize * size.height as usize
}

/// Une coordonnée ramenée dans `0..=limit`.
fn clamp(value: i32, limit: u32) -> usize {
    usize::try_from(value).unwrap_or(0).min(limit as usize)
}

impl Card for FakeCard {
    fn hello(&mut self) -> Result<Offer, Fault> {
        self.calls.hello += 1;
        if self.alive {
            Ok(self.offer())
        } else {
            Err(Fault::Lost)
        }
    }

    fn acquire(&mut self) -> Result<Offer, Fault> {
        self.calls.acquire += 1;
        let Some(mode) = self.mode.filter(|_| self.alive) else {
            return Err(Fault::Lost);
        };
        self.held = Some(self.generation);
        self.lent = vec![0; area(mode)];
        Ok(self.offer())
    }

    fn release(&mut self) {
        self.held = None;
        self.lent.clear();
    }

    fn write(&mut self, x: u32, y: u32, pixels: &[u32]) {
        let Ok(mode) = self.holder() else { return };
        if x >= mode.width || y >= mode.height {
            return;
        }
        let start = y as usize * mode.width as usize + x as usize;
        let count = pixels.len().min((mode.width - x) as usize);
        if let (Some(to), Some(from)) =
            (self.lent.get_mut(start..start + count), pixels.get(..count))
        {
            to.copy_from_slice(from);
        }
    }

    fn present(&mut self, rects: &[Rect]) -> Result<(), Fault> {
        if self.alive && self.die_at == Some(self.calls.presents + 1) {
            self.die_at = None;
            self.die();
        }
        let mode = self.holder()?;
        self.calls.presents += 1;
        self.trace(PRESENTED);
        if core::mem::take(&mut self.blob) {
            self.shown.copy_from_slice(&self.lent);
        }
        let width = mode.width as usize;
        for rect in rects {
            let (x0, x1) = (clamp(rect.x0(), mode.width), clamp(rect.x1(), mode.width));
            let (y0, y1) = (clamp(rect.y0(), mode.height), clamp(rect.y1(), mode.height));
            for y in y0..y1 {
                let row = y * width;
                self.shown[row + x0..row + x1].copy_from_slice(&self.lent[row + x0..row + x1]);
            }
            self.calls.pixels += (x1.saturating_sub(x0) * y1.saturating_sub(y0)) as u64;
        }
        Ok(())
    }

    fn show_blob(&mut self, resource: u32, rects: &[Rect]) -> Result<(), BlobFault> {
        self.follow_engine();
        let mode = self.holder().map_err(BlobFault::Card)?;
        let Some(offers) = &self.offers else {
            return Err(BlobFault::Gone);
        };
        let offers = Rc::clone(offers);
        let mut offers = offers.borrow_mut();
        offers.clock += offers.show_cost;
        if !offers.open {
            return Err(BlobFault::Gone);
        }
        let Some(image) = offers.images.get(&resource) else {
            return Err(BlobFault::Taken);
        };
        let whole = [Rect::from_origin_size(Point::ORIGIN, mode)];
        let rects = if rects.is_empty() || !self.blob {
            &whole
        } else {
            rects
        };
        let width = mode.width as usize;
        for rect in rects {
            let (x0, x1) = (clamp(rect.x0(), mode.width), clamp(rect.x1(), mode.width));
            for y in clamp(rect.y0(), mode.height)..clamp(rect.y1(), mode.height) {
                let row = y * width;
                self.shown[row + x0..row + x1].copy_from_slice(&image[row + x0..row + x1]);
            }
        }
        self.blob = true;
        offers.trace.push(SHOWN);
        Ok(())
    }

    fn cursor_shape(&mut self, image: &[u32], hot: Point) -> Result<(), Fault> {
        self.holder()?;
        let side = CURSOR_SIDE as usize;
        if image.len() != side * side || hot != Point::ORIGIN {
            return Err(Fault::Lost);
        }
        self.calls.shapes += 1;
        self.cursor = image.to_vec();
        self.cursor_shown = true;
        Ok(())
    }

    fn cursor_move(&mut self, at: Point) -> Result<(), Fault> {
        let mode = self.holder()?;
        self.calls.moves += 1;
        let fit = |value: i32, limit: u32| {
            value.clamp(
                0,
                i32::try_from(limit).unwrap_or(i32::MAX).saturating_sub(1),
            )
        };
        self.cursor_at = Some(Point::new(fit(at.x, mode.width), fit(at.y, mode.height)));
        Ok(())
    }

    fn cursor_hide(&mut self) -> Result<(), Fault> {
        self.holder()?;
        self.calls.hides += 1;
        self.cursor_shown = false;
        Ok(())
    }
}
