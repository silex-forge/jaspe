//! Substitution de glyphes (GSUB) minimale : recherches simples (type 1),
//! multiples (2), ligatures (4) et chaînées en contexte (6, formats 1, 2
//! et 3), sous extension (7). Les drapeaux des recherches (marques,
//! ligatures, jeux de marques, classes d'attache) sont respectés.
//!
//! Bornes : tampon d'au plus [`MAX_BUFFER`] glyphes, emboîtement des
//! recherches en contexte d'au plus [`MAX_NESTING`] niveaux, travail total
//! compté par l'appelant ; au-delà, les substitutions s'arrêtent et le
//! tampon reste cohérent.

use alloc::vec::Vec;

use crate::otl::{Gdef, Lookup, class, coverage, lookup};
use crate::read::{off16, u16_at};

/// Taille maximale du tampon de glyphes d'une suite.
pub const MAX_BUFFER: usize = 1 << 16;

/// Emboîtement maximal des recherches en contexte.
pub const MAX_NESTING: usize = 4;

/// Type d'extension de GSUB.
const EXTENSION: u16 = 7;

/// Glyphe du tampon de mise en forme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    /// Glyphe courant.
    pub glyph: u16,
    /// Grappe d'origine (décalage en octets dans le texte).
    pub cluster: u32,
    /// Vient d'une marque sans chasse (Unicode), pour les polices sans
    /// classes GDEF.
    pub mark: bool,
}

/// Contexte d'application : table, GDEF et budget de travail.
pub struct Ctx<'t, 'a> {
    pub table: &'t [u8],
    pub gdef: &'t Gdef<'a>,
    pub work: usize,
}

impl Ctx<'_, '_> {
    fn spend(&mut self, n: usize) -> bool {
        match self.work.checked_sub(n) {
            Some(w) => {
                self.work = w;
                true
            }
            None => {
                self.work = 0;
                false
            }
        }
    }
}

/// Applique les recherches `lookups` (index de la liste) dans l'ordre.
pub fn apply(ctx: &mut Ctx<'_, '_>, lookups: &[u16], buf: &mut Vec<Info>) {
    for &index in lookups {
        let Some(l) = lookup(ctx.table, index, EXTENSION) else {
            continue;
        };
        let mut i = 0usize;
        while i < buf.len() {
            if !ctx.spend(1) {
                return;
            }
            let g = buf.get(i).map_or(0, |x| x.glyph);
            if l.skips(ctx.gdef, g) {
                i += 1;
                continue;
            }
            i = match apply_at(ctx, &l, buf, i, 0) {
                Some(next) => next.max(i + 1),
                None => i + 1,
            };
        }
    }
}

/// Glyphe non sauté suivant `j` (ou précédent, `back`).
fn step(ctx: &Ctx<'_, '_>, l: &Lookup, buf: &[Info], j: usize, back: bool) -> Option<usize> {
    let mut k = j;
    loop {
        k = if back { k.checked_sub(1)? } else { k + 1 };
        let g = buf.get(k)?.glyph;
        if !l.skips(ctx.gdef, g) {
            return Some(k);
        }
    }
}

/// Tente chaque sous-table de `l` en `i` ; rend la position suivante si
/// l'une s'applique.
fn apply_at(
    ctx: &mut Ctx<'_, '_>,
    l: &Lookup,
    buf: &mut Vec<Info>,
    i: usize,
    depth: usize,
) -> Option<usize> {
    let g = buf.get(i)?.glyph;
    for &s in &l.subtables {
        if !ctx.spend(1) {
            return None;
        }
        let t = ctx.table;
        let done = match l.kind {
            1 => single(t, s, g).map(|n| {
                if let Some(x) = buf.get_mut(i) {
                    x.glyph = n;
                }
                i + 1
            }),
            2 => multiple(t, s, g, buf, i),
            4 => ligature(ctx, l, s, g, buf, i),
            6 if depth < MAX_NESTING => chain(ctx, l, s, g, buf, i, depth),
            _ => None,
        };
        if done.is_some() {
            return done;
        }
    }
    None
}

/// Substitution simple (formats 1 et 2).
fn single(t: &[u8], s: usize, g: u16) -> Option<u16> {
    let idx = coverage(t, off16(t, s, s + 2)?, g)?;
    match u16_at(t, s)? {
        1 => Some(g.wrapping_add(u16_at(t, s + 4)?)),
        2 => {
            if idx >= usize::from(u16_at(t, s + 4)?) {
                return None;
            }
            u16_at(t, s + 6 + 2 * idx)
        }
        _ => None,
    }
}

