//! L'automate du verrou : ce que le bureau tient pour vrai du volume.
//!
//! Une seule règle ouvre : une **preuve** (phrase, clé de secours, première
//! protection) partie depuis le dernier verrouillage, et acceptée. Ni un
//! service qui revient, ni un vieux « ouvert », ni une réponse d'avant le
//! verrouillage, ni une fenêtre qui se ferme n'y suffisent.
//!
//! Fonction pure d'un état et d'un événement : la table des transitions est
//! dans `docs/interface-bureau.md`, et les essais la parcourent en entier.

/// Où en est le volume, vu du bureau. Tout sauf [`Phase::Open`] ferme les
/// vues et les programmes des terminaux.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Phase {
    /// Ouvert, ou jamais protégé.
    #[default]
    Open,
    /// Verrouillage demandé, pas encore constaté.
    Asked,
    /// Le service a dit « verrouillé ».
    Locked,
    /// Le service ne répond pas : rien n'est constaté, tout est fermé.
    Silent,
}

/// Ce que le service des clés dit du volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Seen {
    Clear,
    Locked,
    Unlocked,
    Silent,
}

/// Ce qui arrive au verrou.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Event {
    /// L'utilisateur, ou l'hôte, demande le verrouillage.
    Ask,
    /// L'état du service vient d'être relevé.
    Saw(Seen),
    /// Une preuve part au service, au numéro de la génération courante.
    Sent,
    /// La réponse de la preuve partie à la génération `ticket` ; `opened` :
    /// acceptée, et le volume est bien ouvert.
    Answered { ticket: u64, opened: bool },
}

/// Le verrou.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Lock {
    phase: Phase,
    /// Avance à chaque verrouillage, demandé ou constaté.
    generation: u64,
    /// La génération de la preuve en vol.
    proof: Option<u64>,
}

impl Lock {
    pub(crate) const fn phase(self) -> Phase {
        self.phase
    }

    pub(crate) const fn generation(self) -> u64 {
        self.generation
    }

    /// Les vues sont-elles fermées ?
    pub(crate) const fn closed(self) -> bool {
        !matches!(self.phase, Phase::Open)
    }

    const fn close(self, phase: Phase) -> Self {
        Self {
            phase,
            generation: self.generation.saturating_add(1),
            ..self
        }
    }

