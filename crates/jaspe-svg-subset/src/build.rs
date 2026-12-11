//! Parcours des éléments : pile de styles hérités (bornée), bornes de
//! comptage, construction des couches.

use alloc::vec::Vec;

use jaspe_geom::Fixed;
use jaspe_raster::{FillRule, LineCap, LineJoin, StrokeStyle};

use crate::math::round_i64;
use crate::number::{Cursor, exact, single};
use crate::path::{Pen, run};
use crate::transform::{self, Affine};
use crate::xml::{Attr, Event, Reader};
use crate::{
    Contour, ErrorKind, Icon, Layer, LayerKind, MAX_COLORS, MAX_DEPTH, MAX_ELEMENTS, MAX_LAYERS,
    MAX_POINTS, OUT_OF_RANGE_UNITS, Slot, SvgError,
};

/// Couleur lue : emplacement (gabarit) ou littérale `0xRRGGBB`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ink {
    Slot(Slot),
    Rgb(u32),
}

/// Épaisseur de trait maximale, en unités.
const MAX_STROKE: f64 = 1_024.0;

/// Style hérité d'un niveau.
#[derive(Clone, Copy)]
struct Style {
    m: Affine,
    fill: Option<Ink>,
    fill_hidden: bool,
    fill_rule: FillRule,
    stroke: Option<Ink>,
    stroke_width: f64,
    join: LineJoin,
    cap: LineCap,
    miter: f64,
}

impl Style {
    /// Valeurs initiales de SVG (remplissage noir, pas de trait).
    const INITIAL: Self = Self {
        m: Affine::IDENTITY,
        fill: Some(Ink::Slot(Slot::A)),
        fill_hidden: false,
        fill_rule: FillRule::NonZero,
        stroke: None,
        stroke_width: 1.0,
        join: LineJoin::Miter,
        cap: LineCap::Butt,
        miter: 4.0,
    };
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Svg,
    G,
    Path,
    Rect,
    Circle,
    Ellipse,
    Line,
    Polyline,
    Polygon,
}

impl Kind {
    fn from_name(n: &[u8]) -> Option<Self> {
        Some(match n {
            b"svg" => Self::Svg,
            b"g" => Self::G,
            b"path" => Self::Path,
            b"rect" => Self::Rect,
            b"circle" => Self::Circle,
            b"ellipse" => Self::Ellipse,
            b"line" => Self::Line,
            b"polyline" => Self::Polyline,
            b"polygon" => Self::Polygon,
            _ => return None,
        })
    }

    /// Attributs de géométrie propres à l'élément.
    fn geometry(self) -> &'static [&'static [u8]] {
        match self {
            Self::Svg => &[b"viewBox", b"width", b"height", b"version"],
            Self::G => &[],
            Self::Path => &[b"d"],
            Self::Rect => &[b"x", b"y", b"width", b"height", b"rx", b"ry"],
            Self::Circle => &[b"cx", b"cy", b"r"],
            Self::Ellipse => &[b"cx", b"cy", b"rx", b"ry"],
            Self::Line => &[b"x1", b"y1", b"x2", b"y2"],
            Self::Polyline | Self::Polygon => &[b"points"],
        }
    }

    const fn is_shape(self) -> bool {
        !matches!(self, Self::Svg | Self::G)
    }
}

/// Valeur d'un chiffre hexadécimal.
fn hex(c: u8) -> Option<u32> {
    char::from(c).to_digit(16)
}

