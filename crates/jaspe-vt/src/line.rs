//! Une ligne de la grille : des cellules de largeur fixe plus une table annexe
//! pour les caractères combinants, qui n'occupent aucune cellule.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use alloc::collections::BTreeMap;
use core::ops::Range;

use crate::cell::Cell;

/// Octets de combinants gardés par cellule : au-delà, ils sont perdus (un
/// programme qui n'écrirait qu'eux ferait sinon grandir une cellule sans fin).
pub const MAX_MARKS_BYTES: usize = 16;

/// Ce qu'une cellule à combinants coûte dans la table, texte non compris, et
/// ce que la table coûte dès la première. Un `BTreeMap` range onze entrées
/// par nœud, cinq au moins hors de la racine : une feuille prend onze entrées
/// et seize octets, un nœud interne douze pointeurs de plus, et porte six
/// feuilles au moins. Au pire, cinq entrées par nœud, cela fait 77 octets par
/// entrée de 32 : trois entrées (96) les couvrent, et douze (384) ce qu'une
/// racine presque vide prend de plus. `essais/memoire-bureau` le mesure.
const MARK_BYTES: usize = 3 * size_of::<(usize, Marks)>();
const MARKS_BYTES: usize = 12 * size_of::<(usize, Marks)>();

/// Combinants d'une cellule, mis à zéro quand ils partent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Marks(String);

impl Marks {
    fn push(&mut self, ch: char) {
        let len = self.0.len() + ch.len_utf8();
        if len > MAX_MARKS_BYTES {
            return;
        }
        if len > self.0.capacity() {
            // Grandir ici : le tas garderait l'ancienne copie telle quelle.
            let mut grown = String::with_capacity(len.next_power_of_two());
            grown.push_str(&self.0);
            // L'ancien texte part avec `old`, qui l'efface.
            let old = Self(core::mem::replace(&mut self.0, grown));
            drop(old);
        }
        self.0.push(ch);
    }
}

impl Drop for Marks {
    fn drop(&mut self) {
        jaspe_wipe::wipe(&mut core::mem::take(&mut self.0).into_bytes());
    }
}

/// Porte la capacité de `cells` à `capacity` ; l'ancien tampon est effacé
/// avant d'être rendu.
pub(crate) fn move_to_capacity(cells: &mut Vec<Cell>, capacity: usize) {
    let mut moved = Vec::with_capacity(capacity.max(cells.len()));
    moved.extend_from_slice(cells);
    jaspe_wipe::overwrite(cells);
    *cells = moved;
}

/// Une ligne de la grille ou de l'historique. Ce qu'elle montrait est effacé
/// de la mémoire quand elle part, d'où qu'elle parte : historique plein ou
/// vidé, écran réinitialisé, instantané du dessin, fenêtre fermée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    cells: Vec<Cell>,
    /// Caractères à largeur nulle attachés à une colonne, dans l'ordre d'arrivée.
    zerowidth: BTreeMap<usize, Marks>,
    /// Vrai si la ligne a débordé sur la suivante (saut de ligne implicite).
    pub wrapped: bool,
}

impl Drop for Line {
    fn drop(&mut self) {
        jaspe_wipe::overwrite(&mut self.cells);
    }
}

impl Line {
    /// Ligne vide de `cols` cellules.
    pub fn new(cols: usize) -> Self {
        Self::filled(cols, Cell::default())
    }

    /// Une ligne à partir de ses cellules (la largeur est leur nombre).
    pub fn from_cells(cells: Vec<Cell>) -> Self {
        Self {
            cells,
            zerowidth: BTreeMap::new(),
            wrapped: false,
        }
    }

    /// Ligne de `cols` copies de `template`.
    pub fn filled(cols: usize, template: Cell) -> Self {
        Self {
            cells: vec![template; cols],
            zerowidth: BTreeMap::new(),
            wrapped: false,
        }
    }

    /// Nombre de cellules.
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// Octets que la ligne occupe, tampons compris (majorés pour les
    /// combinants).
    pub fn bytes(&self) -> usize {
        let marks: usize = self
            .zerowidth
            .values()
            .map(|m| m.0.capacity() + MARK_BYTES)
            .sum();
        let marks = marks + usize::from(marks > 0) * MARKS_BYTES;
        size_of::<Self>() + self.cells.capacity() * size_of::<Cell>() + marks
    }

