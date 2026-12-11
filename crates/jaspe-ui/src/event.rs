//! Entrées reçues de la fenêtre, événements livrés aux widgets, réponses
//! des widgets et actions remontées à l'application.

use alloc::vec::Vec;

use jaspe_geom::Point;

use crate::WidgetId;

/// Bouton du pointeur.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    /// Bouton principal (gauche, ou droit pour un gaucher : la fenêtre
    /// l'a déjà traduit).
    Primary,
    /// Bouton secondaire (menu contextuel).
    Secondary,
    /// Bouton du milieu.
    Middle,
}

/// Modificateurs du clavier.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[allow(clippy::struct_excessive_bools)]
pub struct Mods {
    /// Majuscule.
    pub shift: bool,
    /// Contrôle (raccourcis : copier, coller, tout choisir).
    pub ctrl: bool,
    /// Alternative.
    pub alt: bool,
    /// Touche système (réservée au compositeur : jamais livrée seule).
    pub logo: bool,
}

impl Mods {
    /// Aucun modificateur.
    pub const NONE: Self = Self {
        shift: false,
        ctrl: false,
        alt: false,
        logo: false,
    };
    /// Majuscule seule.
    pub const SHIFT: Self = Self {
        shift: true,
        ..Self::NONE
    };
    /// Contrôle seul.
    pub const CTRL: Self = Self {
        ctrl: true,
        ..Self::NONE
    };
}

/// Touche, déjà traduite par la disposition du clavier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// Tabulation (Maj : sens inverse).
    Tab,
    /// Entrée.
    Enter,
    /// Espace.
    Space,
    /// Échap.
    Escape,
    /// Flèche gauche (physique : un widget la traduit en début ou fin selon
    /// le sens).
    Left,
    /// Flèche droite.
    Right,
    /// Flèche haut.
    Up,
    /// Flèche bas.
    Down,
    /// Début.
    Home,
    /// Fin.
    End,
    /// Page précédente.
    PageUp,
    /// Page suivante.
    PageDown,
    /// Retour arrière.
    Backspace,
    /// Suppression.
    Delete,
    /// Touche de caractère (raccourcis : `c` avec Contrôle). Le texte
    /// saisi arrive à part, par [`Input::Text`].
    Char(char),
}

/// Entrée brute de la fenêtre, en pixels physiques de la fenêtre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// Le pointeur bouge.
    PointerMove(Point),
    /// Un bouton est enfoncé.
    PointerDown(Point, Button),
    /// Un bouton est relâché.
    PointerUp(Point, Button),
    /// Le pointeur quitte la fenêtre.
    PointerLeave,
    /// Molette : crans signés (positif vers le bas et vers la fin
    /// physique), en pixels.
    Wheel {
        /// Position du pointeur.
        at: Point,
        /// Défilement horizontal.
        dx: i32,
        /// Défilement vertical.
        dy: i32,
    },
    /// Touche enfoncée (répétition comprise).
    KeyDown(Key, Mods),
    /// Texte saisi (un caractère, après composition).
    Text(char),
    /// La fenêtre perd le focus du compositeur : pression et capture
    /// abandonnées.
    Blur,
}

/// Événement livré à un widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Bouton enfoncé sur le widget (il reçoit ensuite la capture).
    PointerDown {
        /// Position.
        at: Point,
        /// Bouton.
        button: Button,
    },
    /// Le pointeur bouge au-dessus du widget ou pendant sa capture.
    PointerMove {
        /// Position.
        at: Point,
    },
    /// Bouton relâché pendant la capture du widget.
    PointerUp {
        /// Position.
        at: Point,
        /// Bouton.
        button: Button,
        /// Relâché au-dessus du widget (un clic) ?
        inside: bool,
    },
    /// La capture est perdue sans relâchement (fenêtre qui perd le focus,
    /// widget désactivé) : comme un relâché ailleurs, sans position. Le
    /// widget abandonne ce que la pression avait commencé (glisser,
    /// sélection, poignée saisie). Chaque pression qui donne la capture est
    /// close par exactement un `PointerUp` ou un `PointerCancel`.
    PointerCancel,
    /// Molette au-dessus du widget ou d'un descendant.
    Wheel {
        /// Défilement horizontal.
        dx: i32,
        /// Défilement vertical.
        dy: i32,
    },
    /// Touche, livrée au widget focalisé puis à ses ancêtres.
    Key(Key, Mods),
    /// Texte saisi, livré au widget focalisé.
    Text(char),
    /// Le widget reçoit le focus.
    FocusIn,
    /// Le widget perd le focus.
    FocusOut,
}

/// Réponse d'un widget à un événement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    /// Événement consommé : il ne remonte pas aux ancêtres.
    pub handled: bool,
    /// Le dessin du widget a changé (sa liste est refaite).
    pub paint: bool,
    /// Sa taille peut avoir changé (son nœud est sali).
    pub layout: bool,
}

impl Reply {
    /// Ignoré : l'événement remonte.
    pub const IGNORED: Self = Self {
        handled: false,
        paint: false,
        layout: false,
    };
    /// Consommé, rien ne change.
    pub const HANDLED: Self = Self {
        handled: true,
        paint: false,
        layout: false,
    };
    /// Consommé, à redessiner.
    pub const REPAINT: Self = Self {
        handled: true,
        paint: true,
        layout: false,
    };
    /// Consommé, à remettre en page et redessiner.
    pub const RELAYOUT: Self = Self {
        handled: true,
        paint: true,
        layout: true,
    };
}

/// Ce qu'un widget signale à l'application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKind {
    /// Bouton activé (clic, Espace, Entrée).
    Activated,
    /// Case ou interrupteur basculé (nouvel état).
    Toggled(bool),
    /// Texte modifié.
    Changed,
    /// Entrée validée (Entrée dans un champ).
    Submitted,
    /// Ligne choisie (rang).
    Selected(usize),
}

/// Action d'un widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    /// Widget qui la signale.
    pub id: WidgetId,
    /// Nature.
    pub kind: ActionKind,
}

/// Presse-papiers abstrait : la liaison au compositeur l'implémente
/// (`clipboard_set`, `clipboard_get` avec la série de l'événement), les
/// tests par une mémoire.
pub trait Clipboard {
    /// Remplace le contenu.
    fn write(&mut self, text: &[u8]);
    /// Recopie le contenu dans `out` (vidé d'abord) ; rien si refusé.
    fn read(&mut self, out: &mut Vec<u8>);
}

/// Presse-papiers en mémoire (tests, fenêtres sans compositeur).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryClipboard {
    /// Contenu.
    pub text: Vec<u8>,
}

impl Clipboard for MemoryClipboard {
    fn write(&mut self, text: &[u8]) {
        self.text.clear();
        self.text.extend_from_slice(text);
    }

    fn read(&mut self, out: &mut Vec<u8>) {
        out.clear();
        out.extend_from_slice(&self.text);
    }
}

/// Presse-papiers qui refuse tout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoClipboard;

impl Clipboard for NoClipboard {
    fn write(&mut self, _text: &[u8]) {}

    fn read(&mut self, out: &mut Vec<u8>) {
        out.clear();
    }
}
