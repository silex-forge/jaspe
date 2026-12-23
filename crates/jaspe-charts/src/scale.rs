//! Graduations lisibles et nombres dits à l'utilisateur.

use alloc::format;
use alloc::string::String;

/// Axe vertical : de 0 à `max`, une graduation tous les `step`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axis {
    /// Valeur du haut de l'axe (multiple de `step`).
    pub max: i64,
    /// Écart entre deux graduations (1, 2 ou 5 fois une puissance de dix).
    pub step: i64,
}

impl Axis {
    /// Axe fixe de 0 à `max`, une graduation à chaque `step`.
    #[must_use]
    pub const fn fixed(max: i64, step: i64) -> Self {
        Self { max, step }
    }

    /// Graduations de `step` à `max` (le zéro est la ligne de base).
    pub fn ticks(self) -> impl Iterator<Item = i64> {
        let step = self.step.max(1);
        (1..=64i64)
            .map(move |n| n.saturating_mul(step))
            .take_while(move |v| *v <= self.max)
    }
}

/// Le plus petit axe « rond » qui contient `peak`, avec environ `target`
/// graduations : le pas est 1, 2 ou 5 fois une puissance de dix. Un pic nul
/// ou négatif donne un axe de pas 1.
#[must_use]
pub fn nice_axis(peak: i64, target: u32) -> Axis {
    let peak = peak.clamp(1, 1 << 52);
    let target = i64::from(target.clamp(1, 16));
    let raw = (peak.saturating_add(target).saturating_sub(1)) / target;
    let mut magnitude = 1i64;
    while magnitude.saturating_mul(10) <= raw {
        magnitude = magnitude.saturating_mul(10);
    }
    let step = [1, 2, 5, 10]
        .into_iter()
        .map(|m| m * magnitude)
        .find(|s| *s >= raw)
        .unwrap_or(magnitude.saturating_mul(10));
    let max = peak.saturating_add(step).saturating_sub(1) / step * step;
    Axis {
        max: max.max(step),
        step,
    }
}

/// `value / unit` écrit à la française : une décimale sous dix, aucune
/// au-delà, virgule décimale.
fn scaled(value: u64, unit: u64) -> String {
    let whole = value / unit;
    if whole >= 10 {
        return format!("{whole}");
    }
    let tenth = (value % unit).saturating_mul(10) / unit;
    if tenth == 0 {
        format!("{whole}")
    } else {
        format!("{whole},{tenth}")
    }
}

/// Ce qu'une graduation ou une valeur mesure : un seul moteur de formats,
/// pour les valeurs (l'unité suit la valeur) comme pour les graduations
/// (l'unité suit le haut de l'axe, y compris au zéro : « 0 Mo/s »).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quantity {
    /// Octets, en unités de mille (o, ko, Mo, Go, To).
    Bytes,
    /// Octets par seconde.
    Rate,
    /// Événements (k pour mille, M pour million).
    Count,
    /// Millièmes, dits en pourcentage.
    Percent,
}

/// Unités d'octets : diviseur et nom.
const BYTE_UNITS: [(u64, &str); 5] = [
    (1, "o"),
    (1_000, "ko"),
    (1_000_000, "Mo"),
    (1_000_000_000, "Go"),
    (1_000_000_000_000, "To"),
];
/// Unités de compte.
const COUNT_UNITS: [(u64, &str); 3] = [(1, ""), (1_000, "k"), (1_000_000, "M")];

/// La plus grande unité de `table` qui ne dépasse pas `value`.
fn unit_of(table: &'static [(u64, &'static str)], value: u64) -> (u64, &'static str) {
    table
        .iter()
        .rev()
        .find(|(div, _)| value >= *div)
        .or_else(|| table.first())
        .copied()
        .unwrap_or((1, ""))
}

fn natural(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}

impl Quantity {
    fn table(self) -> &'static [(u64, &'static str)] {
        match self {
            Self::Bytes | Self::Rate => &BYTE_UNITS,
            Self::Count | Self::Percent => &COUNT_UNITS,
        }
    }

    /// `value` dans l'unité `unit`, avec son nom.
    fn write(self, value: u64, unit: (u64, &str)) -> String {
        let (div, name) = unit;
        let tail = if self == Self::Rate { "/s" } else { "" };
        match self {
            Self::Percent => format!("{}\u{A0}%", scaled(value.min(1000), 10)),
            _ if name.is_empty() => format!("{}{tail}", scaled(value, div)),
            _ => format!("{}\u{A0}{name}{tail}", scaled(value, div)),
        }
    }

    /// Une valeur, dans l'unité qui lui va.
    #[must_use]
    pub fn value(self, v: i64) -> String {
        let v = natural(v);
        self.write(v, unit_of(self.table(), v))
    }

    /// Une graduation de l'axe qui monte jusqu'à `top` : l'unité est celle
    /// du haut, la même pour toutes, zéro compris.
    #[must_use]
    pub fn tick(self, v: i64, top: i64) -> String {
        self.write(natural(v), unit_of(self.table(), natural(top)))
    }

    /// Un écart signé : « +3 % », « −1,5 Mo ».
    #[must_use]
    pub fn delta(self, v: i64) -> String {
        let sign = if v < 0 { '\u{2212}' } else { '+' };
        format!("{sign}{}", self.value(v.saturating_abs()))
    }
}

