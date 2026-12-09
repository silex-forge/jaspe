//! Paragraphe mis en page : coupure des lignes, élision, alignement,
//! positions du curseur, test de position, dessin.
//!
//! Règles de coupure (simples, pas toute l'UAX 14) :
//! - coupure obligatoire sur U+000A, U+000D (et CR LF), U+0085, U+2028 et
//!   U+2029 ;
//! - coupure permise avant un caractère qui n'est pas une espace et qui
//!   suit une espace sécable (Zs hors U+00A0, U+2007 et U+202F, ou une
//!   tabulation), un U+200B, ou un trait d'union (U+002D, U+2010, U+2013)
//!   lui-même précédé d'une lettre ou d'un chiffre ;
//! - un mot plus large que la ligne est coupé entre deux grappes ; une
//!   grappe seule plus large que la ligne y reste entière ;
//! - les espaces de fin de ligne ne comptent pas dans la largeur.

use alloc::vec::Vec;
use core::ops::Range;

use silex_geom::{Fixed, Point, Rect};
use silex_raster::{Canvas, Color};

use crate::Font;
use crate::glyph::{GlyphCache, split_subpixel};
use crate::shape::{GlyphKind, MAX_FONTS, ShapedGlyph, Style, shape, shape_bytes};
use crate::unicode::{self, CharClass};

/// Alignement des lignes (début et fin suivent le sens de lecture).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    /// Côté début.
    #[default]
    Start,
    /// Centré (au pixel entier).
    Center,
    /// Côté fin.
    End,
}

/// Contraintes de mise en page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Largeur maximale (pixels, 24.8) ; `None` : pas de retour à la ligne
    /// automatique.
    pub max_width: Option<Fixed>,
    /// Nombre maximal de lignes ; au-delà, la dernière est élidée (« … »).
    pub max_lines: Option<usize>,
    /// Alignement.
    pub align: Align,
    /// Interligne minimal (pixels, 24.8) ; la ligne grandit si la police
    /// l'exige.
    pub line_height: Fixed,
}

impl Layout {
    /// Une ligne par paragraphe dur, sans largeur maximale.
    #[must_use]
    pub const fn new(line_height_px: i32) -> Self {
        Self {
            max_width: None,
            max_lines: None,
            align: Align::Start,
            line_height: Fixed::from_int(line_height_px),
        }
    }
}

/// Ligne mise en page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Glyphes de la ligne dans [`Paragraph::glyphs`].
    pub glyphs: Range<usize>,
    /// Octets du texte portés par la ligne.
    pub text: Range<usize>,
    /// Largeur visible (espaces de fin exclues).
    pub width: Fixed,
    /// Abscisse du début de la ligne (alignement compris).
    pub x: Fixed,
    /// Haut de la ligne.
    pub top: Fixed,
    /// Ligne de base (pixel entier).
    pub baseline: Fixed,
    /// Hauteur de la ligne.
    pub height: Fixed,
    /// Arrêt du curseur après le dernier caractère : fin d'un paragraphe
    /// dur (avant son saut de ligne) ; `None` pour une ligne coupée, dont
    /// la fin est le début de la suivante.
    pub end_stop: Option<usize>,
}

/// Position du curseur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caret {
    /// Ligne.
    pub line: usize,
    /// Abscisse (pixels, 24.8).
    pub x: Fixed,
    /// Octet du texte où le curseur se pose (début de grappe).
    pub index: usize,
}

/// Paragraphe mis en forme et mis en page.
#[derive(Clone, Debug)]
pub struct Paragraph {
    glyphs: Vec<ShapedGlyph>,
    lines: Vec<Line>,
    style: Style,
    len: usize,
    width: Fixed,
    height: Fixed,
    ellipsized: bool,
}

