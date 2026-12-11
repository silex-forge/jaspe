//! Répartition le long d'un axe : trouver le niveau `t` tel que
//! `Σ clamp(base + t × pente, min, max)` vaille `total`, puis arrondir en
//! unités 24.8 sans rien perdre ni dépasser une borne.
//!
//! La somme est croissante en `t` et linéaire par morceaux ; ses coudes sont
//! les niveaux où un élément touche une borne. On les trie et on cherche le
//! morceau par dichotomie : `k log k` pour `k` éléments, quelle que soit la
//! forme des bornes (pas de gel itératif, qui coûterait `k²`).

use alloc::vec::Vec;

/// Élément à répartir (unités brutes 24.8 ; `min ≤ max`, pente ≥ 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    /// Taille au niveau zéro.
    pub base: i64,
    /// Croissance par unité de niveau.
    pub slope: i64,
    /// Borne basse.
    pub min: i64,
    /// Borne haute.
    pub max: i64,
}

/// Niveau rationnel `num / den`, `den > 0`.
#[derive(Clone, Copy, Debug)]
struct Level {
    num: i128,
    den: i128,
}

impl Level {
    /// `self < other`.
    fn lt(self, other: Self) -> bool {
        self.num.saturating_mul(other.den) < other.num.saturating_mul(self.den)
    }

    fn le(self, other: Self) -> bool {
        !other.lt(self)
    }
}

/// Valeur de l'élément au niveau `t` (arrondi vers le bas, puis borné).
fn value(it: &Item, t: Level) -> i64 {
    let raw = t
        .num
        .saturating_mul(i128::from(it.slope))
        .div_euclid(t.den.max(1));
    let v = i128::from(it.base).saturating_add(raw);
    i64::try_from(v.clamp(i128::from(it.min), i128::from(it.max))).unwrap_or(it.min)
}

/// Somme au niveau `t`.
fn sum_at(items: &[Item], t: Level) -> i128 {
    items
        .iter()
        .fold(0i128, |a, it| a.saturating_add(i128::from(value(it, t))))
}

/// Pas comptés pour répartir `k` éléments : `k × (⌈log₂ k⌉ + 2)`.
#[must_use]
pub fn cost(k: usize) -> usize {
    let log = usize::try_from(usize::BITS.saturating_sub(k.leading_zeros())).unwrap_or(64);
    k.saturating_mul(log.saturating_add(2))
}

/// Tailles des éléments dont la somme vaut `total` si c'est possible ; sinon
/// toutes à leur borne basse (`total` trop petit) ou haute (trop grand).
/// Chaque taille reste dans `[min, max]`.
#[must_use]
pub fn distribute(items: &[Item], total: i64) -> Vec<i64> {
    distribute_with::<true>(items, total)
}

