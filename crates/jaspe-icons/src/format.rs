//! Atlas binaire des icônes : écrit à la construction ([`encode`]), vérifié
//! en entier au chargement ([`Atlas::parse`]), lu à la demande.
//!
//! Disposition (petit-boutiste) :
//!
//! ```text
//! en-tête  "JPIC" · version u8 (1) · 0 u8 · nombre u16
//! index    nombre × (empreinte FNV-1a 64 du nom u64 · début u32 · longueur u32),
//!          empreintes strictement croissantes
//! icône    largeur u32 · hauteur u32 (unités, 24.8) · couches u16
//! couche   emplacement u8 (0..=3) · nature u8 (0 non nul, 1 pair-impair, 2 trait)
//!          [trait : épaisseur u32 · jointure u8 · bout u8 · limite u32] · contours u16
//! contour  fermé u8 (0/1) · sommets u16 (≥ 1) · sommets en écarts :
//!          varint(zigzag(dx) << 1 | snap_x) · varint(zigzag(dy) << 1 | snap_y)
//! ```
//!
//! Chaque icône occupe exactement sa longueur ; coordonnées dans
//! ±[`OUT_OF_RANGE_UNITS`] unités ; au plus [`MAX_LAYERS`] couches et
//! [`MAX_POINTS`] sommets par icône.

use alloc::vec::Vec;

use jaspe_geom::{Fixed, PointF};
use jaspe_raster::{FillRule, LineCap, LineJoin, StrokeStyle};
use jaspe_svg_subset::{
    Contour, Icon, Layer, LayerKind, MAX_LAYERS, MAX_POINTS, OUT_OF_RANGE_UNITS, Slot, Vertex,
};

use crate::IconError;

const MAGIC: &[u8; 4] = b"JPIC";
const VERSION: u8 = 1;
/// Nombre maximal d'icônes dans un atlas.
pub const MAX_ICONS: usize = 4_096;
const HEADER: usize = 8;
const ENTRY: usize = 16;

/// Empreinte FNV-1a 64 d'un nom d'icône.
#[must_use]
pub fn name_hash(name: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in name.as_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Identifiant d'une icône présente dans un atlas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IconId(pub(crate) u64);

impl IconId {
    /// Identifiant du nom `name` (son empreinte [`name_hash`]), calculable
    /// à la compilation : un jeu fermé d'icônes pré-rendues (profil de
    /// démarrage) se désigne ainsi sans atlas.
    #[must_use]
    pub const fn of(name: &str) -> Self {
        let b = name.as_bytes();
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut i = 0;
        while i < b.len() {
            h ^= b[i] as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
            i += 1;
        }
        Self(h)
    }
}

// ------------------------------------------------------------- écriture

fn put_u16(out: &mut Vec<u8>, v: usize) -> Result<(), IconError> {
    let v = u16::try_from(v).map_err(|_| IconError::TooLarge)?;
    out.extend_from_slice(&v.to_le_bytes());
    Ok(())
}

fn put_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}

#[allow(clippy::cast_possible_truncation)]
fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v & 0x7f) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

