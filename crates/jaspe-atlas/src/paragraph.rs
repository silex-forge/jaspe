//! Paragraphe mis en page avec l'atlas : portage, pour un seul niveau de
//! sens, de `jaspe_text::paragraph` (mêmes fonctions, mêmes noms, mêmes
//! résultats sur le jeu de caractères de l'atlas).

use alloc::vec::Vec;
use core::ops::Range;

use jaspe_geom::{Exhausted, Fixed, Point, Rect, Work};
use jaspe_raster::{Canvas, Color};

use crate::{Atlas, Face, MAX_PX_PER_EM};

/// Interligne maximal (px), celui du moteur.
const MAX_LINE_HEIGHT: i32 = 8 * MAX_PX_PER_EM as i32;

/// Contraintes de mise en page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Largeur maximale (px, 24.8) ; `None` : pas de retour à la ligne
    /// automatique.
    pub max_width: Option<Fixed>,
    /// Lignes au plus ; au-delà, la dernière est élidée (« … »).
    pub max_lines: Option<usize>,
    /// Sens de base droite-à-gauche (alignement au début à droite ; l'ordre
    /// des glyphes reste l'ordre logique).
    pub rtl: bool,
    /// Interligne minimal (px, 24.8) ; la ligne grandit si la police
    /// l'exige.
    pub line_height: Fixed,
}

/// Nature d'un glyphe posé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphKind {
    /// Glyphe de l'atlas (indice).
    Glyph(u16),
    /// Caractère hors de l'atlas : cadre du glyphe manquant.
    Missing,
    /// Avance sans dessin (contrôle, format, espace fine).
    Blank,
}

/// Glyphe posé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph {
    /// Nature.
    pub kind: GlyphKind,
    /// Octet du texte où commence son caractère.
    pub cluster: u32,
    /// Avance (px, 24.8), crénage compris.
    pub advance: Fixed,
}

/// Ligne mise en page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Glyphes de la ligne dans [`Paragraph::glyphs`].
    pub glyphs: Range<usize>,
    /// Largeur visible (espaces de fin exclues).
    pub width: Fixed,
    /// Abscisse du bord gauche de la partie visible (alignement compris).
    pub x: Fixed,
    /// Abscisse du premier glyphe.
    pub pen: Fixed,
    /// Haut de la ligne.
    pub top: Fixed,
    /// Ligne de base (pixel entier).
    pub baseline: Fixed,
    /// Hauteur.
    pub height: Fixed,
}

/// Paragraphe mis en forme et en page avec une face de l'atlas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paragraph {
    glyphs: Vec<Glyph>,
    lines: Vec<Line>,
    face: usize,
    size: Fixed,
    width: Fixed,
    height: Fixed,
    rtl: bool,
}

impl Paragraph {
    /// Efface la mise en forme (glyphes, lignes) : elle porte l'ordre des
    /// glyphes d'un texte, donc d'un secret montré.
    pub fn scrub(&mut self) {
        jaspe_wipe::wipe_pod(&mut self.glyphs);
        self.lines.clear();
    }
}

fn char_at(text: &[u8], at: usize) -> Option<char> {
    let rest = text.get(at..at.saturating_add(4).min(text.len()))?;
    let chunk = rest.utf8_chunks().next()?;
    Some(chunk.valid().chars().next().unwrap_or('\u{FFFD}'))
}

fn char_before(text: &[u8], at: usize) -> Option<char> {
    let start = (at.saturating_sub(4)..at)
        .rev()
        .find(|&s| text.get(s).is_some_and(|b| b & 0xC0 != 0x80))?;
    char_at(text, start).filter(|c| start.saturating_add(c.len_utf8()) == at)
}

/// Espace (Zs) ou tabulation, comme le moteur.
fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t' | ' ' | '\u{00A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}'
    )
}

fn breaking_space(c: char) -> bool {
    is_space(c) && !matches!(c, '\u{00A0}' | '\u{2007}' | '\u{202F}')
}

