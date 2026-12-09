//! Constructeur de tables de mise en forme OpenType minimales (GSUB, GPOS,
//! GDEF) pour les tests : une écriture `DFLT`, un système de langue par
//! défaut qui porte toutes les fonctions.
#![allow(dead_code, clippy::cast_possible_truncation)]

/// Bloc d'octets dont les décalages 16 bits pointent vers des enfants
/// ajoutés à la fin.
#[derive(Default, Clone)]
pub struct Blob {
    pub b: Vec<u8>,
}

impl Blob {
    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.b.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn i16(&mut self, v: i16) -> &mut Self {
        self.u16(v as u16)
    }
    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.b.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn tag(&mut self, t: &[u8; 4]) -> &mut Self {
        self.b.extend_from_slice(t);
        self
    }
    /// Place un décalage nul à remplir, rend sa position.
    pub fn hole(&mut self) -> usize {
        self.u16(0);
        self.b.len() - 2
    }
    /// Ajoute `child` à la fin et écrit son décalage (depuis `base`) en
    /// `at`.
    pub fn put(&mut self, at: usize, base: usize, child: &[u8]) {
        let off = (self.b.len() - base) as u16;
        self.b[at..at + 2].copy_from_slice(&off.to_be_bytes());
        self.b.extend_from_slice(child);
    }
}

pub fn coverage(glyphs: &[u16]) -> Vec<u8> {
    let mut g = glyphs.to_vec();
    g.sort_unstable();
    g.dedup();
    let mut b = Blob::default();
    b.u16(1).u16(g.len() as u16);
    for x in g {
        b.u16(x);
    }
    b.b
}

/// Définition de classes (format 2, une plage par glyphe).
pub fn class_def(classes: &[(u16, u16)]) -> Vec<u8> {
    let mut c = classes.to_vec();
    c.sort_unstable();
    let mut b = Blob::default();
    b.u16(2).u16(c.len() as u16);
    for (g, k) in c {
        b.u16(g).u16(g).u16(k);
    }
    b.b
}

/// Substitution simple, format 2.
pub fn single(map: &[(u16, u16)]) -> Vec<u8> {
    let mut m = map.to_vec();
    m.sort_unstable();
    let mut b = Blob::default();
    b.u16(2);
    let cov = b.hole();
    b.u16(m.len() as u16);
    for (_, to) in &m {
        b.u16(*to);
    }
    let firsts: Vec<u16> = m.iter().map(|x| x.0).collect();
    b.put(cov, 0, &coverage(&firsts));
    b.b
}

/// Substitution simple, format 1 (delta).
pub fn single_delta(glyphs: &[u16], delta: i16) -> Vec<u8> {
    let mut b = Blob::default();
    b.u16(1);
    let cov = b.hole();
    b.i16(delta);
    b.put(cov, 0, &coverage(glyphs));
    b.b
}

/// Substitution multiple.
pub fn multiple(map: &[(u16, Vec<u16>)]) -> Vec<u8> {
    let mut m = map.to_vec();
    m.sort_unstable();
    let mut b = Blob::default();
    b.u16(1);
    let cov = b.hole();
    b.u16(m.len() as u16);
    let holes: Vec<usize> = m.iter().map(|_| b.hole()).collect();
    for ((_, seq), h) in m.iter().zip(holes) {
        let mut s = Blob::default();
        s.u16(seq.len() as u16);
        for g in seq {
            s.u16(*g);
        }
        b.put(h, 0, &s.b);
    }
    let firsts: Vec<u16> = m.iter().map(|x| x.0).collect();
    b.put(cov, 0, &coverage(&firsts));
    b.b
}

/// Ligatures : (composants, ligature), groupées par premier composant
/// dans l'ordre donné.
pub fn ligatures(ligs: &[(Vec<u16>, u16)]) -> Vec<u8> {
    let mut firsts: Vec<u16> = ligs.iter().map(|l| l.0[0]).collect();
    firsts.sort_unstable();
    firsts.dedup();
    let mut b = Blob::default();
    b.u16(1);
    let cov = b.hole();
    b.u16(firsts.len() as u16);
    let holes: Vec<usize> = firsts.iter().map(|_| b.hole()).collect();
    for (f, h) in firsts.iter().zip(holes) {
        let mine: Vec<&(Vec<u16>, u16)> = ligs.iter().filter(|l| l.0[0] == *f).collect();
        let mut set = Blob::default();
        set.u16(mine.len() as u16);
        let lh: Vec<usize> = mine.iter().map(|_| set.hole()).collect();
        for (l, h2) in mine.iter().zip(lh) {
            let mut lig = Blob::default();
            lig.u16(l.1).u16(l.0.len() as u16);
            for g in &l.0[1..] {
                lig.u16(*g);
            }
            set.put(h2, 0, &lig.b);
        }
        b.put(h, 0, &set.b);
    }
    b.put(cov, 0, &coverage(&firsts));
    b.b
}

