//! Barre de défilement (charte 6.9) : 12 px de large, fond `champ`, filet
//! `bordure` de 1 px côté contenu ; poignée de 6 px `bordure_forte`,
//! 8 px `texte_doux` au survol, 8 px `encre` saisie. La barre est plus
//! étroite que la cible de 24 px : la molette, les flèches, Page préc. et
//! Page suiv. font la même chose (exception « équivalent » de WCAG 2.5.8).
//!
//! Composant sans état d'arbre : le widget qui défile (la [`crate::List`])
//! garde un [`ScrollBar`], lui donne sa géométrie et lui passe les
//! événements du pointeur qui tombent dans la barre.

use jaspe_geom::{Point, Rect};
use jaspe_theme::{Token, height};
use jaspe_ui::{Dir, DisplayList, Item};

/// Largeur de la barre (px), `hauteur.barre_defilement`.
pub const WIDTH: i32 = px(height::BARRE_DEFILEMENT);
/// Largeur de la poignée (px), au repos puis survolée ou saisie.
const THUMB: i32 = px(height::POIGNEE_DEFILEMENT);
const THUMB_HOT: i32 = px(height::POIGNEE_DEFILEMENT_SURVOL);

#[allow(clippy::cast_possible_wrap, reason = "jetons de quelques pixels")]
const fn px(v: u32) -> i32 {
    v as i32
}
/// Longueur minimale de la poignée (px) : on la saisit encore.
pub const MIN_THUMB: i32 = 24;

/// État d'une barre verticale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollBar {
    /// Poignée sous le pointeur.
    hovered: bool,
    /// Poignée saisie : écart entre le pointeur et le haut de la poignée.
    grab: Option<i32>,
}

/// Géométrie d'un défilement : vue, contenu, décalage (px). Le contenu
/// et le décalage sont sur 64 bits : un milliard de rangées de 32 px
/// dépasse `i32::MAX` (relecture 2, I4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent {
    /// Hauteur visible.
    pub view: i32,
    /// Hauteur du contenu.
    pub content: i64,
    /// Décalage, entre 0 et `content - view`.
    pub offset: i64,
}

impl Extent {
    /// Décalage le plus grand.
    #[must_use]
    pub fn max_offset(self) -> i64 {
        self.content.saturating_sub(i64::from(self.view)).max(0)
    }

    /// Le contenu dépasse-t-il la vue ?
    #[must_use]
    pub fn overflows(self) -> bool {
        self.content > i64::from(self.view)
    }
}

/// Rectangle de la barre dans `area` : au bout de la ligne (à droite en
/// gauche-à-droite, à gauche en droite-à-gauche).
#[must_use]
pub fn bar_rect(area: Rect, dir: Dir) -> Rect {
    match dir {
        Dir::Ltr => Rect::from_ltrb(
            area.x1().saturating_sub(WIDTH).max(area.x0()),
            area.y0(),
            area.x1(),
            area.y1(),
        ),
        Dir::Rtl => Rect::from_ltrb(
            area.x0(),
            area.y0(),
            area.x0().saturating_add(WIDTH).min(area.x1()),
            area.y1(),
        ),
    }
}

/// Position (haut) et longueur de la poignée dans une piste de `track` px.
fn thumb(track: i32, e: Extent) -> (i32, i32) {
    if !e.overflows() || track <= 0 {
        return (0, track.max(0));
    }
    // Produits sur 128 bits : piste (< 2³¹) × contenu (< 2⁶³) tient.
    let content = i128::from(e.content.max(1));
    let len = i128::from(track)
        .saturating_mul(i128::from(e.view))
        .checked_div(content)
        .unwrap_or(0);
    let len = i32::try_from(len)
        .unwrap_or(track)
        .clamp(MIN_THUMB.min(track), track);
    let room = i128::from(track.saturating_sub(len));
    let max = i128::from(e.max_offset().max(1));
    let top = room
        .saturating_mul(i128::from(e.offset.clamp(0, e.max_offset())))
        .checked_div(max)
        .unwrap_or(0);
    (i32::try_from(top).unwrap_or(0), len)
}

impl ScrollBar {
    /// Poignée saisie ?
    #[must_use]
    pub const fn grabbed(&self) -> bool {
        self.grab.is_some()
    }

    /// Rectangle de la poignée (toute la largeur de la barre, pour la cible).
    #[must_use]
    pub fn thumb_rect(bar: Rect, e: Extent) -> Rect {
        let track = i32::try_from(bar.height()).unwrap_or(0);
        let (top, len) = thumb(track, e);
        let y = bar.y0().saturating_add(top);
        Rect::from_ltrb(bar.x0(), y, bar.x1(), y.saturating_add(len))
    }

    /// Survol : rend vrai si l'aspect change.
    pub fn hover(&mut self, bar: Rect, e: Extent, at: Option<Point>) -> bool {
        let h = e.overflows() && at.is_some_and(|p| Self::thumb_rect(bar, e).contains(p));
        core::mem::replace(&mut self.hovered, h) != h
    }

    /// Bouton enfoncé en `at` dans la barre : saisit la poignée, ou rend le
    /// nouveau décalage d'une page vers le point cliqué.
    pub fn press(&mut self, bar: Rect, e: Extent, at: Point) -> Option<i64> {
        if !e.overflows() {
            return None;
        }
        let t = Self::thumb_rect(bar, e);
        if t.contains(at) {
            self.grab = Some(at.y.saturating_sub(t.y0()));
            return None;
        }
        let page = i64::from(e.view.saturating_sub(e.view / 8).max(1));
        let to = if at.y < t.y0() {
            e.offset.saturating_sub(page)
        } else {
            e.offset.saturating_add(page)
        };
        Some(to.clamp(0, e.max_offset()))
    }

