//! Rastérisation des glyphes en masques de couverture (par
//! `jaspe-raster`), à quatre positions horizontales sous le pixel, et
//! cache borné en octets à éviction du moins récemment servi.

// Tailles, positions et contours non fiables : arithmétique vérifiée.
#![deny(clippy::arithmetic_side_effects)]

use alloc::collections::BTreeMap;

use jaspe_geom::{Fixed, Point, PointF};
use jaspe_raster::{Canvas, Color, FillRule, Mask, Rasterizer};

use crate::{Bounds, Font, FontError, GlyphId, OutlineSink};

/// Positions horizontales sous le pixel (quarts de pixel).
pub const SUBPIXELS: u8 = 4;

/// Taille maximale rendue, en pixels par em.
pub const MAX_PX_PER_EM: i32 = 512;

/// Budget par défaut d'un cache de glyphes (un par fil) : 1 Mio.
pub const DEFAULT_GLYPH_CACHE_BYTES: usize = 1 << 20;

/// Coût fixe compté par entrée du cache, en plus des octets du masque : sa
/// place dans les deux arbres. Un `BTreeMap` à demi plein (cinq entrées par
/// nœud de onze places, son en-tête, les pointeurs des nœuds internes) tient
/// dans trois fois la taille de ses entrées : le budget est ce que le cache
/// demande vraiment au tas, même rempli de petits glyphes.
const ENTRY_OVERHEAD: usize = 3 * (size_of::<(Key, Entry)>() + size_of::<(u64, Key)>());

/// Tour du dernier emploi, et l'image ou l'erreur gardée.
type Entry = (u64, Result<Option<GlyphImage>, FontError>);

/// Glyphe rendu : masque et position de son coin haut gauche par rapport
/// à l'origine du glyphe (sur la ligne de base, y vers le bas).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlyphImage {
    mask: Mask,
    left: i32,
    top: i32,
}

impl GlyphImage {
    /// Masque de couverture.
    #[must_use]
    pub const fn mask(&self) -> &Mask {
        &self.mask
    }

    /// Décalage horizontal du masque depuis l'origine.
    #[must_use]
    pub const fn left(&self) -> i32 {
        self.left
    }

    /// Décalage vertical du masque depuis la ligne de base (négatif :
    /// au-dessus).
    #[must_use]
    pub const fn top(&self) -> i32 {
        self.top
    }

    /// Octets occupés.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.mask.data().len()
    }

    /// Pose le glyphe teinté de `color`, origine en `origin` (pixel entier ;
    /// la fraction a servi à choisir la position sous le pixel).
    pub fn draw(&self, canvas: &mut Canvas<'_>, origin: Point, color: Color) {
        let at = Point::new(
            origin.x.saturating_add(self.left),
            origin.y.saturating_add(self.top),
        );
        canvas.blend_mask(&self.mask.view(), at, color);
    }
}

/// Partage d'une abscisse 24.8 en pixel entier et position sous le pixel
/// (au quart le plus proche ; 4/4 passe au pixel suivant).
#[must_use]
pub const fn split_subpixel(x: Fixed) -> (i32, u8) {
    // Quarts de pixel, arrondis, en 64 bits : i32::MAX + 32 déborderait.
    let q = (x.raw() as i64).saturating_add(32) >> 6;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    ((q >> 2) as i32, (q & 3) as u8)
}

/// Contour transmis au rastériseur : unités → 1/256 px, y renversé,
/// translaté dans le masque.
struct ToRaster<'r> {
    raster: &'r mut Rasterizer,
    num: i64,
    den: i64,
    dx: i64,
    dy: i64,
}

impl ToRaster<'_> {
    fn point(&self, x: i32, y: i32) -> PointF {
        let sx = (i64::from(x).saturating_mul(self.num))
            .div_euclid(self.den)
            .saturating_add(self.dx);
        let sy = (i64::from(y).saturating_neg().saturating_mul(self.num))
            .div_euclid(self.den)
            .saturating_add(self.dy);
        // Bornés par la taille maximale et les coordonnées vérifiées.
        let c = |v: i64| Fixed::from_raw(i32::try_from(v).unwrap_or(0));
        PointF::new(c(sx), c(sy))
    }
}

