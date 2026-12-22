//! Filets et pavés (U+2500 à U+259F) dessinés à la cellule près plutôt que
//! pris dans la police : les glyphes de JetBrains Mono n'occupent pas
//! toute la hauteur d'une ligne de 20 unités, et des cadres tracés par
//! glyphes auraient des trous entre deux lignes. Les filets en tirets
//! restent ceux de la police.

use alloc::vec::Vec;

use jaspe_geom::Rect;

/// Un aplat à poser : sa zone et sa couverture (255 : la couleur du texte ;
/// moins : mélangée au fond, pour les pavés ombrés).
pub(crate) type Piece = (Rect, u8);

/// Bras d'un filet : gauche, haut, droite, bas ; 0 rien, 1 fin, 2 gras,
/// 3 double.
type Arms = [u8; 4];

/// Bras des filets de U+2500 à U+257F (`None` : tirets, laissés à la
/// police).
fn arms(c: char) -> Option<Arms> {
    const L: usize = 0;
    const U: usize = 1;
    const R: usize = 2;
    const D: usize = 3;
    // Chaque entrée : (bras, poids) pour les filets simples et gras.
    let spec: &[(usize, u8)] = match c {
        '─' => &[(L, 1), (R, 1)],
        '━' => &[(L, 2), (R, 2)],
        '│' => &[(U, 1), (D, 1)],
        '┃' => &[(U, 2), (D, 2)],
        '┌' | '╭' => &[(R, 1), (D, 1)],
        '┍' => &[(R, 2), (D, 1)],
        '┎' => &[(R, 1), (D, 2)],
        '┏' => &[(R, 2), (D, 2)],
        '┐' | '╮' => &[(L, 1), (D, 1)],
        '┑' => &[(L, 2), (D, 1)],
        '┒' => &[(L, 1), (D, 2)],
        '┓' => &[(L, 2), (D, 2)],
        '└' | '╰' => &[(U, 1), (R, 1)],
        '┕' => &[(U, 1), (R, 2)],
        '┖' => &[(U, 2), (R, 1)],
        '┗' => &[(U, 2), (R, 2)],
        '┘' | '╯' => &[(U, 1), (L, 1)],
        '┙' => &[(U, 1), (L, 2)],
        '┚' => &[(U, 2), (L, 1)],
        '┛' => &[(U, 2), (L, 2)],
        '├' => &[(U, 1), (D, 1), (R, 1)],
        '┝' => &[(U, 1), (D, 1), (R, 2)],
        '┞' => &[(U, 2), (R, 1), (D, 1)],
        '┟' => &[(U, 1), (R, 1), (D, 2)],
        '┠' => &[(U, 2), (D, 2), (R, 1)],
        '┡' => &[(U, 2), (R, 2), (D, 1)],
        '┢' => &[(U, 1), (R, 2), (D, 2)],
        '┣' => &[(U, 2), (D, 2), (R, 2)],
        '┤' => &[(U, 1), (D, 1), (L, 1)],
        '┥' => &[(U, 1), (D, 1), (L, 2)],
        '┦' => &[(U, 2), (L, 1), (D, 1)],
        '┧' => &[(U, 1), (L, 1), (D, 2)],
        '┨' => &[(U, 2), (D, 2), (L, 1)],
        '┩' => &[(U, 2), (L, 2), (D, 1)],
        '┪' => &[(U, 1), (L, 2), (D, 2)],
        '┫' => &[(U, 2), (D, 2), (L, 2)],
        '┬' => &[(L, 1), (R, 1), (D, 1)],
        '┭' => &[(L, 2), (R, 1), (D, 1)],
        '┮' => &[(L, 1), (R, 2), (D, 1)],
        '┯' => &[(L, 2), (R, 2), (D, 1)],
        '┰' => &[(L, 1), (R, 1), (D, 2)],
        '┱' => &[(L, 2), (R, 1), (D, 2)],
        '┲' => &[(L, 1), (R, 2), (D, 2)],
        '┳' => &[(L, 2), (R, 2), (D, 2)],
        '┴' => &[(L, 1), (R, 1), (U, 1)],
        '┵' => &[(L, 2), (R, 1), (U, 1)],
        '┶' => &[(L, 1), (R, 2), (U, 1)],
        '┷' => &[(L, 2), (R, 2), (U, 1)],
        '┸' => &[(L, 1), (R, 1), (U, 2)],
        '┹' => &[(L, 2), (R, 1), (U, 2)],
        '┺' => &[(L, 1), (R, 2), (U, 2)],
        '┻' => &[(L, 2), (R, 2), (U, 2)],
        '┼' => &[(L, 1), (R, 1), (U, 1), (D, 1)],
        '┽' => &[(L, 2), (R, 1), (U, 1), (D, 1)],
        '┾' => &[(L, 1), (R, 2), (U, 1), (D, 1)],
        '┿' => &[(L, 2), (R, 2), (U, 1), (D, 1)],
        '╀' => &[(U, 2), (D, 1), (L, 1), (R, 1)],
        '╁' => &[(D, 2), (U, 1), (L, 1), (R, 1)],
        '╂' => &[(U, 2), (D, 2), (L, 1), (R, 1)],
        '╃' => &[(U, 2), (L, 2), (R, 1), (D, 1)],
        '╄' => &[(U, 2), (R, 2), (L, 1), (D, 1)],
        '╅' => &[(D, 2), (L, 2), (U, 1), (R, 1)],
        '╆' => &[(D, 2), (R, 2), (U, 1), (L, 1)],
        '╇' => &[(U, 2), (L, 2), (R, 2), (D, 1)],
        '╈' => &[(D, 2), (L, 2), (R, 2), (U, 1)],
        '╉' => &[(U, 2), (D, 2), (L, 2), (R, 1)],
        '╊' => &[(U, 2), (D, 2), (R, 2), (L, 1)],
        '╋' => &[(L, 2), (R, 2), (U, 2), (D, 2)],
        '═' => &[(L, 3), (R, 3)],
        '║' => &[(U, 3), (D, 3)],
        '╒' => &[(D, 1), (R, 3)],
        '╓' => &[(D, 3), (R, 1)],
        '╔' => &[(D, 3), (R, 3)],
        '╕' => &[(D, 1), (L, 3)],
        '╖' => &[(D, 3), (L, 1)],
        '╗' => &[(D, 3), (L, 3)],
        '╘' => &[(U, 1), (R, 3)],
        '╙' => &[(U, 3), (R, 1)],
        '╚' => &[(U, 3), (R, 3)],
        '╛' => &[(U, 1), (L, 3)],
        '╜' => &[(U, 3), (L, 1)],
        '╝' => &[(U, 3), (L, 3)],
        '╞' => &[(U, 1), (D, 1), (R, 3)],
        '╟' => &[(U, 3), (D, 3), (R, 1)],
        '╠' => &[(U, 3), (D, 3), (R, 3)],
        '╡' => &[(U, 1), (D, 1), (L, 3)],
        '╢' => &[(U, 3), (D, 3), (L, 1)],
        '╣' => &[(U, 3), (D, 3), (L, 3)],
        '╤' => &[(L, 3), (R, 3), (D, 1)],
        '╥' => &[(L, 1), (R, 1), (D, 3)],
        '╦' => &[(L, 3), (R, 3), (D, 3)],
        '╧' => &[(L, 3), (R, 3), (U, 1)],
        '╨' => &[(L, 1), (R, 1), (U, 3)],
        '╩' => &[(L, 3), (R, 3), (U, 3)],
        '╪' => &[(L, 3), (R, 3), (U, 1), (D, 1)],
        '╫' => &[(L, 1), (R, 1), (U, 3), (D, 3)],
        '╬' => &[(L, 3), (R, 3), (U, 3), (D, 3)],
        '╴' => &[(L, 1)],
        '╵' => &[(U, 1)],
        '╶' => &[(R, 1)],
        '╷' => &[(D, 1)],
        '╸' => &[(L, 2)],
        '╹' => &[(U, 2)],
        '╺' => &[(R, 2)],
        '╻' => &[(D, 2)],
        '╼' => &[(L, 1), (R, 2)],
        '╽' => &[(U, 1), (D, 2)],
        '╾' => &[(L, 2), (R, 1)],
        '╿' => &[(U, 2), (D, 1)],
        _ => return None,
    };
    let mut arms = [0; 4];
    for &(side, weight) in spec {
        if let Some(a) = arms.get_mut(side) {
            *a = weight;
        }
    }
    Some(arms)
}

