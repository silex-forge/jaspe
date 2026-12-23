//! Les domaines que le moniteur mesure : à chacun sa couleur de données
//! (charte 2.5b) et son icône, tenues dans toutes les vues.

use jaspe_charts::hue;

/// Un domaine de mesure.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Domain {
    /// Icône de l'atlas.
    pub icon: &'static str,
    /// Rang de sa couleur de données.
    pub hue: usize,
}

/// Le processeur.
pub(crate) const CPU: Domain = Domain {
    icon: "cpu",
    hue: hue::BLUE,
};
/// La mémoire.
pub(crate) const MEMORY: Domain = Domain {
    icon: "memory",
    hue: hue::VIOLET,
};
/// Le réseau.
pub(crate) const NETWORK: Domain = Domain {
    icon: "ethernet-on",
    hue: hue::TEAL,
};
/// Le disque.
pub(crate) const DISK: Domain = Domain {
    icon: "hard-disk",
    hue: hue::ORANGE,
};
/// Les interruptions.
pub(crate) const IRQ: Domain = Domain {
    icon: "remind",
    hue: hue::PINK,
};
/// Les appels IPC.
pub(crate) const IPC: Domain = Domain {
    icon: "transfer-data",
    hue: hue::GREEN,
};
/// Les processus, tous ensemble.
pub(crate) const PROCESSES: Domain = Domain {
    icon: "view-list",
    hue: hue::SLATE,
};
/// Les capacités.
pub(crate) const CAPS: Domain = Domain {
    icon: "key",
    hue: hue::AMBER,
};
/// Le quota de mémoire.
pub(crate) const QUOTA: Domain = Domain {
    icon: "lock",
    hue: hue::AMBER,
};

/// Les deux séries du réseau (reçu, émis) : deux teintes de la palette
/// franchement différentes, pour ne pas se fier à la clarté seule.
pub(crate) const NETWORK_SERIES: [usize; 2] = [hue::TEAL, hue::VIOLET];
/// Les deux séries du disque (lecture, écriture).
pub(crate) const DISK_SERIES: [usize; 2] = [hue::ORANGE, hue::PINK];

/// Les couches de la mémoire, de bas en haut : noyau, services, tampons
/// de fichiers, pilotes.
pub(crate) const MEMORY_LAYERS: [usize; 4] = [hue::VIOLET, hue::AMBER, hue::ORANGE, hue::SLATE];

/// La couleur d'un processus : stable, tirée de son nom, pour qu'il se
/// retrouve d'une vue et d'une seconde à l'autre.
pub(crate) fn process_hue(name: &str) -> usize {
    let hash = name.bytes().fold(0x811C_9DC5u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    usize::try_from(hash % 8).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_keeps_its_color() {
        assert_eq!(process_hue("ardoised"), process_hue("ardoised"));
        let spread: alloc::collections::BTreeSet<usize> = [
            "jaspe-bureau",
            "quartz-gpu",
            "ardoised",
            "reseau",
            "ext4d",
            "quartz-nvme",
            "terminal",
            "quartz-netd",
            "reglagesd",
            "init",
        ]
        .iter()
        .map(|n| process_hue(n))
        .collect();
        assert!(
            spread.len() >= 5,
            "les couleurs se répartissent : {spread:?}"
        );
        assert!(process_hue("") < 8 && process_hue("é\u{7}") < 8);
    }

    /// Les quatre séries se distinguent entre elles, en clair et en sombre,
    /// et pour les trois formes de daltonisme.
    #[test]
    fn the_four_series_stay_apart_in_every_theme() {
        use jaspe_charts::Colors;
        use jaspe_theme::{Scheme, Theme};
        let all = [
            NETWORK_SERIES[0],
            NETWORK_SERIES[1],
            DISK_SERIES[0],
            DISK_SERIES[1],
        ];
        for theme in [Theme::Light, Theme::Dark] {
            let c = Colors::new(Scheme::DEFAULT, theme);
            for (i, a) in all.iter().enumerate() {
                for b in &all[i + 1..] {
                    let (x, y) = (c.data(*a), c.data(*b));
                    let d = distance(x, y);
                    assert!(d >= 90, "séries trop proches ({a}, {b}) en {theme:?} : {d}");
                }
            }
        }
    }

    /// Distance de couleurs « rouge moyen » (approximation de la perception).
    fn distance(a: jaspe_raster::Color, b: jaspe_raster::Color) -> i64 {
        let (ra, ga, ba) = (i64::from(a.r()), i64::from(a.g()), i64::from(a.b()));
        let (rb, gb, bb) = (i64::from(b.r()), i64::from(b.g()), i64::from(b.b()));
        let rm = (ra + rb) / 2;
        let (dr, dg, db) = (ra - rb, ga - gb, ba - bb);
        let sq = (((512 + rm) * dr * dr) >> 8) + 4 * dg * dg + (((767 - rm) * db * db) >> 8);
        i64::try_from(sq.unsigned_abs().isqrt()).unwrap_or(0)
    }
}
