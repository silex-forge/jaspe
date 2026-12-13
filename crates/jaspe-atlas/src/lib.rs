//! Atlas de glyphes pré-rendus de Jaspe : le texte **sans moteur de
//! polices**, pour le chargeur Galet (exigence J-G3,
//! `docs/design/galet.md`).
//!
//! Un lecteur de polices est la plus grosse surface d'attaque et le plus
//! gros poids d'une boîte à outils : un chargeur ne doit rien analyser
//! d'hostile. Ici, rien n'est lu à l'exécution : `jaspe-atlas-build`
//! interroge le moteur (`jaspe-text`) à la construction et écrit la source
//! Rust des tables, que le compilateur type et qu'[`Atlas::check`], évaluée
//! à la compilation, vérifie (l'atlas [`BOOT`] ne compile pas s'il est
//! incohérent). Les accès restent bornés même sur un atlas construit à la
//! main et incohérent : jamais de panique, au pire un glyphe non dessiné.
//!
//! # Format
//!
//! - [`Atlas::chars`] : points de code des glyphes, strictement croissants
//!   (recherche dichotomique) ; l'indice d'un caractère est celui de son
//!   glyphe dans chaque graisse et chaque face.
//! - [`Atlas::blank_chars`], [`Atlas::blank_units`] : caractères sans
//!   dessin (contrôles, format, espaces fines) et leur avance en unités.
//! - [`Weight`] : par graisse, avances en unités, classes de crénage de
//!   gauche et de droite par glyphe, paires de classes qui crènent
//!   (triées, recherche dichotomique) et leur crénage en unités, avance
//!   d'un glyphe manquant (celle du chiffre zéro, comme le moteur).
//! - [`Face`] : par (taille, graisse), un [`GlyphMask`] par glyphe
//!   (décalages, taille, plage dans [`Face::masks`]) et les masques A8
//!   rastérisés à la position 0 sous le pixel, compressés par plages
//!   (octet `n < 128` : `n + 1` octets littéraux ; `n ≥ 128` : `n − 126`
//!   fois l'octet suivant).
//!
//! # Fidélité au moteur
//!
//! [`Paragraph`] reprend la mise en page de `jaspe_text::Paragraph` pour
//! un seul niveau de sens : mêmes coupures (après une espace sécable, une
//! espace sans chasse U+200B, un trait d'union ou un tiret demi-cadratin
//! qui suit une lettre ou un chiffre ; sinon à une frontière de caractère),
//! mêmes paragraphes durs, même élision, mêmes lignes de base, mêmes
//! avances (mêmes unités, même mise à l'échelle). Seul le **placement sous
//! le pixel** diffère : le moteur pose chaque glyphe au quart de pixel près
//! avec un masque rastérisé à cette position, l'atlas pose le masque de la
//! position 0 au pixel le plus proche ; un glyphe que le moteur pose à la
//! position 0 (le premier de chaque ligne alignée au début, par exemple)
//! est donc identique au pixel près, les autres décalés de moins d'un
//! demi-pixel. Ni bidirectionnel (un texte droite-à-gauche reste dans
//! l'ordre logique ; seul l'alignement suit le sens), ni ligatures, ni
//! marques combinantes : hors du jeu de caractères, un caractère est
//! dessiné comme le glyphe manquant du moteur (un cadre).
//!
//! `no_std` + `alloc`, sans `unsafe`, arithmétique vérifiée, travail
//! compté ([`Work`]).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

extern crate alloc;

mod paragraph;

pub use jaspe_geom::{Exhausted, Work};
pub use paragraph::{Glyph, GlyphKind, Layout, Line, Paragraph};

use jaspe_geom::{Fixed, Point, Rect, Scale};
use jaspe_raster::{Canvas, Color};

/// Taille maximale d'une face (px par em), celle du moteur.
pub const MAX_PX_PER_EM: u16 = 512;

/// Masque d'un glyphe dans une face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlyphMask {
    /// Début des données compressées dans [`Face::masks`].
    pub offset: u32,
    /// Décalage du masque à droite de l'origine du glyphe (px).
    pub left: i16,
    /// Décalage du masque sous la ligne de base (px ; négatif : au-dessus).
    pub top: i16,
    /// Octets des données compressées.
    pub len: u16,
    /// Largeur (px ; 0 : rien à dessiner).
    pub width: u8,
    /// Hauteur (px).
    pub height: u8,
}

