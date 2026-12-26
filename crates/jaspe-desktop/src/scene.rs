//! L'écran **décrit** au lieu d'être peint : une liste de couches, de
//! l'arrière vers l'avant, pour un moteur de rendu accéléré (demandes
//! d'Opale OJ-1, OJ-3 et OJ-7). Le chemin processeur ([`Desktop::render`])
//! n'en dépend pas.

use alloc::vec::Vec;

use jaspe_geom::{Point, Rect, Region, Scale, Size};

use crate::{Chrome, Desktop, DesktopError, Look, Mode, STRATE, WindowId};

/// Qui est une couche. L'identifiant d'une fenêtre ne change pas tant qu'elle
/// est ouverte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerId {
    /// Le fond d'écran.
    Wallpaper,
    /// Une fenêtre, décorations et strate comprises.
    Window(WindowId),
    /// Le panneau du bureau.
    Panel,
    /// Le lanceur, qui couvre la zone des fenêtres.
    Launcher,
    /// Le sélecteur de fenêtres, qui couvre l'écran.
    Switcher,
    /// Le curseur dessiné par le bureau.
    Cursor,
}

/// Une couche.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layer {
    /// Qui elle est.
    pub id: LayerId,
    /// Où elle est posée, en pixels d'écran ; elle peut en déborder.
    pub rect: Rect,
    /// Opacité ; 255 : opaque.
    pub opacity: u8,
    /// Couche du système : opaque, devant toutes les applications, et sans
    /// aucun pixel d'une application.
    pub system: bool,
    /// Ce qui a changé **dans** la couche depuis la dernière description,
    /// dans son repère et en pixels. Un déplacement ou un changement d'ordre
    /// n'y figure pas : le moteur les voit.
    pub damage: Vec<Rect>,
}

/// Ce qui, changé, oblige à repeindre toute une couche.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    size: Size,
    chrome: Option<Chrome>,
    look: Look,
    scale: Scale,
}

/// Ce que les descriptions passées ont déjà dit.
#[derive(Debug, Default)]
pub(crate) struct Tracker {
    seen: Vec<(LayerId, Key)>,
    /// Zones changées, en unités de l'interface, dans le repère de la couche.
    pending: Vec<(LayerId, Region)>,
    /// Un moteur tient les couches décrites : ce qui change s'ajoute même
    /// quand le processeur dessine.
    pub(crate) followed: bool,
}

impl Tracker {
    pub(crate) fn changed(&mut self, id: LayerId, rect: Rect) {
        match self.pending.iter_mut().find(|(l, _)| *l == id) {
            Some((_, region)) => region.add(rect),
            None => {
                let mut region = Region::new();
                region.add(rect);
                self.pending.push((id, region));
            }
        }
    }

    /// Le processeur a dessiné. Sans moteur à tenir au courant, tout
    /// repartira de zéro.
    pub(crate) fn rendered(&mut self) {
        if !self.followed {
            self.seen.clear();
            self.pending.clear();
        }
    }

    /// Cette couche sera à redire en entier.
    pub(crate) fn renew(&mut self, id: LayerId) {
        self.seen.retain(|(l, _)| *l != id);
    }

    /// La couche est peinte maintenant, avec cet état-là : si la description
    /// en a dit un autre, elle est à redire en entier, même revenue au premier.
    fn painted(&mut self, id: LayerId, key: Key) {
        self.seen.retain(|(l, k)| *l != id || *k == key);
    }
}

impl Desktop<'_, '_> {
    /// L'écran en couches, de l'arrière vers l'avant, avec ce qui a changé
    /// dans chacune depuis le dernier appel. Le prochain [`Desktop::render`]
    /// repeindra tout l'écran.
    ///
    /// # Errors
    /// Celles de [`Desktop::render`].
    pub fn layers(&mut self) -> Result<Vec<Layer>, DesktopError> {
        let layers = self.describe()?;
        self.damage_all();
        Ok(layers)
    }

