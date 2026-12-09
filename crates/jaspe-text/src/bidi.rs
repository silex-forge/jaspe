//! Algorithme bidirectionnel d'Unicode (UAX #9, Unicode 18.0.0), maison
//! (D 1) : paragraphes (P1 à P3), niveaux explicites et isolats (X1 à X10,
//! profondeur bornée à [`MAX_DEPTH`]), types faibles (W1 à W7), crochets
//! appariés (N0, pile bornée à 63), neutres (N1, N2), niveaux implicites
//! (I1, I2), puis par ligne : remise au niveau du paragraphe (L1) et
//! réordonnancement (L2). Les miroirs (L4) se lisent par [`mirror`].
//!
//! Travail et mémoire sont linéaires en la longueur du texte (au facteur
//! de la profondeur des crochets et du nombre de niveaux près) ; aucune
//! entrée ne fait paniquer. Les caractères retirés par X9 (plongements,
//! forçages, `PDF`, `BN`) reçoivent le niveau du caractère qui les précède
//! (celui du paragraphe en tête) : ils restent à leur place dans l'ordre
//! visuel sans couper une suite.

#![expect(
    clippy::arithmetic_side_effects,
    reason = "indices bornés par la longueur du texte, niveaux ≤ 126 (MAX_DEPTH + 1) : sans débordement"
)]

use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use crate::unicode::{bidi_class_raw, bracket_raw, mirror_raw};

/// Profondeur maximale des plongements explicites (BD2).
pub const MAX_DEPTH: u8 = 125;

/// Profondeur maximale de la pile des crochets (BD16).
const MAX_BRACKETS: usize = 63;

/// Classe bidirectionnelle (Bidi_Class).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(clippy::upper_case_acronyms, missing_docs)]
pub enum BidiClass {
    L,
    R,
    AL,
    EN,
    ES,
    ET,
    AN,
    CS,
    NSM,
    BN,
    B,
    S,
    WS,
    ON,
    LRE,
    LRO,
    RLE,
    RLO,
    PDF,
    LRI,
    RLI,
    FSI,
    PDI,
}

use BidiClass::{
    AL, AN, B, BN, CS, EN, ES, ET, FSI, L, LRE, LRI, LRO, NSM, ON, PDF, PDI, R, RLE, RLI, RLO, S,
    WS,
};

impl BidiClass {
    /// Les 23 classes, dans l'ordre des tables.
    pub const ALL: [Self; 23] = [
        L, R, AL, EN, ES, ET, AN, CS, NSM, BN, B, S, WS, ON, LRE, LRO, RLE, RLO, PDF, LRI, RLI,
        FSI, PDI,
    ];

    /// Nom court de la base Unicode (`"L"`, `"NSM"`…).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            L => "L",
            R => "R",
            AL => "AL",
            EN => "EN",
            ES => "ES",
            ET => "ET",
            AN => "AN",
            CS => "CS",
            NSM => "NSM",
            BN => "BN",
            B => "B",
            S => "S",
            WS => "WS",
            ON => "ON",
            LRE => "LRE",
            LRO => "LRO",
            RLE => "RLE",
            RLO => "RLO",
            PDF => "PDF",
            LRI => "LRI",
            RLI => "RLI",
            FSI => "FSI",
            PDI => "PDI",
        }
    }

    const fn is_isolate_initiator(self) -> bool {
        matches!(self, LRI | RLI | FSI)
    }

    /// Retiré par X9.
    const fn is_removed(self) -> bool {
        matches!(self, RLE | LRE | RLO | LRO | PDF | BN)
    }

    /// Neutre ou isolat pour N1 et N2 (NI).
    const fn is_ni(self) -> bool {
        matches!(self, B | S | WS | ON | LRI | RLI | FSI | PDI)
    }
}

/// Classe bidirectionnelle d'un caractère.
#[must_use]
pub fn bidi_class(c: char) -> BidiClass {
    BidiClass::ALL
        .get(usize::from(bidi_class_raw(c)))
        .copied()
        .unwrap_or(L)
}

