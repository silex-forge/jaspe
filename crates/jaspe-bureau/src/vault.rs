//! Le coffre du bureau : le verrou ([`Lock`]), la demande en vol au service
//! des clés et l'issue que l'utilisateur doit encore lire.
//!
//! Il appartient à la **session**, pas à une fenêtre : une fenêtre fermée,
//! refusée faute de place ou de mémoire, ne perd ni une réponse, ni une clé
//! de secours neuve, ni l'issue d'un changement de phrase.

use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;

use jaspe_widgets::wipe;

use crate::keys::{KeyState, Keys, KeysCall, KeysError, KeysReply, Outcome, Started};
use crate::lock::{Event, Lock, Phase, Seen};

/// Une demande au service des clés.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Job {
    Phrase,
    Recovery,
    Activate,
    Change,
    Renew,
}

impl Job {
    /// Sa réussite prouve que l'utilisateur a le droit d'ouvrir.
    const fn proves(self) -> bool {
        matches!(self, Self::Phrase | Self::Recovery | Self::Activate)
    }
}

/// Ce que l'utilisateur doit lire, puis dire lu ([`Vault::acknowledge`]).
pub(crate) enum Notice {
    /// L'issue d'un changement de phrase.
    Changed(Outcome),
    /// Une clé de secours neuve, à noter.
    Key(Vec<u8>, Outcome),
    /// Une clé de secours a peut-être été tirée, sa réponse n'est pas venue.
    NoKey,
}

impl Drop for Notice {
    fn drop(&mut self) {
        if let Self::Key(key, _) = self {
            wipe(key);
        }
    }
}

/// Ce que le bureau peut dire du volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum View {
    Clear,
    Open,
    /// Fermé pour le bureau, pas encore constaté ; le refus du service, s'il
    /// a refusé.
    Asked(Option<KeysError>),
    Locked,
    Silent(KeysError),
}

/// Ce que la fenêtre qui a demandé apprend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// Le volume est ouvert : rien d'autre à dire.
    Opened,
    /// Acceptée, mais le volume est fermé : verrouillé pendant la demande.
    Overtaken,
    /// Refusée.
    Refused(Job, KeysError),
    /// Pas de réponse à l'échéance : elle est encore attendue.
    Late(Job),
    /// Il y a une issue à lire ([`Vault::notice`]).
    Notice,
}

/// Une demande partie, dont la réponse n'est pas là.
struct Flight {
    owner: u32,
    job: Job,
    ticket: u64,
    /// L'heure de départ, prise au premier tour qui la connaît.
    sent: Option<u64>,
    /// Tours passés à attendre, pour un bureau sans horloge.
    turns: u64,
    limit: Option<u64>,
    late: bool,
}

/// Le numéro d'aucune fenêtre.
const NOBODY: u32 = 0;

/// Une réponse attendue se relève toutes les 50 ms.
pub(crate) const POLL_MS: u64 = 50;

#[derive(Default)]
pub(crate) struct Vault {
    lock: Lock,
    state: Option<Result<KeyState, KeysError>>,
    /// Le refus du dernier verrouillage, s'il a été refusé.
    refused: Option<KeysError>,
    flight: Option<Flight>,
    answer: Option<(u32, Answer)>,
    notice: Option<Notice>,
    /// La fenêtre qui montre l'issue.
    reader: Option<u32>,
    owners: u32,
}

/// Le service des clés, partagé.
pub(crate) type Handle = Rc<RefCell<dyn Keys>>;

impl Vault {
    /// Le numéro d'une fenêtre de plus.
    pub(crate) const fn owner(&mut self) -> u32 {
        self.owners = self.owners.wrapping_add(1);
        if self.owners == NOBODY {
            self.owners = 1;
        }
        self.owners
    }

    pub(crate) const fn closed(&self) -> bool {
        self.lock.closed()
    }

    /// Ce que le bureau peut dire du volume.
    pub(crate) const fn view(&self) -> View {
        match (self.lock.phase(), self.state) {
            (Phase::Open, Some(Ok(KeyState::Clear))) => View::Clear,
            (Phase::Open, _) => View::Open,
            (Phase::Asked, _) => View::Asked(self.refused),
            (Phase::Locked, _) => View::Locked,
            (Phase::Silent, Some(Err(e))) => View::Silent(e),
            (Phase::Silent, _) => View::Silent(KeysError::Unavailable),
        }
    }

    /// Une réponse est attendue ; aucune autre demande ne part.
    pub(crate) const fn busy(&self) -> bool {
        self.flight.is_some()
    }