/// Une graisse : avances et crénage en unités de la police.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Weight<'a> {
    /// Graisse (400, 600).
    pub weight: u16,
    /// Avance de chaque glyphe (unités).
    pub advances: &'a [u16],
    /// Classe de crénage de chaque glyphe à gauche d'une paire.
    pub left: &'a [u8],
    /// Classe de crénage de chaque glyphe à droite d'une paire.
    pub right: &'a [u8],
    /// Paires de classes qui crènent, `gauche × 256 + droite`, strictement
    /// croissantes (les autres paires ne crènent pas).
    pub pairs: &'a [u16],
    /// Crénage (unités) de chaque paire.
    pub kerning: &'a [i16],
    /// Avance d'un glyphe manquant (unités).
    pub missing_advance: u16,
}

/// Une face : une taille d'une graisse, ses masques.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Face<'a> {
    /// Taille (px par em).
    pub size: u16,
    /// Indice de la graisse dans [`Atlas::weights`].
    pub weight: usize,
    /// Masque de chaque glyphe.
    pub glyphs: &'a [GlyphMask],
    /// Données compressées des masques.
    pub masks: &'a [u8],
}

/// Atlas de glyphes (voir le format en tête de la crate).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Atlas<'a> {
    /// Unités par em de la police.
    pub upem: u16,
    /// Hauteur au-dessus de la ligne de base (unités).
    pub ascender: i32,
    /// Profondeur sous la ligne de base (unités, négative).
    pub descender: i32,
    /// Points de code des glyphes, strictement croissants.
    pub chars: &'a [u32],
    /// Points de code des blancs, strictement croissants.
    pub blank_chars: &'a [u32],
    /// Avance de chaque blanc (unités).
    pub blank_units: &'a [u16],
    /// Graisses.
    pub weights: &'a [Weight<'a>],
    /// Faces.
    pub faces: &'a [Face<'a>],
}

/// Incohérence d'un atlas ([`Atlas::check`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtlasError {
    /// Points de code non strictement croissants (ou invalides).
    Unsorted,
    /// Table de mauvaise longueur.
    Length,
    /// Unités par em nulles, ou taille de face hors de 1 à
    /// [`MAX_PX_PER_EM`], ou graisse inconnue.
    Face,
    /// Plage de masque hors des données.
    MaskRange,
    /// Données de masque qui ne donnent pas exactement largeur × hauteur
    /// octets.
    MaskData,
}

impl core::fmt::Display for AtlasError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Unsorted => "points de code non croissants",
            Self::Length => "table de mauvaise longueur",
            Self::Face => "face, taille ou graisse invalide",
            Self::MaskRange => "plage de masque hors des données",
            Self::MaskData => "données de masque incohérentes",
        })
    }
}

const fn sorted(s: &[u32]) -> bool {
    let mut i = 1usize;
    while i < s.len() {
        if s[i.wrapping_sub(1)] >= s[i] {
            return false;
        }
        i = i.wrapping_add(1);
    }
    // Points de code valides (sinon `char::from_u32` les refuserait).
    let mut k = 0usize;
    while k < s.len() {
        if char::from_u32(s[k]).is_none() {
            return false;
        }
        k = k.wrapping_add(1);
    }
    true
}

/// Octets que donnent les données compressées `data`, ou `None` si une
/// plage déborde des données.
const fn decoded_len(data: &[u8]) -> Option<usize> {
    let mut i = 0usize;
    let mut n = 0usize;
    while i < data.len() {
        let k = data[i] as usize;
        let (take, out) = if k < 128 {
            (k.wrapping_add(2), k.wrapping_add(1))
        } else {
            (2, k.wrapping_sub(126))
        };
        match i.checked_add(take) {
            Some(end) if end <= data.len() => i = end,
            _ => return None,
        }
        n = match n.checked_add(out) {
            Some(v) => v,
            None => return None,
        };
    }
    Some(n)
}