/// Lettre ou chiffre, exact jusqu'à U+017F (le jeu de l'atlas et le latin
/// étendu A) ; au-delà, faux (la coupure après un trait d'union ne suit
/// alors qu'un caractère de cette plage).
fn alnum(c: char) -> bool {
    matches!(
        c,
        '0'..='9'
            | 'A'..='Z'
            | 'a'..='z'
            | '\u{AA}'
            | '\u{B2}'
            | '\u{B3}'
            | '\u{B5}'
            | '\u{B9}'
            | '\u{BA}'
            | '\u{BC}'..='\u{BE}'
            | '\u{C0}'..='\u{D6}'
            | '\u{D8}'..='\u{F6}'
            | '\u{F8}'..='\u{17F}'
    )
}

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
        return char_before(text, at.saturating_sub(p.len_utf8())).is_some_and(alnum);
    }
    false
}

fn hard_lines(text: &[u8]) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < text.len() {
        let len = match text.get(i..) {
            Some([b'\r', b'\n', ..]) => 2,
            Some([b'\n' | b'\r' | 0x1C..=0x1E, ..]) => 1,
            Some([0xC2, 0x85, ..]) => 2,
            Some([0xE2, 0x80, 0xA9, ..]) => 3,
            _ => 0,
        };
        if len > 0 {
            out.push((start, i, i.saturating_add(len)));
            start = i.saturating_add(len);
            i = start;
        } else {
            i = i.saturating_add(1);
        }
    }
    out.push((start, text.len(), text.len()));
    out
}

fn sum(glyphs: &[Glyph]) -> Fixed {
    glyphs
        .iter()
        .fold(Fixed::ZERO, |a, g| a.saturating_add(g.advance))
}

fn visible_width(glyphs: &[Glyph], text: &[u8]) -> Fixed {
    let end = glyphs
        .iter()
        .rposition(|g| !char_at(text, g.cluster as usize).is_some_and(is_space))
        .map_or(0, |i| i.saturating_add(1));
    sum(glyphs.get(..end).unwrap_or_default())
}

/// Correspondance d'un caractère.
#[derive(Clone, Copy)]
enum Mapped {
    Glyph(usize),
    Blank(u16),
    Missing,
}

/// Met en forme `seg` (octets `base..` du texte) : un glyphe par
/// caractère, crénage entre glyphes consécutifs de l'atlas.
fn shape(
    atlas: &Atlas<'_>,
    face: &Face<'_>,
    seg: &[u8],
    base: usize,
    work: &mut Work,
    out: &mut Vec<Glyph>,
) {
    let size = Fixed::from_int(i32::from(face.size));
    let Some(w) = atlas.weights.get(face.weight) else {
        return;
    };
    work.spend(seg.len());
    let mut chars: Vec<(Mapped, usize)> = Vec::new();
    let mut at = 0usize;
    for chunk in seg.utf8_chunks() {
        for (i, c) in chunk.valid().char_indices() {
            let m = match atlas.glyph(c) {
                Some(g) => Mapped::Glyph(g),
                None => match c {
                    '\u{2011}' => atlas.glyph('-').map_or(Mapped::Missing, Mapped::Glyph),
                    '\u{00A0}' => atlas.glyph(' ').map_or(Mapped::Missing, Mapped::Glyph),
                    _ => atlas.blank(c).map_or(Mapped::Missing, Mapped::Blank),
                },
            };
            chars.push((m, at.saturating_add(i)));
        }
        at = at.saturating_add(chunk.valid().len());
        if !chunk.invalid().is_empty() {
            let m = atlas
                .glyph('\u{FFFD}')
                .map_or(Mapped::Missing, Mapped::Glyph);
            chars.push((m, at));
            at = at.saturating_add(chunk.invalid().len());
        }
    }
    for (k, &(m, off)) in chars.iter().enumerate() {
        work.spend(1);
        let cluster = u32::try_from(base.saturating_add(off)).unwrap_or(u32::MAX);
        let (kind, units) = match m {
            Mapped::Glyph(g) => {
                let mut u = i64::from(w.advances.get(g).copied().unwrap_or(0));
                if let Some(&(Mapped::Glyph(next), _)) = chars.get(k.saturating_add(1)) {
                    u = u.saturating_add(i64::from(Atlas::kerning(w, g, next)));
                }
                (GlyphKind::Glyph(u16::try_from(g).unwrap_or(u16::MAX)), u)
            }
            Mapped::Blank(units) => (GlyphKind::Blank, i64::from(units)),
            Mapped::Missing => (GlyphKind::Missing, i64::from(w.missing_advance)),
        };
        out.push(Glyph {
            kind,
            cluster,
            advance: atlas.scale(units, size),
        });
    }
}

