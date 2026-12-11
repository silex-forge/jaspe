//! Lecteur du sous-ensemble SVG des icônes de Jaspe.
//!
//! Conçu pour tourner **à la construction** (sur l'hôte) : il lit les SVG
//! des icônes et rend un modèle vectoriel aplati ([`Icon`]), que la
//! préparation des icônes encode ensuite dans un format binaire compact.
//! Aucun SVG n'est lu à l'exécution.
//!
//! **Sous-ensemble accepté.** Racine `svg` (`viewBox` obligatoire), `g`,
//! `path` (commandes `M L H V C S Q T A Z`, absolues et relatives), `rect`
//! (sans arrondi), `circle`, `ellipse`, `line`, `polyline`, `polygon` ;
//! attributs de présentation `fill`, `fill-rule`, `fill-opacity` (seulement
//! le cadre invisible d'IconPark, ≤ 0,01), `stroke`, `stroke-width`,
//! `stroke-linejoin`, `stroke-linecap`, `stroke-miterlimit`, `transform`
//! (`matrix`, `translate`, `scale`, `rotate`), hérités par les groupes.
//! Les couleurs sont les quatre couleurs gabarits d'IconPark, chacune
//! désignant un emplacement ([`Slot`], charte 5.1) ; [`parse_literal`] lit
//! à la place des couleurs littérales (`#rgb`, `#rrggbb`, `black`,
//! `white`), au plus [`MAX_COLORS`], pour un dessin dont les couleurs sont
//! les siennes (les logos, `design/logo/`). Tout le reste (élément,
//! attribut, couleur, entité, texte, `DOCTYPE`, CSS) est **refusé** avec
//! une erreur et son décalage dans l'entrée.
//!
//! **Entrée hostile.** Lecture itérative (aucune récursion), taille de
//! l'entrée, profondeur, nombre d'éléments, de couches et de points bornés
//! ([`MAX_INPUT`], [`MAX_DEPTH`], [`MAX_ELEMENTS`], [`MAX_LAYERS`],
//! [`MAX_POINTS`]) ; nombres bornés, coordonnées bornées à
//! ±[`OUT_OF_RANGE_UNITS`] unités ; jamais de panique, mémoire bornée par
//! ces limites.
//!
//! **Sortie.** Coordonnées en unités du `viewBox` en virgule fixe 24.8,
//! origine ramenée à zéro, courbes et arcs aplatis à 1/64 d'unité près ;
//! chaque sommet d'un segment droit horizontal ou vertical est marqué pour
//! l'alignement sur la grille de pixels au rendu.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod build;
mod math;
mod number;
mod path;
mod transform;
mod xml;

use alloc::vec::Vec;

use jaspe_geom::{Fixed, PointF};
use jaspe_raster::{FillRule, StrokeStyle};

/// Taille maximale de l'entrée, en octets.
pub const MAX_INPUT: usize = 65_536;
/// Profondeur maximale des éléments, racine comprise.
pub const MAX_DEPTH: usize = 16;
/// Nombre maximal d'éléments, racine comprise.
pub const MAX_ELEMENTS: usize = 512;
/// Nombre maximal de couches (un remplissage ou un trait chacune).
pub const MAX_LAYERS: usize = 256;
/// Nombre maximal de sommets, toutes couches confondues.
pub const MAX_POINTS: usize = 16_384;
/// Couleurs littérales distinctes au plus ([`parse_literal`]).
pub const MAX_COLORS: usize = 16;
/// Coordonnée maximale (en valeur absolue), en unités, après transformation.
pub const OUT_OF_RANGE_UNITS: i32 = 4_096;

/// Emplacement de couleur d'une icône (charte 5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Slot {
    /// Contour extérieur (`black` dans IconPark) : `icone_encre`.
    A,
    /// Corps (`#2F88FF`) : `icone_1`.
    B,
    /// Traits intérieurs (`white`) : `icone_2`.
    C,
    /// Cœur (`#43CCF8`) : `icone_3`.
    D,
}

impl Slot {
    /// Les quatre emplacements, dans l'ordre.
    pub const ALL: [Self; 4] = [Self::A, Self::B, Self::C, Self::D];

    /// Rang de l'emplacement (0 à 3).
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// Nature d'une couche.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayerKind {
    /// Remplissage des contours (fermés implicitement).
    Fill(FillRule),
    /// Trait des contours ; épaisseur en unités (24.8), déjà multipliée
    /// par l'échelle des transformations.
    Stroke(StrokeStyle),
}

