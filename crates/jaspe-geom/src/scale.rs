//! Facteur d'échelle entier de l'écran.
//!
//! La charte (principe 2, 4.1, 13.2) n'admet que l'échelle entière :
//! « à l'échelle 2×, tout est multiplié par 2, y compris les traits ; il n'y
//! a pas d'autre échelle ». Une échelle fractionnaire rendrait flous les
//! pans et les traits de 1 px ; elle n'existe donc pas ici.

use crate::{PanRect, Point, Rect, Size, clamp_i32};

/// Facteur d'échelle entier, de 1 à [`Scale::MAX`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Scale(u8);

impl Scale {
    /// Échelle 1×.
    pub const ONE: Self = Self(1);
    /// Plus grand facteur accepté.
    pub const MAX: u8 = 8;

    /// Facteur `factor`, ou `None` hors de `1..=MAX`.
    #[must_use]
    pub const fn new(factor: u8) -> Option<Self> {
        if factor >= 1 && factor <= Self::MAX {
            Some(Self(factor))
        } else {
            None
        }
    }

    /// Le facteur.
    #[must_use]
    pub const fn factor(self) -> u8 {
        self.0
    }

    const fn coord(self, v: i32) -> i32 {
        clamp_i32((v as i64).saturating_mul(self.0 as i64))
    }

    /// Longueur mise à l'échelle, saturée.
    #[must_use]
    pub const fn length(self, v: u32) -> u32 {
        v.saturating_mul(self.0 as u32)
    }

    /// Point mis à l'échelle, saturé.
    #[must_use]
    pub const fn point(self, p: Point) -> Point {
        Point::new(self.coord(p.x), self.coord(p.y))
    }

    /// Taille mise à l'échelle, saturée.
    #[must_use]
    pub const fn size(self, s: Size) -> Size {
        Size::new(self.length(s.width), self.length(s.height))
    }

    /// Unités entières qui tiennent dans `s` pixels : chaque côté divisé
    /// par le facteur, arrondi vers le bas.
    #[must_use]
    pub const fn units(self, s: Size) -> Size {
        Size::new(self.unit(s.width), self.unit(s.height))
    }

    /// `v` pixels en unités entières, arrondi vers le bas.
    const fn unit(self, v: u32) -> u32 {
        // Le facteur vaut au moins 1 : la division ne peut pas échouer.
        match v.checked_div(self.0 as u32) {
            Some(q) => q,
            None => v,
        }
    }

    /// Rectangle mis à l'échelle (chaque bord), saturé.
    #[must_use]
    pub const fn rect(self, r: &Rect) -> Rect {
        Rect::from_ltrb(
            self.coord(r.x0()),
            self.coord(r.y0()),
            self.coord(r.x1()),
            self.coord(r.y1()),
        )
    }

    /// Le plus petit rectangle en unités dont l'image couvre `r`, en pixels.
    #[must_use]
    pub const fn cover(self, r: &Rect) -> Rect {
        let k = self.0 as i32;
        let up = k.saturating_sub(1);
        Rect::from_ltrb(
            r.x0().div_euclid(k),
            r.y0().div_euclid(k),
            r.x1().saturating_add(up).div_euclid(k),
            r.y1().saturating_add(up).div_euclid(k),
        )
    }

    /// Rectangle à pans mis à l'échelle (le pan aussi).
    #[must_use]
    pub const fn pan_rect(self, r: &PanRect) -> PanRect {
        PanRect::new(self.rect(&r.rect), self.length(r.pan))
    }
}
