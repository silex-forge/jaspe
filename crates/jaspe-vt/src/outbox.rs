//! Ce que le terminal produit vers l'extérieur : événements pour l'interface
//! et octets de réponse à renvoyer à l'application.

use alloc::string::String;
use alloc::vec::Vec;

use crate::modes::Modes;

/// Événement du terminal pour son hôte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TermEvent {
    /// Le programme change le titre (OSC 0 ou 2).
    Title(String),
    /// Sonnerie (BEL).
    Bell,
    /// Un mode qui change ce que l'hôte doit envoyer ou afficher (souris,
    /// collage encadré, focus, touches application, écran alternatif) a changé.
    ModeChanged(Modes),
    /// OSC 52 : l'application demande à écrire dans le presse-papiers.
    SetClipboard(String),
}

/// File des événements et des réponses au programme, bornée : au plus un
/// événement de chaque sorte (le dernier : seul l'état final compte), et
/// [`Outbox::MAX_RESPONSES`] octets de réponses.
#[derive(Debug, Default)]
pub struct Outbox {
    events: Vec<TermEvent>,
    responses: Vec<u8>,
}

impl Outbox {
    /// Réponses en attente au plus : un programme qui demande sans rien
    /// lire n'obtient pas plus.
    pub const MAX_RESPONSES: usize = 64 << 10;

    /// Range un événement ; celui de la même sorte qui attendait part,
    /// effacé de la mémoire.
    pub fn event(&mut self, ev: TermEvent) {
        let kind = core::mem::discriminant(&ev);
        let same = |e: &TermEvent| core::mem::discriminant(e) == kind;
        if let Some(at) = self.events.iter().position(same) {
            wipe_event(self.events.remove(at));
        }
        self.events.push(ev);
    }

    /// Range des octets à renvoyer au programme ; une réponse qui ne tient
    /// plus est perdue en entier, jamais coupée.
    pub fn respond(&mut self, bytes: &[u8]) {
        if self.responses.len().saturating_add(bytes.len()) <= Self::MAX_RESPONSES {
            self.responses.extend_from_slice(bytes);
        }
    }

    /// Rend et vide les événements.
    pub fn drain_events(&mut self) -> Vec<TermEvent> {
        core::mem::take(&mut self.events)
    }

    /// Oublie ce qui attend ; les textes sont effacés de la mémoire.
    pub fn forget(&mut self) {
        self.events.drain(..).for_each(wipe_event);
        jaspe_wipe::wipe(&mut self.responses);
    }

    /// Rend et vide les réponses.
    pub fn drain_responses(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.responses)
    }
}

/// Efface le texte qu'un événement porte.
fn wipe_event(event: TermEvent) {
    if let TermEvent::Title(text) | TermEvent::SetClipboard(text) = event {
        jaspe_wipe::wipe(&mut text.into_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_waits_is_bounded_and_the_last_wins() {
        let mut o = Outbox::default();
        for i in 0..1000 {
            o.event(TermEvent::Title(format!("{i}")));
            o.event(TermEvent::Bell);
            o.event(TermEvent::SetClipboard(format!("c{i}")));
            o.respond(&[b'x'; 100]);
        }
        assert_eq!(
            o.drain_events(),
            vec![
                TermEvent::Title("999".into()),
                TermEvent::Bell,
                TermEvent::SetClipboard("c999".into()),
            ]
        );
        assert_eq!(o.drain_responses().len(), 65_500, "réponses entières");
    }

    #[test]
    fn events_and_responses_are_drained_in_order_and_once() {
        let mut o = Outbox::default();
        o.event(TermEvent::Bell);
        o.event(TermEvent::Title("t".into()));
        o.respond(b"\x1b[0n");
        o.respond(b"x");
        assert_eq!(
            o.drain_events(),
            vec![TermEvent::Bell, TermEvent::Title("t".into())]
        );
        assert!(o.drain_events().is_empty());
        assert_eq!(o.drain_responses(), b"\x1b[0nx".to_vec());
        assert!(o.drain_responses().is_empty());
    }
}
