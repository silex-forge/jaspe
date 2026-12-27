//! La sortie : le seul endroit d'où quelque chose du bureau part vers le
//! moteur de rendu. **Refus par défaut.**
//!
//! La conduite (`accel`) ne tient ni la plateforme ni le bureau : elle n'a
//! que cette valeur. Une demande qui porte du contenu, des pixels ou une
//! scène ne passe que si, à cet instant, [`Desktop::may_leave`] le permet :
//! bureau dit ouvert, aucune surface du système, et chaque fenêtre, chaque
//! aperçu du sélecteur déclaré [`Exposure::Shareable`]. Ce que personne n'a
//! déclaré est protégé.

use alloc::vec::Vec;

use jaspe_geom::{Rect, Size};
use jaspe_gpu::engine::{Ask, BlobFault, SceneLayer, Shared, Unreachable};

use crate::session::{EngineNews, Platform};
use crate::{Desktop, DesktopError, Exposure, Layer, LayerId, WindowId};

/// Pixels peints d'un coup dans une mémoire partagée, à une rangée près : ce
/// qui tient en cache, pour un seul relais de faute.
const BAND: usize = 16 << 10;

/// Où peindre : la surface, la place de ses pixels, et le tampon que la carte
/// ne lit pas.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Target {
    pub(crate) number: u32,
    pub(crate) place: Shared,
    pub(crate) buffer: u32,
}

/// La mémoire partagée ne se peint plus : le moteur l'a reprise.
pub(crate) struct Reclaimed;

pub(crate) struct Exit<'x, 'f, 'a> {
    platform: &'x mut (dyn Platform + 'x),
    desktop: &'x mut Desktop<'f, 'a>,
}

