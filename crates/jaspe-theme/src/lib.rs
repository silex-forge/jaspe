//! Jetons de thème de Jaspe, lus de `design/tokens.toml` à la
//! compilation (`build.rs`) et exposés en constantes typées : schémas et
//! thèmes ([`Scheme`], [`Theme`]), palette d'application ([`AppPalette`],
//! [`app_palette`]) et mesures entières en px à 1× ([`space`], [`stroke`],
//! [`pan`], [`strate`], [`height`], [`text`]) ; jetons de couleur nommés
//! ([`Token`], lus dans une palette par [`AppPalette::get`]) et échelle
//! typographique ([`font`]).
//!
//! **Séparation vérifiée par le compilateur** (charte, principe 3) :
//! `AppPalette` n'a pas de champ `cadre_systeme`. Le cadre des surfaces
//! système n'existe que dans [`SystemPalette`], derrière la fonctionnalité
//! `system`, que seuls le compositeur et le sélecteur de fichiers activent.
//!
//! ```compile_fail
//! // Une application ne peut pas lire le cadre système.
//! let p = jaspe_theme::app_palette(jaspe_theme::Scheme::DEFAULT, jaspe_theme::Theme::DEFAULT);
//! let _ = p.cadre_systeme;
//! ```
#![no_std]
#![forbid(unsafe_code)]

/// Couleur opaque sRGB `0xRRGGBB` (les jetons sont toujours opaques).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb(u32);

impl Rgb {
    /// Couleur `0xRRGGBB` (les bits au-delà sont ignorés).
    #[must_use]
    pub const fn from_hex(rgb: u32) -> Self {
        Self(rgb & 0x00ff_ffff)
    }

    /// Rouge.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub const fn r(self) -> u8 {
        (self.0 >> 16) as u8
    }

    /// Vert.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub const fn g(self) -> u8 {
        (self.0 >> 8) as u8
    }

    /// Bleu.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub const fn b(self) -> u8 {
        self.0 as u8
    }

    /// Mot `0xFFRRGGBB` du rastériseur (`jaspe_raster::Color::from_argb`).
    #[must_use]
    pub const fn argb(self) -> u32 {
        self.0 | 0xff00_0000
    }
}

include!(concat!(env!("OUT_DIR"), "/tokens.rs"));

/// Palette du système : celle d'une application plus le cadre des
/// surfaces système.
#[cfg(feature = "system")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SystemPalette {
    /// Palette commune.
    pub app: AppPalette,
    /// Jeton `cadre_systeme` (charte 7.1).
    pub cadre_systeme: Rgb,
}

/// Palette du système pour le schéma et le thème.
#[cfg(feature = "system")]
#[must_use]
pub const fn system_palette(scheme: Scheme, theme: Theme) -> SystemPalette {
    SystemPalette {
        app: app_palette(scheme, theme),
        cadre_systeme: SYSTEM_FRAME[theme as usize],
    }
}
