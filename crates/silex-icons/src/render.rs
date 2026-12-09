//! Rendu d'une icône à une taille de la charte : mise à l'échelle,
//! épaisseur ramenée à des pixels entiers, alignement sur la grille,
//! peinture des couches dans l'ordre en masques de poids, teinte.

use alloc::vec;
use alloc::vec::Vec;

use silex_geom::{Fixed, Point, PointF, Rect};
use silex_raster::{Canvas, Color, FillRule, Mask, Pixels, Rasterizer, StrokeStyle};
use silex_svg_subset::{Icon, LayerKind, Slot};
use silex_theme::AppPalette;

use crate::IconError;

/// Tailles d'icône de la charte (5.3) ; 20 px est interdite (trait flou).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IconSize {
    /// 16 px, trait × 0,75 (1 px).
    S16,
    /// 24 px, trait × 1 (2 px).
    S24,
    /// 32 px, trait × 0,75 (2 px).
    S32,
    /// 48 px, trait × 1 (4 px).
    S48,
    /// 64 px, trait × 0,75 (4 px).
    S64,
}

impl IconSize {
    /// Toutes les tailles.
    pub const ALL: [Self; 5] = [Self::S16, Self::S24, Self::S32, Self::S48, Self::S64];

    /// Côté en pixels à l'échelle 1.
    #[must_use]
    pub const fn px(self) -> u32 {
        match self {
            Self::S16 => 16,
            Self::S24 => 24,
            Self::S32 => 32,
            Self::S48 => 48,
            Self::S64 => 64,
        }
    }

    /// Facteur de trait (numérateur, dénominateur) : `facteur_trait` des
    /// jetons.
    const fn stroke_factor(self) -> (i64, i64) {
        match self {
            Self::S24 | Self::S48 => (1, 1),
            Self::S16 | Self::S32 | Self::S64 => (3, 4),
        }
    }

    /// La forme multicolore est permise (charte 5.2 : à partir de 24 px).
    #[must_use]
    pub const fn allows_color(self) -> bool {
        !matches!(self, Self::S16)
    }
}

/// Couleurs d'une icône.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Paint {
    /// Forme multicolore : une couleur par emplacement (A, B, C, D).
    Color([Color; 4]),
    /// Forme « trait » : A et C dans la couleur donnée (celle du texte
    /// voisin), B et D vides.
    Line(Color),
}

impl Paint {
    /// Forme multicolore aux couleurs d'icône d'une palette (`icone_encre`,
    /// `icone_1`, `icone_2`, `icone_3`).
    #[must_use]
    pub const fn from_palette(p: &AppPalette) -> Self {
        Self::Color([
            Color::from_argb(p.icone_encre.argb()),
            Color::from_argb(p.icone_1.argb()),
            Color::from_argb(p.icone_2.argb()),
            Color::from_argb(p.icone_3.argb()),
        ])
    }

    const fn is_line(&self) -> bool {
        matches!(self, Self::Line(_))
    }
}

/// Image d'icône teintée, en ARGB prémultiplié.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconImage {
    size: u32,
    data: Vec<u32>,
}

impl IconImage {
    /// Côté en pixels.
    #[must_use]
    pub const fn size(&self) -> u32 {
        self.size
    }

    /// Pixels prémultipliés, rangée par rangée.
    #[must_use]
    pub fn data(&self) -> &[u32] {
        &self.data
    }

    /// Octets occupés.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.data.len() * 4
    }

    /// Pose l'icône, coin haut gauche en `at`, dans le rognage du canevas.
    #[allow(clippy::cast_possible_wrap)]
    pub fn draw(&self, canvas: &mut Canvas<'_>, at: Point) {
        // Côté ≤ 128 et données pleines : la vue est toujours valide.
        if let Ok(px) = Pixels::new(&self.data, self.size, self.size, self.size as usize) {
            let r = Rect::from_ltrb(0, 0, self.size as i32, self.size as i32);
            canvas.blend_premultiplied(&px, r, at);
        }
    }
}

/// Arrondi au multiple de 256 le plus proche (pixel entier).
fn round_px(v: i64) -> i64 {
    (v + 128).div_euclid(256) * 256
}

