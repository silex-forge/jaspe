//! Une surface partagée, vue du bureau : où la peindre, ce qui y a changé, et
//! combien de zones le moteur en garde en attente.
//!
//! **Une zone ne se dit que par [`Held::announce`]** : [`Announce`] n'a pas
//! d'autre naissance, et la demande au moteur ne se fait que d'elle. Quatre
//! surfaces au plus et [`SAID_MOST`] zones chacune : jamais plus que les 64 que
//! le moteur garde.

use alloc::vec::Vec;

use jaspe_geom::Rect;
use jaspe_gpu::engine::{Ask, BUFFERS, MAX_ZONES};

use crate::Layer;
use crate::exit::Target;

/// Fenêtres partagées à la fois, au plus : une image dit au moins une zone de
/// chacune.
pub(crate) const SHARED_MOST: usize = SHARED_ZONES;
/// Zones dites pour une image, au plus, toutes fenêtres confondues : au-delà,
/// une seule couvre toutes celles d'une fenêtre.
const SHARED_ZONES: usize = 4;
/// Zones d'une surface dites et pas encore prises par une image, au plus. Au
/// delà, la surface se rend, ce qui les prend toutes, et se copie.
const SAID_MOST: usize = MAX_ZONES as usize / SHARED_MOST;

/// Une zone peinte dans un tampon, à dire au moteur.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Announce {
    number: u32,
    buffer: u32,
    zone: Rect,
}

impl Announce {
    pub(crate) const fn ask(self) -> Ask {
        Ask::Damage {
            number: self.number,
            buffer: self.buffer,
            zone: self.zone,
        }
    }
}

/// Une surface partagée.
#[derive(Debug)]
pub(crate) struct Held {
    /// Où la peindre : le tampon qu'aucune image en cours ne lit.
    to: Target,
    /// Ce qui y a changé et n'est pas encore peint.
    dirty: Vec<Rect>,
    /// Zones dites, ou en route, qu'aucune image n'a prises.
    said: usize,
}

impl Held {
    pub(crate) const fn new(to: Target) -> Self {
        Self {
            to,
            dirty: Vec::new(),
            said: 0,
        }
    }

    pub(crate) const fn number(&self) -> u32 {
        self.to.number
    }

    pub(crate) const fn target(&self) -> Target {
        self.to
    }

    pub(crate) fn soil(&mut self, zone: Rect) {
        if !zone.is_empty() && !self.dirty.iter().any(|d| d.contains_rect(&zone)) {
            self.dirty.push(zone);
        }
        if self.dirty.len() > SHARED_ZONES {
            self.gather();
        }
    }

    /// Une seule zone couvre toutes les siennes. Rien n'est peint encore : elle
    /// le sera en entier.
    fn gather(&mut self) {
        let all = self.dirty.drain(..).reduce(|a, b| a.union(&b));
        self.dirty.extend(all);
    }

    /// Ce qui est à peindre, et ne l'est plus : à salir de nouveau si ce n'est
    /// pas fait.
    pub(crate) fn take(&mut self) -> Vec<Rect> {
        core::mem::take(&mut self.dirty)
    }

    /// Cette zone vient d'y être peinte. Rien : trop en attendent déjà.
    pub(crate) fn announce(&mut self, zone: Rect) -> Option<Announce> {
        if self.said >= SAID_MOST {
            return None;
        }
        self.said = self.said.saturating_add(1);
        Some(Announce {
            number: self.to.number,
            buffer: self.to.buffer,
            zone,
        })
    }

    /// Une image est demandée : la carte lit ce tampon jusqu'à sa bonne issue,
    /// la suite se peint dans l'autre.
    pub(crate) const fn flip(&mut self) {
        self.to.buffer = self.to.buffer.saturating_add(1) % BUFFERS;
    }

    /// Cette image a une bonne issue : toutes les zones dites sont prises.
    pub(crate) const fn taken(&mut self) {
        self.said = 0;
    }
}

/// Combien de zones à dire pour cette image, une fois réunies s'il le faut.
pub(crate) fn few(shared: &mut [Held]) -> usize {
    let count = |shared: &[Held]| shared.iter().map(|h| h.dirty.len()).sum();
    if count(shared) > SHARED_ZONES {
        shared.iter_mut().for_each(Held::gather);
    }
    count(shared)
}