/// Glyphe miroir (Bidi_Mirroring_Glyph), à employer pour un caractère de
/// niveau impair (L4).
#[must_use]
pub fn mirror(c: char) -> Option<char> {
    mirror_raw(c).and_then(char::from_u32)
}

/// Direction de base demandée pour un paragraphe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Le premier caractère fort décide (P2, P3), gauche-à-droite sinon.
    Auto,
    /// Gauche-à-droite (niveau 0).
    Ltr,
    /// Droite-à-gauche (niveau 1).
    Rtl,
}

/// Texte résolu : niveaux de chaque caractère et classes d'origine (pour
/// L1). Les séparateurs de paragraphe (classe B) coupent le texte en
/// paragraphes résolus chacun pour soi (P1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BidiParagraph {
    classes: Vec<BidiClass>,
    levels: Vec<u8>,
    /// (fin exclue, niveau) de chaque paragraphe, dans l'ordre.
    paragraphs: Vec<(usize, u8)>,
}

/// Est fort pour P2 : L, R ou AL ; `None` sinon.
fn strong_level(c: BidiClass) -> Option<u8> {
    match c {
        L => Some(0),
        R | AL => Some(1),
        _ => None,
    }
}

/// P2, P3 sur `classes[range]`, en sautant les isolats (pour un FSI, la
/// plage s'arrête avant son PDI).
fn first_strong(classes: &[BidiClass], range: Range<usize>) -> Option<u8> {
    let mut depth = 0usize;
    for &c in classes.get(range).unwrap_or(&[]) {
        match c {
            LRI | RLI | FSI => depth += 1,
            // Un PDI sans initiateur ouvert est ignoré (P2).
            PDI => depth = depth.saturating_sub(1),
            B => return None,
            _ if depth == 0 => {
                if let Some(l) = strong_level(c) {
                    return Some(l);
                }
            }
            _ => {}
        }
    }
    None
}

/// PDI correspondant à chaque initiateur d'isolat (BD9), dans un
/// paragraphe.
fn matching_pdis(classes: &[BidiClass]) -> Vec<Option<usize>> {
    let mut out = vec![None; classes.len()];
    let mut open: Vec<usize> = Vec::new();
    for (i, &c) in classes.iter().enumerate() {
        match c {
            LRI | RLI | FSI => open.push(i),
            PDI => {
                if let Some(o) = open.pop()
                    && let Some(slot) = out.get_mut(o)
                {
                    *slot = Some(i);
                }
            }
            _ => {}
        }
    }
    out
}

#[derive(Clone, Copy)]
struct Status {
    level: u8,
    /// Forçage : `Some(L)`, `Some(R)` ou `None`.
    over: Option<BidiClass>,
    isolate: bool,
}

const fn least_odd_above(l: u8) -> u8 {
    (l + 1) | 1
}

const fn least_even_above(l: u8) -> u8 {
    (l + 2) & !1
}

const fn dir_of(level: u8) -> BidiClass {
    if level.is_multiple_of(2) { L } else { R }
}