#[allow(clippy::cast_sign_loss)]
const fn zigzag(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

#[allow(clippy::cast_possible_truncation)]
fn encode_icon(out: &mut Vec<u8>, icon: &Icon) -> Result<(), IconError> {
    // Le format de l'atlas ne porte que des emplacements : un dessin aux
    // couleurs littérales (le logo) n'y entre pas.
    if !icon.colors.is_empty() || icon.layers.iter().any(|l| l.color.is_some()) {
        return Err(IconError::BadIcon);
    }
    put_i32(out, icon.width.raw());
    put_i32(out, icon.height.raw());
    put_u16(out, icon.layers.len())?;
    for l in &icon.layers {
        out.push(l.slot.index() as u8);
        match l.kind {
            LayerKind::Fill(FillRule::NonZero) => out.push(0),
            LayerKind::Fill(FillRule::EvenOdd) => out.push(1),
            LayerKind::Stroke(st) => {
                out.push(2);
                put_i32(out, st.width.raw());
                out.push(st.join as u8);
                out.push(st.cap as u8);
                put_i32(out, st.miter_limit.raw());
            }
        }
        put_u16(out, l.contours.len())?;
        for c in &l.contours {
            out.push(u8::from(c.closed));
            put_u16(out, c.vertices.len())?;
            let (mut px, mut py) = (0i64, 0i64);
            for v in &c.vertices {
                let (x, y) = (i64::from(v.point.x.raw()), i64::from(v.point.y.raw()));
                put_varint(out, zigzag(x - px) << 1 | u64::from(v.snap_x));
                put_varint(out, zigzag(y - py) << 1 | u64::from(v.snap_y));
                (px, py) = (x, y);
            }
        }
    }
    Ok(())
}

/// Écrit un atlas (à la construction). Les noms doivent être distincts
/// (et leurs empreintes aussi).
///
/// # Errors
/// [`IconError::TooLarge`] au-delà des bornes du format,
/// [`IconError::Duplicate`] pour deux noms de même empreinte ; toute icône
/// est relue par le vérificateur ([`IconError::BadIcon`] sinon).
pub fn encode(icons: &[(&str, &Icon)]) -> Result<Vec<u8>, IconError> {
    if icons.len() > MAX_ICONS {
        return Err(IconError::TooLarge);
    }
    let mut sorted: Vec<(u64, &Icon)> = icons.iter().map(|(n, i)| (name_hash(n), *i)).collect();
    sorted.sort_by_key(|(h, _)| *h);
    if sorted.windows(2).any(|w| w[0].0 == w[1].0) {
        return Err(IconError::Duplicate);
    }
    let mut payload = Vec::new();
    let mut index = Vec::with_capacity(sorted.len());
    let base = HEADER + ENTRY * sorted.len();
    for (h, icon) in &sorted {
        let start = payload.len();
        encode_icon(&mut payload, icon)?;
        let off = u32::try_from(base + start).map_err(|_| IconError::TooLarge)?;
        let len = u32::try_from(payload.len() - start).map_err(|_| IconError::TooLarge)?;
        index.push((*h, off, len));
    }
    let mut out = Vec::with_capacity(base + payload.len());
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.push(0);
    put_u16(&mut out, sorted.len())?;
    for (h, off, len) in index {
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(&off.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
    }
    out.extend_from_slice(&payload);
    Atlas::parse(&out)?;
    Ok(out)
}

// --------------------------------------------------------------- lecture

/// Curseur vérifié sur des octets.
struct Bytes<'a> {
    s: &'a [u8],
    pos: usize,
}

impl Bytes<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], IconError> {
        let end = self.pos.checked_add(N).ok_or(IconError::Truncated)?;
        let b = self.s.get(self.pos..end).ok_or(IconError::Truncated)?;
        self.pos = end;
        let mut out = [0u8; N];
        out.copy_from_slice(b);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, IconError> {
        Ok(self.take::<1>()?[0])
    }

    fn u16(&mut self) -> Result<usize, IconError> {
        Ok(usize::from(u16::from_le_bytes(self.take()?)))
    }

    fn i32(&mut self) -> Result<i32, IconError> {
        Ok(i32::from_le_bytes(self.take()?))
    }