/// Rend `icon` à la taille `size` × `scale` (1 ou 2) avec `paint`.
///
/// Mise à l'échelle sur le plus grand côté du `viewBox`, dessin centré.
/// Épaisseur des traits : `trait × taille / 48 × facteur`, arrondie au
/// pixel entier (au moins 1). Alignement sur la grille : les bouts des
/// segments droits horizontaux ou verticaux tombent sur un bord de pixel
/// pour les remplissages et les traits d'épaisseur paire, sur un milieu de
/// pixel pour les traits d'épaisseur impaire ; les points de courbe ne
/// bougent pas. Couches peintes dans l'ordre : chacune recouvre les
/// précédentes (poids par emplacement, somme ≤ 255), puis teinte.
///
/// # Errors
/// [`IconError::BadScale`] si `scale` n'est pas 1 ou 2,
/// [`IconError::ColorTooSmall`] pour la forme multicolore sous 24 px.
#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
pub fn render(
    icon: &Icon,
    size: IconSize,
    scale: u32,
    paint: &Paint,
) -> Result<IconImage, IconError> {
    if !(1..=2).contains(&scale) {
        return Err(IconError::BadScale);
    }
    if !paint.is_line() && !size.allows_color() {
        return Err(IconError::ColorTooSmall);
    }
    let px = size.px() * scale;
    let n = (px * px) as usize;
    let p = i64::from(px);
    let max_raw = i64::from(icon.width.raw().max(icon.height.raw()).max(1));
    // Unités (24.8) → pixels (24.8), centré.
    let off_x = (p * 256 - i64::from(icon.width.raw()) * p * 256 / max_raw) / 2;
    let off_y = (p * 256 - i64::from(icon.height.raw()) * p * 256 / max_raw) / 2;
    let map = |v: Fixed, off: i64| off + (i64::from(v.raw()) * p * 256 + max_raw / 2) / max_raw;
    let (fnum, fden) = size.stroke_factor();
    let planes = if paint.is_line() { 1 } else { 4 };
    let mut weights = vec![0u8; n * planes];
    let mut mask = Mask::new(px, px).map_err(|_| IconError::BadScale)?;
    let mut ras = Rasterizer::new();
    let mut pts: Vec<PointF> = Vec::new();
    for layer in &icon.layers {
        if let LayerKind::Stroke(st) = layer.kind
            && st.width.raw() <= 0
        {
            continue;
        }
        let plane = match (paint, layer.slot) {
            (Paint::Line(_), Slot::A | Slot::C) => 0,
            (Paint::Line(_), Slot::B | Slot::D) => continue,
            (Paint::Color(_), s) => s.index(),
        };
        // Épaisseur en pixels entiers ; demi-pixel de grille si impaire.
        let (rule, stroke, half) = match layer.kind {
            LayerKind::Fill(rule) => (rule, None, false),
            LayerKind::Stroke(st) => {
                let w = i64::from(st.width.raw());
                let wpx = ((w * p * fnum * 2 + max_raw * fden) / (2 * max_raw * fden)).max(1);
                let style = StrokeStyle {
                    width: Fixed::from_int(wpx as i32),
                    ..st
                };
                (FillRule::NonZero, Some(style), wpx % 2 == 1)
            }
        };
        let snap = |v: i64| {
            if half {
                round_px(v - 128) + 128
            } else {
                round_px(v)
            }
        };
        ras.clear();
        for c in &layer.contours {
            pts.clear();
            for v in &c.vertices {
                let (mut x, mut y) = (map(v.point.x, off_x), map(v.point.y, off_y));
                if v.snap_x {
                    x = snap(x);
                }
                if v.snap_y {
                    y = snap(y);
                }
                let c = |v: i64| {
                    Fixed::from_raw(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
                };
                pts.push(PointF::new(c(x), c(y)));
            }
            match stroke {
                Some(st) => ras.stroke_polyline(&pts, c.closed, &st),
                None => ras.polygon(&pts),
            }
        }
        mask.data_mut().fill(0);
        mask.fill_path(&mut ras, rule);
        composite(&mut weights, planes, plane, mask.data());
    }
    Ok(tint(&weights, planes, px, paint))
}

/// Peint une couche de couverture `cov` dans le plan `plane` : les poids
/// déjà posés sont recouverts (`w·(255 − a)/255`, par défaut, pour que la
/// somme reste ≤ 255), puis `a` s'ajoute au plan.
fn composite(weights: &mut [u8], planes: usize, plane: usize, cov: &[u8]) {
    let n = cov.len();
    for (i, &a) in cov.iter().enumerate() {
        if a == 0 {
            continue;
        }
        let ia = 255 - u32::from(a);
        let mut k = i;
        for _ in 0..planes {
            if let Some(w) = weights.get_mut(k) {
                #[allow(clippy::cast_possible_truncation)]
                let v = (u32::from(*w) * ia / 255) as u8;
                *w = v;
            }
            k += n;
        }
        if let Some(w) = weights.get_mut(plane * n + i) {
            *w = w.saturating_add(a);
        }
    }
}

/// Image prémultipliée : `α = Σw`, canal = `round(Σ w·c / 255)`.
#[allow(clippy::cast_possible_truncation)]
fn tint(weights: &[u8], planes: usize, px: u32, paint: &Paint) -> IconImage {
    let n = (px * px) as usize;
    let colors: [Color; 4] = match *paint {
        Paint::Color(c) => c,
        Paint::Line(c) => [c; 4],
    };
    let mut data = vec![0u32; n];
    for (i, out) in data.iter_mut().enumerate() {
        let (mut a, mut r, mut g, mut b) = (0u32, 0u32, 0u32, 0u32);
        for (k, c) in colors.iter().enumerate().take(planes) {
            let w = u32::from(weights.get(k * n + i).copied().unwrap_or(0));
            a += w;
            r += w * u32::from(c.r());
            g += w * u32::from(c.g());
            b += w * u32::from(c.b());
        }
        let d = |v: u32| (v + 127) / 255;
        *out = (a.min(255) << 24) | (d(r) << 16) | (d(g) << 8) | d(b);
    }
    IconImage { size: px, data }
}
