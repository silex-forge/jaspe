//! Source « moteur » : `jaspe-text`.

use alloc::collections::BTreeMap;

use jaspe_geom::{Dir, Exhausted, Fixed, Point, Rect, Work};
use jaspe_raster::{Canvas, Color};
use jaspe_text::{Align, Bounds, Font, GlyphId, GlyphKind, Layout, ShapeCache, bidi::Direction};

use crate::text::{MAX_INK_GLYPHS, TextStyle};

/// Paragraphe mis en forme par le moteur.
pub type Paragraph = jaspe_text::Paragraph;

/// Cache de glyphes rastérisés d'un fil de rendu.
pub type GlyphCache = jaspe_text::GlyphCache;

/// Les deux piles de polices de l'interface (graisses 400 et 600).
#[derive(Clone, Copy, Debug)]
pub struct Fonts<'f, 'a> {
    /// Graisse 400.
    pub regular: &'f [Font<'a>],
    /// Graisse 600.
    pub strong: &'f [Font<'a>],
}

impl<'f, 'a> Fonts<'f, 'a> {
    const fn stack(&self, strong: bool) -> &'f [Font<'a>] {
        if strong { self.strong } else { self.regular }
    }
}

/// Clé de cache d'un englobant de glyphe : pile (0 : 400, 1 : 600), rang
/// de la police dans la pile, glyphe.
type InkKey = (u8, u8, u16);

/// Marge, en pixels, ajoutée autour de l'englobant d'un glyphe : la
/// position du glyphe est arrondie au quart de pixel au dessin (écart d'au
/// plus 1/8 px que l'arrondi vers l'extérieur couvre déjà) ; ce pixel est
/// une sûreté, l'emprise reste ainsi juste au-delà de l'encre exacte. Le
/// rendu rogne de toute façon le texte à l'emprise : rien n'en sort.
const INK_MARGIN: i32 = 1;

/// Cases de la mémoire directe (sur la pile, indexée par les bits bas du
/// glyphe) des englobants mis à l'échelle pendant le calcul d'une encre,
/// moins un.
const INK_MEMO_MASK: usize = 63;

/// Premier paragraphe lu de droite à gauche ?
pub(crate) fn is_rtl(p: &Paragraph) -> bool {
    p.lines().first().is_some_and(|l| l.level % 2 == 1)
}

/// Mise en forme, encre et dessin par le moteur, avec leurs caches.
#[derive(Debug)]
pub(crate) struct Shaper {
    /// Caches de mise en forme gardés d'un texte à l'autre, graisses 400
    /// et 600 : recherches, classes, avances et crénage lus une fois pour
    /// la fenêtre.
    shaping: [ShapeCache; 2],
    /// Englobants réels des glyphes déjà vus (au plus
    /// [`MAX_INK_GLYPHS`]).
    ink: BTreeMap<InkKey, Option<Bounds>>,
    /// Contours lus pour l'encre depuis la création (compteur).
    outlines: u64,
    /// Recherches dans le cache des englobants (compteur).
    ink_lookups: u64,
}

impl Shaper {
    pub(crate) const fn new() -> Self {
        Self {
            shaping: [ShapeCache::new(), ShapeCache::new()],
            ink: BTreeMap::new(),
            outlines: 0,
            ink_lookups: 0,
        }
    }

    pub(crate) const fn ink_outlines(&self) -> u64 {
        self.outlines
    }

    pub(crate) const fn ink_lookups(&self) -> u64 {
        self.ink_lookups
    }

    pub(crate) const fn shaping_resets(&self) -> u64 {
        self.shaping[0]
            .resets()
            .saturating_add(self.shaping[1].resets())
    }