/// [`distribute`], avec ou sans le chemin rapide (`FAST`) : les tests
/// vérifient que les deux donnent le même résultat.
fn distribute_with<const FAST: bool>(items: &[Item], total: i64) -> Vec<i64> {
    // Un élément sans pente vaut sa base bornée, à tout niveau.
    let items: Vec<Item> = items
        .iter()
        .map(|it| {
            let max = it.max.max(it.min);
            if it.slope > 0 {
                Item { max, ..*it }
            } else {
                let v = it.base.clamp(it.min, max);
                Item {
                    base: v,
                    slope: 0,
                    min: v,
                    max: v,
                }
            }
        })
        .collect();
    let items = items.as_slice();
    let lo = items
        .iter()
        .fold(0i128, |a, it| a.saturating_add(i128::from(it.min)));
    let hi = items
        .iter()
        .fold(0i128, |a, it| a.saturating_add(i128::from(it.max)));
    let total_w = i128::from(total);
    if total_w <= lo {
        return items.iter().map(|it| it.min).collect();
    }
    if total_w >= hi {
        return items.iter().map(|it| it.max).collect();
    }
    // Cas courant : au niveau sans borne, aucun élément ne touche la
    // sienne ; la solution est ce niveau, sans tri (linéaire).
    if FAST && let Some(state) = unbounded(items, total_w) {
        return finish(items, &state, total_w);
    }
    // Coudes : niveaux où un élément quitte sa borne basse ou atteint la
    // haute. Un élément sans pente est constant (il n'a pas de coude).
    let mut knees: Vec<Level> = Vec::with_capacity(items.len().saturating_mul(2));
    for it in items.iter().filter(|it| it.slope > 0) {
        let den = i128::from(it.slope);
        for bound in [it.min, it.max] {
            knees.push(Level {
                num: i128::from(bound).saturating_sub(i128::from(it.base)),
                den,
            });
        }
    }
    // Tri instable : des coudes égaux sont interchangeables (seule leur
    // valeur compte), et le tri stable pèse ≈ 3 Kio de plus dans le
    // profil de démarrage.
    knees.sort_unstable_by(|a, b| {
        if a.lt(*b) {
            core::cmp::Ordering::Less
        } else if b.lt(*a) {
            core::cmp::Ordering::Greater
        } else {
            core::cmp::Ordering::Equal
        }
    });
    // Au premier coude, tout est à sa borne basse (somme `lo` < `total`) ;
    // au dernier, à sa borne haute (`hi` > `total`). Dernier coude `j` dont
    // la somme ne dépasse pas `total`.
    let (mut a, mut b) = (0usize, knees.len().saturating_sub(1));
    while a.saturating_add(1) < b {
        let mid = a.saturating_add(b.saturating_sub(a) / 2);
        match knees.get(mid) {
            Some(&t) if sum_at(items, t) <= total_w => a = mid,
            _ => b = mid,
        }
    }
    let (Some(&left), Some(&right)) = (knees.get(a), knees.get(b)) else {
        return items.iter().map(|it| it.min).collect();
    };
    // Dans ]left, right[ : chaque élément est à une borne ou libre.
    let mut state: Vec<Option<i64>> = Vec::with_capacity(items.len());
    for it in items {
        let s = if it.slope == 0 {
            Some(it.base.clamp(it.min, it.max))
        } else {
            let den = i128::from(it.slope);
            let low = Level {
                num: i128::from(it.min).saturating_sub(i128::from(it.base)),
                den,
            };
            let high = Level {
                num: i128::from(it.max).saturating_sub(i128::from(it.base)),
                den,
            };
            if right.le(low) {
                Some(it.min)
            } else if high.le(left) {
                Some(it.max)
            } else {
                None
            }
        };
        state.push(s);
    }
    finish(items, &state, total_w)
}

/// État de chaque élément au niveau qui ignore les bornes (`None` : libre),
/// si ce niveau les respecte toutes ; sinon `None`.
fn unbounded(items: &[Item], total_w: i128) -> Option<Vec<Option<i64>>> {
    let mut fixed = 0i128;
    let mut free_base = 0i128;
    let mut slopes = 0i128;
    for it in items {
        if it.slope == 0 {
            fixed = fixed.saturating_add(i128::from(it.base));
        } else {
            free_base = free_base.saturating_add(i128::from(it.base));
            slopes = slopes.saturating_add(i128::from(it.slope));
        }
    }
    let t = Level {
        num: total_w.saturating_sub(fixed).saturating_sub(free_base),
        den: slopes.max(1),
    };
    let mut state = Vec::with_capacity(items.len());
    for it in items {
        if it.slope == 0 {
            state.push(Some(it.base));
            continue;
        }
        let den = i128::from(it.slope);
        let low = Level {
            num: i128::from(it.min).saturating_sub(i128::from(it.base)),
            den,
        };
        let high = Level {
            num: i128::from(it.max).saturating_sub(i128::from(it.base)),
            den,
        };
        if t.lt(low) || high.lt(t) {
            return None;
        }
        state.push(None);
    }
    Some(state)
}