    /// [`Desktop::layers`], sans rien prendre au processeur : ce qu'il a à
    /// repeindre reste noté.
    pub(crate) fn describe(&mut self) -> Result<Vec<Layer>, DesktopError> {
        self.pump()?;
        self.sort_damage();
        let parts = self.layer_parts();
        let mut layers = Vec::with_capacity(parts.len());
        let mut seen = Vec::with_capacity(parts.len());
        for (id, logical, chrome) in parts {
            let rect = self.placed(id, logical);
            let key = self.key(logical, chrome);
            let whole = Rect::from_origin_size(Point::ORIGIN, rect.size());
            let known = self.scene.seen.iter().any(|(l, k)| *l == id && *k == key);
            let damage = if known {
                let scale = self.scale();
                self.scene
                    .pending
                    .iter()
                    .find(|(l, _)| *l == id)
                    .map(|(_, region)| {
                        region
                            .rects()
                            .iter()
                            .map(|r| scale.rect(r).intersect(&whole))
                            .filter(|r| !r.is_empty())
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                alloc::vec![whole]
            };
            seen.push((id, key));
            layers.push(Layer {
                id,
                rect,
                opacity: u8::MAX,
                // Le curseur reste au-dessus d'une invite du système ; le
                // panneau porte l'indicateur de confiance : rien d'une
                // application ne passe devant.
                system: chrome.is_some_and(|c| c.fixed)
                    || matches!(id, LayerId::Cursor | LayerId::Panel),
                damage,
            });
        }
        self.scene.seen = seen;
        self.scene.pending.clear();
        Ok(layers)
    }

    const fn key(&self, logical: Rect, chrome: Option<Chrome>) -> Key {
        Key {
            size: logical.size(),
            chrome,
            look: self.look(),
            scale: self.scale(),
        }
    }

    /// La couche `id` va être peinte telle qu'elle est à cet instant. Le
    /// sélecteur porte toutes les autres.
    pub(crate) fn note_painted(&mut self, id: LayerId) {
        for (layer, logical, chrome) in self.layer_parts() {
            if layer == id || id == LayerId::Switcher {
                let key = self.key(logical, chrome);
                self.scene.painted(layer, key);
            }
        }
    }

    /// Où est cette couche, en pixels de l'écran. Une couche qui peut
    /// déborder garde son rectangle entier : le moteur la découpe. Celles de
    /// l'écran emportent la bande que l'échelle laisse hors du bureau.
    fn placed(&self, id: LayerId, logical: Rect) -> Rect {
        match id {
            LayerId::Window(_) | LayerId::Cursor => self.scale().rect(&logical),
            _ => self.device_rect(logical),
        }
    }

    /// La place de la couche `id`, si elle est montrée.
    pub(crate) fn layer_rect(&self, id: LayerId) -> Option<Rect> {
        self.layer_parts()
            .into_iter()
            .find(|(l, ..)| *l == id)
            .map(|(_, logical, _)| self.placed(id, logical))
    }

    /// **Le seul endroit** qui dit de quelles fenêtres cette couche, peinte à
    /// l'instant, porte des pixels : elle ne leur survit pas.
    pub(crate) fn sources(&self, id: LayerId) -> Vec<WindowId> {
        match id {
            LayerId::Window(w) => alloc::vec![w],
            // Le bureau entier composé, et les aperçus.
            LayerId::Switcher => self.seat().stack().order().to_vec(),
            LayerId::Wallpaper | LayerId::Panel | LayerId::Launcher | LayerId::Cursor => Vec::new(),
        }
    }

    /// Une surface du système est ouverte, même réduite.
    pub(crate) fn shows_system(&self) -> bool {
        let seat = self.seat();
        let mut open = seat.stack().order().iter();
        open.any(|id| seat.chrome(*id).is_some_and(|c| c.fixed))
    }

    /// Les couches à montrer : identité, rectangle en unités de l'interface
    /// et, pour une fenêtre, son état.
    fn layer_parts(&self) -> Vec<(LayerId, Rect, Option<Chrome>)> {
        let screen = Rect::from_origin_size(Point::ORIGIN, self.seat().screen());
        let stack = self.seat().stack();
        let mut parts = Vec::new();
        if self.shown_mode() == Mode::Launcher {
            parts.push((LayerId::Launcher, stack.area(), None));
        } else {
            parts.push((LayerId::Wallpaper, screen, None));
            for &id in stack.order() {
                if let Some(r) = stack.rect(id).filter(|_| !stack.is_minimized(id)) {
                    let foot =
                        Rect::from_ltrb(r.x0(), r.y0(), r.x1(), r.y1().saturating_add(STRATE));
                    parts.push((LayerId::Window(id), foot, self.seat().chrome(id)));
                }
            }
        }
        parts.push((LayerId::Panel, self.seat().panel_rect(), None));
        if self.shown_mode() == Mode::Switcher {
            parts.push((LayerId::Switcher, screen, None));
        }
        if let Some(cursor) = self.cursor_footprint() {
            parts.push((LayerId::Cursor, cursor, None));
        }
        parts
    }
}
