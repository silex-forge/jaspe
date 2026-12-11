//! Texte de Jaspe : lecture durcie des polices TrueType.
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
//! Polices variables : instances par `with_variation` (`fvar`, `avar`,
//! `gvar`, `HVAR`).
//!
//! Texte bidirectionnel : algorithme UAX #9 (`bidi`), mise en page et
//! curseur visuels (`Paragraph`).
//!
//! Non pris en charge : contours cubiques (CFF, « OTTO » refusé),
//! variations de `MVAR`, placement par points des composites, écritures
//! complexes (réordonnancement indien, formes arabes contextuelles).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

// Les lecteurs de tables forment leurs décalages de quelques valeurs lues
// sur 16 ou 32 bits : ils ne débordent pas sur une cible de 64 bits.
const _: () = assert!(
    usize::BITS >= 64,
    "jaspe-text suppose des adresses de 64 bits"
);

extern crate alloc;

pub mod bidi;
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
mod var;
mod work;

use cmap::Cmap;
use kern::Kerning;
use read::{i16_at, sub, u16_at, u32_at};

pub use glyf::{MAX_COMPOSITE_DEPTH, MAX_OUTLINE_WORK};
pub use glyph::{
    DEFAULT_GLYPH_CACHE_BYTES, GlyphCache, GlyphImage, MAX_PX_PER_EM, SUBPIXELS, rasterize,
    split_subpixel,
};
pub use paragraph::{
    Align, Arrow, Caret, FontsMismatch, Highlight, Layout, Line, MAX_LINE_HEIGHT, Paragraph,
    measure,
};
pub use shape::{
    GlyphKind, MAX_FONTS, MAX_KEPT, ShapeCache, ShapedGlyph, Style, shape, shape_bytes, shape_with,
};
pub use work::{Exhausted, Work};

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

