//! Substitution de glyphes (GSUB) minimale : recherches simples (type 1),
//! multiples (2), ligatures (4) et chaînées en contexte (6, formats 1, 2
//! et 3), sous extension (7). Les drapeaux des recherches (marques,
//! ligatures, jeux de marques, classes d'attache) sont respectés.
//!
//! Travail : chaque recherche fait une passe qui lit le tampon d'entrée et
//! écrit un tampon de sortie (pas de déplacement de mémoire au milieu du
//! tampon). Les glyphes sautés par la recherche sont enjambés en un pas
//! par des liens précalculés (suivant non sauté dans l'entrée, précédent
//! non sauté dans la sortie) ; les composants d'une ligature sont marqués
//! consommés. Une règle en contexte qui s'applique recopie sa fenêtre
//! (de son premier à son dernier glyphe d'entrée) et y applique ses
//! recherches emboîtées, chaque modification étant payée à la taille de la
//! fenêtre. Tout pas est compté dans le [`Work`] de l'appel ; au-delà, les
//! substitutions s'arrêtent et le tampon reste cohérent.
//!
//! Bornes : emboîtement d'au plus [`MAX_NESTING`] niveaux ; tampon d'au
//! plus [`buffer_cap`] glyphes (au-delà, la substitution multiple est
//! refusée et le budget est déclaré épuisé).

#![expect(
    clippy::arithmetic_side_effects,
    reason = "décalages formés de valeurs lues sur 16 ou 32 bits, indices bornés par la longueur du tampon (≤ 4 × l'entrée, vérifiée) : sans débordement sur une cible de 64 bits (vérifié dans lib.rs)"
)]

use alloc::vec;
use alloc::vec::Vec;

use crate::otl::{Gdef, Lookup, class, coverage, lookup};
use crate::read::{off16, u16_at};
use crate::work::Work;

/// Taille du tampon toujours permise.
pub const MIN_BUFFER: usize = 1 << 16;

/// Emboîtement maximal des recherches en contexte.
pub const MAX_NESTING: usize = 4;

/// Type d'extension de GSUB.
const EXTENSION: u16 = 7;

/// Taille maximale du tampon d'une suite de `n` glyphes : quatre fois
/// l'entrée, au moins [`MIN_BUFFER`].
#[must_use]
pub fn buffer_cap(n: usize) -> usize {
    n.saturating_mul(4).max(MIN_BUFFER)
}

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

/// Contexte d'application : table, GDEF, budget, taille permise.
pub struct Ctx<'t, 'a, 'w> {
    pub table: &'t [u8],
    pub gdef: &'t Gdef<'a>,
    pub work: &'w mut Work,
    /// Taille maximale du tampon.
    pub cap: usize,
}

impl Ctx<'_, '_, '_> {
    fn spend(&mut self, n: usize) -> bool {
        self.work.spend(n)
    }
}

/// Glyphes vus par la correspondance des règles.
trait View {
    fn glyph(&self, k: usize) -> Option<u16>;
    /// Glyphe non sauté qui suit `j` (ou le précède, `back`).
    fn step(&self, ctx: &mut Ctx<'_, '_, '_>, l: &Lookup, j: usize, back: bool) -> Option<usize>;
}

/// Tampon modifié en place (fenêtre d'une règle en contexte) : un pas par
/// glyphe enjambé.
impl View for [Info] {
    fn glyph(&self, k: usize) -> Option<u16> {
        self.get(k).map(|x| x.glyph)
    }

    fn step(&self, ctx: &mut Ctx<'_, '_, '_>, l: &Lookup, j: usize, back: bool) -> Option<usize> {
        let mut k = j;
        loop {
            if !ctx.spend(1) {
                return None;
            }
            k = if back {
                k.checked_sub(1)?
            } else {
                k.checked_add(1)?
            };
            let g = self.get(k)?.glyph;
            if !l.skips(ctx.gdef, g) {
                return Some(k);
            }
        }
    }
}

/// Entrée d'une passe : glyphes, suivant non sauté, composants consommés.
struct Input<'b> {
    glyphs: &'b [Info],
    next: Vec<usize>,
    gone: Vec<bool>,
}

