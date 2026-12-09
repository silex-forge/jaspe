//! Texte de Silex : lecture durcie des polices TrueType.
//!
//! `Font::parse` vérifie la table des tables (chaque décalage et chaque
//! longueur dans les données), les en-têtes de `head`, `hhea`, `maxp`,
//! `hmtx`, `loca` (croissante, dans `glyf`) et choisit une sous-table
//! `cmap` Unicode (format 12, sinon 4). Ensuite, chaque lecture est bornée
//! et rend une erreur plutôt qu'une panique : `outline` décode un glyphe
//! (courbes quadratiques, composites emboîtés au plus
//! [`MAX_COMPOSITE_DEPTH`] fois, travail borné par [`MAX_OUTLINE_WORK`]),
//! `kerning` lit le GPOS (paires, formats 1 et 2) ou la table `kern`.
//!
//! Mise en forme simple (`shape`) : repli par grappe, GSUB minimal,
//! crénage, attache des marques ; paragraphes mis en page (`Paragraph`).
//!
//! Non pris en charge : contours cubiques (CFF, « OTTO » refusé), axes
//! variables (`gvar` : seule l'instance par défaut est lue), placement
//! par points des composites, bidirectionnel, écritures complexes.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod cmap;
mod glyf;
mod glyph;
mod gsub;
mod kern;
mod mark;
mod otl;
mod paragraph;
mod read;
mod shape;
pub mod unicode;

use cmap::Cmap;
use kern::Kerning;
use read::{i16_at, sub, u16_at, u32_at};

pub use glyf::{MAX_COMPOSITE_DEPTH, MAX_OUTLINE_WORK};
pub use glyph::{
    DEFAULT_GLYPH_CACHE_BYTES, GlyphCache, GlyphImage, MAX_PX_PER_EM, SUBPIXELS, rasterize,
    split_subpixel,
};
pub use paragraph::{Align, Caret, Layout, Line, Paragraph, measure};
pub use shape::{GlyphKind, MAX_FONTS, ShapedGlyph, Style, shape, shape_bytes};

/// Nombre maximal de tables lues dans l'en-tête.
const MAX_TABLES: usize = 64;

/// Erreur de lecture d'une police.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontError {
    /// Données plus courtes que leur en-tête.
    Truncated,
    /// Format non pris en charge (CFF, collection, signature inconnue).
    Unsupported,
    /// Table obligatoire absente.
    MissingTable,
    /// Table hors des données ou incohérente.
    BadTable,
    /// Glyphe mal formé.
    BadGlyph,
    /// Composites emboîtés au-delà de [`MAX_COMPOSITE_DEPTH`].
    TooDeep,
    /// Travail au-delà de [`MAX_OUTLINE_WORK`].
    TooComplex,
    /// Identifiant de glyphe hors de la police.
    NoGlyph,
}

impl core::fmt::Display for FontError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(self, f)
    }
}

/// Identifiant de glyphe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlyphId(pub u16);

/// Métriques verticales (unités de la police, `hhea`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VMetrics {
    /// Hauteur au-dessus de la ligne de base.
    pub ascender: i32,
    /// Profondeur sous la ligne de base (négative).
    pub descender: i32,
    /// Interligne ajouté entre deux lignes.
    pub line_gap: i32,
}

/// Englobant déclaré d'un glyphe (unités de la police, y vers le haut).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// Bord gauche.
    pub x_min: i32,
    /// Bord bas.
    pub y_min: i32,
    /// Bord droit.
    pub x_max: i32,
    /// Bord haut.
    pub y_max: i32,
}

/// Destination d'un contour (unités de la police, y vers le haut). Chaque
/// contour commence par `move_to` et finit par `close` ; en cas d'erreur
/// au milieu d'un glyphe, le contour reçu est partiel et doit être jeté.
pub trait OutlineSink {
    /// Début d'un contour.
    fn move_to(&mut self, x: i32, y: i32);
    /// Segment droit.
    fn line_to(&mut self, x: i32, y: i32);
    /// Courbe quadratique de contrôle (cx, cy).
    fn quad_to(&mut self, cx: i32, cy: i32, x: i32, y: i32);
    /// Fin du contour (déjà revenu à son point de départ).
    fn close(&mut self);
}

