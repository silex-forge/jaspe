//! Aides des tests : constructeur de polices TrueType minimales (head,
//! hhea, maxp, hmtx, cmap 12, loca, glyf, kern), enregistreur de contours.
#![allow(
    dead_code,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

pub mod otl;
pub mod var;

use silex_text::OutlineSink;

/// Glyphe de test.
pub enum Glyph {
    Empty {
        advance: u16,
    },
    /// Contours de points (x, y, sur la courbe).
    Simple {
        contours: Vec<Vec<(i16, i16, bool)>>,
        advance: u16,
    },
    /// Composants (glyphe, dx, dy, échelle).
    Composite {
        parts: Vec<(u16, i16, i16, Option<f32>)>,
        advance: u16,
    },
    /// Octets `glyf` tels quels.
    Raw(Vec<u8>, u16),
}

pub struct FontBuilder {
    upem: u16,
    glyphs: Vec<Glyph>,
    map: Vec<(u32, u16)>,
    kern: Vec<(u16, u16, i16)>,
    gpos: Option<Gpos>,
    metrics: Option<u16>,
    overrides: Vec<([u8; 4], Vec<u8>)>,
}

fn be16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn be32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}

impl FontBuilder {
    pub fn new(upem: u16) -> Self {
        Self {
            upem,
            glyphs: Vec::new(),
            map: Vec::new(),
            kern: Vec::new(),
            gpos: None,
            metrics: None,
            overrides: Vec::new(),
        }
    }

    pub fn glyph(&mut self, g: Glyph) {
        self.glyphs.push(g);
    }

    pub fn map(&mut self, c: char, gid: u16) {
        self.map.push((c as u32, gid));
    }

    /// Seuls les `k` premiers glyphes ont une avance propre.
    pub fn short_metrics(&mut self, k: u16) {
        self.metrics = Some(k);
    }

    /// Remplace (ou ajoute) une table.
    pub fn table(&mut self, tag: [u8; 4], data: Vec<u8>) {
        self.overrides.push((tag, data));
    }

    pub fn gpos(&mut self, g: Gpos) {
        self.gpos = Some(g);
    }

    pub fn kern(&mut self, l: u16, r: u16, v: i16) {
        self.kern.push((l, r, v));
    }

    fn glyf(&self) -> (Vec<u8>, Vec<u32>) {
        let mut glyf = Vec::new();
        let mut loca = vec![0u32];
        for g in &self.glyphs {
            match g {
                Glyph::Empty { .. } => {}
                Glyph::Raw(b, _) => glyf.extend_from_slice(b),
                Glyph::Simple { contours, .. } => {
                    let pts: Vec<_> = contours.iter().flatten().collect();
                    let xs = pts.iter().map(|p| p.0);
                    let ys = pts.iter().map(|p| p.1);
                    be16(&mut glyf, contours.len() as u16);
                    for v in [xs.clone().min(), ys.clone().min(), xs.max(), ys.max()] {
                        be16(&mut glyf, v.unwrap_or(0) as u16);
                    }
                    let mut end = 0usize;
                    for c in contours {
                        end += c.len();
                        be16(&mut glyf, (end - 1) as u16);
                    }
                    be16(&mut glyf, 0); // instructions
                    for p in &pts {
                        glyf.push(u8::from(p.2));
                    }
                    let (mut px, mut py) = (0i16, 0i16);
                    for p in &pts {
                        be16(&mut glyf, (p.0 - px) as u16);
                        px = p.0;
                    }
                    for p in &pts {
                        be16(&mut glyf, (p.1 - py) as u16);
                        py = p.1;
                    }
                }
                Glyph::Composite { parts, .. } => {
                    be16(&mut glyf, 0xffff);
                    for _ in 0..4 {
                        be16(&mut glyf, 0);
                    }
                    for (i, (gid, dx, dy, scale)) in parts.iter().enumerate() {
                        let mut flags = 0x0001 | 0x0002; // mots, valeurs x/y
                        if scale.is_some() {
                            flags |= 0x0008;
                        }
                        if i + 1 < parts.len() {
                            flags |= 0x0020;
                        }
                        be16(&mut glyf, flags);
                        be16(&mut glyf, *gid);
                        be16(&mut glyf, *dx as u16);
                        be16(&mut glyf, *dy as u16);
                        if let Some(s) = scale {
                            be16(&mut glyf, (s * 16384.0) as i16 as u16);
                        }
                    }
                }
            }
            if glyf.len() % 2 == 1 {
                glyf.push(0);
            }
            loca.push(glyf.len() as u32);
        }
        (glyf, loca)
    }

