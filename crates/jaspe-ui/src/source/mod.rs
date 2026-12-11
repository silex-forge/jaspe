//! Source du texte du magasin ([`crate::TextStore`]), choisie à la
//! compilation par fonctionnalité Cargo :
//!
//! - `engine` (par défaut) : le moteur de polices de `jaspe-text` (mise en
//!   forme OpenType, bidirectionnel, rastérisation au quart de pixel,
//!   cache de glyphes) ;
//! - `atlas` : l'atlas de glyphes pré-rendus de `jaspe-atlas`, sans lecteur
//!   de polices (le profil de démarrage de Galet) : même mise en page sur
//!   son jeu de caractères, glyphes posés au pixel près.
//!
//! Les deux exposent les mêmes noms — [`Fonts`], [`Paragraph`],
//! [`GlyphCache`] — et le même cœur (`Shaper`) : le magasin, le rendu et
//! les widgets ne changent pas. Un binaire qui garde le moteur n'embarque
//! rien de l'atlas (et réciproquement) ; si les deux fonctionnalités sont
//! actives, le moteur l'emporte.

#[cfg(feature = "engine")]
mod engine;
#[cfg(feature = "engine")]
pub use engine::{Fonts, GlyphCache, Paragraph};
#[cfg(feature = "engine")]
pub(crate) use engine::{Shaper, is_rtl};

#[cfg(all(feature = "atlas", not(feature = "engine")))]
mod atlas;
#[cfg(all(feature = "atlas", not(feature = "engine")))]
pub use atlas::{Fonts, GlyphCache, Paragraph};
#[cfg(all(feature = "atlas", not(feature = "engine")))]
pub(crate) use atlas::{Shaper, is_rtl};

#[cfg(not(any(feature = "engine", feature = "atlas")))]
compile_error!("jaspe-ui : activer la fonctionnalité `engine` (moteur de polices) ou `atlas`");
