//! Plages de rangée et rectangles à pans coupés à 45°.

use crate::{Point, Rect, clamp_i32};

/// Plage demi-ouverte `[x0, x1)` d'une rangée de pixels, jamais vide quand
/// elle sort de [`Span::new`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    /// Premier pixel (inclus).
    pub x0: i32,
    /// Fin (exclue).
    pub x1: i32,
}

impl Span {
    /// Plage `[x0, x1)`, ou `None` si elle est vide.
    #[must_use]
    pub const fn new(x0: i32, x1: i32) -> Option<Self> {
        if x0 < x1 { Some(Self { x0, x1 }) } else { None }
    }

    /// Nombre de pixels.
    #[must_use]
    pub const fn len(&self) -> u32 {
        self.x1.abs_diff(self.x0)
    }

    /// Vrai si la plage est vide (seulement pour une plage construite à la
    /// main).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.x0 >= self.x1
    }

    /// Intersection.
    #[must_use]
    pub fn intersect(&self, other: &Self) -> Option<Self> {
        Self::new(self.x0.max(other.x0), self.x1.min(other.x1))
    }

    /// `self` privée de `other` : au plus deux morceaux, gauche puis droit.
    #[must_use]
    pub fn minus(&self, other: &Self) -> [Option<Self>; 2] {
        [
            Self::new(self.x0, self.x1.min(other.x0)),
            Self::new(self.x0.max(other.x1), self.x1),
        ]
    }
}

/// Rectangle aux quatre coins coupés à 45° d'un pan de `pan` px (charte
/// 4.2), en escalier exact, sans anticrénelage : la rangée `y0 + i`
/// (`i < pan`) commence à `x0 + pan − i` et finit à `x1 − (pan − i)` ;
/// symétriquement en bas. Chaque coin retire `p(p + 1)/2` pixels.
///
/// Le pan effectif est borné par la moitié du petit côté
/// ([`PanRect::effective_pan`]) : toute valeur donne une forme définie.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PanRect {
    /// Rectangle englobant.
    pub rect: Rect,
    /// Longueur demandée du pan, en px.
    pub pan: u32,
}

impl PanRect {
    /// Rectangle `rect` à pans de `pan`.
    #[must_use]
    pub const fn new(rect: Rect, pan: u32) -> Self {
        Self { rect, pan }
    }

    /// Rectangle sans pan (rognage rectangulaire simple).
    #[must_use]
    pub const fn plain(rect: Rect) -> Self {
        Self::new(rect, 0)
    }

    /// Pan réellement dessiné : `min(pan, largeur/2, hauteur/2)`.
    #[must_use]
    pub const fn effective_pan(&self) -> u32 {
        let half_w = self.rect.width() / 2;
        let half_h = self.rect.height() / 2;
        let m = if half_w < half_h { half_w } else { half_h };
        if self.pan < m { self.pan } else { m }
    }

    /// Plage couverte par la rangée `y`, ou `None` hors de la forme.
    #[must_use]
    pub const fn row_span(&self, y: i32) -> Option<Span> {
        let r = &self.rect;
        if r.is_empty() || y < r.y0() || y >= r.y1() {
            return None;
        }
        let p = self.effective_pan();
        let from_top = y.abs_diff(r.y0());
        let from_bottom = r.y1().abs_diff(y).saturating_sub(1);
        let d = if from_top < from_bottom {
            from_top
        } else {
            from_bottom
        };
        let inset = p.saturating_sub(d) as i64;
        Span::new(
            clamp_i32((r.x0() as i64).saturating_add(inset)),
            clamp_i32((r.x1() as i64).saturating_sub(inset)),
        )
    }

    /// Vrai si le pixel `p` est dans la forme.
    #[must_use]
    pub const fn contains(&self, p: Point) -> bool {
        match self.row_span(p.y) {
            Some(s) => s.x0 <= p.x && p.x < s.x1,
            None => false,
        }
    }

    /// Forme intérieure d'un contour d'épaisseur `width` : rectangle rentré
    /// de `width`, pan réduit de `width`. Le pan intérieur `p − w` garde à
    /// l'escalier diagonal une épaisseur horizontale de `w` pixels, comme
    /// les côtés droits ; le contour se dessine en remplissant la forme
    /// extérieure privée de l'intérieure (charte 13.1).
    #[must_use]
    pub const fn inset(&self, width: i32) -> Self {
        let p = self.effective_pan();
        let pan = if width >= 0 {
            p.saturating_sub(width.unsigned_abs())
        } else {
            p.saturating_add(width.unsigned_abs())
        };
        Self::new(self.rect.inset(width), pan)
    }

    /// Forme décalée (pan inchangé).
    #[must_use]
    pub const fn translate(&self, dx: i32, dy: i32) -> Self {
        Self::new(self.rect.translate(dx, dy), self.pan)
    }
}
