//! L'historique de « Moniteur » : des tampons circulaires bornés, une case
//! par seconde sur cinq minutes, une case par dix secondes sur une heure ;
//! pour chaque processus, ses cinq dernières minutes.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use jaspe_charts::Ring;

use super::source::{MAX_PROCESSES, ProcessSample, Sample};

/// Cases d'une seconde gardées (cinq minutes).
pub const FINE: usize = 300;
/// Cases de dix secondes gardées (une heure).
pub const COARSE: usize = 360;
/// Secondes que résume une case de [`COARSE`].
pub const COARSE_SECONDS: usize = 10;

/// Durée d'un historique à l'écran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    /// 60 secondes, à la seconde.
    Minute,
    /// 5 minutes, à la seconde.
    Five,
    /// 1 heure, à dix secondes.
    Hour,
}

impl Range {
    /// Les trois durées, de la plus courte à la plus longue.
    pub const ALL: [Self; 3] = [Self::Minute, Self::Five, Self::Hour];

    /// Cases montrées.
    #[must_use]
    pub const fn slots(self) -> usize {
        match self {
            Self::Minute => 60,
            Self::Five => FINE,
            Self::Hour => COARSE,
        }
    }

    /// Nom court.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Minute => "60 s",
            Self::Five => "5 min",
            Self::Hour => "1 h",
        }
    }

    /// Graduations du temps : `(case, texte)`.
    #[must_use]
    pub const fn labels(self) -> &'static [(usize, &'static str)] {
        match self {
            Self::Minute => &[
                (0, "-60 s"),
                (15, "-45 s"),
                (30, "-30 s"),
                (45, "-15 s"),
                (59, "0"),
            ],
            Self::Five => &[
                (0, "-5 min"),
                (60, "-4 min"),
                (120, "-3 min"),
                (180, "-2 min"),
                (240, "-1 min"),
                (299, "0"),
            ],
            Self::Hour => &[
                (0, "-1 h"),
                (90, "-45 min"),
                (180, "-30 min"),
                (270, "-15 min"),
                (359, "0"),
            ],
        }
    }

    /// La durée d'après (la dernière reste), d'avant.
    #[must_use]
    pub fn step(self, forward: bool) -> Self {
        let i = Self::ALL.iter().position(|r| *r == self).unwrap_or(0);
        let j = if forward {
            (i + 1).min(2)
        } else {
            i.saturating_sub(1)
        };
        Self::ALL.get(j).copied().unwrap_or(self)
    }
}

/// Ce que la machine faisait pendant une seconde (ou en moyenne pendant
/// dix).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tick {
    /// Occupation de chaque cœur (millièmes).
    pub cores: Vec<u16>,
    /// Occupation moyenne (millièmes).
    pub total: i64,
    /// Mémoire par usage : noyau, services, tampons, pilotes (octets).
    pub mem: [i64; 4],
    /// Mémoire totale.
    pub mem_total: i64,
    /// Octets reçus par seconde.
    pub rx: i64,
    /// Octets émis par seconde.
    pub tx: i64,
    /// Octets lus par seconde.
    pub read: i64,
    /// Octets écrits par seconde.
    pub write: i64,
    /// Interruptions par seconde.
    pub irq: i64,
    /// Appels IPC par seconde.
    pub ipc: i64,
}

impl Tick {
    /// Moyenne de `ticks` (vide : rien).
    fn mean(ticks: &[Self]) -> Option<Self> {
        let n = i64::try_from(ticks.len()).ok().filter(|n| *n > 0)?;
        let cores = ticks.iter().map(|t| t.cores.len()).max().unwrap_or(0);
        let avg = |f: &dyn Fn(&Self) -> i64| ticks.iter().map(f).sum::<i64>() / n;
        Some(Self {
            cores: (0..cores)
                .map(|c| {
                    let sum: i64 = ticks
                        .iter()
                        .map(|t| i64::from(t.cores.get(c).copied().unwrap_or(0)))
                        .sum();
                    u16::try_from(sum / n).unwrap_or(1000)
                })
                .collect(),
            total: avg(&|t| t.total),
            mem: [
                avg(&|t| t.mem[0]),
                avg(&|t| t.mem[1]),
                avg(&|t| t.mem[2]),
                avg(&|t| t.mem[3]),
            ],
            mem_total: avg(&|t| t.mem_total),
            rx: avg(&|t| t.rx),
            tx: avg(&|t| t.tx),
            read: avg(&|t| t.read),
            write: avg(&|t| t.write),
            irq: avg(&|t| t.irq),
            ipc: avg(&|t| t.ipc),
        })
    }
}