impl View for Input<'_> {
    fn glyph(&self, k: usize) -> Option<u16> {
        self.glyphs.get(k).map(|x| x.glyph)
    }

    fn step(&self, ctx: &mut Ctx<'_, '_, '_>, _: &Lookup, j: usize, back: bool) -> Option<usize> {
        if back {
            return None;
        }
        let mut k = *self.next.get(j)?;
        loop {
            if !ctx.spend(1) {
                return None;
            }
            if !*self.gone.get(k)? {
                return Some(k);
            }
            k = *self.next.get(k)?;
        }
    }
}

/// Sortie d'une passe : glyphes et précédent non sauté de chaque position
/// (`prev[m]` : dernier non sauté d'indice inférieur à `m`).
struct Output {
    glyphs: Vec<Info>,
    prev: Vec<Option<usize>>,
}

impl Output {
    fn push(&mut self, ctx: &Ctx<'_, '_, '_>, l: &Lookup, x: Info) {
        let m = self.glyphs.len();
        let before = self.prev.get(m).copied().flatten();
        self.glyphs.push(x);
        self.prev.push(if l.skips(ctx.gdef, x.glyph) {
            before
        } else {
            Some(m)
        });
    }
}

impl View for Output {
    fn glyph(&self, k: usize) -> Option<u16> {
        self.glyphs.get(k).map(|x| x.glyph)
    }

    fn step(&self, ctx: &mut Ctx<'_, '_, '_>, _: &Lookup, j: usize, back: bool) -> Option<usize> {
        if !back || !ctx.spend(1) {
            return None;
        }
        self.prev.get(j).copied().flatten()
    }
}

/// Applique les recherches `lookups` (index de la liste) dans l'ordre.
pub fn apply(ctx: &mut Ctx<'_, '_, '_>, lookups: &[u16], buf: &mut Vec<Info>) {
    for &index in lookups {
        let Some(l) = lookup(ctx.table, index, EXTENSION) else {
            continue;
        };
        let n = buf.len();
        // Premier glyphe où une sous-table peut s'appliquer (il est dans sa
        // couverture de tête) : un pas par glyphe. Sans lui, la recherche ne
        // change rien et le tampon n'est ni relu ni recopié.
        if !ctx.spend(n) {
            return;
        }
        let heads = heads(ctx.table, &l);
        let table = ctx.table;
        let in_heads = |g: u16| heads.iter().any(|&c| coverage(table, c, g).is_some());
        let Some(first) = buf
            .iter()
            .position(|x| in_heads(x.glyph) && !l.skips(ctx.gdef, x.glyph))
        else {
            continue;
        };
        // Liens « suivant non sauté » : un pas par glyphe.
        if !ctx.spend(n) {
            return;
        }
        let mut next = vec![n; n.saturating_add(1)];
        for k in (0..n).rev() {
            let after = k.saturating_add(1);
            let skipped = buf.get(after).is_some_and(|x| l.skips(ctx.gdef, x.glyph));
            let v = if after >= n || !skipped {
                after.min(n)
            } else {
                next.get(after).copied().unwrap_or(n)
            };
            if let Some(slot) = next.get_mut(k) {
                *slot = v;
            }
        }
        let mut input = Input {
            glyphs: buf,
            next,
            gone: vec![false; n],
        };
        let mut out = Output {
            glyphs: Vec::with_capacity(n),
            prev: vec![None],
        };
        // Avant `first`, aucune sous-table ne s'applique : recopie telle quelle.
        for &x in input.glyphs.get(..first).unwrap_or_default() {
            out.push(ctx, &l, x);
        }
        let mut i = first;
        let mut stopped = false;
        while let Some(&x) = input.glyphs.get(i) {
            if stopped || !ctx.spend(1) {
                // Budget épuisé : le reste passe tel quel.
                stopped = true;
                if !input.gone.get(i).copied().unwrap_or(true) {
                    out.push(ctx, &l, x);
                }
                i = i.saturating_add(1);
                continue;
            }
            if input.gone.get(i).copied().unwrap_or(true) {
                i = i.saturating_add(1);
                continue;
            }
            if !in_heads(x.glyph) || l.skips(ctx.gdef, x.glyph) {
                out.push(ctx, &l, x);
                i = i.saturating_add(1);
                continue;
            }
            i = match top(ctx, &l, &mut input, &mut out, i) {
                Some(next) => next.max(i.saturating_add(1)),
                None => {
                    out.push(ctx, &l, x);
                    i.saturating_add(1)
                }
            };
        }
        *buf = out.glyphs;
        if stopped {
            return;
        }
    }
}

