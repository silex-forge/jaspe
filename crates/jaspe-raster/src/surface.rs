//! Tampons possédés : surface de pixels et masque de couverture.

use alloc::vec::Vec;

use jaspe_geom::{Rect, Scale, Size};

use crate::canvas::{Canvas, CanvasError, Pixels, check_dims};
use crate::color::Color;

/// Tampon de `len` éléments valant `value`, alloué sans arrêter le
/// processus : la taille vient de l'écran ou d'une fenêtre, et un
/// allocateur à court (tas borné d'un processus de Silex) doit donner une
/// erreur.
fn filled<T: Clone>(len: usize, value: T) -> Result<Vec<T>, CanvasError> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(len)
        .map_err(|_| CanvasError::Memory)?;
    buffer.resize(len, value);
    Ok(buffer)
}

/// Surface de pixels possédée, sans remplissage de rangée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Surface {
    px: Vec<u32>,
    width: u32,
    height: u32,
    scale: Scale,
}

impl Surface {
    /// Met tous les pixels à zéro, sans que l'écriture soit retirée : pour un
    /// tampon qui a porté un secret montré (phrase, clé de secours) avant
    /// qu'il soit lâché.
    pub fn wipe(&mut self) {
        jaspe_wipe::zero_words(&mut self.px);
    }

    /// Surface `width × height` remplie de `fill`.
    ///
    /// # Errors
    /// [`CanvasError::TooLarge`] au-delà de [`Canvas::MAX_DIM`] ;
    /// [`CanvasError::Memory`] si l'allocateur refuse le tampon.
    pub fn new(width: u32, height: u32, fill: Color) -> Result<Self, CanvasError> {
        check_dims(usize::MAX, width, height, width as usize)?;
        Ok(Self {
            px: filled(
                (width as usize).saturating_mul(height as usize),
                fill.argb(),
            )?,
            width,
            height,
            scale: Scale::ONE,
        })
    }

    /// La même surface, dessinée à l'échelle `scale` : ses canevas
    /// ([`Surface::canvas`]) multiplient formes et rognage
    /// ([`Canvas::scale`]). Les dimensions restent en pixels.
    #[must_use]
    pub const fn with_scale(mut self, scale: Scale) -> Self {
        self.scale = scale;
        self
    }

    /// Change l'échelle de ses canevas, sans toucher aux pixels.
    pub const fn set_scale(&mut self, scale: Scale) {
        self.scale = scale;
    }

    /// Surface de `size` unités de l'interface à l'échelle `scale`
    /// (`size × scale` pixels), remplie de `fill`.
    ///
    /// # Errors
    /// Celles de [`Surface::new`].
    pub fn scaled(size: Size, scale: Scale, fill: Color) -> Result<Self, CanvasError> {
        let px = scale.size(size);
        Ok(Self::new(px.width, px.height, fill)?.with_scale(scale))
    }

    /// Échelle de ses canevas.
    #[must_use]
    pub const fn scale(&self) -> Scale {
        self.scale
    }

    /// Taille en unités de l'interface ([`Canvas::logical_size`]).
    #[must_use]
    pub const fn logical_size(&self) -> Size {
        self.scale.units(Size::new(self.width, self.height))
    }

    /// Largeur, en pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Hauteur, en pixels.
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

    /// Pixel `(x, y)`, ou `None` hors de la surface.
    #[must_use]
    pub fn pixel(&self, x: i32, y: i32) -> Option<u32> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        if x >= self.width || y >= self.height {
            return None;
        }
        self.px
            .get(
                (y as usize)
                    .saturating_mul(self.width as usize)
                    .saturating_add(x as usize),
            )
            .copied()
    }

    /// Pixels bruts, rangée par rangée.
    #[must_use]
    pub fn data(&self) -> &[u32] {
        &self.px
    }

    /// Surface de dessin (rognage = la surface entière), à l'échelle de la
    /// surface.
    pub fn canvas(&mut self) -> Canvas<'_> {
        let mut canvas =
            Canvas::from_checked(&mut self.px, self.width, self.height, self.width as usize);
        canvas.set_scale(self.scale);
        canvas
    }

    /// Lecture seule.
    #[must_use]
    pub fn pixels(&self) -> Pixels<'_> {
        Pixels::new(&self.px, self.width, self.height, self.width as usize)
            .unwrap_or_else(|_| unreachable!("dimensions vérifiées à la construction"))
    }
}

/// Masque de couverture possédé (A8 : un octet par pixel, 0 à 255).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    data: Vec<u8>,
    width: u32,
    height: u32,
}

impl Mask {
    /// Masque `width × height` nul.
    ///
    /// # Errors
    /// [`CanvasError::TooLarge`] au-delà de [`Canvas::MAX_DIM`] ;
    /// [`CanvasError::Memory`] si l'allocateur refuse le tampon.
    pub fn new(width: u32, height: u32) -> Result<Self, CanvasError> {
        check_dims(usize::MAX, width, height, width as usize)?;
        Ok(Self {
            data: filled((width as usize).saturating_mul(height as usize), 0)?,
            width,
            height,
        })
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

    /// Octets, rangée par rangée.
    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Octets modifiables.
    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    /// Remplace le masque par la couverture du chemin de `raster`
    /// (pré-rastérisation des icônes et des glyphes).
    pub fn fill_path(&mut self, raster: &mut crate::Rasterizer, rule: crate::FillRule) {
        self.data.fill(0);
        let width = self.width as usize;
        #[allow(clippy::cast_possible_wrap)]
        let bounds = Rect::from_ltrb(0, 0, self.width as i32, self.height as i32);
        let data = &mut self.data;
        raster.render(bounds, rule, |x, y, cov| {
            // `render` ne rend que dans `bounds` : x, y ≥ 0.
            let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else {
                return;
            };
            let start = y.saturating_mul(width).saturating_add(x);
            if let Some(dst) = data.get_mut(start..start.saturating_add(cov.len())) {
                dst.copy_from_slice(cov);
            }
        });
    }

    /// Vue en lecture.
    #[must_use]
    pub fn view(&self) -> MaskView<'_> {
        MaskView {
            data: &self.data,
            width: self.width,
            height: self.height,
            stride: self.width as usize,
        }
    }
}

/// Vue en lecture sur un masque de couverture (dans un atlas, par exemple).
#[derive(Clone, Copy, Debug)]
pub struct MaskView<'a> {
    data: &'a [u8],
    width: u32,
    height: u32,
    stride: usize,
}

impl<'a> MaskView<'a> {
    /// Vue sur `data`, `width × height`, `stride` octets par rangée.
    ///
    /// # Errors
    /// Comme [`Canvas::new`].
    pub const fn new(
        data: &'a [u8],
        width: u32,
        height: u32,
        stride: usize,
    ) -> Result<Self, CanvasError> {
        match check_dims(data.len(), width, height, stride) {
            Ok(()) => Ok(Self {
                data,
                width,
                height,
                stride,
            }),
            Err(e) => Err(e),
        }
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

    /// Rangée `y` (`y < height`), largeur exacte.
    pub(crate) fn row(&self, y: usize) -> &'a [u8] {
        let start = y.saturating_mul(self.stride);
        &self.data[start..start.saturating_add(self.width as usize)]
    }
}
