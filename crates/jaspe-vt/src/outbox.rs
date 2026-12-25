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

/// File des événements et des réponses au programme.
#[derive(Debug, Default)]
pub struct Outbox {
    events: Vec<TermEvent>,
    responses: Vec<u8>,
}

impl Outbox {
    /// Range un événement.
    pub fn event(&mut self, ev: TermEvent) {
        self.events.push(ev);
    }

    /// Range des octets à renvoyer au programme.
    pub fn respond(&mut self, bytes: &[u8]) {
        self.responses.extend_from_slice(bytes);
    }

    /// Rend et vide les événements.
    pub fn drain_events(&mut self) -> Vec<TermEvent> {
        core::mem::take(&mut self.events)
    }

    /// Oublie ce qui attend ; les textes sont effacés de la mémoire.
    pub fn forget(&mut self) {
        for event in self.events.drain(..) {
            if let TermEvent::Title(text) | TermEvent::SetClipboard(text) = event {
                jaspe_wipe::wipe(&mut text.into_bytes());
            }
        }
        jaspe_wipe::wipe(&mut self.responses);
    }

    /// Rend et vide les réponses.
    pub fn drain_responses(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.responses)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
