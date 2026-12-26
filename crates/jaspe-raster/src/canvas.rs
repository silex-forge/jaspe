//! Surface de pixels empruntée (le tampon de trame ou celui d'une fenêtre)
//! et ses opérations de dessin.
//!
//! Toutes les boucles sont bornées par la surface : une forme hostile
//! (coordonnées extrêmes, pan ou épaisseur énormes) est d'abord intersectée
//! avec le rognage et la surface, si bien que le travail ne dépend jamais de
//! sa taille déclarée, et rien n'est écrit hors du rognage ni dans le
//! remplissage de fin de rangée (`stride > width`). Aucune opération
//! n'alloue.

use jaspe_geom::{PanRect, Point, Rect, Scale, Size, Span};

use crate::color::{Color, blend};

/// Erreur de construction d'une surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasError {
    /// Pas (en pixels) inférieur à la largeur.
    StrideTooSmall,
    /// Tampon trop court pour `stride × (height − 1) + width` pixels.
    BufferTooSmall,
    /// Largeur ou hauteur au-delà de [`Canvas::MAX_DIM`].
    TooLarge,
    /// L'allocateur refuse le tampon d'une [`Surface`](crate::Surface) ou
    /// d'un [`Mask`](crate::Mask) : à l'appelant de réduire ou de
    /// renoncer, le processus n'est pas arrêté.
    Memory,
}

/// Vérifie les dimensions d'un tampon de `len` éléments.
pub(crate) const fn check_dims(
    len: usize,
    width: u32,
    height: u32,
    stride: usize,
) -> Result<(), CanvasError> {
    if width > Canvas::MAX_DIM || height > Canvas::MAX_DIM {
        return Err(CanvasError::TooLarge);
    }
    if stride < width as usize {
        return Err(CanvasError::StrideTooSmall);
    }
    if width == 0 || height == 0 {
        return Ok(());
    }
    let needed = match stride.checked_mul((height as usize).saturating_sub(1)) {
        Some(n) => n.checked_add(width as usize),
        None => None,
    };
    match needed {
        Some(n) if n <= len => Ok(()),
        _ => Err(CanvasError::BufferTooSmall),
    }
}

/// Ramène un `i64` dans `0..=max` puis en `usize`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn clamp_to(v: i64, max: u32) -> usize {
    v.clamp(0, i64::from(max)) as usize
}

/// Vue en lecture seule sur des pixels (source d'une copie de bloc).
#[derive(Clone, Copy, Debug)]
pub struct Pixels<'a> {
    px: &'a [u32],
    width: u32,
    height: u32,
    stride: usize,
}

impl<'a> Pixels<'a> {
    /// Vue sur `px`, `width × height`, `stride` pixels par rangée.
    ///
    /// # Errors
    /// Comme [`Canvas::new`].
    pub const fn new(
        px: &'a [u32],
        width: u32,
        height: u32,
        stride: usize,
    ) -> Result<Self, CanvasError> {
        match check_dims(px.len(), width, height, stride) {
            Ok(()) => Ok(Self {
                px,
                width,
                height,
                stride,
            }),
            Err(e) => Err(e),
        }
    }

    /// Rectangle `(0, 0, width, height)`.
    #[must_use]
    #[allow(clippy::cast_possible_wrap)]
    pub const fn bounds(&self) -> Rect {
        Rect::from_ltrb(0, 0, self.width as i32, self.height as i32)
    }

    /// Rangée `y` (dans les bornes), largeur exacte.
    /// Largeur en pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Hauteur en pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Les `width` pixels `0xAARRGGBB` de la rangée `y`, de gauche à
    /// droite ; rien hors de l'image. C'est par là qu'un pilote d'écran
    /// recopie une zone vers son tampon de balayage.
    #[must_use]
    pub fn pixel_row(&self, y: u32) -> Option<&'a [u32]> {
        if y >= self.height {
            return None;
        }
        let start = usize::try_from(y).ok()?.checked_mul(self.stride)?;
        self.px
            .get(start..start.checked_add(usize::try_from(self.width).ok()?)?)
    }

    fn row(&self, y: usize) -> &'a [u32] {
        let start = y.saturating_mul(self.stride);
        &self.px[start..start.saturating_add(self.width as usize)]
    }
}

/// Surface de pixels `0xAARRGGBB` (BGRA en mémoire) empruntée, avec un
/// rognage : un [`PanRect`] (rectangle, ou forme à pans de la surface
/// parente). Dimensions au plus [`Canvas::MAX_DIM`], si bien que toute
/// coordonnée de pixel tient dans un `i32`.
#[derive(Debug)]
pub struct Canvas<'a> {
    px: &'a mut [u32],
    width: u32,
    height: u32,
    stride: usize,
    /// Rognage, en pixels.
    clip: PanRect,
    /// Échelle des formes et du rognage (les copies de pixels n'en ont pas).
    scale: Scale,
}