/// Contexte chaîné, format 3 : couvertures arrière (la plus proche
/// d'abord), d'entrée, d'avant ; (index dans l'entrée, recherche).
pub fn chain3(
    back: &[Vec<u16>],
    input: &[Vec<u16>],
    ahead: &[Vec<u16>],
    recs: &[(u16, u16)],
) -> Vec<u8> {
    let mut b = Blob::default();
    b.u16(3).u16(back.len() as u16);
    let hb: Vec<usize> = back.iter().map(|_| b.hole()).collect();
    b.u16(input.len() as u16);
    let hi: Vec<usize> = input.iter().map(|_| b.hole()).collect();
    b.u16(ahead.len() as u16);
    let ha: Vec<usize> = ahead.iter().map(|_| b.hole()).collect();
    b.u16(recs.len() as u16);
    for (s, l) in recs {
        b.u16(*s).u16(*l);
    }
    for (list, holes) in [(back, hb), (input, hi), (ahead, ha)] {
        for (g, h) in list.iter().zip(holes) {
            b.put(h, 0, &coverage(g));
        }
    }
    b.b
}

/// Règle en contexte des formats 1 et 2 : arrière, entrée sans le
/// premier, avant (glyphes ou classes), enregistrements.
pub struct ChainRule {
    pub back: Vec<u16>,
    pub input: Vec<u16>,
    pub ahead: Vec<u16>,
    pub recs: Vec<(u16, u16)>,
}

fn rule_set(rules: &[&ChainRule]) -> Vec<u8> {
    let mut set = Blob::default();
    set.u16(rules.len() as u16);
    let hs: Vec<usize> = rules.iter().map(|_| set.hole()).collect();
    for (r, h) in rules.iter().zip(hs) {
        let mut x = Blob::default();
        x.u16(r.back.len() as u16);
        for g in &r.back {
            x.u16(*g);
        }
        x.u16(r.input.len() as u16 + 1);
        for g in &r.input {
            x.u16(*g);
        }
        x.u16(r.ahead.len() as u16);
        for g in &r.ahead {
            x.u16(*g);
        }
        x.u16(r.recs.len() as u16);
        for (s, l) in &r.recs {
            x.u16(*s).u16(*l);
        }
        set.put(h, 0, &x.b);
    }
    set.b
}

/// Contexte chaîné, format 1 : règles par premier glyphe.
pub fn chain1(rules: &[(u16, ChainRule)]) -> Vec<u8> {
    let mut firsts: Vec<u16> = rules.iter().map(|r| r.0).collect();
    firsts.sort_unstable();
    firsts.dedup();
    let mut b = Blob::default();
    b.u16(1);
    let cov = b.hole();
    b.u16(firsts.len() as u16);
    let hs: Vec<usize> = firsts.iter().map(|_| b.hole()).collect();
    for (f, h) in firsts.iter().zip(hs) {
        let mine: Vec<&ChainRule> = rules.iter().filter(|r| r.0 == *f).map(|r| &r.1).collect();
        b.put(h, 0, &rule_set(&mine));
    }
    b.put(cov, 0, &coverage(&firsts));
    b.b
}

/// Contexte chaîné, format 2 : couverture du premier glyphe, trois
/// définitions de classes (arrière, entrée, avant), règles par classe du
/// premier glyphe.
pub fn chain2(first: &[u16], defs: [&[(u16, u16)]; 3], rules: &[(u16, ChainRule)]) -> Vec<u8> {
    let classes = rules.iter().map(|r| r.0).max().map_or(0, |m| m + 1);
    let mut b = Blob::default();
    b.u16(2);
    let cov = b.hole();
    let hd = [b.hole(), b.hole(), b.hole()];
    b.u16(classes);
    let hs: Vec<usize> = (0..classes).map(|_| b.hole()).collect();
    for (c, h) in (0..classes).zip(hs) {
        let mine: Vec<&ChainRule> = rules.iter().filter(|r| r.0 == c).map(|r| &r.1).collect();
        if !mine.is_empty() {
            b.put(h, 0, &rule_set(&mine));
        }
    }
    b.put(cov, 0, &coverage(first));
    for (d, h) in defs.iter().zip(hd) {
        b.put(h, 0, &class_def(d));
    }
    b.b
}

/// Points d'attache d'une base, un par classe (absent : `None`).
pub type Anchors = Vec<Option<(i16, i16)>>;

fn anchor(x: i16, y: i16) -> Vec<u8> {
    let mut a = Blob::default();
    a.u16(1).i16(x).i16(y);
    a.b
}