impl OutlineSink for ToRaster<'_> {
    fn move_to(&mut self, x: i32, y: i32) {
        let p = self.point(x, y);
        self.raster.move_to(p);
    }
    fn line_to(&mut self, x: i32, y: i32) {
        let p = self.point(x, y);
        self.raster.line_to(p);
    }
    fn quad_to(&mut self, cx: i32, cy: i32, x: i32, y: i32) {
        let (c, p) = (self.point(cx, cy), self.point(x, y));
        self.raster.quad_to(c, p);
    }
    fn close(&mut self) {
        self.raster.close();
    }
}

/// Rend le glyphe `g` de `font` à `px_per_em` pixels par em (24.8), décalé
/// de `subpixel` quarts de pixel vers la droite. `None` : glyphe sans
/// contour (espace).
///
/// # Errors
/// [`FontError::TooComplex`] hors de 1 à [`MAX_PX_PER_EM`] px ou pour
/// `subpixel` ≥ [`SUBPIXELS`] ; erreurs de [`Font::outline`].
pub fn rasterize(
    font: &Font<'_>,
    g: GlyphId,
    px_per_em: Fixed,
    subpixel: u8,
) -> Result<Option<GlyphImage>, FontError> {
    if px_per_em.raw() < 256 || px_per_em.raw() > MAX_PX_PER_EM * 256 || subpixel >= SUBPIXELS {
        return Err(FontError::TooComplex);
    }
    // Le contour est lu une seule fois puis rejoué ; le masque suit
    // l'englobant de ses points (contrôles compris, qui enferment les
    // courbes), jamais l'englobant déclaré par la police, qui peut mentir.
    let mut recorded = Record(alloc::vec::Vec::new());
    font.outline(g, &mut recorded)?;
    let Some(b) = recorded.bounds() else {
        return Ok(None);
    };
    let num = i64::from(px_per_em.raw());
    let den = i64::from(font.units_per_em());
    let shift = i64::from(subpixel).saturating_mul(64);
    let px = |v: i64| v.saturating_mul(num).div_euclid(den);
    // Englobant en pixels, une marge d'un pixel absorbe l'arrondi.
    let left = px(i64::from(b.x_min))
        .saturating_add(shift)
        .div_euclid(256)
        .saturating_sub(1);
    let right = px(i64::from(b.x_max))
        .saturating_add(shift)
        .saturating_add(255)
        .div_euclid(256)
        .saturating_add(1);
    let top = px(i64::from(b.y_max).saturating_neg())
        .div_euclid(256)
        .saturating_sub(1);
    let bottom = px(i64::from(b.y_min).saturating_neg())
        .saturating_add(255)
        .div_euclid(256)
        .saturating_add(1);
    let (w, h) = (right.saturating_sub(left), bottom.saturating_sub(top));
    // Au plus 4 em de côté (plus les marges) : un englobant démesuré, à
    // n'importe quelle taille, ne donne pas un masque démesuré.
    let lim = i64::from(px_per_em.ceil())
        .saturating_mul(4)
        .saturating_add(4);
    if w <= 0 || h <= 0 || w > lim || h > lim {
        return Err(FontError::BadGlyph);
    }
    let mut raster = Rasterizer::new();
    let mut sink = ToRaster {
        raster: &mut raster,
        num,
        den,
        dx: shift.saturating_sub(left.saturating_mul(256)),
        dy: top.saturating_mul(256).saturating_neg(),
    };
    recorded.replay(&mut sink);
    let to32 = |v: i64| i32::try_from(v).map_err(|_| FontError::BadGlyph);
    let to_u = |v: i64| u32::try_from(v).map_err(|_| FontError::BadGlyph);
    let mut mask = Mask::new(to_u(w)?, to_u(h)?).map_err(|_| FontError::BadGlyph)?;
    mask.fill_path(&mut raster, FillRule::NonZero);
    Ok(Some(GlyphImage {
        mask,
        left: to32(left)?,
        top: to32(top)?,
    }))
}

