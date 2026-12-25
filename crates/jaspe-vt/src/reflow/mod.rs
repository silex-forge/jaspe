//! Reflow : redécoupe les lignes à une nouvelle largeur en respectant les
//! retours à la ligne automatiques (lignes `wrapped`), comme le fait kitty
//! quand on redimensionne un panneau. Pur : des lignes en entrée, des lignes
//! en sortie, et la position des curseurs reportée sur le même caractère.

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::cell::{Attrs, Cell};
use crate::line::{Line, MAX_MARKS_BYTES, move_to_capacity};
use crate::scrollback::Scrollback;

/// Cellules d'une ligne logique tenues à la fois : au-delà, ses rangées
/// pleines sont rendues sans attendre sa fin (ses blancs y restent alors).
const LOGICAL_CELLS: usize = 2 << 10;

/// Octets de passage du redécoupage, au plus, entre des largeurs d'au plus
/// `cols` : la ligne logique en cours, copie de lignes déjà lues.
///
/// Elle tient `n` entrées au plus : [`LOGICAL_CELLS`] ou deux rangées, et la
/// ligne qui vient de s'y ajouter. Ses deux tables doublent : `2 n` places,
/// et `n` de l'ancien tampon pendant la copie. Chaque combinant tient dans
/// un texte à sa taille. [`split_rows`] en recopie une rangée. S'y ajoute la
/// ligne en main, qui n'est plus dans ce qui se lit et pas encore dans ce
/// qui s'écrit, ou que l'historique reçoit avant de chasser la plus vieille.
pub(crate) const fn passage_bytes(cols: usize) -> usize {
    let two = cols.saturating_mul(2);
    let least = if two > LOGICAL_CELLS {
        two
    } else {
        LOGICAL_CELLS
    };
    let n = least.saturating_add(cols);
    let entry = size_of::<Cell>() + size_of::<(usize, String)>();
    n.saturating_mul(3 * entry + MAX_MARKS_BYTES)
        .saturating_add(cols.saturating_mul(entry))
        .saturating_add(Line::max_bytes(cols))
}

/// Largeur en colonnes d'une entrée (jamais une seconde moitié de large).
fn width_of(cell: &Cell) -> usize {
    if cell.is_wide() { 2 } else { 1 }
}

/// Une ligne logique : ce que l'application a écrit entre deux retours à la
/// ligne explicites, la position de chaque curseur en entrées, s'il y est, et
/// les bandes d'image de toutes ses lignes source. Les combinants sont à part,
/// indexés par entrée et croissants : presque toujours vides, ils laissent
/// les entrées à 16 octets.
struct Logical {
    entries: Vec<Cell>,
    zerowidth: Vec<(usize, String)>,
    cursors: Vec<Option<usize>>,
}

/// Copie de passage de lignes de l'historique : effacée comme elles.
impl Drop for Logical {
    fn drop(&mut self) {
        jaspe_wipe::overwrite(&mut self.entries);
        for (_, marks) in self.zerowidth.drain(..) {
            jaspe_wipe::wipe(&mut marks.into_bytes());
        }
    }
}

impl Logical {
    fn new(cursors: usize) -> Self {
        Self {
            entries: Vec::new(),
            zerowidth: Vec::new(),
            cursors: vec![None; cursors],
        }
    }

    /// Une entrée est un blanc si sa cellule l'est et qu'aucun combinant n'y tient.
    fn is_blank_at(&self, k: usize) -> bool {
        self.entries[k].is_blank() && self.zerowidth.last().is_none_or(|&(i, _)| i != k)
    }
}

/// Où vont les lignes redécoupées : une file bornée, qui perd les plus
/// anciennes, et le compte de toutes celles qui y sont passées.
pub struct Sink {
    /// Les dernières lignes.
    pub kept: Scrollback,
    /// Toutes les lignes reçues.
    pub count: usize,
}

impl Sink {
    fn push(&mut self, line: Line) {
        self.count += 1;
        self.kept.push(line);
    }
}