impl<'a> Atlas<'a> {
    /// Vérifie la cohérence de toutes les tables (évaluée à la compilation
    /// pour [`BOOT`]) ; un atlas qui passe ne fait jamais échouer un accès.
    ///
    /// # Errors
    /// La première [`AtlasError`] trouvée.
    pub const fn check(&self) -> Result<(), AtlasError> {
        let n = self.chars.len();
        if self.upem == 0 {
            return Err(AtlasError::Face);
        }
        if !sorted(self.chars) || !sorted(self.blank_chars) {
            return Err(AtlasError::Unsorted);
        }
        if self.blank_chars.len() != self.blank_units.len() {
            return Err(AtlasError::Length);
        }
        let mut w = 0usize;
        while w < self.weights.len() {
            let wt = &self.weights[w];
            if wt.advances.len() != n || wt.left.len() != n || wt.right.len() != n {
                return Err(AtlasError::Length);
            }
            if wt.pairs.len() != wt.kerning.len() {
                return Err(AtlasError::Length);
            }
            let mut k = 1usize;
            while k < wt.pairs.len() {
                if wt.pairs[k.wrapping_sub(1)] >= wt.pairs[k] {
                    return Err(AtlasError::Unsorted);
                }
                k = k.wrapping_add(1);
            }
            w = w.wrapping_add(1);
        }
        let mut f = 0usize;
        while f < self.faces.len() {
            let face = &self.faces[f];
            if face.size == 0 || face.size > MAX_PX_PER_EM || face.weight >= self.weights.len() {
                return Err(AtlasError::Face);
            }
            if face.glyphs.len() != n {
                return Err(AtlasError::Length);
            }
            let mut g = 0usize;
            while g < n {
                let m = &face.glyphs[g];
                let from = m.offset as usize;
                let Some(to) = from.checked_add(m.len as usize) else {
                    return Err(AtlasError::MaskRange);
                };
                if to > face.masks.len() {
                    return Err(AtlasError::MaskRange);
                }
                let (_, tail) = face.masks.split_at(from);
                let (data, _) = tail.split_at(m.len as usize);
                match decoded_len(data) {
                    Some(len) if len == (m.width as usize).wrapping_mul(m.height as usize) => {}
                    _ => return Err(AtlasError::MaskData),
                }
                g = g.wrapping_add(1);
            }
            f = f.wrapping_add(1);
        }
        Ok(())
    }

    /// Indice du glyphe de `c`.
    #[must_use]
    pub fn glyph(&self, c: char) -> Option<usize> {
        self.chars.binary_search(&u32::from(c)).ok()
    }

    /// Avance (unités) du blanc `c`.
    #[must_use]
    pub fn blank(&self, c: char) -> Option<u16> {
        let i = self.blank_chars.binary_search(&u32::from(c)).ok()?;
        self.blank_units.get(i).copied()
    }

    /// Indice de la face de `size` px en graisse `weight`.
    #[must_use]
    pub fn face(&self, size: u16, weight: u16) -> Option<usize> {
        self.faces.iter().position(|f| {
            f.size == size
                && self
                    .weights
                    .get(f.weight)
                    .is_some_and(|w| w.weight == weight)
        })
    }

    /// Crénage (unités) entre les glyphes `a` et `b` de la graisse `w`.
    fn kerning(w: &Weight<'_>, a: usize, b: usize) -> i32 {
        let (Some(&l), Some(&r)) = (w.left.get(a), w.right.get(b)) else {
            return 0;
        };
        let key = u16::from_le_bytes([r, l]);
        w.pairs
            .binary_search(&key)
            .ok()
            .and_then(|k| w.kerning.get(k))
            .map_or(0, |&v| i32::from(v))
    }