/// Axe de variation (`fvar`), valeurs entières de l'axe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axis {
    /// Étiquette (`wght`…).
    pub tag: [u8; 4],
    /// Minimum.
    pub min: i32,
    /// Valeur par défaut.
    pub default: i32,
    /// Maximum.
    pub max: i32,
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
    var: Option<var::Var<'a>>,
    coords: [i16; var::MAX_AXES],
    /// Facteurs des régions de `HVAR` de l'instance (calculés par
    /// [`Font::with_variation`]) ; `None` : pas de `HVAR` utilisable.
    hvar_scalars: Option<alloc::vec::Vec<i64>>,
    /// Empreinte du fichier (voir [`Font::fingerprint`]).
    identity: u64,
    /// Table `GDEF` brute et décalage de son magasin de variations.
    gdef_store: Option<(&'a [u8], usize)>,
    /// Facteurs des régions du magasin de `GDEF` pour l'instance.
    gdef_scalars: Option<alloc::vec::Vec<i64>>,
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a 64 bits, poursuivi depuis `h`.
fn fnv(h: u64, bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(h, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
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
        let rec = i.saturating_mul(16).saturating_add(12);
        let tag: [u8; 4] = sub(data, rec, 4)
            .and_then(|t| t.try_into().ok())
            .ok_or(FontError::Truncated)?;
        let off = u32_at(data, rec.saturating_add(8)).ok_or(FontError::Truncated)?;
        let len = u32_at(data, rec.saturating_add(12)).ok_or(FontError::Truncated)?;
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
        const TAGS: [&[u8; 4]; 15] = [
            b"head", b"hhea", b"maxp", b"hmtx", b"loca", b"glyf", b"cmap", b"GPOS", b"kern",
            b"GSUB", b"GDEF", b"fvar", b"avar", b"gvar", b"HVAR",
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
        // metrics ≤ glyphs < 2¹⁶ : moins de 2¹⁹ octets.
        let hm = usize::from(metrics)
            .saturating_mul(4)
            .saturating_add(usize::from(glyphs.saturating_sub(metrics)).saturating_mul(2));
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
            var: var::Var::new(found[11], found[12], found[13], found[14]),
            coords: [0; var::MAX_AXES],
            hvar_scalars: None,
            gdef_store: found[10].and_then(|g| Some((g, var::gdef_store(g)?))),
            gdef_scalars: None,
            // `head` porte la somme de contrôle de tout le fichier, ses dates
            // et son unité : avec la longueur des données et le nombre de
            // glyphes, il distingue deux polices sans tout relire.
            identity: fnv(
                fnv(fnv(FNV_OFFSET, head), &(data.len() as u64).to_le_bytes()),
                &glyphs.to_le_bytes(),
            ),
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
            usize::try_from(u32_at(self.loca, i.checked_mul(4)?)?).ok()
        } else {
            usize::from(u16_at(self.loca, i.checked_mul(2)?)?).checked_mul(2)
        }
    }

    /// Axes de variation (vide pour une police statique).
    #[must_use]
    pub fn axes(&self) -> alloc::vec::Vec<Axis> {
        self.var.map(|v| v.axes()).unwrap_or_default()
    }

    /// Instance de la police où l'axe `tag` vaut `value` (ramenée aux
    /// bornes de l'axe) ; les autres axes gardent leur valeur. Sans cet
    /// axe, la police est rendue telle quelle.
    #[must_use]
    pub fn with_variation(&self, tag: [u8; 4], value: i32) -> Self {
        let mut f = self.clone();
        if let Some((i, c)) = self.var.and_then(|v| v.normalize(tag, value))
            && let Some(slot) = f.coords.get_mut(i)
        {
            *slot = c;
        }
        f.hvar_scalars = f.var.and_then(|v| v.hvar_scalars(f.coords()));
        f.gdef_scalars = match (f.var, f.gdef_store) {
            (Some(v), Some((g, at))) if f.coords().iter().any(|&c| c != 0) => {
                v.store_scalars(g, at, f.coords())
            }
            _ => None,
        };
        f
    }

    /// Instance à la graisse `weight` (axe `wght`).
    #[must_use]
    pub fn with_weight(&self, weight: i32) -> Self {
        self.with_variation(*b"wght", weight)
    }

    /// Empreinte de la police et de son instance : deux polices (ou deux
    /// instances) différentes ont, sauf collision de 64 bits, des
    /// empreintes différentes. Calcul constant (en-tête `head`, longueur,
    /// coordonnées), sans relire le fichier.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        self.coords()
            .iter()
            .fold(self.identity, |h, c| fnv(h, &c.to_le_bytes()))
    }

    /// Empreinte d'une pile de polices (ordre compris).
    #[must_use]
    pub fn stack_fingerprint(fonts: &[Self]) -> u64 {
        fonts.iter().fold(
            fnv(FNV_OFFSET, &(fonts.len() as u64).to_le_bytes()),
            |h, f| fnv(h, &f.fingerprint().to_le_bytes()),
        )
    }

    /// Coordonnées normalisées de l'instance (F2Dot14, `avar` appliqué).
    #[must_use]
    pub fn coords(&self) -> &[i16] {
        let n = self.var.map_or(0, |v| v.axis_count());
        self.coords.get(..n).unwrap_or_default()
    }

    /// Instance autre que celle par défaut (avances et contours modifiés
    /// par `HVAR` ou `gvar`) ?
    pub(crate) fn is_varied(&self) -> bool {
        self.var.is_some() && self.coords().iter().any(|&c| c != 0)
    }

    /// Instance autre que celle par défaut, avec des écarts à appliquer ?
    fn varied(&self) -> Option<glyf::VarCtx<'_, 'a>> {
        let v = self.var.as_ref()?;
        let coords = self.coords();
        (v.has_gvar() && coords.iter().any(|&c| c != 0)).then_some(glyf::VarCtx { var: v, coords })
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
        let i = usize::from(g.0.min(self.metrics.saturating_sub(1)));
        let base = u16_at(self.hmtx, 4 * i).unwrap_or(0);
        if self.var.is_none() {
            return base;
        }
        let coords = self.coords();
        if coords.iter().all(|&c| c == 0) {
            return base;
        }
        let delta = match self.hvar_item(g) {
            Some((outer, inner, _)) => self.hvar_item_delta(outer, inner),
            None if self.hvar_scalars.is_some() => 0,
            None => self.phantom_delta(g).unwrap_or(0),
        };
        Self::with_delta(base, delta)
    }

    /// Avance de base plus un écart (16.16).
    fn with_delta(base: u16, delta: i64) -> u16 {
        let adv = i64::from(base).saturating_add(var::round_delta(delta));
        u16::try_from(adv.max(0)).unwrap_or(u16::MAX)
    }

    /// Avance de base (unités) : `hmtx` seul.
    pub(crate) fn base_advance(&self, g: GlyphId) -> u16 {
        if g.0 >= self.glyphs {
            return 0;
        }
        let i = usize::from(g.0.min(self.metrics.saturating_sub(1)));
        u16_at(self.hmtx, 4 * i).unwrap_or(0)
    }

    /// Élément de `HVAR` du glyphe pour cette instance (externe, interne,
    /// références de région de sa ligne), si `HVAR` sert.
    pub(crate) fn hvar_item(&self, g: GlyphId) -> Option<(usize, usize, usize)> {
        self.hvar_scalars.as_ref()?;
        if g.0 >= self.glyphs || self.coords().iter().all(|&c| c == 0) {
            return None;
        }
        self.var.as_ref()?.hvar_item(g.0)
    }

    /// Écart (16.16) d'un élément de `HVAR` pour cette instance.
    pub(crate) fn hvar_item_delta(&self, outer: usize, inner: usize) -> i64 {
        match (self.var.as_ref(), self.hvar_scalars.as_ref()) {
            (Some(v), Some(s)) => v.hvar_item_delta(outer, inner, s).unwrap_or(0),
            _ => 0,
        }
    }

    /// Avance d'un glyphe dont l'écart `HVAR` est connu.
    pub(crate) fn advance_with(&self, g: GlyphId, delta: i64) -> u16 {
        Self::with_delta(self.base_advance(g), delta)
    }

    /// Écart d'avance par les points fantômes de `gvar` (16.16).
    fn phantom_delta(&self, g: GlyphId) -> Option<i64> {
        let ctx = self.varied()?;
        let mut work = MAX_OUTLINE_WORK;
        let n = glyf::point_count(self.glyph_data(g.0).ok()?, &mut work).ok()?;
        let orig = alloc::vec![(0, 0); n.checked_add(4)?];
        let d = ctx
            .var
            .glyph_deltas(ctx.coords, g.0, &orig, &[], &mut work)
            .ok()?;
        d.get(n.checked_add(1)?)?.0.checked_sub(d.get(n)?.0)
    }

    /// Crénage entre deux glyphes consécutifs (unités).
    #[must_use]
    pub fn kerning(&self, left: GlyphId, right: GlyphId) -> i32 {
        let delta = |outer: usize, inner: usize| -> i32 {
            let (Some((g, at)), Some(s)) = (self.gdef_store, self.gdef_scalars.as_ref()) else {
                return 0;
            };
            var::store_delta(g, at, outer, inner, s)
                .map_or(0, |d| i32::try_from(var::round_delta(d)).unwrap_or(0))
        };
        self.kerning.get(left.0, right.0, &delta)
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
        if self.varied().is_some() {
            // Instance variable : englobant des points variés.
            let mut b = BoundsSink(None);
            self.outline(g, &mut b)?;
            return Ok(b.0);
        }
        let b = |o| i16_at(d, o).map(i32::from).ok_or(FontError::BadGlyph);
        Ok(Some(Bounds {
            x_min: b(2)?,
            y_min: b(4)?,
            x_max: b(6)?,
            y_max: b(8)?,
        }))
    }

    /// Envoie le contour du glyphe `g` à `sink` ; rend l'englobant des
    /// points envoyés (contrôles compris, composites et variations
    /// appliqués), jamais l'englobant déclaré par la police, qui peut
    /// mentir ; `None` pour un glyphe sans contour (espace).
    ///
    /// # Errors
    /// [`FontError`] si le glyphe est absent, mal formé, trop profond ou
    /// trop complexe.
    pub fn outline(
        &self,
        g: GlyphId,
        sink: &mut dyn OutlineSink,
    ) -> Result<Option<Bounds>, FontError> {
        let d = self.glyph_data(g.0)?;
        if d.is_empty() {
            return Ok(None);
        }
        let mut work = MAX_OUTLINE_WORK;
        let get = |id: u16| self.glyph_data(id);
        let mut b = BoundsSink(None);
        let mut tee = Tee(sink, &mut b);
        glyf::emit(
            &get,
            g.0,
            &glyf::Tf::IDENTITY,
            0,
            &mut work,
            self.varied(),
            &mut tee,
            glyf::Emit::Contours,
        )?;
        Ok(b.0)
    }

    /// Englobant réel du glyphe `g`, le même que rend [`Font::outline`],
    /// sans destination de contour : l'encre d'un texte se calcule ainsi
    /// d'une seule lecture des points, sans détour par un puits.
    ///
    /// # Errors
    /// Celles de [`Font::outline`].
    pub fn ink(&self, g: GlyphId) -> Result<Option<Bounds>, FontError> {
        let d = self.glyph_data(g.0)?;
        if d.is_empty() {
            return Ok(None);
        }
        let mut work = MAX_OUTLINE_WORK;
        let get = |id: u16| self.glyph_data(id);
        let mut b = BoundsSink(None);
        glyf::emit(
            &get,
            g.0,
            &glyf::Tf::IDENTITY,
            0,
            &mut work,
            self.varied(),
            &mut b,
            glyf::Emit::Points,
        )?;
        Ok(b.0)
    }
}