    /// L'échéance de cette demande est passée, et le service n'a pas pu
    /// l'abandonner.
    pub(crate) fn late(&self) -> bool {
        self.flight.as_ref().is_some_and(|f| f.late)
    }

    fn step(&mut self, event: Event) -> bool {
        let (lock, relock) = self.lock.on(event);
        self.lock = lock;
        relock
    }

    /// « Verrouiller maintenant », d'où que cela vienne. Les vues sont
    /// fermées au retour, quoi que réponde le service.
    pub(crate) fn ask(&mut self, keys: &Handle) {
        self.step(Event::Ask);
        self.push(keys);
    }

    /// Relève l'état du service, et le reverrouille s'il est ouvert sans
    /// preuve. Occupé, il n'apprend rien.
    pub(crate) fn observe(&mut self, keys: &Handle) {
        let Ok(state) = keys.try_borrow_mut().map(|mut k| k.state()) else {
            return;
        };
        if self.see(state) {
            self.push(keys);
        }
    }

    fn see(&mut self, state: Result<KeyState, KeysError>) -> bool {
        let seen = match state {
            Err(KeysError::Busy) => return false,
            Ok(KeyState::Clear) => Seen::Clear,
            Ok(KeyState::Locked) => Seen::Locked,
            Ok(KeyState::Unlocked) => Seen::Unlocked,
            Err(_) => Seen::Silent,
        };
        self.state = Some(state);
        self.step(Event::Saw(seen))
    }

    /// Demande le verrouillage au service, et constate s'il peut.
    fn push(&mut self, keys: &Handle) {
        let Ok(mut keys) = keys.try_borrow_mut() else {
            self.refused = Some(KeysError::Busy);
            return;
        };
        self.refused = match keys.state() {
            Ok(KeyState::Locked) => None,
            _ => keys.lock().err(),
        };
        let state = keys.state();
        // Toujours ouvert : redemandé au prochain relevé, pas ici.
        if state != Ok(KeyState::Unlocked) {
            self.see(state);
        }
    }

    /// Envoie la demande de la fenêtre `owner`. Sans attendre la réponse :
    /// elle vient par [`Vault::poll`]. Une seule à la fois.
    pub(crate) fn send(
        &mut self,
        keys: &Handle,
        owner: u32,
        job: Job,
        call: KeysCall<'_>,
        now: Option<u64>,
    ) -> Option<Settled> {
        if self.busy() {
            self.answer = Some((owner, Answer::Refused(job, KeysError::Busy)));
            return None;
        }
        // Un service encore ouvert malgré le verrou est refermé d'abord.
        self.observe(keys);
        let Ok(mut service) = keys.try_borrow_mut() else {
            self.answer = Some((owner, Answer::Refused(job, KeysError::Busy)));
            return None;
        };
        let ticket = self.lock.generation();
        if job.proves() {
            self.step(Event::Sent);
        }
        self.flight = Some(Flight {
            owner,
            job,
            ticket,
            sent: now,
            turns: 0,
            limit: service.deadline(&call),
            late: false,
        });
        match service.start(call) {
            Started::Done(result) => {
                let state = service.state();
                self.settle(result, state)
            }
            Started::Waiting => None,
        }
    }

    /// Relève la réponse attendue, sans attendre.
    pub(crate) fn poll(&mut self, keys: &Handle, now: Option<u64>) -> Option<Settled> {
        let flight = self.flight.as_mut()?;
        let mut service = keys.try_borrow_mut().ok()?;
        if let Some(result) = service.poll() {
            let state = service.state();
            return self.settle(result, state);
        }
        flight.turns = flight.turns.saturating_add(1);
        let waited = match now {
            Some(now) => now.saturating_sub(*flight.sent.get_or_insert(now)),
            None => flight.turns.saturating_mul(POLL_MS),
        };
        if !flight.late && flight.limit.is_none_or(|limit| waited < limit) {
            return None;
        }
        let (owner, job) = (flight.owner, flight.job);
        if !core::mem::replace(&mut flight.late, true) {
            let answer = match job {
                Job::Change => self.notify(Notice::Changed(Outcome::Unconfirmed)),
                Job::Renew => self.notify(Notice::NoKey),
                job => Answer::Late(job),
            };
            self.tell(owner, answer);
        }
        // Abandonnée, elle ne prouve rien, et la suivante peut partir.
        service.abandon().then(|| self.forget()).flatten()
    }