    pub fn build(&self) -> Vec<u8> {
        let n = self.glyphs.len() as u16;
        let advance = |g: &Glyph| match g {
            Glyph::Empty { advance }
            | Glyph::Simple { advance, .. }
            | Glyph::Composite { advance, .. }
            | Glyph::Raw(_, advance) => *advance,
        };
        let mut head = Vec::new();
        be32(&mut head, 0x0001_0000);
        be32(&mut head, 0x0001_0000);
        be32(&mut head, 0);
        be32(&mut head, 0x5F0F_3CF5);
        be16(&mut head, 0);
        be16(&mut head, self.upem);
        head.extend_from_slice(&[0; 16]);
        head.extend_from_slice(&[0; 8]); // englobant
        be16(&mut head, 0);
        be16(&mut head, 8);
        be16(&mut head, 2);
        be16(&mut head, 1); // loca longue
        be16(&mut head, 0);
        let mut hhea = Vec::new();
        be32(&mut hhea, 0x0001_0000);
        be16(&mut hhea, 800);
        be16(&mut hhea, (-200i16) as u16);
        be16(&mut hhea, 90);
        hhea.extend_from_slice(&[0; 22]);
        be16(&mut hhea, 0);
        let k = self.metrics.unwrap_or(n);
        be16(&mut hhea, k);
        let mut maxp = Vec::new();
        be32(&mut maxp, 0x0000_5000);
        be16(&mut maxp, n);
        let mut hmtx = Vec::new();
        for (i, g) in self.glyphs.iter().enumerate() {
            if i < usize::from(k) {
                be16(&mut hmtx, advance(g));
            }
            // Approche gauche reconnaissable, distincte de toute avance.
            be16(&mut hmtx, 0x7777);
        }
        let mut cmap = Vec::new();
        be16(&mut cmap, 0);
        be16(&mut cmap, 1);
        be16(&mut cmap, 3);
        be16(&mut cmap, 10);
        be32(&mut cmap, 12);
        let mut map = self.map.clone();
        map.sort_unstable();
        be16(&mut cmap, 12);
        be16(&mut cmap, 0);
        be32(&mut cmap, 16 + 12 * map.len() as u32);
        be32(&mut cmap, 0);
        be32(&mut cmap, map.len() as u32);
        for (c, g) in &map {
            be32(&mut cmap, *c);
            be32(&mut cmap, *c);
            be32(&mut cmap, u32::from(*g));
        }
        let (glyf, loca_v) = self.glyf();
        let mut loca = Vec::new();
        for o in loca_v {
            be32(&mut loca, o);
        }
        let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
            (*b"cmap", cmap),
            (*b"glyf", glyf),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"loca", loca),
            (*b"maxp", maxp),
        ];
        if !self.kern.is_empty() {
            let mut k = Vec::new();
            be16(&mut k, 0);
            be16(&mut k, 1);
            be16(&mut k, 0);
            be16(&mut k, (14 + 6 * self.kern.len()) as u16);
            be16(&mut k, 0x0001);
            be16(&mut k, self.kern.len() as u16);
            be16(&mut k, 0);
            be16(&mut k, 0);
            be16(&mut k, 0);
            let mut pairs = self.kern.clone();
            pairs.sort_unstable();
            for (l, r, v) in pairs {
                be16(&mut k, l);
                be16(&mut k, r);
                be16(&mut k, v as u16);
            }
            tables.push((*b"kern", k));
        }
        if let Some(g) = &self.gpos {
            tables.push((*b"GPOS", g.build()));
        }
        for (tag, data) in &self.overrides {
            tables.retain(|t| t.0 != *tag);
            tables.push((*tag, data.clone()));
        }
        tables.sort_by_key(|t| t.0);
        let mut out = Vec::new();
        be32(&mut out, 0x0001_0000);
        be16(&mut out, tables.len() as u16);
        out.extend_from_slice(&[0; 6]);
        let mut offset = 12 + 16 * tables.len();
        let mut body = Vec::new();
        let last = tables.len() - 1;
        for (i, (tag, t)) in tables.iter().enumerate() {
            out.extend_from_slice(tag);
            be32(&mut out, 0);
            be32(&mut out, offset as u32);
            be32(&mut out, t.len() as u32);
            body.extend_from_slice(t);
            offset += t.len();
            // Alignement sur 4 octets, sauf après la dernière table.
            while i != last && body.len() % 4 != 0 {
                body.push(0);
                offset += 1;
            }
        }
        out.extend_from_slice(&body);
        out
    }
}