    /// Les combinants de chaque cellule qui en porte, de gauche à droite.
    pub fn marks(&self) -> impl Iterator<Item = &str> {
        self.zerowidth.values().map(|m| m.0.as_str())
    }

    /// Octets des tampons de la ligne, à leur capacité : ses cellules, et le
    /// texte des combinants, sans la table qui les range.
    pub fn buffers(&self) -> usize {
        let marks: usize = self.zerowidth.values().map(|m| m.0.capacity()).sum();
        self.cells.capacity() * size_of::<Cell>() + marks
    }

    /// Ce que [`Line::bytes`] rend au plus pour `cols` cellules : la ligne
    /// elle-même, ses cellules (le tampon n'a jamais plus de places que la
    /// ligne de cellules : [`Line::resize`]), et sur chacune
    /// [`MAX_MARKS_BYTES`] de combinants, dans un texte dont la capacité est
    /// une puissance de deux, donc jamais plus grande.
    pub(crate) const fn max_bytes(cols: usize) -> usize {
        let cell = size_of::<Cell>() + MAX_MARKS_BYTES + MARK_BYTES;
        (size_of::<Self>() + MARKS_BYTES).saturating_add(cols.saturating_mul(cell))
    }

    /// Colonnes occupées : jusqu'à la dernière cellule qui montre quelque
    /// chose ([`Cell::is_blank`]) ou qui porte un combinant. Zéro : rien
    /// d'écrit ni de peint.
    pub(crate) fn used_width(&self) -> usize {
        let marked = self
            .zerowidth
            .last_key_value()
            .map_or(0, |(col, _)| col + 1);
        let written = self.cells.iter().rposition(|c| !c.is_blank());
        written.map_or(0, |col| col + 1).max(marked)
    }

    /// Aucune cellule ?
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Les cellules.
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// Les cellules, modifiables.
    pub fn cells_mut(&mut self) -> &mut [Cell] {
        &mut self.cells
    }

    /// Cellule de la colonne `col` (panique hors de la ligne).
    pub fn get(&self, col: usize) -> &Cell {
        &self.cells[col]
    }

    /// Cellule de la colonne `col`, modifiable (panique hors de la ligne).
    pub fn get_mut(&mut self, col: usize) -> &mut Cell {
        self.drop_zerowidth(col);
        &mut self.cells[col]
    }

    /// Remplace la cellule de la colonne `col`.
    pub fn set(&mut self, col: usize, cell: Cell) {
        self.drop_zerowidth(col);
        self.cells[col] = cell;
    }

    /// Les combinants d'une cellule réécrite partent avec elle ; la table
    /// est presque toujours vide, d'où le test avant la recherche.
    #[inline]
    fn drop_zerowidth(&mut self, col: usize) {
        if !self.zerowidth.is_empty() {
            self.zerowidth.remove(&col);
            self.give_back_marks();
        }
    }

    /// Une table vidée une entrée à la fois garde sa racine, que
    /// [`Line::bytes`] ne compte pas : elle est rendue.
    fn give_back_marks(&mut self) {
        if self.zerowidth.is_empty() {
            self.zerowidth = BTreeMap::new();
        }
    }

    /// Ajoute un caractère combinant à la cellule `col`.
    pub fn push_zerowidth(&mut self, col: usize, ch: char) {
        self.zerowidth.entry(col).or_default().push(ch);
    }

    /// La ligne porte au moins un combinant.
    pub fn has_zerowidth(&self) -> bool {
        !self.zerowidth.is_empty()
    }

    /// Caractères combinants de la cellule `col`.
    pub fn zerowidth(&self, col: usize) -> Option<&str> {
        self.zerowidth.get(&col).map(|m| m.0.as_str())
    }

    /// Remplit la ligne de `template`, sans combinants ni enroulement.
    pub fn reset(&mut self, template: Cell) {
        self.cells.fill(template);
        self.zerowidth.clear();
        self.wrapped = false;
    }

    /// Efface les colonnes de `range` avec `template`.
    pub fn erase_range(&mut self, range: Range<usize>, template: Cell) {
        let range = range.start.min(self.len())..range.end.min(self.len());
        self.zerowidth.retain(|col, _| !range.contains(col));
        self.give_back_marks();
        self.cells[range].fill(template);
    }