    /// Entier variable d'au plus 5 octets (35 bits).
    fn varint(&mut self) -> Result<u64, IconError> {
        let mut v = 0u64;
        for i in 0..5 {
            let b = self.u8()?;
            v |= u64::from(b & 0x7f) << (7 * i);
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(IconError::BadIcon)
    }
}

#[allow(clippy::cast_possible_wrap)]
const fn unzigzag(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

fn coord(v: i64) -> Result<Fixed, IconError> {
    let lim = i64::from(OUT_OF_RANGE_UNITS) * 256;
    if v.abs() > lim {
        return Err(IconError::BadIcon);
    }
    Ok(Fixed::from_raw(
        i32::try_from(v).map_err(|_| IconError::BadIcon)?,
    ))
}

/// Relit une icône (toutes les vérifications du format).
fn decode_icon(s: &[u8]) -> Result<Icon, IconError> {
    let bad = IconError::BadIcon;
    let mut b = Bytes { s, pos: 0 };
    let (w, h) = (b.i32()?, b.i32()?);
    let lim = OUT_OF_RANGE_UNITS * 256;
    if !(1..=lim).contains(&w) || !(1..=lim).contains(&h) {
        return Err(bad);
    }
    let nl = b.u16()?;
    if nl > MAX_LAYERS {
        return Err(bad);
    }
    let mut points = 0usize;
    let mut layers = Vec::with_capacity(nl);
    for _ in 0..nl {
        let slot = *Slot::ALL.get(usize::from(b.u8()?)).ok_or(bad)?;
        let kind = match b.u8()? {
            0 => LayerKind::Fill(FillRule::NonZero),
            1 => LayerKind::Fill(FillRule::EvenOdd),
            2 => {
                let width = b.i32()?;
                let join = [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel];
                let cap = [LineCap::Butt, LineCap::Round, LineCap::Square];
                let join = *join.get(usize::from(b.u8()?)).ok_or(bad)?;
                let cap = *cap.get(usize::from(b.u8()?)).ok_or(bad)?;
                let miter = b.i32()?;
                if !(0..=lim).contains(&width) || !(256..=256_000).contains(&miter) {
                    return Err(bad);
                }
                LayerKind::Stroke(StrokeStyle {
                    width: Fixed::from_raw(width),
                    join,
                    cap,
                    miter_limit: Fixed::from_raw(miter),
                })
            }
            _ => return Err(bad),
        };
        let nc = b.u16()?;
        // Pas de réservation d'après l'en-tête : chaque contour a au moins
        // un sommet, la borne des sommets borne donc aussi les contours.
        let mut contours = Vec::new();
        for _ in 0..nc {
            let closed = match b.u8()? {
                0 => false,
                1 => true,
                _ => return Err(bad),
            };
            let nv = b.u16()?;
            points += nv;
            if nv == 0 || points > MAX_POINTS {
                return Err(bad);
            }
            let mut vertices = Vec::with_capacity(nv);
            let (mut x, mut y) = (0i64, 0i64);
            for _ in 0..nv {
                let (vx, vy) = (b.varint()?, b.varint()?);
                x += unzigzag(vx >> 1);
                y += unzigzag(vy >> 1);
                vertices.push(Vertex {
                    point: PointF::new(coord(x)?, coord(y)?),
                    snap_x: vx & 1 == 1,
                    snap_y: vy & 1 == 1,
                });
            }
            contours.push(Contour { closed, vertices });
        }
        layers.push(Layer {
            slot,
            color: None,
            kind,
            contours,
        });
    }
    if b.pos != s.len() {
        return Err(bad);
    }
    Ok(Icon {
        width: Fixed::from_raw(w),
        height: Fixed::from_raw(h),
        layers,
        colors: Vec::new(),
    })
}

/// Atlas chargé : octets empruntés (mémoire partagée en lecture seule),
/// index vérifié, chaque icône déjà relue une fois.
#[derive(Clone, Debug)]
pub struct Atlas<'a> {
    data: &'a [u8],
    index: Vec<(u64, usize, usize)>,
}

impl<'a> Atlas<'a> {
    /// Vérifie l'atlas entier.
    ///
    /// # Errors
    /// [`IconError`] à la première incohérence (en-tête, index, icône).
    pub fn parse(data: &'a [u8]) -> Result<Self, IconError> {
        let mut b = Bytes { s: data, pos: 0 };
        if &b.take::<4>()? != MAGIC {
            return Err(IconError::BadHeader);
        }
        if b.u8()? != VERSION || b.u8()? != 0 {
            return Err(IconError::BadHeader);
        }
        let n = b.u16()?;
        if n > MAX_ICONS {
            return Err(IconError::BadHeader);
        }
        let mut index: Vec<(u64, usize, usize)> = Vec::with_capacity(n);
        let payload_start = HEADER + ENTRY * n;
        let mut next = payload_start;
        for _ in 0..n {
            let h = u64::from_le_bytes(b.take()?);
            let off = u32::from_le_bytes(b.take()?) as usize;
            let len = u32::from_le_bytes(b.take()?) as usize;
            if index.last().is_some_and(|&(p, _, _)| p >= h) {
                return Err(IconError::BadIndex);
            }
            // Icônes contiguës, dans l'ordre de l'index : aucun recouvrement.
            let end = off.checked_add(len).ok_or(IconError::BadIndex)?;
            if off != next || end > data.len() {
                return Err(IconError::BadIndex);
            }
            next = end;
            index.push((h, off, len));
        }
        if next != data.len() {
            return Err(IconError::BadIndex);
        }
        let atlas = Self { data, index };
        for &(_, off, len) in &atlas.index {
            decode_icon(atlas.payload(off, len))?;
        }
        Ok(atlas)
    }

    fn payload(&self, off: usize, len: usize) -> &'a [u8] {
        self.data.get(off..off.saturating_add(len)).unwrap_or(&[])
    }

    /// Nombre d'icônes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// Atlas vide.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Identifiant de l'icône `name`, si l'atlas la contient.
    #[must_use]
    pub fn id(&self, name: &str) -> Option<IconId> {
        let h = name_hash(name);
        self.index
            .binary_search_by_key(&h, |&(k, _, _)| k)
            .ok()
            .map(|_| IconId(h))
    }

    /// Géométrie de l'icône `id`.
    ///
    /// # Errors
    /// [`IconError::Unknown`] si l'identifiant n'est pas dans cet atlas.
    pub fn icon(&self, id: IconId) -> Result<Icon, IconError> {
        let i = self
            .index
            .binary_search_by_key(&id.0, |&(k, _, _)| k)
            .map_err(|_| IconError::Unknown)?;
        let &(_, off, len) = self.index.get(i).ok_or(IconError::Unknown)?;
        decode_icon(self.payload(off, len))
    }
}
