//! Redimensionnement : reflow de l'écran principal et de son historique quand
//! la largeur change, simple ajustement des rangées sinon.

use alloc::vec::Vec;

use super::{Parked, Term};
use crate::cell::Cell;
use crate::cursor::Cursor;
use crate::grid::Grid;
use crate::line::Line;
use crate::links::LinkTable;
use crate::outbox::Outbox;
use crate::reflow::{Sink, passage_bytes, reflow_into};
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
                let saved = [(self.saved_cursor.cursor, self.parked[1])];
                let moved = self.reflow_primary(cols, rows, &saved, top);
                reflowed_saved = moved.first().copied().flatten();
            } else {
                let cursors = [
                    (self.cursor, self.parked[0]),
                    (self.saved_cursor.cursor, self.parked[1]),
                ];
                let moved = self.reflow_primary(cols, rows, &cursors, top);
                reflowed_cursor = moved.first().copied().flatten();
                reflowed_saved = moved.get(1).copied().flatten();
                self.parked[0] = reflowed_cursor.and_then(|at| self.park(at));
            }
            self.parked[1] = reflowed_saved.and_then(|at| self.park(at));
            let start = self.scrollback.above();
            for at in [&mut reflowed_cursor, &mut reflowed_saved] {
                *at = at.map(|(row, col)| (row.saturating_sub(start), col));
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

    /// Octets qu'un terminal demande au tas, au plus, avec un historique de
    /// `lines` lignes et `history` octets, tant que ses tailles tiennent
    /// toutes dans `cols` × `rows`.
    ///
    /// **Ce qu'il tient toujours** :
    ///
    /// - l'historique et son anneau ([`Scrollback::ring_bytes`]) ;
    /// - trois écrans, chaque cellule portant tous ses combinants
    ///   ([`Line::max_bytes`]) : le principal, l'alternatif, et le principal
    ///   redécoupé ou la copie que l'hôte garde pour dessiner, à lâcher avant
    ///   de redimensionner ; plus trois places d'anneau par rangée ;
    /// - la table des liens, à sa borne ;
    /// - les réponses en attente, dans un tampon qui a pu doubler ;
    /// - les titres et le presse-papiers ([`Term::TEXTS`]), un octet de
    ///   taquet par colonne.
    ///
    /// **Ce qu'il prend le temps d'une opération**, une seule à la fois, donc
    /// la plus grande des deux :
    ///
    /// - changer de largeur : un second historique, deux anneaux (le nouveau
    ///   qui grandit), le passage (`reflow::passage_bytes`), des taquets
    ///   neufs ;
    /// - interpréter une séquence : un anneau et des réponses qui grandissent,
    ///   un écran de lignes vierges (défilement), les combinants d'une ligne
    ///   qui se décale, [`Term::PASSING`].
    ///
    /// D'une forme à une autre, c'est la plus grande des deux bornes.
    /// `usize::MAX` : pas de borne qui se compte. Une copie de l'écran
    /// ([`Term::snapshot`]) n'y est pas.
    #[must_use]
    pub const fn peak_bytes(cols: usize, rows: usize, lines: usize, history: usize) -> usize {
        let ring = Scrollback::ring_bytes(lines);
        let screens = rows.saturating_mul(3 * size_of::<Line>());
        let held = history
            .saturating_add(ring)
            .saturating_add(screens)
            .saturating_add(rows.saturating_mul(Line::max_bytes(cols)).saturating_mul(3))
            .saturating_add(LinkTable::MAX_BYTES)
            .saturating_add(2 * Outbox::MAX_RESPONSES)
            .saturating_add(Self::TEXTS)
            .saturating_add(cols);
        let resizing = history
            .saturating_add(ring.saturating_mul(2))
            .saturating_add(passage_bytes(cols))
            .saturating_add(cols);
        let blank = size_of::<Line>().saturating_add(cols.saturating_mul(size_of::<Cell>()));
        let reading = ring
            .saturating_add(Outbox::MAX_RESPONSES)
            .saturating_add(rows.saturating_mul(blank))
            .saturating_add(Line::max_bytes(cols))
            .saturating_add(Self::PASSING);
        held.saturating_add(if resizing > reading {
            resizing
        } else {
            reading
        })
    }

    /// Le plus de rangées de `cols` cellules pour que [`Term::peak_bytes`]
    /// reste dans `bytes` ; `None` si pas même une n'y tient.
    #[must_use]
    pub const fn max_rows(
        cols: usize,
        lines: usize,
        history: usize,
        bytes: usize,
    ) -> Option<usize> {
        // La borne croît avec les rangées : dichotomie, « tient » à gauche.
        let (mut fits, mut over) = (0, bytes / size_of::<Line>() + 1);
        while over - fits > 1 {
            let half = fits + (over - fits) / 2;
            if Self::peak_bytes(cols, half, lines, history) <= bytes {
                fits = half;
            } else {
                over = half;
            }
        }
        if fits > 0 { Some(fits) } else { None }
    }

    /// La position (rang de ligne depuis le début, colonne) d'un curseur, à
    /// retenir si elle est au-dessus de l'écran.
    fn park(&self, (line, col): (usize, usize)) -> Option<Parked> {
        (line < self.scrollback.above()).then(|| Parked {
            line,
            col: col.min(self.cols() - 1),
            pending_wrap: col >= self.cols(),
        })
    }

    /// Redécoupe l'historique et l'écran principal à `cols` colonnes et rend,
    /// pour chaque curseur, sa nouvelle position : rang de sa ligne depuis le
    /// début ([`Scrollback::above`] : la première rangée de l'écran), colonne.
    /// Le premier curseur (le vivant) borne les rangées reprises ; un suivant
    /// au-delà, comme un DECSC périmé, rend `None` et sera seulement borné.
    /// `top`, la première ligne d'une vue remontée, est suivie de même : le
    /// décalage de la vue en sort juste.
    fn reflow_primary(
        &mut self,
        cols: usize,
        rows: usize,
        cursors: &[(Cursor, Option<Parked>)],
        top: Option<usize>,
    ) -> Vec<Option<(usize, usize)>> {
        let old = core::mem::replace(&mut self.scrollback, Scrollback::new(0));
        let (max_lines, max_bytes) = (old.max_lines(), old.max_bytes());
        let history = old.len();
        // Première ligne gardée, comptée comme `Scrollback::above`.
        let first = old.above().wrapping_sub(history);
        let screen = self.grid.lines();
        let used = used_rows(screen, cursors.first().map_or(0, |(c, _)| c.row + 1));
        // De quoi remplir l'historique et l'écran, et la ligne d'avant, qui dit
        // si la première gardée est entière. En octets, l'historique et un
        // écran au plus lourd : la part que `peak_bytes` compte.
        let mut kept = Scrollback::new(max_lines.saturating_add(rows).saturating_add(1));
        let screen_bytes = rows.saturating_mul(Line::max_bytes(cols));
        kept.limit_bytes(max_bytes.saturating_add(screen_bytes));
        let mut out = Sink { kept, count: 0 };
        // Où est chaque curseur dans ces lignes : à l'écran, ou là où il est
        // parti. Hors des rangées reprises ou de l'historique : nulle part.
        let at = |&(c, parked): &(Cursor, Option<Parked>)| match parked {
            Some(p) => {
                let row = p.line.wrapping_sub(first);
                (row < history).then(|| (row, p.col + usize::from(p.pending_wrap)))
            }
            None => (c.row < used).then(|| (history + c.row, c.col + usize::from(c.pending_wrap))),
        };
        let found: Vec<Option<(usize, usize)>> = cursors.iter().map(at).collect();
        let positions: Vec<(usize, usize)> = found
            .iter()
            .copied()
            .flatten()
            .chain(top.map(|row| (row, 0)))
            .collect();
        // Les rangées passent, elles ne sont pas copiées : la grille est
        // refaite ensuite.
        let rows_in = self.grid.take_lines(used);
        let lines = old.into_lines().chain(rows_in);
        let mut moved = reflow_into(lines, &positions, cols, &mut out);
        let Sink { mut kept, count } = out;
        let top = top.and_then(|_| moved.pop().flatten());
        let mut moved = moved.into_iter();
        let moved: Vec<_> = found
            .iter()
            .map(|at| at.and_then(|_| moved.next().flatten()))
            .collect();
        // Les `rows` dernières lignes à l'écran : aucun texte n'est perdu. Si
        // un curseur était plus haut, il reste en haut de l'écran (l'application
        // qui l'y a mis redessine à la réception du nouveau format).
        let mut rest = Vec::with_capacity(rows);
        rest.extend((0..rows).map_while(|_| kept.pop_newest()));
        rest.reverse();
        let start = count - rest.len();
        self.display_offset = top.map_or(0, |(row, _)| start.saturating_sub(row));
        kept.shrink_whole(max_lines, max_bytes);
        self.scrollback = kept;
        self.grid = Grid::from_lines(cols, rows, rest);
        moved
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
        let above = self.scrollback.above();
        let evicted = self.grid.scroll_up(0, old_bottom, k, template);
        self.scrollback.extend(evicted);
        for (cursor, parked) in self.primary_cursors() {
            if parked.is_none() && cursor.row < k {
                // Parti avec sa ligne : il attend en haut qu'elle revienne.
                *parked = Some(Parked {
                    line: above.wrapping_add(cursor.row),
                    col: cursor.col,
                    pending_wrap: cursor.pending_wrap,
                });
                cursor.pending_wrap = false;
            }
            cursor.row = cursor.row.saturating_sub(k);
        }
        k
    }

    /// Les curseurs de l'écran principal, et leur ligne partie : le vivant
    /// s'il n'est pas dans l'écran alternatif, le sauvegardé.
    fn primary_cursors(&mut self) -> impl Iterator<Item = (&mut Cursor, &mut Option<Parked>)> {
        let [live, saved] = &mut self.parked;
        let live = (!self.modes.alt_screen).then_some((&mut self.cursor, live));
        live.into_iter()
            .chain([(&mut self.saved_cursor.cursor, saved)])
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
        let above = self.scrollback.above();
        for (cursor, parked) in self.primary_cursors() {
            match *parked {
                None => cursor.row += k,
                Some(p) if p.line >= above => {
                    cursor.row = p.line - above;
                    cursor.col = p.col;
                    cursor.pending_wrap = p.pending_wrap;
                    *parked = None;
                }
                Some(_) => {}
            }
        }
        k
    }
}

/// Rangées de l'écran à garder : jusqu'à la dernière écrite ou peinte, et
/// `least` au moins.
fn used_rows(screen: &[Line], least: usize) -> usize {
    screen
        .iter()
        .rposition(|l| l.used_width() > 0)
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