    /// Met `text` en forme ; une mise en forme gardée du même texte
    /// (`reuse`) est remise en page plutôt que refaite (`true` alors).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn shape<'p>(
        &mut self,
        fonts: &Fonts<'_, '_>,
        text: &[u8],
        style: TextStyle,
        width: Option<Fixed>,
        lines: u8,
        dir: Dir,
        reuse: impl Iterator<Item = &'p Paragraph>,
        work: &mut Work,
    ) -> Result<(Paragraph, bool), Exhausted> {
        let stack = fonts.stack(style.strong());
        let layout = Layout {
            max_width: width,
            max_lines: (lines > 0).then_some(usize::from(lines)),
            align: Align::Start,
            direction: if style.auto_dir {
                Direction::Auto
            } else {
                match dir {
                    Dir::Ltr => Direction::Ltr,
                    Dir::Rtl => Direction::Rtl,
                }
            },
            line_height: Fixed::from_int(i32::try_from(style.kind.line_height).unwrap_or(0)),
        };
        let mut reuse = reuse;
        if let Some(r) = reuse.find_map(|p| p.rewrap(stack, text, &layout, work)) {
            return r.map(|p| (p, true));
        }
        let s = jaspe_text::Style::new(i32::try_from(style.kind.size).unwrap_or(0));
        let [regular, strong] = &mut self.shaping;
        let cache = if style.strong() { strong } else { regular };
        jaspe_text::Paragraph::with_cache(stack, text, &s, &layout, work, cache).map(|p| (p, false))
    }

    /// Englobant réel (points du contour, variations comprises) d'un
    /// glyphe, gardé ; un pas de travail par contour lu.
    fn glyph_ink(
        &mut self,
        fonts: &Fonts<'_, '_>,
        strong: bool,
        font: u8,
        g: GlyphId,
        work: &mut Work,
    ) -> Option<Bounds> {
        let key = (u8::from(strong), font, g.0);
        self.ink_lookups = self.ink_lookups.saturating_add(1);
        if let Some(b) = self.ink.get(&key) {
            return *b;
        }
        let b = fonts
            .stack(strong)
            .get(usize::from(font))
            .and_then(|f| f.ink(g).ok())
            .flatten();
        work.spend(1);
        self.outlines = self.outlines.saturating_add(1);
        if self.ink.len() >= MAX_INK_GLYPHS {
            self.ink.clear();
        }
        self.ink.insert(key, b);
        b
    }

    /// Encre d'un paragraphe, relative au coin haut gauche de sa boîte :
    /// union des englobants réels de ses glyphes posés comme
    /// [`Paragraph::draw`] les pose, élargis de [`INK_MARGIN`], et des
    /// cadres des glyphes manquants.
    ///
    /// # Errors
    /// [`Exhausted`] si le budget est dépassé.
    pub(crate) fn ink(
        &mut self,
        fonts: &Fonts<'_, '_>,
        para: &Paragraph,
        style: TextStyle,
        work: &mut Work,
    ) -> Result<Rect, Exhausted> {
        let strong = style.strong();
        let size = i64::from(Fixed::from_int(i32::try_from(style.kind.size).unwrap_or(0)).raw());
        let mut ink = Rect::EMPTY;
        let mut memo = [(u32::MAX, None); INK_MEMO_MASK + 1];
        for line in para.lines() {
            let mut pen = i64::from(line.pen.raw());
            let y = line.baseline.floor();
            for g in para.glyphs().get(line.glyphs.clone()).unwrap_or_default() {
                if !work.spend(1) {
                    return Err(Exhausted {
                        spent: work.spent(),
                        limit: work.limit(),
                    });
                }
                let gx = pen.saturating_add(i64::from(g.x_offset.raw()));
                let gy = i64::from(y.saturating_add(g.y_offset.round()));
                let px = |raw: i64, up: bool| {
                    let v = if up {
                        raw.saturating_add(255).div_euclid(256)
                    } else {
                        raw.div_euclid(256)
                    };
                    i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX })
                };
                let r = match g.kind {
                    GlyphKind::Glyph(id) => {
                        // Englobant mis à l'échelle : mémorisé pour le
                        // paragraphe, un glyphe répété ne refait ni la
                        // recherche dans le cache ni les divisions.
                        let key = (u32::from(g.font) << 16) | u32::from(id.0);
                        let slot = usize::from(id.0) & INK_MEMO_MASK;
                        let hit = memo.get(slot).filter(|m| m.0 == key).map(|m| m.1);
                        let scaled = if let Some(s) = hit {
                            s
                        } else {
                            let s = self.glyph_ink(fonts, strong, g.font, id, work).map(|b| {
                                let upem = fonts
                                    .stack(strong)
                                    .get(usize::from(g.font))
                                    .map_or(1, |f| i64::from(f.units_per_em().max(1)));
                                let scale =
                                    |u: i32| i64::from(u).saturating_mul(size).div_euclid(upem);
                                [
                                    scale(b.x_min),
                                    scale(b.y_min),
                                    scale(b.x_max),
                                    scale(b.y_max),
                                ]
                            });
                            if let Some(m) = memo.get_mut(slot) {
                                *m = (key, s);
                            }
                            s
                        };
                        let Some([x_min, y_min, x_max, y_max]) = scaled else {
                            pen = pen.saturating_add(i64::from(g.advance.raw()));
                            continue;
                        };
                        Rect::from_ltrb(
                            px(gx.saturating_add(x_min), false).saturating_sub(INK_MARGIN),
                            px(gy.saturating_mul(256).saturating_sub(y_max), false)
                                .saturating_sub(INK_MARGIN),
                            px(gx.saturating_add(x_max), true).saturating_add(INK_MARGIN),
                            px(gy.saturating_mul(256).saturating_sub(y_min), true)
                                .saturating_add(INK_MARGIN),
                        )
                    }
                    GlyphKind::Missing(_) => Rect::from_ltrb(
                        px(gx, false).saturating_sub(INK_MARGIN),
                        px(
                            gy.saturating_mul(256)
                                .saturating_sub(size.saturating_mul(7) / 10),
                            false,
                        )
                        .saturating_sub(INK_MARGIN),
                        px(gx.saturating_add(i64::from(g.advance.raw())), true)
                            .saturating_add(INK_MARGIN),
                        px(gy.saturating_mul(256), true).saturating_add(INK_MARGIN),
                    ),
                    GlyphKind::Blank => Rect::EMPTY,
                };
                ink = ink.union(&r);
                pen = pen.saturating_add(i64::from(g.advance.raw()));
            }
        }
        Ok(ink)
    }

    /// Dessine `para`, coin haut gauche en `origin`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        fonts: &Fonts<'_, '_>,
        para: &Paragraph,
        style: TextStyle,
        glyphs: &mut GlyphCache,
        canvas: &mut Canvas<'_>,
        origin: Point,
        color: Color,
        soft: Color,
    ) {
        let strong = style.strong();
        let _ = para.draw(
            fonts.stack(strong),
            glyphs,
            u32::from(strong),
            canvas,
            origin,
            color,
            soft,
        );
    }
}
