//! Virgule fixe 24.8 pour les coordonnées sous-pixel.
//!
//! **Pourquoi 24.8.** Le rastériseur produit une couverture sur 8 bits
//! (0..=255) : une précision de 1/256 px sur les sommets est celle de la
//! sortie, une précision plus fine ne changerait aucun pixel au-delà d'une
//! unité de couverture. Avec 8 bits de fraction, l'aire d'un pixel vaut
//! 256 × 256 = 65 536 unités : la couverture signée d'une cellule tient
//! largement dans un `i32`, et les produits intermédiaires (pente × écart)
//! dans un `i64`, sans flottant (déterministe, identique sous Miri, sans
//! `libm` en `no_std`). Les 24 bits entiers couvrent ±8 388 607 px, mille
//! fois la plus grande surface de Silex. Coût : 1/256 px de résolution
//! (contre 1/64 pour le 26.6 de FreeType, plus grossier) et des `i64` dans
//! les calculs d'intersection, que le rastériseur fait par ligne, pas par
//! pixel.

use crate::{Point, clamp_i32};

/// Nombre à virgule fixe signé, 24 bits entiers, 8 bits de fraction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fixed(i32);

impl Fixed {
    /// Bits de fraction.
    pub const FRAC_BITS: u32 = 8;
    /// Zéro.
    pub const ZERO: Self = Self(0);
    /// Un.
    pub const ONE: Self = Self(1 << Self::FRAC_BITS);
    /// Plus grande valeur.
    pub const MAX: Self = Self(i32::MAX);
    /// Plus petite valeur.
    pub const MIN: Self = Self(i32::MIN);

    /// Valeur brute (en 1/256 px).
    #[must_use]
    pub const fn from_raw(raw: i32) -> Self {
        Self(raw)
    }

    /// Entier, saturé aux bornes.
    #[must_use]
    pub const fn from_int(v: i32) -> Self {
        Self(clamp_i32((v as i64).saturating_mul(1 << Self::FRAC_BITS)))
    }

    /// `num / den`, arrondi vers −∞ ; `den = 0` sature selon le signe de
    /// `num` (et `0 / 0 = 0`).
    #[must_use]
    pub const fn from_ratio(num: i32, den: i32) -> Self {
        if den == 0 {
            return if num > 0 {
                Self::MAX
            } else if num < 0 {
                Self::MIN
            } else {
                Self::ZERO
            };
        }
        let scaled = (num as i64).saturating_mul(1 << Self::FRAC_BITS);
        // `den` non nul et `scaled` borné par 2³⁹ : ni division par zéro ni
        // débordement (i64::MIN / −1 est impossible).
        let den = den as i64;
        let (Some(q), Some(rem)) = (scaled.checked_div(den), scaled.checked_rem(den)) else {
            return Self::ZERO;
        };
        let floor = if rem != 0 && ((scaled < 0) != (den < 0)) {
            q.saturating_sub(1)
        } else {
            q
        };
        Self(clamp_i32(floor))
    }

    /// Valeur brute.
    #[must_use]
    pub const fn raw(self) -> i32 {
        self.0
    }

    /// Partie entière par défaut (vers −∞).
    #[must_use]
    pub const fn floor(self) -> i32 {
        self.0 >> Self::FRAC_BITS
    }

    /// Entier le plus proche (moitié vers +∞), sans débordement.
    #[must_use]
    pub const fn round(self) -> i32 {
        clamp_i32(((self.0 as i64).saturating_add(0x80)) >> Self::FRAC_BITS)
    }

    /// Partie entière par excès (vers +∞).
    #[must_use]
    pub const fn ceil(self) -> i32 {
        clamp_i32(((self.0 as i64).saturating_add(0xff)) >> Self::FRAC_BITS)
    }

    /// Partie fractionnaire, dans `0..256` (toujours positive).
    #[must_use]
    pub const fn frac(self) -> i32 {
        self.0 & 0xff
    }

    /// Somme saturée.
    #[must_use]
    pub const fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }

    /// Différence saturée.
    #[must_use]
    pub const fn saturating_sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }

    /// Produit, arrondi vers −∞ et saturé.
    #[must_use]
    pub const fn mul(self, other: Self) -> Self {
        let p = (self.0 as i64).saturating_mul(other.0 as i64);
        Self(clamp_i32(p >> Self::FRAC_BITS))
    }
}

/// Point à virgule fixe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PointF {
    /// Abscisse.
    pub x: Fixed,
    /// Ordonnée.
    pub y: Fixed,
}

impl PointF {
    /// Point `(x, y)`.
    #[must_use]
    pub const fn new(x: Fixed, y: Fixed) -> Self {
        Self { x, y }
    }

    /// Point entier converti (saturé).
    #[must_use]
    pub const fn from_point(p: Point) -> Self {
        Self::new(Fixed::from_int(p.x), Fixed::from_int(p.y))
    }

    /// Point décalé, saturé.
    #[must_use]
    pub const fn offset(self, dx: Fixed, dy: Fixed) -> Self {
        Self::new(self.x.saturating_add(dx), self.y.saturating_add(dy))
    }
}
