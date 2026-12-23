//! Texte des graphes : trois faces (interface en 400 et en 600, chiffres
//! en chasse fixe) posées au pixel près sur un canevas à l'échelle 1.

use alloc::string::String;
use alloc::vec::Vec;
use jaspe_geom::{Fixed, Point, Rect};
use jaspe_raster::{Canvas, Color};
use jaspe_text::{Font, GlyphCache};

/// Octets du cache de glyphes.
const CACHE: usize = 256 << 10;

/// Face de caractères.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// Police de l'interface, graisse 400.
    Regular,
    /// Police de l'interface, graisse 600.
    Strong,
    /// Chasse fixe : les valeurs qui changent chaque seconde ne bougent
    /// pas.
    Mono,
}

/// Calage d'un texte sur un point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// Le point est le bord gauche.
    Start,
    /// Le point est le milieu.
    Center,
    /// Le point est le bord droit.
    End,
}

/// Dessine et mesure du texte.
pub struct TextPainter {
    regular: Font<'static>,
    strong: Font<'static>,
    mono: Font<'static>,
    cache: GlyphCache,
    trace: Option<Vec<(Rect, String)>>,
}

impl core::fmt::Debug for TextPainter {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TextPainter").finish_non_exhaustive()
    }
}

impl TextPainter {
    /// Peintre de texte sur la police de l'interface `ui` (variable en
    /// graisse) et la police à chasse fixe `mono`. `None` si l'une est
    /// illisible.
    #[must_use]
    pub fn new(ui: &'static [u8], mono: &'static [u8]) -> Option<Self> {
        let ui = Font::parse(ui).ok()?;
        let mono = Font::parse(mono).ok()?;
        Some(Self {
            regular: ui.with_weight(400),
            strong: ui.with_weight(600),
            mono: mono.with_weight(500),
            cache: GlyphCache::new(CACHE),
            trace: None,
        })
    }

    /// Se met à noter la boîte de chaque ligne posée par [`TextPainter::line`] :
    /// de quoi essayer qu'aucun texte n'en recouvre un autre.
    pub fn trace(&mut self) {
        self.trace = Some(Vec::new());
    }

    /// Les boîtes notées depuis la dernière prise (et le texte de chacune).
    pub fn take_trace(&mut self) -> Vec<(Rect, String)> {
        self.trace.as_mut().map(core::mem::take).unwrap_or_default()
    }

    fn face(&self, face: Face) -> (u32, &Font<'static>) {
        match face {
            Face::Regular => (0, &self.regular),
            Face::Strong => (1, &self.strong),
            Face::Mono => (2, &self.mono),
        }
    }

    /// Avance de `c` à `px` pixels par em.
    fn advance(font: &Font<'_>, c: char, px: i32) -> i32 {
        let Some(g) = font.glyph_index(c) else {
            return px / 2;
        };
        let upem = i64::from(font.units_per_em().max(1));
        let v = i64::from(font.advance(g)) * i64::from(px);
        i32::try_from((v + upem / 2) / upem).unwrap_or(0)
    }

    /// Largeur de `text` à `px` pixels par em.
    #[must_use]
    pub fn width(&self, face: Face, px: i32, text: &str) -> i32 {
        let (_, font) = self.face(face);
        text.chars()
            .map(|c| Self::advance(font, c, px))
            .fold(0i32, i32::saturating_add)
    }

    /// `text` raccourci par une ellipse « … » pour tenir dans `room`
    /// pixels ; tel quel s'il tient, vide si même l'ellipse déborde.
    #[must_use]
    pub fn fit(&self, face: Face, px: i32, text: &str, room: i32) -> String {
        if self.width(face, px, text) <= room {
            return String::from(text);
        }
        let ellipsis = "…";
        let dots = self.width(face, px, ellipsis);
        if dots > room {
            return String::new();
        }
        let mut out = String::new();
        let mut used = dots;
        for c in text.chars() {
            let mut buf = [0u8; 4];
            let w = self.width(face, px, c.encode_utf8(&mut buf));
            if used.saturating_add(w) > room {
                break;
            }
            used = used.saturating_add(w);
            out.push(c);
        }
        while out.ends_with(' ') {
            out.pop();
        }
        out.push_str(ellipsis);
        out
    }

    /// Dessine `text` à partir de `x` sur la ligne de base `baseline`.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas<'_>,
        face: Face,
        px: i32,
        text: &str,
        x: i32,
        baseline: i32,
        color: Color,
    ) {
        let (id, _) = self.face(face);
        let font = match face {
            Face::Regular => &self.regular,
            Face::Strong => &self.strong,
            Face::Mono => &self.mono,
        };
        let size = Fixed::from_int(px);
        let mut at = x;
        for c in text.chars() {
            if let Some(g) = font.glyph_index(c)
                && c != ' '
                && c != '\u{A0}'
                && let Ok(Some(img)) = self.cache.glyph(id, font, g, size, 0)
            {
                img.draw(canvas, Point::new(at, baseline), color);
            }
            at = at.saturating_add(Self::advance(font, c, px));
        }
    }

    /// Dessine `text` sur la ligne dont le milieu est `mid_y`, calé sur
    /// `x` : à gauche, centré ou à droite selon `align`. Les chiffres
    /// d'une colonne se posent ainsi les uns sous les autres.
    pub fn line(
        &mut self,
        canvas: &mut Canvas<'_>,
        face: Face,
        px: i32,
        text: &str,
        at: (i32, i32),
        align: Align,
        color: Color,
    ) {
        let w = self.width(face, px, text);
        let left = match align {
            Align::Start => at.0,
            Align::Center => at.0.saturating_sub(w / 2),
            Align::End => at.0.saturating_sub(w),
        };
        // La ligne de base d'un texte centré sur `mid_y` : 35 % du corps
        // sous le milieu (hauteur d'x des deux polices).
        let baseline = at.1.saturating_add(px.saturating_mul(35) / 100);
        if let Some(trace) = self.trace.as_mut() {
            let half = px / 2;
            trace.push((
                Rect::from_ltrb(
                    left,
                    at.1.saturating_sub(half),
                    left.saturating_add(w),
                    at.1.saturating_add(half),
                ),
                String::from(text),
            ));
        }
        self.draw(canvas, face, px, text, left, baseline, color);
    }

    /// Dessine `text` aligné à droite sur `right`.
    pub fn draw_right(
        &mut self,
        canvas: &mut Canvas<'_>,
        face: Face,
        px: i32,
        text: &str,
        right: i32,
        baseline: i32,
        color: Color,
    ) {
        let w = self.width(face, px, text);
        self.draw(
            canvas,
            face,
            px,
            text,
            right.saturating_sub(w),
            baseline,
            color,
        );
    }

    /// Dessine `text` centré sur `middle`.
    pub fn draw_centered(
        &mut self,
        canvas: &mut Canvas<'_>,
        face: Face,
        px: i32,
        text: &str,
        middle: i32,
        baseline: i32,
        color: Color,
    ) {
        let w = self.width(face, px, text);
        self.draw(
            canvas,
            face,
            px,
            text,
            middle.saturating_sub(w / 2),
            baseline,
            color,
        );
    }
}
