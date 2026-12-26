//! Façade du terminal : compose l'état et expose l'API publique. Toute la
//! logique d'interprétation vit dans les sous-modules par famille d'opérations ;
//! `perform.rs` ne fait que du dispatch.

mod edit;
mod mode_ops;
mod movement;
mod osc;
mod perform;
mod print;
mod reports;
mod reset;
mod resize;
#[cfg(test)]
mod resize_tests;
mod scroll;
mod view;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use crate::cell::Cell;
use crate::charset::Charsets;
use crate::cursor::{Cursor, CursorShape, SavedCursor};
use crate::grid::Grid;
use crate::links::{LinkId, LinkTable};
use crate::modes::Modes;
use crate::outbox::{Outbox, TermEvent};
use crate::parser::Parser;
use crate::region::ScrollRegion;
use crate::scrollback::Scrollback;
use crate::tabs::TabStops;

/// Un terminal : écrans, historique, curseur, modes, analyseur.
pub struct Term {
    pub(crate) grid: Grid,
    pub(crate) alt_grid: Grid,
    pub(crate) scrollback: Scrollback,
    pub(crate) cursor: Cursor,
    pub(crate) saved_cursor: SavedCursor,
    pub(crate) saved_cursor_alt: SavedCursor,
    pub(crate) modes: Modes,
    /// Forme demandée par le programme ; `None` : celle par défaut.
    pub(crate) cursor_shape: Option<CursorShape>,
    /// Forme du curseur tant que le programme n'en demande pas.
    pub(crate) default_shape: CursorShape,
    pub(crate) region: ScrollRegion,
    pub(crate) tabs: TabStops,
    pub(crate) charsets: Charsets,
    pub(crate) title: String,
    /// Décalage d'affichage dans le scrollback : 0 = écran vivant.
    pub(crate) display_offset: usize,
    pub(crate) outbox: Outbox,
    /// Hyperliens OSC 8 déclarés, partagés avec les instantanés (copie à
    /// l'écriture) ; une seule table pour les deux écrans.
    pub(crate) links: Arc<LinkTable>,
    /// Lien que portent les cellules imprimées jusqu'au prochain `OSC 8 ; ;`.
    pub(crate) current_link: Option<LinkId>,
    /// Compactages de la table des liens (tests).
    pub(crate) link_compactions: u64,
    /// Liens nouveaux depuis le dernier balayage : table pleine, un autre
    /// n'est tenté qu'après `LINK_RESCAN_EVERY` d'entre eux.
    pub(crate) links_since_scan: u32,
    /// Les curseurs de l'écran principal, le vivant puis le sauvegardé,
    /// dont la ligne est partie dans l'historique quand l'écran a rétréci.
    pub(crate) parked: [Option<Parked>; 2],
    /// L'analyseur, en boîte : ses tampons bornés (4 Kio de chaîne OSC)
    /// ne gonflent pas le terminal.
    /// Toujours là, sauf pendant [`Term::input`] qui l'emprunte.
    parser: Option<Box<Parser>>,
}

/// Un curseur dont la ligne est au-dessus de l'écran : il attend sur la
/// première rangée, et la retrouve si elle revient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Parked {
    /// Rang de sa ligne depuis le début ([`Scrollback::above`]).
    pub(crate) line: usize,
    pub(crate) col: usize,
    pub(crate) pending_wrap: bool,
}

