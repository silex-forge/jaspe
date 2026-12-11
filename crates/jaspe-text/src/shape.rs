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

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::sync::atomic::AtomicU8;

use jaspe_geom::Fixed;

use crate::gsub::{self, Info};
use crate::mark::{self, Attach};
use crate::otl::{self, CLASS_MARK};
use crate::unicode::{self, CharClass};
use crate::work::{Exhausted, Work};
use crate::{Bounds, Font, GlyphId};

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
            out.push((c, offset(at.saturating_add(i))));
        }
        at = at.saturating_add(chunk.valid().len());
        if !chunk.invalid().is_empty() {
            out.push(('\u{FFFD}', offset(at)));
            at = at.saturating_add(chunk.invalid().len());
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
        let mut j = i.saturating_add(1);
        while chars
            .get(j)
            .is_some_and(|&(c, _)| unicode::extends_cluster(c))
        {
            j = j.saturating_add(1);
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
    let v = units
        .saturating_mul(i64::from(size.raw()))
        .saturating_add(den / 2)
        .div_euclid(den);
    Fixed::from_raw(i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX }))
}

/// Met en forme `text` avec la pile `fonts` (première police d'abord),
/// dans le budget [`Work::for_text`] ; s'il s'épuise, la mise en forme est
/// dégradée (substitutions et attaches arrêtées) : [`shape_with`] le dit.
#[must_use]
pub fn shape(fonts: &[Font<'_>], text: &str, style: &Style) -> Vec<ShapedGlyph> {
    shape_bytes(fonts, text.as_bytes(), style)
}

/// Comme [`shape`], pour des octets quelconques : chaque séquence UTF-8
/// invalide devient U+FFFD.
#[must_use]
pub fn shape_bytes(fonts: &[Font<'_>], text: &[u8], style: &Style) -> Vec<ShapedGlyph> {
    shape_work(fonts, text, style, &mut Work::for_text(text.len()))
}

/// Comme [`shape_bytes`], dans le budget `work` (ses pas dépensés restent
/// lisibles après l'appel).
///
/// # Errors
/// [`Exhausted`] si le budget est dépassé.
pub fn shape_with(
    fonts: &[Font<'_>],
    text: &[u8],
    style: &Style,
    work: &mut Work,
) -> Result<Vec<ShapedGlyph>, Exhausted> {
    let out = shape_work(fonts, text, style, work);
    work.check().map(|()| out)
}

/// Pas comptés pour un contour ou une avance variable calculés.
const OUTLINE_COST: usize = 64;

/// Avance pas encore calculée dans [`FontCache::advances`].
const UNKNOWN_ADVANCE: u16 = u16::MAX;

/// Caches d'une police le temps d'un appel : recherches par écriture,
/// classes GDEF, avances et englobants par glyphe (une instance variable
/// calcule les avances par `gvar` ou `HVAR`, au plus une fois par glyphe
/// distinct). Les tableaux par glyphe ont une case par glyphe de la police
/// (au plus 65 535) : 1 octet par classe, 2 par avance, alloués au premier
/// besoin ; avec les [`KERN_SLOTS`] paires de crénage (12 octets chacune),
/// au plus 204 Kio par police et par appel.
#[derive(Default)]
pub(crate) struct FontCache {
    lookups: Vec<([u8; 4], Vec<u16>, Vec<u16>)>,
    /// Classes GDEF lues ([`otl::UNKNOWN_CLASS`] sinon), si la police en a.
    classes: Vec<AtomicU8>,
    /// Avances d'une instance variable ([`UNKNOWN_ADVANCE`] sinon ; une
    /// avance de 65 535 unités n'est pas gardée, elle est recalculée).
    advances: Vec<u16>,
    /// Crénage des dernières paires vues, à correspondance directe : une
    /// case par empreinte de la paire (gauche, droite), la plus récente
    /// gagne. Le résultat est celui de [`Font::kerning`], case trouvée ou non.
    kern: Vec<Option<(u32, i32)>>,
    items: BTreeMap<(usize, usize), i64>,
    bounds: BTreeMap<u16, Option<Bounds>>,
}

/// Cases du cache de crénage (puissance de deux).
const KERN_SLOTS: usize = 1024;

/// Entrées au plus des mémoires d'écarts variables et d'englobants d'un
/// [`FontCache`] : au-delà, la mémoire est vidée (un cache gardé d'un appel
/// à l'autre, [`ShapeCache`], reste borné).
pub const MAX_KEPT: usize = 4096;

/// Caches de mise en forme d'une pile de polices, gardés d'un paragraphe à
/// l'autre ([`crate::Paragraph::with_cache`]) : recherches par écriture,
/// classes GDEF, avances, crénage et englobants ne sont lus qu'une fois
/// pour tous les textes d'une fenêtre. Le résultat d'une mise en forme ne
/// dépend pas de ce que le cache contient ; seul le travail compté baisse.
/// Le cache se vide quand la pile change (empreinte
/// [`crate::Font::stack_fingerprint`]). Mémoire bornée : par police, les
/// tableaux de [`FontCache`] (au plus 204 Kio) et [`MAX_KEPT`] entrées dans
/// chaque mémoire.
#[derive(Default)]
pub struct ShapeCache {
    stack: Option<u64>,
    fonts: Vec<FontCache>,
    resets: u64,
}

impl core::fmt::Debug for ShapeCache {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ShapeCache")
            .field("stack", &self.stack)
            .field("fonts", &self.fonts.len())
            .field("resets", &self.resets)
            .finish()
    }
}

impl ShapeCache {
    /// Cache vide.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            stack: None,
            fonts: Vec::new(),
            resets: 0,
        }
    }

    /// Fois où le cache a été (re)fait pour une pile depuis sa création
    /// (compteur : une par pile tant qu'elle ne change pas).
    #[must_use]
    pub const fn resets(&self) -> u64 {
        self.resets
    }

    /// Caches de la pile `fonts`, vidés si la pile a changé.
    pub(crate) fn for_stack(&mut self, fonts: &[Font<'_>]) -> &mut [FontCache] {
        let fp = Font::stack_fingerprint(fonts);
        if self.stack != Some(fp) {
            self.fonts.clear();
            self.fonts
                .extend((0..fonts.len().min(MAX_FONTS)).map(|_| FontCache::default()));
            self.stack = Some(fp);
            self.resets = self.resets.saturating_add(1);
        }
        &mut self.fonts
    }
}

impl FontCache {
    /// Crénage entre `l` et `r` (unités), gardé pour les paires suivantes.
    fn kerning(&mut self, font: &Font<'_>, l: u16, r: u16) -> i32 {
        if self.kern.is_empty() {
            self.kern = alloc::vec![None; KERN_SLOTS];
        }
        let key = (u32::from(l) << 16) | u32::from(r);
        // Empreinte de Fibonacci : les 10 bits de poids fort du produit.
        let slot = usize::try_from(key.wrapping_mul(0x9E37_79B1).wrapping_shr(22)).unwrap_or(0);
        match self.kern.get_mut(slot) {
            Some(Some((k, v))) if *k == key => *v,
            Some(entry) => {
                let v = font.kerning(GlyphId(l), GlyphId(r));
                *entry = Some((key, v));
                v
            }
            None => font.kerning(GlyphId(l), GlyphId(r)),
        }
    }

    /// Mémoire des classes GDEF de `font`, retirée du cache le temps d'une
    /// suite (rendue par [`Self::put_classes`]) ; vide sans classes.
    fn take_classes(&mut self, font: &Font<'_>) -> Vec<AtomicU8> {
        if self.classes.is_empty() && font.gdef.has_classes() {
            self.classes = (0..font.glyph_count())
                .map(|_| AtomicU8::new(otl::UNKNOWN_CLASS))
                .collect();
        }
        core::mem::take(&mut self.classes)
    }

    fn put_classes(&mut self, classes: Vec<AtomicU8>) {
        self.classes = classes;
    }

    fn advance(&mut self, font: &Font<'_>, g: u16, work: &mut Work) -> u16 {
        if !font.is_varied() {
            // Instance par défaut : une lecture de `hmtx`, rien à garder.
            work.spend(1);
            return font.advance(GlyphId(g));
        }
        if self.advances.is_empty() {
            self.advances = alloc::vec![UNKNOWN_ADVANCE; font.glyph_count()];
        }
        if let Some(&a) = self.advances.get(usize::from(g))
            && a != UNKNOWN_ADVANCE
        {
            return a;
        }
        let a = if let Some((outer, inner, rc)) = font.hvar_item(GlyphId(g)) {
            // `HVAR` : un écart par élément distinct, payé à la longueur de
            // sa ligne (lue dans la police).
            let delta = if let Some(&d) = self.items.get(&(outer, inner)) {
                d
            } else {
                work.spend(rc.saturating_add(1));
                let d = font.hvar_item_delta(outer, inner);
                if self.items.len() >= MAX_KEPT {
                    self.items.clear();
                }
                self.items.insert((outer, inner), d);
                d
            };
            work.spend(1);
            font.advance_with(GlyphId(g), delta)
        } else {
            work.spend(OUTLINE_COST);
            font.advance(GlyphId(g))
        };
        if let Some(slot) = self.advances.get_mut(usize::from(g)) {
            *slot = a;
        }
        a
    }

    fn bounds(&mut self, font: &Font<'_>, g: u16, work: &mut Work) -> Option<Bounds> {
        if let Some(&b) = self.bounds.get(&g) {
            return b;
        }
        // Un contour entier (jusqu'à `MAX_OUTLINE_WORK` points) : payé
        // forfaitairement, une fois par glyphe distinct.
        work.spend(OUTLINE_COST);
        let b = font.bounds(GlyphId(g)).ok().flatten();
        if self.bounds.len() >= MAX_KEPT {
            self.bounds.clear();
        }
        self.bounds.insert(g, b);
        b
    }

    /// Recherches GSUB et GPOS de l'écriture `script`.
    fn lookups(&mut self, font: &Font<'_>, script: [u8; 4], tabular: bool) -> (Vec<u16>, Vec<u16>) {
        if let Some((_, a, b)) = self.lookups.iter().find(|x| x.0 == script) {
            return (a.clone(), b.clone());
        }
        let features: &[[u8; 4]] = if tabular {
            &GSUB_TABULAR
        } else {
            &GSUB_FEATURES
        };
        let gsub = font
            .gsub
            .and_then(|t| otl::feature_lookups(t, script, features))
            .unwrap_or_default();
        let gpos = font
            .gpos
            .and_then(|t| otl::feature_lookups(t, script, &GPOS_MARKS))
            .unwrap_or_default();
        self.lookups.push((script, gsub.clone(), gpos.clone()));
        (gsub, gpos)
    }
}

pub(crate) fn shape_work(
    fonts: &[Font<'_>],
    text: &[u8],
    style: &Style,
    work: &mut Work,
) -> Vec<ShapedGlyph> {
    let mut caches: Vec<FontCache> = (0..fonts.len().min(MAX_FONTS))
        .map(|_| FontCache::default())
        .collect();
    shape_cached(fonts, text, style, work, &mut caches)
}

/// Comme [`shape_work`], avec des caches par police partagés entre appels
/// (les suites de niveau d'un paragraphe).
pub(crate) fn shape_cached(
    fonts: &[Font<'_>],
    text: &[u8],
    style: &Style,
    work: &mut Work,
    caches: &mut [FontCache],
) -> Vec<ShapedGlyph> {
    work.spend(text.len());
    let chars = decode(text);
    let items = items(fonts, &chars);
    let mut out = Vec::with_capacity(items.len());
    let mut i = 0usize;
    while let Some(it) = items.get(i) {
        match it.pick {
            Some((fi, Mapped::Glyph(_))) => {
                let mut j = i.saturating_add(1);
                while items
                    .get(j)
                    .is_some_and(|x| matches!(x.pick, Some((f, Mapped::Glyph(_))) if f == fi))
                {
                    j = j.saturating_add(1);
                }
                if let (Some(font), Some(cache)) =
                    (fonts.get(usize::from(fi)), caches.get_mut(usize::from(fi)))
                {
                    shape_run(
                        font,
                        fi,
                        items.get(i..j).unwrap_or_default(),
                        style,
                        &mut out,
                        work,
                        cache,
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
                i = i.saturating_add(1);
            }
            None => {
                out.push(missing(fonts, it, style));
                i = i.saturating_add(1);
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

/// Met en forme une suite de glyphes d'une même police.
#[allow(clippy::too_many_arguments)]
fn shape_run(
    font: &Font<'_>,
    fi: u8,
    items: &[Item],
    style: &Style,
    out: &mut Vec<ShapedGlyph>,
    work: &mut Work,
    cache: &mut FontCache,
) {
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
    let classes = cache.take_classes(font);
    let gdef = font.gdef.with_memo(&classes);
    let (gsub_lookups, gpos_lookups) = cache.lookups(font, script, style.tabular);
    if let Some(t) = font.gsub {
        let mut ctx = gsub::Ctx {
            table: t,
            gdef: &gdef,
            cap: gsub::buffer_cap(buf.len()),
            work,
        };
        gsub::apply(&mut ctx, &gsub_lookups, &mut buf);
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
    work.spend(glyphs.len());
    let mut adv: Vec<i64> = Vec::with_capacity(glyphs.len());
    for (i, &g) in glyphs.iter().enumerate() {
        adv.push(if is_mark(i) {
            0
        } else {
            i64::from(cache.advance(font, g, work))
        });
    }
    // Crénage entre glyphes qui ne sont pas des marques.
    let bases: Vec<usize> = (0..glyphs.len()).filter(|&i| !is_mark(i)).collect();
    for w in bases.windows(2) {
        if let [a, b] = *w
            && let (Some(&ga), Some(&gb)) = (glyphs.get(a), glyphs.get(b))
            && let Some(x) = adv.get_mut(a)
        {
            *x = x.saturating_add(i64::from(cache.kerning(font, ga, gb)));
        }
    }
    // Attache des marques.
    let mut attach: Vec<Option<Attach>> = alloc::vec![None; glyphs.len()];
    if let Some(t) = font.gpos {
        mark::position(
            t,
            &gdef,
            &gpos_lookups,
            &glyphs,
            &is_mark,
            &mut attach,
            work,
        );
    }
    cache.put_classes(classes);
    fallback_marks(font, &glyphs, &is_mark, &mut attach, work, cache);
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
            *o = (
                pb.saturating_add(ob.0)
                    .saturating_add(i64::from(a.dx))
                    .saturating_sub(pi),
                ob.1.saturating_add(i64::from(a.dy)),
            );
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
            y_offset: to_px(oy.saturating_neg(), upem, style.size),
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
    work: &mut Work,
    cache: &mut FontCache,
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
        work.spend(1);
        if let (Some(bb), Some(mb)) = (cache.bounds(font, bg, work), cache.bounds(font, g, work)) {
            let center = |a: i32, b: i32| i64::from(a).saturating_add(i64::from(b)).div_euclid(2);
            let dx = center(bb.x_min, bb.x_max).saturating_sub(center(mb.x_min, mb.x_max));
            *slot = Some(Attach {
                base: b,
                dx: i32::try_from(dx).unwrap_or(0),
                dy: 0,
            });
        }
    }
}
