//! Rastériseur processeur de Jaspe.
//!
//! - [`Canvas`] : surface de pixels empruntée (tampon de trame BGRA/BGRX ou
//!   tampon de fenêtre), pas et hauteur vérifiés, rognage rectangle ou à
//!   pans ; aplats, formes de la charte (pans à 45°, contours, strate),
//!   mélange par couverture, masques teintés, copie de bloc.
//! - [`Rasterizer`] : polygones quelconques anticrénelés par couverture
//!   exacte (accumulation par rangée, règles non nulle et pair-impair),
//!   rendu identique par tuiles ; courbes de Bézier quadratiques et
//!   cubiques aplaties à une tolérance donnée en 1/256 px, nombre de
//!   segments borné ([`flatten_quad`], [`flatten_cubic`]) ; traits
//!   convertis en polygones ([`Rasterizer::stroke_polyline`]).
//! - [`Surface`], [`Mask`] : tampons possédés.
//! - [`blend`] : mélange exact dans l'espace sRGB encodé (voir le module
//!   `color` pour le choix).
//!
//! Chemins chauds sans allocation ; aucun `unsafe` ; toute entrée donne un
//! résultat défini et n'écrit jamais hors du rognage.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

extern crate alloc;

mod canvas;
mod color;
mod curve;
mod path;
mod stroke;
mod surface;

pub use canvas::{Canvas, CanvasError, Pixels};
pub use color::{Color, blend, blend_premultiplied};
pub use curve::{DEFAULT_TOLERANCE, MAX_CURVE_SEGMENTS, flatten_cubic, flatten_quad};
pub use path::{FillRule, Rasterizer};
pub use stroke::{LineCap, LineJoin, StrokeStyle};
pub use surface::{Mask, MaskView, Surface};
