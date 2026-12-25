//! Redimensionnement : reflow de l'écran principal et de son historique quand
//! la largeur change, simple ajustement des rangées sinon.

use alloc::vec::Vec;

use super::Term;
use crate::cell::Cell;
use crate::cursor::Cursor;
use crate::grid::Grid;
use crate::line::Line;
use crate::reflow::{Sink, is_blank, reflow_into};
use crate::region::ScrollRegion;
use crate::scrollback::Scrollback;
use crate::tabs::TabStops;

impl Term {
    /// Nouvelle taille en cellules. Un changement de largeur redécoupe l'écran
    /// principal et son historique (reflow) ; sinon les rangées en trop passent
    /// dans l'historique, ou en reviennent. Une vue remontée dans l'historique garde sa
    /// première ligne ; une vue en bas y reste.
    pub fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let template = Cell::default();
        let old_rows = self.rows();
        // Première ligne de la vue, comptée depuis le haut de l'historique.
        let scrolled = self.display_offset > 0;
        let top = scrolled.then(|| self.scrollback.len().saturating_sub(self.display_offset));
        let mut reflowed_cursor = None;
        let mut reflowed_saved = None;
        if cols != self.cols() {
            // L'écran principal est redécoupé même sous l'écran alternatif : son
            // curseur est alors celui sauvegardé à l'entrée (mode 1049). Sinon,
            // le curseur vivant et celui de DECSC suivent tous deux leur caractère.
            if self.modes.alt_screen {
                let saved = self.saved_cursor.cursor;
                reflowed_saved = self.reflow_primary(cols, rows, &[saved], top)[0];
            } else {
                let cursors = [self.cursor, self.saved_cursor.cursor];
                let moved = self.reflow_primary(cols, rows, &cursors, top);
                (reflowed_cursor, reflowed_saved) = (moved[0], moved[1]);
            }
        } else {
            self.scrollback.resize_lines(cols, template);
            if rows < old_rows {
                let pushed = self.shrink_rows_into_history(rows, template);
                if scrolled {
                    self.display_offset += pushed;
                }
            }
            self.grid.resize(cols, rows, template);
            if rows > old_rows {
                let pulled = self.grow_rows_from_history(rows - old_rows, template);
                self.display_offset = self.display_offset.saturating_sub(pulled);
            }
        }
        self.alt_grid.resize(cols, rows, template);
        self.region = ScrollRegion::full(rows);
        self.tabs = TabStops::new(cols);
        self.display_offset = self.display_offset.min(self.scrollback.len());
        self.cursor.clamp(cols, rows);
        self.saved_cursor.cursor.clamp(cols, rows);
        self.saved_cursor_alt.cursor.clamp(cols, rows);
        // Après `clamp`, qui borne à l'ancienne position.
        if let Some(at) = reflowed_saved {
            place(&mut self.saved_cursor.cursor, at, cols);
        }
        if let Some(at) = reflowed_cursor {
            place(&mut self.cursor, at, cols);
        }
    }

    /// Octets qu'un terminal de `cols` × `rows` cellules demande au tas, au
    /// plus, avec un historique de `history` octets, changement de largeur
    /// compris (`cols` : la plus grande des deux) : deux historiques, trois
    /// écrans (le principal, le même redécoupé, l'alternatif) dont chaque
    /// cellule porte tous ses combinants, et un mébioctet pour le reste.
    #[must_use]
    pub const fn peak_bytes(cols: usize, rows: usize, history: usize) -> usize {
        2 * history + 3 * rows * Line::max_bytes(cols) + (1 << 20)
    }

    /// Le plus de rangées de `cols` cellules pour que [`Term::peak_bytes`]
    /// reste dans `bytes` ; une au moins.
    #[must_use]
    pub const fn max_rows(cols: usize, history: usize, bytes: usize) -> usize {
        let empty = Self::peak_bytes(cols, 0, history);
        let rows = bytes.saturating_sub(empty) / (Self::peak_bytes(cols, 1, history) - empty);
        if rows == 0 { 1 } else { rows }
    }

    /// Redécoupe l'historique et l'écran principal à `cols` colonnes et rend,
    /// pour chaque curseur, sa nouvelle position (ligne, colonne) dans la grille.
    /// Le premier curseur (le vivant) borne les rangées reprises ; un suivant
    /// au-delà, comme un DECSC périmé, rend `None` et sera seulement borné.
    /// `top`, la première ligne d'une vue remontée, est suivie de même : le
    /// décalage de la vue en sort juste.
    fn reflow_primary(
        &mut self,
        cols: usize,
        rows: usize,
        cursors: &[Cursor],
        top: Option<usize>,
    ) -> Vec<Option<(usize, usize)>> {
        let old = core::mem::replace(&mut self.scrollback, Scrollback::new(0));
        let (max_lines, max_bytes) = (old.max_lines(), old.max_bytes());
        let history = old.len();
        let screen = self.grid.lines();
        let used = used_rows(screen, cursors.first().map_or(0, |c| c.row + 1));
        // De quoi remplir l'historique et l'écran, et la ligne d'avant, qui dit
        // si la première gardée est entière.
        let spare = rows.saturating_add(1);
        let mut kept = Scrollback::new(max_lines.saturating_add(spare));
        let screen_bytes: usize = screen.iter().map(Line::bytes).sum();
        let spare_bytes = Line::new(cols).bytes().saturating_mul(spare);
        kept.limit_bytes(
            max_bytes
                .saturating_add(screen_bytes)
                .saturating_add(spare_bytes),
        );
        let mut out = Sink { kept, count: 0 };
        let positions: Vec<(usize, usize)> = cursors
            .iter()
            .filter(|c| c.row < used)
            .map(|c| (history + c.row, c.col + usize::from(c.pending_wrap)))
            .chain(top.map(|row| (row, 0)))
            .collect();
        let lines = old.into_lines().chain(screen[..used].iter().cloned());
        let mut moved = reflow_into(lines, &positions, cols, &mut out);
        let Sink { mut kept, count } = out;
        let top = top.and_then(|_| moved.pop().flatten());
        // Les curseurs hors des rangées reprises n'ont pas de position.
        let mut moved_iter = moved.into_iter();
        let moved: Vec<_> = cursors
            .iter()
            .map(|c| {
                if c.row < used {
                    moved_iter.next().flatten()
                } else {
                    None
                }
            })
            .collect();
        // Les `rows` dernières lignes à l'écran : aucun texte n'est perdu. Si
        // un curseur était plus haut, il reste en haut de l'écran (l'application
        // qui l'y a mis redessine à la réception du nouveau format).
        let mut rest: Vec<Line> = (0..rows).map_while(|_| kept.pop_newest()).collect();
        rest.reverse();
        let start = count - rest.len();
        self.display_offset = top.map_or(0, |(row, _)| start.saturating_sub(row));
        kept.shrink_whole(max_lines, max_bytes);
        self.scrollback = kept;
        self.grid = Grid::from_lines(cols, rows, rest);
        moved
            .into_iter()
            .map(|at| at.map(|(row, col)| (row.saturating_sub(start), col)))
            .collect()
    }

    /// Avant de tronquer le bas de l'écran principal, pousse assez de lignes
    /// du haut dans l'historique pour que sa dernière ligne écrite et celle du
    /// curseur restent : aucune n'est perdue. Rend leur nombre.
    fn shrink_rows_into_history(&mut self, rows: usize, template: Cell) -> usize {
        // Sous l'écran alternatif, le curseur du principal est le sauvegardé.
        let cursor = if self.modes.alt_screen {
            self.saved_cursor.cursor
        } else {
            self.cursor
        };
        let k = used_rows(self.grid.lines(), cursor.row + 1).saturating_sub(rows);
        if k == 0 {
            return 0;
        }
        let old_bottom = self.rows() - 1;
        let evicted = self.grid.scroll_up(0, old_bottom, k, template);
        self.scrollback.extend(evicted);
        for cursor in self.primary_cursors() {
            // Parti avec sa ligne, il reste en haut, sans retour en attente.
            cursor.pending_wrap &= cursor.row >= k;
            cursor.row = cursor.row.saturating_sub(k);
        }
        k
    }

    /// Les curseurs de l'écran principal : le sauvegardé, et le vivant s'il
    /// n'est pas dans l'écran alternatif.
    fn primary_cursors(&mut self) -> impl Iterator<Item = &mut Cursor> {
        let live = (!self.modes.alt_screen).then_some(&mut self.cursor);
        live.into_iter().chain([&mut self.saved_cursor.cursor])
    }

    /// Après agrandissement, rapatrie depuis l'historique autant de lignes que
    /// de rangées gagnées, au-dessus du contenu existant ; rend leur nombre.
    fn grow_rows_from_history(&mut self, gained: usize, template: Cell) -> usize {
        let k = gained.min(self.scrollback.len());
        if k == 0 {
            return 0;
        }
        let bottom = self.rows() - 1;
        self.grid.scroll_down(0, bottom, k, template);
        for row in (0..k).rev() {
            if let Some(line) = self.scrollback.pop_newest() {
                *self.grid.line_mut(row) = line;
            }
        }
        for cursor in self.primary_cursors() {
            cursor.row += k;
        }
        k
    }
}

/// Rangées de l'écran à garder : jusqu'à la dernière écrite, et `least` au
/// moins.
fn used_rows(screen: &[Line], least: usize) -> usize {
    screen
        .iter()
        .rposition(|l| !l.cells().iter().all(is_blank))
        .map_or(0, |i| i + 1)
        .max(least)
        .min(screen.len())
}

/// Pose un curseur reporté par le reflow ; une colonne égale à la largeur
/// devient un retour à la ligne en attente sur la dernière colonne.
fn place(cursor: &mut Cursor, (row, col): (usize, usize), cols: usize) {
    cursor.row = row;
    cursor.col = col.min(cols - 1);
    cursor.pending_wrap = col >= cols;
}
