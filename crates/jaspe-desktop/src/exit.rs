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
use jaspe_gpu::engine::{Ask, BlobFault, SceneLayer, Unreachable};

use crate::session::{EngineNews, Platform};
use crate::{Desktop, DesktopError, Exposure, Layer, LayerId};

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

    pub(crate) fn layers(&mut self) -> Result<Vec<Layer>, DesktopError> {
        self.desktop.layers()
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

    /// Copie dans le transfert la zone `zone` de la couche `id`. `false` :
    /// refusé, ou la couche n'est plus celle qui a été décrite.
    pub(crate) fn pixels(&mut self, id: LayerId, size: Size, zone: Rect) -> bool {
        if !self.is_open() || self.desktop.exposure_of(id) != Exposure::Shareable {
            return false;
        }
        let Some(engine) = self.platform.engine() else {
            return false;
        };
        let width = usize::try_from(zone.width()).unwrap_or(0);
        self.desktop.paint_layer(id, size, zone, &mut |row, line| {
            let row = usize::try_from(row).unwrap_or(usize::MAX);
            engine.write(row.saturating_mul(width), line);
        })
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

    /// Montre une image du moteur : c'est le pilote qui juge la ressource.
    pub(crate) fn show(&mut self, resource: u32, zones: &[Rect]) -> Result<(), BlobFault> {
        self.platform
            .card()
            .map_or(Err(BlobFault::Gone), |c| c.show_blob(resource, zones))
    }

    pub(crate) fn tell(&mut self, news: EngineNews) {
        self.platform.engine_news(news);
    }
}