    /// Insère `n` cellules `template` en `col`, décale le reste à droite et
    /// tronque ce qui dépasse.
    pub fn insert_blank(&mut self, col: usize, n: usize, template: Cell) {
        let cols = self.len();
        if col >= cols {
            return;
        }
        let n = n.min(cols - col);
        self.cells[col..].rotate_right(n);
        self.cells[col..col + n].fill(template);
        let moved: Vec<(usize, Marks)> = self
            .zerowidth
            .range(col..)
            .filter(|(c, _)| **c + n < cols)
            .map(|(c, s)| (c + n, s.clone()))
            .collect();
        self.zerowidth.retain(|c, _| *c < col);
        self.zerowidth.extend(moved);
        self.give_back_marks();
    }

    /// Supprime `n` cellules en `col`, décale le reste à gauche et complète
    /// avec `template`.
    pub fn delete(&mut self, col: usize, n: usize, template: Cell) {
        let cols = self.len();
        if col >= cols {
            return;
        }
        let n = n.min(cols - col);
        self.cells[col..].rotate_left(n);
        self.cells[cols - n..].fill(template);
        let moved: Vec<(usize, Marks)> = self
            .zerowidth
            .range(col + n..)
            .map(|(c, s)| (c - n, s.clone()))
            .collect();
        self.zerowidth.retain(|c, _| *c < col);
        self.zerowidth.extend(moved);
        self.give_back_marks();
    }

    /// Porte la ligne à `cols` cellules, complétées de `template`.
    pub fn resize(&mut self, cols: usize, template: Cell) {
        if cols == self.cells.len() {
            return;
        }
        if let Some(cut) = self.cells.get_mut(cols..) {
            jaspe_wipe::overwrite(cut);
            self.cells.truncate(cols);
        }
        // Toujours un tampon à la mesure : une ligne rétrécie ne garde pas la
        // place de la grande, et `max_bytes` compte sans capacité cachée.
        move_to_capacity(&mut self.cells, cols);
        self.cells.resize(cols, template);
        self.zerowidth.retain(|c, _| *c < cols);
        self.give_back_marks();
    }