    /// L'état d'après, et si le service est à verrouiller (de nouveau).
    pub(crate) fn on(self, event: Event) -> (Self, bool) {
        let to = |phase| Self { phase, ..self };
        match (self.phase, event) {
            (_, Event::Ask) => (self.close(Phase::Asked), true),
            (_, Event::Sent) => {
                let proof = Some(self.generation);
                (Self { proof, ..self }, false)
            }
            (phase, Event::Answered { ticket, opened }) => {
                if self.proof != Some(ticket) {
                    return (self, false);
                }
                let phase = if opened && ticket == self.generation {
                    Phase::Open
                } else {
                    phase
                };
                let proof = None;
                (
                    Self {
                        phase,
                        proof,
                        ..self
                    },
                    false,
                )
            }
            // Ouvert : tout ce qui ne dit pas « ouvert » ferme.
            (Phase::Open, Event::Saw(Seen::Clear | Seen::Unlocked)) => (self, false),
            (Phase::Open, Event::Saw(Seen::Locked)) => (self.close(Phase::Locked), false),
            (Phase::Open, Event::Saw(Seen::Silent)) => (self.close(Phase::Silent), false),
            (_, Event::Saw(Seen::Locked)) => (to(Phase::Locked), false),
            // La demande tient tant qu'elle n'est pas constatée.
            (Phase::Asked, Event::Saw(Seen::Silent)) => (self, false),
            (_, Event::Saw(Seen::Silent)) => (to(Phase::Silent), false),
            // Un volume en clair n'a pas de phrase à donner. Pendant une
            // première protection, il ne l'est peut-être déjà plus.
            (_, Event::Saw(Seen::Clear)) if self.proof.is_none() => (to(Phase::Open), false),
            (_, Event::Saw(Seen::Clear)) => (self, false),
            // La preuve en vol l'a peut-être ouvert : sa réponse le dira.
            (_, Event::Saw(Seen::Unlocked)) if self.proof == Some(self.generation) => (self, false),
            // Ouvert sans preuve : le service est reverrouillé.
            (_, Event::Saw(Seen::Unlocked)) => (self.close(Phase::Asked), true),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::collections::HashSet;
    use std::vec::Vec;

    /// La table de `docs/interface-bureau.md`, au caractère près. `+` : la
    /// génération avance ; `!` : le service est reverrouillé.
    const TABLE: [&str; 4] = [
        "| **Ouvert** | Demandé + ! | Constaté + | Ouvert | Ouvert | Indisponible + | Ouvert | Ouvert |",
        "| **Demandé** | Demandé + ! | Constaté | Demandé + ! ¹ | Ouvert ² | Demandé | Ouvert | Demandé |",
        "| **Constaté** | Demandé + ! | Constaté | Demandé + ! ¹ | Ouvert ² | Indisponible | Ouvert | Constaté |",
        "| **Indisponible** | Demandé + ! | Constaté | Demandé + ! ¹ | Ouvert ² | Indisponible | Ouvert | Indisponible |",
    ];

    const PHASES: [(Phase, &str); 4] = [
        (Phase::Open, "Ouvert"),
        (Phase::Asked, "Demandé"),
        (Phase::Locked, "Constaté"),
        (Phase::Silent, "Indisponible"),
    ];

    /// Quatre phases, trois classes de preuve en vol (aucune, de la génération
    /// courante, d'une passée), treize événements : la table fait foi.
    #[test]
    fn every_state_meets_every_event_as_the_table_says() {
        const NOW: u64 = 5;
        let mut played = 0;
        for ((phase, name), row) in PHASES.into_iter().zip(TABLE) {
            let cells: Vec<&str> = row.trim_matches('|').split('|').map(str::trim).collect();
            assert_eq!(cells[0], std::format!("**{name}**"));
            for proof in [None, Some(NOW), Some(NOW - 1)] {
                let lock = Lock {
                    phase,
                    generation: NOW,
                    proof,
                };
                let mut check = |event, column: usize| {
                    let cell = cells[column];
                    // Les deux notes de la table.
                    let kept = (cell.contains('¹') && proof == Some(NOW))
                        || (cell.contains('²') && proof.is_some());
                    let (next, relock) = lock.on(event);
                    let said = PHASES.iter().find(|p| p.0 == next.phase).unwrap().1;
                    let wanted = if kept {
                        name
                    } else {
                        cell.split(' ').next().unwrap()
                    };
                    assert_eq!(said, wanted, "{lock:?} {event:?}");
                    assert_eq!(relock, !kept && cell.contains('!'), "{lock:?} {event:?}");
                    let step = u64::from(!kept && cell.contains('+'));
                    assert_eq!(next.generation, NOW + step, "{lock:?} {event:?}");
                    let answered =
                        matches!(event, Event::Answered { ticket, .. } if proof == Some(ticket));
                    assert_eq!(next.proof, if answered { None } else { proof });
                    played += 1;
                };
                check(Event::Ask, 1);
                check(Event::Saw(Seen::Locked), 2);
                check(Event::Saw(Seen::Unlocked), 3);
                check(Event::Saw(Seen::Clear), 4);
                check(Event::Saw(Seen::Silent), 5);
                for ticket in [NOW - 2, NOW - 1, NOW, NOW + 1] {
                    for opened in [false, true] {
                        let proven = opened && ticket == NOW && proof == Some(NOW);
                        check(
                            Event::Answered { ticket, opened },
                            if proven { 6 } else { 7 },
                        );
                    }
                }
                let (next, relock) = lock.on(Event::Sent);
                assert_eq!((next.proof, relock), (Some(NOW), false));
                assert_eq!((next.phase, next.generation), (phase, NOW));
            }
        }
        assert_eq!(played, 4 * 3 * 13);
        let doc = include_str!("../../../docs/interface-bureau.md");
        for row in TABLE {
            assert!(doc.contains(row), "la documentation ne dit pas : {row}");
        }
    }

    /// Toutes les suites de douze événements au plus, depuis l'état de
    /// départ. **Alphabet**, complet pour l'automate : `Ask`, `Sent`, les
    /// quatre `Saw`, et `Answered`, acceptée ou refusée, de chacune des trois
    /// dernières preuves parties, autant de fois qu'on veut (perdue, doublée,
    /// en retard, dans le désordre).
    ///
    /// **Classes** : deux suites qui mènent au même état, aux mêmes preuves et
    /// aux mêmes écarts de génération n'en font qu'une. Trois preuves
    /// suffisent : l'automate n'en retient qu'une, la dernière ; la réponse
    /// de toute autre ne porte pas son numéro, et l'essai de la table montre
    /// qu'elle ne change rien.
    ///
    /// **Propriété** : on ne rouvre que par une preuve partie après le dernier
    /// verrouillage, ou parce que le service dit le volume sans protection
    /// alors qu'aucune preuve n'est en vol.
    ///
    /// Ce n'est que l'automate pur : ni les suites plus longues, ni le
    /// [`Vault`](crate::vault), le service et la session, que des scénarios
    /// choisis essaient.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "plus de deux minutes ; sur l'hôte ; sous Miri, no_short_sequence_opens_without_a_proof parcourt les suites de quatre événements"
    )]
    fn no_sequence_opens_without_a_proof_sent_since_the_last_lock() {
        explore(12);
    }

