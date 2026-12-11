//! Liste d'affichage d'un widget : la seule interface entre les widgets et
//! le rendu (architecture, 3.1). Les couleurs sont des jetons : changer de
//! schéma ne change aucune liste, seulement la palette.

use alloc::vec::Vec;

use jaspe_geom::{Fixed, Point, Rect, Size};
use jaspe_icons::{IconId, IconSize};
use jaspe_layout::Dir;
use jaspe_theme::Token;

use crate::text::TextId;

/// Éléments au plus par widget : au-delà, les suivants sont ignorés et
/// comptés ([`DisplayList::dropped`]).
pub const MAX_ITEMS: usize = 256;

/// Profondeur maximale des rognages emboîtés d'une liste.
pub const MAX_CLIP_DEPTH: usize = 8;

/// Élément d'une liste d'affichage, en pixels physiques de la fenêtre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// Aplat.
    Rect {
        /// Zone.
        rect: Rect,
        /// Couleur.
        color: Token,
    },
    /// Polygone à pans plein (charte 4.2).
    Pan {
        /// Boîte.
        rect: Rect,
        /// Pan (px).
        pan: u8,
        /// Couleur.
        color: Token,
    },
    /// Contour à pans, intérieur à la boîte.
    PanRing {
        /// Boîte.
        rect: Rect,
        /// Pan (px).
        pan: u8,
        /// Épaisseur (px).
        width: u8,
        /// Couleur.
        color: Token,
    },
    /// Strate (ombre unique, charte 4.4) sous la surface `rect`, décalée de
    /// `offset` vers le bas.
    Strate {
        /// Surface.
        rect: Rect,
        /// Pan (px).
        pan: u8,
        /// Décalage (px).
        offset: u8,
    },
    /// Paragraphe mis en forme, coin haut gauche en `origin`.
    Text {
        /// Coin haut gauche de la boîte du texte.
        origin: Point,
        /// Texte.
        text: TextId,
        /// Révision du texte au dessin (un texte modifié change la liste).
        rev: u32,
        /// Largeur offerte (retour à la ligne, élision).
        width: Option<Fixed>,
        /// Lignes au plus (0 : sans limite) ; la dernière est élidée.
        lines: u8,
        /// Sens de l'interface à la mise en forme (il change le paragraphe
        /// d'un libellé : la liste doit changer avec lui).
        dir: Dir,
        /// Couleur.
        color: Token,
    },
    /// Icône de l'atlas, coin haut gauche en `origin`.
    Icon {
        /// Coin haut gauche.
        origin: Point,
        /// Icône.
        icon: IconId,
        /// Taille.
        size: IconSize,
        /// Forme « trait » dans cette couleur ; `None` : multicolore (couleurs
        /// d'icône de la palette).
        line: Option<Token>,
    },
    /// Rognage jusqu'au [`Item::PopClip`] correspondant.
    PushClip(Rect),
    /// Effets de la surface `rect` (réservés pour une version future,
    /// `docs/design/effets.md`) : opacité, élévation, matériau d'arrière-plan
    /// **déclaré** (le flou est calculé par le compositeur seul, jamais par
    /// l'application). Posé par [`crate::Ui`] en tête de la liste d'une
    /// racine de couche dont les effets ne sont pas ceux par défaut. Le rendu
    /// actuel ne dessine rien de plus (repli opaque) : mêmes pixels.
    Effect {
        /// Surface.
        rect: Rect,
        /// Opacité de groupe (255 : opaque).
        opacity: u8,
        /// Élévation (0 : à plat ; l'ombre douce et l'écart en découlent).
        elevation: u8,
        /// Matériau d'arrière-plan déclaré.
        material: Option<Material>,
    },
    /// Fin du dernier rognage.
    PopClip,
}

/// Matériau d'arrière-plan d'une surface, jeton du système (jamais une
/// valeur libre) : le compositeur le réalise, ou le remplace par son jeton
/// opaque (« Réduire la transparence », budget dépassé, couche système).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Material {
    /// Verre givré : flou de ce qui est dessous et teinte de la surface.
    Frost,
}

/// Liste d'affichage bornée ; sa capacité est gardée d'une image à
/// l'autre (aucune allocation en régime établi).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DisplayList {
    items: Vec<Item>,
    dropped: u32,
    grew: u32,
}