/// Reste-t-il quelque chose à voir de `seen`, derrière toutes ces couches
/// ensemble ? Les morceaux ne se recouvrent pas.
pub(crate) fn is_seen(seen: Rect, above: &[Layer]) -> bool {
    let mut left = alloc::vec![seen];
    for a in above {
        left = left.iter().flat_map(|r| r.without(&a.rect)).collect();
        left.retain(|r| !r.is_empty());
    }
    left.iter().any(|r| !r.is_empty())
}

#[cfg(test)]
mod tests {
    use jaspe_gpu::engine::Shared;

    use super::*;
    use crate::LayerId;

    fn layer(x0: i32, y0: i32, x1: i32, y1: i32) -> Layer {
        Layer {
            id: LayerId::Panel,
            rect: Rect::from_ltrb(x0, y0, x1, y1),
            opacity: 255,
            damage: Vec::new(),
            system: false,
        }
    }

    #[test]
    fn several_layers_hide_a_window_together() {
        let window = Rect::from_ltrb(10, 10, 110, 90);
        let (left, right) = (layer(0, 0, 60, 100), layer(60, 0, 120, 100));
        assert!(is_seen(window, &[]));
        assert!(is_seen(window, core::slice::from_ref(&left)));
        assert!(!is_seen(window, &[left.clone(), right]));
        // Une colonne reste entre les deux.
        assert!(is_seen(window, &[left, layer(61, 0, 120, 100)]));
        assert!(!is_seen(Rect::default(), &[]), "hors de l'écran");
        // Si morcelée soit-elle, le compte est exact.
        let mut dots: Vec<_> = (0..40)
            .map(|n| layer(11 + n * 2, 20, 12 + n * 2, 21))
            .collect();
        assert!(is_seen(window, &dots));
        dots.push(layer(0, 0, 200, 20));
        dots.push(layer(0, 21, 200, 100));
        assert!(is_seen(window, &dots));
        dots.extend((0..60).map(|n| layer(10 + n * 2, 20, 11 + n * 2, 21)));
        dots.push(layer(91, 20, 110, 21));
        assert!(!is_seen(window, &dots));
    }

    /// Au-delà de quatre, une seule zone couvre tout, avant d'être peinte.
    #[test]
    fn the_zones_of_a_shared_surface_are_few() {
        let held = || {
            Held::new(Target {
                number: 1,
                place: Shared {
                    stride: 64,
                    step: 4096,
                },
                buffer: 0,
            })
        };
        let mut all = [held(), held(), held()];
        let mut held = held();
        let dot = |n: i32| Rect::from_ltrb(n * 10, n * 10, n * 10 + 1, n * 10 + 1);
        held.soil(Rect::default());
        assert!(held.dirty.is_empty());
        for n in 0..4 {
            held.soil(dot(n));
            held.soil(dot(n));
        }
        assert_eq!(held.dirty.len(), 4);
        held.soil(dot(4));
        assert_eq!(held.dirty, [Rect::from_ltrb(0, 0, 41, 41)]);
        // De même pour toutes ensemble : quatre passent, cinq se réunissent.
        all[0].soil(dot(0));
        all[0].soil(dot(1));
        all[1].soil(dot(2));
        all[1].soil(dot(3));
        assert_eq!(few(&mut all), 4);
        all[1].soil(dot(4));
        assert_eq!(few(&mut all), 2);
        assert_eq!(all[0].dirty, [Rect::from_ltrb(0, 0, 11, 11)]);
        assert_eq!(all[1].dirty, [Rect::from_ltrb(20, 20, 41, 41)]);
    }

    /// Ce que le moteur garde en attente ne dépasse jamais ce qu'il accepte,
    /// quoi qu'on lui dise ; une image prise, tout recommence.
    #[test]
    fn no_more_zones_wait_than_the_engine_keeps() {
        let place = Shared {
            stride: 64,
            step: 4096,
        };
        let new = |number| {
            Held::new(Target {
                number,
                place,
                buffer: 0,
            })
        };
        let mut all: Vec<_> = (1..).take(SHARED_MOST).map(new).collect();
        let zone = Rect::from_ltrb(0, 0, 1, 1);
        let said = |all: &mut [Held]| {
            let tries = all
                .iter_mut()
                .flat_map(|h| (0..100).map(|_| h.announce(zone)));
            tries.flatten().count()
        };
        assert_eq!(said(&mut all), MAX_ZONES as usize);
        assert_eq!(said(&mut all), 0);
        all[1].flip();
        assert!(all[1].announce(zone).is_none(), "demandée n'est pas prise");
        all[1].taken();
        assert_eq!(said(&mut all), SAID_MOST);
    }
}