    /// La demande en vol est abandonnée : aucune réponse ne viendra.
    fn forget(&mut self) -> Option<Settled> {
        let Flight { job, ticket, .. } = self.flight.take()?;
        if job.proves() {
            let opened = false;
            self.step(Event::Answered { ticket, opened });
        }
        Some(Settled {
            job,
            result: Err(KeysError::Lost),
            opened: false,
        })
    }

    fn notify(&mut self, notice: Notice) -> Answer {
        self.notice = Some(notice);
        Answer::Notice
    }

    /// La réponse est là : le verrou en juge, puis elle va à qui l'attend.
    fn settle(
        &mut self,
        result: Result<KeysReply, KeysError>,
        state: Result<KeyState, KeysError>,
    ) -> Option<Settled> {
        let Flight {
            owner,
            job,
            ticket,
            late,
            ..
        } = self.flight.take()?;
        let raw = result.as_ref().map(drop).map_err(|e| *e);
        let result = result.and_then(|reply| answer(job, reply));
        if job.proves() {
            // Acceptée, mais le volume n'est pas ouvert : verrouillé depuis.
            let opened = result.is_ok() && state == Ok(KeyState::Unlocked);
            self.step(Event::Answered { ticket, opened });
        }
        let answer = match result {
            Ok(KeysReply::Changed(outcome)) => Some(self.notify(Notice::Changed(outcome))),
            Ok(KeysReply::Renewed(key, outcome)) => Some(self.notify(Notice::Key(key, outcome))),
            Ok(_) if self.closed() => Some(Answer::Overtaken),
            Ok(_) => Some(Answer::Opened),
            // Déjà dit à l'échéance.
            Err(_) if late => None,
            Err(KeysError::Lost) if job == Job::Change => {
                Some(self.notify(Notice::Changed(Outcome::Unconfirmed)))
            }
            Err(KeysError::Lost) if job == Job::Renew => Some(self.notify(Notice::NoKey)),
            Err(e) => Some(Answer::Refused(job, e)),
        };
        if let Some(answer) = answer {
            self.tell(owner, answer);
        }
        Some(Settled {
            job,
            result: raw,
            opened: job.proves() && result_opened(answer, self.closed()),
        })
    }

    /// Ce que la fenêtre `owner` attendait, une fois. Celle qui montre une
    /// issue apprend aussi la suivante.
    pub(crate) fn take(&mut self, owner: u32) -> Option<Answer> {
        let (to, answer) = self.answer?;
        let reads = answer == Answer::Notice && self.reader == Some(owner);
        if to != owner && !reads {
            return None;
        }
        self.answer = None;
        Some(answer)
    }

    /// L'issue à lire.
    pub(crate) const fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    /// Une issue attend, et aucune fenêtre ne la montre ni ne va l'apprendre.
    pub(crate) const fn unread(&self) -> bool {
        self.notice.is_some() && self.reader.is_none() && self.answer.is_none()
    }

    /// La fenêtre `owner` montre l'issue.
    pub(crate) const fn read(&mut self, owner: u32) {
        self.reader = Some(owner);
    }

    /// L'utilisateur a dit l'avoir lue : seul moyen de l'oublier.
    pub(crate) fn acknowledge(&mut self, owner: u32) {
        if self.reader == Some(owner) && self.answer.is_none() {
            self.notice = None;
            self.reader = None;
        }
    }

    /// La fenêtre `owner` n'est plus.
    pub(crate) fn leave(&mut self, owner: u32) {
        if self.reader == Some(owner) {
            self.reader = None;
        }
        if let Some(flight) = self.flight.as_mut().filter(|f| f.owner == owner) {
            flight.owner = NOBODY;
        }
        if let Some((to, answer)) = self.answer {
            self.tell(if to == owner { NOBODY } else { to }, answer);
        }
    }

    /// Garde `answer` pour la fenêtre `owner`. Personne ne l'attend plus :
    /// seule une issue compte encore, pour la fenêtre qui en montre une.
    fn tell(&mut self, owner: u32, answer: Answer) {
        let heard = owner != NOBODY || (answer == Answer::Notice && self.reader.is_some());
        self.answer = heard.then_some((owner, answer));
    }
}

const fn result_opened(answer: Option<Answer>, closed: bool) -> bool {
    !closed && matches!(answer, Some(Answer::Opened | Answer::Notice))
}

/// Ce qu'une réponse change hors du coffre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Settled {
    pub(crate) job: Job,
    /// Réussie, ou le refus du service.
    pub(crate) result: Result<(), KeysError>,
    /// Le volume vient de s'ouvrir.
    pub(crate) opened: bool,
}