impl<'a> Canvas<'a> {
    /// Plus grande largeur ou hauteur (16 384 px : 8K et au-delà).
    pub const MAX_DIM: u32 = 16_384;

    /// Surface sur `px`, `width × height`, `stride` pixels par rangée
    /// (`pitch / 4` pour un tampon de trame). Le rognage vaut la surface.
    ///
    /// # Errors
    /// [`CanvasError`] si les dimensions dépassent [`Canvas::MAX_DIM`], si
    /// le pas est inférieur à la largeur, ou si le tampon est trop court.
    pub fn new(
        px: &'a mut [u32],
        width: u32,
        height: u32,
        stride: usize,
    ) -> Result<Self, CanvasError> {
        check_dims(px.len(), width, height, stride)?;
        Ok(Self::from_checked(px, width, height, stride))
    }

    /// Construction après vérification par [`check_dims`].
    pub(crate) fn from_checked(px: &'a mut [u32], width: u32, height: u32, stride: usize) -> Self {
        let mut c = Self {
            px,
            width,
            height,
            stride,
            clip: PanRect::default(),
            scale: Scale::ONE,
        };
        c.reset_clip();
        c
    }

    /// Échelle entière de l'interface (charte 4.1). Les **formes**
    /// ([`fill_rect`](Self::fill_rect), [`fill_pan`](Self::fill_pan),
    /// [`stroke_pan`](Self::stroke_pan), [`fill_strate`](Self::fill_strate))
    /// et le rognage ([`set_clip`](Self::set_clip)) sont donnés en unités de
    /// l'interface et multipliés par elle, traits et pans compris ; les
    /// **pixels** ([`blend_span`](Self::blend_span),
    /// [`fill_path`](Self::fill_path), [`blend_mask`](Self::blend_mask),
    /// [`blit`](Self::blit),
    /// [`blend_premultiplied`](Self::blend_premultiplied)) restent en pixels
    /// de la surface : qui pose un glyphe ou une image l'a rendu à cette
    /// échelle et place lui-même son coin.
    #[must_use]
    pub const fn scale(&self) -> Scale {
        self.scale
    }

    /// Change l'échelle ; le rognage courant, gardé en pixels, ne bouge pas.
    pub const fn set_scale(&mut self, scale: Scale) {
        self.scale = scale;
    }

    /// Taille en unités de l'interface : celle de la surface divisée par
    /// l'échelle, arrondie vers le bas (la bande qui reste, plus étroite
    /// qu'une unité, n'est atteinte par aucune forme).
    #[must_use]
    pub const fn logical_size(&self) -> Size {
        self.scale.units(Size::new(self.width, self.height))
    }

    /// Largeur.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Hauteur.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Rectangle `(0, 0, width, height)`.
    #[must_use]
    #[allow(clippy::cast_possible_wrap)]
    pub const fn bounds(&self) -> Rect {
        Rect::from_ltrb(0, 0, self.width as i32, self.height as i32)
    }

    /// Rognage courant, en pixels de la surface.
    #[must_use]
    pub const fn clip(&self) -> PanRect {
        self.clip
    }

    /// Fixe le rognage (en unités de l'interface, voir
    /// [`scale`](Self::scale) ; ce qui dépasse de la surface est ignoré).
    pub fn set_clip(&mut self, clip: PanRect) {
        self.clip = self.scale.pan_rect(&clip);
    }

    /// Rognage = la surface entière.
    pub fn reset_clip(&mut self) {
        self.clip = PanRect::plain(self.bounds());
    }

