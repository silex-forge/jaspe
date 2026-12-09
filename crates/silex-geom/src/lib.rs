//! Géométrie de la boîte à outils de Silex.
//!
//! - [`Point`], [`Size`], [`Rect`] : entiers, en pixels physiques ;
//!   rectangles demi-ouverts `[x0, x1) × [y0, y1)`, tout rectangle vide est
//!   [`Rect::EMPTY`].
//! - [`Fixed`], [`PointF`] : virgule fixe 24.8 pour le rastériseur
//!   anticrénelé (voir [`Fixed`] pour la justification du format).
//! - [`Span`], [`PanRect`] : plages d'une rangée et rectangles à pans
//!   coupés à 45° (charte 4.2), en escalier exact.
//! - [`Region`] : région de dégâts bornée à 16 rectangles, avec fusion.
//! - [`Scale`] : facteur d'échelle entier de l'écran (la charte interdit les
//!   échelles fractionnaires, principe 2).
//!
//! Entrées hostiles : toute valeur donne un résultat défini ; l'arithmétique
//! sature (ou passe par `i64`) et ne déborde jamais — le lint
//! `clippy::arithmetic_side_effects` le vérifie dans toute la crate.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

mod fixed;
mod pan;
mod point;
mod rect;
mod region;
mod scale;

pub use fixed::{Fixed, PointF};
pub use pan::{PanRect, Span};
pub use point::{Point, Size};
pub use rect::Rect;
pub use region::Region;
pub use scale::Scale;

/// Ramène un `i64` dans les bornes d'un `i32`.
#[allow(clippy::cast_possible_truncation)]
pub(crate) const fn clamp_i32(v: i64) -> i32 {
    if v > i32::MAX as i64 {
        i32::MAX
    } else if v < i32::MIN as i64 {
        i32::MIN
    } else {
        v as i32
    }
}