impl DisplayList {
    /// Liste vide.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            items: Vec::new(),
            dropped: 0,
            grew: 0,
        }
    }

    /// Ajoute un élément (ignoré et compté au-delà de [`MAX_ITEMS`]).
    pub fn push(&mut self, item: Item) {
        if self.items.len() >= MAX_ITEMS {
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        if self.items.len() == self.items.capacity() {
            self.grew = self.grew.saturating_add(1);
        }
        self.items.push(item);
    }

    /// Éléments.
    #[must_use]
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Éléments ignorés faute de place.
    #[must_use]
    pub const fn dropped(&self) -> u32 {
        self.dropped
    }

    /// Éléments que le tampon tient sans s'agrandir.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.items.capacity()
    }

    /// Agrandissements du tampon depuis la création (compteur
    /// d'allocations).
    #[must_use]
    pub const fn grew(&self) -> u32 {
        self.grew
    }

    pub(crate) fn clear(&mut self) {
        self.items.clear();
        self.dropped = 0;
    }

    /// Recopie `other` (la capacité de chaque liste reste à elle : aucun
    /// tampon ne circule d'un widget à l'autre).
    pub(crate) fn assign(&mut self, other: &Self) {
        if self.items.capacity() < other.items.len() {
            self.grew = self.grew.saturating_add(1);
        }
        self.items.clear();
        self.items.extend_from_slice(&other.items);
        self.dropped = other.dropped;
    }

    /// Même dessin (éléments identiques, dans le même ordre) ?
    pub(crate) fn same_items(&self, other: &Self) -> bool {
        self.items == other.items
    }
}

/// Pile des rognages d'une liste, partagée par le calcul de l'emprise et
/// le rendu : au-delà de [`MAX_CLIP_DEPTH`] rognages emboîtés, rien n'est
/// dessiné jusqu'au retour à cette profondeur (chaque [`Item::PopClip`]
/// répond toujours à son [`Item::PushClip`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClipStack {
    saved: [Rect; MAX_CLIP_DEPTH],
    /// Profondeur réelle (au-delà de la pile comprise).
    depth: usize,
    current: Rect,
}

impl ClipStack {
    pub(crate) const fn new(base: Rect) -> Self {
        Self {
            saved: [Rect::EMPTY; MAX_CLIP_DEPTH],
            depth: 0,
            current: base,
        }
    }

    /// Rognage courant (vide au-delà de la profondeur maximale).
    pub(crate) const fn current(&self) -> Rect {
        if self.depth > MAX_CLIP_DEPTH {
            Rect::EMPTY
        } else {
            self.current
        }
    }

    pub(crate) fn push(&mut self, r: Rect) {
        if let Some(slot) = self.saved.get_mut(self.depth) {
            *slot = self.current;
            self.current = self.current.intersect(&r);
        }
        self.depth = self.depth.saturating_add(1);
    }

    pub(crate) fn pop(&mut self) {
        if self.depth == 0 {
            return;
        }
        self.depth = self.depth.saturating_sub(1);
        if let Some(&r) = self.saved.get(self.depth) {
            self.current = r;
        }
    }
}

/// Boîte touchée par un élément, sans rognage (le texte demande sa taille
/// à `text_size`).
pub(crate) fn item_bounds(item: &Item, text_size: &dyn Fn(TextId) -> (u32, u32)) -> Rect {
    match *item {
        Item::Rect { rect, .. } | Item::Pan { rect, .. } | Item::PanRing { rect, .. } => rect,
        Item::Strate { rect, offset, .. } => Rect::from_ltrb(
            rect.x0(),
            rect.y0(),
            rect.x1(),
            rect.y1().saturating_add(i32::from(offset)),
        ),
        Item::Text { origin, text, .. } => {
            let (w, h) = text_size(text);
            Rect::from_origin_size(origin, Size::new(w, h))
        }
        Item::Icon { origin, size, .. } => {
            Rect::from_origin_size(origin, Size::new(size.px(), size.px()))
        }
        Item::PushClip(_) | Item::PopClip | Item::Effect { .. } => Rect::EMPTY,
    }
}
