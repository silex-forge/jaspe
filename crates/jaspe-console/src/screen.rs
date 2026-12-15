//! La grille, son historique et l'interprète des octets reçus.

use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// Colonnes et rangées, au plus.
pub const MAX_SIDE: u16 = 512;
/// Paramètres d'une séquence `CSI`, au plus ; les suivants sont ignorés.
const MAX_PARAMS: usize = 8;
/// Largeur d'une tabulation.
const TAB: u16 = 8;

/// Couleur d'une cellule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ink {
    /// Celle du thème : encre du texte, ou fond de la console.
    #[default]
    Default,
    /// L'une des seize couleurs ANSI (0–7 ordinaires, 8–15 vives).
    Ansi(u8),
}

/// Une cellule de la grille.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Le caractère (une espace quand la cellule est vide).
    pub ch: char,
    /// Encre.
    pub fg: Ink,
    /// Fond.
    pub bg: Ink,
    /// Gras.
    pub bold: bool,
    /// Encre et fond échangés.
    pub inverse: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            fg: Ink::Default,
            bg: Ink::Default,
            bold: false,
            inverse: false,
        }
    }
}

/// Où en est la lecture d'une séquence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Ground,
    /// Après `ESC`.
    Escape,
    /// Dans `ESC [ …`.
    Csi,
    /// Dans `ESC ] …`, jusqu'à `BEL` ou `ESC \`.
    Osc,
    /// Dans `ESC ] … ESC`, en attente de `\`.
    OscEscape,
}

/// La grille d'une console et son historique.
#[derive(Clone, Debug)]
pub struct Screen {
    cols: u16,
    rows: u16,
    /// Les rangées visibles quand rien n'est remonté, de haut en bas.
    lines: Vec<Vec<Cell>>,
    /// Les rangées sorties par le haut, la plus ancienne en tête.
    history: VecDeque<Vec<Cell>>,
    max_history: usize,
    /// Curseur : colonne (qui peut valoir `cols`, en attente de retour à
    /// la ligne) et rangée.
    col: u16,
    row: u16,
    /// Ce que porte le prochain caractère écrit.
    pen: Cell,
    state: State,
    params: [u16; MAX_PARAMS],
    count: usize,
    /// La séquence `CSI` en cours porte un préfixe privé (`?`, `>`…) ou
    /// un octet intermédiaire : elle sera ignorée.
    foreign: bool,
    /// Caractère UTF-8 en cours : octets attendus encore, valeur.
    pending: u8,
    scalar: u32,
    /// Rangées de l'historique montrées en haut de la vue.
    offset: usize,
    dirty: bool,
}

fn blank(cols: u16) -> Vec<Cell> {
    vec![Cell::default(); usize::from(cols)]
}

impl Screen {
    /// Grille vide de `cols × rows` (bornées de 1 à [`MAX_SIDE`]), qui
    /// garde `history` rangées sorties par le haut.
    #[must_use]
    pub fn new(cols: u16, rows: u16, history: usize) -> Self {
        let (cols, rows) = (cols.clamp(1, MAX_SIDE), rows.clamp(1, MAX_SIDE));
        Self {
            cols,
            rows,
            lines: (0..rows).map(|_| blank(cols)).collect(),
            history: VecDeque::new(),
            max_history: history,
            col: 0,
            row: 0,
            pen: Cell::default(),
            state: State::Ground,
            params: [0; MAX_PARAMS],
            count: 0,
            foreign: false,
            pending: 0,
            scalar: 0,
            offset: 0,
            dirty: true,
        }
    }