/// Police TrueType vérifiée, empruntée à ses données.
#[derive(Clone, Debug)]
pub struct Font<'a> {
    upem: u16,
    glyphs: u16,
    long_loca: bool,
    metrics: u16,
    hmtx: &'a [u8],
    loca: &'a [u8],
    glyf: &'a [u8],
    cmap: Cmap<'a>,
    vmetrics: VMetrics,
    kerning: Kerning<'a>,
    gsub: Option<&'a [u8]>,
    gpos: Option<&'a [u8]>,
    gdef: otl::Gdef<'a>,
}

/// Table de l'en-tête : (étiquette, données).
fn tables(data: &[u8]) -> Result<impl Iterator<Item = ([u8; 4], &[u8])> + '_, FontError> {
    let version = u32_at(data, 0).ok_or(FontError::Truncated)?;
    match version {
        0x0001_0000 | 0x7472_7565 => {}
        _ => return Err(FontError::Unsupported),
    }
    let n = usize::from(u16_at(data, 4).ok_or(FontError::Truncated)?);
    if n > MAX_TABLES {
        return Err(FontError::BadTable);
    }
    sub(data, 12, n * 16).ok_or(FontError::Truncated)?;
    let mut out = alloc::vec::Vec::with_capacity(n);
    for i in 0..n {
        let rec = 12 + i * 16;
        let tag: [u8; 4] = sub(data, rec, 4)
            .and_then(|t| t.try_into().ok())
            .ok_or(FontError::Truncated)?;
        let off = u32_at(data, rec + 8).ok_or(FontError::Truncated)?;
        let len = u32_at(data, rec + 12).ok_or(FontError::Truncated)?;
        let (off, len) = (
            usize::try_from(off).map_err(|_| FontError::BadTable)?,
            usize::try_from(len).map_err(|_| FontError::BadTable)?,
        );
        let t = sub(data, off, len).ok_or(FontError::BadTable)?;
        out.push((tag, t));
    }
    Ok(out.into_iter())
}

