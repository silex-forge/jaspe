//! Mise en forme simple : texte UTF-8 → glyphes positionnés.
//!
//! 1. Décodage : une séquence UTF-8 invalide devient U+FFFD (une par
//!    séquence fautive, au sens de `utf8_chunks`), sans panique.
//! 2. Grappes simplifiées : un caractère de base suivi de ses marques
//!    combinantes (Mn, Mc, Me) et des liants U+200D (pas toute l'UAX 29).
//! 3. Repli par grappe : la première police de la pile qui couvre toute
//!    la grappe ; sinon la base et chaque marque sont reprises seules.
//!    Règles de la charte (3.3) : U+2011 dessiné comme U+002D, U+00A0
//!    comme une espace, U+202F et U+2009 absents → avance de 0,2 em sans
//!    glyphe, formats et contrôles absents → invisibles et sans chasse,
//!    caractère qu'aucune police ne couvre → glyphe manquant de la largeur
//!    d'un chiffre de la première police.
//! 4. Par suite de même police : GSUB (`ccmp`, `rlig`, `liga`, et `tnum`
//!    si demandé) pour l'écriture de la suite, avances, crénage entre
//!    glyphes qui ne sont pas des marques, attache des marques (GPOS
//!    `mark`, `mkmk`) ou, à défaut, marque centrée sur sa base.

use alloc::vec::Vec;

use silex_geom::Fixed;

use crate::gsub::{self, Info};
use crate::mark::{self, Attach};
use crate::otl::{self, CLASS_MARK};
use crate::unicode::{self, CharClass};
use crate::{Font, GlyphId};

/// Nombre maximal de polices dans une pile de repli.
pub const MAX_FONTS: usize = 16;

/// Style de mise en forme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    /// Taille en pixels par em (24.8).
    pub size: Fixed,
    /// Chiffres tabulaires (`tnum`).
    pub tabular: bool,
}

impl Style {
    /// Style de `px` pixels par em, chiffres proportionnels.
    #[must_use]
    pub const fn new(px: i32) -> Self {
        Self {
            size: Fixed::from_int(px),
            tabular: false,
        }
    }
}

/// Nature d'un glyphe mis en forme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphKind {
    /// Glyphe de la police.
    Glyph(GlyphId),
    /// Caractère qu'aucune police ne couvre : cadre à dessiner.
    Missing(char),
    /// Avance sans dessin (espace fine absente, format, contrôle).
    Blank,
}

/// Glyphe mis en forme, dans l'ordre logique.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapedGlyph {
    /// Index de la police dans la pile.
    pub font: u8,
    /// Glyphe, manque ou blanc.
    pub kind: GlyphKind,
    /// Grappe d'origine : décalage en octets de son premier caractère.
    pub cluster: u32,
    /// Avance horizontale (pixels, 24.8).
    pub advance: Fixed,
    /// Décalage horizontal du dessin (pixels, 24.8).
    pub x_offset: Fixed,
    /// Décalage vertical du dessin (pixels, 24.8, vers le bas).
    pub y_offset: Fixed,
}

/// Correspondance d'un caractère dans une police.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mapped {
    Glyph(u16),
    /// Avance en unités, sans dessin.
    Blank(i32),
}

fn map(font: &Font<'_>, c: char) -> Option<Mapped> {
    if let Some(g) = font.glyph_index(c) {
        return Some(Mapped::Glyph(g.0));
    }
    let alias = |a: char| font.glyph_index(a).map(|g| Mapped::Glyph(g.0));
    match c {
        '\u{2011}' => alias('-'),
        '\u{00A0}' => alias(' '),
        '\u{202F}' | '\u{2009}' => Some(Mapped::Blank(i32::from(font.units_per_em()) / 5)),
        _ => match unicode::char_class(c) {
            CharClass::Format | CharClass::Control | CharClass::Separator => Some(Mapped::Blank(0)),
            _ => None,
        },
    }
}

/// Élément avant la mise en forme : caractère, grappe, police choisie.
#[derive(Clone, Copy, Debug)]
struct Item {
    c: char,
    cluster: u32,
    pick: Option<(u8, Mapped)>,
}

