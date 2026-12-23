//! Paragraphe mis en page : coupure des lignes, élision, alignement,
//! positions du curseur, test de position, dessin.
//!
//! Règles de coupure (simples, pas toute l'UAX 14) :
//! - paragraphe dur (et paragraphe bidirectionnel) à chaque séparateur de
//!   classe B : U+000A, U+000D (et CR LF), U+001C à U+001E, U+0085 et
//!   U+2029 ; U+2028 (classe WS) coupe la ligne sans ouvrir de
//!   paragraphe ;
//! - coupure permise avant un caractère qui n'est pas une espace et qui
//!   suit une espace sécable (Zs hors U+00A0, U+2007 et U+202F, ou une
//!   tabulation), un U+200B, ou un trait d'union (U+002D, U+2010, U+2013)
//!   lui-même précédé d'une lettre ou d'un chiffre ;
//! - un mot plus large que la ligne est coupé entre deux grappes ; une
//!   grappe seule plus large que la ligne y reste entière ;
//! - les espaces de fin de ligne ne comptent pas dans la largeur.
//!
//! Bidirectionnel (UAX #9, `bidi.rs`) : chaque paragraphe dur est résolu
//! avec la direction de [`Layout::direction`] ; le texte est mis en forme
//! par suite de niveau (caractères miroirs aux niveaux impairs), coupé en
//! lignes dans l'ordre logique, puis chaque ligne est réordonnée par
//! grappes (L1, L2) : [`Paragraph::glyphs`] est dans l'ordre visuel. Le
//! curseur se pose sur le bord d'attaque de la grappe (à gauche en
//! gauche-à-droite, à droite en droite-à-gauche) ; la fin d'une ligne est
//! au bout de la ligne dans le sens du paragraphe ; une sélection logique
//! donne une plage visuelle par morceau contigu ([`Paragraph::selection`]).

// Positions et tailles viennent d'appelants et de polices non fiables : toute
// opération arithmétique est vérifiée, saturée ou prouvée sans débordement.
#![deny(clippy::arithmetic_side_effects)]

use alloc::vec::Vec;
use core::ops::Range;

use jaspe_geom::{Fixed, Point, Rect};
use jaspe_raster::{Canvas, Color};

use crate::Font;
use crate::bidi::{self, BidiParagraph, Direction};
use crate::glyph::{GlyphCache, MAX_PX_PER_EM, split_subpixel};
use crate::shape::{FontCache, GlyphKind, ShapeCache, ShapedGlyph, Style, shape, shape_cached};
use crate::unicode::{self, CharClass};
use crate::{Exhausted, Work};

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

/// Interligne maximal (pixels) : au-delà, [`Layout::line_height`] est
/// ramené à cette valeur (de même, [`Style::size`] est ramenée à
/// 0..=[`MAX_PX_PER_EM`] px).
pub const MAX_LINE_HEIGHT: i32 = 8 * MAX_PX_PER_EM;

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
    /// Direction de base des paragraphes (automatique par défaut : le
    /// premier caractère fort décide).
    pub direction: Direction,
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
            direction: Direction::Auto,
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
    /// Abscisse du bord gauche de la partie visible (alignement compris).
    pub x: Fixed,
    /// Abscisse où se dessine le premier glyphe visuel : `x`, ou moins en
    /// droite-à-gauche, où les espaces de fin sont à gauche.
    pub pen: Fixed,
    /// Niveau bidirectionnel du paragraphe (pair : gauche-à-droite).
    pub level: u8,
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

/// Flèche de déplacement visuel du curseur ([`Paragraph::move_visual`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    /// Vers la gauche de l'écran.
    Left,
    /// Vers la droite de l'écran.
    Right,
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

/// Morceau de sélection sur une ligne, de `x0` à `x1` (pixels, 24.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Highlight {
    /// Ligne.
    pub line: usize,
    /// Bord gauche.
    pub x0: Fixed,
    /// Bord droit.
    pub x1: Fixed,
}

/// Grappe placée sur une ligne : octet, bords, niveau impair.
struct Cell {
    index: usize,
    x0: Fixed,
    x1: Fixed,
    odd: bool,
}

/// Paragraphe mis en forme et mis en page.
#[derive(Clone, Debug)]
pub struct Paragraph {
    glyphs: Vec<ShapedGlyph>,
    /// Niveau bidirectionnel de chaque glyphe (après L1).
    levels: Vec<u8>,
    lines: Vec<Line>,
    style: Style,
    len: usize,
    width: Fixed,
    height: Fixed,
    ellipsized: bool,
    /// Empreinte de la pile de polices de la mise en forme.
    fonts: u64,
}

impl Paragraph {
    /// Efface la mise en forme (glyphes, niveaux, lignes) : elle porte l'ordre
    /// des glyphes d'un texte, donc d'un secret montré.
    pub fn scrub(&mut self) {
        jaspe_wipe::wipe_pod(&mut self.glyphs);
        jaspe_wipe::wipe_pod(&mut self.levels);
        self.lines.clear();
    }
}

/// [`Paragraph::draw`] a reçu une autre pile de polices que celle de sa
/// mise en forme : rien n'est dessiné.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontsMismatch;