/// Largeur d'une ligne de texte (sans coupure).
#[must_use]
pub fn measure(fonts: &[Font<'_>], text: &str, style: &Style) -> Fixed {
    sum(&shape(fonts, text, style))
}

fn sum(glyphs: &[ShapedGlyph]) -> Fixed {
    glyphs
        .iter()
        .fold(Fixed::ZERO, |a, g| a.saturating_add(g.advance))
}

/// Caractère qui commence en `at` (U+FFFD si invalide).
fn char_at(text: &[u8], at: usize) -> Option<char> {
    // Quatre octets au plus : ne pas valider tout le reste du texte.
    let rest = text.get(at..at.saturating_add(4).min(text.len()))?;
    let chunk = rest.utf8_chunks().next()?;
    Some(chunk.valid().chars().next().unwrap_or('\u{FFFD}'))
}

/// Caractère qui finit en `at`.
fn char_before(text: &[u8], at: usize) -> Option<char> {
    let start = (at.saturating_sub(4)..at)
        .rev()
        .find(|&s| text.get(s).is_some_and(|b| b & 0xC0 != 0x80))?;
    char_at(text, start).filter(|c| start + c.len_utf8() == at)
}

fn is_space(c: char) -> bool {
    c == '\t' || unicode::char_class(c) == CharClass::Space
}

fn breaking_space(c: char) -> bool {
    is_space(c) && !matches!(c, '\u{00A0}' | '\u{2007}' | '\u{202F}')
}

/// Coupure permise avant l'octet `at` ?
fn break_before(text: &[u8], at: usize) -> bool {
    let (Some(c), Some(p)) = (char_at(text, at), char_before(text, at)) else {
        return false;
    };
    if is_space(c) {
        return false;
    }
    if breaking_space(p) || p == '\u{200B}' {
        return true;
    }
    if matches!(p, '-' | '\u{2010}' | '\u{2013}') {
        return char_before(text, at - p.len_utf8()).is_some_and(char::is_alphanumeric);
    }
    false
}

/// Paragraphes durs : (début, fin du contenu, début du suivant).
fn hard_lines(text: &[u8]) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < text.len() {
        let len = match text.get(i..) {
            Some([b'\r', b'\n', ..]) => 2,
            Some([b'\n' | b'\r', ..]) => 1,
            Some([0xC2, 0x85, ..]) => 2,
            Some([0xE2, 0x80, 0xA8 | 0xA9, ..]) => 3,
            _ => 0,
        };
        if len > 0 {
            out.push((start, i, i + len));
            start = i + len;
            i += len;
        } else {
            i += 1;
        }
    }
    out.push((start, text.len(), text.len()));
    out
}

/// Découpe des glyphes d'un paragraphe dur en lignes (plages de glyphes).
fn wrap(glyphs: &[ShapedGlyph], text: &[u8], max: Option<Fixed>) -> Vec<Range<usize>> {
    let boundary = |k: usize| {
        k == 0 || glyphs.get(k).map(|g| g.cluster) != glyphs.get(k - 1).map(|g| g.cluster)
    };
    let cluster = |k: usize| glyphs.get(k).map_or(0, |g| g.cluster as usize);
    let space = |k: usize| char_at(text, cluster(k)).is_some_and(is_space);
    let adv = |k: usize| glyphs.get(k).map_or(Fixed::ZERO, |g| g.advance);
    let mut lines = Vec::new();
    let (mut start, mut k) = (0usize, 0usize);
    let mut width = Fixed::ZERO;
    let mut last_opp: Option<usize> = None;
    while k < glyphs.len() {
        if k > start && boundary(k) && break_before(text, cluster(k)) {
            last_opp = Some(k);
        }
        let with = width.saturating_add(adv(k));
        if let Some(m) = max
            && k > start
            && with > m
            && !space(k)
        {
            let at = match last_opp {
                Some(o) if o > start => Some(o),
                _ => (start + 1..=k).rev().find(|&b| boundary(b)),
            };
            if let Some(at) = at {
                lines.push(start..at);
                (start, k, width, last_opp) = (at, at, Fixed::ZERO, None);
                continue;
            }
        }
        width = with;
        k += 1;
    }
    lines.push(start..glyphs.len());
    lines
}

/// Ligne avant placement.
struct Raw {
    glyphs: Vec<ShapedGlyph>,
    text: Range<usize>,
    end_stop: Option<usize>,
}

