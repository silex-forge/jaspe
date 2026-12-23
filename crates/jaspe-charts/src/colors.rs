//! Les couleurs d'un graphe, tirées du thème : surfaces et traits de la
//! charte, couleur d'accent du schéma, et les huit couleurs de données de
//! la charte (2.5b), qui ne changent pas avec le schéma.

use jaspe_raster::Color;
use jaspe_theme::{Rgb, Scheme, Theme, Token, app_palette, data_palette};

/// Nombre de couleurs de données.
pub const DATA: usize = 8;

/// Rang de chaque couleur de données (charte 2.5b).
pub mod hue {
    /// Bleu.
    pub const BLUE: usize = 0;
    /// Violet.
    pub const VIOLET: usize = 1;
    /// Sarcelle.
    pub const TEAL: usize = 2;
    /// Orange.
    pub const ORANGE: usize = 3;
    /// Rose.
    pub const PINK: usize = 4;
    /// Vert.
    pub const GREEN: usize = 5;
    /// Ambre.
    pub const AMBER: usize = 6;
    /// Ardoise.
    pub const SLATE: usize = 7;
}

/// Couleurs d'un graphe, pour un schéma et un thème.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    /// Fond de la fenêtre.
    pub window: Color,
    /// Fond d'une carte.
    pub card: Color,
    /// Contour d'une carte.
    pub edge: Color,
    /// Quadrillage, fines lignes.
    pub grid: Color,
    /// Piste d'une jauge ou d'une barre.
    pub track: Color,
    /// Texte principal.
    pub text: Color,
    /// Texte secondaire (graduations, légendes).
    pub soft: Color,
    /// Couleur d'accent du schéma (fond des boutons actifs).
    pub accent: Color,
    /// Trait d'encre du schéma, lisible sur la carte : l'accent en sombre,
    /// sa version foncée en clair.
    pub ink: Color,
    /// Fond d'une rangée choisie.
    pub select: Color,
    /// Fond d'une rangée survolée.
    pub hover: Color,
    /// Texte sur l'accent.
    pub on_accent: Color,
    /// Les huit couleurs de données.
    pub data: [Color; DATA],
    /// Rouge d'alerte (le seul rouge d'un graphe).
    pub danger: Color,
}

fn color(c: Rgb) -> Color {
    Color::rgb(c.r(), c.g(), c.b())
}

/// Mélange : `part` millièmes de `a`, le reste de `b`. Le résultat est
/// opaque : c'est ainsi qu'une teinte pâle se pose sur une carte sans
/// transparence.
#[must_use]
pub fn mix(a: Color, b: Color, part: u32) -> Color {
    let part = part.min(1000);
    let rest = 1000u32.saturating_sub(part);
    let one = |x: u8, y: u8| -> u8 {
        let v = (u32::from(x) * part + u32::from(y) * rest + 500) / 1000;
        u8::try_from(v).unwrap_or(u8::MAX)
    };
    Color::rgb(one(a.r(), b.r()), one(a.g(), b.g()), one(a.b(), b.b()))
}

impl Colors {
    /// Couleurs du schéma `scheme` en thème `theme`.
    #[must_use]
    pub fn new(scheme: Scheme, theme: Theme) -> Self {
        let p = app_palette(scheme, theme);
        let accent = color(p.get(Token::Accent));
        let ink = color(p.get(Token::Encre));
        let card = color(p.get(Token::Champ));
        let edge = color(p.get(Token::Bordure));
        let data = data_palette(theme).colors.map(color);
        Self {
            window: color(p.get(Token::Surface)),
            card,
            edge,
            grid: mix(edge, card, 600),
            track: mix(color(p.get(Token::BordureForte)), card, 450),
            text: color(p.get(Token::Texte)),
            soft: color(p.get(Token::TexteDoux)),
            accent,
            ink,
            select: color(p.get(Token::Selection)),
            hover: color(p.get(Token::Survol)),
            on_accent: color(p.get(Token::SurAccent)),
            data,
            danger: color(p.get(Token::Danger)),
        }
    }

