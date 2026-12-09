//! Région de dégâts : au plus 16 rectangles, fusionnés au-delà.

use crate::{Point, Rect};

/// Ensemble de rectangles à redessiner, borné à [`Region::MAX_RECTS`].
///
/// Garanties : tout pixel d'un rectangle ajouté reste couvert ; aucun
/// rectangle stocké n'est vide ; l'englobant de la région est exactement
/// celui des rectangles ajoutés (la fusion ne déborde jamais de leur
/// enveloppe). La couverture peut être plus large que l'union exacte : on
/// redessine alors un peu trop, jamais trop peu.
///
/// Règles d'ajout : un rectangle déjà couvert par un autre est ignoré ; les
/// rectangles qu'il couvre sont retirés ; deux rectangles dont l'englobant
/// n'a pas plus de pixels que leurs deux aires additionnées sont fusionnés
/// (côte à côte, ou recouvrement important : la fusion ne coûte aucun
/// pixel peint) ; quand la région est pleine, le nouveau rectangle est
/// fusionné avec celui qui gaspille le moins de pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    rects: [Rect; Self::MAX_RECTS],
    len: usize,
}

impl Default for Region {
    fn default() -> Self {
        Self::new()
    }
}

/// Pixels ajoutés par la fusion de `a` et `b` au-delà de leurs deux aires
/// (négatif si elles se recouvrent assez).
fn merge_waste(a: &Rect, b: &Rect) -> i128 {
    let u = i128::from(a.union(b).area());
    u.saturating_sub(i128::from(a.area()))
        .saturating_sub(i128::from(b.area()))
}

impl Region {
    /// Nombre maximal de rectangles.
    pub const MAX_RECTS: usize = 16;

    /// Région vide.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            rects: [Rect::EMPTY; Self::MAX_RECTS],
            len: 0,
        }
    }

    /// Rectangles stockés.
    #[must_use]
    pub fn rects(&self) -> &[Rect] {
        self.rects.get(..self.len).unwrap_or(&[])
    }

    /// Nombre de rectangles.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Vrai si rien n'est à redessiner.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Vide la région.
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Vrai si le pixel `p` est couvert.
    #[must_use]
    pub fn contains(&self, p: Point) -> bool {
        self.rects().iter().any(|r| r.contains(p))
    }

    /// Englobant de la région.
    #[must_use]
    pub fn bounds(&self) -> Rect {
        self.rects().iter().fold(Rect::EMPTY, |acc, r| acc.union(r))
    }

    fn remove(&mut self, i: usize) {
        if i < self.len {
            self.rects.copy_within(i.saturating_add(1)..self.len, i);
            self.len = self.len.saturating_sub(1);
        }
    }

    /// Ajoute `rect` (voir les règles du type).
    pub fn add(&mut self, rect: Rect) {
        let mut r = rect;
        if r.is_empty() || self.rects().iter().any(|q| q.contains_rect(&r)) {
            return;
        }
        loop {
            // Retire ce que `r` couvre, puis cherche une fusion gratuite.
            let mut i = 0;
            let mut merged = false;
            while i < self.len {
                let q = self.rects[i];
                if r.contains_rect(&q) {
                    self.remove(i);
                } else if merge_waste(&q, &r) <= 0 {
                    r = r.union(&q);
                    self.remove(i);
                    merged = true;
                } else {
                    i = i.saturating_add(1);
                }
            }
            if merged {
                // L'englobant a grandi : il peut couvrir ou toucher d'autres
                // rectangles ; on recommence (le nombre baisse à chaque tour).
                continue;
            }
            if self.len < Self::MAX_RECTS {
                self.rects[self.len] = r;
                self.len = self.len.saturating_add(1);
                return;
            }
            // Pleine : fusion la moins coûteuse.
            let best = (0..self.len)
                .min_by_key(|&j| merge_waste(&self.rects[j], &r))
                .unwrap_or(0);
            r = r.union(&self.rects[best]);
            self.remove(best);
        }
    }

    /// Restreint la région à `clip` (les rectangles vides disparaissent).
    pub fn clip(&mut self, clip: &Rect) {
        let mut kept = 0;
        for i in 0..self.len {
            let r = self.rects[i].intersect(clip);
            if !r.is_empty() {
                self.rects[kept] = r;
                kept = kept.saturating_add(1);
            }
        }
        self.len = kept;
    }

    /// Décale la région (les rectangles poussés hors des bornes de `i32`
    /// disparaissent).
    pub fn translate(&mut self, dx: i32, dy: i32) {
        let mut kept = 0;
        for i in 0..self.len {
            let r = self.rects[i].translate(dx, dy);
            if !r.is_empty() {
                self.rects[kept] = r;
                kept = kept.saturating_add(1);
            }
        }
        self.len = kept;
    }
}