/// Position d'une table dans une police construite.
pub fn table_range(data: &[u8], tag: &[u8; 4]) -> std::ops::Range<usize> {
    let n = usize::from(u16::from_be_bytes([data[4], data[5]]));
    for i in 0..n {
        let rec = 12 + 16 * i;
        if &data[rec..rec + 4] == tag {
            let off = u32::from_be_bytes(data[rec + 8..rec + 12].try_into().unwrap()) as usize;
            let len = u32::from_be_bytes(data[rec + 12..rec + 16].try_into().unwrap()) as usize;
            return off..off + len;
        }
    }
    panic!("table absente")
}

/// Segment enregistré.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seg {
    Move(i32, i32),
    Line(i32, i32),
    Quad(i32, i32, i32, i32),
}

#[derive(Default, Debug)]
pub struct Recorder {
    pub segs: Vec<Seg>,
    pub closes: usize,
}

impl Recorder {
    /// Points de passage (hors contrôles).
    pub fn on_curve_points(&self) -> Vec<(i32, i32)> {
        self.segs
            .iter()
            .map(|s| match *s {
                Seg::Move(x, y) | Seg::Line(x, y) | Seg::Quad(_, _, x, y) => (x, y),
            })
            .collect()
    }
}

impl OutlineSink for Recorder {
    fn move_to(&mut self, x: i32, y: i32) {
        self.segs.push(Seg::Move(x, y));
    }
    fn line_to(&mut self, x: i32, y: i32) {
        self.segs.push(Seg::Line(x, y));
    }
    fn quad_to(&mut self, cx: i32, cy: i32, x: i32, y: i32) {
        self.segs.push(Seg::Quad(cx, cy, x, y));
    }
    fn close(&mut self) {
        self.closes += 1;
    }
}

/// GPOS de test. Fonction `kern` → recherches 1, 0, 1 (désordre et
/// doublon) et 3 ; fonction `mkmk` → recherche 2, qui ne doit pas compter.
/// 0 : extension → paires (format 1, couverture en plages, `extra`
/// couverts sans jeu de paires) ; 1 : classes (format 2) puis `shadow`
/// (paires, ne s'appliquent que si les classes ne couvrent pas le premier
/// glyphe) ; 2 : `ignored` ; 3 : ajustement simple (type 1) de `single`.
pub struct Gpos {
    /// (gauche, droite, avance) du format 1.
    pub pairs: Vec<(u16, u16, i16)>,
    /// Glyphes couverts par le format 1 au-delà de ses jeux de paires.
    pub extra: Vec<u16>,
    /// Glyphe → classe 1 (tous couverts ; la table de classes s'arrête au
    /// dernier glyphe de classe non nulle).
    pub class1: Vec<(u16, u16)>,
    /// Glyphe → classe 2.
    pub class2: Vec<(u16, u16)>,
    /// Valeurs [classe 1][classe 2].
    pub values: Vec<Vec<i16>>,
    /// Seconde sous-table de la recherche des classes.
    pub shadow: Vec<(u16, u16, i16)>,
    /// Paires de la fonction ignorée.
    pub ignored: Vec<(u16, u16, i16)>,
    /// Ajustement simple (type 1) dans la fonction `kern`.
    pub single: (u16, i16),
}