/// Largeur visible : espaces de fin exclues.
fn visible_width(glyphs: &[ShapedGlyph], text: &[u8]) -> Fixed {
    let end = glyphs
        .iter()
        .rposition(|g| !char_at(text, g.cluster as usize).is_some_and(is_space))
        .map_or(0, |i| i + 1);
    sum(glyphs.get(..end).unwrap_or_default())
}

impl Paragraph {
    /// Met en forme et en page `text` (UTF-8 ; séquences invalides →
    /// U+FFFD) avec la pile `fonts`.
    #[must_use]
    pub fn new(fonts: &[Font<'_>], text: &[u8], style: &Style, layout: &Layout) -> Self {
        // Lignes logiques : (glyphes, plage de texte).
        let mut raw: Vec<Raw> = Vec::new();
        for (start, end, next) in hard_lines(text) {
            let seg = text.get(start..end).unwrap_or_default();
            let mut glyphs = shape_bytes(fonts, seg, style);
            for g in &mut glyphs {
                g.cluster = g
                    .cluster
                    .saturating_add(u32::try_from(start).unwrap_or(u32::MAX));
            }
            let ranges = wrap(&glyphs, text, layout.max_width);
            let count = ranges.len();
            for (n, r) in ranges.into_iter().enumerate() {
                let first = glyphs.get(r.start).map_or(start, |g| g.cluster as usize);
                let last = if n + 1 == count {
                    next
                } else {
                    glyphs.get(r.end).map_or(end, |g| g.cluster as usize)
                };
                let line_glyphs = glyphs.get(r).unwrap_or_default().to_vec();
                raw.push(Raw {
                    glyphs: line_glyphs,
                    text: first.min(last)..last,
                    end_stop: (n + 1 == count).then_some(end),
                });
            }
        }
        let mut ellipsized = false;
        if let Some(max_lines) = layout.max_lines
            && raw.len() > max_lines.max(1)
        {
            raw.truncate(max_lines.max(1));
            if let Some(last) = raw.last_mut() {
                ellipsize(fonts, style, text, &mut last.glyphs, layout.max_width);
                last.text.end = text.len();
                last.end_stop = Some(text.len());
            }
            ellipsized = true;
        }
        Self::place(raw, fonts, style, layout, text, ellipsized)
    }

    fn place(
        raw: Vec<Raw>,
        fonts: &[Font<'_>],
        style: &Style,
        layout: &Layout,
        text: &[u8],
        ellipsized: bool,
    ) -> Self {
        let (asc, desc) = fonts.first().map_or((style.size, Fixed::ZERO), |f| {
            let v = f.vmetrics();
            let scale = |u: i32| {
                let den = i64::from(f.units_per_em());
                let n = i64::from(u) * i64::from(style.size.raw());
                Fixed::from_raw(i32::try_from(n.div_euclid(den)).unwrap_or(0))
            };
            (scale(v.ascender), scale(-v.descender))
        });
        let natural = Fixed::from_int(asc.saturating_add(desc).ceil());
        let height = layout.line_height.max(natural);
        let widths: Vec<Fixed> = raw.iter().map(|r| visible_width(&r.glyphs, text)).collect();
        let avail = layout
            .max_width
            .unwrap_or_else(|| widths.iter().copied().max().unwrap_or(Fixed::ZERO));
        let mut glyphs = Vec::new();
        let mut lines = Vec::with_capacity(raw.len());
        let mut top = Fixed::ZERO;
        for (r, width) in raw.into_iter().zip(widths) {
            let free = avail.saturating_sub(width).max(Fixed::ZERO);
            let x = match layout.align {
                Align::Start => Fixed::ZERO,
                Align::Center => Fixed::from_int(free.raw() / 512),
                Align::End => free,
            };
            // Ligne de base au pixel entier, texte centré dans la ligne.
            let inner = height.saturating_sub(asc.saturating_add(desc));
            let base = top
                .saturating_add(Fixed::from_raw(inner.raw() / 2))
                .saturating_add(asc);
            let baseline = Fixed::from_int((base.raw() + 128) >> 8);
            let from = glyphs.len();
            glyphs.extend(r.glyphs);
            lines.push(Line {
                glyphs: from..glyphs.len(),
                text: r.text,
                width,
                x,
                top,
                baseline,
                height,
                end_stop: r.end_stop,
            });
            top = top.saturating_add(height);
        }
        let width = lines.iter().map(|l| l.width).max().unwrap_or(Fixed::ZERO);
        Self {
            glyphs,
            lines,
            style: *style,
            len: text.len(),
            width,
            height: top,
            ellipsized,
        }
    }

    /// Glyphes, ligne après ligne.
    #[must_use]
    pub fn glyphs(&self) -> &[ShapedGlyph] {
        &self.glyphs
    }

    /// Lignes.
    #[must_use]
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// Largeur de la plus longue ligne.
    #[must_use]
    pub const fn width(&self) -> Fixed {
        self.width
    }

    /// Hauteur totale.
    #[must_use]
    pub const fn height(&self) -> Fixed {
        self.height
    }

    /// Le texte a-t-il été élidé ?
    #[must_use]
    pub const fn is_ellipsized(&self) -> bool {
        self.ellipsized
    }

    /// Arrêts du curseur d'une ligne : (octet, abscisse) croissants.
    fn stops(&self, n: usize) -> Vec<(usize, Fixed)> {
        let Some(line) = self.lines.get(n) else {
            return Vec::new();
        };
        let glyphs = self.glyphs.get(line.glyphs.clone()).unwrap_or_default();
        let mut out: Vec<(usize, Fixed)> = Vec::with_capacity(glyphs.len() + 1);
        let mut x = line.x;
        for g in glyphs {
            let c = g.cluster as usize;
            if out.last().is_none_or(|s| s.0 < c) {
                out.push((c, x));
            }
            x = x.saturating_add(g.advance);
        }
        if let Some(e) = line.end_stop
            && out.last().is_none_or(|s| s.0 < e)
        {
            out.push((e, x));
        }
        if out.is_empty() {
            out.push((line.text.start, line.x));
        }
        out
    }

    /// Position du curseur avant l'octet `index` (ramené au début de sa
    /// grappe ; au-delà du texte : la fin).
    #[must_use]
    pub fn caret(&self, index: usize) -> Caret {
        let index = index.min(self.len);
        let n = self
            .lines
            .iter()
            .rposition(|l| l.text.start <= index)
            .unwrap_or(0);
        let stops = self.stops(n);
        let (idx, x) = stops
            .iter()
            .rev()
            .find(|&&(c, _)| c <= index)
            .or(stops.first())
            .copied()
            .unwrap_or((0, Fixed::ZERO));
        Caret {
            line: n,
            x,
            index: idx,
        }
    }

    /// Octet du texte le plus proche du point (`x`, `y`) relatif au coin
    /// haut gauche du paragraphe.
    #[must_use]
    pub fn hit(&self, x: Fixed, y: Fixed) -> usize {
        let n = self
            .lines
            .iter()
            .position(|l| y < l.top.saturating_add(l.height))
            .unwrap_or(self.lines.len().saturating_sub(1));
        let stops = self.stops(n);
        let mut best = stops.first().map_or(0, |s| s.0);
        for w in stops.windows(2) {
            if let [(_, xa), (cb, xb)] = *w
                && x >= Fixed::from_raw(xa.raw() / 2 + xb.raw() / 2)
            {
                best = cb;
            }
        }
        best
    }

    /// Dessine le paragraphe, coin haut gauche en `origin`. Les glyphes
    /// passent par `cache` sous l'identifiant `cache_id × MAX_FONTS +
    /// index de la police` ; un glyphe manquant est un cadre de 1 px en
    /// `missing`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        fonts: &[Font<'_>],
        cache: &mut GlyphCache,
        cache_id: u32,
        canvas: &mut Canvas<'_>,
        origin: Point,
        color: Color,
        missing: Color,
    ) {
        let base_x = i64::from(origin.x) * 256;
        for line in &self.lines {
            let mut pen = base_x + i64::from(line.x.raw());
            let y = origin.y.saturating_add(line.baseline.floor());
            for g in self.glyphs.get(line.glyphs.clone()).unwrap_or_default() {
                let gx = pen + i64::from(g.x_offset.raw());
                let fx = Fixed::from_raw(i32::try_from(gx).unwrap_or(0));
                let gy = y.saturating_add((g.y_offset.raw() + 128) >> 8);
                match g.kind {
                    GlyphKind::Glyph(id) => {
                        let (px, sub) = split_subpixel(fx);
                        let Some(font) = fonts.get(usize::from(g.font)) else {
                            continue;
                        };
                        let key = cache_id
                            .saturating_mul(u32::try_from(MAX_FONTS).unwrap_or(u32::MAX))
                            .saturating_add(u32::from(g.font));
                        if let Ok(Some(img)) = cache.glyph(key, font, id, self.style.size, sub) {
                            img.draw(canvas, Point::new(px, gy), color);
                        }
                    }
                    GlyphKind::Missing(_) => {
                        self.missing_box(canvas, fx, gy, g.advance, missing);
                    }
                    GlyphKind::Blank => {}
                }
                pen += i64::from(g.advance.raw());
            }
        }
    }

    /// Cadre de 1 px d'un glyphe manquant : la chasse moins un pixel de
    /// chaque côté, de la ligne de base à 0,7 em au-dessus.
    fn missing_box(
        &self,
        canvas: &mut Canvas<'_>,
        x: Fixed,
        baseline: i32,
        adv: Fixed,
        color: Color,
    ) {
        let px = |v: Fixed| (v.raw() + 128) >> 8;
        let x0 = px(x).saturating_add(1);
        let x1 = px(x.saturating_add(adv)).saturating_sub(1);
        let y1 = baseline;
        let y0 = baseline.saturating_sub((self.style.size.raw() * 7 / 10 + 128) >> 8);
        if x1 - x0 < 2 || y1 - y0 < 2 {
            return;
        }
        for r in [
            Rect::from_ltrb(x0, y0, x1, y0 + 1),
            Rect::from_ltrb(x0, y1 - 1, x1, y1),
            Rect::from_ltrb(x0, y0, x0 + 1, y1),
            Rect::from_ltrb(x1 - 1, y0, x1, y1),
        ] {
            canvas.fill_rect(r, color);
        }
    }
}

/// Élide la ligne : grappes retirées par la fin (espaces de fin
/// comprises) jusqu'à ce que la ligne et « … » tiennent dans `max`.
fn ellipsize(
    fonts: &[Font<'_>],
    style: &Style,
    text: &[u8],
    glyphs: &mut Vec<ShapedGlyph>,
    max: Option<Fixed>,
) {
    let mut dots = shape(fonts, "\u{2026}", style);
    if dots.iter().any(|g| matches!(g.kind, GlyphKind::Missing(_))) {
        dots = shape(fonts, "...", style);
    }
    let dots_w = sum(&dots);
    let fits =
        |g: &[ShapedGlyph]| max.is_none_or(|m| visible_width(g, text).saturating_add(dots_w) <= m);
    loop {
        // Espaces de fin retirées d'abord : « mot… » et non « mot … ».
        while glyphs
            .last()
            .is_some_and(|g| char_at(text, g.cluster as usize).is_some_and(is_space))
        {
            glyphs.pop();
        }
        if glyphs.is_empty() || fits(glyphs) {
            break;
        }
        let last = glyphs.last().map_or(0, |g| g.cluster);
        while glyphs.last().is_some_and(|g| g.cluster == last) {
            glyphs.pop();
        }
    }
    let at = glyphs.last().map_or(0, |g| {
        let c = g.cluster as usize;
        c + char_at(text, c).map_or(1, char::len_utf8)
    });
    let at = u32::try_from(at).unwrap_or(u32::MAX);
    glyphs.extend(dots.into_iter().map(|g| ShapedGlyph { cluster: at, ..g }));
}
