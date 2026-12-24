//! Ce que « Moniteur » demande à la machine : une mesure par seconde, et
//! une source simulée et déterministe pour l'hôte, les essais et les
//! captures.
//!
//! Les compteurs (réseau, disque, interruptions, IPC, temps processeur)
//! sont **cumulatifs et croissants** : c'est le moniteur qui en tire des
//! débits. Un compteur qui recule (service relancé) donne un débit nul, pas
//! une valeur énorme. Une mesure qui manque n'est pas inventée : la source
//! ne rend rien.

use alloc::string::String;
use alloc::vec::Vec;

/// Plus grande valeur d'une mesure : un pébioctet (2^50).
const LIMIT: u64 = 1 << 50;
/// Cœurs logiques montrés au plus.
pub const MAX_CORES: usize = 64;
/// Processus montrés au plus.
pub const MAX_PROCESSES: usize = 256;
/// Caractères gardés du nom d'un processus.
pub const MAX_NAME: usize = 32;

/// Un processus, à l'instant d'une mesure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessSample {
    /// Identifiant.
    pub pid: u32,
    /// Nom.
    pub name: String,
    /// Temps processeur cumulé (ns).
    pub cpu_ns: u64,
    /// Mémoire résidente (octets).
    pub resident: u64,
    /// Quota de mémoire utilisé (octets).
    pub quota_used: u64,
    /// Quota de mémoire accordé (octets ; 0 : sans quota).
    pub quota: u64,
    /// Capacités détenues.
    pub caps: u32,
    /// Appels IPC faits, cumulés (`None` : non mesuré).
    pub ipc: Option<u64>,
}

/// Une mesure de la machine entière.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    /// Horloge monotone de la mesure (ms).
    pub at_ms: u64,
    /// Occupation de chaque cœur logique sur l'intervalle (millièmes).
    pub cpu: Vec<u16>,
    /// Mémoire physique totale (octets).
    pub mem_total: u64,
    /// Mémoire du noyau (`None` : non mesurée).
    pub mem_kernel: Option<u64>,
    /// Mémoire des services.
    pub mem_services: u64,
    /// Mémoire des tampons de fichiers (`None` : non mesurée).
    pub mem_buffers: Option<u64>,
    /// Mémoire des pilotes et des tampons DMA.
    pub mem_drivers: u64,
    /// Mémoire libre telle que le noyau la compte (`None` : non mesurée).
    /// Ce n'est pas le total moins les usages ci-dessus.
    pub mem_free: Option<u64>,
    /// Octets reçus par le réseau, cumulés (`None` : non mesuré).
    pub net_rx: Option<u64>,
    /// Octets émis par le réseau, cumulés (`None` : non mesuré).
    pub net_tx: Option<u64>,
    /// Octets lus sur le disque, cumulés (`None` : non mesuré).
    pub disk_read: Option<u64>,
    /// Octets écrits sur le disque, cumulés (`None` : non mesuré).
    pub disk_write: Option<u64>,
    /// Interruptions traitées, cumulées.
    pub irq: u64,
    /// Appels IPC, cumulés.
    pub ipc: u64,
    /// Les processus.
    pub processes: Vec<ProcessSample>,
}

impl Sample {
    /// Ramène la mesure dans ce que le moniteur montre : cœurs et
    /// processus bornés, millièmes à 1000, noms coupés.
    #[must_use]
    pub(crate) fn bounded(mut self) -> Self {
        // Une valeur au-delà d'un pébioctet n'est pas une mesure : elle
        // est ramenée là, pour que les sommes et les moyennes ne débordent
        // jamais.
        let cap = |v: &mut u64| *v = (*v).min(LIMIT);
        for v in [
            &mut self.mem_total,
            &mut self.mem_services,
            &mut self.mem_drivers,
            &mut self.irq,
            &mut self.ipc,
        ] {
            cap(v);
        }
        for v in [
            &mut self.mem_kernel,
            &mut self.mem_buffers,
            &mut self.mem_free,
            &mut self.net_rx,
            &mut self.net_tx,
            &mut self.disk_read,
            &mut self.disk_write,
        ]
        .into_iter()
        .flatten()
        {
            cap(v);
        }
        for p in &mut self.processes {
            for v in [
                &mut p.cpu_ns,
                &mut p.resident,
                &mut p.quota_used,
                &mut p.quota,
            ] {
                cap(v);
            }
            if let Some(v) = &mut p.ipc {
                cap(v);
            }
        }
        self.cpu.truncate(MAX_CORES);
        for c in &mut self.cpu {
            *c = (*c).min(1000);
        }
        self.processes.truncate(MAX_PROCESSES);
        for p in &mut self.processes {
            if p.name.chars().count() > MAX_NAME {
                p.name = p.name.chars().take(MAX_NAME).collect();
            }
            p.name.retain(|c| !c.is_control());
        }
        self
    }
}

