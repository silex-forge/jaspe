//! Position et style du curseur d'écriture, et sa forme de sauvegarde.

use crate::cell::Style;
use crate::charset::Charsets;

/// Position et style d'écriture du curseur.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    /// Colonne, depuis 0.
    pub col: usize,
    /// Ligne, depuis 0.
    pub row: usize,
    /// État SGR courant, appliqué aux cellules écrites.
    pub style: Style,
    /// Le curseur est « au-delà » de la dernière colonne : le prochain
    /// caractère imprimable passe à la ligne (si autowrap).
    pub pending_wrap: bool,
}

impl Cursor {
    /// Ramène le curseur dans une grille `cols × rows`. Le retour différé ne
    /// reste que si le curseur n'a pas bougé et qu'il est toujours sur la
    /// dernière colonne.
    pub fn clamp(&mut self, cols: usize, rows: usize) {
        let (last_col, last_row) = (cols.saturating_sub(1), rows.saturating_sub(1));
        self.pending_wrap &= self.col == last_col && self.row <= last_row;
        self.col = self.col.min(last_col);
        self.row = self.row.min(last_row);
    }
}

/// Forme demandée par DECSCUSR ; le renderer décide de l'apparence exacte.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorShape {
    /// Pavé.
    #[default]
    Block,
    /// Soulignement.
    Underline,
    /// Barre verticale.
    Beam,
}

impl CursorShape {
    /// Forme demandée par DECSCUSR (`CSI n SP q`).
    pub fn from_decscusr(param: u16) -> Self {
        match param {
            3 | 4 => Self::Underline,
            5 | 6 => Self::Beam,
            _ => Self::Block,
        }
    }
}

/// Curseur sauvegardé par DECSC / CSI s, avec le contexte qui l'accompagne.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SavedCursor {
    /// Curseur sauvé.
    pub cursor: Cursor,
    /// Mode d'origine (DECOM) au moment de la sauvegarde.
    pub origin: bool,
    /// Jeux de caractères au moment de la sauvegarde.
    pub charsets: Charsets,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_brings_cursor_inside_grid_and_cancels_wrap() {
        let mut c = Cursor {
            col: 9,
            row: 7,
            pending_wrap: true,
            ..Cursor::default()
        };
        c.clamp(4, 2);
        assert_eq!((c.col, c.row), (3, 1));
        assert!(!c.pending_wrap);
        for (cols, rows, kept) in [(4, 2, true), (4, 9, true), (5, 2, false), (4, 1, false)] {
            let mut c = Cursor {
                pending_wrap: true,
                ..c
            };
            c.clamp(cols, rows);
            assert_eq!(c.pending_wrap, kept, "{cols} × {rows}");
        }
    }

    #[test]
    fn decscusr_mapping() {
        assert_eq!(CursorShape::from_decscusr(0), CursorShape::Block);
        assert_eq!(CursorShape::from_decscusr(1), CursorShape::Block);
        assert_eq!(CursorShape::from_decscusr(2), CursorShape::Block);
        assert_eq!(CursorShape::from_decscusr(3), CursorShape::Underline);
        assert_eq!(CursorShape::from_decscusr(4), CursorShape::Underline);
        assert_eq!(CursorShape::from_decscusr(5), CursorShape::Beam);
        assert_eq!(CursorShape::from_decscusr(6), CursorShape::Beam);
        assert_eq!(CursorShape::from_decscusr(99), CursorShape::Block);
    }
}
