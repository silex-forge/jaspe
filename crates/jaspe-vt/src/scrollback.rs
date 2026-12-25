//! Historique des lignes sorties par le haut de l'écran principal. Anneau
//! borné, en lignes et en octets ; l'écran alternatif n'en a pas.

use alloc::vec::Vec;

use alloc::collections::VecDeque;

use crate::cell::Cell;
use crate::line::Line;

/// Historique : les lignes sorties par le haut de l'écran, bornées.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scrollback {
    lines: VecDeque<Line>,
    max_lines: usize,
    /// Somme des [`Line::bytes`] gardés.
    bytes: usize,
    max_bytes: usize,
    /// Lignes passées au-dessus de l'écran, moins celles qui en sont
    /// revenues : le rang de la première rangée de l'écran depuis le début,
    /// que les lignes d'avant soient encore gardées ou non.
    above: usize,
}

impl Scrollback {
    /// Historique vide, `max_lines` lignes au plus.
    pub fn new(max_lines: usize) -> Self {
        Self {
            lines: VecDeque::new(),
            max_lines,
            bytes: 0,
            max_bytes: usize::MAX,
            above: 0,
        }
    }

    /// Octets que les lignes gardées occupent.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Borne aussi l'historique à `max` octets (sans borne au départ) : une
    /// ligne pèse sa largeur, deux mille lignes d'une fenêtre très large bien
    /// plus que celles d'une petite.
    pub fn limit_bytes(&mut self, max: usize) {
        self.max_bytes = max;
        self.trim();
    }

    /// Chasse les plus anciennes lignes tant qu'une borne est dépassée.
    fn trim(&mut self) {
        while self.lines.len() > self.max_lines || self.bytes > self.max_bytes {
            let Some(old) = self.lines.pop_front() else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(old.bytes());
        }
    }

    /// Octets des places d'un anneau de `max_lines` lignes, au plus ; le
    /// double pendant qu'il grandit (l'ancien tampon et le nouveau).
    pub(crate) const fn ring_bytes(max_lines: usize) -> usize {
        max_lines
            .saturating_add(1)
            .saturating_mul(size_of::<Line>())
    }

    /// Rang, depuis le début, de la première rangée de l'écran.
    pub(crate) fn above(&self) -> usize {
        self.above
    }

    /// Lignes gardées au plus.
    pub fn max_lines(&self) -> usize {
        self.max_lines
    }

    /// Lignes gardées.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Aucune ligne ?
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Ajoute une ligne ; les plus anciennes partent si l'historique est plein.
    pub fn push(&mut self, line: Line) {
        self.above = self.above.wrapping_add(1);
        if self.max_lines == 0 {
            return;
        }
        self.bytes = self.bytes.saturating_add(line.bytes());
        if self.lines.len() == self.lines.capacity() {
            // L'anneau double, sans jamais plus de places que de lignes
            // permises, et celle qui entre avant que la plus vieille parte.
            let most = self.max_lines.saturating_add(1);
            let room = most.saturating_sub(self.lines.len());
            self.lines
                .reserve_exact(self.lines.len().max(16).min(room.max(1)));
        }
        self.lines.push_back(line);
        self.trim();
    }

    /// Ajoute des lignes, de la plus ancienne à la plus récente.
    pub fn extend(&mut self, lines: Vec<Line>) {
        for line in lines {
            self.push(line);
        }
    }

    /// `0` est la ligne la plus récente, c'est-à-dire celle juste au-dessus de l'écran.
    pub fn get(&self, idx_from_newest: usize) -> Option<&Line> {
        let len = self.lines.len();
        if idx_from_newest >= len {
            return None;
        }
        self.lines.get(len - 1 - idx_from_newest)
    }

    /// Lignes de la plus ancienne à la plus récente.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Line> {
        self.lines.iter()
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Line> {
        self.lines.iter_mut()
    }

    /// Efface tout, de la mémoire aussi (chaque [`Line`] s'efface en partant).
    pub fn clear(&mut self) {
        self.bytes = 0;
        self.lines.clear();
    }

    /// Les lignes, de la plus ancienne à la plus récente ; chacune part dès
    /// qu'elle est lue.
    pub(crate) fn into_lines(self) -> impl Iterator<Item = Line> {
        self.lines.into_iter()
    }