/// Sommet d'un contour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Vertex {
    /// Position en unités du `viewBox` (24.8).
    pub point: PointF,
    /// Bout d'un segment droit vertical : `x` à aligner sur la grille.
    pub snap_x: bool,
    /// Bout d'un segment droit horizontal : `y` à aligner sur la grille.
    pub snap_y: bool,
}

/// Contour aplati.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Contour {
    /// Fermé par `Z` ou par la forme (`rect`, `circle`, `polygon`…).
    pub closed: bool,
    /// Sommets, au moins un.
    pub vertices: Vec<Vertex>,
}

/// Couche : une peinture d'un élément, dans l'ordre du document.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Layer {
    /// Emplacement de couleur (sans objet si [`Layer::color`] est posé).
    pub slot: Slot,
    /// Couleur littérale : rang dans [`Icon::colors`] ([`parse_literal`]
    /// seulement ; `None` pour une icône à gabarits).
    pub color: Option<u8>,
    /// Remplissage ou trait.
    pub kind: LayerKind,
    /// Contours.
    pub contours: Vec<Contour>,
}

/// Icône lue.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Icon {
    /// Largeur du `viewBox`, en unités.
    pub width: Fixed,
    /// Hauteur du `viewBox`, en unités.
    pub height: Fixed,
    /// Couches, dans l'ordre de peinture.
    pub layers: Vec<Layer>,
    /// Couleurs littérales `0xRRGGBB`, dans l'ordre de première peinture
    /// (vide pour une icône à gabarits).
    pub colors: Vec<u32>,
}

/// Nature d'une erreur.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// Entrée plus grande que [`MAX_INPUT`].
    TooLarge,
    /// Profondeur au-delà de [`MAX_DEPTH`].
    TooDeep,
    /// Plus de [`MAX_ELEMENTS`] éléments.
    TooManyElements,
    /// Plus de [`MAX_LAYERS`] couches.
    TooManyLayers,
    /// Plus de [`MAX_POINTS`] sommets.
    TooManyPoints,
    /// XML mal formé ou hors du sous-ensemble (texte, entité, `DOCTYPE`,
    /// balises mal fermées, attribut répété, entrée vide).
    Syntax,
    /// Élément inconnu ou mal placé.
    UnknownElement,
    /// Attribut inconnu pour cet élément.
    UnknownAttribute,
    /// Nombre mal formé ou hors bornes.
    BadNumber,
    /// Couleur hors des quatre gabarits (ou, pour [`parse_literal`],
    /// couleur littérale mal formée).
    BadPaint,
    /// Plus de [`MAX_COLORS`] couleurs littérales distinctes.
    TooManyColors,
    /// Valeur d'attribut refusée.
    BadValue,
    /// Données de chemin mal formées.
    BadPathData,
    /// Transformation mal formée ou non prise en charge.
    BadTransform,
    /// `viewBox` absent ou invalide.
    BadViewBox,
    /// Coordonnée au-delà de ±[`OUT_OF_RANGE_UNITS`] unités.
    OutOfRange,
}

/// Erreur de lecture, avec le décalage (en octets) de l'élément ou de la
/// construction en cause.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SvgError {
    /// Nature.
    pub kind: ErrorKind,
    /// Décalage dans l'entrée.
    pub offset: usize,
}

impl SvgError {
    pub(crate) const fn new(kind: ErrorKind, offset: usize) -> Self {
        Self { kind, offset }
    }
}

/// Lit une icône SVG du sous-ensemble.
///
/// # Errors
/// [`SvgError`] dès la première construction refusée ou limite dépassée.
pub fn parse(svg: &[u8]) -> Result<Icon, SvgError> {
    if svg.len() > MAX_INPUT {
        return Err(SvgError::new(ErrorKind::TooLarge, 0));
    }
    build::Builder::run(svg, false)
}

/// Lit un dessin SVG du sous-ensemble dont les couleurs sont littérales
/// (`#rgb`, `#rrggbb`, `black`, `white` ; au plus [`MAX_COLORS`]
/// distinctes) : chaque couche porte sa couleur ([`Layer::color`]), aucune
/// ne suit la palette. Mêmes éléments, attributs et bornes que [`parse`].
///
/// # Errors
/// [`SvgError`] dès la première construction refusée ou limite dépassée.
pub fn parse_literal(svg: &[u8]) -> Result<Icon, SvgError> {
    if svg.len() > MAX_INPUT {
        return Err(SvgError::new(ErrorKind::TooLarge, 0));
    }
    build::Builder::run(svg, true)
}