/// Substitution multiple : un glyphe remplacé par une suite non vide.
fn multiple(t: &[u8], s: usize, g: u16, buf: &mut Vec<Info>, i: usize) -> Option<usize> {
    if u16_at(t, s)? != 1 {
        return None;
    }
    let idx = coverage(t, off16(t, s, s + 2)?, g)?;
    if idx >= usize::from(u16_at(t, s + 4)?) {
        return None;
    }
    let seq = off16(t, s, s + 6 + 2 * idx)?;
    let n = usize::from(u16_at(t, seq)?);
    if n == 0 || buf.len() + n - 1 > MAX_BUFFER {
        return None;
    }
    let from = *buf.get(i)?;
    let mut glyphs = Vec::with_capacity(n);
    for k in 0..n {
        glyphs.push(Info {
            glyph: u16_at(t, seq + 2 + 2 * k)?,
            ..from
        });
    }
    buf.splice(i..=i, glyphs);
    Some(i + n)
}

/// Ligature : le premier glyphe devient la ligature, les composants
/// suivants (non sautés) disparaissent ; les glyphes sautés restent.
fn ligature(
    ctx: &mut Ctx<'_, '_>,
    l: &Lookup,
    s: usize,
    g: u16,
    buf: &mut Vec<Info>,
    i: usize,
) -> Option<usize> {
    let t = ctx.table;
    if u16_at(t, s)? != 1 {
        return None;
    }
    let idx = coverage(t, off16(t, s, s + 2)?, g)?;
    if idx >= usize::from(u16_at(t, s + 4)?) {
        return None;
    }
    let set = off16(t, s, s + 6 + 2 * idx)?;
    let count = usize::from(u16_at(t, set)?);
    'ligs: for k in 0..count {
        let lig = off16(t, set, set + 2 + 2 * k)?;
        let glyph = u16_at(t, lig)?;
        let comps = usize::from(u16_at(t, lig + 2)?);
        if comps == 0 || !ctx.spend(comps) {
            continue;
        }
        let mut positions = Vec::with_capacity(comps - 1);
        let mut j = i;
        for c in 1..comps {
            let want = u16_at(t, lig + 2 + 2 * c)?;
            match step(ctx, l, buf, j, false) {
                Some(n) if buf.get(n).map(|x| x.glyph) == Some(want) => {
                    positions.push(n);
                    j = n;
                }
                _ => continue 'ligs,
            }
        }
        for &p in positions.iter().rev() {
            buf.remove(p);
        }
        if let Some(x) = buf.get_mut(i) {
            x.glyph = glyph;
        }
        return Some(i + 1);
    }
    None
}

/// Suite d'éléments d'une règle en contexte : glyphes, classes ou
/// couvertures, lus à la demande.
#[derive(Clone, Copy)]
enum Seq {
    Glyphs { at: usize },
    Classes { at: usize, def: usize },
    Coverages { at: usize, base: usize },
}

impl Seq {
    fn matches(self, t: &[u8], k: usize, g: u16) -> Option<bool> {
        Some(match self {
            Self::Glyphs { at } => u16_at(t, at + 2 * k)? == g,
            Self::Classes { at, def } => u16_at(t, at + 2 * k)? == class(t, def, g)?,
            Self::Coverages { at, base } => coverage(t, off16(t, base, at + 2 * k)?, g).is_some(),
        })
    }
}

/// Règle en contexte : arrière, entrée (hors premier glyphe pour les
/// formats 1 et 2), avant, enregistrements de substitution.
struct Rule {
    back: (Seq, usize),
    input: (Seq, usize),
    input_skips_first: bool,
    ahead: (Seq, usize),
    records: usize,
    count: usize,
}

