//! Source « atlas » : `jaspe-atlas`, sans moteur de polices.

use jaspe_atlas::{Atlas, Layout};
use jaspe_geom::{Dir, Exhausted, Fixed, Point, Rect, Work};
use jaspe_raster::{Canvas, Color};

use crate::text::TextStyle;

/// Paragraphe mis en page avec l'atlas.
pub type Paragraph = jaspe_atlas::Paragraph;

/// Rien à garder : les glyphes de l'atlas sont déjà rastérisés. Même nom
/// et même constructeur que le cache du moteur, pour que le code qui
/// prépare les ressources du rendu ([`crate::Resources`]) ne change pas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GlyphCache;

impl GlyphCache {
    /// Cache vide (le budget est sans objet).
    #[must_use]
    pub const fn new(_budget: usize) -> Self {
        Self
    }
}

/// L'atlas de l'interface.
#[derive(Clone, Copy, Debug)]
pub struct Fonts<'f, 'a> {
    /// Atlas (par exemple `jaspe_atlas::BOOT`).
    pub atlas: &'f Atlas<'a>,
}

/// Premier paragraphe lu de droite à gauche ?
pub(crate) const fn is_rtl(p: &Paragraph) -> bool {
    p.rtl()
}

/// Face de l'atlas d'un style : la taille et la graisse exactes, sinon la
/// première face de la même graisse (400 ou 600), sinon la première.
fn face_of(atlas: &Atlas<'_>, style: TextStyle) -> usize {
    let size = u16::try_from(style.kind.size).unwrap_or(0);
    let weight = if style.strong() { 600 } else { 400 };
    atlas.face(size, weight).unwrap_or_else(|| {
        atlas
            .faces
            .iter()
            .position(|f| {
                atlas
                    .weights
                    .get(f.weight)
                    .is_some_and(|w| w.weight == weight)
            })
            .unwrap_or(0)
    })
}

/// Mise en page, encre et dessin par l'atlas (aucun cache : l'atlas est
/// déjà ce que le moteur garderait).
#[derive(Debug)]
pub(crate) struct Shaper;

impl Shaper {
    pub(crate) const fn new() -> Self {
        Self
    }

    pub(crate) const fn ink_outlines(&self) -> u64 {
        0
    }

    pub(crate) const fn ink_lookups(&self) -> u64 {
        0
    }

    pub(crate) const fn shaping_resets(&self) -> u64 {
        0
    }

    /// Met `text` en page (jamais remis en page d'une mise en forme
    /// gardée : l'atlas ne met rien en forme).
    #[allow(clippy::too_many_arguments, clippy::unused_self)]
    pub(crate) fn shape<'p>(
        &mut self,
        fonts: &Fonts<'_, '_>,
        text: &[u8],
        style: TextStyle,
        width: Option<Fixed>,
        lines: u8,
        dir: Dir,
        _reuse: impl Iterator<Item = &'p Paragraph>,
        work: &mut Work,
    ) -> Result<(Paragraph, bool), Exhausted> {
        let layout = Layout {
            max_width: width,
            max_lines: (lines > 0).then_some(usize::from(lines)),
            // Sens automatique : l'atlas n'a que des écritures de gauche à
            // droite, le premier caractère fort l'est toujours.
            rtl: !style.auto_dir && dir == Dir::Rtl,
            line_height: Fixed::from_int(i32::try_from(style.kind.line_height).unwrap_or(0)),
        };
        Paragraph::new(
            fonts.atlas,
            face_of(fonts.atlas, style),
            text,
            &layout,
            work,
        )
        .map(|p| (p, false))
    }

    /// Encre exacte du paragraphe ; un pas par glyphe.
    ///
    /// # Errors
    /// [`Exhausted`] si le budget est dépassé.
    #[allow(clippy::unused_self)]
    pub(crate) fn ink(
        &mut self,
        fonts: &Fonts<'_, '_>,
        para: &Paragraph,
        _style: TextStyle,
        work: &mut Work,
    ) -> Result<Rect, Exhausted> {
        if !work.spend(para.glyphs().len()) {
            return Err(Exhausted {
                spent: work.spent(),
                limit: work.limit(),
            });
        }
        Ok(para.ink(fonts.atlas))
    }

    /// Dessine `para`, coin haut gauche en `origin`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        fonts: &Fonts<'_, '_>,
        para: &Paragraph,
        _style: TextStyle,
        _glyphs: &mut GlyphCache,
        canvas: &mut Canvas<'_>,
        origin: Point,
        color: Color,
        soft: Color,
    ) {
        para.draw(fonts.atlas, canvas, origin, color, soft);
    }
}