/// Couvertures de tête des sous-tables de `l` : une sous-table ne s'applique
/// en `i` que si le glyphe de `i` y est (substitutions simple et multiple,
/// ligature, contexte chaîné des formats 1 et 2 : couverture de la
/// sous-table ; format 3 : première couverture d'entrée). Les types non
/// traités et les sous-tables illisibles ne s'appliquent jamais.
fn heads(t: &[u8], l: &Lookup) -> Vec<usize> {
    l.subtables
        .iter()
        .filter_map(|&s| match l.kind {
            1 | 2 | 4 => off16(t, s, s + 2),
            6 => match u16_at(t, s)? {
                1 | 2 => off16(t, s, s + 2),
                3 => {
                    let ia = s + 4 + 2 * usize::from(u16_at(t, s + 2)?);
                    if u16_at(t, ia)? == 0 {
                        return None;
                    }
                    off16(t, s, ia + 2)
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Tente chaque sous-table de `l` en `i` dans une passe ; rend la position
/// d'entrée suivante si l'une s'applique (sa sortie est écrite).
fn top(
    ctx: &mut Ctx<'_, '_, '_>,
    l: &Lookup,
    input: &mut Input<'_>,
    out: &mut Output,
    i: usize,
) -> Option<usize> {
    let x = *input.glyphs.get(i)?;
    let g = x.glyph;
    for &s in &l.subtables {
        if !ctx.spend(1) {
            return None;
        }
        let t = ctx.table;
        match l.kind {
            1 => {
                if let Some(n) = single(t, s, g) {
                    out.push(ctx, l, Info { glyph: n, ..x });
                    return Some(i.saturating_add(1));
                }
            }
            2 => {
                let Some(seq) = multiple(t, s, g) else {
                    continue;
                };
                let rest = input.glyphs.len().saturating_sub(i);
                let total = out
                    .glyphs
                    .len()
                    .saturating_add(rest)
                    .saturating_add(seq.len());
                if total > ctx.cap.saturating_add(1) {
                    ctx.work.exhaust();
                    return None;
                }
                if !ctx.spend(seq.len()) {
                    return None;
                }
                for glyph in seq {
                    out.push(ctx, l, Info { glyph, ..x });
                }
                return Some(i.saturating_add(1));
            }
            4 => {
                if let Some((glyph, positions)) = match_ligature(ctx, l, s, g, &*input, i) {
                    for p in positions {
                        if let Some(slot) = input.gone.get_mut(p) {
                            *slot = true;
                        }
                    }
                    out.push(ctx, l, Info { glyph, ..x });
                    return Some(i.saturating_add(1));
                }
            }
            6 => {
                let back_from = out.glyphs.len();
                let Some(m) = match_chain(ctx, l, s, g, &*input, i, &*out, back_from) else {
                    continue;
                };
                // Fenêtre de la règle, composants consommés exclus.
                let mut window: Vec<Info> = Vec::new();
                let mut map: Vec<usize> = Vec::with_capacity(m.positions.len());
                let mut pi = 0usize;
                for k in i..=m.last {
                    if input.gone.get(k).copied().unwrap_or(true) {
                        continue;
                    }
                    if m.positions.get(pi) == Some(&k) {
                        map.push(window.len());
                        pi = pi.saturating_add(1);
                    }
                    window.extend(input.glyphs.get(k).copied());
                }
                if !ctx.spend(window.len()) {
                    return None;
                }
                let others = out
                    .glyphs
                    .len()
                    .saturating_add(input.glyphs.len().saturating_sub(m.last));
                ctx.cap = ctx.cap.saturating_sub(others);
                apply_records(ctx, &m, &mut window, map, 1);
                ctx.cap = ctx.cap.saturating_add(others);
                for w in window {
                    out.push(ctx, l, w);
                }
                return Some(m.last.saturating_add(1));
            }
            _ => {}
        }
    }
    None
}

/// Tente chaque sous-table de `l` en `i` dans une fenêtre modifiée en
/// place ; rend la position suivante si l'une s'applique.
fn apply_at(
    ctx: &mut Ctx<'_, '_, '_>,
    l: &Lookup,
    buf: &mut Vec<Info>,
    i: usize,
    depth: usize,
) -> Option<usize> {
    let x = *buf.get(i)?;
    let g = x.glyph;
    for &s in &l.subtables {
        if !ctx.spend(1) {
            return None;
        }
        let t = ctx.table;
        let done = match l.kind {
            1 => single(t, s, g).map(|n| {
                if let Some(y) = buf.get_mut(i) {
                    y.glyph = n;
                }
                i.saturating_add(1)
            }),
            2 => match multiple(t, s, g) {
                Some(seq) if buf.len().saturating_add(seq.len()) > ctx.cap.saturating_add(1) => {
                    ctx.work.exhaust();
                    None
                }
                // Insertion : payée à la taille de la fenêtre.
                Some(seq) if ctx.spend(buf.len().saturating_add(seq.len())) => {
                    let n = seq.len();
                    buf.splice(i..=i, seq.into_iter().map(|glyph| Info { glyph, ..x }));
                    Some(i.saturating_add(n))
                }
                _ => None,
            },
            4 => match match_ligature(ctx, l, s, g, buf.as_slice(), i) {
                Some((glyph, positions)) if ctx.spend(buf.len()) => {
                    // Retrait en une passe : payé à la taille de la fenêtre.
                    let mut k = 0usize;
                    let mut pi = 0usize;
                    buf.retain(|_| {
                        let drop = positions.get(pi) == Some(&k);
                        if drop {
                            pi = pi.saturating_add(1);
                        }
                        k = k.saturating_add(1);
                        !drop
                    });
                    if let Some(y) = buf.get_mut(i) {
                        y.glyph = glyph;
                    }
                    Some(i.saturating_add(1))
                }
                _ => None,
            },
            6 if depth < MAX_NESTING => {
                let back: &[Info] = buf.as_slice();
                match match_chain(ctx, l, s, g, back, i, back, i) {
                    Some(m) => {
                        let positions = m.positions.clone();
                        Some(apply_records(
                            ctx,
                            &m,
                            buf,
                            positions,
                            depth.saturating_add(1),
                        ))
                    }
                    None => None,
                }
            }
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

/// Substitution multiple : suite non vide qui remplace le glyphe.
fn multiple(t: &[u8], s: usize, g: u16) -> Option<Vec<u16>> {
    if u16_at(t, s)? != 1 {
        return None;
    }
    let idx = coverage(t, off16(t, s, s + 2)?, g)?;
    if idx >= usize::from(u16_at(t, s + 4)?) {
        return None;
    }
    let seq = off16(t, s, s + 6 + 2 * idx)?;
    let n = usize::from(u16_at(t, seq)?);
    if n == 0 {
        return None;
    }
    (0..n).map(|k| u16_at(t, seq + 2 + 2 * k)).collect()
}

/// Ligature en `i` : le glyphe de la ligature et la position des autres
/// composants (non sautés) ; les glyphes sautés restent.
fn match_ligature(
    ctx: &mut Ctx<'_, '_, '_>,
    l: &Lookup,
    s: usize,
    g: u16,
    view: &(impl View + ?Sized),
    i: usize,
) -> Option<(u16, Vec<usize>)> {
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
        if !ctx.spend(1) {
            return None;
        }
        let lig = off16(t, set, set + 2 + 2 * k)?;
        let glyph = u16_at(t, lig)?;
        let comps = usize::from(u16_at(t, lig + 2)?);
        if comps == 0 {
            continue;
        }
        let mut positions = Vec::with_capacity(comps - 1);
        let mut j = i;
        for c in 1..comps {
            let want = u16_at(t, lig + 2 + 2 * c)?;
            match view.step(ctx, l, j, false) {
                Some(n) if view.glyph(n) == Some(want) => {
                    positions.push(n);
                    j = n;
                }
                _ if ctx.work.is_exhausted() => return None,
                _ => continue 'ligs,
            }
        }
        return Some((glyph, positions));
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

/// Règle reconnue : positions des glyphes d'entrée, dernier glyphe
/// d'entrée, enregistrements.
struct Matched {
    positions: Vec<usize>,
    last: usize,
    records: usize,
    count: usize,
}

/// Recherche chaînée en contexte (formats 1, 2 et 3) : entrée et avant lus
/// dans `view` à partir de `i`, arrière dans `back` avant `back_from`.
#[allow(clippy::too_many_arguments)]
fn match_chain(
    ctx: &mut Ctx<'_, '_, '_>,
    l: &Lookup,
    s: usize,
    g: u16,
    view: &(impl View + ?Sized),
    i: usize,
    back: &(impl View + ?Sized),
    back_from: usize,
) -> Option<Matched> {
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
            try_rule(ctx, l, &rule, view, i, back, back_from)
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
                if let Some(m) = try_rule(ctx, l, &rule, view, i, back, back_from) {
                    return Some(m);
                }
            }
            None
        }
        _ => None,
    }
}

/// Fait correspondre une règle en `i`.
fn try_rule(
    ctx: &mut Ctx<'_, '_, '_>,
    l: &Lookup,
    rule: &Rule,
    view: &(impl View + ?Sized),
    i: usize,
    back: &(impl View + ?Sized),
    back_from: usize,
) -> Option<Matched> {
    let t = ctx.table;
    let (iseq, ni) = rule.input;
    if ni == 0 || !ctx.spend(1) {
        return None;
    }
    // Entrée : le premier glyphe est en `i` (vérifié avant toute
    // allocation : c'est le cas courant d'échec).
    if !rule.input_skips_first && !iseq.matches(t, 0, view.glyph(i)?)? {
        return None;
    }
    let mut positions = Vec::with_capacity(ni);
    positions.push(i);
    let mut j = i;
    for k in 1..ni {
        j = view.step(ctx, l, j, false)?;
        let at = if rule.input_skips_first { k - 1 } else { k };
        if !iseq.matches(t, at, view.glyph(j)?)? {
            return None;
        }
        positions.push(j);
    }
    let last = j;
    let (bseq, nb) = rule.back;
    let mut j = back_from;
    for k in 0..nb {
        j = back.step(ctx, l, j, true)?;
        if !bseq.matches(t, k, back.glyph(j)?)? {
            return None;
        }
    }
    let (aseq, na) = rule.ahead;
    let mut j = last;
    for k in 0..na {
        j = view.step(ctx, l, j, false)?;
        if !aseq.matches(t, k, view.glyph(j)?)? {
            return None;
        }
    }
    Some(Matched {
        positions,
        last,
        records: rule.records,
        count: rule.count,
    })
}

/// Applique les recherches emboîtées d'une règle reconnue à `buf`, dont
/// `positions` sont les glyphes d'entrée ; les positions suivantes suivent
/// les changements de longueur. Rend la position qui suit la règle.
fn apply_records(
    ctx: &mut Ctx<'_, '_, '_>,
    m: &Matched,
    buf: &mut Vec<Info>,
    mut positions: Vec<usize>,
    depth: usize,
) -> usize {
    let t = ctx.table;
    let mut end = positions.last().map_or(0, |&p| p.saturating_add(1));
    for r in 0..m.count {
        if !ctx.spend(1) {
            break;
        }
        let (Some(seq), Some(index)) = (
            u16_at(t, m.records + 4 * r),
            u16_at(t, m.records + 4 * r + 2),
        ) else {
            break;
        };
        let (Some(&p), Some(nested)) =
            (positions.get(usize::from(seq)), lookup(t, index, EXTENSION))
        else {
            continue;
        };
        let before = buf.len();
        if buf.get(p).is_some_and(|x| !nested.skips(ctx.gdef, x.glyph)) {
            apply_at(ctx, &nested, buf, p, depth);
        }
        let after = buf.len();
        if after != before {
            for q in &mut positions {
                if *q > p {
                    *q = q.saturating_add(after).saturating_sub(before);
                }
            }
            end = end.saturating_add(after).saturating_sub(before);
        }
    }
    end.min(buf.len())
}