/// Les aplats de `c` dans la cellule `cell` (pixels), traits de `stroke`
/// pixels ; `None` : ni filet ni pavé connu (la police le dessine).
pub(crate) fn pieces(c: char, cell: Rect, stroke: i32) -> Option<Vec<Piece>> {
    let pieces = match arms(c) {
        Some(arms) => lines(arms, cell, stroke.max(1)),
        None => blocks(c, cell)?,
    };
    // Un double épais dans une cellule étroite déborderait : rogné.
    Some(
        pieces
            .into_iter()
            .map(|(r, a)| (r.intersect(&cell), a))
            .filter(|(r, _)| !r.is_empty())
            .collect(),
    )
}

/// Les bras d'un filet. Chaque bras va du bord de la cellule jusqu'au-delà
/// du centre, de la moitié du trait le plus épais : les bras se
/// rejoignent sans trou.
fn lines(arms: Arms, cell: Rect, t: i32) -> Vec<Piece> {
    let [left, up, right, down] = arms;
    let cx = cell
        .x0()
        .saturating_add(i32::try_from(cell.width() / 2).unwrap_or(0));
    let cy = cell
        .y0()
        .saturating_add(i32::try_from(cell.height() / 2).unwrap_or(0));
    let thick = |w: u8| -> i32 {
        match w {
            2 => t.saturating_mul(2),
            3 => t.saturating_mul(3),
            _ => t,
        }
    };
    let reach = arms.iter().map(|w| thick(*w)).max().unwrap_or(t) / 2;
    // Lignes d'un bras de poids `w` centré sur `c` : une, ou deux pour un
    // double (séparées d'un trait).
    let bands = |w: u8, center: i32| -> Vec<(i32, i32)> {
        let half = |th: i32| center.saturating_sub(th / 2);
        match w {
            3 => {
                let a = center.saturating_sub(t.saturating_add(t / 2));
                let b = center.saturating_add(t / 2).saturating_add(t % 2);
                [(a, a.saturating_add(t)), (b, b.saturating_add(t))].to_vec()
            }
            _ => {
                let th = thick(w);
                let s = half(th);
                [(s, s.saturating_add(th))].to_vec()
            }
        }
    };
    let mut out = Vec::new();
    for (w, x0, x1) in [
        (left, cell.x0(), cx.saturating_add(reach)),
        (right, cx.saturating_sub(reach), cell.x1()),
    ] {
        if w > 0 {
            for (y0, y1) in bands(w, cy) {
                out.push((Rect::from_ltrb(x0, y0, x1, y1), 255));
            }
        }
    }
    for (w, y0, y1) in [
        (up, cell.y0(), cy.saturating_add(reach)),
        (down, cy.saturating_sub(reach), cell.y1()),
    ] {
        if w > 0 {
            for (x0, x1) in bands(w, cx) {
                out.push((Rect::from_ltrb(x0, y0, x1, y1), 255));
            }
        }
    }
    out
}