/// Lignes d'un paragraphe dur : (plage de glyphes, octet d'un séparateur
/// U+2028 qui la finit).
fn wrap(
    glyphs: &[Glyph],
    text: &[u8],
    max: Option<Fixed>,
    work: &mut Work,
) -> Vec<(Range<usize>, Option<usize>)> {
    let cluster = |k: usize| glyphs.get(k).map_or(0, |g| g.cluster as usize);
    let space = |k: usize| char_at(text, cluster(k)).is_some_and(is_space);
    let adv = |k: usize| glyphs.get(k).map_or(Fixed::ZERO, |g| g.advance);
    let mut lines = Vec::new();
    let (mut start, mut k) = (0usize, 0usize);
    let mut width = Fixed::ZERO;
    let mut last_opp: Option<usize> = None;
    let mut last_boundary: Option<usize> = None;
    while k < glyphs.len() {
        work.spend(1);
        if char_at(text, cluster(k)) == Some('\u{2028}') {
            lines.push((start..k, Some(cluster(k))));
            let next = k.saturating_add(1);
            (start, k, width, last_opp, last_boundary) = (next, next, Fixed::ZERO, None, None);
            continue;
        }
        if k > start {
            last_boundary = Some(k);
            if break_before(text, cluster(k)) {
                last_opp = Some(k);
            }
        }
        let with = width.saturating_add(adv(k));
        if let Some(m) = max
            && k > start
            && with > m
            && !space(k)
        {
            let at = match last_opp {
                Some(o) if o > start => Some(o),
                _ => last_boundary.filter(|&b| b > start),
            };
            if let Some(at) = at {
                lines.push((start..at, None));
                (start, k, width, last_opp, last_boundary) = (at, at, Fixed::ZERO, None, None);
                continue;
            }
        }
        width = with;
        k = k.saturating_add(1);
    }
    lines.push((start..glyphs.len(), None));
    lines
}

/// Élide la ligne : caractères retirés par la fin (espaces de fin
/// comprises) jusqu'à ce que la ligne et « … » tiennent dans `max`.
fn ellipsize(
    atlas: &Atlas<'_>,
    face: &Face<'_>,
    text: &[u8],
    glyphs: &mut Vec<Glyph>,
    max: Option<Fixed>,
    work: &mut Work,
) {
    let mut dots = Vec::new();
    shape(atlas, face, "\u{2026}".as_bytes(), 0, work, &mut dots);
    if dots.iter().any(|g| g.kind == GlyphKind::Missing) {
        dots.clear();
        shape(atlas, face, b"...", 0, work, &mut dots);
    }
    let dots_w = sum(&dots);
    let mut width = sum(glyphs);
    work.spend(glyphs.len());
    let mut pop = |glyphs: &mut Vec<Glyph>, width: &mut Fixed| {
        work.spend(1);
        if let Some(g) = glyphs.pop() {
            *width = width.saturating_sub(g.advance);
        }
    };
    loop {
        while glyphs
            .last()
            .is_some_and(|g| char_at(text, g.cluster as usize).is_some_and(is_space))
        {
            pop(glyphs, &mut width);
        }
        if glyphs.is_empty() || max.is_none_or(|m| width.saturating_add(dots_w) <= m) {
            break;
        }
        pop(glyphs, &mut width);
    }
    let at = glyphs.last().map_or(0, |g| {
        let c = g.cluster as usize;
        c.saturating_add(char_at(text, c).map_or(1, char::len_utf8))
    });
    let at = u32::try_from(at).unwrap_or(u32::MAX);
    glyphs.extend(dots.into_iter().map(|g| Glyph { cluster: at, ..g }));
}

