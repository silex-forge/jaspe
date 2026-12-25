//! Remise à l'état initial (RIS) : refonte de tout l'état, taille et
//! historique conservés.

use alloc::string::String;

use super::Term;
use crate::charset::Charsets;
use crate::cursor::{Cursor, CursorShape, SavedCursor};
use crate::grid::Grid;
use crate::modes::Modes;
use crate::region::ScrollRegion;
use crate::tabs::TabStops;

impl Term {
    /// RIS : état initial, taille et historique conservés.
    pub(crate) fn reset(&mut self) {
        let (cols, rows) = (self.cols(), self.rows());
        let before = self.modes;
        self.grid = Grid::new(cols, rows);
        self.alt_grid = Grid::new(cols, rows);
        self.cursor = Cursor::default();
        self.saved_cursor = SavedCursor::default();
        self.saved_cursor_alt = SavedCursor::default();
        self.modes = Modes::default();
        self.cursor_shape = CursorShape::default();
        self.region = ScrollRegion::full(rows);
        self.tabs = TabStops::new(cols);
        self.charsets = Charsets::default();
        self.display_offset = 0;
        // L'historique survit : ses liens aussi, renumérotés.
        self.current_link = None;
        self.compact_links();
        self.link_refusals = 0;
        self.set_title(String::new());
        self.notify_if_host_modes_changed(before);
    }

    /// Efface de la mémoire tout ce que le terminal a montré et lu :
    /// écrans, historique, liens, titre, analyseur, événements et réponses en
    /// attente. Il en sort comme neuf, à sa taille et avec ses bornes.
    pub fn forget(&mut self) {
        self.outbox.forget();
        // Avant `reset`, qui réduit la table des liens à ceux qui restent.
        self.scrollback.clear();
        self.parser = None;
        self.reset();
    }
}

#[cfg(test)]
mod tests {
    use crate::cursor::Cursor;
    use crate::modes::Modes;
    use crate::term::test_support::{feed, term};

    #[test]
    fn ris_resets_everything_but_keeps_size_and_history() {
        let mut t = term(5, 2);
        feed(
            &mut t,
            "a\r\nb\r\nc\x1b[?25l\x1b[31m\x1b[1;2r\x1b]0;T\x07\x1bc",
        );
        assert_eq!(t.text(), vec!["", ""]);
        assert_eq!(*t.modes(), Modes::default());
        assert_eq!(t.cursor(), Cursor::default());
        assert_eq!((t.region.top, t.region.bottom), (0, 1));
        assert_eq!(t.title(), "");
        assert_eq!((t.grid().cols(), t.grid().rows()), (5, 2));
        assert_eq!(
            t.scrollback().len(),
            1,
            "l'historique survit à RIS, CSI 3 J existe pour lui"
        );
    }

    #[test]
    fn forgetting_leaves_a_new_terminal_of_the_same_size() {
        let mut t = term(5, 2);
        feed(
            &mut t,
            "a\r\nb\r\nc\x1b]8;;https://a.example\x07x\x1b]8;;\x07\x1b]0;T\x07\x1b[c\x1b[31",
        );
        t.scroll_display(1);
        t.forget();
        assert!(t.scrollback().is_empty() && t.links().is_empty());
        assert_eq!(t.scrollback().bytes(), 0);
        assert_eq!((t.text(), t.title()), (vec!["".into(), "".into()], ""));
        assert_eq!((t.display_offset(), t.cursor()), (0, Cursor::default()));
        assert!(t.drain_responses().is_empty());
        // La séquence commencée est oubliée : « m » est une lettre.
        feed(&mut t, "m");
        assert_eq!(t.text()[0], "m");
    }

    #[test]
    fn ris_emits_an_empty_title_event() {
        let mut t = term(5, 1);
        feed(&mut t, "\x1b]0;T\x07");
        t.drain_events();
        feed(&mut t, "\x1bc");
        assert!(
            t.drain_events()
                .contains(&crate::outbox::TermEvent::Title(String::new()))
        );
    }
}