    /// Texte de la ligne, combinants inclus, continuations de caractères larges exclues.
    pub fn text(&self) -> String {
        let mut out = String::with_capacity(self.len());
        for (col, cell) in self.cells.iter().enumerate() {
            if cell.is_wide_continuation() {
                continue;
            }
            out.push(cell.c);
            if let Some(zw) = self.zerowidth.get(&col) {
                out.push_str(&zw.0);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::{Attrs, Style};

    fn styled(c: char) -> Cell {
        Cell::new(
            c,
            Style {
                attrs: Attrs::BOLD,
                ..Style::default()
            },
        )
    }

    /// Ce que [`Line::bytes`] dit ne dépasse jamais [`Line::max_bytes`],
    /// d'où que vienne la ligne : chaque cellule pleine de combinants, puis
    /// toutes les largeurs plus étroites et plus larges, copie comprise.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "deux largeurs de 80 cellules vers toutes les autres, plus de dix minutes ; sur l'hôte ; sous Miri, a_short_line_never_outweighs_its_bound"
    )]
    fn a_line_never_outweighs_its_bound() {
        weigh(&[80, 81]);
    }

    #[test]
    fn a_short_line_never_outweighs_its_bound() {
        weigh(&[1, 2, 3, 6]);
    }

    fn weigh(widths: &[usize]) {
        for &from in widths {
            for to in 1..=2 * from {
                let mut l = Line::new(from);
                for col in 0..from {
                    for _ in 0..MAX_MARKS_BYTES {
                        l.push_zerowidth(col, '\u{301}');
                    }
                }
                assert!(l.bytes() <= Line::max_bytes(from), "{from}");
                l.resize(to, Cell::default());
                assert!(l.bytes() <= Line::max_bytes(to), "{from} → {to}");
                assert!(l.clone().bytes() <= Line::max_bytes(to));
            }
        }
    }

    #[test]
    fn new_line_is_blank() {
        let l = Line::new(4);
        assert_eq!(l.len(), 4);
        assert_eq!(l.text(), "    ");
        assert!(!l.wrapped);
    }

    #[test]
    fn set_and_get_cells() {
        let mut l = Line::new(3);
        l.set(1, styled('a'));
        assert_eq!(l.get(1).c, 'a');
        assert_eq!(l.text(), " a ");
    }

    #[test]
    fn zerowidth_chars_attach_to_a_column_and_follow_text() {
        let mut l = Line::new(3);
        l.set(0, styled('e'));
        l.push_zerowidth(0, '\u{301}');
        assert_eq!(l.zerowidth(0), Some("\u{301}"));
        assert_eq!(l.text(), "e\u{301}  ");
        l.set(0, styled('x'));
        assert_eq!(
            l.zerowidth(0),
            None,
            "écraser la cellule efface ses combinants"
        );
    }

    #[test]
    fn text_skips_wide_continuations() {
        let mut l = Line::new(3);
        l.set(
            0,
            Cell::new(
                '漢',
                Style {
                    attrs: Attrs::WIDE,
                    ..Style::default()
                },
            ),
        );
        l.set(
            1,
            Cell::new(
                ' ',
                Style {
                    attrs: Attrs::WIDE_CONTINUATION,
                    ..Style::default()
                },
            ),
        );
        assert_eq!(l.text(), "漢 ");
    }

    #[test]
    fn insert_blank_shifts_right_and_truncates() {
        let mut l = Line::new(4);
        for (i, c) in "abcd".chars().enumerate() {
            l.set(i, styled(c));
        }
        l.push_zerowidth(3, '\u{301}');
        l.insert_blank(1, 2, Cell::default());
        assert_eq!(l.text(), "a  b");
        assert_eq!(
            l.zerowidth(3),
            None,
            "le d et son combinant sont sortis de la ligne"
        );
    }

    #[test]
    fn delete_shifts_left_and_pads_with_template() {
        let mut l = Line::new(4);
        for (i, c) in "abcd".chars().enumerate() {
            l.set(i, styled(c));
        }
        l.push_zerowidth(2, '\u{301}');
        l.delete(1, 2, Cell::default());
        assert_eq!(l.text(), "ad  ");
        assert_eq!(l.zerowidth(2), None);
    }

    #[test]
    fn erase_range_uses_template_and_clears_zerowidth() {
        let mut l = Line::new(4);
        l.set(2, styled('c'));
        l.push_zerowidth(2, '\u{301}');
        let tpl = Cell::erased(Style {
            bg: crate::Color::Indexed(4),
            ..Style::default()
        });
        l.erase_range(1..3, tpl);
        assert_eq!(l.get(2).style.bg, crate::Color::Indexed(4));
        assert_eq!(l.zerowidth(2), None);
        assert_eq!(l.text(), "    ");
    }

    #[test]
    fn resize_truncates_or_pads() {
        let mut l = Line::new(3);
        l.set(2, styled('c'));
        l.push_zerowidth(2, '\u{301}');
        l.resize(2, Cell::default());
        assert_eq!(l.len(), 2);
        assert_eq!(l.zerowidth(2), None);
        l.resize(5, Cell::default());
        assert_eq!(l.text(), "     ");
    }

    #[test]
    fn reset_clears_everything() {
        let mut l = Line::new(2);
        l.set(0, styled('a'));
        l.push_zerowidth(0, '\u{301}');
        l.wrapped = true;
        l.reset(Cell::default());
        assert_eq!(l, Line::new(2));
    }

    /// Un programme qui n'écrit que des combinants ne fait pas grandir une
    /// cellule sans fin.
    #[test]
    fn the_marks_of_a_cell_are_bounded() {
        let mut l = Line::new(1);
        for _ in 0..10_000 {
            l.push_zerowidth(0, '\u{301}');
        }
        let kept = l.zerowidth(0).unwrap();
        assert_eq!(kept.len(), MAX_MARKS_BYTES);
        assert!(kept.chars().all(|c| c == '\u{301}'));
    }

    /// Une ligne beaucoup plus étroite rend sa place.
    #[test]
    fn a_much_narrower_line_gives_its_room_back() {
        let mut l = Line::new(320);
        l.set(0, styled('a'));
        l.resize(80, Cell::default());
        assert!(l.bytes() < Line::new(100).bytes());
        assert_eq!(l.get(0).c, 'a');
    }
}