impl Paragraph {
    /// Met en forme et en page `text` (UTF-8 ; séquences invalides →
    /// U+FFFD) avec la face `face` de `atlas`.
    ///
    /// # Errors
    /// [`Exhausted`] si le budget `work` est dépassé ; un paragraphe vide
    /// (aucune ligne) si la face n'existe pas.
    pub fn new(
        atlas: &Atlas<'_>,
        face: usize,
        text: &[u8],
        layout: &Layout,
        work: &mut Work,
    ) -> Result<Self, Exhausted> {
        let Some(f) = atlas.faces.get(face) else {
            return Ok(Self {
                glyphs: Vec::new(),
                lines: Vec::new(),
                face,
                size: Fixed::ZERO,
                width: Fixed::ZERO,
                height: Fixed::ZERO,
                rtl: layout.rtl,
            });
        };
        let line_height = layout
            .line_height
            .max(Fixed::ZERO)
            .min(Fixed::from_int(MAX_LINE_HEIGHT));
        let enough = layout.max_lines.map(|m| m.max(1).saturating_add(1));
        work.spend(text.len());
        let mut raw: Vec<Vec<Glyph>> = Vec::new();
        let mut hard = Vec::new();
        for (start, end, _) in hard_lines(text) {
            if enough.is_some_and(|e| raw.len() >= e) {
                break;
            }
            hard.clear();
            shape(
                atlas,
                f,
                text.get(start..end).unwrap_or_default(),
                start,
                work,
                &mut hard,
            );
            for (r, _) in wrap(&hard, text, layout.max_width, work) {
                if enough.is_some_and(|e| raw.len() >= e) {
                    break;
                }
                work.spend(r.len());
                raw.push(hard.get(r).unwrap_or_default().to_vec());
            }
        }
        if let Some(max_lines) = layout.max_lines
            && raw.len() > max_lines.max(1)
        {
            raw.truncate(max_lines.max(1));
            if let Some(last) = raw.last_mut() {
                ellipsize(atlas, f, text, last, layout.max_width, work);
            }
        }
        let p = Self::place(atlas, f, face, raw, layout, line_height, text, work);
        work.check().map(|()| p)
    }

    #[allow(clippy::too_many_arguments)]
    fn place(
        atlas: &Atlas<'_>,
        f: &Face<'_>,
        face: usize,
        raw: Vec<Vec<Glyph>>,
        layout: &Layout,
        line_height: Fixed,
        text: &[u8],
        work: &mut Work,
    ) -> Self {
        let size = Fixed::from_int(i32::from(f.size));
        let scale = |u: i32| {
            let den = i64::from(atlas.upem.max(1));
            let n = i64::from(u).saturating_mul(i64::from(size.raw()));
            Fixed::from_raw(i32::try_from(n.div_euclid(den)).unwrap_or(0))
        };
        let (asc, desc) = (
            scale(atlas.ascender),
            scale(atlas.descender.saturating_neg()),
        );
        let natural = Fixed::from_int(asc.saturating_add(desc).ceil());
        let height = line_height.max(natural);
        let widths: Vec<Fixed> = raw.iter().map(|g| visible_width(g, text)).collect();
        let avail = layout
            .max_width
            .unwrap_or_else(|| widths.iter().copied().max().unwrap_or(Fixed::ZERO));
        let mut glyphs = Vec::new();
        let mut lines = Vec::with_capacity(raw.len());
        let mut top = Fixed::ZERO;
        for (g, width) in raw.into_iter().zip(widths) {
            let free = avail.saturating_sub(width).max(Fixed::ZERO);
            let x = if layout.rtl { free } else { Fixed::ZERO };
            let inner = height.saturating_sub(asc.saturating_add(desc));
            let base = top
                .saturating_add(Fixed::from_raw(inner.raw() / 2))
                .saturating_add(asc);
            let from = glyphs.len();
            work.spend(g.len());
            glyphs.extend(g);
            lines.push(Line {
                glyphs: from..glyphs.len(),
                width,
                x,
                pen: x,
                top,
                baseline: Fixed::from_int(base.round()),
                height,
            });
            top = top.saturating_add(height);
        }
        let width = lines.iter().map(|l| l.width).max().unwrap_or(Fixed::ZERO);
        Self {
            glyphs,
            lines,
            face,
            size,
            width,
            height: top,
            rtl: layout.rtl,
        }
    }

    /// Glyphes, ligne après ligne.
    #[must_use]
    pub fn glyphs(&self) -> &[Glyph] {
        &self.glyphs
    }

    /// Lignes.
    #[must_use]
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// Largeur (la plus large ligne visible).
    #[must_use]
    pub const fn width(&self) -> Fixed {
        self.width
    }

    /// Hauteur (somme des lignes).
    #[must_use]
    pub const fn height(&self) -> Fixed {
        self.height
    }

    /// Mis en page de droite à gauche ([`Layout::rtl`]) ?
    #[must_use]
    pub const fn rtl(&self) -> bool {
        self.rtl
    }