/// Ce que `reply` dit de la demande `job`. Un changement de phrase ou de
/// clé de secours dont la réponse ne porte pas d'issue n'est pas
/// confirmé : jamais une réussite supposée. Une réponse à autre chose
/// vaut une réponse perdue ; la clé qu'elle porterait est effacée.
fn answer(job: Job, reply: KeysReply) -> Result<KeysReply, KeysError> {
    match (job, reply) {
        (Job::Change, KeysReply::Done) => Ok(KeysReply::Changed(Outcome::Unconfirmed)),
        (Job::Renew, KeysReply::Recovery(key)) => Ok(KeysReply::Renewed(key, Outcome::Unconfirmed)),
        // L'activation n'a pas d'ancien secret : sa réponse est la clé.
        (Job::Activate, KeysReply::Recovery(key)) => Ok(KeysReply::Renewed(key, Outcome::Settled)),
        (Job::Change, reply @ KeysReply::Changed(_))
        | (Job::Renew | Job::Activate, reply @ KeysReply::Renewed(..))
        | (Job::Phrase | Job::Recovery, reply @ KeysReply::Done) => Ok(reply),
        (_, KeysReply::Recovery(mut key) | KeysReply::Renewed(mut key, _)) => {
            wipe(&mut key);
            Err(KeysError::Lost)
        }
        _ => Err(KeysError::Lost),
    }
}