    #[test]
    fn no_short_sequence_opens_without_a_proof() {
        explore(4);
    }

    fn explore(events: usize) {
        /// L'automate, et ce qu'un témoin sait sans lui : les preuves parties,
        /// chacune avec « un verrouillage a-t-il eu lieu depuis ? ».
        type Known = (Lock, Vec<(u64, bool)>);
        let mut states: HashSet<Known> = HashSet::from([(Lock::default(), Vec::new())]);
        let mut opened = false;
        for _ in 0..events {
            let mut next = HashSet::new();
            for (lock, sent) in &states {
                let mut events = std::vec![
                    Event::Ask,
                    Event::Sent,
                    Event::Saw(Seen::Clear),
                    Event::Saw(Seen::Locked),
                    Event::Saw(Seen::Unlocked),
                    Event::Saw(Seen::Silent),
                ];
                for (ticket, _) in sent {
                    for opened in [false, true] {
                        let ticket = *ticket;
                        events.push(Event::Answered { ticket, opened });
                    }
                }
                for event in events {
                    let (after, _) = lock.on(event);
                    let mut sent = sent.clone();
                    if after.generation != lock.generation || event == Event::Ask {
                        sent.iter_mut().for_each(|s| s.1 = true);
                    }
                    if event == Event::Ask {
                        assert!(after.closed(), "{lock:?}");
                    }
                    if event == Event::Saw(Seen::Clear) {
                        assert!(after.closed() || !lock.closed() || lock.proof.is_none());
                    } else if lock.closed() && !after.closed() {
                        opened = true;
                        let Event::Answered { ticket, opened } = event else {
                            panic!("{lock:?} ouvert par {event:?}");
                        };
                        assert!(
                            opened && sent.contains(&(ticket, false)),
                            "{lock:?} {event:?}"
                        );
                    }
                    if event == Event::Sent {
                        sent.push((lock.generation, false));
                        // Les trois dernières suffisent au désordre.
                        let extra = sent.len().saturating_sub(3);
                        sent.drain(..extra);
                    }
                    // Seuls les écarts comptent : la génération repart de zéro.
                    let base = sent.iter().map(|s| s.0).chain(after.proof).min();
                    let base = base.unwrap_or(after.generation).min(after.generation);
                    sent.iter_mut().for_each(|s| s.0 = s.0.saturating_sub(base));
                    let after = Lock {
                        generation: after.generation.saturating_sub(base),
                        proof: after.proof.map(|p| p.saturating_sub(base)),
                        ..after
                    };
                    next.insert((after, sent));
                }
            }
            states = next;
        }
        assert!(opened, "une preuve courante ouvre");
    }
}
