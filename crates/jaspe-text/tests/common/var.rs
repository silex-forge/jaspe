//! Constructeurs des tables de variation pour les tests : `fvar`, `avar`,
//! `gvar`, `HVAR`. Coordonnées normalisées en F2Dot14 (1.0 = 16 384).
#![allow(dead_code, clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use super::otl::Blob;

/// Axe : étiquette, minimum, défaut, maximum (entiers).
pub fn fvar(axes: &[([u8; 4], i32, i32, i32)]) -> Vec<u8> {
    let mut b = Blob::default();
    b.u16(1)
        .u16(0)
        .u16(16)
        .u16(2)
        .u16(axes.len() as u16)
        .u16(20);
    b.u16(0).u16(4 + 4 * axes.len() as u16);
    for (tag, min, def, max) in axes {
        b.tag(tag)
            .u32((*min << 16) as u32)
            .u32((*def << 16) as u32)
            .u32((*max << 16) as u32)
            .u16(0)
            .u16(256);
    }
    b.b
}

/// Une carte de segments par axe : paires (de, vers).
pub fn avar(maps: &[Vec<(i16, i16)>]) -> Vec<u8> {
    let mut b = Blob::default();
    b.u16(1).u16(0).u16(0).u16(maps.len() as u16);
    for m in maps {
        b.u16(m.len() as u16);
        for (f, t) in m {
            b.i16(*f).i16(*t);
        }
    }
    b.b
}

/// Sommet d'une variation : embarqué, ou index dans les tuples partagés.
#[derive(Clone)]
pub enum Peak {
    Embedded(Vec<i16>),
    Shared(u16),
}

/// Variation d'un glyphe : sommet, région intermédiaire, points propres
/// (`None` : tous les points, ou les points partagés), écarts.
#[derive(Clone)]
pub struct Tuple {
    pub peak: Peak,
    pub inter: Option<(Vec<i16>, Vec<i16>)>,
    pub points: Option<Vec<u16>>,
    pub dx: Vec<i16>,
    pub dy: Vec<i16>,
}

pub fn tuple(peak: &[i16], dx: &[i16], dy: &[i16]) -> Tuple {
    Tuple {
        peak: Peak::Embedded(peak.to_vec()),
        inter: None,
        points: None,
        dx: dx.to_vec(),
        dy: dy.to_vec(),
    }
}

/// Variations d'un glyphe, avec points partagés éventuels.
#[derive(Clone, Default)]
pub struct GlyphVar {
    pub shared_points: Option<Vec<u16>>,
    pub tuples: Vec<Tuple>,
}

fn packed_points(b: &mut Blob, pts: &[u16]) {
    if pts.len() < 128 {
        b.b.push(pts.len() as u8);
    } else {
        b.u16(0x8000 | pts.len() as u16);
    }
    let mut prev = 0u16;
    // Alternance de suites d'octets et de mots, au plus 128 par suite.
    for chunk in pts.chunks(128) {
        let deltas: Vec<u16> = chunk
            .iter()
            .map(|&p| {
                let d = p - prev;
                prev = p;
                d
            })
            .collect();
        if deltas.iter().all(|&d| d < 256) {
            b.b.push((deltas.len() - 1) as u8);
            b.b.extend(deltas.iter().map(|&d| d as u8));
        } else {
            b.b.push(0x80 | (deltas.len() - 1) as u8);
            for d in deltas {
                b.u16(d);
            }
        }
    }
}

fn packed_deltas(b: &mut Blob, ds: &[i16]) {
    for chunk in ds.chunks(64) {
        let n = (chunk.len() - 1) as u8;
        if chunk.iter().all(|&d| d == 0) {
            b.b.push(0x80 | n);
        } else if chunk.iter().all(|&d| i8::try_from(d).is_ok()) {
            b.b.push(n);
            b.b.extend(chunk.iter().map(|&d| d as u8));
        } else {
            b.b.push(0x40 | n);
            for &d in chunk {
                b.i16(d);
            }
        }
    }
}