    /// Colonnes et rangées.
    #[must_use]
    pub const fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }

    /// Rangées gardées dans l'historique.
    #[must_use]
    pub fn history(&self) -> usize {
        self.history.len()
    }

    /// Rangées de l'historique montrées en haut de la vue (0 : la vue est
    /// en bas, sur la grille).
    #[must_use]
    pub const fn scrolled(&self) -> usize {
        self.offset
    }

    /// La grille a changé depuis le dernier appel.
    pub const fn take_dirty(&mut self) -> bool {
        core::mem::replace(&mut self.dirty, false)
    }

    /// Remonte (`lines > 0`) ou redescend la vue dans l'historique, sans
    /// en sortir.
    pub fn scroll(&mut self, lines: i32) {
        let by = usize::try_from(lines.unsigned_abs()).unwrap_or(usize::MAX);
        let to = if lines >= 0 {
            self.offset.saturating_add(by).min(self.history.len())
        } else {
            self.offset.saturating_sub(by)
        };
        if to != self.offset {
            self.offset = to;
            self.dirty = true;
        }
    }

    /// La rangée `row` de la vue.
    fn view(&self, row: u16) -> Option<&Vec<Cell>> {
        let row = usize::from(row);
        if row < self.offset {
            let first = self.history.len().checked_sub(self.offset)?;
            self.history.get(first.checked_add(row)?)
        } else {
            self.lines.get(row.checked_sub(self.offset)?)
        }
    }

    /// La cellule de la vue en (`col`, `row`).
    #[must_use]
    pub fn cell(&self, col: u16, row: u16) -> Option<Cell> {
        if row >= self.rows {
            return None;
        }
        self.view(row)
            .and_then(|line| line.get(usize::from(col)))
            .copied()
    }

    /// Le texte de la rangée `row` de la vue, sans les espaces de fin.
    #[must_use]
    pub fn text(&self, row: u16) -> String {
        let mut text: String = (0..self.cols)
            .filter_map(|col| self.cell(col, row))
            .map(|c| c.ch)
            .collect();
        text.truncate(text.trim_end_matches(' ').len());
        text
    }

    /// Où dessiner le curseur dans la vue ; `None` quand il est sorti par
    /// le bas (la vue est remontée dans l'historique).
    #[must_use]
    pub fn cursor(&self) -> Option<(u16, u16)> {
        let row = usize::from(self.row).checked_add(self.offset)?;
        let row = u16::try_from(row).ok().filter(|r| *r < self.rows)?;
        Some((self.col.min(self.cols.saturating_sub(1)), row))
    }

    /// Change la taille de la grille (bornée comme [`Screen::new`]). Les
    /// rangées sont coupées ou complétées à droite, sans repli du texte ;
    /// celles qui ne tiennent plus en haut passent dans l'historique.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let (cols, rows) = (cols.clamp(1, MAX_SIDE), rows.clamp(1, MAX_SIDE));
        if (cols, rows) == (self.cols, self.rows) {
            return;
        }
        // Moins de rangées : celles du haut sortent, tant que le curseur
        // n'est pas en haut.
        while self.lines.len() > usize::from(rows) {
            if self.row > 0 {
                let top = self.lines.remove(0);
                self.keep(top);
                self.row = self.row.saturating_sub(1);
            } else {
                self.lines.pop();
            }
        }
        while self.lines.len() < usize::from(rows) {
            self.lines.push(blank(cols));
        }
        for line in self.lines.iter_mut().chain(self.history.iter_mut()) {
            line.resize(usize::from(cols), Cell::default());
        }
        (self.cols, self.rows) = (cols, rows);
        self.row = self.row.min(rows.saturating_sub(1));
        self.col = self.col.min(cols);
        self.offset = self.offset.min(self.history.len());
        self.dirty = true;
    }

    /// Range une rangée sortie par le haut.
    fn keep(&mut self, line: Vec<Cell>) {
        if self.max_history == 0 {
            return;
        }
        if self.history.len() >= self.max_history {
            self.history.pop_front();
        } else if self.offset > 0 {
            // La vue remontée reste sur les mêmes rangées.
            self.offset = self.offset.saturating_add(1);
        }
        self.history.push_back(line);
    }

    /// Lit ce que le programme a écrit.
    pub fn feed(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.byte(byte);
        }
        self.dirty = true;
    }

    fn byte(&mut self, byte: u8) {
        match self.state {
            State::Ground => self.ground(byte),
            State::Escape => {
                self.state = match byte {
                    b'[' => {
                        self.params = [0; MAX_PARAMS];
                        self.count = 0;
                        self.foreign = false;
                        State::Csi
                    }
                    b']' => State::Osc,
                    // Tout autre `ESC x` est avalé.
                    _ => State::Ground,
                };
            }
            State::Csi => self.csi(byte),
            State::Osc => {
                self.state = match byte {
                    0x07 => State::Ground,
                    0x1B => State::OscEscape,
                    _ => State::Osc,
                };
            }
            State::OscEscape => {
                self.state = if byte == 0x1B {
                    State::OscEscape
                } else if byte == b'\\' {
                    State::Ground
                } else {
                    State::Osc
                };
            }
        }
    }

    fn ground(&mut self, byte: u8) {
        if self.pending > 0 {
            if byte & 0xC0 == 0x80 {
                self.scalar = (self.scalar << 6) | u32::from(byte & 0x3F);
                self.pending = self.pending.saturating_sub(1);
                if self.pending == 0 {
                    self.print(char::from_u32(self.scalar).unwrap_or(char::REPLACEMENT_CHARACTER));
                }
                return;
            }
            // Suite interrompue : le caractère est perdu, l'octet est relu.
            self.pending = 0;
            self.print(char::REPLACEMENT_CHARACTER);
        }
        match byte {
            0x1B => self.state = State::Escape,
            b'\r' => self.col = 0,
            b'\n' => self.line_feed(),
            0x08 => self.col = self.col.min(self.cols).saturating_sub(1),
            b'\t' => {
                let next = (self.col / TAB).saturating_add(1).saturating_mul(TAB);
                self.col = next.min(self.cols.saturating_sub(1));
            }
            0x20..=0x7E => self.print(char::from(byte)),
            0xC2..=0xDF => (self.pending, self.scalar) = (1, u32::from(byte & 0x1F)),
            0xE0..=0xEF => (self.pending, self.scalar) = (2, u32::from(byte & 0x0F)),
            0xF0..=0xF4 => (self.pending, self.scalar) = (3, u32::from(byte & 0x07)),
            0x80..=0xFF => self.print(char::REPLACEMENT_CHARACTER),
            // Les autres caractères de commande ne font rien.
            _ => {}
        }
    }

    /// Descend d'une rangée ; en bas, la grille monte d'une rangée.
    fn line_feed(&mut self) {
        if self.row.saturating_add(1) < self.rows {
            self.row = self.row.saturating_add(1);
            return;
        }
        if !self.lines.is_empty() {
            let top = self.lines.remove(0);
            self.keep(top);
        }
        self.lines.push(blank(self.cols));
    }

    fn print(&mut self, ch: char) {
        if self.col >= self.cols {
            self.col = 0;
            self.line_feed();
        }
        let cell = Cell { ch, ..self.pen };
        if let Some(slot) = self
            .lines
            .get_mut(usize::from(self.row))
            .and_then(|line| line.get_mut(usize::from(self.col)))
        {
            *slot = cell;
        }
        self.col = self.col.saturating_add(1);
    }

    fn csi(&mut self, byte: u8) {
        match byte {
            b'0'..=b'9' => {
                if self.count == 0 {
                    self.count = 1;
                }
                if let Some(p) = self.count.checked_sub(1).and_then(|i| self.params.get_mut(i)) {
                    *p = p
                        .saturating_mul(10)
                        .saturating_add(u16::from(byte.saturating_sub(b'0')));
                }
            }
            b';' => {
                if self.count == 0 {
                    self.count = 1;
                }
                // Au-delà de la borne, les paramètres s'écrasent dans le
                // vide : `get_mut` rend `None`.
                self.count = self.count.saturating_add(1);
            }
            // Préfixes privés et octets intermédiaires : séquence d'un
            // autre monde, à ignorer en entier.
            0x20..=0x2F | 0x3C..=0x3F | b':' => self.foreign = true,
            0x40..=0x7E => {
                self.state = State::Ground;
                if !self.foreign {
                    self.dispatch(byte);
                }
            }
            // Octet de commande au milieu d'une séquence : elle est
            // abandonnée.
            _ => self.state = State::Ground,
        }
    }

    /// Paramètre de rang `index`, ou `default` s'il manque ou vaut zéro.
    fn param(&self, index: usize, default: u16) -> u16 {
        self.params
            .get(index)
            .copied()
            .filter(|p| index < self.count && *p != 0)
            .unwrap_or(default)
    }

    fn dispatch(&mut self, last: u8) {
        let n = self.param(0, 1);
        let bottom = self.rows.saturating_sub(1);
        let right = self.cols.saturating_sub(1);
        match last {
            b'A' => self.row = self.row.saturating_sub(n),
            b'B' => self.row = self.row.saturating_add(n).min(bottom),
            b'C' => self.col = self.col.saturating_add(n).min(right),
            b'D' => self.col = self.col.min(self.cols).saturating_sub(n),
            b'H' | b'f' => {
                self.row = n.saturating_sub(1).min(bottom);
                self.col = self.param(1, 1).saturating_sub(1).min(right);
            }
            b'J' => self.erase_display(),
            b'K' => {
                let (row, col) = (self.row, self.col.min(right));
                match self.param(0, 0) {
                    0 => self.erase(row, col, self.cols),
                    1 => self.erase(row, 0, col.saturating_add(1)),
                    2 => self.erase(row, 0, self.cols),
                    _ => {}
                }
            }
            b'm' => self.colours(),
            _ => {}
        }
    }

    fn erase_display(&mut self) {
        let (row, col) = (self.row, self.col.min(self.cols.saturating_sub(1)));
        match self.param(0, 0) {
            0 => {
                self.erase(row, col, self.cols);
                for r in row.saturating_add(1)..self.rows {
                    self.erase(r, 0, self.cols);
                }
            }
            1 => {
                for r in 0..row {
                    self.erase(r, 0, self.cols);
                }
                self.erase(row, 0, col.saturating_add(1));
            }
            2 => {
                for r in 0..self.rows {
                    self.erase(r, 0, self.cols);
                }
            }
            _ => {}
        }
    }

    /// Vide les colonnes `from..to` de la rangée `row`, au fond du crayon.
    fn erase(&mut self, row: u16, from: u16, to: u16) {
        let empty = Cell {
            bg: self.pen.bg,
            ..Cell::default()
        };
        if let Some(line) = self.lines.get_mut(usize::from(row)) {
            for slot in line
                .iter_mut()
                .take(usize::from(to))
                .skip(usize::from(from))
            {
                *slot = empty;
            }
        }
    }

    fn colours(&mut self) {
        // `CSI m` sans paramètre vaut `CSI 0 m`.
        let count = self.count.clamp(1, MAX_PARAMS);
        for index in 0..count {
            let code = self.params.get(index).copied().unwrap_or(0);
            let low = u8::try_from(code % 10).unwrap_or(0);
            match code {
                0 => self.pen = Cell::default(),
                1 => self.pen.bold = true,
                7 => self.pen.inverse = true,
                22 => self.pen.bold = false,
                27 => self.pen.inverse = false,
                30..=37 => self.pen.fg = Ink::Ansi(low),
                39 => self.pen.fg = Ink::Default,
                40..=47 => self.pen.bg = Ink::Ansi(low),
                49 => self.pen.bg = Ink::Default,
                90..=97 => self.pen.fg = Ink::Ansi(low.saturating_add(8)),
                100..=107 => self.pen.bg = Ink::Ansi(low.saturating_add(8)),
                // 38 et 48 (couleurs étendues) : leurs paramètres ne
                // doivent pas être lus comme d'autres codes.
                38 | 48 => return,
                _ => {}
            }
        }
    }
}