/// Couverture de format 1.
fn coverage1(glyphs: &[u16]) -> Vec<u8> {
    let mut c = Vec::new();
    be16(&mut c, 1);
    be16(&mut c, glyphs.len() as u16);
    for &g in glyphs {
        be16(&mut c, g);
    }
    c
}

/// Couverture de format 2 : glyphes consécutifs fusionnés en plages.
fn coverage2(glyphs: &[u16]) -> Vec<u8> {
    let mut ranges: Vec<(u16, u16, u16)> = Vec::new();
    for (i, &g) in glyphs.iter().enumerate() {
        match ranges.last_mut() {
            Some(r) if r.1 + 1 == g => r.1 = g,
            _ => ranges.push((g, g, i as u16)),
        }
    }
    let mut c = Vec::new();
    be16(&mut c, 2);
    be16(&mut c, ranges.len() as u16);
    for (a, b, i) in ranges {
        be16(&mut c, a);
        be16(&mut c, b);
        be16(&mut c, i);
    }
    c
}

/// PairPos format 1, valeurs XPlacement (0) + XAdvance.
fn pair_pos1(pairs: &[(u16, u16, i16)], extra: &[u16], ranges: bool) -> Vec<u8> {
    let mut pairs = pairs.to_vec();
    pairs.sort_unstable();
    let mut firsts: Vec<u16> = pairs.iter().map(|p| p.0).collect();
    firsts.dedup();
    let head = 10 + 2 * firsts.len();
    let mut sets = Vec::new();
    let mut offs = Vec::new();
    for &f in &firsts {
        offs.push((head + sets.len()) as u16);
        let recs: Vec<_> = pairs.iter().filter(|p| p.0 == f).collect();
        be16(&mut sets, recs.len() as u16);
        for r in recs {
            be16(&mut sets, r.1);
            be16(&mut sets, 0);
            be16(&mut sets, r.2 as u16);
        }
    }
    let mut t = Vec::new();
    be16(&mut t, 1);
    be16(&mut t, (head + sets.len()) as u16);
    be16(&mut t, 0x0005);
    be16(&mut t, 0);
    be16(&mut t, firsts.len() as u16);
    for o in offs {
        be16(&mut t, o);
    }
    t.extend(sets);
    let mut covered = firsts.clone();
    covered.extend_from_slice(extra);
    t.extend(if ranges {
        coverage2(&covered)
    } else {
        coverage1(&covered)
    });
    t
}