    /// Lecture seule des pixels.
    #[must_use]
    pub fn pixels(&self) -> Pixels<'_> {
        Pixels {
            px: self.px,
            width: self.width,
            height: self.height,
            stride: self.stride,
        }
    }

    /// Rangées où dessiner une forme d'englobant `rect`, en index de rangée.
    #[allow(clippy::cast_sign_loss)]
    fn rows(&self, rect: &Rect) -> core::ops::Range<usize> {
        let r = rect.intersect(&self.clip.rect).intersect(&self.bounds());
        r.y0() as usize..r.y1() as usize
    }

    /// Plage du rognage sur la rangée `y` (déjà dans la surface).
    fn clip_span(&self, y: i32) -> Option<Span> {
        #[allow(clippy::cast_possible_wrap)]
        let full = Span::new(0, self.width as i32)?;
        self.clip.row_span(y)?.intersect(&full)
    }

    /// Pixels de la rangée `y` (dans les bornes) entre `s.x0` et `s.x1`
    /// (dans les bornes).
    #[allow(clippy::cast_sign_loss)]
    fn slice(&mut self, y: usize, s: Span) -> &mut [u32] {
        let start = y.saturating_mul(self.stride);
        &mut self.px[start.saturating_add(s.x0 as usize)..start.saturating_add(s.x1 as usize)]
    }

    /// Applique `f` à chaque morceau visible des plages rendues par
    /// `spans(y)`, pour les rangées de `rect`.
    fn for_each_span(
        &mut self,
        rect: &Rect,
        spans: impl Fn(i32) -> [Option<Span>; 2],
        mut f: impl FnMut(&mut [u32]),
    ) {
        for row in self.rows(rect) {
            #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
            let y = row as i32;
            let Some(clip) = self.clip_span(y) else {
                continue;
            };
            for piece in spans(y).into_iter().flatten() {
                if let Some(s) = piece.intersect(&clip) {
                    f(self.slice(row, s));
                }
            }
        }
    }

    /// Aplat rectangulaire opaque.
    pub fn fill_rect(&mut self, rect: Rect, color: Color) {
        let rect = self.scale.rect(&rect);
        let argb = color.argb();
        let span = Span::new(rect.x0(), rect.x1());
        self.for_each_span(&rect, |_| [span, None], |px| px.fill(argb));
    }

    /// Aplat à pans opaque (charte 13.1 : « polygone à pans plein »), en
    /// escalier exact, sans anticrénelage.
    pub fn fill_pan(&mut self, shape: &PanRect, color: Color) {
        let shape = &self.scale.pan_rect(shape);
        let argb = color.argb();
        self.for_each_span(
            &shape.rect,
            |y| [shape.row_span(y), None],
            |px| px.fill(argb),
        );
    }

    /// Contour à pans d'épaisseur `width` : la forme privée de sa forme
    /// intérieure ([`PanRect::inset`]), calculée par rangée, chaque pixel
    /// écrit une seule fois.
    pub fn stroke_pan(&mut self, shape: &PanRect, width: u32, color: Color) {
        if width == 0 {
            return;
        }
        let shape = &self.scale.pan_rect(shape);
        let width = self.scale.length(width);
        let argb = color.argb();
        let inner = shape.inset(i32::try_from(width).unwrap_or(i32::MAX));
        self.for_each_span(
            &shape.rect,
            |y| match (shape.row_span(y), inner.row_span(y)) {
                (Some(o), Some(i)) => o.minus(&i),
                (o, None) => [o, None],
                (None, Some(_)) => [None, None],
            },
            |px| px.fill(argb),
        );
    }

    /// Strate (charte 4.4) de la surface `surface` : la même forme décalée
    /// de `offset` vers le bas, dont seule la partie que la surface ne
    /// recouvrira pas est écrite (à peindre avant la surface).
    pub fn fill_strate(&mut self, surface: &PanRect, offset: u32, color: Color) {
        let surface = &self.scale.pan_rect(surface);
        let offset = self.scale.length(offset);
        let argb = color.argb();
        let shadow = surface.translate(0, i32::try_from(offset).unwrap_or(i32::MAX));
        self.for_each_span(
            &shadow.rect,
            |y| match (shadow.row_span(y), surface.row_span(y)) {
                (Some(s), Some(c)) => s.minus(&c),
                (s, None) => [s, None],
                (None, Some(_)) => [None, None],
            },
            |px| px.fill(argb),
        );
    }

    /// Pose `color` sur la rangée `y` à partir de `x`, avec les couvertures
    /// `coverage` (un octet par pixel), dans le rognage.
    pub fn blend_span(&mut self, x: i32, y: i32, coverage: &[u8], color: Color) {
        let x1 = i64::from(x).saturating_add(i64::try_from(coverage.len()).unwrap_or(i64::MAX));
        let x1 = i32::try_from(x1).unwrap_or(i32::MAX);
        let Some(span) = Span::new(x, x1) else {
            return;
        };
        if y < 0 || y >= i32::try_from(self.height).unwrap_or(i32::MAX) {
            return;
        }
        let Some(s) = self.clip_span(y).and_then(|c| c.intersect(&span)) else {
            return;
        };
        let skip = usize::try_from(s.x0.abs_diff(x)).unwrap_or(usize::MAX);
        #[allow(clippy::cast_sign_loss)]
        let px = self.slice(y as usize, s);
        let Some(cov) = coverage.get(skip..skip.saturating_add(px.len())) else {
            return;
        };
        for (d, &a) in px.iter_mut().zip(cov) {
            *d = blend(*d, color, a);
        }
    }

    /// Remplit le chemin de `raster` en `color`, anticrénelé par couverture
    /// exacte, dans le rognage (rectangle et pans).
    pub fn fill_path(
        &mut self,
        raster: &mut crate::Rasterizer,
        rule: crate::FillRule,
        color: Color,
    ) {
        let clip = self.clip.rect.intersect(&self.bounds());
        raster.render(clip, rule, |x, y, cov| self.blend_span(x, y, cov, color));
    }

    /// Pose un masque de couverture (glyphe, icône) teinté de `color`, coin
    /// haut gauche en `at`.
    pub fn blend_mask(&mut self, mask: &crate::MaskView<'_>, at: Point, color: Color) {
        let rows = clamp_to(i64::from(at.y).saturating_neg(), mask.height())
            ..clamp_to(
                i64::from(self.height).saturating_sub(i64::from(at.y)),
                mask.height(),
            );
        for my in rows {
            #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
            let y = at.y.saturating_add(my as i32);
            self.blend_span(at.x, y, mask.row(my), color);
        }
    }

    /// Déplace de `dy` pixels vers le bas (vers le haut si négatif) ce que
    /// montre `rect`, en pixels de la surface et sans égard au rognage ; ce
    /// qui viendrait du dehors ou y tomberait est ignoré. L'ancienne place,
    /// là où rien n'arrive, garde ses pixels : à l'appelant de la repeindre.
    #[allow(clippy::cast_sign_loss)]
    pub fn move_rows(&mut self, rect: Rect, dy: i32) {
        let bounds = self.bounds();
        let to = rect.intersect(&bounds).translate(0, dy).intersect(&bounds);
        let Some(s) = Span::new(to.x0(), to.x1()) else {
            return;
        };
        let mut copy = |y: i32| {
            let from = (y.saturating_sub(dy) as usize).saturating_mul(self.stride);
            let from = from.saturating_add(s.x0 as usize)..from.saturating_add(s.x1 as usize);
            let to = (y as usize).saturating_mul(self.stride);
            self.px.copy_within(from, to.saturating_add(s.x0 as usize));
        };
        // Jamais une rangée déjà recouverte ne sert de source.
        if dy < 0 {
            (to.y0()..to.y1()).for_each(&mut copy);
        } else {
            (to.y0()..to.y1()).rev().for_each(&mut copy);
        }
    }

    /// Copie de bloc : la partie `src_rect` de `src` posée avec son coin
    /// haut gauche en `at`, dans le rognage (pixels opaques recopiés).
    pub fn blit(&mut self, src: &Pixels<'_>, src_rect: Rect, at: Point) {
        self.blit_with(src, src_rect, at, <[u32]>::copy_from_slice);
    }

    /// Comme [`blit`](Self::blit), mais `src` est prémultipliée (icône
    /// teintée) et posée par [`blend_premultiplied`](crate::blend_premultiplied).
    pub fn blend_premultiplied(&mut self, src: &Pixels<'_>, src_rect: Rect, at: Point) {
        self.blit_with(src, src_rect, at, |dst, from| {
            for (d, &s) in dst.iter_mut().zip(from) {
                *d = crate::blend_premultiplied(*d, s);
            }
        });
    }

    /// Parcours commun des copies de bloc : `f(destination, source)` sur
    /// chaque morceau visible de rangée.
    fn blit_with(
        &mut self,
        src: &Pixels<'_>,
        src_rect: Rect,
        at: Point,
        mut f: impl FnMut(&mut [u32], &[u32]),
    ) {
        let sr = src_rect.intersect(&src.bounds());
        if sr.is_empty() {
            return;
        }
        // Décalage source → destination, en i64 : aucune saturation ne peut
        // désaligner les deux. C'est le coin de `src_rect` (pas celui de sa
        // partie dans la source) qui va en `at`.
        let dx = i64::from(at.x).saturating_sub(i64::from(src_rect.x0()));
        let dy = i64::from(at.y).saturating_sub(i64::from(src_rect.y0()));
        let y0 = clamp_to(i64::from(sr.y0()).saturating_add(dy), self.height);
        let y1 = clamp_to(i64::from(sr.y1()).saturating_add(dy), self.height);
        let x0 = clamp_to(i64::from(sr.x0()).saturating_add(dx), self.width);
        let x1 = clamp_to(i64::from(sr.x1()).saturating_add(dx), self.width);
        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
        let Some(dest) = Span::new(x0 as i32, x1 as i32) else {
            return;
        };
        for row in y0..y1 {
            #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
            let Some(s) = self.clip_span(row as i32).and_then(|c| c.intersect(&dest)) else {
                continue;
            };
            // `row` et `s` sont dans la destination, elle-même l'image de
            // `sr` (dans la source) : les deux index source sont dans
            // `0..MAX_DIM`.
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_possible_wrap,
                clippy::cast_sign_loss
            )]
            let (src_row, src_x) = (
                (row as i64).saturating_sub(dy) as usize,
                i64::from(s.x0).saturating_sub(dx) as usize,
            );
            let from = src.row(src_row);
            let px = self.slice(row, s);
            let n = px.len();
            f(px, &from[src_x..src_x.saturating_add(n)]);
        }
    }
}