/// L'historique d'un processus (ses cinq dernières minutes) et son dernier
/// état.
#[derive(Clone, Debug)]
pub struct ProcHist {
    /// Nom.
    pub name: String,
    /// Dernière mesure.
    pub last: ProcessSample,
    /// Temps processeur par seconde, en millièmes de la machine.
    pub cpu: Ring<i64>,
    /// Mémoire résidente (octets).
    pub resident: Ring<i64>,
    /// Appels IPC par seconde.
    pub ipc: Ring<i64>,
    /// Quota utilisé (octets).
    pub quota: Ring<i64>,
}

/// Tout ce que le moniteur a retenu.
#[derive(Debug)]
pub struct History {
    prev: Option<Sample>,
    fine: Ring<Tick>,
    coarse: Ring<Tick>,
    pending: Vec<Tick>,
    procs: BTreeMap<u32, ProcHist>,
    /// Processus de la dernière mesure, dans son ordre.
    alive: Vec<u32>,
    cores: usize,
    seen: u64,
}

/// Ce que la dernière mesure mesure, hors des séries (qui comptent zéro pour
/// ce qui manque).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Measured {
    /// La mémoire du noyau.
    pub kernel: bool,
    /// Celle des tampons de fichiers.
    pub buffers: bool,
    /// La mémoire libre (octets).
    pub free: Option<i64>,
    /// Les compteurs du réseau.
    pub net: bool,
    /// Ceux du disque.
    pub disk: bool,
}