impl Gpos {
    /// PairPos format 2 : couverture en plages, classes 1 en format 1,
    /// classes 2 en format 2.
    fn pair_pos2(&self) -> Vec<u8> {
        let n1 = self.values.len();
        let n2 = self.values.first().map_or(0, Vec::len);
        let mut recs = Vec::new();
        for row in &self.values {
            for &v in row {
                be16(&mut recs, v as u16);
            }
        }
        let mut c1 = self.class1.clone();
        c1.sort_unstable();
        let mut c2 = self.class2.clone();
        c2.sort_unstable();
        let glyphs: Vec<u16> = c1.iter().map(|c| c.0).collect();
        let cov = coverage2(&glyphs);
        let classed: Vec<u16> = c1.iter().filter(|c| c.1 != 0).map(|c| c.0).collect();
        let (lo, hi) = (classed[0], *classed.last().unwrap());
        let mut cd1 = Vec::new();
        be16(&mut cd1, 1);
        be16(&mut cd1, lo);
        be16(&mut cd1, hi - lo + 1);
        for g in lo..=hi {
            be16(&mut cd1, c1.iter().find(|c| c.0 == g).map_or(0, |c| c.1));
        }
        let mut cd2 = Vec::new();
        be16(&mut cd2, 2);
        be16(&mut cd2, c2.len() as u16);
        for (g, c) in &c2 {
            be16(&mut cd2, *g);
            be16(&mut cd2, *g);
            be16(&mut cd2, *c);
        }
        let base = 16 + recs.len();
        let mut t = Vec::new();
        be16(&mut t, 2);
        be16(&mut t, base as u16);
        be16(&mut t, 0x0004);
        be16(&mut t, 0);
        be16(&mut t, (base + cov.len()) as u16);
        be16(&mut t, (base + cov.len() + cd1.len()) as u16);
        be16(&mut t, n1 as u16);
        be16(&mut t, n2 as u16);
        t.extend(recs);
        t.extend(cov);
        t.extend(cd1);
        t.extend(cd2);
        t
    }

    fn lookup(kind: u16, subs: &[Vec<u8>]) -> Vec<u8> {
        let mut l = Vec::new();
        be16(&mut l, kind);
        be16(&mut l, 0);
        be16(&mut l, subs.len() as u16);
        let mut at = 6 + 2 * subs.len();
        for s in subs {
            be16(&mut l, at as u16);
            at += s.len();
        }
        for s in subs {
            l.extend_from_slice(s);
        }
        l
    }

    pub fn build(&self) -> Vec<u8> {
        let mut ext = Vec::new();
        be16(&mut ext, 1);
        be16(&mut ext, 2);
        be32(&mut ext, 8);
        ext.extend(pair_pos1(&self.pairs, &self.extra, true));
        let mut single = Vec::new();
        be16(&mut single, 1);
        be16(&mut single, 8);
        be16(&mut single, 0x0004);
        be16(&mut single, self.single.1 as u16);
        single.extend(coverage1(&[self.single.0]));
        let lookups = [
            Self::lookup(9, &[ext]),
            Self::lookup(2, &[self.pair_pos2(), pair_pos1(&self.shadow, &[], false)]),
            Self::lookup(2, &[pair_pos1(&self.ignored, &[], false)]),
            Self::lookup(1, &[single]),
        ];
        let mut ll = Vec::new();
        be16(&mut ll, lookups.len() as u16);
        let mut at = 2 + 2 * lookups.len();
        for l in &lookups {
            be16(&mut ll, at as u16);
            at += l.len();
        }
        for l in &lookups {
            ll.extend_from_slice(l);
        }
        let features: [(&[u8; 4], &[u16]); 2] = [(b"kern", &[1, 0, 1, 3]), (b"mkmk", &[2])];
        let mut fl = Vec::new();
        be16(&mut fl, features.len() as u16);
        let mut at = 2 + 6 * features.len();
        for (tag, idx) in features {
            fl.extend_from_slice(tag);
            be16(&mut fl, at as u16);
            at += 4 + 2 * idx.len();
        }
        for (_, idx) in features {
            be16(&mut fl, 0);
            be16(&mut fl, idx.len() as u16);
            for &i in idx {
                be16(&mut fl, i);
            }
        }
        let mut g = Vec::new();
        be16(&mut g, 1);
        be16(&mut g, 0);
        be16(&mut g, 10);
        be16(&mut g, 12);
        be16(&mut g, (12 + fl.len()) as u16);
        be16(&mut g, 0); // liste des systèmes d'écriture vide
        g.extend(fl);
        g.extend(ll);
        g
    }
}