/// Contour enregistré : (code, points) ; 0 début, 1 segment, 2 courbe,
/// 3 fin.
struct Record(alloc::vec::Vec<(u8, [i32; 4])>);

impl Record {
    /// Englobant de tous les points reçus ; `None` sans point.
    fn bounds(&self) -> Option<Bounds> {
        let mut b: Option<Bounds> = None;
        for &(op, [a, c, d, e]) in &self.0 {
            let pts: &[(i32, i32)] = match op {
                0 | 1 => &[(a, c)],
                2 => &[(a, c), (d, e)],
                _ => &[],
            };
            for &(x, y) in pts {
                b = Some(b.map_or(
                    Bounds {
                        x_min: x,
                        y_min: y,
                        x_max: x,
                        y_max: y,
                    },
                    |b| Bounds {
                        x_min: b.x_min.min(x),
                        y_min: b.y_min.min(y),
                        x_max: b.x_max.max(x),
                        y_max: b.y_max.max(y),
                    },
                ));
            }
        }
        b
    }

    fn replay(&self, sink: &mut dyn OutlineSink) {
        for &(op, [a, b, c, d]) in &self.0 {
            match op {
                0 => sink.move_to(a, b),
                1 => sink.line_to(a, b),
                2 => sink.quad_to(a, b, c, d),
                _ => sink.close(),
            }
        }
    }
}

impl OutlineSink for Record {
    fn move_to(&mut self, x: i32, y: i32) {
        self.0.push((0, [x, y, 0, 0]));
    }
    fn line_to(&mut self, x: i32, y: i32) {
        self.0.push((1, [x, y, 0, 0]));
    }
    fn quad_to(&mut self, cx: i32, cy: i32, x: i32, y: i32) {
        self.0.push((2, [cx, cy, x, y]));
    }
    fn close(&mut self) {
        self.0.push((3, [0; 4]));
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    font: u32,
    /// Rang de la police dans la pile d'un paragraphe (0 hors paragraphe).
    slot: u8,
    coords: [i16; crate::var::MAX_AXES],
    glyph: u16,
    size: i32,
    subpixel: u8,
}

/// Cache de glyphes rendus, borné en octets (un par fil : aucun verrou).
/// La police est désignée par un identifiant choisi par l'appelant.
#[derive(Debug)]
pub struct GlyphCache {
    budget: usize,
    used: usize,
    tick: u64,
    rasterized: u64,
    entries: BTreeMap<Key, Entry>,
    oversize: Option<(Key, GlyphImage)>,
    order: BTreeMap<u64, Key>,
}

impl GlyphCache {
    /// Cache vide de `budget` octets.
    #[must_use]
    pub const fn new(budget: usize) -> Self {
        Self {
            budget,
            used: 0,
            tick: 0,
            rasterized: 0,
            entries: BTreeMap::new(),
            oversize: None,
            order: BTreeMap::new(),
        }
    }

    /// Octets comptés.
    #[must_use]
    pub const fn used_bytes(&self) -> usize {
        self.used
    }

    /// Glyphes rastérisés depuis la création du cache (compteur de travail :
    /// un glyphe resservi ne compte pas).
    #[must_use]
    pub const fn rasterized(&self) -> u64 {
        self.rasterized
    }

    /// Vide le cache ; images et ordre d'emploi sont mis à zéro. Reste, dans
    /// le tas rendu, ce que les arbres du cache ont déplacé : des numéros de
    /// glyphes, jamais un texte.
    pub fn forget(&mut self) {
        let images = self.entries.values_mut().map(|(tick, img)| {
            jaspe_wipe::overwrite(core::slice::from_mut(tick));
            img.as_mut().ok().and_then(Option::as_mut)
        });
        let aside = self.oversize.as_mut().map(|(_, img)| Some(img));
        for img in images.chain(aside).flatten() {
            jaspe_wipe::zero(img.mask.data_mut());
        }
        for key in self.order.values_mut() {
            jaspe_wipe::overwrite(core::slice::from_mut(key));
        }
        self.entries.clear();
        self.oversize = None;
        self.order.clear();
        self.used = 0;
    }