/// X1 à X8 sur un paragraphe : niveaux explicites ; `t` reçoit les
/// classes après forçage.
fn explicit(
    classes: &[BidiClass],
    pdis: &[Option<usize>],
    para: u8,
    t: &mut [BidiClass],
    levels: &mut [u8],
) {
    let mut stack: Vec<Status> = Vec::with_capacity(usize::from(MAX_DEPTH) + 2);
    stack.push(Status {
        level: para,
        over: None,
        isolate: false,
    });
    let (mut overflow_isolates, mut overflow_embeddings, mut valid_isolates) =
        (0usize, 0usize, 0usize);
    for (i, &c) in classes.iter().enumerate() {
        let top = stack.last().copied().unwrap_or(Status {
            level: para,
            over: None,
            isolate: false,
        });
        match c {
            RLE | LRE | RLO | LRO => {
                levels[i] = top.level;
                let rtl = matches!(c, RLE | RLO);
                let level = if rtl {
                    least_odd_above(top.level)
                } else {
                    least_even_above(top.level)
                };
                if level <= MAX_DEPTH && overflow_isolates == 0 && overflow_embeddings == 0 {
                    let over = match c {
                        RLO => Some(R),
                        LRO => Some(L),
                        _ => None,
                    };
                    stack.push(Status {
                        level,
                        over,
                        isolate: false,
                    });
                } else if overflow_isolates == 0 {
                    overflow_embeddings += 1;
                }
            }
            RLI | LRI | FSI => {
                levels[i] = top.level;
                if let Some(o) = top.over {
                    t[i] = o;
                }
                let rtl = match c {
                    RLI => true,
                    LRI => false,
                    _ => {
                        let end = pdis[i].unwrap_or(classes.len());
                        first_strong(classes, i + 1..end) == Some(1)
                    }
                };
                let level = if rtl {
                    least_odd_above(top.level)
                } else {
                    least_even_above(top.level)
                };
                if level <= MAX_DEPTH && overflow_isolates == 0 && overflow_embeddings == 0 {
                    valid_isolates += 1;
                    stack.push(Status {
                        level,
                        over: None,
                        isolate: true,
                    });
                } else {
                    overflow_isolates += 1;
                }
            }
            PDI => {
                if overflow_isolates > 0 {
                    overflow_isolates -= 1;
                } else if valid_isolates > 0 {
                    overflow_embeddings = 0;
                    while stack.last().is_some_and(|s| !s.isolate) {
                        stack.pop();
                    }
                    stack.pop();
                    valid_isolates -= 1;
                }
                let top = stack.last().copied().unwrap_or(top);
                levels[i] = top.level;
                if let Some(o) = top.over {
                    t[i] = o;
                }
            }
            PDF => {
                levels[i] = top.level;
                if overflow_isolates > 0 {
                } else if overflow_embeddings > 0 {
                    overflow_embeddings -= 1;
                } else if !top.isolate && stack.len() >= 2 {
                    stack.pop();
                }
            }
            B => levels[i] = para,
            BN => levels[i] = top.level,
            _ => {
                levels[i] = top.level;
                if let Some(o) = top.over {
                    t[i] = o;
                }
            }
        }
    }
}

/// Suite isolée (BD13) : indices dans l'ordre, sos et eos.
struct Sequence {
    idx: Vec<usize>,
    sos: BidiClass,
    eos: BidiClass,
    level: u8,
}

/// X10 : suites isolées d'un paragraphe (caractères retirés exclus).
fn sequences(
    classes: &[BidiClass],
    pdis: &[Option<usize>],
    levels: &[u8],
    para: u8,
) -> Vec<Sequence> {
    // Suites de niveau, sans les caractères retirés.
    let kept: Vec<usize> = (0..classes.len())
        .filter(|&i| !classes[i].is_removed())
        .collect();
    let mut runs: Vec<Vec<usize>> = Vec::new();
    for &i in &kept {
        match runs.last_mut() {
            Some(r) if r.last().is_some_and(|&p| levels[p] == levels[i]) => r.push(i),
            _ => runs.push(vec![i]),
        }
    }
    // Suite de niveau qui commence par chaque PDI apparié.
    let mut run_of_start = vec![usize::MAX; classes.len()];
    for (k, r) in runs.iter().enumerate() {
        if let Some(&f) = r.first() {
            run_of_start[f] = k;
        }
    }
    let is_matched_pdi = {
        let mut m = vec![false; classes.len()];
        for p in pdis.iter().flatten() {
            m[*p] = true;
        }
        m
    };
    let mut out = Vec::new();
    for r in &runs {
        let first = r[0];
        if classes[first] == PDI && is_matched_pdi[first] {
            continue; // Suite déjà prolongée depuis son initiateur.
        }
        let mut idx: Vec<usize> = Vec::new();
        let mut cur = r;
        loop {
            idx.extend_from_slice(cur);
            let last = *cur.last().unwrap_or(&first);
            let next = if classes[last].is_isolate_initiator() {
                pdis[last].map(|p| run_of_start[p])
            } else {
                None
            };
            match next.and_then(|k| runs.get(k)) {
                Some(n) => cur = n,
                None => break,
            }
        }
        let level = levels[first];
        let start = idx[0];
        let end = *idx.last().unwrap_or(&start);
        let before = kept[..kept.partition_point(|&k| k < start)]
            .last()
            .map_or(para, |&p| levels[p]);
        let after = if classes[end].is_isolate_initiator() {
            para
        } else {
            kept.get(kept.partition_point(|&k| k <= end))
                .map_or(para, |&p| levels[p])
        };
        out.push(Sequence {
            idx,
            sos: dir_of(level.max(before)),
            eos: dir_of(level.max(after)),
            level,
        });
    }
    out
}

