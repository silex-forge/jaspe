//! Fonctions flottantes absentes de `core` : racine, sinus, cosinus,
//! arc tangente. Précision proche du `f64` sur les plages utiles (angles
//! de quelques tours, rayons bornés) ; aucune boucle non bornée.

pub(crate) const PI: f64 = core::f64::consts::PI;
const TAU: f64 = core::f64::consts::TAU;
const FRAC_PI_2: f64 = core::f64::consts::FRAC_PI_2;

pub(crate) fn abs(x: f64) -> f64 {
    if x < 0.0 { -x } else { x }
}

/// Arrondi au plus proche (moitiés loin de zéro), saturé dans un `i64`.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn round_i64(x: f64) -> i64 {
    if x >= 0.0 {
        (x + 0.5) as i64
    } else {
        (x - 0.5) as i64
    }
}

#[allow(clippy::cast_precision_loss)]
fn round_f(x: f64) -> f64 {
    round_i64(x) as f64
}

/// Racine carrée (0 pour toute valeur ≤ 0 ou non finie).
pub(crate) fn sqrt(x: f64) -> f64 {
    if x <= 0.0 || !x.is_finite() {
        return 0.0;
    }
    // Départ : exposant divisé par deux, puis Newton (convergence
    // quadratique ; six pas suffisent depuis ce départ).
    let mut y = f64::from_bits((x.to_bits() >> 1) + (1023u64 << 51));
    for _ in 0..6 {
        y = 0.5 * (y + x / y);
    }
    y
}

/// Sinus. L'argument est ramené dans [−π, π] puis [−π/2, π/2] ; série de
/// Taylor jusqu'au degré 21 (erreur < 10⁻¹⁵).
pub(crate) fn sin(x: f64) -> f64 {
    if !x.is_finite() {
        return 0.0;
    }
    let mut r = x - round_f(x / TAU) * TAU;
    if r > FRAC_PI_2 {
        r = PI - r;
    } else if r < -FRAC_PI_2 {
        r = -PI - r;
    }
    let r2 = r * r;
    let mut term = r;
    let mut sum = r;
    let mut k = 1.0;
    for _ in 0..10 {
        term = -term * r2 / ((k + 1.0) * (k + 2.0));
        sum += term;
        k += 2.0;
    }
    sum
}

/// Cosinus.
pub(crate) fn cos(x: f64) -> f64 {
    sin(x + FRAC_PI_2)
}

/// Arc tangente de `x` : réduction `atan(x) = 2 atan(x / (1 + √(1 + x²)))`
/// deux fois (|x| ≤ 0,2), puis série jusqu'au degré 25.
fn atan(x: f64) -> f64 {
    if !x.is_finite() {
        return 0.0;
    }
    if abs(x) > 1.0 {
        let s = if x > 0.0 { FRAC_PI_2 } else { -FRAC_PI_2 };
        return s - atan(1.0 / x);
    }
    let mut r = x;
    for _ in 0..2 {
        r /= 1.0 + sqrt(1.0 + r * r);
    }
    let r2 = r * r;
    let mut term = r;
    let mut sum = r;
    let mut k = 1.0;
    for _ in 0..12 {
        term = -term * r2;
        k += 2.0;
        sum += term / k;
    }
    4.0 * sum
}

/// Angle de `(x, y)` dans ]−π, π].
pub(crate) fn atan2(y: f64, x: f64) -> f64 {
    if x > 0.0 {
        atan(y / x)
    } else if x < 0.0 {
        if y >= 0.0 {
            atan(y / x) + PI
        } else {
            atan(y / x) - PI
        }
    } else if y > 0.0 {
        FRAC_PI_2
    } else if y < 0.0 {
        -FRAC_PI_2
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn functions_match_std() {
        let mut x = -20.0;
        while x < 20.0 {
            assert!(abs(sin(x) - x.sin()) < 1e-12, "sin {x}");
            assert!(abs(cos(x) - x.cos()) < 1e-12, "cos {x}");
            assert!(abs(atan(x) - x.atan()) < 1e-12, "atan {x}");
            for y in [-3.0, -0.5, 0.0, 0.25, 7.0] {
                assert!(abs(atan2(y, x) - f64::atan2(y, x)) < 1e-12, "atan2 {y} {x}");
            }
            let s = abs(x) * 1e3;
            assert!(
                abs(sqrt(s) - s.sqrt()) <= 1e-12 * s.sqrt().max(1.0),
                "sqrt {s}"
            );
            // Sous Miri, dix fois moins de points : les mêmes branches
            // (quadrants, réductions d'angle) sont parcourues.
            x += if cfg!(miri) { 0.137 } else { 0.0137 };
        }
        for v in [1e-300, 1e-10, 2.0, 1e10, 1e300] {
            assert!(abs(sqrt(v) / v.sqrt() - 1.0) < 1e-14, "sqrt {v}");
        }
        assert_eq!(
            (sqrt(-1.0), sqrt(f64::NAN), sin(f64::INFINITY)),
            (0.0, 0.0, 0.0)
        );
        assert_eq!(
            (round_i64(2.5), round_i64(-2.5), round_i64(-0.4)),
            (3, -3, 0)
        );
    }
}
