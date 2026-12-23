//! Tampon circulaire borné : les mesures récentes, les plus vieilles
//! oubliées au fur et à mesure.

use alloc::vec::Vec;

/// Tampon circulaire de capacité fixe : [`Ring::push`] écrase la plus
/// vieille valeur quand il est plein.
#[derive(Clone, Debug)]
pub struct Ring<T> {
    items: Vec<T>,
    /// Rang de la plus vieille valeur dans `items` quand il est plein.
    start: usize,
    capacity: usize,
}

impl<T> Ring<T> {
    /// Tampon vide de `capacity` valeurs au plus (au moins une).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            items: Vec::new(),
            start: 0,
            capacity: capacity.max(1),
        }
    }

    /// Valeurs gardées au plus.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// Valeurs gardées.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Aucune valeur ?
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Ajoute `value` ; si le tampon est plein, la plus vieille valeur est
    /// rendue.
    pub fn push(&mut self, value: T) -> Option<T> {
        if self.items.len() < self.capacity {
            self.items.push(value);
            return None;
        }
        let slot = self.items.get_mut(self.start)?;
        let old = core::mem::replace(slot, value);
        self.start = self.start.saturating_add(1) % self.capacity;
        Some(old)
    }

    /// Valeur de rang `i` en partant de la plus vieille.
    #[must_use]
    pub fn get(&self, i: usize) -> Option<&T> {
        if i >= self.items.len() {
            return None;
        }
        let at = self.start.saturating_add(i) % self.items.len();
        self.items.get(at)
    }

    /// La plus récente.
    #[must_use]
    pub fn last(&self) -> Option<&T> {
        self.get(self.items.len().checked_sub(1)?)
    }

    /// De la plus vieille à la plus récente.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> {
        let (head, tail) = self.items.split_at(self.start.min(self.items.len()));
        tail.iter().chain(head.iter())
    }

    /// Les `n` plus récentes (moins s'il y en a moins), de la plus vieille
    /// à la plus récente.
    pub fn recent(&self, n: usize) -> impl Iterator<Item = &T> {
        let skip = self.items.len().saturating_sub(n);
        self.iter().skip(skip)
    }

    /// Oublie tout.
    pub fn clear(&mut self) {
        self.items.clear();
        self.start = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_keeps_the_most_recent_values_in_order() {
        let mut r = Ring::new(3);
        assert!(r.is_empty());
        assert_eq!(r.last(), None);
        for v in 1..=2 {
            assert_eq!(r.push(v), None);
        }
        assert_eq!(r.iter().copied().collect::<Vec<_>>(), [1, 2]);
        assert_eq!(r.push(3), None);
        assert_eq!(r.push(4), Some(1));
        assert_eq!(r.push(5), Some(2));
        assert_eq!(r.iter().copied().collect::<Vec<_>>(), [3, 4, 5]);
        assert_eq!(r.last(), Some(&5));
        assert_eq!(r.len(), 3);
        assert_eq!(r.get(3), None);
        assert_eq!(r.recent(2).copied().collect::<Vec<_>>(), [4, 5]);
        assert_eq!(r.recent(9).count(), 3);
    }

    #[test]
    fn it_never_grows_past_its_capacity() {
        let mut r = Ring::new(60);
        for v in 0..100_000u32 {
            r.push(v);
        }
        assert_eq!(r.len(), 60);
        assert_eq!(r.get(0), Some(&99_940));
        assert_eq!(r.last(), Some(&99_999));
        let mut zero = Ring::new(0);
        zero.push(1);
        zero.push(2);
        assert_eq!(zero.iter().copied().collect::<Vec<_>>(), [2]);
        r.clear();
        assert!(r.is_empty());
    }
}