/// Recherche chaînée en contexte (formats 1, 2 et 3).
fn chain(
    ctx: &mut Ctx<'_, '_>,
    l: &Lookup,
    s: usize,
    g: u16,
    buf: &mut Vec<Info>,
    i: usize,
    depth: usize,
) -> Option<usize> {
    let t = ctx.table;
    match u16_at(t, s)? {
        3 => {
            let nb = usize::from(u16_at(t, s + 2)?);
            let ia = s + 4 + 2 * nb;
            let ni = usize::from(u16_at(t, ia)?);
            let la = ia + 2 + 2 * ni;
            let na = usize::from(u16_at(t, la)?);
            let ra = la + 2 + 2 * na;
            let rule = Rule {
                back: (Seq::Coverages { at: s + 4, base: s }, nb),
                input: (
                    Seq::Coverages {
                        at: ia + 2,
                        base: s,
                    },
                    ni,
                ),
                input_skips_first: false,
                ahead: (
                    Seq::Coverages {
                        at: la + 2,
                        base: s,
                    },
                    na,
                ),
                records: ra + 2,
                count: usize::from(u16_at(t, ra)?),
            };
            try_rule(ctx, l, &rule, buf, i, depth)
        }
        f @ (1 | 2) => {
            let idx = coverage(t, off16(t, s, s + 2)?, g)?;
            let (defs, sets_at) = if f == 2 {
                let d = [
                    off16(t, s, s + 4)?,
                    off16(t, s, s + 6)?,
                    off16(t, s, s + 8)?,
                ];
                (Some(d), s + 10)
            } else {
                (None, s + 4)
            };
            let key = match defs {
                Some(d) => usize::from(class(t, d[1], g)?),
                None => idx,
            };
            if key >= usize::from(u16_at(t, sets_at)?) {
                return None;
            }
            let set = off16(t, s, sets_at + 2 + 2 * key)?;
            if set == s {
                return None;
            }
            let n = usize::from(u16_at(t, set)?);
            for r in 0..n {
                if !ctx.spend(1) {
                    return None;
                }
                let at = off16(t, set, set + 2 + 2 * r)?;
                let seq = |at: usize, which: usize| match defs {
                    Some(d) => Seq::Classes { at, def: d[which] },
                    None => Seq::Glyphs { at },
                };
                let nb = usize::from(u16_at(t, at)?);
                let ia = at + 2 + 2 * nb;
                let ni = usize::from(u16_at(t, ia)?);
                if ni == 0 {
                    continue;
                }
                let la = ia + 2 + 2 * (ni - 1);
                let na = usize::from(u16_at(t, la)?);
                let ra = la + 2 + 2 * na;
                let rule = Rule {
                    back: (seq(at + 2, 0), nb),
                    input: (seq(ia + 2, 1), ni),
                    input_skips_first: true,
                    ahead: (seq(la + 2, 2), na),
                    records: ra + 2,
                    count: usize::from(u16_at(t, ra)?),
                };
                if let Some(next) = try_rule(ctx, l, &rule, buf, i, depth) {
                    return Some(next);
                }
            }
            None
        }
        _ => None,
    }
}

/// Fait correspondre une règle en `i`, puis applique ses recherches.
fn try_rule(
    ctx: &mut Ctx<'_, '_>,
    l: &Lookup,
    rule: &Rule,
    buf: &mut Vec<Info>,
    i: usize,
    depth: usize,
) -> Option<usize> {
    let t = ctx.table;
    let (iseq, ni) = rule.input;
    if ni == 0 || !ctx.spend(ni + rule.back.1 + rule.ahead.1) {
        return None;
    }
    // Entrée : le premier glyphe est en `i` (vérifié avant toute
    // allocation : c'est le cas courant d'échec).
    if !rule.input_skips_first && !iseq.matches(t, 0, buf.get(i)?.glyph)? {
        return None;
    }
    let mut positions = Vec::with_capacity(ni);
    positions.push(i);
    let mut j = i;
    for k in 1..ni {
        j = step(ctx, l, buf, j, false)?;
        let at = if rule.input_skips_first { k - 1 } else { k };
        if !iseq.matches(t, at, buf.get(j)?.glyph)? {
            return None;
        }
        positions.push(j);
    }
    let last = j;
    let (bseq, nb) = rule.back;
    let mut j = i;
    for k in 0..nb {
        j = step(ctx, l, buf, j, true)?;
        if !bseq.matches(t, k, buf.get(j)?.glyph)? {
            return None;
        }
    }
    let (aseq, na) = rule.ahead;
    let mut j = last;
    for k in 0..na {
        j = step(ctx, l, buf, j, false)?;
        if !aseq.matches(t, k, buf.get(j)?.glyph)? {
            return None;
        }
    }
    // Recherches emboîtées, dans l'ordre des enregistrements ; les
    // positions suivantes suivent les changements de longueur.
    let mut end = last + 1;
    for r in 0..rule.count {
        let seq = usize::from(u16_at(t, rule.records + 4 * r)?);
        let index = u16_at(t, rule.records + 4 * r + 2)?;
        let (Some(&p), Some(nested)) = (positions.get(seq), lookup(t, index, EXTENSION)) else {
            continue;
        };
        let before = buf.len();
        if p < buf.len() && !nested.skips(ctx.gdef, buf.get(p)?.glyph) {
            apply_at(ctx, &nested, buf, p, depth + 1);
        }
        let after = buf.len();
        if after != before {
            for q in &mut positions {
                if *q > p {
                    *q = q.checked_add(after)?.checked_sub(before)?;
                }
            }
            end = end.checked_add(after)?.checked_sub(before)?;
        }
    }
    Some(end.min(buf.len()))
}