/// W1 à W7 sur une suite (`t` en ordre de suite).
fn weak(t: &mut [BidiClass], sos: BidiClass) {
    let n = t.len();
    // W1.
    let mut prev = sos;
    for c in t.iter_mut() {
        if *c == NSM {
            *c = if prev.is_isolate_initiator() || prev == PDI {
                ON
            } else {
                prev
            };
        }
        prev = *c;
    }
    // W2, W3.
    let mut strong = sos;
    for c in t.iter_mut() {
        match *c {
            L | R | AL => strong = *c,
            EN if strong == AL => *c = AN,
            _ => {}
        }
    }
    for c in t.iter_mut() {
        if *c == AL {
            *c = R;
        }
    }
    // W4.
    for i in 1..n.saturating_sub(1) {
        let (a, b) = (t[i - 1], t[i + 1]);
        if t[i] == ES && a == EN && b == EN {
            t[i] = EN;
        } else if t[i] == CS && a == b && (a == EN || a == AN) {
            t[i] = a;
        }
    }
    // W5.
    let mut i = 0;
    while i < n {
        if t[i] != ET {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && t[i] == ET {
            i += 1;
        }
        let touches = (start > 0 && t[start - 1] == EN) || (i < n && t[i] == EN);
        if touches {
            t[start..i].fill(EN);
        }
    }
    // W6.
    for c in t.iter_mut() {
        if matches!(*c, ES | ET | CS) {
            *c = ON;
        }
    }
    // W7.
    let mut strong = sos;
    for c in t.iter_mut() {
        match *c {
            L | R => strong = *c,
            EN if strong == L => *c = L,
            _ => {}
        }
    }
}

/// Direction forte pour N0 et N1 : EN et AN comptent pour R.
const fn strong_dir(c: BidiClass) -> Option<BidiClass> {
    match c {
        L => Some(L),
        R | EN | AN => Some(R),
        _ => None,
    }
}

/// Identité d'appariement d'un crochet (équivalence canonique de BD16 :
/// U+2329 et U+232A valent U+3008 et U+3009).
const fn bracket_id(cp: u32) -> u32 {
    match cp {
        0x2329 => 0x3008,
        0x232A => 0x3009,
        c => c,
    }
}

/// N0 : crochets appariés.
fn brackets(
    t: &mut [BidiClass],
    orig: &[BidiClass],
    info: &[Option<(u32, bool)>],
    sos: BidiClass,
    level: u8,
) {
    // BD16.
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let mut stack: Vec<(u32, usize)> = Vec::with_capacity(MAX_BRACKETS);
    for (k, b) in info.iter().enumerate() {
        let Some((id, open)) = *b else { continue };
        if t[k] != ON {
            continue;
        }
        if open {
            if stack.len() == MAX_BRACKETS {
                break;
            }
            stack.push((id, k));
        } else if let Some(s) = stack.iter().rposition(|&(o, _)| o == id) {
            pairs.push((stack[s].1, k));
            stack.truncate(s);
        }
    }
    pairs.sort_unstable();
    let e = dir_of(level);
    for (o, c) in pairs {
        let mut found_e = false;
        let mut found_other = false;
        for &x in &t[o + 1..c] {
            match strong_dir(x) {
                Some(d) if d == e => {
                    found_e = true;
                    break;
                }
                Some(_) => found_other = true,
                None => {}
            }
        }
        let new = if found_e {
            Some(e)
        } else if found_other {
            let before = t[..o]
                .iter()
                .rev()
                .find_map(|&x| strong_dir(x))
                .unwrap_or(sos);
            Some(if before == e { e } else { before })
        } else {
            None
        };
        if let Some(d) = new {
            for p in [o, c] {
                t[p] = d;
                let mut q = p + 1;
                while q < t.len() && orig[q] == NSM {
                    t[q] = d;
                    q += 1;
                }
            }
        }
    }
}

/// N1, N2.
fn neutrals(t: &mut [BidiClass], sos: BidiClass, eos: BidiClass, level: u8) {
    let n = t.len();
    let e = dir_of(level);
    let mut i = 0;
    while i < n {
        if !t[i].is_ni() {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && t[i].is_ni() {
            i += 1;
        }
        let before = if start == 0 {
            sos
        } else {
            strong_dir(t[start - 1]).unwrap_or(e)
        };
        let after = if i == n {
            eos
        } else {
            strong_dir(t[i]).unwrap_or(e)
        };
        let d = if before == after { before } else { e };
        t[start..i].fill(d);
    }
}

impl BidiParagraph {
    /// Résout un texte.
    #[must_use]
    pub fn new(text: &[char], dir: Direction) -> Self {
        let classes: Vec<BidiClass> = text.iter().map(|&c| bidi_class(c)).collect();
        let info: Vec<Option<(u32, bool)>> = text
            .iter()
            .map(|&c| {
                bracket_raw(c).map(|(pair, open)| {
                    let id = if open { c as u32 } else { pair };
                    (bracket_id(id), open)
                })
            })
            .collect();
        Self::resolve(classes, &info, dir)
    }

    /// Résout une suite de classes (sans crochets appariés), comme le
    /// fichier de conformité `BidiTest.txt`.
    #[must_use]
    pub fn from_classes(classes: &[BidiClass], dir: Direction) -> Self {
        Self::resolve(classes.to_vec(), &vec![None; classes.len()], dir)
    }

    fn resolve(classes: Vec<BidiClass>, info: &[Option<(u32, bool)>], dir: Direction) -> Self {
        let n = classes.len();
        let mut levels = vec![0u8; n];
        let mut paragraphs = Vec::new();
        let mut start = 0;
        while start < n || (n == 0 && paragraphs.is_empty()) {
            // P1 : le séparateur de paragraphe reste dans son paragraphe.
            let end = classes[start..]
                .iter()
                .position(|&c| c == B)
                .map_or(n, |p| start + p + 1);
            let para = match dir {
                Direction::Ltr => 0,
                Direction::Rtl => 1,
                Direction::Auto => first_strong(&classes, start..end).unwrap_or(0),
            };
            if end > start {
                resolve_paragraph(
                    &classes[start..end],
                    &info[start..end],
                    para,
                    &mut levels[start..end],
                );
            }
            paragraphs.push((end, para));
            if end == start {
                break;
            }
            start = end;
        }
        Self {
            classes,
            levels,
            paragraphs,
        }
    }

    /// Niveau du paragraphe qui contient l'indice `i` (le dernier au-delà).
    #[must_use]
    pub fn paragraph_level(&self, i: usize) -> u8 {
        // Paragraphes triés par fin : recherche dichotomique.
        let k = self.paragraphs.partition_point(|&(end, _)| end <= i);
        self.paragraphs
            .get(k)
            .or(self.paragraphs.last())
            .map_or(0, |&(_, l)| l)
    }

    /// Niveaux résolus de tout le texte, avant L1.
    #[must_use]
    pub fn levels(&self) -> &[u8] {
        &self.levels
    }

    /// Niveaux d'une ligne `range` (dans un même paragraphe), après L1.
    /// Une plage hors du texte est ramenée à ses bornes.
    #[must_use]
    pub fn line_levels(&self, range: Range<usize>) -> Vec<u8> {
        let end = range.end.min(self.levels.len());
        let start = range.start.min(end);
        let mut out = self.levels[start..end].to_vec();
        let mut trailing = true;
        // Une ligne est dans un seul paragraphe : son niveau, une fois.
        let para = self.paragraph_level(start);
        for i in (start..end).rev() {
            let c = self.classes[i];
            match c {
                S | B => {
                    out[i - start] = para;
                    trailing = true;
                }
                WS | LRI | RLI | FSI | PDI | RLE | LRE | RLO | LRO | PDF | BN if trailing => {
                    out[i - start] = para;
                }
                _ => trailing = false,
            }
        }
        out
    }

    /// Ordre visuel d'une ligne (L2) : indices logiques de gauche à
    /// droite.
    #[must_use]
    pub fn visual_order(&self, range: Range<usize>) -> Vec<usize> {
        let end = range.end.min(self.levels.len());
        let start = range.start.min(end);
        reorder_levels(&self.line_levels(start..end))
            .into_iter()
            .map(|i| start + i)
            .collect()
    }
}

/// L2 sur une suite de niveaux : de chaque niveau le plus haut jusqu'au
/// plus bas niveau impair, renverse toute suite contiguë à ce niveau ou
/// au-dessus. Renvoie les indices de `levels` de gauche à droite.
#[must_use]
pub fn reorder_levels(levels: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let Some(&max) = levels.iter().max() else {
        return order;
    };
    let min_odd = levels
        .iter()
        .copied()
        .filter(|l| l % 2 == 1)
        .min()
        .unwrap_or(u8::MAX);
    // Les niveaux suivent `order` pendant les renversements.
    let mut lv = levels.to_vec();
    let mut level = max;
    while level >= min_odd && level > 0 {
        let mut i = 0;
        while i < lv.len() {
            if lv[i] < level {
                i += 1;
                continue;
            }
            let s = i;
            while i < lv.len() && lv[i] >= level {
                i += 1;
            }
            order[s..i].reverse();
            lv[s..i].reverse();
        }
        level -= 1;
    }
    order
}

/// Résout un paragraphe (X1 à I2) dans `levels`.
fn resolve_paragraph(
    classes: &[BidiClass],
    info: &[Option<(u32, bool)>],
    para: u8,
    levels: &mut [u8],
) {
    let pdis = matching_pdis(classes);
    let mut t = classes.to_vec();
    explicit(classes, &pdis, para, &mut t, levels);
    for seq in sequences(classes, &pdis, levels, para) {
        let mut st: Vec<BidiClass> = seq.idx.iter().map(|&i| t[i]).collect();
        let orig: Vec<BidiClass> = seq.idx.iter().map(|&i| classes[i]).collect();
        let bi: Vec<Option<(u32, bool)>> = seq.idx.iter().map(|&i| info[i]).collect();
        weak(&mut st, seq.sos);
        brackets(&mut st, &orig, &bi, seq.sos, seq.level);
        neutrals(&mut st, seq.sos, seq.eos, seq.level);
        // I1, I2.
        for (k, &i) in seq.idx.iter().enumerate() {
            let l = levels[i];
            let up = match (l.is_multiple_of(2), st[k]) {
                (true, R) => 1,
                (true, AN | EN) => 2,
                (false, L | EN | AN) => 1,
                _ => 0,
            };
            levels[i] = l.saturating_add(up);
        }
    }
    // Caractères retirés : niveau du précédent (celui du paragraphe en tête).
    let mut prev = para;
    for (i, &c) in classes.iter().enumerate() {
        if c.is_removed() {
            levels[i] = prev;
        } else {
            prev = levels[i];
        }
    }
}
