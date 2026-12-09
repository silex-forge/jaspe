//! Générateur pseudo-aléatoire SplitMix64 (Steele, Lea, Flood 2014) :
//! petit, rapide, toutes les graines sont bonnes, période 2^64. Suffisant
//! pour des tests de propriétés ; inutilisable en cryptographie.

/// Générateur déterministe ; la même graine rejoue la même suite.
#[derive(Clone, Debug)]
pub struct Rng {
    seed: u64,
    state: u64,
}

impl Rng {
    /// Générateur de graine `seed`.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self { seed, state: seed }
    }

    /// Graine lue dans `JASPE_SEED` (décimal ou `0x…`), sinon `default`.
    /// Les tests affichent la graine dans leurs messages d'échec ; on la
    /// rejoue en la fixant dans l'environnement.
    #[must_use]
    pub fn from_env(default: u64) -> Self {
        let seed = std::env::var("JASPE_SEED")
            .ok()
            .and_then(|s| {
                let s = s.trim();
                match s.strip_prefix("0x") {
                    Some(hex) => u64::from_str_radix(hex, 16).ok(),
                    None => s.parse().ok(),
                }
            })
            .unwrap_or(default);
        Self::new(seed)
    }

    /// Graine de départ (à afficher en cas d'échec).
    #[must_use]
    pub const fn seed(&self) -> u64 {
        self.seed
    }

    /// 64 bits suivants.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// 32 bits suivants (les bits de poids fort, les meilleurs).
    pub fn next_u32(&mut self) -> u32 {
        u32::try_from(self.next_u64() >> 32).expect("32 bits")
    }

    /// Entier uniforme dans `0..n` (`n > 0`), sans biais (rejet).
    pub fn below(&mut self, n: u64) -> u64 {
        assert!(n > 0, "Rng::below(0)");
        let zone = u64::MAX - (u64::MAX % n);
        loop {
            let v = self.next_u64();
            if v < zone {
                return v % n;
            }
        }
    }

    /// Entier uniforme dans `lo..=hi`.
    pub fn range_i64(&mut self, lo: i64, hi: i64) -> i64 {
        assert!(lo <= hi, "Rng::range_i64 : bornes inversées");
        let span = hi.abs_diff(lo);
        let offset = if span == u64::MAX {
            self.next_u64()
        } else {
            self.below(span + 1)
        };
        lo.wrapping_add_unsigned(offset)
    }

    /// Entier `i32` uniforme dans `lo..=hi`.
    pub fn range_i32(&mut self, lo: i32, hi: i32) -> i32 {
        i32::try_from(self.range_i64(i64::from(lo), i64::from(hi)))
            .expect("valeur dans les bornes i32")
    }

    /// `i32` quelconque, avec une forte probabilité de valeurs extrêmes
    /// (0, ±1, bornes, voisins des bornes) : les entrées hostiles.
    pub fn hostile_i32(&mut self) -> i32 {
        const EDGES: [i32; 9] = [
            0,
            1,
            -1,
            i32::MAX,
            i32::MIN,
            i32::MAX - 1,
            i32::MIN + 1,
            1 << 30,
            -(1 << 30),
        ];
        if self.below(4) == 0 {
            EDGES[usize::try_from(self.below(EDGES.len() as u64)).expect("index")]
        } else {
            i32::from_ne_bytes(self.next_u32().to_ne_bytes())
        }
    }

    /// Vrai avec une probabilité 1/2.
    pub fn coin(&mut self) -> bool {
        self.next_u64() & 1 == 1
    }
}

#[cfg(test)]
mod tests {
    use super::Rng;

    #[test]
    fn splitmix64_matches_reference_sequence() {
        // Suite de référence de SplitMix64 pour la graine 1234567
        // (implémentation C de Vigna, splitmix64.c).
        let mut rng = Rng::new(1_234_567);
        assert_eq!(rng.next_u64(), 6_457_827_717_110_365_317);
        assert_eq!(rng.next_u64(), 3_203_168_211_198_807_973);
        assert_eq!(rng.next_u64(), 9_817_491_932_198_370_423);
    }

    #[test]
    fn same_seed_replays_same_sequence() {
        let mut a = Rng::new(42);
        let mut b = Rng::new(42);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        assert_eq!(a.seed(), 42);
    }

    #[test]
    fn ranges_stay_within_bounds() {
        let mut rng = Rng::new(7);
        for _ in 0..1000 {
            let v = rng.range_i32(-5, 5);
            assert!((-5..=5).contains(&v));
            assert!(rng.below(3) < 3);
        }
        // Bornes extrêmes : ni panique ni sortie.
        for _ in 0..100 {
            let _ = rng.range_i64(i64::MIN, i64::MAX);
            let v = rng.range_i32(i32::MIN, i32::MIN);
            assert_eq!(v, i32::MIN);
        }
    }

    #[test]
    fn range_covers_both_ends() {
        let mut rng = Rng::new(9);
        let mut seen = [false; 3];
        for _ in 0..200 {
            seen[usize::try_from(rng.range_i32(0, 2)).unwrap()] = true;
        }
        assert_eq!(seen, [true; 3]);
    }
}
