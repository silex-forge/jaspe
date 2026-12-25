//! Cellule de la grille : un caractère de base et son style. Les caractères
//! combinants sont stockés à part, dans la ligne (voir `line.rs`).

use crate::color::Color;
use crate::links::LinkId;

/// Attributs de rendu et drapeaux de largeur d'une cellule (un bit
/// chacun ; écrits à la main à la place de la crate `bitflags`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Attrs(u16);

impl Attrs {
    /// Gras.
    pub const BOLD: Self = Self(1 << 0);
    /// Atténué.
    pub const DIM: Self = Self(1 << 1);
    /// Italique.
    pub const ITALIC: Self = Self(1 << 2);
    /// Souligné.
    pub const UNDERLINE: Self = Self(1 << 3);
    /// Clignotant.
    pub const BLINK: Self = Self(1 << 4);
    /// Vidéo inverse.
    pub const INVERSE: Self = Self(1 << 5);
    /// Caché.
    pub const HIDDEN: Self = Self(1 << 6);
    /// Barré.
    pub const STRIKETHROUGH: Self = Self(1 << 7);
    /// Première moitié d'un caractère large.
    pub const WIDE: Self = Self(1 << 8);
    /// Seconde moitié d'un caractère large : ne se dessine pas.
    pub const WIDE_CONTINUATION: Self = Self(1 << 9);

    /// Aucun attribut.
    pub const fn empty() -> Self {
        Self(0)
    }

    /// Aucun attribut ?
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Tous les bits de `other` sont-ils là ?
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Un des bits de `other` est-il là ?
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Ajoute les bits de `other`.
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// Retire les bits de `other`.
    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    /// Les bits, tels quels.
    pub const fn bits(self) -> u16 {
        self.0
    }
}

impl core::ops::BitOr for Attrs {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Style courant (état SGR) ou style d'une cellule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    /// Couleur du texte.
    pub fg: Color,
    /// Couleur du fond.
    pub bg: Color,
    /// Attributs (gras, souligné…) et moitiés de caractère large.
    pub attrs: Attrs,
}

/// Une cellule de la grille.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    /// Caractère de base.
    pub c: char,
    /// Style de la cellule.
    pub style: Style,
    /// Hyperlien OSC 8 porté par la cellule, indépendant du style.
    pub link: Option<LinkId>,
}

impl Default for Cell {
    fn default() -> Self {
        Self::new(' ', Style::default())
    }
}

impl Cell {
    /// Cellule sans lien.
    pub const fn new(c: char, style: Style) -> Self {
        Self {
            c,
            style,
            link: None,
        }
    }

    /// Cellule qui porte peut-être un hyperlien.
    pub const fn with_link(c: char, style: Style, link: Option<LinkId>) -> Self {
        Self { c, style, link }
    }

    /// Cellule effacée : conserve les couleurs courantes (comportement « bce »
    /// de xterm) mais aucun attribut.
    pub const fn erased(style: Style) -> Self {
        Self::new(
            ' ',
            Style {
                fg: style.fg,
                bg: style.bg,
                attrs: Attrs::empty(),
            },
        )
    }

    /// Une espace qui ne montre rien : ni attribut, ni fond, ni lien. (Une
    /// couleur de texte seule ne se voit pas ; une seconde moitié de
    /// caractère large a un attribut.) Le seul juge de ce qu'un
    /// redimensionnement peut laisser tomber.
    pub(crate) fn is_blank(&self) -> bool {
        self.c == ' '
            && self.style.attrs.is_empty()
            && self.style.bg == Color::Default
            && self.link.is_none()
    }

    /// Première moitié d'un caractère large ?
    pub const fn is_wide(&self) -> bool {
        self.style.attrs.contains(Attrs::WIDE)
    }

    /// Seconde moitié d'un caractère large ?
    pub const fn is_wide_continuation(&self) -> bool {
        self.style.attrs.contains(Attrs::WIDE_CONTINUATION)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;

    #[test]
    fn cell_stays_compact_with_its_link() {
        assert_eq!(std::mem::size_of::<Cell>(), 16);
        let c = Cell::with_link('a', Style::default(), LinkId::new(7));
        assert_eq!(c.link, LinkId::new(7));
        assert_eq!(Cell::new('a', Style::default()).link, None);
        assert_eq!(Cell::erased(Style::default()).link, None);
    }

    #[test]
    fn default_cell_is_a_blank_space_with_default_style() {
        let c = Cell::default();
        assert_eq!(c.c, ' ');
        assert_eq!(c.style, Style::default());
        assert_eq!(c.style.fg, Color::Default);
        assert_eq!(c.style.bg, Color::Default);
        assert!(c.style.attrs.is_empty());
    }

    #[test]
    fn erased_cell_keeps_colors_but_drops_attributes() {
        let style = Style {
            fg: Color::Indexed(1),
            bg: Color::Rgb(1, 2, 3),
            attrs: Attrs::BOLD | Attrs::WIDE,
        };
        let c = Cell::erased(style);
        assert_eq!(c.c, ' ');
        assert_eq!(c.style.fg, Color::Indexed(1));
        assert_eq!(c.style.bg, Color::Rgb(1, 2, 3));
        assert!(c.style.attrs.is_empty());
    }

    #[test]
    fn wide_flags_are_reported() {
        let wide = Cell::new(
            '漢',
            Style {
                attrs: Attrs::WIDE,
                ..Style::default()
            },
        );
        let cont = Cell::new(
            ' ',
            Style {
                attrs: Attrs::WIDE_CONTINUATION,
                ..Style::default()
            },
        );
        assert!(wide.is_wide() && !wide.is_wide_continuation());
        assert!(cont.is_wide_continuation() && !cont.is_wide());
        assert!(!Cell::default().is_wide());
    }

    #[test]
    fn cell_stays_compact() {
        // Garde-fou : la grille peut contenir des millions de cellules.
        assert!(
            std::mem::size_of::<Cell>() <= 16,
            "Cell = {} octets",
            std::mem::size_of::<Cell>()
        );
    }
}