/// Tailles finales : les éléments fixés à leur valeur, les libres au
/// niveau qui fait la somme `total_w`, puis le reste de l'arrondi rendu.
fn finish(items: &[Item], state: &[Option<i64>], total_w: i128) -> Vec<i64> {
    let mut fixed = 0i128;
    let mut free_base = 0i128;
    let mut slopes = 0i128;
    for (it, s) in items.iter().zip(state) {
        match s {
            Some(v) => fixed = fixed.saturating_add(i128::from(*v)),
            None => {
                free_base = free_base.saturating_add(i128::from(it.base));
                slopes = slopes.saturating_add(i128::from(it.slope));
            }
        }
    }
    let num = total_w.saturating_sub(fixed).saturating_sub(free_base);
    let t = Level {
        num,
        den: slopes.max(1),
    };
    let mut out: Vec<i64> = items
        .iter()
        .zip(state)
        .map(|(it, s)| s.unwrap_or_else(|| value(it, t)))
        .collect();
    // Arrondi vers le bas : il manque `r` unités, rendues une à une aux
    // éléments libres dont la part exacte n'est pas entière (assez
    // nombreux : la somme de leurs parts fractionnaires vaut `r`).
    let got = out
        .iter()
        .fold(0i128, |acc, &v| acc.saturating_add(i128::from(v)));
    let mut r = total_w.saturating_sub(got);
    for ((v, it), s) in out.iter_mut().zip(items).zip(state) {
        if r <= 0 {
            break;
        }
        let exact = num.saturating_mul(i128::from(it.slope));
        if s.is_none() && exact.rem_euclid(t.den) != 0 && *v < it.max {
            *v = v.saturating_add(1);
            r = r.saturating_sub(1);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Item, distribute};
    use alloc::vec;

    fn item(base: i64, slope: i64, min: i64, max: i64) -> Item {
        Item {
            base,
            slope,
            min,
            max,
        }
    }

    #[test]
    fn weights_share_the_total() {
        let v = distribute(&[item(0, 1, 0, 1000), item(0, 3, 0, 1000)], 400);
        assert_eq!(v, vec![100, 300]);
    }

    #[test]
    fn bounded_items_give_back_their_share() {
        // Le premier est plafonné à 50 : le reste va au second.
        let v = distribute(&[item(0, 1, 0, 50), item(0, 1, 0, 1000)], 400);
        assert_eq!(v, vec![50, 350]);
        // Plancher : le second ne descend pas sous 300.
        let v = distribute(&[item(0, 1, 0, 1000), item(0, 1, 300, 1000)], 400);
        assert_eq!(v, vec![100, 300]);
    }

    #[test]
    fn shrinking_is_proportional_to_the_base() {
        let v = distribute(&[item(300, 300, 0, 300), item(100, 100, 0, 100)], 200);
        assert_eq!(v, vec![150, 50]);
    }

    #[test]
    fn out_of_reach_totals_stop_at_the_bounds() {
        let it = [item(10, 1, 5, 20), item(10, 1, 5, 20)];
        assert_eq!(distribute(&it, 0), vec![5, 5]);
        assert_eq!(distribute(&it, 100), vec![20, 20]);
    }

    #[test]
    fn rounding_loses_nothing() {
        let v = distribute(
            &[item(0, 1, 0, 100), item(0, 1, 0, 100), item(0, 1, 0, 100)],
            100,
        );
        assert_eq!(v.iter().sum::<i64>(), 100);
        assert!(v.iter().all(|&x| (33..=34).contains(&x)));
    }

    /// Propriétés sur des éléments tirés au hasard : bornes tenues, somme
    /// exacte quand elle est atteignable, et aucune taille ne diminue quand
    /// le total grandit (à une unité d'arrondi près).
    #[test]
    fn random_distributions_hold_their_properties() {
        use alloc::vec::Vec;
        let mut rng = jaspe_testkit::Rng::from_env(0x5017_E0D1);
        let rounds = if cfg!(miri) { 20 } else { 3_000 };
        for _ in 0..rounds {
            let k = 1 + usize::try_from(rng.below(12)).unwrap();
            let items: Vec<Item> = (0..k)
                .map(|_| {
                    let min = rng.range_i64(0, 5_000);
                    let max = min + rng.range_i64(0, 20_000);
                    item(
                        rng.range_i64(-3_000, 20_000),
                        rng.range_i64(0, 2_000),
                        min,
                        max,
                    )
                })
                .collect();
            let lo: i64 = items
                .iter()
                .map(|it| {
                    if it.slope == 0 {
                        it.base.clamp(it.min, it.max)
                    } else {
                        it.min
                    }
                })
                .sum();
            let hi: i64 = items
                .iter()
                .map(|it| {
                    if it.slope == 0 {
                        it.base.clamp(it.min, it.max)
                    } else {
                        it.max
                    }
                })
                .sum();
            let total = rng.range_i64(lo - 1_000, hi + 1_000);
            let v = distribute(&items, total);
            for (x, it) in v.iter().zip(&items) {
                assert!((it.min..=it.max).contains(x), "{items:?} {total} {v:?}");
            }
            let sum: i64 = v.iter().sum();
            if (lo..=hi).contains(&total) {
                assert_eq!(sum, total, "{items:?} {v:?}");
            }
            let more = distribute(&items, total + 1 + rng.range_i64(0, 3_000));
            for (a, b) in v.iter().zip(&more) {
                assert!(*b + 1 >= *a, "{items:?} {total} {v:?} {more:?}");
            }
        }
    }

    /// Le chemin rapide (niveau sans borne) donne le résultat de la
    /// recherche par coudes, à une unité d'arrondi près par élément (la
    /// recherche compare des sommes arrondies vers le bas et peut fixer à
    /// sa borne un élément qui l'atteint à moins d'une unité près) : même
    /// somme, mêmes bornes.
    #[test]
    fn fast_path_equals_the_knee_search() {
        use super::distribute_with;
        use alloc::vec::Vec;
        let mut rng = jaspe_testkit::Rng::from_env(0xFA57_0A7E);
        let rounds = if cfg!(miri) { 20 } else { 20_000 };
        let mut fast = 0;
        for _ in 0..rounds {
            let k = 1 + usize::try_from(rng.below(10)).unwrap();
            let items: Vec<Item> = (0..k)
                .map(|_| {
                    let base = rng.range_i64(0, 3_000);
                    let slope = rng.range_i64(0, 4);
                    // Bornes souvent lâches, parfois au ras de la base.
                    let min = if rng.coin() {
                        0
                    } else {
                        base - rng.range_i64(0, 300)
                    };
                    let max = if rng.coin() {
                        i64::from(i32::MAX)
                    } else {
                        base + rng.range_i64(0, 300)
                    };
                    item(base, slope, min.max(0), max)
                })
                .collect();
            let sum: i64 = items.iter().map(|it| it.base).sum();
            let total = (sum + rng.range_i64(-1_500, 1_500)).max(0);
            let a = distribute_with::<true>(&items, total);
            let b = distribute_with::<false>(&items, total);
            assert_eq!(
                a.iter().sum::<i64>(),
                b.iter().sum::<i64>(),
                "{items:?} {total}"
            );
            for ((x, y), it) in a.iter().zip(&b).zip(&items) {
                assert!((x - y).abs() <= 1, "{items:?} {total} {a:?} {b:?}");
                assert!(it.slope == 0 || (it.min..=it.max).contains(x));
            }
            if super::unbounded(&items, i128::from(total)).is_some() {
                fast += 1;
            }
        }
        assert!(fast * 4 > rounds, "chemin rapide pris {fast} fois");
    }

    #[test]
    fn constant_items_keep_their_base() {
        let v = distribute(&[item(40, 0, 0, 100), item(0, 1, 0, 1000)], 100);
        assert_eq!(v, vec![40, 60]);
    }
}
