//! Cache des images teintées, borné en octets, éviction de la moins
//! récemment servie.

use alloc::collections::BTreeMap;

use silex_svg_subset::Icon;

use crate::{Atlas, IconError, IconId, IconImage, IconSize, Paint, render};

/// Budget par défaut : 1 Mio (≈ 64 icônes de 64 px, 450 de 24 px).
pub const DEFAULT_CACHE_BYTES: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    id: IconId,
    size: IconSize,
    scale: u32,
    line: bool,
    colors: [u32; 4],
}

impl Key {
    fn new(id: IconId, size: IconSize, scale: u32, paint: &Paint) -> Self {
        let (line, colors) = match *paint {
            Paint::Color(c) => (false, c.map(silex_raster::Color::argb)),
            Paint::Line(c) => (true, [c.argb(), 0, 0, 0]),
        };
        Self {
            id,
            size,
            scale,
            line,
            colors,
        }
    }
}

/// Cache d'icônes teintées (un par fil de rendu : sans verrou).
#[derive(Debug)]
pub struct IconCache {
    budget: usize,
    used: usize,
    tick: u64,
    entries: BTreeMap<Key, (u64, IconImage)>,
}

impl IconCache {
    /// Cache vide de `budget` octets. Une image plus grande que le budget
    /// est gardée seule (le cache dépasse alors le budget d'au plus elle).
    #[must_use]
    pub const fn new(budget: usize) -> Self {
        Self {
            budget,
            used: 0,
            tick: 0,
            entries: BTreeMap::new(),
        }
    }

    /// Octets des images gardées.
    #[must_use]
    pub const fn used_bytes(&self) -> usize {
        self.used
    }

    /// Nombre d'images gardées.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Cache vide.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// L'image est gardée (sans la marquer servie).
    #[must_use]
    pub fn contains(&self, id: IconId, size: IconSize, scale: u32, paint: &Paint) -> bool {
        self.entries.contains_key(&Key::new(id, size, scale, paint))
    }

    /// Image de l'icône `id` de `atlas`, rendue au premier appel puis
    /// servie depuis le cache.
    ///
    /// # Errors
    /// Celles de [`Atlas::icon`] et de [`render`].
    pub fn image(
        &mut self,
        atlas: &Atlas<'_>,
        id: IconId,
        size: IconSize,
        scale: u32,
        paint: &Paint,
    ) -> Result<&IconImage, IconError> {
        self.image_with(id, size, scale, paint, || atlas.icon(id))
    }

    fn image_with(
        &mut self,
        id: IconId,
        size: IconSize,
        scale: u32,
        paint: &Paint,
        load: impl FnOnce() -> Result<Icon, IconError>,
    ) -> Result<&IconImage, IconError> {
        let key = Key::new(id, size, scale, paint);
        self.tick += 1;
        let tick = self.tick;
        if !self.entries.contains_key(&key) {
            let img = render(&load()?, size, scale, paint)?;
            let need = img.bytes();
            while self.used + need > self.budget {
                let Some(oldest) = self
                    .entries
                    .iter()
                    .min_by_key(|(_, (t, _))| *t)
                    .map(|(k, _)| *k)
                else {
                    break;
                };
                if let Some((_, old)) = self.entries.remove(&oldest) {
                    self.used -= old.bytes();
                }
            }
            self.used += need;
            self.entries.insert(key, (tick, img));
        }
        let entry = self.entries.get_mut(&key).ok_or(IconError::Unknown)?;
        entry.0 = tick;
        Ok(&entry.1)
    }
}