fn offset(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// Caractères et leurs décalages ; séquences invalides → U+FFFD.
fn decode(bytes: &[u8]) -> Vec<(char, u32)> {
    let mut out = Vec::new();
    let mut at = 0usize;
    for chunk in bytes.utf8_chunks() {
        for (i, c) in chunk.valid().char_indices() {
            out.push((c, offset(at + i)));
        }
        at += chunk.valid().len();
        if !chunk.invalid().is_empty() {
            out.push(('\u{FFFD}', offset(at)));
            at += chunk.invalid().len();
        }
    }
    out
}

/// Choisit les polices : par grappe d'abord, caractère par caractère sinon.
fn items(fonts: &[Font<'_>], chars: &[(char, u32)]) -> Vec<Item> {
    let fonts = fonts.get(..MAX_FONTS.min(fonts.len())).unwrap_or_default();
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0usize;
    while i < chars.len() {
        let mut j = i + 1;
        while chars
            .get(j)
            .is_some_and(|&(c, _)| unicode::extends_cluster(c))
        {
            j += 1;
        }
        let cluster_chars = chars.get(i..j).unwrap_or_default();
        let cluster = chars.get(i).map_or(0, |x| x.1);
        let whole = fonts
            .iter()
            .position(|f| cluster_chars.iter().all(|&(c, _)| map(f, c).is_some()));
        for &(c, _) in cluster_chars {
            let pick = match whole {
                Some(fi) => fonts.get(fi).and_then(|f| map(f, c)).map(|m| (fi, m)),
                None => fonts
                    .iter()
                    .enumerate()
                    .find_map(|(fi, f)| map(f, c).map(|m| (fi, m))),
            };
            out.push(Item {
                c,
                cluster,
                pick: pick.map(|(fi, m)| (u8::try_from(fi).unwrap_or(0), m)),
            });
        }
        i = j;
    }
    out
}

/// Unités de la police → pixels 24.8, arrondi au plus proche.
fn to_px(units: i64, upem: u16, size: Fixed) -> Fixed {
    let den = i64::from(upem.max(1));
    let v = (units.saturating_mul(i64::from(size.raw())) + den / 2).div_euclid(den);
    Fixed::from_raw(i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX }))
}

