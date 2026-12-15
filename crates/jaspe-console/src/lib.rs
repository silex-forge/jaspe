//! Console texte minimale : une grille de caractères, son historique, et
//! ce qu'il faut d'ANSI pour lire la sortie d'un programme en ligne.
//!
//! Ce n'est pas un émulateur de terminal (`docs/design/terminal.md`) :
//! rustty le remplacera. La grille comprend le retour chariot, le saut de
//! ligne, le retour arrière, la tabulation, et de `CSI` : les
//! déplacements du curseur (`A`, `B`, `C`, `D`, `H`, `f`), l'effacement
//! (`J`, `K`) et les couleurs (`m` : 0, 1, 7, 22, 27, 30–37, 39, 40–47,
//! 49, 90–97, 100–107). Tout le reste — autres séquences `CSI`, `OSC`,
//! `ESC` suivi d'un octet — est avalé sans rien changer. Un caractère
//! occupe une cellule : les caractères larges et les combinants ne sont
//! pas traités.
//!
//! [`Pty`] est le lien avec le programme ; [`MemoryPty`] en est un faux
//! pour l'hôte.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects, clippy::indexing_slicing)]

extern crate alloc;

mod pty;
mod screen;

pub use pty::{MemoryPty, Pty};
pub use screen::{Cell, Ink, MAX_SIDE, Screen};