#[cfg(test)]
impl Vault {
    /// Une clé de secours à montrer (essais de mise en page).
    pub(crate) fn sample_key(&mut self) {
        let key = crate::fake::SAMPLE_RECOVERY.as_bytes().to_vec();
        self.notice = Some(Notice::Key(key, Outcome::Settled));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{MemoryKeys, SAMPLE_RECOVERY};

    const PHRASE: &str = "pierre à feu";

    fn vault(keys: MemoryKeys) -> (Vault, Rc<RefCell<MemoryKeys>>, Handle) {
        let keys = Rc::new(RefCell::new(keys));
        let handle: Handle = keys.clone();
        let mut vault = Vault::default();
        vault.observe(&handle);
        (vault, keys, handle)
    }

    fn unlock(vault: &mut Vault, keys: &Handle, phrase: &str) -> Option<Settled> {
        let call = KeysCall::Unlock(phrase.as_bytes());
        vault.send(keys, 1, Job::Phrase, call, Some(0))
    }

    /// Une réponse qui n'est pas celle de la demande n'est jamais une
    /// réussite, et la clé qu'elle porterait est jetée.
    #[test]
    fn a_reply_to_another_request_is_a_lost_one() {
        let key = || SAMPLE_RECOVERY.as_bytes().to_vec();
        let changed = || KeysReply::Changed(Outcome::Settled);
        for (job, reply) in [
            (Job::Renew, KeysReply::Done),
            (Job::Renew, changed()),
            (Job::Change, KeysReply::Recovery(key())),
            (Job::Change, KeysReply::Renewed(key(), Outcome::Settled)),
            (Job::Phrase, changed()),
            (Job::Recovery, KeysReply::Recovery(key())),
            (Job::Activate, KeysReply::Done),
        ] {
            assert_eq!(answer(job, reply), Err(KeysError::Lost), "{job:?}");
        }
    }

    /// Le service refuse ou perd le verrouillage : le bureau reste fermé, le
    /// redemande à chaque relevé, et seule la phrase rouvre.
    #[test]
    fn a_lock_the_service_refuses_stays_closed_until_the_phrase() {
        for error in [
            KeysError::Unavailable,
            KeysError::Lost,
            KeysError::Busy,
            KeysError::Denied,
        ] {
            let (mut vault, keys, handle) = vault(MemoryKeys::unlocked(PHRASE, SAMPLE_RECOVERY));
            assert_eq!(vault.view(), View::Open);
            keys.borrow_mut().refuse_lock(Some(error));
            vault.ask(&handle);
            // Muet, revenu, toujours ouvert pour lui : rien ne rouvre.
            for dead in [false, true, true, false, false] {
                keys.borrow_mut().set_dead(dead);
                vault.observe(&handle);
                assert!(vault.closed(), "{error:?}");
            }
            assert_eq!(vault.view(), View::Asked(Some(error)));
            keys.borrow_mut().refuse_lock(None);
            vault.observe(&handle);
            assert!(!keys.borrow().is_unlocked(), "redemandé");
            assert_eq!(vault.view(), View::Locked);
            unlock(&mut vault, &handle, "faux");
            assert!(vault.closed());
            assert!(unlock(&mut vault, &handle, PHRASE).unwrap().opened);
            assert_eq!(vault.view(), View::Open);
        }
    }

    /// Un service muet dès le départ ferme ; revenu « ouvert », il est
    /// reverrouillé au lieu de rouvrir.
    #[test]
    fn a_service_that_comes_back_open_is_locked_again() {
        let mut keys = MemoryKeys::unlocked(PHRASE, SAMPLE_RECOVERY);
        keys.set_dead(true);
        let (mut vault, keys, handle) = vault(keys);
        assert_eq!(vault.view(), View::Silent(KeysError::Unavailable));
        keys.borrow_mut().set_dead(false);
        vault.observe(&handle);
        assert!(vault.closed() && !keys.borrow().is_unlocked());
    }

    /// Sans horloge, l'échéance se compte en tours.
    #[test]
    fn without_a_clock_the_deadline_counts_turns() {
        let keys = MemoryKeys::locked(PHRASE, SAMPLE_RECOVERY)
            .slow(100)
            .with_deadline(Some(10 * POLL_MS));
        let (mut vault, _, handle) = vault(keys);
        let call = KeysCall::Unlock(PHRASE.as_bytes());
        vault.send(&handle, 1, Job::Phrase, call, None);
        for _ in 0..9 {
            vault.poll(&handle, None);
            assert_eq!(vault.take(1), None);
        }
        vault.poll(&handle, None);
        assert_eq!(vault.take(2), None, "à celle qui a demandé seulement");
        assert_eq!(vault.take(1), Some(Answer::Late(Job::Phrase)));
        assert!(vault.busy(), "la réponse reste attendue");
    }

    /// La réponse ne viendra jamais : abandonnée, la demande laisse partir la
    /// suivante, n'ouvre rien, et un volume qu'elle aurait ouvert est
    /// refermé. Sans abandon, le bureau le dit et n'envoie rien.
    #[test]
    fn a_lost_request_gives_way_once_abandoned() {
        let lost = || {
            MemoryKeys::locked(PHRASE, SAMPLE_RECOVERY)
                .slow(u32::MAX)
                .with_deadline(Some(1_000))
        };
        let (mut vault, keys, handle) = vault(lost().abandoning());
        assert!(unlock(&mut vault, &handle, PHRASE).is_none());
        assert!(vault.poll(&handle, Some(999)).is_none());
        assert!(vault.busy() && !vault.late());
        let settled = vault.poll(&handle, Some(1_000)).unwrap();
        assert_eq!(
            (settled.result, settled.opened),
            (Err(KeysError::Lost), false)
        );
        assert_eq!(vault.take(1), Some(Answer::Late(Job::Phrase)));
        assert!(!vault.busy() && vault.closed());
        vault.observe(&handle);
        assert!(!keys.borrow().is_unlocked(), "elle avait ouvert : refermé");
        keys.borrow_mut().set_delay(0);
        assert!(unlock(&mut vault, &handle, PHRASE).unwrap().opened);

        let (mut vault, keys, handle) = super::tests::vault(lost());
        unlock(&mut vault, &handle, PHRASE);
        for now in [1_000, 2_000, u64::MAX] {
            assert!(vault.poll(&handle, Some(now)).is_none());
            assert!(vault.busy() && vault.late());
        }
        unlock(&mut vault, &handle, PHRASE);
        assert_eq!(keys.borrow().waits(), 1, "aucune autre ne part");
    }

    /// Une issue rendue après l'échéance remplace celle qui la disait
    /// inconnue, chez la fenêtre qui la montre.
    #[test]
    fn a_late_outcome_replaces_the_unknown_one() {
        let keys = MemoryKeys::unlocked(PHRASE, SAMPLE_RECOVERY).slow(3);
        let (mut vault, _, handle) = vault(keys);
        let call = KeysCall::ChangePassphrase {
            old: PHRASE.as_bytes(),
            new: b"une phrase neuve",
        };
        vault.send(&handle, 1, Job::Change, call, Some(0));
        vault.poll(&handle, Some(u64::MAX));
        assert_eq!(vault.take(1), Some(Answer::Notice));
        vault.leave(1);
        vault.read(2);
        vault.poll(&handle, Some(u64::MAX));
        vault.poll(&handle, Some(u64::MAX));
        // Pas encore vue : « Terminer » ne l'oublie pas.
        vault.acknowledge(2);
        assert_eq!(vault.take(2), Some(Answer::Notice));
        let settled = matches!(vault.notice(), Some(Notice::Changed(Outcome::Settled)));
        assert!(settled);
        vault.acknowledge(2);
        assert!(vault.notice().is_none());
    }
}