impl<'a> Font<'a> {
    /// Ouvre et vérifie une police TrueType.
    ///
    /// # Errors
    /// [`FontError`] si les données ne sont pas une police TrueType
    /// cohérente.
    pub fn parse(data: &'a [u8]) -> Result<Self, FontError> {
        const TAGS: [&[u8; 4]; 11] = [
            b"head", b"hhea", b"maxp", b"hmtx", b"loca", b"glyf", b"cmap", b"GPOS", b"kern",
            b"GSUB", b"GDEF",
        ];
        let mut found: [Option<&'a [u8]>; TAGS.len()] = [None; TAGS.len()];
        for (tag, t) in tables(data)? {
            if let Some(slot) = TAGS
                .iter()
                .position(|x| **x == tag)
                .and_then(|i| found.get_mut(i))
            {
                *slot = Some(t);
            }
        }
        let need = |i: usize| {
            found
                .get(i)
                .copied()
                .flatten()
                .ok_or(FontError::MissingTable)
        };
        let (head, hhea, maxp, hmtx, loca, glyf, cmap) = (
            need(0)?,
            need(1)?,
            need(2)?,
            need(3)?,
            need(4)?,
            need(5)?,
            need(6)?,
        );
        let bad = FontError::BadTable;
        if head.len() < 54 || u32_at(head, 12) != Some(0x5F0F_3CF5) {
            return Err(bad);
        }
        let upem = u16_at(head, 18).ok_or(bad)?;
        if !(16..=16384).contains(&upem) {
            return Err(bad);
        }
        let long_loca = match i16_at(head, 50) {
            Some(0) => false,
            Some(1) => true,
            _ => return Err(bad),
        };
        let glyphs = u16_at(maxp, 4).ok_or(bad)?;
        if glyphs == 0 || hhea.len() < 36 {
            return Err(bad);
        }
        let metrics = u16_at(hhea, 34).ok_or(bad)?;
        if metrics == 0 || metrics > glyphs {
            return Err(bad);
        }
        let hm = 4 * usize::from(metrics) + 2 * usize::from(glyphs - metrics);
        if hmtx.len() < hm {
            return Err(bad);
        }
        let vmetrics = VMetrics {
            ascender: i32::from(i16_at(hhea, 4).ok_or(bad)?),
            descender: i32::from(i16_at(hhea, 6).ok_or(bad)?),
            line_gap: i32::from(i16_at(hhea, 8).ok_or(bad)?),
        };
        let font = Self {
            upem,
            glyphs,
            long_loca,
            metrics,
            hmtx,
            loca,
            glyf,
            cmap: Cmap::parse(cmap).ok_or(bad)?,
            vmetrics,
            kerning: Kerning::new(found[7], found[8]),
            gsub: found[9],
            gpos: found[7],
            gdef: otl::Gdef::new(found[10]),
        };
        // `loca` : n + 1 entrées croissantes, la dernière dans `glyf`.
        let mut prev = 0usize;
        for g in 0..=usize::from(glyphs) {
            let o = font.loca_entry(g).ok_or(bad)?;
            if o < prev || o > glyf.len() {
                return Err(bad);
            }
            prev = o;
        }
        Ok(font)
    }

    fn loca_entry(&self, i: usize) -> Option<usize> {
        if self.long_loca {
            usize::try_from(u32_at(self.loca, 4 * i)?).ok()
        } else {
            Some(2 * usize::from(u16_at(self.loca, 2 * i)?))
        }
    }

    /// Unités par em.
    #[must_use]
    pub const fn units_per_em(&self) -> u16 {
        self.upem
    }

    /// Nombre de glyphes.
    #[must_use]
    pub fn glyph_count(&self) -> usize {
        usize::from(self.glyphs)
    }

    /// Métriques verticales.
    #[must_use]
    pub const fn vmetrics(&self) -> VMetrics {
        self.vmetrics
    }

    /// Glyphe du caractère `c`, s'il est dans la police.
    #[must_use]
    pub fn glyph_index(&self, c: char) -> Option<GlyphId> {
        let g = self.cmap.lookup(u32::from(c));
        (g != 0 && g < self.glyphs).then_some(GlyphId(g))
    }

    /// Avance horizontale (unités ; 0 hors de la police).
    #[must_use]
    pub fn advance(&self, g: GlyphId) -> u16 {
        if g.0 >= self.glyphs {
            return 0;
        }
        let i = usize::from(g.0.min(self.metrics - 1));
        u16_at(self.hmtx, 4 * i).unwrap_or(0)
    }

    /// Crénage entre deux glyphes consécutifs (unités).
    #[must_use]
    pub fn kerning(&self, left: GlyphId, right: GlyphId) -> i32 {
        self.kerning.get(left.0, right.0)
    }

    fn glyph_data(&self, g: u16) -> Result<&'a [u8], FontError> {
        if g >= self.glyphs {
            return Err(FontError::NoGlyph);
        }
        let i = usize::from(g);
        let from = self.loca_entry(i).ok_or(FontError::BadTable)?;
        let to = self.loca_entry(i + 1).ok_or(FontError::BadTable)?;
        glyf::slice(self.glyf, from, to)
    }

    /// Englobant déclaré du glyphe `g`, sans lire son contour ; `None`
    /// pour un glyphe sans contour (espace).
    ///
    /// # Errors
    /// [`FontError`] si le glyphe est absent ou son en-tête tronqué.
    pub fn bounds(&self, g: GlyphId) -> Result<Option<Bounds>, FontError> {
        let d = self.glyph_data(g.0)?;
        if d.is_empty() {
            return Ok(None);
        }
        let b = |o| i16_at(d, o).map(i32::from).ok_or(FontError::BadGlyph);
        Ok(Some(Bounds {
            x_min: b(2)?,
            y_min: b(4)?,
            x_max: b(6)?,
            y_max: b(8)?,
        }))
    }

    /// Envoie le contour du glyphe `g` à `sink` ; rend son englobant
    /// déclaré, ou `None` pour un glyphe sans contour (espace).
    ///
    /// # Errors
    /// [`FontError`] si le glyphe est absent, mal formé, trop profond ou
    /// trop complexe.
    pub fn outline(
        &self,
        g: GlyphId,
        sink: &mut dyn OutlineSink,
    ) -> Result<Option<Bounds>, FontError> {
        let Some(bounds) = self.bounds(g)? else {
            return Ok(None);
        };
        let mut work = MAX_OUTLINE_WORK;
        let get = |id: u16| self.glyph_data(id);
        glyf::emit(&get, g.0, &glyf::Tf::IDENTITY, 0, &mut work, sink)?;
        Ok(Some(bounds))
    }
}