/// Une source de mesures (Basalte, Tourmaline et Ardoise, à terme).
pub trait MetricsSource {
    /// La mesure de l'instant `now_ms` (horloge monotone), si une nouvelle
    /// seconde est écoulée depuis la dernière ; sinon `None`. Appelée à
    /// chaque tour du bureau : elle ne bloque pas.
    fn sample(&mut self, now_ms: u64) -> Option<Sample>;

    /// Les mesures passées qu'elle sait redonner, jusqu'à `max`, de la plus
    /// ancienne à la plus récente, à l'ouverture de la fenêtre. Par défaut,
    /// aucune : l'historique se remplit seconde par seconde.
    fn backlog(&mut self, _now_ms: u64, _max: usize) -> Vec<Sample> {
        Vec::new()
    }

    /// Les mesures sont-elles inventées ? Le moniteur le dit dans son bandeau.
    fn simulated(&self) -> bool {
        false
    }
}

/// Entier pseudo-aléatoire déterministe de `(seed, a, b)` (mélange de
/// SplitMix64).
fn hash(seed: u64, a: u64, b: u64) -> u64 {
    let mut x = seed
        .wrapping_add(a.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add(b.wrapping_mul(0xD6E8_FEB8_6659_FD93));
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Bruit de valeurs interpolé : de 0 à 1000, qui change de cap toutes les
/// `period` secondes.
fn smooth(seed: u64, id: u64, t: u64, period: u64) -> i64 {
    let period = period.max(1);
    let (k, f) = (t / period, i64::try_from(t % period).unwrap_or(0));
    let knot = |n: u64| i64::try_from(hash(seed, id, n) % 1001).unwrap_or(0);
    let (a, b) = (knot(k), knot(k.saturating_add(1)));
    let p = i64::try_from(period).unwrap_or(1);
    a + (b - a) * f / p
}

/// Un processus de la machine simulée : nom, poids du processeur, mémoire,
/// quota (Mio), capacités.
struct Spec {
    name: &'static str,
    weight: i64,
    resident_mib: u64,
    quota_mib: u64,
    caps: u32,
}

const SPECS: [Spec; 14] = [
    Spec {
        name: "jaspe-bureau",
        weight: 26,
        resident_mib: 148,
        quota_mib: 256,
        caps: 31,
    },
    Spec {
        name: "quartz-gpu",
        weight: 14,
        resident_mib: 96,
        quota_mib: 192,
        caps: 12,
    },
    Spec {
        name: "ardoised",
        weight: 11,
        resident_mib: 212,
        quota_mib: 320,
        caps: 18,
    },
    Spec {
        name: "reseau",
        weight: 8,
        resident_mib: 74,
        quota_mib: 240,
        caps: 14,
    },
    Spec {
        name: "ext4d",
        weight: 7,
        resident_mib: 58,
        quota_mib: 128,
        caps: 9,
    },
    Spec {
        name: "quartz-nvme",
        weight: 7,
        resident_mib: 41,
        quota_mib: 96,
        caps: 8,
    },
    Spec {
        name: "terminal",
        weight: 9,
        resident_mib: 36,
        quota_mib: 40,
        caps: 7,
    },
    Spec {
        name: "quartz-netd",
        weight: 5,
        resident_mib: 28,
        quota_mib: 64,
        caps: 7,
    },
    Spec {
        name: "reglagesd",
        weight: 2,
        resident_mib: 12,
        quota_mib: 32,
        caps: 5,
    },
    Spec {
        name: "quartz-input",
        weight: 3,
        resident_mib: 9,
        quota_mib: 24,
        caps: 6,
    },
    Spec {
        name: "quartz-xhci",
        weight: 3,
        resident_mib: 22,
        quota_mib: 48,
        caps: 6,
    },
    Spec {
        name: "quartz-partd",
        weight: 1,
        resident_mib: 6,
        quota_mib: 16,
        caps: 4,
    },
    Spec {
        name: "racine",
        weight: 1,
        resident_mib: 5,
        quota_mib: 16,
        caps: 4,
    },
    Spec {
        name: "init",
        weight: 1,
        resident_mib: 4,
        quota_mib: 16,
        caps: 22,
    },
];

/// Cœurs de la machine simulée.
pub const SIM_CORES: usize = 16;
/// Secondes de décalage de l'horloge simulée : l'historique est plein dès
/// l'ouverture, quelle que soit l'horloge de la plateforme.
const SIM_EPOCH: u64 = 100_000;
const MIB: u64 = 1 << 20;

/// Machine simulée, déterministe : la mesure d'une seconde ne dépend que de
/// la graine et de la seconde. Les compteurs cumulatifs en dépendent aussi,
/// la source les accumule d'une seconde à l'autre. Ce qu'elle montre est
/// inventé, et le moniteur le dit.
#[derive(Clone, Debug)]
pub struct SimulatedMetrics {
    seed: u64,
    /// Dernière seconde produite et les cumuls à sa fin.
    last: Option<u64>,
    cum: Cum,
}

#[derive(Clone, Debug, Default)]
struct Cum {
    net_rx: u64,
    net_tx: u64,
    disk_read: u64,
    disk_write: u64,
    irq: u64,
    ipc: u64,
    cpu_ns: [u64; 14],
    ipc_p: [u64; 14],
}

impl SimulatedMetrics {
    /// Source de graine `seed`.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self {
            seed,
            last: None,
            cum: Cum {
                net_rx: 0,
                net_tx: 0,
                disk_read: 0,
                disk_write: 0,
                irq: 0,
                ipc: 0,
                cpu_ns: [0; 14],
                ipc_p: [0; 14],
            },
        }
    }

    /// La mesure de la seconde `t` de l'horloge simulée ; les cumuls
    /// avancent d'une seconde.
    fn produce(&mut self, t: u64) -> Sample {
        let s = self.seed;
        let v = |id: u64, period: u64| smooth(s, id, t, period);
        // Cœurs : un fond propre à chacun, une dérive lente, du jitter, et
        // parfois une rafale.
        let cpu: Vec<u16> = (0..SIM_CORES as u64)
            .map(|c| {
                let base = 60 + i64::try_from(c * 37 % 90).unwrap_or(0);
                let burst = if v(c + 200, 41) > 780 { 260 } else { 0 };
                let load = base + v(c, 17) * 5 / 10 + v(c + 100, 5) * 2 / 10 + burst;
                u16::try_from(load.clamp(0, 1000)).unwrap_or(1000)
            })
            .collect();
        let busy: i64 = cpu.iter().map(|c| i64::from(*c)).sum();
        // Mémoire : noyau presque fixe, services qui respirent, tampons en
        // dents de scie, pilotes fixes.
        let mem_total = 15_872 * MIB;
        // Triangle : les tampons montent puis redescendent, sans saut.
        let phase = i64::try_from(t % 840).unwrap_or(0);
        let saw = if phase < 420 { phase } else { 840 - phase };
        let mem = |mib: i64| u64::try_from(mib).unwrap_or(0) * MIB;
        let kernel = mem(310 + v(300, 90) / 60);
        let services = mem(900 + v(301, 120) * 6 / 10);
        let buffers = mem(300 + saw * 2400 / 420);
        let drivers = mem(420 + v(302, 200) / 100);
        // Débits de la seconde.
        let rx = u64::try_from(80_000 + v(310, 23) * 1_500 + v(311, 7) * 200).unwrap_or(0);
        let tx = u64::try_from(20_000 + v(312, 29) * 400 + v(313, 5) * 60).unwrap_or(0);
        let rd = u64::try_from(if v(314, 31) > 640 {
            v(315, 8) * 30_000
        } else {
            v(315, 3) * 600
        })
        .unwrap_or(0);
        let wr = u64::try_from(if v(316, 47) > 700 {
            v(317, 9) * 18_000
        } else {
            v(317, 4) * 300
        })
        .unwrap_or(0);
        let irq = u64::try_from(2_800 + v(318, 7) * 3 + busy / 6).unwrap_or(0);
        let ipc = u64::try_from(18_000 + v(319, 11) * 24 + busy * 3).unwrap_or(0);
        self.cum.net_rx = self.cum.net_rx.saturating_add(rx);
        self.cum.net_tx = self.cum.net_tx.saturating_add(tx);
        self.cum.disk_read = self.cum.disk_read.saturating_add(rd);
        self.cum.disk_write = self.cum.disk_write.saturating_add(wr);
        self.cum.irq = self.cum.irq.saturating_add(irq);
        self.cum.ipc = self.cum.ipc.saturating_add(ipc);
        // Processus : le temps occupé de la seconde se répartit selon des
        // poids qui bougent.
        let shares: Vec<i64> = SPECS
            .iter()
            .enumerate()
            .map(|(i, p)| p.weight * (350 + v(400 + i as u64, 13 + i as u64)))
            .collect();
        let total: i64 = shares.iter().sum::<i64>().max(1);
        // Temps occupé de la machine pendant la seconde, en ns de cœur.
        let busy_ns = busy * 1_000_000;
        let processes = SPECS
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mine = busy_ns * shares.get(i).copied().unwrap_or(0) / total;
                let calls = u64::try_from(p.weight * (200 + v(500 + i as u64, 7)) / 4).unwrap_or(0);
                if let Some(c) = self.cum.cpu_ns.get_mut(i) {
                    *c = c.saturating_add(u64::try_from(mine).unwrap_or(0));
                }
                if let Some(c) = self.cum.ipc_p.get_mut(i) {
                    *c = c.saturating_add(calls);
                }
                let wobble = u64::try_from(v(600 + i as u64, 29) / 40).unwrap_or(0);
                let resident = (p.resident_mib * MIB).saturating_add(wobble * MIB / 4);
                // Le terminal frôle son quota ; les autres en gardent.
                let used = if p.name == "terminal" {
                    p.quota_mib * MIB * 88 / 100 + wobble * MIB / 16
                } else {
                    resident.saturating_add(resident / 8)
                };
                ProcessSample {
                    pid: u32::try_from(i + 1).unwrap_or(0),
                    name: String::from(p.name),
                    cpu_ns: self.cum.cpu_ns.get(i).copied().unwrap_or(0),
                    resident,
                    quota_used: used.min(p.quota_mib * MIB),
                    quota: p.quota_mib * MIB,
                    caps: p.caps + u32::try_from(v(700 + i as u64, 61) / 400).unwrap_or(0),
                    ipc: Some(self.cum.ipc_p.get(i).copied().unwrap_or(0)),
                }
            })
            .collect();
        self.last = Some(t);
        Sample {
            at_ms: t.saturating_mul(1000),
            cpu,
            mem_total,
            mem_kernel: Some(kernel),
            mem_services: services,
            mem_buffers: Some(buffers),
            mem_drivers: drivers,
            mem_free: Some(mem_total.saturating_sub(kernel + services + buffers + drivers)),
            net_rx: Some(self.cum.net_rx),
            net_tx: Some(self.cum.net_tx),
            disk_read: Some(self.cum.disk_read),
            disk_write: Some(self.cum.disk_write),
            irq: self.cum.irq,
            ipc: self.cum.ipc,
            processes,
        }
    }
}

