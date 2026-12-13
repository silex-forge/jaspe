//! Icônes de Jaspe.
//!
//! - [`encode`] (à la construction) écrit un atlas binaire compact des
//!   icônes lues par `jaspe-svg-subset` ; [`Atlas::parse`] le vérifie en
//!   entier au chargement (aucun SVG n'est lu à l'exécution).
//! - [`render`] rastérise une icône aux tailles de la charte
//!   ([`IconSize`] : 16, 24, 32, 48, 64, × 1 ou × 2), épaisseurs ramenées
//!   à des pixels entiers et segments droits alignés sur la grille, en
//!   quatre emplacements de couleur recolorables (forme multicolore) ou en
//!   forme « trait » d'une seule couleur ([`Paint`]).
//! - [`IconCache`] garde les images teintées, borné en octets.
//!
//! Les icônes de test dessinées à la main sont dans `icons/` ; les icônes
//! IconPark sont dans `assets/icons/iconpark/` (atlas : `jaspe-iconpark`).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod cache;
mod format;
mod render;

pub use cache::{DEFAULT_CACHE_BYTES, IconCache};
pub use format::{Atlas, IconId, MAX_ICONS, encode, name_hash};
pub use render::{
    IconImage, IconSize, MAX_ICON_SCALE, MAX_LOGO_SIDE, MAX_RENDER_WORK, Paint, Planes,
    draw_planes, logo_planes, logo_planes_within, planes, render, render_logo,
};

/// Erreur des icônes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconError {
    /// Atlas tronqué.
    Truncated,
    /// En-tête invalide (signature, version, nombre).
    BadHeader,
    /// Index invalide (ordre, recouvrement, débordement).
    BadIndex,
    /// Icône invalide (valeur hors bornes, longueur inexacte).
    BadIcon,
    /// Identifiant absent de l'atlas.
    Unknown,
    /// Atlas trop grand pour le format.
    TooLarge,
    /// Deux noms de même empreinte.
    Duplicate,
    /// Échelle autre que 1 ou 2.
    BadScale,
    /// Forme multicolore demandée sous 24 px (charte 5.2).
    ColorTooSmall,
    /// Dessin trop coûteux à rendre (budget de travail dépassé).
    TooComplex,
}