    /// Pointeur déplacé, poignée saisie : rend le nouveau décalage.
    #[must_use]
    pub fn drag(&self, bar: Rect, e: Extent, at: Point) -> Option<i64> {
        let grab = self.grab?;
        let track = i32::try_from(bar.height()).unwrap_or(0);
        let (_, len) = thumb(track, e);
        let room = i128::from(track.saturating_sub(len).max(1));
        let top = i128::from(
            at.y.saturating_sub(bar.y0())
                .saturating_sub(grab)
                .clamp(0, track.saturating_sub(len).max(0)),
        );
        let offset = top
            .saturating_mul(i128::from(e.max_offset()))
            .saturating_add(room.checked_div(2).unwrap_or(0))
            .checked_div(room)
            .unwrap_or(0);
        // `top` est borné à la piste : le décalage l'est au contenu.
        Some(i64::try_from(offset).unwrap_or(0))
    }

    /// Bouton relâché.
    pub const fn release(&mut self) {
        self.grab = None;
    }

    /// Dessine la barre dans `bar`, filet du côté du contenu.
    pub fn paint(&self, out: &mut DisplayList, bar: Rect, e: Extent, dir: Dir) {
        out.push(Item::Rect {
            rect: bar,
            color: Token::Champ,
        });
        let line = match dir {
            Dir::Ltr => Rect::from_ltrb(bar.x0(), bar.y0(), bar.x0().saturating_add(1), bar.y1()),
            Dir::Rtl => Rect::from_ltrb(bar.x1().saturating_sub(1), bar.y0(), bar.x1(), bar.y1()),
        };
        out.push(Item::Rect {
            rect: line,
            color: Token::Bordure,
        });
        if !e.overflows() {
            return;
        }
        let (w, color) = match (self.grab.is_some(), self.hovered) {
            (true, _) => (THUMB_HOT, Token::Encre),
            (false, true) => (THUMB_HOT, Token::TexteDoux),
            (false, false) => (THUMB, Token::BordureForte),
        };
        let t = Self::thumb_rect(bar, e);
        // Centrée dans les 11 px hors filet.
        let inner_x0 = match dir {
            Dir::Ltr => bar.x0().saturating_add(1),
            Dir::Rtl => bar.x0(),
        };
        let x = inner_x0.saturating_add((WIDTH.saturating_sub(1).saturating_sub(w)) / 2);
        let rect = Rect::from_ltrb(
            x,
            t.y0().saturating_add(2),
            x.saturating_add(w),
            t.y1().saturating_sub(2),
        );
        out.push(Item::Pan {
            rect,
            pan: 2,
            color,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Extent, MIN_THUMB, ScrollBar, thumb};
    use jaspe_geom::{Point, Rect};

    #[test]
    fn thumb_spans_the_track_in_proportion() {
        let e = |offset| Extent {
            view: 100,
            content: 400,
            offset,
        };
        assert_eq!(thumb(100, e(0)), (0, 25));
        assert_eq!(thumb(100, e(300)), (75, 25));
        assert_eq!(thumb(100, e(150)).0, 37);
        // Contenu immense : la poignée garde sa longueur minimale.
        let big = Extent {
            view: 100,
            content: i64::MAX,
            offset: i64::MAX,
        };
        assert_eq!(thumb(100, big), (100 - MIN_THUMB, MIN_THUMB));
        // Sans débordement : toute la piste.
        assert_eq!(
            thumb(
                100,
                Extent {
                    view: 100,
                    content: 50,
                    offset: 0
                }
            ),
            (0, 100)
        );
        assert_eq!(thumb(0, e(0)), (0, 0));
        // 2⁴⁸ rangées de 32 px : les produits dépassent 64 bits, la
        // poignée reste proportionnelle.
        let huge = |offset| Extent {
            view: 100,
            content: 1 << 53,
            offset,
        };
        let max = (1_i64 << 53) - 100;
        assert_eq!(thumb(100, huge(max)), (100 - MIN_THUMB, MIN_THUMB));
        assert_eq!(thumb(100, huge(max / 2)).0, (100 - MIN_THUMB) / 2);
    }

    #[test]
    fn dragging_a_huge_content_is_proportional() {
        let bar = Rect::from_ltrb(0, 0, 12, 100);
        let e = Extent {
            view: 100,
            content: 1 << 53,
            offset: 0,
        };
        let mut b = ScrollBar::default();
        assert_eq!(b.press(bar, e, Point::new(6, 5)), None);
        let max = e.max_offset();
        assert_eq!(b.drag(bar, e, Point::new(6, 10_000)), Some(max));
        let mid = b.drag(bar, e, Point::new(6, 5 + 38)).unwrap();
        assert!((mid - max / 2).abs() <= max / 76, "{mid} ≉ {}", max / 2);
    }

    #[test]
    fn dragging_stays_within_the_content() {
        let bar = Rect::from_ltrb(0, 0, 12, 100);
        let e = Extent {
            view: 100,
            content: 400,
            offset: 0,
        };
        let mut b = ScrollBar::default();
        assert_eq!(b.press(bar, e, Point::new(6, 5)), None, "poignée saisie");
        assert!(b.grabbed());
        assert_eq!(b.drag(bar, e, Point::new(6, 10_000)), Some(300));
        assert_eq!(b.drag(bar, e, Point::new(6, -10_000)), Some(0));
        assert_eq!(b.drag(bar, e, Point::new(6, 5 + 37)), Some(148));
        b.release();
        assert_eq!(b.drag(bar, e, Point::new(6, 50)), None);
        // Clic dans la piste : une page (7/8 de la vue) plus bas.
        assert_eq!(b.press(bar, e, Point::new(6, 90)), Some(88));
    }
}