/// Un nombre d'octets, en unités de mille (ko, Mo, Go, To), comme la
/// charte écrit les tailles.
#[must_use]
pub fn bytes(value: u64) -> String {
    Quantity::Bytes.value(i64::try_from(value).unwrap_or(i64::MAX))
}

/// Un débit en octets par seconde.
#[must_use]
pub fn rate(value: u64) -> String {
    Quantity::Rate.value(i64::try_from(value).unwrap_or(i64::MAX))
}

/// Un nombre d'événements (k pour mille, M pour million).
#[must_use]
pub fn count(value: u64) -> String {
    Quantity::Count.value(i64::try_from(value).unwrap_or(i64::MAX))
}

/// Des millièmes en pourcentage : « 37 % », « 5,5 % » sous dix.
#[must_use]
pub fn percent(permille: i64) -> String {
    Quantity::Percent.value(permille.clamp(0, 1000))
}

/// Une durée en secondes : « 45 s », « 5 min », « 1 h ».
#[must_use]
pub fn span(seconds: u32) -> String {
    if seconds >= 3600 && seconds.is_multiple_of(3600) {
        format!("{}\u{A0}h", seconds / 3600)
    } else if seconds >= 60 && seconds.is_multiple_of(60) {
        format!("{}\u{A0}min", seconds / 60)
    } else {
        format!("{seconds}\u{A0}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_are_round_numbers_that_hold_the_peak() {
        for (peak, max, step) in [
            (0, 1, 1),
            (1000, 1000, 200),
            (937, 1000, 200),
            (73, 80, 20),
            (4_200, 5_000, 1_000),
            (12_345, 15_000, 5_000),
            (1_000_000, 1_000_000, 200_000),
            (7, 8, 2),
        ] {
            let a = nice_axis(peak, 5);
            assert_eq!((a.max, a.step), (max, step), "pic {peak}");
            assert!(a.max >= peak && a.max % a.step == 0);
        }
        for peak in [i64::MIN, -5, 0, 1, 999, i64::MAX] {
            let a = nice_axis(peak, 4);
            assert!(a.step >= 1 && a.max >= a.step && a.max % a.step == 0);
        }
    }

    #[test]
    fn ticks_stop_at_the_top() {
        let a = Axis::fixed(1000, 250);
        assert_eq!(
            a.ticks().collect::<alloc::vec::Vec<_>>(),
            [250, 500, 750, 1000]
        );
        assert_eq!(Axis::fixed(0, 5).ticks().count(), 0);
        assert!(Axis::fixed(i64::MAX, 1).ticks().count() <= 64);
    }

    #[test]
    fn numbers_are_said_in_french() {
        assert_eq!(bytes(0), "0\u{A0}o");
        assert_eq!(bytes(999), "999\u{A0}o");
        assert_eq!(bytes(1_500), "1,5\u{A0}ko");
        assert_eq!(bytes(15_400_000), "15\u{A0}Mo");
        assert_eq!(bytes(2_000_000_000), "2\u{A0}Go");
        assert_eq!(rate(2_500_000), "2,5\u{A0}Mo/s");
        assert_eq!(count(12), "12");
        assert_eq!(count(12_400), "12\u{A0}k");
        assert_eq!(count(1_250_000), "1,2\u{A0}M");
        assert_eq!(percent(375), "37\u{A0}%");
        assert_eq!(percent(55), "5,5\u{A0}%");
        assert_eq!(percent(2000), "100\u{A0}%");
        assert_eq!(percent(-4), "0\u{A0}%");
        assert_eq!(span(45), "45\u{A0}s");
        assert_eq!(span(300), "5\u{A0}min");
        assert_eq!(span(3600), "1\u{A0}h");
        assert!(bytes(u64::MAX).ends_with("To"));
    }

    #[test]
    fn ticks_share_the_unit_of_the_top_even_at_zero() {
        assert_eq!(Quantity::Rate.tick(0, 3_000_000), "0\u{A0}Mo/s");
        assert_eq!(Quantity::Rate.tick(500_000, 1_500_000), "0,5\u{A0}Mo/s");
        assert_eq!(Quantity::Bytes.tick(0, 3_000_000_000), "0\u{A0}Go");
        assert_eq!(Quantity::Count.tick(0, 100_000), "0\u{A0}k");
        assert_eq!(Quantity::Count.tick(50_000, 100_000), "50\u{A0}k");
        assert_eq!(Quantity::Count.tick(0, 8), "0");
        assert_eq!(Quantity::Percent.tick(250, 1000), "25\u{A0}%");
        assert_eq!(Quantity::Percent.tick(0, 200), "0\u{A0}%");
    }

    #[test]
    fn deltas_carry_their_sign() {
        assert_eq!(Quantity::Percent.delta(30), "+3\u{A0}%");
        assert_eq!(Quantity::Bytes.delta(-1_500_000), "\u{2212}1,5\u{A0}Mo");
        assert_eq!(Quantity::Count.delta(0), "+0");
        assert!(Quantity::Bytes.delta(i64::MIN).starts_with('\u{2212}'));
    }
}