/// Met en forme `text` avec la pile `fonts` (première police d'abord).
#[must_use]
pub fn shape(fonts: &[Font<'_>], text: &str, style: &Style) -> Vec<ShapedGlyph> {
    shape_bytes(fonts, text.as_bytes(), style)
}

/// Comme [`shape`], pour des octets quelconques : chaque séquence UTF-8
/// invalide devient U+FFFD.
#[must_use]
pub fn shape_bytes(fonts: &[Font<'_>], text: &[u8], style: &Style) -> Vec<ShapedGlyph> {
    let chars = decode(text);
    let items = items(fonts, &chars);
    let mut out = Vec::with_capacity(items.len());
    let mut i = 0usize;
    while let Some(it) = items.get(i) {
        match it.pick {
            Some((fi, Mapped::Glyph(_))) => {
                let mut j = i + 1;
                while items
                    .get(j)
                    .is_some_and(|x| matches!(x.pick, Some((f, Mapped::Glyph(_))) if f == fi))
                {
                    j += 1;
                }
                if let Some(font) = fonts.get(usize::from(fi)) {
                    shape_run(
                        font,
                        fi,
                        items.get(i..j).unwrap_or_default(),
                        style,
                        &mut out,
                    );
                }
                i = j;
            }
            Some((fi, Mapped::Blank(units))) => {
                let upem = fonts.get(usize::from(fi)).map_or(1000, Font::units_per_em);
                out.push(blank(
                    fi,
                    it.cluster,
                    to_px(i64::from(units), upem, style.size),
                ));
                i += 1;
            }
            None => {
                out.push(missing(fonts, it, style));
                i += 1;
            }
        }
    }
    out
}

fn blank(font: u8, cluster: u32, advance: Fixed) -> ShapedGlyph {
    ShapedGlyph {
        font,
        kind: GlyphKind::Blank,
        cluster,
        advance,
        x_offset: Fixed::ZERO,
        y_offset: Fixed::ZERO,
    }
}

/// Glyphe manquant : largeur d'un chiffre de la première police (une
/// demi-em sans police ni chiffre).
fn missing(fonts: &[Font<'_>], it: &Item, style: &Style) -> ShapedGlyph {
    let advance = fonts
        .first()
        .map_or(Fixed::from_raw(style.size.raw() / 2), |f| {
            let units = f
                .glyph_index('0')
                .map_or(i32::from(f.units_per_em()) / 2, |g| i32::from(f.advance(g)));
            to_px(i64::from(units), f.units_per_em(), style.size)
        });
    ShapedGlyph {
        kind: GlyphKind::Missing(it.c),
        ..blank(0, it.cluster, advance)
    }
}

/// Fonctions de substitution appliquées.
const GSUB_FEATURES: [[u8; 4]; 3] = [*b"ccmp", *b"rlig", *b"liga"];
const GSUB_TABULAR: [[u8; 4]; 4] = [*b"ccmp", *b"rlig", *b"liga", *b"tnum"];
const GPOS_MARKS: [[u8; 4]; 2] = [*b"mark", *b"mkmk"];

/// Budget de travail d'une suite de `n` glyphes.
fn budget(n: usize) -> usize {
    n.saturating_mul(512).saturating_add(1 << 16)
}

/// Met en forme une suite de glyphes d'une même police.
fn shape_run(font: &Font<'_>, fi: u8, items: &[Item], style: &Style, out: &mut Vec<ShapedGlyph>) {
    let script = items
        .iter()
        .find_map(|it| unicode::script(it.c))
        .unwrap_or(*b"DFLT");
    let mut buf: Vec<Info> = items
        .iter()
        .map(|it| Info {
            glyph: match it.pick {
                Some((_, Mapped::Glyph(g))) => g,
                _ => 0,
            },
            cluster: it.cluster,
            mark: unicode::char_class(it.c) == CharClass::Mark,
        })
        .collect();
    let gdef = font.gdef;
    if let Some(t) = font.gsub {
        let features: &[[u8; 4]] = if style.tabular {
            &GSUB_TABULAR
        } else {
            &GSUB_FEATURES
        };
        let lookups = otl::feature_lookups(t, script, features).unwrap_or_default();
        let mut ctx = gsub::Ctx {
            table: t,
            gdef: &gdef,
            work: budget(buf.len()),
        };
        gsub::apply(&mut ctx, &lookups, &mut buf);
    }
    let glyphs: Vec<u16> = buf.iter().map(|x| x.glyph).collect();
    let marks: Vec<bool> = buf
        .iter()
        .map(|x| {
            if gdef.has_classes() {
                gdef.glyph_class(x.glyph) == CLASS_MARK
            } else {
                x.mark
            }
        })
        .collect();
    let is_mark = |i: usize| marks.get(i).copied().unwrap_or(false);
    // Avances (unités) : les marques n'avancent pas.
    let mut adv: Vec<i64> = glyphs
        .iter()
        .enumerate()
        .map(|(i, &g)| {
            if is_mark(i) {
                0
            } else {
                i64::from(font.advance(GlyphId(g)))
            }
        })
        .collect();
    // Crénage entre glyphes qui ne sont pas des marques.
    let bases: Vec<usize> = (0..glyphs.len()).filter(|&i| !is_mark(i)).collect();
    for w in bases.windows(2) {
        if let [a, b] = *w
            && let (Some(&ga), Some(&gb)) = (glyphs.get(a), glyphs.get(b))
            && let Some(x) = adv.get_mut(a)
        {
            *x += i64::from(font.kerning(GlyphId(ga), GlyphId(gb)));
        }
    }
    // Attache des marques.
    let mut attach: Vec<Option<Attach>> = alloc::vec![None; glyphs.len()];
    if let Some(t) = font.gpos {
        let lookups = otl::feature_lookups(t, script, &GPOS_MARKS).unwrap_or_default();
        let mut work = budget(glyphs.len());
        mark::position(
            t,
            &gdef,
            &lookups,
            &glyphs,
            &is_mark,
            &mut attach,
            &mut work,
        );
    }
    fallback_marks(font, &glyphs, &is_mark, &mut attach);
    // Positions : origine de la marque = origine de sa base + attache.
    let mut pen = 0i64;
    let mut pens = Vec::with_capacity(glyphs.len());
    for &a in &adv {
        pens.push(pen);
        pen = pen.saturating_add(a);
    }
    let mut offs: Vec<(i64, i64)> = alloc::vec![(0, 0); glyphs.len()];
    for i in 0..glyphs.len() {
        let Some(Some(a)) = attach.get(i) else {
            continue;
        };
        let (Some(&pb), Some(&ob), Some(&pi)) = (pens.get(a.base), offs.get(a.base), pens.get(i))
        else {
            continue;
        };
        if let Some(o) = offs.get_mut(i) {
            *o = (pb + ob.0 + i64::from(a.dx) - pi, ob.1 + i64::from(a.dy));
        }
    }
    let upem = font.units_per_em();
    for (i, x) in buf.iter().enumerate() {
        let (ox, oy) = offs.get(i).copied().unwrap_or((0, 0));
        out.push(ShapedGlyph {
            font: fi,
            kind: GlyphKind::Glyph(GlyphId(x.glyph)),
            cluster: x.cluster,
            advance: to_px(adv.get(i).copied().unwrap_or(0), upem, style.size),
            x_offset: to_px(ox, upem, style.size),
            y_offset: to_px(-oy, upem, style.size),
        });
    }
}

/// Repli : une marque sans attache est centrée sur l'englobant de sa
/// base (marques au-dessus ou au-dessous déjà placées par leur dessin).
fn fallback_marks(
    font: &Font<'_>,
    glyphs: &[u16],
    is_mark: &dyn Fn(usize) -> bool,
    attach: &mut [Option<Attach>],
) {
    let mut base = None;
    for (i, &g) in glyphs.iter().enumerate() {
        if !is_mark(i) {
            base = Some(i);
            continue;
        }
        let (Some(b), Some(slot)) = (base, attach.get_mut(i)) else {
            continue;
        };
        if slot.is_some() {
            continue;
        }
        let bg = glyphs.get(b).copied().unwrap_or(0);
        if let (Ok(Some(bb)), Ok(Some(mb))) = (font.bounds(GlyphId(bg)), font.bounds(GlyphId(g))) {
            let center = |a: i32, b: i32| (i64::from(a) + i64::from(b)).div_euclid(2);
            let dx = center(bb.x_min, bb.x_max) - center(mb.x_min, mb.x_max);
            *slot = Some(Attach {
                base: b,
                dx: i32::try_from(dx).unwrap_or(0),
                dy: 0,
            });
        }
    }
}