impl Term {
    /// Terminal de `cols` × `rows` (1 au moins), `scrollback_lines` lignes d'historique au plus.
    pub fn new(cols: usize, rows: usize, scrollback_lines: usize) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        Self {
            grid: Grid::new(cols, rows),
            alt_grid: Grid::new(cols, rows),
            scrollback: Scrollback::new(scrollback_lines),
            cursor: Cursor::default(),
            saved_cursor: SavedCursor::default(),
            saved_cursor_alt: SavedCursor::default(),
            modes: Modes::default(),
            cursor_shape: None,
            default_shape: CursorShape::default(),
            region: ScrollRegion::full(rows),
            tabs: TabStops::new(cols),
            charsets: Charsets::default(),
            title: String::new(),
            display_offset: 0,
            outbox: Outbox::default(),
            links: Arc::default(),
            current_link: None,
            link_compactions: 0,
            links_since_scan: Self::LINK_RESCAN_EVERY,
            parked: [None; 2],
            parser: Some(Box::new(Parser::new())),
        }
    }

    /// Toutes les lignes gardées : historique, écran principal, écran
    /// secondaire.
    pub fn every_line(&self) -> impl Iterator<Item = &crate::Line> {
        let past = (0..self.scrollback.len()).filter_map(|i| self.scrollback.get(i));
        (past.chain(self.grid.lines())).chain(self.alt_grid.lines())
    }

    /// Borne l'historique à `max` octets, en plus de sa borne en lignes
    /// ([`Scrollback::limit_bytes`]).
    pub fn limit_scrollback_bytes(&mut self, max: usize) {
        self.scrollback.limit_bytes(max);
        self.display_offset = self.display_offset.min(self.scrollback.len());
    }

    /// Borne l'historique à `max` lignes : les plus anciennes partent tout de
    /// suite, effacées, avec le reste de leur ligne logique ; une vue plus
    /// haute redescend.
    pub fn limit_scrollback_lines(&mut self, max: usize) {
        let bytes = self.scrollback.max_bytes();
        self.scrollback.shrink_whole(max, bytes);
        self.display_offset = self.display_offset.min(self.scrollback.len());
    }

    /// Forme du curseur tant que le programme n'en demande pas (DECSCUSR 0
    /// et RIS y reviennent).
    pub fn set_default_cursor_shape(&mut self, shape: CursorShape) {
        self.default_shape = shape;
    }

    /// Interprète des octets venus du PTY.
    pub fn input(&mut self, bytes: &[u8]) {
        let mut parser = self.parser.take().unwrap_or_default();
        parser.advance(self, bytes);
        self.parser = Some(parser);
    }

    /// L'écran actif.
    pub fn grid(&self) -> &Grid {
        self.active_grid()
    }

    /// Le curseur.
    pub fn cursor(&self) -> Cursor {
        self.cursor
    }

    /// Forme du curseur.
    pub fn cursor_shape(&self) -> CursorShape {
        self.cursor_shape.unwrap_or(self.default_shape)
    }

    /// Les modes.
    pub fn modes(&self) -> &Modes {
        &self.modes
    }

    /// Titre donné par le programme.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// L'historique.
    pub fn scrollback(&self) -> &Scrollback {
        &self.scrollback
    }

    /// Rend et vide les événements pour l'hôte.
    pub fn drain_events(&mut self) -> Vec<TermEvent> {
        self.outbox.drain_events()
    }

    /// Octets à renvoyer à l'application (réponses aux requêtes).
    pub fn drain_responses(&mut self) -> Vec<u8> {
        self.outbox.drain_responses()
    }

    /// Texte de l'écran actif, pour les tests.
    pub fn text(&self) -> Vec<String> {
        self.active_grid().text()
    }

    pub(crate) fn active_grid(&self) -> &Grid {
        if self.modes.alt_screen {
            &self.alt_grid
        } else {
            &self.grid
        }
    }

    pub(crate) fn active_grid_mut(&mut self) -> &mut Grid {
        if self.modes.alt_screen {
            &mut self.alt_grid
        } else {
            &mut self.grid
        }
    }

    pub(crate) fn cols(&self) -> usize {
        self.grid.cols()
    }

    pub(crate) fn rows(&self) -> usize {
        self.grid.rows()
    }

    /// Cellule utilisée pour effacer : couleurs courantes, pas d'attribut.
    pub(crate) fn erase_template(&self) -> Cell {
        Cell::erased(self.cursor.style)
    }

    /// Table des hyperliens.
    pub fn links(&self) -> &Arc<LinkTable> {
        &self.links
    }

    /// Lien que portent les prochains caractères.
    pub fn current_link(&self) -> Option<LinkId> {
        self.current_link
    }

    /// Table pleine : un balayage pour autant de liens nouveaux au plus,
    /// qu'ils soient refusés ou que chacun prenne la place d'un lien mort.
    pub(crate) const LINK_RESCAN_EVERY: u32 = 256;

    /// Compactages de la table des liens.
    pub fn link_compactions(&self) -> u64 {
        self.link_compactions
    }

    /// Réduit la table aux liens encore portés par une cellule (écrans et
    /// historique) et renumérote ces cellules.
    pub fn compact_links(&mut self) {
        self.link_compactions += 1;
        self.links_since_scan = 0;
        let mut used = vec![false; self.links.len() + 1];
        let mark = |line: &crate::line::Line, used: &mut Vec<bool>| {
            for cell in line.cells() {
                if let Some(id) = cell.link {
                    used[usize::from(id.get())] = true;
                }
            }
        };
        // L'écran alternatif inactif est vidé à sa prochaine entrée (mode
        // 1049) : ses cellules ne retiennent aucun lien.
        let alt_live = self.modes.alt_screen;
        for line in self
            .grid
            .lines()
            .iter()
            .chain(self.alt_grid.lines().iter().filter(|_| alt_live))
        {
            mark(line, &mut used);
        }
        for line in self.scrollback.iter() {
            mark(line, &mut used);
        }
        let map = Arc::make_mut(&mut self.links).retain_remapped(|id| used[usize::from(id.get())]);
        let remap = |cell: &mut Cell| {
            if let Some(id) = cell.link {
                cell.link = map[usize::from(id.get())];
            }
        };
        for line in self
            .grid
            .lines_mut()
            .iter_mut()
            .chain(self.alt_grid.lines_mut())
            .chain(self.scrollback.iter_mut())
        {
            for cell in line.cells_mut() {
                remap(cell);
            }
        }
        self.current_link = self.current_link.and_then(|id| map[usize::from(id.get())]);
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::Term;

    pub fn term(cols: usize, rows: usize) -> Term {
        Term::new(cols, rows, 100)
    }

    pub fn feed(t: &mut Term, s: &str) {
        t.input(s.as_bytes());
    }
}