/// Pavés de U+2580 à U+259F : huitièmes, moitiés, quarts, ombres.
fn blocks(c: char, cell: Rect) -> Option<Vec<Piece>> {
    let (x0, y0, x1, y1) = (cell.x0(), cell.y0(), cell.x1(), cell.y1());
    let w = i32::try_from(cell.width()).unwrap_or(0);
    let h = i32::try_from(cell.height()).unwrap_or(0);
    // Abscisse et ordonnée à `n` huitièmes.
    let x = |n: i32| x0.saturating_add(w.saturating_mul(n) / 8);
    let y = |n: i32| y0.saturating_add(h.saturating_mul(n) / 8);
    let full = |a: u8| Some([(cell, a)].to_vec());
    let one = |r: Rect| Some([(r, 255)].to_vec());
    let (mx, my) = (x(4), y(4));
    let quads = |ul: bool, ur: bool, ll: bool, lr: bool| {
        let mut out = Vec::new();
        for (on, r) in [
            (ul, Rect::from_ltrb(x0, y0, mx, my)),
            (ur, Rect::from_ltrb(mx, y0, x1, my)),
            (ll, Rect::from_ltrb(x0, my, mx, y1)),
            (lr, Rect::from_ltrb(mx, my, x1, y1)),
        ] {
            if on {
                out.push((r, 255));
            }
        }
        Some(out)
    };
    match c {
        '▀' => one(Rect::from_ltrb(x0, y0, x1, my)),
        '▁'..='▇' => {
            let n = i32::try_from(u32::from(c).saturating_sub(0x2580)).unwrap_or(0);
            one(Rect::from_ltrb(x0, y(8_i32.saturating_sub(n)), x1, y1))
        }
        '█' => full(255),
        '▉'..='▏' => {
            let n = i32::try_from(u32::from(c).saturating_sub(0x2588)).unwrap_or(0);
            one(Rect::from_ltrb(x0, y0, x(8_i32.saturating_sub(n)), y1))
        }
        '▐' => one(Rect::from_ltrb(mx, y0, x1, y1)),
        '░' => full(64),
        '▒' => full(128),
        '▓' => full(192),
        '▔' => one(Rect::from_ltrb(x0, y0, x1, y(1))),
        '▕' => one(Rect::from_ltrb(x(7), y0, x1, y1)),
        '▖' => quads(false, false, true, false),
        '▗' => quads(false, false, false, true),
        '▘' => quads(true, false, false, false),
        '▙' => quads(true, false, true, true),
        '▚' => quads(true, false, false, true),
        '▛' => quads(true, true, true, false),
        '▜' => quads(true, true, false, true),
        '▝' => quads(false, true, false, false),
        '▞' => quads(false, true, true, false),
        '▟' => quads(false, true, true, true),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: Rect = Rect::from_ltrb(10, 20, 18, 40);

    fn covers(pieces: &[Piece], x: i32, y: i32) -> bool {
        pieces
            .iter()
            .any(|(r, _)| r.contains(jaspe_geom::Point::new(x, y)))
    }

    #[test]
    fn lines_reach_every_edge_they_name() {
        let h = pieces('─', CELL, 1).unwrap();
        assert!(covers(&h, 10, 30) && covers(&h, 17, 30));
        assert!(!covers(&h, 14, 20) && !covers(&h, 14, 39));
        let v = pieces('│', CELL, 1).unwrap();
        assert!(
            covers(&v, 14, 20) && covers(&v, 14, 39),
            "toute la hauteur : pas de trou entre deux lignes"
        );
        let cross = pieces('┼', CELL, 1).unwrap();
        for (x, y) in [(10, 30), (17, 30), (14, 20), (14, 39)] {
            assert!(covers(&cross, x, y), "({x}, {y})");
        }
        let corner = pieces('┌', CELL, 1).unwrap();
        assert!(covers(&corner, 17, 30) && covers(&corner, 14, 39) && covers(&corner, 14, 30));
        assert!(!covers(&corner, 10, 30) && !covers(&corner, 14, 20));
    }

    #[test]
    fn heavy_and_double_lines_are_wider() {
        let width = |c: char| {
            pieces(c, CELL, 2)
                .unwrap()
                .iter()
                .map(|(r, _)| r.height())
                .sum::<u32>()
        };
        assert_eq!(width('─'), 4, "deux bras de 2");
        assert_eq!(width('━'), 8);
        let double = pieces('═', CELL, 2).unwrap();
        assert_eq!(double.len(), 4, "deux lignes par bras");
        assert!(!covers(&double, 14, 30), "le milieu du double est vide");
    }

    #[test]
    fn blocks_and_shades() {
        assert_eq!(pieces('█', CELL, 1).unwrap(), [(CELL, 255)]);
        assert_eq!(
            pieces('▀', CELL, 1).unwrap(),
            [(Rect::from_ltrb(10, 20, 18, 30), 255)]
        );
        assert_eq!(
            pieces('▄', CELL, 1).unwrap(),
            [(Rect::from_ltrb(10, 30, 18, 40), 255)]
        );
        assert_eq!(
            pieces('▌', CELL, 1).unwrap(),
            [(Rect::from_ltrb(10, 20, 14, 40), 255)]
        );
        assert_eq!(
            pieces('▁', CELL, 1).unwrap(),
            [(Rect::from_ltrb(10, 37, 18, 40), 255)]
        );
        assert_eq!(
            pieces('▏', CELL, 1).unwrap(),
            [(Rect::from_ltrb(10, 20, 11, 40), 255)]
        );
        assert_eq!(pieces('▒', CELL, 1).unwrap(), [(CELL, 128)]);
        assert_eq!(pieces('▚', CELL, 1).unwrap().len(), 2);
        assert!(pieces('a', CELL, 1).is_none());
        assert!(
            pieces('┄', CELL, 1).is_none(),
            "les tirets restent à la police"
        );
    }

    #[test]
    fn every_drawn_piece_stays_in_its_cell() {
        for c in '\u{2500}'..='\u{259F}' {
            for stroke in 1..=3 {
                if let Some(ps) = pieces(c, CELL, stroke) {
                    for (r, _) in ps {
                        assert!(CELL.contains_rect(&r) && !r.is_empty(), "{c} {r:?}");
                    }
                }
            }
        }
    }
}