    /// Indice de la face.
    #[must_use]
    pub const fn face(&self) -> usize {
        self.face
    }

    /// Parcourt les glyphes posés : (glyphe, pixel de son origine, abscisse
    /// 24.8 exacte de l'origine), coin haut gauche du paragraphe en
    /// `origin`. Le pixel est celui du moteur pour un glyphe qu'il pose à
    /// la position 0 sous le pixel, le plus proche sinon.
    fn placed(&self, origin: Point, mut f: impl FnMut(&Glyph, Point, Fixed)) {
        let base_x = i64::from(origin.x).saturating_mul(256);
        for line in &self.lines {
            let mut pen = base_x.saturating_add(i64::from(line.pen.raw()));
            let y = origin.y.saturating_add(line.baseline.floor());
            for g in self.glyphs.get(line.glyphs.clone()).unwrap_or_default() {
                if let Ok(fx) = i32::try_from(pen).map(Fixed::from_raw) {
                    // Quarts de pixel du moteur, arrondis au pixel.
                    let q = i64::from(fx.raw()).saturating_add(32) >> 6;
                    let px = i32::try_from(q.saturating_add(2) >> 2).unwrap_or(i32::MAX);
                    f(g, Point::new(px, y), fx);
                }
                pen = pen.saturating_add(i64::from(g.advance.raw()));
            }
        }
    }

    /// Cadre du glyphe manquant (celui du moteur) : la chasse moins un
    /// pixel de chaque côté, de la ligne de base à 0,7 em au-dessus ;
    /// `None` s'il est trop petit pour être dessiné.
    fn missing_box(&self, x: Fixed, baseline: i32, adv: Fixed) -> Option<Rect> {
        let x0 = x.round().saturating_add(1);
        let x1 = x.saturating_add(adv).round().saturating_sub(1);
        let tall = i64::from(self.size.raw()).saturating_mul(7) / 10;
        let tall = Fixed::from_raw(i32::try_from(tall).unwrap_or(i32::MAX));
        let y0 = baseline.saturating_sub(tall.round());
        (x1.saturating_sub(x0) >= 2 && baseline.saturating_sub(y0) >= 2)
            .then(|| Rect::from_ltrb(x0, y0, x1, baseline))
    }

    /// Dessine le paragraphe, coin haut gauche en `origin`, glyphes en
    /// `color`, glyphes manquants en cadres de 1 px de `missing`.
    pub fn draw(
        &self,
        atlas: &Atlas<'_>,
        canvas: &mut Canvas<'_>,
        origin: Point,
        color: Color,
        missing: Color,
    ) {
        let Some(face) = atlas.faces.get(self.face) else {
            return;
        };
        self.placed(origin, |g, at, fx| match g.kind {
            GlyphKind::Glyph(i) => Atlas::draw_glyph(face, usize::from(i), at, canvas, color),
            GlyphKind::Missing => {
                if let Some(r) = self.missing_box(fx, at.y, g.advance) {
                    for e in [
                        Rect::from_ltrb(r.x0(), r.y0(), r.x1(), r.y0().saturating_add(1)),
                        Rect::from_ltrb(r.x0(), r.y1().saturating_sub(1), r.x1(), r.y1()),
                        Rect::from_ltrb(r.x0(), r.y0(), r.x0().saturating_add(1), r.y1()),
                        Rect::from_ltrb(r.x1().saturating_sub(1), r.y0(), r.x1(), r.y1()),
                    ] {
                        canvas.fill_rect(e, missing);
                    }
                }
            }
            GlyphKind::Blank => {}
        });
    }

    /// Encre exacte, relative au coin haut gauche : union des masques posés
    /// et des cadres des glyphes manquants.
    #[must_use]
    pub fn ink(&self, atlas: &Atlas<'_>) -> Rect {
        let Some(face) = atlas.faces.get(self.face) else {
            return Rect::EMPTY;
        };
        let mut ink = Rect::EMPTY;
        self.placed(Point::ORIGIN, |g, at, fx| {
            let r = match g.kind {
                GlyphKind::Glyph(i) => Atlas::glyph_box(face, usize::from(i), at),
                GlyphKind::Missing => self.missing_box(fx, at.y, g.advance).unwrap_or(Rect::EMPTY),
                GlyphKind::Blank => Rect::EMPTY,
            };
            ink = ink.union(&r);
        });
        ink
    }
}
