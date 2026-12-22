//! Émulation de terminal pure, sans entrée ni sortie : transforme un flux
//! d'octets (ce qu'écrit un programme) en état de grille (caractères,
//! couleurs, attributs, curseur, historique), et rend les octets que le
//! terminal doit répondre au programme.
//!
//! Recopiée de la crate `rustty-vt` du terminal rustty (révision fe3fe12,
//! MIT OR Apache-2.0, avis dans `NOTICE`), puis adaptée à Jaspe :
//!
//! - `no_std` + `alloc`, sans `unsafe` ni dépendance tierce ;
//! - l'analyseur des séquences ([`parser`]) et la table des largeurs
//!   ([`width`]) remplacent les crates `vte` et `unicode-width` ;
//! - les graphismes (protocole d'images de kitty, chaînes APC) sont
//!   retirés : le terminal de Jaspe ne montre que du texte ;
//! - rien du rendu sur carte graphique, de la configuration ni du pty de
//!   rustty : le dessin est l'affaire de l'application Terminal de
//!   `jaspe-bureau`, le programme celle de sa session.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod cell;
pub mod color;

pub use cell::{Attrs, Cell, Style};
pub use color::Color;

pub mod line;
pub mod links;
pub use links::{Link, LinkId, LinkTable};

pub use line::Line;

pub mod grid;

pub use grid::Grid;

pub mod scrollback;

pub use scrollback::Scrollback;

pub mod charset;
pub mod cursor;
pub mod modes;
pub mod outbox;
pub mod region;
pub mod tabs;

pub use charset::{Charset, Charsets};
pub use cursor::{Cursor, CursorShape, SavedCursor};
pub use modes::{Modes, MouseMode};
pub use outbox::{Outbox, TermEvent};
pub use region::ScrollRegion;
pub use tabs::TabStops;

mod base64;
pub mod parser;
pub mod term;
pub mod width;

pub use term::Term;

mod params;

mod sgr;

pub mod reflow;
pub mod snapshot;

pub use snapshot::Snapshot;
