//! Formes communes de la charte (6) : contrôle à pans avec contour,
//! anneau de focus, centrage d'un texte.

use jaspe_geom::{Fixed, Point, Rect};
use jaspe_theme::{Token, pan, stroke};
use jaspe_ui::{DisplayList, Item, PaintCx, TextId};

/// Pan des contrôles (boutons, champs, cases), charte 4.2.
pub const CONTROL_PAN: u8 = narrow(pan::CONTROLE);
/// Contour (1 px), charte 4.3.
pub const BORDER: u8 = narrow(stroke::BORDURE);
/// Anneau de focus (2 px), charte 4.3.
pub const FOCUS: u8 = narrow(stroke::FOCUS);

#[allow(clippy::cast_possible_truncation, reason = "borné à 255 juste avant")]
const fn narrow(v: u32) -> u8 {
    if v > 255 { 255 } else { v as u8 }
}

/// Contour d'un contrôle où l'on entre ou que l'on coche : plus franc sous le
/// pointeur.
pub const fn edge(hovered: bool) -> Token {
    if hovered {
        Token::TexteDoux
    } else {
        Token::BordureForte
    }
}

/// Surface de contrôle : polygone à pans plein, puis contour intérieur.
pub fn control(out: &mut DisplayList, rect: Rect, fill: Token, border: Token, width: u8) {
    out.push(Item::Pan {
        rect,
        pan: CONTROL_PAN,
        color: fill,
    });
    out.push(Item::PanRing {
        rect,
        pan: CONTROL_PAN,
        width,
        color: border,
    });
}

/// Anneau de focus de 2 px à l'intérieur du contour de 1 px (pan réduit
/// d'autant, comme `.focus::before` des maquettes).
pub fn focus_ring(out: &mut DisplayList, rect: Rect, color: Token) {
    out.push(Item::PanRing {
        rect: rect.inset(i32::from(BORDER)),
        pan: CONTROL_PAN.saturating_sub(1),
        width: FOCUS,
        color,
    });
}

/// Pose `text` sur une ligne, centré verticalement dans `rect` ; centré
/// horizontalement si `center`, sinon au début (selon le sens de
/// l'interface). Le texte trop long est élidé à la largeur de `rect`.
pub fn line_text(
    cx: &mut PaintCx<'_, '_, '_>,
    out: &mut DisplayList,
    text: TextId,
    rect: Rect,
    center: bool,
    color: Token,
) {
    let width = Fixed::from_int(i32::try_from(rect.width()).unwrap_or(i32::MAX));
    let natural = cx.texts().natural(text);
    let (tw, th) = match natural {
        Some((w, h)) => (w.min(width).ceil(), h.ceil()),
        None => (0, 0),
    };
    let h = i32::try_from(rect.height()).unwrap_or(0);
    let y = rect.y0().saturating_add(h.saturating_sub(th) / 2);
    let x = if center {
        let w = i32::try_from(rect.width()).unwrap_or(0);
        rect.x0().saturating_add(w.saturating_sub(tw) / 2)
    } else {
        rect.x0()
    };
    let box_width = if center {
        Fixed::from_int(tw).max(Fixed::ZERO)
    } else {
        width
    };
    cx.text(out, text, Point::new(x, y), Some(box_width), 1, color);
}

/// Touche d'activation (Espace, Entrée) sans modificateur de raccourci :
/// ni Ctrl, ni Alt, ni touche système (Ctrl+Entrée appartient à
/// l'application) ; Maj ne compte pas (relecture 2, M8).
#[must_use]
pub(crate) const fn plain(m: jaspe_ui::Mods) -> bool {
    !m.ctrl && !m.alt && !m.logo
}