/// Marque sur base (ou sur marque) : marques (glyphe, classe, x, y),
/// bases (glyphe, point par classe).
pub fn mark_base(
    marks: &[(u16, u16, i16, i16)],
    bases: &[(u16, Anchors)],
    classes: u16,
) -> Vec<u8> {
    let mut m = marks.to_vec();
    m.sort_unstable();
    let mut bs = bases.to_vec();
    bs.sort_unstable_by_key(|x| x.0);
    let mut b = Blob::default();
    b.u16(1);
    let mc = b.hole();
    let bc = b.hole();
    b.u16(classes);
    let ma = b.hole();
    let ba = b.hole();
    let mut marr = Blob::default();
    marr.u16(m.len() as u16);
    let hs: Vec<usize> = m
        .iter()
        .map(|x| {
            marr.u16(x.1);
            marr.hole()
        })
        .collect();
    for (x, h) in m.iter().zip(hs) {
        marr.put(h, 0, &anchor(x.2, x.3));
    }
    let mut barr = Blob::default();
    barr.u16(bs.len() as u16);
    let mut holes = Vec::new();
    for (_, pts) in &bs {
        for p in pts {
            holes.push((barr.hole(), *p));
        }
    }
    for (h, p) in holes {
        if let Some((x, y)) = p {
            barr.put(h, 0, &anchor(x, y));
        }
    }
    let mg: Vec<u16> = m.iter().map(|x| x.0).collect();
    let bg: Vec<u16> = bs.iter().map(|x| x.0).collect();
    b.put(mc, 0, &coverage(&mg));
    b.put(bc, 0, &coverage(&bg));
    b.put(ma, 0, &marr.b);
    b.put(ba, 0, &barr.b);
    b.b
}

/// Recherche : type, drapeaux, jeu de marques, sous-tables.
pub struct Lookup {
    pub kind: u16,
    pub flag: u16,
    pub mark_set: Option<u16>,
    pub subtables: Vec<Vec<u8>>,
}

pub fn lookup(kind: u16, subtables: Vec<Vec<u8>>) -> Lookup {
    Lookup {
        kind,
        flag: 0,
        mark_set: None,
        subtables,
    }
}

/// Table GSUB ou GPOS : fonctions (étiquette, recherches) et recherches ;
/// `extension` (7 ou 9) enveloppe chaque sous-table.
pub fn table(
    features: &[(&[u8; 4], Vec<u16>)],
    lookups: &[Lookup],
    extension: Option<u16>,
) -> Vec<u8> {
    let mut t = Blob::default();
    t.u32(0x0001_0000);
    let sl = t.hole();
    let fl = t.hole();
    let ll = t.hole();
    // ScriptList : DFLT → système de langue par défaut.
    let mut s = Blob::default();
    s.u16(1).tag(b"DFLT").u16(8);
    s.u16(4).u16(0);
    s.u16(0).u16(0xFFFF).u16(features.len() as u16);
    for i in 0..features.len() {
        s.u16(i as u16);
    }
    t.put(sl, 0, &s.b);
    let mut f = Blob::default();
    f.u16(features.len() as u16);
    let hs: Vec<usize> = features
        .iter()
        .map(|(tag, _)| {
            f.tag(tag);
            f.hole()
        })
        .collect();
    for ((_, ls), h) in features.iter().zip(hs) {
        let mut ft = Blob::default();
        ft.u16(0).u16(ls.len() as u16);
        for l in ls {
            ft.u16(*l);
        }
        f.put(h, 0, &ft.b);
    }
    t.put(fl, 0, &f.b);
    let mut l = Blob::default();
    l.u16(lookups.len() as u16);
    let hs: Vec<usize> = lookups.iter().map(|_| l.hole()).collect();
    for (lk, h) in lookups.iter().zip(hs) {
        let mut x = Blob::default();
        x.u16(extension.unwrap_or(lk.kind))
            .u16(lk.flag)
            .u16(lk.subtables.len() as u16);
        let sh: Vec<usize> = lk.subtables.iter().map(|_| x.hole()).collect();
        if let Some(ms) = lk.mark_set {
            x.u16(ms);
        }
        for (st, h2) in lk.subtables.iter().zip(sh) {
            match extension {
                Some(_) => {
                    let mut e = Blob::default();
                    // Deux octets de bourrage : le décalage 32 bits compte.
                    e.u16(1).u16(lk.kind).u32(10).u16(0xDEAD);
                    e.b.extend_from_slice(st);
                    x.put(h2, 0, &e.b);
                }
                None => x.put(h2, 0, st),
            }
        }
        l.put(h, 0, &x.b);
    }
    t.put(ll, 0, &l.b);
    t.b
}

/// GDEF 1.2 : classes de glyphes, jeux de marques.
pub fn gdef(classes: &[(u16, u16)], mark_sets: &[Vec<u16>]) -> Vec<u8> {
    let mut g = Blob::default();
    g.u16(1).u16(2);
    let gc = g.hole();
    g.u16(0).u16(0).u16(0);
    let ms = g.hole();
    g.put(gc, 0, &class_def(classes));
    if !mark_sets.is_empty() {
        let mut m = Blob::default();
        m.u16(1).u16(mark_sets.len() as u16);
        let start = m.b.len();
        let mut offs = Vec::new();
        for _ in mark_sets {
            offs.push(m.b.len());
            m.u32(0);
        }
        for (set, at) in mark_sets.iter().zip(offs) {
            let off = (m.b.len()) as u32;
            m.b[at..at + 4].copy_from_slice(&off.to_be_bytes());
            m.b.extend_from_slice(&coverage(set));
        }
        let _ = start;
        g.put(ms, 0, &m.b);
    }
    g.b
}