fn rate(now: u64, before: u64, dt_ms: u64) -> i64 {
    // Un compteur qui recule (service relancé) ne donne pas de débit.
    let d = now.saturating_sub(before);
    // Au plus un pébioctet par seconde : les moyennes ne débordent pas.
    i64::try_from(d.saturating_mul(1000) / dt_ms.max(1))
        .unwrap_or(i64::MAX)
        .min(1 << 50)
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

impl History {
    /// Historique vide.
    #[must_use]
    pub fn new() -> Self {
        Self {
            prev: None,
            fine: Ring::new(FINE),
            coarse: Ring::new(COARSE),
            pending: Vec::new(),
            procs: BTreeMap::new(),
            alive: Vec::new(),
            cores: 0,
            seen: 0,
        }
    }

    /// Mesures reçues depuis le début.
    #[cfg(test)]
    #[must_use]
    pub const fn seen(&self) -> u64 {
        self.seen
    }

    /// Cœurs vus à la dernière mesure.
    #[must_use]
    pub const fn cores(&self) -> usize {
        self.cores
    }

    /// Retient une mesure (la première ne donne que des compteurs de
    /// départ : il faut deux mesures pour un débit).
    pub fn push(&mut self, sample: Sample) {
        let sample = sample.bounded();
        self.seen = self.seen.saturating_add(1);
        self.cores = sample.cpu.len();
        let used = |s: &Sample| {
            [
                s.mem_kernel.unwrap_or(0),
                s.mem_services,
                s.mem_buffers.unwrap_or(0),
                s.mem_drivers,
            ]
            .map(|v| i64::try_from(v).unwrap_or(i64::MAX))
        };
        let (dt, tick) = match &self.prev {
            Some(prev) => {
                let dt = sample.at_ms.saturating_sub(prev.at_ms).max(1);
                let cores: Vec<u16> = sample.cpu.clone();
                let total = if cores.is_empty() {
                    0
                } else {
                    cores.iter().map(|c| i64::from(*c)).sum::<i64>()
                        / i64::try_from(cores.len()).unwrap_or(1)
                };
                (
                    dt,
                    Some(Tick {
                        cores,
                        total,
                        mem: used(&sample),
                        mem_total: i64::try_from(sample.mem_total).unwrap_or(i64::MAX),
                        rx: rate(sample.net_rx.unwrap_or(0), prev.net_rx.unwrap_or(0), dt),
                        tx: rate(sample.net_tx.unwrap_or(0), prev.net_tx.unwrap_or(0), dt),
                        read: rate(
                            sample.disk_read.unwrap_or(0),
                            prev.disk_read.unwrap_or(0),
                            dt,
                        ),
                        write: rate(
                            sample.disk_write.unwrap_or(0),
                            prev.disk_write.unwrap_or(0),
                            dt,
                        ),
                        irq: rate(sample.irq, prev.irq, dt),
                        ipc: rate(sample.ipc, prev.ipc, dt),
                    }),
                )
            }
            None => (1000, None),
        };
        self.push_procs(&sample, dt);
        if let Some(tick) = tick {
            self.pending.push(tick.clone());
            self.fine.push(tick);
            if self.pending.len() >= super::history::COARSE_SECONDS {
                if let Some(mean) = Tick::mean(&self.pending) {
                    self.coarse.push(mean);
                }
                self.pending.clear();
            }
        }
        self.prev = Some(sample);
    }

    fn push_procs(&mut self, sample: &Sample, dt_ms: u64) {
        let cores = u64::try_from(sample.cpu.len().max(1)).unwrap_or(1);
        let before = self.prev.as_ref().map(|p| &p.processes);
        self.alive = sample.processes.iter().map(|p| p.pid).collect();
        let alive = &self.alive;
        self.procs.retain(|pid, _| alive.contains(pid));
        for p in &sample.processes {
            let old = before.and_then(|b| b.iter().find(|o| o.pid == p.pid));
            // Temps processeur de l'intervalle, en millièmes de la machine.
            let cpu = old.map_or(0, |o| {
                let ns = p.cpu_ns.saturating_sub(o.cpu_ns);
                let capacity = dt_ms.saturating_mul(1_000_000).saturating_mul(cores);
                i64::try_from(ns.saturating_mul(1000) / capacity.max(1))
                    .unwrap_or(0)
                    .min(1000)
            });
            let ipc = old.map_or(0, |o| rate(p.ipc.unwrap_or(0), o.ipc.unwrap_or(0), dt_ms));
            if self.procs.len() >= MAX_PROCESSES && !self.procs.contains_key(&p.pid) {
                continue;
            }
            let h = self.procs.entry(p.pid).or_insert_with(|| ProcHist {
                name: p.name.clone(),
                last: p.clone(),
                cpu: Ring::new(FINE),
                resident: Ring::new(FINE),
                ipc: Ring::new(FINE),
                quota: Ring::new(FINE),
            });
            h.name.clone_from(&p.name);
            h.last = p.clone();
            if old.is_some() {
                h.cpu.push(cpu);
                h.ipc.push(ipc);
            }
            h.resident
                .push(i64::try_from(p.resident).unwrap_or(i64::MAX));
            h.quota
                .push(i64::try_from(p.quota_used).unwrap_or(i64::MAX));
        }
    }

    /// La série `f` sur la durée `range`, de la plus ancienne à la plus
    /// récente.
    #[must_use]
    pub fn series(&self, range: Range, f: impl Fn(&Tick) -> i64) -> Vec<i64> {
        let ring = if range == Range::Hour {
            &self.coarse
        } else {
            &self.fine
        };
        ring.recent(range.slots()).map(f).collect()
    }

    /// L'occupation du cœur `core` sur la durée `range`.
    #[must_use]
    pub fn core(&self, range: Range, core: usize) -> Vec<i64> {
        self.series(range, |t| {
            i64::from(t.cores.get(core).copied().unwrap_or(0))
        })
    }

    /// La dernière seconde.
    #[must_use]
    pub fn now(&self) -> Option<&Tick> {
        self.fine.last()
    }

    /// Plus grande valeur de `f` sur `range`.
    #[must_use]
    pub fn peak(&self, range: Range, f: impl Fn(&Tick) -> i64) -> i64 {
        self.series(range, f).into_iter().max().unwrap_or(0)
    }

    /// Moyenne de `f` sur `range`.
    #[must_use]
    pub fn mean(&self, range: Range, f: impl Fn(&Tick) -> i64) -> i64 {
        let s = self.series(range, f);
        let n = i64::try_from(s.len()).unwrap_or(1).max(1);
        s.iter().sum::<i64>() / n
    }

    /// Ce que la dernière mesure mesure.
    #[must_use]
    pub fn measured(&self) -> Measured {
        self.prev
            .as_ref()
            .map_or_else(Measured::default, |s| Measured {
                kernel: s.mem_kernel.is_some(),
                buffers: s.mem_buffers.is_some(),
                free: s.mem_free.map(|v| i64::try_from(v).unwrap_or(i64::MAX)),
                net: s.net_rx.is_some() && s.net_tx.is_some(),
                disk: s.disk_read.is_some() && s.disk_write.is_some(),
            })
    }

    /// Les processus de la dernière mesure, dans l'ordre de la source.
    pub fn processes(&self) -> impl Iterator<Item = &ProcHist> {
        self.alive.iter().filter_map(|pid| self.procs.get(pid))
    }

    /// Un processus.
    #[must_use]
    pub fn process(&self, pid: u32) -> Option<&ProcHist> {
        self.procs.get(&pid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::source::{MetricsSource, SimulatedMetrics};

    fn counters(at_s: u64, rx: u64) -> Sample {
        Sample {
            at_ms: at_s * 1000,
            cpu: alloc::vec![500, 1000],
            mem_total: 1000,
            net_rx: Some(rx),
            ..Sample::default()
        }
    }

    #[test]
    fn rates_come_from_two_samples_and_a_reset_is_not_a_spike() {
        let mut h = History::new();
        h.push(counters(1, 1_000));
        assert!(h.now().is_none(), "un seul point : pas de débit");
        h.push(counters(2, 3_000));
        h.push(counters(4, 7_000));
        assert_eq!(h.series(Range::Minute, |t| t.rx), [2_000, 2_000]);
        h.push(counters(5, 10)); // service relancé : le compteur recule
        assert_eq!(h.now().map(|t| t.rx), Some(0));
        assert_eq!(h.now().map(|t| t.total), Some(750));
        assert_eq!(h.cores(), 2);
    }

    #[test]
    fn the_hour_keeps_one_point_per_ten_seconds_and_everything_is_bounded() {
        // Sur l'hôte : une heure pleine, puis trois heures de plus pour faire
        // tourner les anneaux. Sous Miri, qui vérifie la mémoire et non la
        // durée (chaque mesure est coûteuse à interpréter), cent trente
        // secondes suffisent à fermer treize points de dix secondes.
        let (first, rounds, per_round) = if cfg!(miri) {
            (131_usize, 1, 40)
        } else {
            (3601, 3, 4000)
        };
        let mut h = History::new();
        let mut s = SimulatedMetrics::new(1);
        for sample in s.backlog(0, first) {
            h.push(sample);
        }
        assert_eq!(h.seen(), first as u64);
        let coarse = ((first - 1) / COARSE_SECONDS).min(COARSE);
        assert_eq!(h.series(Range::Hour, |t| t.total).len(), coarse);
        assert_eq!(
            h.series(Range::Five, |t| t.total).len(),
            (first - 1).min(FINE)
        );
        assert_eq!(h.series(Range::Minute, |t| t.total).len(), 60);
        for _ in 0..rounds {
            for sample in (0..per_round).filter_map(|i| s.sample(i * 1000)) {
                h.push(sample);
            }
        }
        assert!(h.series(Range::Hour, |t| t.total).len() <= COARSE);
        if !cfg!(miri) {
            assert_eq!(h.series(Range::Hour, |t| t.total).len(), COARSE);
        }
        assert!(h.processes().count() <= MAX_PROCESSES);
        assert!(h.peak(Range::Five, |t| t.total) <= 1000);
        assert!(h.mean(Range::Minute, |t| t.total) > 0);
    }

    #[test]
    fn processes_that_end_are_forgotten_and_cpu_is_a_share_of_the_machine() {
        let mut h = History::new();
        let p = |pid: u32, ns: u64| ProcessSample {
            pid,
            name: String::from("x"),
            cpu_ns: ns,
            resident: 1,
            quota_used: 1,
            quota: 2,
            caps: 3,
            ipc: Some(10 * ns / 1_000_000),
        };
        let mut a = counters(1, 0);
        a.processes = alloc::vec![p(1, 0), p(2, 0)];
        let mut b = counters(2, 0);
        // Deux cœurs, une seconde : 1 s de temps processeur = 500 ‰.
        b.processes = alloc::vec![p(1, 1_000_000_000), p(2, 0)];
        let mut c = counters(3, 0);
        c.processes = alloc::vec![p(1, 1_000_000_000)];
        h.push(a);
        h.push(b);
        assert_eq!(h.process(1).and_then(|p| p.cpu.last()).copied(), Some(500));
        assert_eq!(h.processes().count(), 2);
        h.push(c);
        assert!(h.process(2).is_none());
        assert_eq!(h.processes().count(), 1);
    }

    #[test]
    fn ranges_step_and_stop_at_the_ends() {
        assert_eq!(Range::Minute.step(false), Range::Minute);
        assert_eq!(Range::Minute.step(true), Range::Five);
        assert_eq!(Range::Hour.step(true), Range::Hour);
        for r in Range::ALL {
            assert!(r.labels().iter().all(|(slot, _)| *slot < r.slots()));
            assert_eq!(r.labels().first().map(|l| l.0), Some(0));
        }
    }
}