/// Englobant des points reçus (contrôles compris).
struct BoundsSink(Option<Bounds>);

impl BoundsSink {
    fn add(&mut self, x: i32, y: i32) {
        self.0 = Some(match self.0 {
            None => Bounds {
                x_min: x,
                y_min: y,
                x_max: x,
                y_max: y,
            },
            Some(b) => Bounds {
                x_min: b.x_min.min(x),
                y_min: b.y_min.min(y),
                x_max: b.x_max.max(x),
                y_max: b.y_max.max(y),
            },
        });
    }
}

impl OutlineSink for BoundsSink {
    fn move_to(&mut self, x: i32, y: i32) {
        self.add(x, y);
    }
    fn line_to(&mut self, x: i32, y: i32) {
        self.add(x, y);
    }
    fn quad_to(&mut self, cx: i32, cy: i32, x: i32, y: i32) {
        self.add(cx, cy);
        self.add(x, y);
    }
    fn close(&mut self) {}
}

/// Envoie le contour à deux destinations.
struct Tee<'s>(&'s mut dyn OutlineSink, &'s mut dyn OutlineSink);

impl OutlineSink for Tee<'_> {
    fn move_to(&mut self, x: i32, y: i32) {
        self.0.move_to(x, y);
        self.1.move_to(x, y);
    }
    fn line_to(&mut self, x: i32, y: i32) {
        self.0.line_to(x, y);
        self.1.line_to(x, y);
    }
    fn quad_to(&mut self, cx: i32, cy: i32, x: i32, y: i32) {
        self.0.quad_to(cx, cy, x, y);
        self.1.quad_to(cx, cy, x, y);
    }
    fn close(&mut self) {
        self.0.close();
        self.1.close();
    }
}