/// Table `gvar` : nombre d'axes, tuples partagés, variations par glyphe.
pub fn gvar(axes: usize, shared: &[Vec<i16>], glyphs: &[GlyphVar]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut offsets = vec![0u32];
    for g in glyphs {
        if !g.tuples.is_empty() {
            let mut d = Blob::default();
            let count = g.tuples.len() as u16 | if g.shared_points.is_some() { 0x8000 } else { 0 };
            d.u16(count);
            let data_off = d.hole();
            let mut body = Blob::default();
            if let Some(p) = &g.shared_points {
                packed_points(&mut body, p);
            }
            for t in &g.tuples {
                let start = body.b.len();
                if let Some(p) = &t.points {
                    packed_points(&mut body, p);
                }
                packed_deltas(&mut body, &t.dx);
                packed_deltas(&mut body, &t.dy);
                let size = (body.b.len() - start) as u16;
                let mut flags = 0u16;
                let mut extra = Blob::default();
                match &t.peak {
                    Peak::Embedded(p) => {
                        flags |= 0x8000;
                        for v in p {
                            extra.i16(*v);
                        }
                    }
                    Peak::Shared(i) => flags |= i,
                }
                if let Some((s, e)) = &t.inter {
                    flags |= 0x4000;
                    for v in s.iter().chain(e) {
                        extra.i16(*v);
                    }
                }
                if t.points.is_some() {
                    flags |= 0x2000;
                }
                // La taille ne compte pas les points partagés.
                d.u16(size).u16(flags);
                d.b.extend_from_slice(&extra.b);
            }
            let off = d.b.len() as u16;
            d.b[data_off..data_off + 2].copy_from_slice(&off.to_be_bytes());
            d.b.extend_from_slice(&body.b);
            data.extend_from_slice(&d.b);
            while data.len() % 2 != 0 {
                data.push(0);
            }
        }
        offsets.push(data.len() as u32);
    }
    let mut b = Blob::default();
    let header = 20 + 4 * offsets.len();
    let shared_len = 2 * axes * shared.len();
    b.u16(1).u16(0).u16(axes as u16).u16(shared.len() as u16);
    b.u32(header as u32);
    b.u16(glyphs.len() as u16).u16(1);
    b.u32((header + shared_len) as u32);
    for o in &offsets {
        b.u32(*o);
    }
    for t in shared {
        for v in t {
            b.i16(*v);
        }
    }
    b.b.extend_from_slice(&data);
    b.b
}

/// `HVAR` sans table de correspondance : un écart d'avance par glyphe et
/// par région ; régions (début, sommet, fin) par axe.
pub fn hvar(regions: &[Vec<(i16, i16, i16)>], deltas: &[Vec<i16>]) -> Vec<u8> {
    let axes = regions.first().map_or(0, Vec::len);
    let mut store = Blob::default();
    store.u16(1);
    let rl_at = store.b.len();
    store.u32(0).u16(1);
    let ivd_at = store.b.len();
    store.u32(0);
    let rl = store.b.len() as u32;
    store.b[rl_at..rl_at + 4].copy_from_slice(&rl.to_be_bytes());
    store.u16(axes as u16).u16(regions.len() as u16);
    for r in regions {
        for (s, p, e) in r {
            store.i16(*s).i16(*p).i16(*e);
        }
    }
    let ivd = store.b.len() as u32;
    store.b[ivd_at..ivd_at + 4].copy_from_slice(&ivd.to_be_bytes());
    // Tous les écarts en mots.
    store
        .u16(deltas.len() as u16)
        .u16(regions.len() as u16)
        .u16(regions.len() as u16);
    for i in 0..regions.len() {
        store.u16(i as u16);
    }
    for row in deltas {
        for d in row {
            store.i16(*d);
        }
    }
    let mut b = Blob::default();
    b.u16(1).u16(0).u32(20).u32(0).u32(0).u32(0);
    b.b.extend_from_slice(&store.b);
    b.b
}