    /// Nombre d'entrées.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Cache vide ?
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// L'entrée est gardée (sans la marquer servie), instance par défaut.
    #[must_use]
    pub fn contains(&self, font_id: u32, g: GlyphId, px_per_em: Fixed, subpixel: u8) -> bool {
        self.entries.contains_key(&Key {
            font: font_id,
            slot: 0,
            coords: [0; crate::var::MAX_AXES],
            glyph: g.0,
            size: px_per_em.raw(),
            subpixel,
        })
    }

    fn cost(img: &Result<Option<GlyphImage>, FontError>) -> usize {
        let bytes = img
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
            .map_or(0, GlyphImage::bytes);
        ENTRY_OVERHEAD.saturating_add(bytes)
    }

    /// Glyphe rendu au premier appel puis resservi ; les moins récemment
    /// servis sont évincés pour tenir le budget. Un échec est gardé comme
    /// une entrée (cache négatif : la même erreur, sans nouvel essai). Un
    /// glyphe de plus d'un quart du budget n'entre pas dans le cache et
    /// n'en chasse rien : il est gardé à part, seul (le dernier servi).
    ///
    /// # Errors
    /// Celles de [`rasterize`].
    pub fn glyph(
        &mut self,
        font_id: u32,
        font: &Font<'_>,
        g: GlyphId,
        px_per_em: Fixed,
        subpixel: u8,
    ) -> Result<Option<&GlyphImage>, FontError> {
        self.glyph_in(font_id, 0, font, g, px_per_em, subpixel)
    }

    /// [`GlyphCache::glyph`] pour la police de rang `slot` de la pile
    /// `font_id` (clé distincte pour chaque couple, sans saturation).
    pub(crate) fn glyph_in(
        &mut self,
        font_id: u32,
        slot: u8,
        font: &Font<'_>,
        g: GlyphId,
        px_per_em: Fixed,
        subpixel: u8,
    ) -> Result<Option<&GlyphImage>, FontError> {
        let mut coords = [0; crate::var::MAX_AXES];
        for (c, &v) in coords.iter_mut().zip(font.coords()) {
            *c = v;
        }
        let key = Key {
            font: font_id,
            slot,
            coords,
            glyph: g.0,
            size: px_per_em.raw(),
            subpixel,
        };
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        if let Some(entry) = self.entries.get_mut(&key) {
            self.order.remove(&entry.0);
            entry.0 = tick;
            self.order.insert(tick, key);
        } else if self.oversize.as_ref().is_none_or(|o| o.0 != key) {
            self.rasterized = self.rasterized.saturating_add(1);
            let img = rasterize(font, g, px_per_em, subpixel);
            let cost = Self::cost(&img);
            if cost > (self.budget / 4).max(ENTRY_OVERHEAD) {
                if let Ok(Some(img)) = img {
                    self.oversize = Some((key, img));
                }
            } else {
                while self.used.saturating_add(cost) > self.budget {
                    let Some((_, old)) = self.order.pop_first() else {
                        break;
                    };
                    if let Some((_, gone)) = self.entries.remove(&old) {
                        self.used = self.used.saturating_sub(Self::cost(&gone));
                    }
                }
                self.used = self.used.saturating_add(cost);
                self.entries.insert(key, (tick, img));
                self.order.insert(tick, key);
            }
        }
        if let Some((_, img)) = self.oversize.as_ref().filter(|o| o.0 == key) {
            return Ok(Some(img));
        }
        match self.entries.get(&key) {
            Some((_, Ok(img))) => Ok(img.as_ref()),
            Some((_, Err(e))) => Err(*e),
            // Toute entrée sans image coûte ENTRY_OVERHEAD : elle est gardée.
            None => Ok(None),
        }
    }
}