    /// Octets gardés au plus.
    pub(crate) fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// Prend de nouvelles bornes en retirant les plus anciennes lignes
    /// jusqu'au début d'une ligne logique, pour qu'aucune ligne gardée ne
    /// soit la suite d'une ligne enroulée perdue.
    pub(crate) fn shrink_whole(&mut self, max_lines: usize, max_bytes: usize) {
        let mut cut = false;
        while cut || self.lines.len() > max_lines {
            let Some(old) = self.lines.pop_front() else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(old.bytes());
            cut = old.wrapped;
        }
        self.max_lines = max_lines;
        self.limit_bytes(max_bytes);
    }

    /// Retire et rend la ligne la plus récente (celle juste au-dessus de l'écran).
    pub fn pop_newest(&mut self) -> Option<Line> {
        let line = self.lines.pop_back()?;
        self.above = self.above.wrapping_sub(1);
        self.bytes = self.bytes.saturating_sub(line.bytes());
        Some(line)
    }

    /// Porte chaque ligne à `cols` cellules, sans reflow.
    pub fn resize_lines(&mut self, cols: usize, template: Cell) {
        for line in &mut self.lines {
            line.resize(cols, template);
        }
        self.bytes = self.lines.iter().map(Line::bytes).sum();
        self.trim();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::Cell;

    fn line(c: char) -> Line {
        let mut l = Line::new(2);
        l.set(0, Cell::new(c, Default::default()));
        l
    }

    #[test]
    fn newest_line_is_index_zero() {
        let mut sb = Scrollback::new(10);
        sb.push(line('a'));
        sb.push(line('b'));
        assert_eq!(sb.len(), 2);
        assert_eq!(sb.get(0).unwrap().text(), "b ");
        assert_eq!(sb.get(1).unwrap().text(), "a ");
        assert!(sb.get(2).is_none());
    }

    #[test]
    fn oldest_lines_are_evicted_beyond_capacity() {
        let mut sb = Scrollback::new(2);
        sb.extend(vec![line('a'), line('b'), line('c')]);
        assert_eq!(sb.len(), 2);
        assert_eq!(sb.get(1).unwrap().text(), "b ");
    }

    #[test]
    fn zero_capacity_keeps_nothing() {
        let mut sb = Scrollback::new(0);
        sb.push(line('a'));
        assert!(sb.is_empty());
    }

    #[test]
    fn resize_lines_applies_to_history() {
        let mut sb = Scrollback::new(5);
        sb.push(line('a'));
        sb.resize_lines(4, Cell::default());
        assert_eq!(sb.get(0).unwrap().len(), 4);
    }

    #[test]
    fn clear_empties_history() {
        let mut sb = Scrollback::new(5);
        sb.push(line('a'));
        sb.clear();
        assert!(sb.is_empty());
    }

    #[test]
    fn pop_newest_returns_lines_from_the_bottom_of_history() {
        let mut sb = Scrollback::new(5);
        sb.extend(vec![line('a'), line('b')]);
        assert_eq!(sb.pop_newest().unwrap().text(), "b ");
        assert_eq!(sb.pop_newest().unwrap().text(), "a ");
        assert!(sb.pop_newest().is_none());
    }

    #[test]
    fn the_history_is_bounded_in_bytes_too() {
        let mut sb = Scrollback::new(100);
        sb.push(line('a'));
        let one = sb.bytes();
        assert!(one >= 2 * size_of::<Cell>());
        sb.limit_bytes(3 * one);
        for c in ['b', 'c', 'd', 'e'] {
            sb.push(line(c));
        }
        assert_eq!((sb.len(), sb.bytes()), (3, 3 * one));
        assert_eq!(sb.get(2).unwrap().text(), "c ");
        // Des lignes plus larges : les plus anciennes partent.
        sb.resize_lines(20, Cell::default());
        assert!(sb.bytes() <= 3 * one && sb.len() < 3);
        sb.clear();
        assert_eq!(sb.bytes(), 0);
        sb.push(line('f'));
        sb.pop_newest();
        assert_eq!(sb.bytes(), 0);
        // Une borne plus basse que ce qui est gardé s'applique aussitôt.
        sb.extend(vec![line('g'), line('h')]);
        sb.limit_bytes(one);
        assert_eq!((sb.len(), sb.get(0).unwrap().text().as_str()), (1, "h "));
        // De nouvelles bornes : la suite d'une ligne enroulée part avec elle.
        let mut sb = Scrollback::new(100);
        let mut start = line('i');
        start.wrapped = true;
        sb.extend(vec![start, line('j'), line('k')]);
        sb.shrink_whole(2, usize::MAX);
        assert_eq!((sb.len(), sb.bytes()), (1, one));
        assert_eq!(sb.into_lines().next().unwrap().text(), "k ");
    }
}