impl<'x, 'f, 'a> Exit<'x, 'f, 'a> {
    pub(crate) fn new(
        platform: &'x mut (dyn Platform + 'x),
        desktop: &'x mut Desktop<'f, 'a>,
    ) -> Self {
        Self { platform, desktop }
    }

    pub(crate) fn now(&mut self) -> u64 {
        self.platform.time().now
    }

    pub(crate) fn screen(&self) -> Size {
        self.desktop.device()
    }

    /// Le bureau permet-il qu'on lui confie quelque chose ?
    pub(crate) fn is_open(&self) -> bool {
        self.desktop.may_leave()
    }

    /// Verrouillé, ou pas encore ouvert : aucune fenêtre n'y est pour rien.
    pub(crate) const fn is_shut(&self) -> bool {
        self.desktop.is_shut()
    }

    pub(crate) fn layers(&mut self) -> Result<Vec<Layer>, DesktopError> {
        self.desktop.describe()
    }

    /// Le moteur tient, ou non, les couches décrites.
    pub(crate) const fn follow(&mut self, on: bool) {
        self.desktop.scene.followed = on;
    }

    /// Cette fenêtre est-elle encore ouverte ?
    pub(crate) fn has(&self, id: WindowId) -> bool {
        self.desktop.seat().stack().rect(id).is_some()
    }

    /// Le moteur est-il là, et vivant pour ce que la plateforme en sait ?
    pub(crate) fn is_there(&mut self) -> bool {
        self.platform.engine().is_some_and(|e| e.is_alive())
    }

    /// Taille du transfert, en mots.
    pub(crate) fn room(&mut self) -> usize {
        self.platform.engine().map_or(0, |e| e.room())
    }

    /// Envoie `ask`. Le transfert n'est jamais prêté sans être effacé.
    pub(crate) fn send(&mut self, ask: Ask) -> Result<Option<[u64; 4]>, Unreachable> {
        if ask.entrusts() && !self.is_open() {
            return Err(Unreachable);
        }
        let engine = self.platform.engine().ok_or(Unreachable)?;
        if matches!(ask, Ask::Lend(_)) {
            engine.wipe();
        }
        engine.send(ask.words(), ask.joined())
    }

    pub(crate) fn outcome(&mut self) -> Result<Option<[u64; 4]>, Unreachable> {
        self.platform.engine().ok_or(Unreachable)?.outcome()
    }

    /// Copie dans le transfert la zone `zone` de la couche `id`, et dit de
    /// quelles fenêtres viennent ces pixels. Rien : refusé, ou la couche n'est
    /// plus celle qui a été décrite.
    pub(crate) fn pixels(&mut self, id: LayerId, size: Size, zone: Rect) -> Option<Vec<WindowId>> {
        if !self.is_open() || self.desktop.exposure_of(id) != Exposure::Shareable {
            return None;
        }
        let engine = self.platform.engine()?;
        let width = usize::try_from(zone.width()).unwrap_or(0);
        let painted = self.desktop.paint_layer(id, size, zone, &mut |row, line| {
            let row = usize::try_from(row).unwrap_or(usize::MAX);
            engine.write(row.saturating_mul(width), line);
        });
        painted.then(|| self.desktop.sources(id))
    }

    /// Cette couche peut-elle être partagée avec le moteur ?
    pub(crate) fn may_share(&self, id: LayerId) -> bool {
        self.desktop.may_share(id)
    }

    /// La plateforme sait-elle projeter une mémoire du moteur ?
    pub(crate) fn shares(&mut self) -> bool {
        self.platform.engine().is_some_and(|e| e.shares())
    }

    /// Projette la mémoire jointe à l'issue qui vient d'être lue.
    pub(crate) fn map(&mut self, number: u32, bytes: u64) -> bool {
        let engine = self.platform.engine();
        engine.is_some_and(|e| e.map(number, bytes))
    }

    /// Retire la projection d'une surface qui en a une. Faux : rien ne le
    /// confirme, ou il n'y a plus de moteur à qui le demander.
    pub(crate) fn unmap(&mut self, number: Option<u32>) -> bool {
        self.platform.engine().is_some_and(|e| e.unmap(number))
    }

    /// [`Exit::pixels`], droit dans la mémoire partagée `to`.
    ///
    /// # Errors
    /// [`Reclaimed`] ; une partie a pu être peinte.
    pub(crate) fn paint(
        &mut self,
        id: LayerId,
        size: Size,
        zone: Rect,
        to: Target,
    ) -> Result<Option<Vec<WindowId>>, Reclaimed> {
        if !self.may_share(id) {
            return Ok(None);
        }
        let engine = self.platform.engine().ok_or(Reclaimed)?;
        let side = |v: i32| u32::try_from(v).unwrap_or(0);
        let width = usize::try_from(zone.width()).unwrap_or(0);
        let (mut next, mut good) = (side(zone.y0()), true);
        let mut band = Vec::with_capacity(BAND.saturating_add(width));
        // Le relais de faute coûte deux appels au noyau : une bande à la fois.
        let mut flush = |band: &mut Vec<u32>| {
            if good && !band.is_empty() {
                let at = to.place.at(to.buffer, side(zone.x0()), next);
                good = engine.paint(to.number, at, to.place.stride, width, band);
                let rows = band.len().checked_div(width).unwrap_or(0);
                next = next.saturating_add(u32::try_from(rows).unwrap_or(0));
            }
            // Une fenêtre ordinaire, mais ses pixels ne restent pas dans le tas.
            jaspe_wipe::zero_words(band);
            band.clear();
            good
        };
        let painted = self.desktop.paint_layer(id, size, zone, &mut |_, line| {
            band.extend_from_slice(line);
            if band.len() >= BAND {
                flush(&mut band);
            }
        });
        if !flush(&mut band) {
            return Err(Reclaimed);
        }
        Ok(painted.then(|| self.desktop.sources(id)))
    }

    /// Écrit la scène dans le transfert.
    pub(crate) fn scene(&mut self, scene: &[SceneLayer]) -> bool {
        let words: Vec<u32> = scene.iter().flat_map(SceneLayer::words).collect();
        if !self.is_open() || words.len() > self.room() {
            return false;
        }
        let Some(engine) = self.platform.engine() else {
            return false;
        };
        engine.write(0, &words);
        true
    }

    /// Efface le transfert.
    pub(crate) fn wipe(&mut self) {
        if let Some(engine) = self.platform.engine() {
            engine.wipe();
        }
    }

    /// Plus rien au moteur : les projections des surfaces partagées retirées,
    /// puis le transfert effacé. `held` : le bureau en tient. Faux : le retrait
    /// n'est pas confirmé.
    pub(crate) fn retire(&mut self, held: bool) -> bool {
        let there = self.platform.engine().is_some();
        let gone = if there { self.unmap(None) } else { !held };
        self.wipe();
        gone
    }

    /// Montre une image du moteur : c'est le pilote qui juge la ressource. La
    /// prochaine image du processeur repeindra tout l'écran.
    pub(crate) fn show(&mut self, resource: u32, zones: &[Rect]) -> Result<(), BlobFault> {
        self.desktop.damage_all();
        self.platform
            .card()
            .map_or(Err(BlobFault::Gone), |c| c.show_blob(resource, zones))
    }

    pub(crate) fn tell(&mut self, news: EngineNews) {
        self.platform.engine_news(news);
    }
}