/// Redécoupe `lines` (de la plus ancienne à la plus récente) à `cols`
/// colonnes dans `out`, au fil de l'eau : chaque ligne lue est rendue
/// aussitôt. Seul le premier curseur retient les blancs de fin. Chaque
/// curseur est (ligne, colonne) dans `lines` ; le résultat donne, dans le
/// même ordre, sa position parmi toutes les nouvelles lignes, la colonne
/// pouvant valoir `cols` quand il suit le dernier caractère d'une ligne
/// pleine, ou `None` s'il ne désignait aucune ligne.
pub fn reflow_into(
    lines: impl Iterator<Item = Line>,
    cursors: &[(usize, usize)],
    cols: usize,
    out: &mut Sink,
) -> Vec<Option<(usize, usize)>> {
    let cols = cols.max(1);
    let mut moved = vec![None; cursors.len()];
    let mut current: Option<Logical> = None;
    for (row, mut line) in lines.enumerate() {
        let on_cursor = cursors.iter().any(|&(r, _)| r == row);
        // Chemin rapide : une ligne isolée qui tient déjà est seulement mise à
        // la largeur (le cas de presque tout l'historique). Ses bandes d'image
        // restent toutes, même au-delà de la largeur : le rendu les rogne.
        if current.is_none() && !line.wrapped && !on_cursor && line.used_width() <= cols {
            line.resize(cols, Cell::default());
            line.wrapped = false;
            out.push(line);
            continue;
        }
        let logical = current.get_or_insert_with(|| Logical::new(cursors.len()));
        append(logical, &mut line, row, cursors);
        if !line.wrapped
            && let Some(done) = current.take()
        {
            layout(trimmed(done), cols, out, &mut moved, false);
        } else if let Some(logical) = &mut current
            && logical.entries.len() >= LOGICAL_CELLS.max(2 * cols)
        {
            layout(split_rows(logical, cols), cols, out, &mut moved, true);
        }
    }
    if let Some(done) = current {
        layout(trimmed(done), cols, out, &mut moved, false);
    }
    moved
}

/// Retire de `logical`, qui continue, les entrées de toutes ses rangées sauf
/// la dernière, et les rend.
fn split_rows(logical: &mut Logical, cols: usize) -> Logical {
    let (mut cut, mut col) = (0, 0);
    for (k, cell) in logical.entries.iter().enumerate() {
        let width = width_of(cell).min(cols);
        if col + width > cols {
            (cut, col) = (k, 0);
        }
        col += width;
    }
    let mut rest = Logical::new(logical.cursors.len());
    rest.entries.extend_from_slice(&logical.entries[cut..]);
    jaspe_wipe::overwrite(&mut logical.entries[cut..]);
    logical.entries.truncate(cut);
    let at = logical.zerowidth.partition_point(|(k, _)| *k < cut);
    rest.zerowidth = logical.zerowidth.split_off(at);
    for (k, _) in &mut rest.zerowidth {
        *k -= cut;
    }
    for (head, tail) in logical.cursors.iter_mut().zip(&mut rest.cursors) {
        if head.is_some_and(|k| k >= cut) {
            *tail = head.take().map(|k| k - cut);
        }
    }
    core::mem::replace(logical, rest)
}

/// [`reflow_into`] sans borne, pour les essais.
#[cfg(test)]
fn reflow(
    lines: Vec<Line>,
    cursors: &[(usize, usize)],
    cols: usize,
) -> (Vec<Line>, Vec<Option<(usize, usize)>>) {
    let mut out = Sink {
        kept: Scrollback::new(usize::MAX),
        count: 0,
    };
    let moved = reflow_into(lines.into_iter(), cursors, cols, &mut out);
    (out.kept.into_lines().collect(), moved)
}

fn append(logical: &mut Logical, line: &mut Line, row: usize, cursors: &[(usize, usize)]) {
    let needed = logical.entries.len() + line.len();
    if needed > logical.entries.capacity() {
        let capacity = needed.max(logical.entries.capacity() * 2);
        move_to_capacity(&mut logical.entries, capacity);
    }
    let has_marks = line.has_zerowidth();
    let on_row = cursors.iter().any(|&(r, _)| r == row);
    if !on_row && !has_marks && !has_wide(line.cells()) {
        logical.entries.extend_from_slice(line.cells());
        return;
    }
    for (col, cell) in line.cells().iter().enumerate() {
        for (slot, &cursor) in logical.cursors.iter_mut().zip(cursors) {
            if cursor == (row, col) {
                // Sur une seconde moitié, le curseur désigne le caractère large.
                let back = usize::from(cell.is_wide_continuation());
                *slot = Some(logical.entries.len().saturating_sub(back));
            }
        }
        if !cell.is_wide_continuation() {
            if has_marks && let Some(marks) = line.zerowidth(col) {
                logical
                    .zerowidth
                    .push((logical.entries.len(), marks.to_owned()));
            }
            logical.entries.push(*cell);
        }
    }
    for (slot, &(r, c)) in logical.cursors.iter_mut().zip(cursors) {
        if r == row && c >= line.len() {
            *slot = Some(logical.entries.len() + (c - line.len()));
        }
    }
}