impl core::fmt::Display for FontsMismatch {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("pile de polices différente de celle de la mise en forme")
    }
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
    char_at(text, start).filter(|c| start.saturating_add(c.len_utf8()) == at)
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
        return char_before(text, at.saturating_sub(p.len_utf8()))
            .is_some_and(char::is_alphanumeric);
    }
    false
}

/// Paragraphes durs, coupés sur les séparateurs de paragraphe (classe
/// bidirectionnelle B : U+000A, U+000D et CR LF, U+001C à U+001E, U+0085,
/// U+2029) : (début, fin du contenu, début du suivant). U+2028 (classe WS)
/// coupe la ligne sans ouvrir de paragraphe (`wrap`).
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

/// Découpe des glyphes d'un paragraphe en lignes : (plage de glyphes,
/// octet d'un séparateur de ligne U+2028 qui la finit). Un glyphe est
/// regardé au plus deux fois (une ligne coupée reprend à sa coupure, qui
/// suit la dernière occasion ou frontière de grappe vue) : un pas de
/// `work` par regard. Une grappe plus large que la ligne y reste entière.
fn wrap(
    glyphs: &[ShapedGlyph],
    text: &[u8],
    max: Option<Fixed>,
    work: &mut Work,
) -> Vec<(Range<usize>, Option<usize>)> {
    let boundary = |k: usize| {
        k == 0
            || glyphs.get(k).map(|g| g.cluster)
                != glyphs.get(k.saturating_sub(1)).map(|g| g.cluster)
    };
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
        if boundary(k) && char_at(text, cluster(k)) == Some('\u{2028}') {
            // Séparateur de ligne : coupure obligatoire, glyphe écarté.
            lines.push((start..k, Some(cluster(k))));
            let mut next = k.saturating_add(1);
            while next < glyphs.len() && !boundary(next) {
                next = next.saturating_add(1);
            }
            (start, k, width, last_opp, last_boundary) = (next, next, Fixed::ZERO, None, None);
            continue;
        }
        if k > start && boundary(k) {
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

/// Ligne avant placement, glyphes dans l'ordre logique.
struct Raw {
    glyphs: Vec<ShapedGlyph>,
    levels: Vec<u8>,
    level: u8,
    text: Range<usize>,
    end_stop: Option<usize>,
}

/// Caractères d'un texte UTF-8 et leur octet (U+FFFD par séquence
/// invalide, comme la mise en forme).
fn decode(text: &[u8]) -> Vec<(char, usize)> {
    let mut out = Vec::new();
    let mut at = 0usize;
    for chunk in text.utf8_chunks() {
        out.extend(
            chunk
                .valid()
                .char_indices()
                .map(|(i, c)| (c, at.saturating_add(i))),
        );
        at = at.saturating_add(chunk.valid().len());
        if !chunk.invalid().is_empty() {
            out.push(('\u{FFFD}', at));
            at = at.saturating_add(chunk.invalid().len());
        }
    }
    out
}

/// Met en forme `seg` par suites de niveau ; aux niveaux impairs, les
/// caractères qui ont un miroir de même longueur sont remplacés (L4).
fn shape_levels(
    fonts: &[Font<'_>],
    seg: &[u8],
    chars: &[(char, usize)],
    levels: &[u8],
    style: &Style,
    work: &mut Work,
    caches: &mut [FontCache],
) -> Vec<ShapedGlyph> {
    if levels.iter().all(|&l| l == 0) {
        return shape_cached(fonts, seg, style, work, caches);
    }
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let level = levels.get(i).copied().unwrap_or(0);
        let mut j = i.saturating_add(1);
        while j < chars.len() && levels.get(j).copied().unwrap_or(0) == level {
            j = j.saturating_add(1);
        }
        let from = chars.get(i).map_or(seg.len(), |c| c.1);
        let to = chars.get(j).map_or(seg.len(), |c| c.1);
        let mut run = seg.get(from..to).unwrap_or_default().to_vec();
        if level % 2 == 1 {
            for &(c, at) in chars.get(i..j).unwrap_or_default() {
                let Some(m) = bidi::mirror(c) else { continue };
                if m.len_utf8() != c.len_utf8() {
                    continue;
                }
                let at = at.saturating_sub(from);
                if let Some(dst) = run.get_mut(at..at.saturating_add(c.len_utf8())) {
                    m.encode_utf8(dst);
                }
            }
        }
        let base = u32::try_from(from).unwrap_or(u32::MAX);
        out.extend(
            shape_cached(fonts, &run, style, work, caches)
                .into_iter()
                .map(|g| ShapedGlyph {
                    cluster: g.cluster.saturating_add(base),
                    ..g
                }),
        );
        i = j;
    }
    out
}

/// Glyphes d'une ligne dans l'ordre visuel : grappes réordonnées (L2), les
/// glyphes d'une grappe gardant leur ordre.
fn visual(glyphs: Vec<ShapedGlyph>, levels: &[u8]) -> (Vec<ShapedGlyph>, Vec<u8>) {
    let mut groups: Vec<Range<usize>> = Vec::new();
    for (k, g) in glyphs.iter().enumerate() {
        match groups.last_mut() {
            Some(r) if glyphs.get(r.start).is_some_and(|f| f.cluster == g.cluster) => {
                r.end = k.saturating_add(1)
            }
            _ => groups.push(k..k.saturating_add(1)),
        }
    }
    let group_levels: Vec<u8> = groups
        .iter()
        .map(|r| levels.get(r.start).copied().unwrap_or(0))
        .collect();
    let mut out = Vec::with_capacity(glyphs.len());
    let mut out_levels = Vec::with_capacity(glyphs.len());
    for gi in bidi::reorder_levels(&group_levels) {
        if let Some(r) = groups.get(gi) {
            out.extend_from_slice(glyphs.get(r.clone()).unwrap_or_default());
            let l = group_levels.get(gi).copied().unwrap_or(0);
            out_levels.extend(core::iter::repeat_n(l, r.len()));
        }
    }
    (out, out_levels)
}

/// Niveaux bidirectionnels des lignes d'un paragraphe dur : ceux de sa
/// résolution (`bidi`, avec ses caractères et leur octet), ou `level`
/// partout (`None` : paragraphe d'un seul niveau).
struct LineLevels<'b, 'c> {
    bidi: Option<(&'b BidiParagraph, &'c [(char, usize)])>,
    level: u8,
}

/// Coupe les glyphes `glyphs` (ordre logique) du paragraphe dur
/// `(start, end, next)` en lignes de `max_width` au plus et les ajoute à
/// `raw`, jusqu'à `enough` lignes.
#[allow(clippy::too_many_arguments)]
fn push_lines(
    raw: &mut Vec<Raw>,
    glyphs: &[ShapedGlyph],
    text: &[u8],
    (start, end, next): (usize, usize, usize),
    levels: &LineLevels<'_, '_>,
    max_width: Option<Fixed>,
    enough: Option<usize>,
    work: &mut Work,
) {
    let level = levels.level;
    let ranges = wrap(glyphs, text, max_width, work);
    let count = ranges.len();
    for (n, (r, forced)) in ranges.into_iter().enumerate() {
        if enough.is_some_and(|e| raw.len() >= e) {
            break;
        }
        let first = glyphs.get(r.start).map_or(start, |g| g.cluster as usize);
        let last = if n.saturating_add(1) == count {
            next
        } else if let Some(ls) = forced {
            ls.saturating_add('\u{2028}'.len_utf8())
        } else {
            glyphs.get(r.end).map_or(end, |g| g.cluster as usize)
        };
        work.spend(r.len());
        let line_glyphs = glyphs.get(r).unwrap_or_default().to_vec();
        let line_levels = match levels.bidi {
            None => alloc::vec![level; line_glyphs.len()],
            Some((bidi, chars)) => {
                // Indice du caractère qui contient l'octet `b` du texte.
                let char_of = |b: usize| {
                    chars
                        .partition_point(|c| c.1.saturating_add(start) <= b)
                        .saturating_sub(1)
                };
                // L1 sur les caractères de la ligne.
                let a = if chars.is_empty() { 0 } else { char_of(first) };
                let b = chars.partition_point(|c| {
                    c.1.saturating_add(start) < forced.unwrap_or(last).min(end)
                });
                let line_levels = bidi.line_levels(a..b.max(a));
                // Ligne d'un seul niveau, celui du paragraphe (texte sans
                // bidirectionnel) : aucun glyphe à rattacher à son caractère.
                if line_levels.iter().all(|&l| l == level) {
                    alloc::vec![level; line_glyphs.len()]
                } else {
                    line_glyphs
                        .iter()
                        .map(|g| {
                            let k = char_of(g.cluster as usize);
                            line_levels.get(k.wrapping_sub(a)).copied().unwrap_or(level)
                        })
                        .collect()
                }
            }
        };
        raw.push(Raw {
            glyphs: line_glyphs,
            levels: line_levels,
            level,
            text: first.min(last)..last,
            end_stop: if n.saturating_add(1) == count {
                Some(end)
            } else {
                forced
            },
        });
    }
}

/// Largeur visible : espaces de fin exclues.
fn visible_width(glyphs: &[ShapedGlyph], text: &[u8]) -> Fixed {
    let end = glyphs
        .iter()
        .rposition(|g| !char_at(text, g.cluster as usize).is_some_and(is_space))
        .map_or(0, |i| i.saturating_add(1));
    sum(glyphs.get(..end).unwrap_or_default())
}

impl Paragraph {
    /// Met en forme et en page `text` (UTF-8 ; séquences invalides →
    /// U+FFFD) avec la pile `fonts`, dans le budget [`Work::for_text`]
    /// (s'il s'épuise, mise en forme dégradée : [`Paragraph::with_work`] le
    /// dit).
    #[must_use]
    pub fn new(fonts: &[Font<'_>], text: &[u8], style: &Style, layout: &Layout) -> Self {
        let mut cache = ShapeCache::new();
        let caches = cache.for_stack(fonts);
        Self::build(
            fonts,
            text,
            style,
            layout,
            &mut Work::for_text(text.len()),
            caches,
        )
    }

    /// Comme [`Paragraph::new`], dans le budget `work`.
    ///
    /// # Errors
    /// [`Exhausted`] si le budget est dépassé.
    pub fn with_work(
        fonts: &[Font<'_>],
        text: &[u8],
        style: &Style,
        layout: &Layout,
        work: &mut Work,
    ) -> Result<Self, Exhausted> {
        Self::with_cache(fonts, text, style, layout, work, &mut ShapeCache::new())
    }

    /// Comme [`Paragraph::with_work`], avec les caches de mise en forme
    /// `cache` gardés d'un appel à l'autre (même résultat, moins de
    /// travail).
    ///
    /// # Errors
    /// [`Exhausted`] si le budget est dépassé.
    pub fn with_cache(
        fonts: &[Font<'_>],
        text: &[u8],
        style: &Style,
        layout: &Layout,
        work: &mut Work,
        cache: &mut ShapeCache,
    ) -> Result<Self, Exhausted> {
        let caches = cache.for_stack(fonts);
        let p = Self::build(fonts, text, style, layout, work, caches);
        work.check().map(|()| p)
    }

    fn build(
        fonts: &[Font<'_>],
        text: &[u8],
        style: &Style,
        layout: &Layout,
        work: &mut Work,
        caches: &mut [FontCache],
    ) -> Self {
        // Champs publics non vérifiés ailleurs : bornés ici.
        let style = &Style {
            size: style
                .size
                .max(Fixed::ZERO)
                .min(Fixed::from_int(MAX_PX_PER_EM)),
            ..*style
        };
        let layout = &Layout {
            line_height: layout
                .line_height
                .max(Fixed::ZERO)
                .min(Fixed::from_int(MAX_LINE_HEIGHT)),
            ..*layout
        };
        // Au-delà de `max_lines` + 1 lignes, le reste n'est pas mis en page.
        let enough = layout.max_lines.map(|m| m.max(1).saturating_add(1));
        work.spend(text.len());
        // Lignes logiques : (glyphes, plage de texte).
        let mut raw: Vec<Raw> = Vec::new();
        for (start, end, next) in hard_lines(text) {
            if enough.is_some_and(|e| raw.len() >= e) {
                break;
            }
            let seg = text.get(start..end).unwrap_or_default();
            let chars = decode(seg);
            let scalars: Vec<char> = chars.iter().map(|c| c.0).collect();
            work.spend(scalars.len());
            let bidi = BidiParagraph::new(&scalars, layout.direction);
            let level = bidi.paragraph_level(0);
            let mut glyphs = shape_levels(fonts, seg, &chars, bidi.levels(), style, work, caches);
            for g in &mut glyphs {
                g.cluster = g
                    .cluster
                    .saturating_add(u32::try_from(start).unwrap_or(u32::MAX));
            }
            let levels = LineLevels {
                bidi: Some((&bidi, &chars)),
                level,
            };
            push_lines(
                &mut raw,
                &glyphs,
                text,
                (start, end, next),
                &levels,
                layout.max_width,
                enough,
                work,
            );
        }
        Self::finish(raw, fonts, style, layout, text, work)
    }

    /// Remet en page `text`, déjà mis en forme dans `self`, selon `layout`,
    /// sans refaire la mise en forme : le résultat est exactement
    /// [`Paragraph::with_work`] avec le même texte, la même pile, le même
    /// style et `layout` (la mise en forme d'un paragraphe dur ne dépend
    /// pas de la largeur). Seul un paragraphe gauche-à-droite d'un seul
    /// niveau, sans élision ni séparateur de ligne (U+2028), et une
    /// mise en page qui n'impose pas la droite-à-gauche s'y prêtent :
    /// `None` sinon (autre pile, autre longueur de texte), à refaire en
    /// entier. `text` doit être celui de `self`.
    ///
    /// # Errors
    /// [`Exhausted`] si le budget est dépassé.
    pub fn rewrap(
        &self,
        fonts: &[Font<'_>],
        text: &[u8],
        layout: &Layout,
        work: &mut Work,
    ) -> Option<Result<Self, Exhausted>> {
        let plain = !self.ellipsized
            && self.len == text.len()
            && self.fonts == Font::stack_fingerprint(fonts)
            && layout.direction != Direction::Rtl
            && self.levels.iter().all(|&l| l == 0)
            && self.lines.iter().all(|l| l.level == 0)
            && !text.windows(3).any(|w| w == "\u{2028}".as_bytes());
        if !plain {
            return None;
        }
        let layout = &Layout {
            line_height: layout
                .line_height
                .max(Fixed::ZERO)
                .min(Fixed::from_int(MAX_LINE_HEIGHT)),
            ..*layout
        };
        let enough = layout.max_lines.map(|m| m.max(1).saturating_add(1));
        work.spend(text.len());
        let flat = LineLevels {
            bidi: None,
            level: 0,
        };
        let mut raw: Vec<Raw> = Vec::new();
        let mut lines = self.lines.iter().peekable();
        let mut glyphs: Vec<ShapedGlyph> = Vec::new();
        for (start, end, next) in hard_lines(text) {
            if enough.is_some_and(|e| raw.len() >= e) {
                break;
            }
            // Lignes de ce paragraphe dur, dans l'ordre : leurs glyphes,
            // bout à bout, sont ceux de sa mise en forme (ordre logique et
            // visuel confondus à un seul niveau gauche-à-droite).
            glyphs.clear();
            let mut covered = start;
            while let Some(l) = lines.next_if(|l| l.text.start < next || l.text.start == start) {
                if l.text.start != covered {
                    return None;
                }
                glyphs.extend_from_slice(self.glyphs.get(l.glyphs.clone())?);
                covered = l.text.end;
                if covered >= next {
                    break;
                }
            }
            if covered != next {
                return None;
            }
            work.spend(glyphs.len());
            push_lines(
                &mut raw,
                &glyphs,
                text,
                (start, end, next),
                &flat,
                layout.max_width,
                enough,
                work,
            );
        }
        let p = Self::finish(raw, fonts, &self.style, layout, text, work);
        Some(work.check().map(|()| p))
    }

    /// Fin commune de la mise en page : élision au-delà de `max_lines`,
    /// puis placement.
    fn finish(
        mut raw: Vec<Raw>,
        fonts: &[Font<'_>],
        style: &Style,
        layout: &Layout,
        text: &[u8],
        work: &mut Work,
    ) -> Self {
        let mut ellipsized = false;
        if let Some(max_lines) = layout.max_lines
            && raw.len() > max_lines.max(1)
        {
            raw.truncate(max_lines.max(1));
            if let Some(last) = raw.last_mut() {
                ellipsize(fonts, style, text, last, layout.max_width, work);
                last.text.end = text.len();
                last.end_stop = Some(text.len());
            }
            ellipsized = true;
        }
        Self::place(raw, fonts, style, layout, text, ellipsized, work)
    }

    fn place(
        raw: Vec<Raw>,
        fonts: &[Font<'_>],
        style: &Style,
        layout: &Layout,
        text: &[u8],
        ellipsized: bool,
        work: &mut Work,
    ) -> Self {
        let (asc, desc) = fonts.first().map_or((style.size, Fixed::ZERO), |f| {
            let v = f.vmetrics();
            let scale = |u: i32| {
                let den = i64::from(f.units_per_em());
                let n = i64::from(u).saturating_mul(i64::from(style.size.raw()));
                Fixed::from_raw(i32::try_from(n.div_euclid(den)).unwrap_or(0))
            };
            (scale(v.ascender), scale(v.descender.saturating_neg()))
        });
        let natural = Fixed::from_int(asc.saturating_add(desc).ceil());
        let height = layout.line_height.max(natural);
        let widths: Vec<Fixed> = raw.iter().map(|r| visible_width(&r.glyphs, text)).collect();
        let avail = layout
            .max_width
            .unwrap_or_else(|| widths.iter().copied().max().unwrap_or(Fixed::ZERO));
        let mut glyphs = Vec::new();
        let mut levels = Vec::new();
        let mut lines = Vec::with_capacity(raw.len());
        let mut top = Fixed::ZERO;
        for (r, width) in raw.into_iter().zip(widths) {
            let free = avail.saturating_sub(width).max(Fixed::ZERO);
            let rtl = r.level % 2 == 1;
            let x = match (layout.align, rtl) {
                (Align::Start, false) | (Align::End, true) => Fixed::ZERO,
                (Align::Center, _) => Fixed::from_int(free.raw() / 512),
                (Align::End, false) | (Align::Start, true) => free,
            };
            // En droite-à-gauche, les espaces de fin sont à gauche.
            let pen = if rtl {
                x.saturating_sub(sum(&r.glyphs).saturating_sub(width))
            } else {
                x
            };
            // Ligne de base au pixel entier, texte centré dans la ligne.
            let inner = height.saturating_sub(asc.saturating_add(desc));
            let base = top
                .saturating_add(Fixed::from_raw(inner.raw() / 2))
                .saturating_add(asc);
            let baseline = Fixed::from_int(base.round());
            let from = glyphs.len();
            work.spend(r.glyphs.len());
            let (g, l) = visual(r.glyphs, &r.levels);
            glyphs.extend(g);
            levels.extend(l);
            lines.push(Line {
                glyphs: from..glyphs.len(),
                text: r.text,
                width,
                x,
                pen,
                level: r.level,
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
            levels,
            lines,
            style: *style,
            len: text.len(),
            width,
            height: top,
            ellipsized,
            fonts: Font::stack_fingerprint(fonts),
        }
    }

    /// Glyphes, ligne après ligne.
    #[must_use]
    pub fn glyphs(&self) -> &[ShapedGlyph] {
        &self.glyphs
    }

    /// Style de mise en forme (taille bornée à 0..=[`MAX_PX_PER_EM`] px).
    #[must_use]
    pub const fn style(&self) -> &Style {
        &self.style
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

    /// Grappes d'une ligne dans l'ordre visuel.
    fn cells(&self, n: usize) -> Vec<Cell> {
        let Some(line) = self.lines.get(n) else {
            return Vec::new();
        };
        let mut out: Vec<Cell> = Vec::new();
        let mut x = line.pen;
        for k in line.glyphs.clone() {
            let Some(g) = self.glyphs.get(k) else { break };
            let odd = self.levels.get(k).is_some_and(|l| l % 2 == 1);
            let next = x.saturating_add(g.advance);
            match out.last_mut() {
                Some(c) if c.index == g.cluster as usize => c.x1 = next,
                _ => out.push(Cell {
                    index: g.cluster as usize,
                    x0: x,
                    x1: next,
                    odd,
                }),
            }
            x = next;
        }
        out
    }

    /// Bords des grappes d'une ligne dans l'ordre visuel, gauche puis droit
    /// de chaque grappe : (abscisse, octet du curseur posé là). Le bord
    /// d'attaque porte l'octet de la grappe, l'autre celui qui la suit dans
    /// l'ordre logique ; après la dernière grappe d'une ligne coupée, aucun
    /// (c'est la ligne suivante).
    fn edges(&self, n: usize) -> Vec<(Fixed, Option<usize>)> {
        let end_stop = self.lines.get(n).and_then(|l| l.end_stop);
        let cells = self.cells(n);
        let mut logical: Vec<usize> = cells.iter().map(|c| c.index).collect();
        logical.sort_unstable();
        logical.dedup();
        let after = |i: usize| {
            let k = logical.partition_point(|&l| l <= i);
            logical.get(k).copied().or(end_stop)
        };
        let mut out = Vec::with_capacity(cells.len().saturating_mul(2));
        for c in &cells {
            let (left, right) = if c.odd {
                (after(c.index), Some(c.index))
            } else {
                (Some(c.index), after(c.index))
            };
            out.push((c.x0, left));
            out.push((c.x1, right));
        }
        out
    }

    /// Positions visuelles du curseur sur la ligne `n`, de gauche à droite :
    /// (abscisse, octet). À une frontière de sens, une même abscisse porte
    /// deux octets (celui de la grappe de gauche, puis celui de la grappe
    /// de droite) ; un même octet peut se trouver à deux abscisses (son
    /// trait principal et son second trait, voir [`Paragraph::carets`]).
    fn positions(&self, n: usize) -> Vec<(Fixed, usize)> {
        let Some(line) = self.lines.get(n) else {
            return Vec::new();
        };
        let stops = self.stops(n);
        let end = line
            .end_stop
            .and_then(|e| stops.iter().find(|s| s.0 == e))
            .map(|&(e, x)| (x, e));
        let mut out: Vec<(Fixed, usize)> = Vec::new();
        // Doublons écartés parmi les positions de même abscisse (voisines).
        let push = |out: &mut Vec<(Fixed, usize)>, p: (Fixed, usize)| {
            if !out
                .iter()
                .rev()
                .take_while(|q| q.0 == p.0)
                .any(|q| q.1 == p.1)
            {
                out.push(p);
            }
        };
        let rtl = line.level % 2 == 1;
        // La fin du paragraphe est au bout de la ligne dans son sens.
        if rtl && let Some(e) = end {
            push(&mut out, e);
        }
        for (x, i) in self.edges(n) {
            if let Some(i) = i {
                push(&mut out, (x, i));
            }
        }
        if !rtl && let Some(e) = end {
            push(&mut out, e);
        }
        if out.is_empty() {
            out.extend(stops.first().map(|&(i, x)| (x, i)));
        }
        out
    }

    /// Déplacement visuel du curseur par une flèche : vers la position
    /// voisine à l'écran sur la ligne, dans l'ordre des grappes affichées
    /// et non dans l'ordre logique. Au bout d'une ligne, la flèche qui
    /// avance dans le sens de lecture de la ligne mène au début de la
    /// ligne suivante, l'autre à la fin de la ligne précédente ; aux bouts
    /// du paragraphe, le curseur reste. `from` est une position rendue par
    /// [`Paragraph::caret`], [`Paragraph::carets`] ou cette méthode (sinon
    /// la plus proche de son abscisse sur sa ligne).
    ///
    /// Aller puis retour revient au point de départ tant que les lignes
    /// voisines ont le même sens ; chaque position logique est atteignable,
    /// par chacun de ses traits.
    #[must_use]
    pub fn move_visual(&self, from: Caret, arrow: Arrow) -> Caret {
        let n = from.line.min(self.lines.len().saturating_sub(1));
        let pos = self.positions(n);
        let k = pos
            .iter()
            .position(|&(x, i)| x == from.x && i == from.index)
            .or_else(|| pos.iter().position(|&(_, i)| i == from.index))
            .or_else(|| {
                pos.iter()
                    .enumerate()
                    .min_by_key(|(_, (x, _))| i64::from(x.raw()).abs_diff(i64::from(from.x.raw())))
                    .map(|(k, _)| k)
            });
        let Some(k) = k else { return from };
        let at = |line: usize, (x, index): (Fixed, usize)| Caret { line, x, index };
        let right = arrow == Arrow::Right;
        let next = if right {
            k.checked_add(1)
        } else {
            k.checked_sub(1)
        };
        if let Some(&p) = next.and_then(|j| pos.get(j)) {
            return at(n, p);
        }
        let here = pos.get(k).map_or(from, |&p| at(n, p));
        // Bout de ligne : vers la ligne suivante si la flèche avance dans
        // le sens de lecture, la précédente sinon.
        let rtl = self.lines.get(n).is_some_and(|l| l.level % 2 == 1);
        let forward = right != rtl;
        let m = if forward {
            n.checked_add(1)
        } else {
            n.checked_sub(1)
        };
        let Some(m) = m.filter(|&m| m < self.lines.len()) else {
            return here;
        };
        let other = self.positions(m);
        let m_rtl = self.lines.get(m).is_some_and(|l| l.level % 2 == 1);
        // En avançant, le début de lecture de la ligne ; en reculant, sa fin.
        let p = if forward == m_rtl {
            other.last()
        } else {
            other.first()
        };
        p.map_or(here, |&p| at(m, p))
    }

    /// Curseur double à l'octet `index` : le trait principal
    /// ([`Paragraph::caret`], bord d'attaque de la grappe), et, à une
    /// frontière de sens, le second trait, au bord de fuite de la grappe
    /// qui précède logiquement, quand il tombe ailleurs. Un caractère tapé
    /// là s'insère à l'un ou à l'autre selon son sens.
    #[must_use]
    pub fn carets(&self, index: usize) -> (Caret, Option<Caret>) {
        let main = self.caret(index);
        let second = self
            .cells(main.line)
            .into_iter()
            .filter(|c| c.index < main.index)
            .max_by_key(|c| c.index)
            .map(|c| if c.odd { c.x0 } else { c.x1 })
            .filter(|&x| x != main.x)
            .map(|x| Caret { x, ..main });
        (main, second)
    }

    /// Arrêts du curseur d'une ligne : (octet, abscisse) par octet
    /// croissant. Une grappe s'atteint par son bord d'attaque ; la fin d'un
    /// paragraphe dur, au bout de la ligne dans le sens du paragraphe.
    fn stops(&self, n: usize) -> Vec<(usize, Fixed)> {
        let Some(line) = self.lines.get(n) else {
            return Vec::new();
        };
        let cells = self.cells(n);
        let mut out: Vec<(usize, Fixed)> = cells
            .iter()
            .map(|c| (c.index, if c.odd { c.x1 } else { c.x0 }))
            .collect();
        out.sort_by_key(|s| s.0);
        out.dedup_by_key(|s| s.0);
        if let Some(e) = line.end_stop
            && out.last().is_none_or(|s| s.0 < e)
        {
            let x = if line.level % 2 == 1 {
                line.pen
            } else {
                cells.last().map_or(line.x, |c| c.x1)
            };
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
    /// haut gauche du paragraphe : le bord de grappe le plus proche, lu
    /// dans le sens de la grappe.
    #[must_use]
    pub fn hit(&self, x: Fixed, y: Fixed) -> usize {
        let n = self
            .lines
            .iter()
            .position(|l| y < l.top.saturating_add(l.height))
            .unwrap_or(self.lines.len().saturating_sub(1));
        let Some(line) = self.lines.get(n) else {
            return 0;
        };
        let mut best: Option<(u64, usize)> = None;
        for (edge, idx) in self.edges(n) {
            let Some(idx) = idx else { continue };
            let d = i64::from(x.raw()).abs_diff(i64::from(edge.raw()));
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, idx));
            }
        }
        best.map_or_else(
            || self.stops(n).first().map_or(line.text.start, |s| s.0),
            |(_, i)| i,
        )
    }

    /// Plages visuelles de la sélection logique `range` (octets) : une par
    /// morceau contigu de chaque ligne, de gauche à droite.
    #[must_use]
    pub fn selection(&self, range: Range<usize>) -> Vec<Highlight> {
        let mut out: Vec<Highlight> = Vec::new();
        for n in 0..self.lines.len() {
            let mut open: Option<Highlight> = None;
            for c in self.cells(n) {
                if !range.contains(&c.index) {
                    out.extend(open.take());
                    continue;
                }
                match &mut open {
                    // Grappes voisines dans l'ordre visuel : bords communs.
                    Some(h) => h.x1 = c.x1,
                    _ => {
                        out.extend(open.take());
                        open = Some(Highlight {
                            line: n,
                            x0: c.x0,
                            x1: c.x1,
                        });
                    }
                }
            }
            out.extend(open);
        }
        out
    }

    /// Dessine le paragraphe, coin haut gauche en `origin`. Les glyphes
    /// passent par `cache` sous le couple (`cache_id`, rang de la police
    /// dans la pile) ; un glyphe manquant est un cadre de 1 px en
    /// `missing`. `fonts` doit être la pile de la mise en forme (même
    /// empreinte, [`Font::stack_fingerprint`]).
    ///
    /// # Errors
    /// [`FontsMismatch`] si `fonts` n'est pas cette pile (rien n'est
    /// dessiné).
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
    ) -> Result<(), FontsMismatch> {
        if Font::stack_fingerprint(fonts) != self.fonts {
            return Err(FontsMismatch);
        }
        // Échelle de l'interface (`Canvas::scale`) : la mise en forme reste
        // celle de l'échelle 1, chaque position est multipliée, et le glyphe
        // est rendu au corps multiplié — le dessin est l'agrandissement
        // exact de la mise en page, net au pixel.
        let factor = i64::from(canvas.scale().factor());
        let scaled = |v: i64| v.saturating_mul(factor);
        let size = i32::try_from(scaled(i64::from(self.style.size.raw())))
            .map_or(self.style.size, Fixed::from_raw);
        let base_x = i64::from(origin.x).saturating_mul(256);
        for line in &self.lines {
            let mut pen = base_x.saturating_add(i64::from(line.pen.raw()));
            let y = origin.y.saturating_add(line.baseline.floor());
            for g in self.glyphs.get(line.glyphs.clone()).unwrap_or_default() {
                let gx = pen.saturating_add(i64::from(g.x_offset.raw()));
                pen = pen.saturating_add(i64::from(g.advance.raw()));
                match g.kind {
                    GlyphKind::Glyph(id) => {
                        let (Ok(fx), Ok(dy)) = (
                            i32::try_from(scaled(gx)).map(Fixed::from_raw),
                            i32::try_from(scaled(i64::from(g.y_offset.raw()))).map(Fixed::from_raw),
                        ) else {
                            // Hors du plan 24.8 : rien à dessiner.
                            continue;
                        };
                        let gy = i32::try_from(scaled(i64::from(y)))
                            .unwrap_or(i32::MAX)
                            .saturating_add(dy.round());
                        let (px, sub) = split_subpixel(fx);
                        let Some(font) = fonts.get(usize::from(g.font)) else {
                            continue;
                        };
                        if let Ok(Some(img)) = cache.glyph_in(cache_id, g.font, font, id, size, sub)
                        {
                            img.draw(canvas, Point::new(px, gy), color);
                        }
                    }
                    GlyphKind::Missing(_) => {
                        // En unités de l'interface : le canevas multiplie.
                        if let Ok(fx) = i32::try_from(gx).map(Fixed::from_raw) {
                            let gy = y.saturating_add(g.y_offset.round());
                            self.missing_box(canvas, fx, gy, g.advance, missing);
                        }
                    }
                    GlyphKind::Blank => {}
                }
            }
        }
        Ok(())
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
        let x0 = x.round().saturating_add(1);
        let x1 = x.saturating_add(adv).round().saturating_sub(1);
        let y1 = baseline;
        let tall = i64::from(self.style.size.raw()).saturating_mul(7) / 10;
        let tall = Fixed::from_raw(i32::try_from(tall).unwrap_or(i32::MAX));
        let y0 = baseline.saturating_sub(tall.round());
        if x1.saturating_sub(x0) < 2 || y1.saturating_sub(y0) < 2 {
            return;
        }
        for r in [
            Rect::from_ltrb(x0, y0, x1, y0.saturating_add(1)),
            Rect::from_ltrb(x0, y1.saturating_sub(1), x1, y1),
            Rect::from_ltrb(x0, y0, x0.saturating_add(1), y1),
            Rect::from_ltrb(x1.saturating_sub(1), y0, x1, y1),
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
    line: &mut Raw,
    max: Option<Fixed>,
    work: &mut Work,
) {
    let Raw { glyphs, levels, .. } = line;
    let mut dots = shape(fonts, "\u{2026}", style);
    if dots.iter().any(|g| matches!(g.kind, GlyphKind::Missing(_))) {
        dots = shape(fonts, "...", style);
    }
    let dots_w = sum(&dots);
    // Largeur tenue à jour à chaque glyphe retiré : un pas par glyphe.
    let mut width = sum(glyphs);
    work.spend(glyphs.len());
    let mut pop = |glyphs: &mut Vec<ShapedGlyph>, levels: &mut Vec<u8>, width: &mut Fixed| {
        work.spend(1);
        if let Some(g) = glyphs.pop() {
            *width = width.saturating_sub(g.advance);
        }
        levels.pop();
    };
    loop {
        // Espaces de fin retirées d'abord : « mot… » et non « mot … » ;
        // il ne reste alors aucune espace de fin, et la largeur visible est
        // la somme.
        while glyphs
            .last()
            .is_some_and(|g| char_at(text, g.cluster as usize).is_some_and(is_space))
        {
            pop(glyphs, levels, &mut width);
        }
        if glyphs.is_empty() || max.is_none_or(|m| width.saturating_add(dots_w) <= m) {
            break;
        }
        let last = glyphs.last().map_or(0, |g| g.cluster);
        while glyphs.last().is_some_and(|g| g.cluster == last) {
            pop(glyphs, levels, &mut width);
        }
    }
    let at = glyphs.last().map_or(0, |g| {
        let c = g.cluster as usize;
        c.saturating_add(char_at(text, c).map_or(1, char::len_utf8))
    });
    let at = u32::try_from(at).unwrap_or(u32::MAX);
    // Les points de suspension prennent le sens du paragraphe.
    levels.extend(core::iter::repeat_n(line.level, dots.len()));
    glyphs.extend(dots.into_iter().map(|g| ShapedGlyph { cluster: at, ..g }));
}