/// Couleur littérale : `#rgb`, `#rrggbb`, `black`, `white`, `none`.
fn literal(v: &[u8]) -> Result<Option<Ink>, ErrorKind> {
    let rgb = match v {
        b"none" => return Ok(None),
        b"black" => 0,
        b"white" => 0x00ff_ffff,
        [b'#', d @ ..] if d.len() == 3 || d.len() == 6 => {
            let mut n = 0u32;
            for &c in d {
                n = (n << 4) | hex(c).ok_or(ErrorKind::BadPaint)?;
            }
            if d.len() == 3 {
                // #abc → #aabbcc
                let (r, g, b) = ((n >> 8) & 0xf, (n >> 4) & 0xf, n & 0xf);
                ((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11)
            } else {
                n
            }
        }
        _ => return Err(ErrorKind::BadPaint),
    };
    Ok(Some(Ink::Rgb(rgb)))
}

fn paint(v: &[u8], literal_colors: bool) -> Result<Option<Ink>, ErrorKind> {
    if literal_colors {
        return literal(v);
    }
    let mut low = [0u8; 8];
    if v.len() > low.len() {
        return Err(ErrorKind::BadPaint);
    }
    for (d, s) in low.iter_mut().zip(v) {
        *d = s.to_ascii_lowercase();
    }
    Ok(Some(Ink::Slot(match low.get(..v.len()).unwrap_or(&[]) {
        b"none" => return Ok(None),
        b"black" | b"#000" | b"#000000" => Slot::A,
        b"#2f88ff" => Slot::B,
        b"white" | b"#fff" | b"#ffffff" => Slot::C,
        b"#43ccf8" => Slot::D,
        _ => return Err(ErrorKind::BadPaint),
    })))
}

fn keyword<T: Copy>(v: &[u8], table: &[(&[u8], T)]) -> Result<T, ErrorKind> {
    table
        .iter()
        .find(|(k, _)| *k == v)
        .map(|&(_, t)| t)
        .ok_or(ErrorKind::BadValue)
}

/// Applique un attribut de présentation ; `Ok(false)` s'il n'en est pas un.
fn presentation(st: &mut Style, a: &Attr<'_>, literal_colors: bool) -> Result<bool, ErrorKind> {
    let v = a.value;
    match a.name {
        b"fill" => st.fill = paint(v, literal_colors)?,
        b"stroke" => st.stroke = paint(v, literal_colors)?,
        b"fill-rule" => {
            st.fill_rule = keyword(
                v,
                &[
                    (b"nonzero", FillRule::NonZero),
                    (b"evenodd", FillRule::EvenOdd),
                ],
            )?;
        }
        // Sans `clipPath` dans le sous-ensemble, `clip-rule` n'a aucun
        // effet (il ne vaut que pour les enfants d'un `clipPath`) : on le
        // vérifie et on l'ignore.
        b"clip-rule" => {
            keyword(v, &[(b"nonzero", ()), (b"evenodd", ())])?;
        }
        b"fill-opacity" => {
            let o = single(v)?;
            if (0.0..=0.01).contains(&o) {
                st.fill_hidden = true;
            } else if (o - 1.0) == 0.0 {
                st.fill_hidden = false;
            } else {
                return Err(ErrorKind::BadValue);
            }
        }
        b"stroke-width" => {
            let w = single(v)?;
            if !(0.0..=MAX_STROKE).contains(&w) {
                return Err(ErrorKind::BadValue);
            }
            st.stroke_width = w;
        }
        b"stroke-linejoin" => {
            st.join = keyword(
                v,
                &[
                    (b"miter", LineJoin::Miter),
                    (b"round", LineJoin::Round),
                    (b"bevel", LineJoin::Bevel),
                ],
            )?;
        }
        b"stroke-linecap" => {
            st.cap = keyword(
                v,
                &[
                    (b"butt", LineCap::Butt),
                    (b"round", LineCap::Round),
                    (b"square", LineCap::Square),
                ],
            )?;
        }
        b"stroke-miterlimit" => {
            let m = single(v)?;
            if !(1.0..=1_000.0).contains(&m) {
                return Err(ErrorKind::BadValue);
            }
            st.miter = m;
        }
        b"transform" => st.m = st.m.then(&transform::parse(v)?),
        b"id" => {}
        _ => return Ok(false),
    }
    Ok(true)
}

fn fixed(v: f64) -> Fixed {
    let lim = i64::from(OUT_OF_RANGE_UNITS) * 256;
    Fixed::from_raw(i32::try_from(round_i64(v * 256.0).clamp(-lim, lim)).unwrap_or(0))
}

pub(crate) struct Builder {
    stack: Vec<(Kind, Style)>,
    layers: Vec<Layer>,
    points: usize,
    elements: usize,
    root_done: bool,
    size: Option<(Fixed, Fixed)>,
    /// Couleurs littérales ([`crate::parse_literal`]) et celles déjà vues.
    literal: bool,
    colors: Vec<u32>,
}

impl Builder {
    pub(crate) fn run(svg: &[u8], literal: bool) -> Result<Icon, SvgError> {
        let mut b = Self {
            stack: Vec::new(),
            layers: Vec::new(),
            points: 0,
            elements: 0,
            root_done: false,
            size: None,
            literal,
            colors: Vec::new(),
        };
        let mut reader = Reader::new(svg);
        while let Some(ev) = reader.next()? {
            match ev {
                Event::Start {
                    name,
                    attrs,
                    empty,
                    offset,
                } => {
                    let e = |kind| SvgError::new(kind, offset);
                    b.start(name, &attrs, empty).map_err(e)?;
                }
                Event::End { name, offset } => {
                    let top = b.stack.pop().map(|(k, _)| k);
                    if top.is_none() || top != Kind::from_name(name) {
                        return Err(SvgError::new(ErrorKind::Syntax, offset));
                    }
                    if b.stack.is_empty() {
                        b.root_done = true;
                    }
                }
            }
        }
        match (b.root_done && b.stack.is_empty(), b.size) {
            (true, Some((width, height))) => Ok(Icon {
                width,
                height,
                layers: b.layers,
                colors: b.colors,
            }),
            _ => Err(SvgError::new(ErrorKind::Syntax, svg.len())),
        }
    }

    fn start(&mut self, name: &[u8], attrs: &[Attr<'_>], empty: bool) -> Result<(), ErrorKind> {
        if self.root_done {
            return Err(ErrorKind::Syntax);
        }
        let kind = Kind::from_name(name).ok_or(ErrorKind::UnknownElement)?;
        let parent = self.stack.last().map(|&(k, s)| (k, s));
        match (kind, parent) {
            (Kind::Svg, None) => {}
            (_, None) | (Kind::Svg, Some(_)) => return Err(ErrorKind::UnknownElement),
            (_, Some((pk, _))) if pk.is_shape() => return Err(ErrorKind::UnknownElement),
            _ => {}
        }
        self.elements += 1;
        if self.elements > MAX_ELEMENTS {
            return Err(ErrorKind::TooManyElements);
        }
        if self.stack.len() >= MAX_DEPTH {
            return Err(ErrorKind::TooDeep);
        }
        let initial = if self.literal {
            // Remplissage initial de SVG : noir.
            Style {
                fill: Some(Ink::Rgb(0)),
                ..Style::INITIAL
            }
        } else {
            Style::INITIAL
        };
        let mut st = parent.map_or(initial, |(_, s)| s);
        let geometry = kind.geometry();
        let mut geo: [Option<&[u8]>; 6] = [None; 6];
        for a in attrs {
            if let Some(i) = geometry.iter().position(|g| *g == a.name) {
                geo[i] = Some(a.value);
            } else if kind == Kind::Svg && a.name.starts_with(b"xmlns") {
                continue;
            } else if !presentation(&mut st, a, self.literal)? {
                return Err(ErrorKind::UnknownAttribute);
            }
        }
        if kind == Kind::Svg {
            let vb = geo[0].ok_or(ErrorKind::BadViewBox)?;
            let [x, y, w, h] = exact::<4>(vb, ErrorKind::BadViewBox)?;
            let max = f64::from(OUT_OF_RANGE_UNITS);
            if !(w > 0.0 && h > 0.0 && w <= max && h <= max) {
                return Err(ErrorKind::BadViewBox);
            }
            self.size = Some((fixed(w), fixed(h)));
            st.m = Affine::translate(-x, -y).then(&st.m);
        }
        if kind.is_shape() {
            self.shape(kind, &st, &geo)?;
        }
        if !empty {
            self.stack.push((kind, st));
        } else if kind == Kind::Svg {
            self.root_done = true;
        }
        Ok(())
    }

    fn shape(&mut self, kind: Kind, st: &Style, geo: &[Option<&[u8]>; 6]) -> Result<(), ErrorKind> {
        let num = |i: usize| geo[i].map_or(Ok(0.0), single);
        let mut pen = Pen::new(st.m, &mut self.points);
        match kind {
            Kind::Path => {
                if let Some(d) = geo[0] {
                    run(d, &mut pen)?;
                }
            }
            Kind::Rect => {
                let (x, y, w, h) = (num(0)?, num(1)?, num(2)?, num(3)?);
                let (rx, ry) = (num(4)?, num(5)?);
                if w < 0.0 || h < 0.0 || rx < 0.0 || ry < 0.0 {
                    return Err(ErrorKind::BadValue);
                }
                // SVG 2, § 10.2 : un rayon absent vaut l'autre ; chacun est
                // ramené à la moitié du côté correspondant.
                let rx = if geo[4].is_none() { ry } else { rx };
                let ry = if geo[5].is_none() { rx } else { ry };
                let (rx, ry) = (rx.min(w / 2.0), ry.min(h / 2.0));
                if w > 0.0 && h > 0.0 {
                    if rx > 0.0 && ry > 0.0 {
                        pen.rounded_rect(x, y, w, h, rx, ry)?;
                    } else {
                        pen.move_to((x, y))?;
                        pen.line_to((x + w, y))?;
                        pen.line_to((x + w, y + h))?;
                        pen.line_to((x, y + h))?;
                        pen.close();
                    }
                }
            }
            Kind::Circle | Kind::Ellipse => {
                let (cx, cy) = (num(0)?, num(1)?);
                let (rx, ry) = if kind == Kind::Circle {
                    (num(2)?, num(2)?)
                } else {
                    (num(2)?, num(3)?)
                };
                if rx < 0.0 || ry < 0.0 {
                    return Err(ErrorKind::BadValue);
                }
                if rx > 0.0 && ry > 0.0 {
                    pen.ellipse(cx, cy, rx, ry)?;
                }
            }
            Kind::Line => {
                pen.move_to((num(0)?, num(1)?))?;
                pen.line_to((num(2)?, num(3)?))?;
            }
            Kind::Polyline | Kind::Polygon => {
                let mut c = Cursor::new(geo[0].unwrap_or(&[]));
                let mut first = true;
                while !c.at_end() {
                    let p = (c.number()?, c.number().map_err(|_| ErrorKind::BadValue)?);
                    if first {
                        pen.move_to(p)?;
                        first = false;
                    } else {
                        pen.line_to(p)?;
                    }
                }
                if kind == Kind::Polygon && !first {
                    pen.close();
                }
            }
            Kind::Svg | Kind::G => {}
        }
        let contours = pen.finish();
        if contours.is_empty() {
            return Ok(());
        }
        let fill = st.fill.filter(|_| !st.fill_hidden);
        let stroke = st.stroke.filter(|_| st.stroke_width > 0.0);
        let stroke_layer = stroke.map(|slot| {
            let style = StrokeStyle {
                width: fixed(st.stroke_width * st.m.mean_scale()),
                join: st.join,
                cap: st.cap,
                miter_limit: fixed(st.miter),
            };
            (slot, LayerKind::Stroke(style))
        });
        let fill_layer = fill.map(|slot| (slot, LayerKind::Fill(st.fill_rule)));
        let both = fill_layer.is_some() && stroke_layer.is_some();
        if both {
            self.count(&contours)?;
        }
        for (ink, kind) in [fill_layer, stroke_layer].into_iter().flatten() {
            if self.layers.len() >= MAX_LAYERS {
                return Err(ErrorKind::TooManyLayers);
            }
            let (slot, color) = match ink {
                Ink::Slot(s) => (s, None),
                Ink::Rgb(rgb) => (Slot::A, Some(self.color(rgb)?)),
            };
            self.layers.push(Layer {
                slot,
                color,
                kind,
                contours: contours.clone(),
            });
        }
        Ok(())
    }

    /// Rang de la couleur littérale `rgb`, ajoutée si elle est nouvelle.
    fn color(&mut self, rgb: u32) -> Result<u8, ErrorKind> {
        let i = match self.colors.iter().position(|&c| c == rgb) {
            Some(i) => i,
            None => {
                if self.colors.len() >= MAX_COLORS {
                    return Err(ErrorKind::TooManyColors);
                }
                self.colors.push(rgb);
                self.colors.len().saturating_sub(1)
            }
        };
        u8::try_from(i).map_err(|_| ErrorKind::TooManyColors)
    }

    /// Compte une seconde fois les sommets d'une couche dupliquée.
    fn count(&mut self, contours: &[Contour]) -> Result<(), ErrorKind> {
        for c in contours {
            self.points += c.vertices.len();
        }
        if self.points > MAX_POINTS {
            return Err(ErrorKind::TooManyPoints);
        }
        Ok(())
    }
}
