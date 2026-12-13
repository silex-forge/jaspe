//! Cœur des widgets de Jaspe : l'arbre **retenu** des widgets d'une
//! fenêtre, posé sur l'arbre de [`jaspe_layout`].
//!
//! - **Identités stables** : [`WidgetId`] générationnel ; une case
//!   réutilisée ne ressuscite pas un ancien identifiant.
//! - **Événements** ([`Input`] → [`Event`]) : pointeur routé au widget
//!   interactif le plus haut sous lui, capturé de la pression au
//!   relâchement ; molette du plus profond vers ses ancêtres, puis zone
//!   défilante ; clavier au widget focalisé puis à ses ancêtres ;
//!   Tab/Maj+Tab dans l'ordre de l'arbre (le même en droite-à-gauche).
//! - **États** ([`State`]) : survol, pression, focus (anneau seulement
//!   au clavier), inactif (hérité par le sous-arbre) ; caché
//!   ([`Ui::set_hidden`] ou délesté par la mise en page) : ni place, ni
//!   dessin, ni pointeur, ni focus.
//! - **Couches flottantes** ([`Ui::open_layer`]) : menus et sous-menus
//!   posés contre une ancre ([`Placement`]), gardés dans la fenêtre,
//!   dessinés au-dessus de l'arbre ; tant qu'une couche est ouverte, le
//!   pointeur, la molette et Tab restent dans les couches ; Échap ferme
//!   celle du focus, un clic dehors les ferme toutes (et n'atteint rien),
//!   le focus revient à l'ouvreur ; au plus [`MAX_LAYERS`].
//! - **Invalidation fine** : une réponse ([`Reply`]) salit le dessin ou
//!   la mise en page du seul widget ; chaque widget garde sa liste
//!   d'affichage ([`DisplayList`]) ; une liste identique n'abîme rien, une
//!   liste changée abîme son ancienne et sa nouvelle emprise : les dégâts
//!   sont minimaux à l'élément près. L'emprise d'un texte est son encre
//!   (englobants réels de ses glyphes) et le rendu l'y rogne : tout pixel
//!   peint est couvert par les dégâts. La mise en forme dessinée d'un
//!   texte est gardée à part de celle que mesure la mise en page.
//! - **Rendu** ([`Ui::render`]) : par [`jaspe_raster`], couleurs tirées
//!   des jetons de [`jaspe_theme`] au dessin ; `&self`, si bien que des
//!   bandes disjointes se dessinent sur plusieurs fils.
//! - **Bornes** : travail compté dans un [`jaspe_geom::Work`] (mise en
//!   page, un pas par widget visité et par élément dessiné, mises en
//!   forme) ; au plus [`MAX_WIDGETS`] widgets, [`display::MAX_ITEMS`]
//!   éléments par widget, [`text::MAX_TEXT_BYTES`] octets par texte,
//!   [`widget::MAX_ACTIONS`] actions en attente. Aucune allocation en
//!   régime établi : [`Ui::allocations`] le compte.
//!
//! `no_std` + `alloc`, sans `unsafe`, arithmétique vérifiée
//! (`clippy::arithmetic_side_effects` refusé).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

extern crate alloc;

/// Liste d'affichage (crate `jaspe-display`).
pub use jaspe_display as display;
pub mod event;
mod global;
pub mod source;
pub mod text;
mod ui;
pub mod widget;

pub use display::{DisplayList, Item, Material};
pub use event::{
    Action, ActionKind, Button, Clipboard, ClipboardError, Event, Input, Key, MemoryClipboard,
    Mods, NoClipboard, Reply,
};
pub use global::{GlobalAction, GlobalKeys, RawKey, Verdict};
pub use jaspe_layout::{Align, Axis, Content, Dim, Dir, Edges, Justify, Kind, Shed, Space, Style};
pub use source::{GlyphCache, Paragraph};
pub use text::{Fonts, MAX_INK_GLYPHS, MAX_TEXT_BYTES, TextId, TextStore, TextStyle};
pub use ui::{
    Anchor, FrameStats, Group, IconDraw, ImageDraw, Images, LayerEffects, MAX_FOCUS_ROUNDS,
    MAX_LAYERS, MAX_WIDGETS, Placement, Resources, Ui, UiError, WORK_PER_WIDGET, WidgetId, click,
    press,
};
pub use widget::{EventCx, PaintCx, Role, Roving, Scroll, State, Widget};