impl MetricsSource for SimulatedMetrics {
    fn sample(&mut self, now_ms: u64) -> Option<Sample> {
        let t = (now_ms / 1000).saturating_add(SIM_EPOCH);
        if self.last.is_some_and(|l| l >= t) {
            return None;
        }
        Some(self.produce(t))
    }

    fn backlog(&mut self, now_ms: u64, max: usize) -> Vec<Sample> {
        let now = (now_ms / 1000).saturating_add(SIM_EPOCH);
        let max = u64::try_from(max).unwrap_or(0).min(now);
        // Seulement avant la première mesure : le passé ne se rejoue pas.
        if self.last.is_some() {
            return Vec::new();
        }
        (now - max..now).map(|t| self.produce(t)).collect()
    }

    fn simulated(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_simulation_is_deterministic_and_counters_only_grow() {
        let (mut a, mut b) = (SimulatedMetrics::new(7), SimulatedMetrics::new(7));
        let mut prev: Option<Sample> = None;
        // Trois cents secondes sur l'hôte ; vingt sous Miri, qui interprète
        // chaque mesure en dixièmes de seconde.
        let seconds = if cfg!(miri) { 20 } else { 300 };
        for s in 0..seconds {
            let (x, y) = (a.sample(s * 1000).unwrap(), b.sample(s * 1000).unwrap());
            assert_eq!(x, y);
            if let Some(p) = &prev {
                assert!(x.net_rx >= p.net_rx && x.disk_write >= p.disk_write && x.ipc >= p.ipc);
                assert!(
                    x.processes
                        .iter()
                        .zip(&p.processes)
                        .all(|(n, o)| n.cpu_ns >= o.cpu_ns)
                );
            }
            assert_eq!(x.cpu.len(), SIM_CORES);
            assert!(x.cpu.iter().all(|c| *c <= 1000));
            let used =
                x.mem_kernel.unwrap() + x.mem_services + x.mem_buffers.unwrap() + x.mem_drivers;
            assert!(used < x.mem_total);
            assert!(x.processes.iter().all(|p| p.quota_used <= p.quota));
            prev = Some(x);
        }
        assert_ne!(
            SimulatedMetrics::new(1).sample(0),
            SimulatedMetrics::new(2).sample(0)
        );
    }

    #[test]
    fn a_second_is_sampled_once_and_the_backlog_comes_first() {
        let mut s = SimulatedMetrics::new(3);
        // Une heure sur l'hôte ; deux minutes sous Miri.
        let n = if cfg!(miri) { 120 } else { 3600 };
        let past = s.backlog(5_000, n);
        assert_eq!(past.len(), n);
        assert!(past.windows(2).all(|w| w[0].at_ms + 1000 == w[1].at_ms));
        let first = s.sample(5_000).unwrap();
        assert_eq!(first.at_ms, past[n - 1].at_ms + 1000);
        assert!(s.sample(5_400).is_none(), "même seconde : rien");
        assert!(s.sample(6_000).is_some());
        assert!(s.backlog(9_000, 10).is_empty(), "le passé ne se rejoue pas");
        assert!(s.simulated());
    }

    #[test]
    fn a_hostile_sample_is_bounded() {
        let big = Sample {
            cpu: alloc::vec![5000; 500],
            processes: (0..600)
                .map(|i| ProcessSample {
                    pid: i,
                    name: String::from("é\u{7}").repeat(100),
                    cpu_ns: 0,
                    resident: 0,
                    quota_used: 0,
                    quota: 0,
                    caps: 0,
                    ipc: Some(0),
                })
                .collect(),
            ..Sample::default()
        }
        .bounded();
        assert_eq!(big.cpu.len(), MAX_CORES);
        assert!(big.cpu.iter().all(|c| *c == 1000));
        assert_eq!(big.processes.len(), MAX_PROCESSES);
        assert!(
            big.processes
                .iter()
                .all(|p| p.name.chars().count() <= MAX_NAME && !p.name.contains('\u{7}'))
        );
    }
}