/// Une cellule large (ou sa moitié droite) dans la tranche.
fn has_wide(cells: &[Cell]) -> bool {
    let halves = Attrs::WIDE | Attrs::WIDE_CONTINUATION;
    cells.iter().any(|c| c.style.attrs.intersects(halves))
}

/// Retire les blancs de fin, sauf ceux qui précèdent le premier curseur (le
/// curseur vivant) ; les suivants, au-delà du texte, s'y posent en fin.
fn trimmed(mut logical: Logical) -> Logical {
    let keep = logical.cursors.first().copied().flatten().unwrap_or(0);
    while logical.entries.len() > keep && logical.is_blank_at(logical.entries.len() - 1) {
        logical.entries.pop();
    }
    logical
}

/// Pose `logical` en rangées ; `more` : la ligne logique continue après.
fn layout(
    logical: Logical,
    cols: usize,
    out: &mut Sink,
    moved: &mut [Option<(usize, usize)>],
    more: bool,
) {
    if logical.zerowidth.is_empty() && !has_wide(&logical.entries) {
        return layout_narrow(logical, cols, out, moved, more);
    }
    let mut line = Line::new(cols);
    // Les bandes vont à la première ligne produite, colonne inchangée.
    let mut col = 0;
    let count = logical.entries.len();
    let mut marks = logical.zerowidth.iter().peekable();
    for (k, mut cell) in logical.entries.iter().copied().enumerate() {
        // Un caractère large ne tient pas dans une colonne : il y est réduit.
        let width = width_of(&cell).min(cols);
        if col + width > cols {
            line.wrapped = true;
            out.push(core::mem::replace(&mut line, Line::new(cols)));
            col = 0;
        }
        for (target, cursor) in moved.iter_mut().zip(&logical.cursors) {
            if *cursor == Some(k) {
                *target = Some((out.count, col));
            }
        }
        if width == 1 {
            cell.style.attrs.remove(Attrs::WIDE);
        }
        line.cells_mut()[col] = cell;
        if marks.peek().is_some_and(|(i, _)| *i == k)
            && let Some((_, s)) = marks.next()
        {
            for ch in s.chars() {
                line.push_zerowidth(col, ch);
            }
        }
        if width == 2 {
            let mut half = Cell::new(' ', cell.style);
            half.style.attrs.remove(Attrs::WIDE);
            half.style.attrs.insert(Attrs::WIDE_CONTINUATION);
            line.cells_mut()[col + 1] = half;
        }
        col += width;
    }
    for (target, cursor) in moved.iter_mut().zip(&logical.cursors) {
        if cursor.is_some_and(|c| c >= count) {
            *target = Some((out.count, col));
        }
    }
    line.wrapped = more;
    out.push(line);
}

/// Même découpage que `layout` pour une ligne logique sans caractère large ni
/// combinant (presque toutes) : les cellules sont copiées par tranche de
/// `cols` et les curseurs placés par arithmétique.
fn layout_narrow(
    logical: Logical,
    cols: usize,
    out: &mut Sink,
    moved: &mut [Option<(usize, usize)>],
    more: bool,
) {
    let first = out.count;
    let count = logical.entries.len();
    let mut chunks = logical.entries.chunks(cols).peekable();
    if chunks.peek().is_none() {
        out.push(Line::new(cols));
    }
    while let Some(chunk) = chunks.next() {
        let mut cells = Vec::with_capacity(cols);
        cells.extend_from_slice(chunk);
        cells.resize(cols, Cell::default());
        let mut line = Line::from_cells(cells);
        line.wrapped = more || chunks.peek().is_some();
        out.push(line);
    }
    // Les bandes vont à la première ligne produite, colonne inchangée.
    let last = out.count - 1;
    let end_col = count - (last - first) * cols;
    for (target, cursor) in moved.iter_mut().zip(&logical.cursors) {
        if let Some(k) = *cursor {
            *target = Some(if k < count {
                (first + k / cols, k % cols)
            } else {
                (last, end_col)
            });
        }
    }
}

#[cfg(test)]
mod perf;
#[cfg(test)]
mod tests;