    /// Unités → pixels 24.8 à la taille `size`, arrondi au plus proche
    /// (la formule du moteur).
    fn scale(&self, units: i64, size: Fixed) -> Fixed {
        let den = i64::from(self.upem.max(1));
        let v = units
            .saturating_mul(i64::from(size.raw()))
            .saturating_add(den / 2)
            .div_euclid(den);
        Fixed::from_raw(i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX }))
    }

    /// Pose le glyphe `g` de la face `face`, origine du masque en `at`
    /// (origine du glyphe sur la ligne de base), teinté de `color` :
    /// décompression rangée par rangée sur la pile, aucune allocation ;
    /// une donnée incohérente arrête le glyphe.
    fn draw_glyph(face: &Face<'_>, g: usize, at: Point, canvas: &mut Canvas<'_>, color: Color) {
        let Some(m) = face.glyphs.get(g) else { return };
        let w = usize::from(m.width);
        if w == 0 || m.height == 0 {
            return;
        }
        let from = usize::try_from(m.offset).unwrap_or(usize::MAX);
        let len = usize::from(m.len);
        let Some(data) = from
            .checked_add(len)
            .and_then(|to| face.masks.get(from..to))
        else {
            return;
        };
        // Échelle de l'interface (`Canvas::scale`) : le masque pré-rendu
        // est agrandi au plus proche voisin, chaque pixel devenant un carré.
        let scale = canvas.scale();
        let unit = usize::from(scale.factor());
        let corner = scale.point(Point::new(
            at.x.saturating_add(i32::from(m.left)),
            at.y.saturating_add(i32::from(m.top)),
        ));
        let (x, y0) = (corner.x, corner.y);
        let mut row = [0u8; 256];
        let mut filled = 0usize;
        let mut y = 0u8;
        let mut i = 0usize;
        let mut emit = |b: u8, filled: &mut usize, y: &mut u8, canvas: &mut Canvas<'_>| {
            if *y >= m.height {
                return;
            }
            if let Some(d) = row.get_mut(*filled) {
                *d = b;
            }
            *filled = filled.saturating_add(1);
            if *filled == w {
                let line = row.get(..w).unwrap_or_default();
                if unit == 1 {
                    canvas.blend_span(x, y0.saturating_add(i32::from(*y)), line, color);
                } else {
                    Self::blend_enlarged(canvas, scale, (x, y0), *y, line, color);
                }
                *filled = 0;
                *y = y.saturating_add(1);
            }
        };
        while let Some(&k) = data.get(i) {
            if y >= m.height {
                break;
            }
            if k < 128 {
                let lit = data
                    .get(i.saturating_add(1)..i.saturating_add(2).saturating_add(usize::from(k)))
                    .unwrap_or_default();
                for &b in lit {
                    emit(b, &mut filled, &mut y, canvas);
                }
                i = i.saturating_add(2).saturating_add(usize::from(k));
            } else {
                let b = data.get(i.saturating_add(1)).copied().unwrap_or(0);
                for _ in 0..k.saturating_sub(126) {
                    emit(b, &mut filled, &mut y, canvas);
                }
                i = i.saturating_add(2);
            }
        }
    }

    /// Pose la rangée `y` d'un masque agrandi `scale` fois, coin du masque
    /// en `corner` (pixels) : `scale` rangées de pixels répétés.
    fn blend_enlarged(
        canvas: &mut Canvas<'_>,
        scale: Scale,
        corner: (i32, i32),
        y: u8,
        line: &[u8],
        color: Color,
    ) {
        let unit = i32::from(scale.factor());
        let top = corner.1.saturating_add(i32::from(y).saturating_mul(unit));
        for dy in 0..unit {
            let mut x = corner.0;
            for &b in line {
                let cell = [b; Scale::MAX as usize];
                canvas.blend_span(
                    x,
                    top.saturating_add(dy),
                    cell.get(..usize::from(scale.factor())).unwrap_or_default(),
                    color,
                );
                x = x.saturating_add(unit);
            }
        }
    }

    /// Boîte du masque du glyphe `g` posé en `at` (vide sans masque).
    fn glyph_box(face: &Face<'_>, g: usize, at: Point) -> Rect {
        face.glyphs.get(g).map_or(Rect::EMPTY, |m| {
            let x = at.x.saturating_add(i32::from(m.left));
            let y = at.y.saturating_add(i32::from(m.top));
            Rect::from_ltrb(
                x,
                y,
                x.saturating_add(i32::from(m.width)),
                y.saturating_add(i32::from(m.height)),
            )
        })
    }
}

include!(concat!(env!("OUT_DIR"), "/boot.rs"));

// L'atlas de démarrage est vérifié à la compilation : incohérent, il ne
// compile pas.
const _: () = assert!(BOOT.check().is_ok(), "atlas de démarrage incohérent");
