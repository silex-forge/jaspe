//! Jetons de thème de Jaspe, lus de `design/tokens.toml` à la
//! compilation (`build.rs`) et exposés en constantes typées : schémas et
//! thèmes ([`Scheme`], [`Theme`]), palette d'application ([`AppPalette`],
//! [`app_palette`]) et mesures entières en px à 1× ([`space`], [`stroke`],
//! [`pan`], [`strate`], [`height`], [`text`]) ; jetons de couleur nommés
//! ([`Token`], lus dans une palette par [`AppPalette::get`]) et échelle
//! typographique ([`font`]) ; palette du terminal par thème
//! ([`TerminalPalette`], [`terminal_palette`] : fond, texte et seize couleurs
//! ANSI de `[theme.*.terminal]`) ; huit couleurs de données pour les graphes
//! ([`DataPalette`], [`data_palette`], `[theme.*.donnees]`, charte 2.5b).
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

/// Préférences d'accessibilité qui coupent les effets (Réglages ›
/// Accessibilité) ; transmises avec le thème.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct EffectPrefs {
    /// « Réduire la transparence » (impliqué par le contraste élevé, et
    /// forcé quand le budget des effets n'est pas tenu).
    pub reduce_transparency: bool,
    /// « Réduire les animations ».
    pub reduce_motion: bool,
}

/// Valeurs des effets réservés (`docs/design/effets.md`) pour un thème et
/// des préférences : tirées des jetons `effets.*`. Sous « Réduire la
/// transparence », tout est opaque et sans flou ; sous « Réduire les
/// animations », aucune durée, inclinaison ni mise à l'échelle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Effects {
    /// Rayon du flou d'arrière-plan d'un menu (px ; 0 : pas de flou).
    pub blur_menu: u32,
    /// Rayon du flou du panneau et du lanceur (px).
    pub blur_panel: u32,
    /// Opacité de la teinte du verre givré (255 : opaque).
    pub frost_opacity: u8,
    /// Opacité effective sous laquelle une région laisse passer les clics.
    pub input_opacity_min: u8,
    /// Ombre douce : rayon, décalage (px), opacité (0 : la strate seule).
    pub shadow: (u32, u32, u8),
    /// Élévation la plus haute.
    pub elevation_max: u8,
    /// Inclinaison au survol (degrés).
    pub tilt_max: u32,
    /// Enfoncement d'un bouton pressé (px).
    pub press_depth: u32,
    /// Durées : fondu, ouverture (ms).
    pub durations: (u32, u32),
    /// Échelle de départ d'une ouverture (millièmes ; 1 000 : aucune).
    pub open_scale: u32,
    /// Courbe « sortie » : cubique de Bézier (millièmes).
    pub curve: [u32; 4],
    /// Apparition du lanceur.
    pub launcher: Appear,
}

/// Apparition déclarée des éléments d'une surface plein écran (tuiles du
/// lanceur) : chacun surgit du fond, l'un après l'autre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Appear {
    /// Durée pour un élément (ms ; 0 : immédiat).
    pub duration: u32,
    /// Décalage entre deux éléments (ms).
    pub stagger: u32,
    /// Échelle de départ (millièmes ; 1 000 : aucune).
    pub scale: u32,
    /// Inclinaison de départ (degrés).
    pub tilt: u32,
    /// Recul de départ (px).
    pub depth: u32,
}

impl Appear {
    /// Immédiat : rien à jouer.
    pub const NONE: Self = Self {
        duration: 0,
        stagger: 0,
        scale: 1000,
        tilt: 0,
        depth: 0,
    };
}

fn opacity(v: u32) -> u8 {
    u8::try_from(v).unwrap_or(u8::MAX)
}

impl Effects {
    /// Valeurs du thème `theme` sous les préférences `prefs`.
    #[must_use]
    pub fn derive(theme: Theme, prefs: EffectPrefs) -> Self {
        let dark = matches!(theme, Theme::Dark);
        let (frost, shadow) = if dark {
            (effects::GIVRE_OPACITE_SOMBRE, effects::OMBRE_OPACITE_SOMBRE)
        } else {
            (effects::GIVRE_OPACITE_CLAIR, effects::OMBRE_OPACITE_CLAIR)
        };
        let mut e = Self {
            blur_menu: effects::FLOU_RAYON_MENU.min(effects::FLOU_RAYON_MAX),
            blur_panel: effects::FLOU_RAYON_PANNEAU.min(effects::FLOU_RAYON_MAX),
            frost_opacity: opacity(frost),
            input_opacity_min: opacity(effects::ENTREE_OPACITE_MIN),
            shadow: (
                effects::OMBRE_RAYON,
                effects::OMBRE_DECALAGE,
                opacity(shadow),
            ),
            elevation_max: opacity(effects::ELEVATION_MAX),
            tilt_max: effects::INCLINAISON_MAX,
            press_depth: effects::ENFONCEMENT,
            durations: (effects::FONDU, effects::OUVERTURE),
            open_scale: effects::ECHELLE_OUVERTURE,
            curve: [
                effects::COURBE_X1,
                effects::COURBE_Y1,
                effects::COURBE_X2,
                effects::COURBE_Y2,
            ],
            launcher: Appear {
                duration: effects::LANCEUR_DUREE,
                stagger: effects::LANCEUR_DECALAGE,
                scale: effects::LANCEUR_ECHELLE,
                tilt: effects::LANCEUR_INCLINAISON,
                depth: effects::LANCEUR_RECUL,
            },
        };
        if prefs.reduce_transparency {
            e.blur_menu = 0;
            e.blur_panel = 0;
            e.frost_opacity = u8::MAX;
            e.shadow = (0, 0, 0);
        }
        if prefs.reduce_motion {
            e.tilt_max = 0;
            e.press_depth = 0;
            e.durations = (0, 0);
            e.open_scale = 1000;
            e.launcher = Appear::NONE;
        }
        e
    }
}