    /// Couleur de données de rang `i` (au-delà de huit, on reprend).
    #[must_use]
    pub fn data(&self, i: usize) -> Color {
        self.data.get(i % DATA).copied().unwrap_or(self.accent)
    }

    /// Teinte pâle et opaque de `c` sur la carte (le dessous d'une courbe).
    #[must_use]
    pub fn tint(&self, c: Color) -> Color {
        mix(c, self.card, 200)
    }

    /// La variante discrète de `c` : sa seconde série (écriture après
    /// lecture, émission après réception), tirée vers le texte pour
    /// changer de clarté sans changer de teinte.
    #[must_use]
    pub fn alt(&self, c: Color) -> Color {
        mix(c, self.text, 620)
    }

    /// Le calme au chaud, en continu : le bleu du processeur jusqu'à 40 %,
    /// l'ambre à 70 %, le rouge d'alerte à 100 %.
    #[must_use]
    pub fn heat(&self, permille: i64) -> Color {
        let p = u32::try_from(permille.clamp(0, 1000)).unwrap_or(0);
        let (calm, warm) = (self.data(hue::BLUE), self.data(hue::AMBER));
        match p {
            ..=400 => calm,
            401..=700 => mix(warm, calm, (p - 400) * 1000 / 300),
            _ => mix(self.danger, warm, (p - 700) * 1000 / 300),
        }
    }

    /// Un quota ou une réserve en trois paliers : vert, ambre, rouge.
    #[must_use]
    pub fn tier(&self, permille: i64) -> Color {
        match permille {
            ..700 => self.data(hue::GREEN),
            700..850 => self.data(hue::AMBER),
            _ => self.danger,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixing_is_opaque_and_bounded() {
        let (w, k) = (Color::rgb(255, 255, 255), Color::rgb(0, 0, 0));
        assert_eq!(mix(w, k, 0), k);
        assert_eq!(mix(w, k, 1000), w);
        assert_eq!(mix(w, k, 5000), w);
        assert_eq!(mix(w, k, 500), Color::rgb(128, 128, 128));
    }

    #[test]
    fn data_colors_are_distinct_in_both_themes() {
        for theme in [Theme::Dark, Theme::Light] {
            let c = Colors::new(Scheme::DEFAULT, theme);
            for i in 0..DATA {
                for j in 0..i {
                    assert_ne!(c.data(i), c.data(j), "{theme:?} {i} {j}");
                }
            }
            assert_ne!(c.card, c.window);
            assert_eq!(c.data(DATA), c.data(0));
        }
    }

    #[test]
    fn heat_runs_from_calm_to_alert_without_jumps() {
        let c = Colors::new(Scheme::DEFAULT, Theme::Dark);
        assert_eq!(c.heat(0), c.data(hue::BLUE));
        assert_eq!(c.heat(400), c.data(hue::BLUE));
        assert_eq!(c.heat(700), c.data(hue::AMBER));
        assert_eq!(c.heat(1000), c.danger);
        assert_eq!(c.heat(-9), c.heat(0));
        assert_eq!(c.heat(9999), c.heat(1000));
        // Continu : deux valeurs voisines ont deux couleurs voisines.
        let mut prev = c.heat(0);
        for p in 1..=1000 {
            let now = c.heat(p);
            let step = |a: u8, b: u8| u8::abs_diff(a, b);
            assert!(step(prev.r(), now.r()) <= 4 && step(prev.g(), now.g()) <= 4);
            prev = now;
        }
    }

    #[test]
    fn tiers_are_green_amber_red() {
        let c = Colors::new(Scheme::DEFAULT, Theme::Light);
        assert_eq!(c.tier(0), c.data(hue::GREEN));
        assert_eq!(c.tier(699), c.data(hue::GREEN));
        assert_eq!(c.tier(700), c.data(hue::AMBER));
        assert_eq!(c.tier(849), c.data(hue::AMBER));
        assert_eq!(c.tier(850), c.danger);
        assert_eq!(c.tier(5000), c.danger);
    }
}
