//! Rastériseur processeur de la boîte à outils de Silex.
//!
//! - [`Canvas`] : surface de pixels empruntée (tampon de trame BGRA/BGRX ou
//!   tampon de fenêtre), pas et hauteur vérifiés, rognage rectangle ou à
//!   pans ; aplats, formes de la charte (pans à 45°, contours, strate),
//!   mélange par couverture, masques teintés, copie de bloc.
//! - [`Rasterizer`] : polygones quelconques anticrénelés par couverture
//!   exacte (accumulation par rangée, règles non nulle et pair-impair),
//!   rendu identique par tuiles.
//! - [`Surface`], [`Mask`] : tampons possédés.
//! - [`blend`] : mélange exact dans l'espace sRGB encodé (voir le module
//!   `color` pour le choix).
//!
//! Chemins chauds sans allocation ; aucun `unsafe` ; toute entrée donne un
//! résultat défini et n'écrit jamais hors du rognage.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod canvas;
mod color;
mod path;
mod surface;

pub use canvas::{Canvas, CanvasError, Pixels};
pub use color::{Color, blend};
pub use path::{FillRule, Rasterizer};
pub use surface::{Mask, MaskView, Surface};
