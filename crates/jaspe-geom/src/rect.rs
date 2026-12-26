//! Rectangles entiers demi-ouverts.

use crate::{Point, Size, clamp_i32};

/// Rectangle `[x0, x1) × [y0, y1)` en pixels physiques.
///
/// Invariant : soit `x0 < x1` et `y0 < y1`, soit le rectangle est
/// [`Rect::EMPTY`]. Toute opération dont le résultat est vide rend
/// `Rect::EMPTY`, si bien que l'égalité a un sens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

impl Rect {
    /// Le rectangle vide canonique.
    pub const EMPTY: Self = Self {
        x0: 0,
        y0: 0,
        x1: 0,
        y1: 0,
    };

    /// Rectangle de bords gauche, haut, droit, bas ; vide si `x1 <= x0` ou
    /// `y1 <= y0`.
    #[must_use]
    pub const fn from_ltrb(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        if x0 < x1 && y0 < y1 {
            Self { x0, y0, x1, y1 }
        } else {
            Self::EMPTY
        }
    }

    /// Rectangle d'origine `origin` et de taille `size`, saturé aux bornes
    /// de `i32` (il peut donc être plus petit que `size`).
    #[must_use]
    pub const fn from_origin_size(origin: Point, size: Size) -> Self {
        let x1 = clamp_i32((origin.x as i64).saturating_add(size.width as i64));
        let y1 = clamp_i32((origin.y as i64).saturating_add(size.height as i64));
        Self::from_ltrb(origin.x, origin.y, x1, y1)
    }

    /// Bord gauche (inclus).
    #[must_use]
    pub const fn x0(&self) -> i32 {
        self.x0
    }

    /// Bord haut (inclus).
    #[must_use]
    pub const fn y0(&self) -> i32 {
        self.y0
    }

    /// Bord droit (exclu).
    #[must_use]
    pub const fn x1(&self) -> i32 {
        self.x1
    }

    /// Bord bas (exclu).
    #[must_use]
    pub const fn y1(&self) -> i32 {
        self.y1
    }

    /// Coin haut gauche.
    #[must_use]
    pub const fn origin(&self) -> Point {
        Point::new(self.x0, self.y0)
    }

    /// Largeur.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.x1.abs_diff(self.x0)
    }

    /// Hauteur.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.y1.abs_diff(self.y0)
    }

    /// Taille.
    #[must_use]
    pub const fn size(&self) -> Size {
        Size::new(self.width(), self.height())
    }

    /// Aire.
    #[must_use]
    pub const fn area(&self) -> u64 {
        self.size().area()
    }

    /// Vrai pour le rectangle vide.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    /// Vrai si `p` est dans le rectangle.
    #[must_use]
    pub const fn contains(&self, p: Point) -> bool {
        self.x0 <= p.x && p.x < self.x1 && self.y0 <= p.y && p.y < self.y1
    }

    /// Vrai si `other` est entièrement dans `self` (le vide l'est toujours).
    #[must_use]
    pub const fn contains_rect(&self, other: &Self) -> bool {
        other.is_empty()
            || (self.x0 <= other.x0
                && other.x1 <= self.x1
                && self.y0 <= other.y0
                && other.y1 <= self.y1)
    }

    /// Intersection.
    #[must_use]
    pub fn intersect(&self, other: &Self) -> Self {
        Self::from_ltrb(
            self.x0.max(other.x0),
            self.y0.max(other.y0),
            self.x1.min(other.x1),
            self.y1.min(other.y1),
        )
    }

    /// Vrai si l'intersection n'est pas vide.
    #[must_use]
    pub fn intersects(&self, other: &Self) -> bool {
        !self.intersect(other).is_empty()
    }

    /// Ce qui reste de `self` sans `hole` : quatre morceaux disjoints au plus,
    /// dessus, gauche, droite, dessous, les absents vides. Leur réunion est
    /// exactement `self` privé de `hole`.
    #[must_use]
    pub fn without(&self, hole: &Self) -> [Self; 4] {
        let h = self.intersect(hole);
        if h.is_empty() {
            return [*self, Self::EMPTY, Self::EMPTY, Self::EMPTY];
        }
        [
            Self::from_ltrb(self.x0, self.y0, self.x1, h.y0),
            Self::from_ltrb(self.x0, h.y0, h.x0, h.y1),
            Self::from_ltrb(h.x1, h.y0, self.x1, h.y1),
            Self::from_ltrb(self.x0, h.y1, self.x1, self.y1),
        ]
    }

    /// Plus petit rectangle contenant les deux (le vide est neutre).
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        Self::from_ltrb(
            self.x0.min(other.x0),
            self.y0.min(other.y0),
            self.x1.max(other.x1),
            self.y1.max(other.y1),
        )
    }

    /// Rectangle décalé de `(dx, dy)`, chaque bord saturé aux bornes de
    /// `i32` (un rectangle poussé hors des bornes devient vide).
    #[must_use]
    pub const fn translate(&self, dx: i32, dy: i32) -> Self {
        if self.is_empty() {
            return Self::EMPTY;
        }
        Self::from_ltrb(
            self.x0.saturating_add(dx),
            self.y0.saturating_add(dy),
            self.x1.saturating_add(dx),
            self.y1.saturating_add(dy),
        )
    }

    /// Rectangle rentré de `d` de chaque côté (`d < 0` l'agrandit), saturé.
    #[must_use]
    pub const fn inset(&self, d: i32) -> Self {
        if self.is_empty() {
            return Self::EMPTY;
        }
        let x0 = (self.x0 as i64).saturating_add(d as i64);
        let y0 = (self.y0 as i64).saturating_add(d as i64);
        let x1 = (self.x1 as i64).saturating_sub(d as i64);
        let y1 = (self.y1 as i64).saturating_sub(d as i64);
        Self::from_ltrb(clamp_i32(x0), clamp_i32(y0), clamp_i32(x1), clamp_i32(y1))
    }

    /// Miroir horizontal dans `container` (disposition de droite à gauche) :
    /// la distance au bord gauche devient la distance au bord droit.
    /// Involutif pour un rectangle inclus dans `container`.
    #[must_use]
    pub const fn mirror_x(&self, container: &Self) -> Self {
        if self.is_empty() {
            return Self::EMPTY;
        }
        let sum = (container.x0 as i64).saturating_add(container.x1 as i64);
        Self::from_ltrb(
            clamp_i32(sum.saturating_sub(self.x1 as i64)),
            self.y0,
            clamp_i32(sum.saturating_sub(self.x0 as i64)),
            self.y1,
        )
    }
}
