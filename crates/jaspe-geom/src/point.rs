//! Points et tailles entiers.

/// Point (ou décalage) entier, en pixels physiques.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Point {
    /// Abscisse, croissante vers la droite.
    pub x: i32,
    /// Ordonnée, croissante vers le bas.
    pub y: i32,
}

impl Point {
    /// L'origine.
    pub const ORIGIN: Self = Self::new(0, 0);

    /// Point `(x, y)`.
    #[must_use]
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// Point décalé de `(dx, dy)`, saturé aux bornes de `i32`.
    #[must_use]
    pub const fn offset(self, dx: i32, dy: i32) -> Self {
        Self::new(self.x.saturating_add(dx), self.y.saturating_add(dy))
    }
}

/// Taille entière, en pixels physiques.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Size {
    /// Largeur.
    pub width: u32,
    /// Hauteur.
    pub height: u32,
}

impl Size {
    /// Taille `width × height`.
    #[must_use]
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    /// Aire (ne déborde pas : `(2³² − 1)² < 2⁶⁴`).
    #[must_use]
    pub const fn area(self) -> u64 {
        // Produit de deux u32 dans un u64 : borné par (2³² − 1)², ne
        // sature jamais.
        (self.width as u64).saturating_mul(self.height as u64)
    }

    /// Vrai si une des dimensions est nulle.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }
}
