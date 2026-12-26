//! Widgets de Jaspe, sur [`jaspe_ui`] : chacun tient son état, réagit aux
//! événements que l'interface lui route, et produit sa liste d'affichage
//! avec les jetons et les mesures de la charte (`design/charte.md`, 6, et
//! `design/mockups/composants.html`).
//!
//! - [`Label`] : texte de l'interface, passe à la ligne.
//! - [`Button`] : normal, principal, danger, destructif ; compact, avec
//!   icône, icône seule, large (choix d'une demande).
//! - [`CheckBox`] : case à cocher.
//! - [`Switch`] : interrupteur, en segment à deux options (charte 14).
//! - `Slider` : curseur de réglage, valeurs entières à pas fixe,
//!   signalées pendant le glissement (`engine`).
//! - `TextField` : champ de saisie d'une ligne (curseur visuel,
//!   sélection, bidirectionnel, presse-papiers abstrait) ; avec le
//!   moteur de polices seulement (fonctionnalité `engine`, par défaut).
//! - [`List`] : liste défilante virtualisée, avec sa [`ScrollBar`].
//! - [`ScrollArea`] : zone de défilement verticale, sur des enfants ou sur
//!   un contenu virtuel de hauteur 64 bits ([`VirtualContent`]).
//! - [`Toolbar`] : barre d'outils, un seul arrêt de tabulation parcouru
//!   aux flèches ; boutons d'outil, [`Separator`], place extensible ;
//!   trop étroite, ses derniers outils passent dans un menu de
//!   débordement ([`Overflow`]).
//! - [`Tabs`] : barre d'onglets, un seul arrêt de tabulation ; onglet
//!   actif, croix de fermeture, largeurs de 64 à 240 px, débordement dans
//!   un menu ([`TabOverflow`]).
//! - [`Menu`] : menu et menu contextuel, couche flottante ; éléments
//!   ([`MenuItem`]) avec icône, raccourci affiché, sous-menu, variante
//!   destructive ; [`MenuSeparator`] ; groupe clavier vertical qui boucle.
//!
//! Navigation complète au clavier : Tab et Maj+Tab (par [`jaspe_ui`]),
//! Espace et Entrée activent, flèches dans l'interrupteur. Cibles de
//! 24 px au moins (charte 4.5).
//!
//! `no_std` + `alloc`, sans `unsafe`, arithmétique vérifiée.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

extern crate alloc;

mod area;
mod button;
mod checkbox;
mod confirm;
#[cfg(feature = "engine")]
mod field;
mod label;
mod launcher;
mod list;
mod logo;
pub mod look;
mod menu;
pub mod scroll;
#[cfg(feature = "engine")]
mod secret;
#[cfg(feature = "engine")]
mod slider;
mod switch;
mod switcher;
mod tabs;
#[cfg(feature = "engine")]
mod tip;
mod toolbar;

pub use area::{STEP, ScrollArea, VirtualContent};
pub use button::{Button, ButtonKind, ButtonShape};
pub use checkbox::CheckBox;
pub use confirm::Confirm;
#[cfg(feature = "engine")]
pub use field::{MAX_FIELD_BYTES, TextField};
pub use label::Label;
pub use launcher::{
    AppList, ICON, Launcher, LauncherTexts, MAX_APPS, MAX_COLUMNS, MAX_LABEL_BYTES, MAX_NAME_BYTES,
    MAX_PAGE_ROWS, MAX_QUERY_BYTES, MAX_TILES, TILE_HEIGHT, TILE_WIDTH, WELL,
};
pub use list::{List, ListModel, MAX_POOL, MAX_ROW_BYTES, MAX_ROWS};
pub use logo::{LOGO_BUTTON, LogoButton};
pub use menu::{ItemKind, Menu, MenuItem, MenuSeparator};
pub use scroll::ScrollBar;
#[cfg(feature = "engine")]
pub use secret::{Alphabet, MAX_PHRASE, MAX_RECOVERY, MAX_SECRET, SecretField, scrub, wipe, zero};
#[cfg(feature = "engine")]
pub use slider::{SLIDER_WIDTH, Slider};
pub use switch::Switch;
pub use switcher::{
    CASE_HEIGHT, CASE_WIDTH, MAX_CASES, MAX_TITLE_BYTES, MAX_WINDOWS, PREVIEW, Switcher,
    SwitcherTexts, WindowList,
};
pub use tabs::{MAX_TABS, TabOverflow, Tabs};
#[cfg(feature = "engine")]
pub use tip::{Tip, Tips};
pub use toolbar::{Overflow, Separator, Toolbar};
