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
use crate::lock::{Event, Lock, Phase, Reply, Seen};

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
    /// Elle laisse une issue à lire.
    pub(crate) const fn changes(self) -> bool {
        matches!(self, Self::Change | Self::Renew | Self::Activate)
    }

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
    /// Acceptée ou retirée, mais le volume est fermé : verrouillé pendant la
    /// demande.
    Overtaken,
    /// Refusée.
    Refused(Job, KeysError),
    /// Pas de réponse à l'échéance : elle est encore attendue.
    Late(Job),
    /// Il y a une issue à lire ([`Vault::notice`]).
    Notice,
    /// Pas partie : l'issue d'une autre demande attend d'être lue.
    Unread,
}

/// La fenêtre qui montre une issue.
#[derive(Clone, Copy, Debug)]
struct Reader {
    owner: u32,
    /// Le numéro de l'issue montrée.
    issue: u64,
    /// L'utilisateur a demandé autre chose : elle insiste.
    nudged: bool,
}

/// Une demande partie, dont la réponse n'est pas là.
struct Flight {
    owner: u32,
    /// Le numéro de l'issue qu'elle laisserait : le même à l'échéance et à
    /// la réponse tardive.
    issue: u64,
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
    /// Une réponse oblige à reverrouiller le service, dans ce tour.
    relock: bool,
    flight: Option<Flight>,
    answer: Option<(u32, Answer)>,
    /// L'issue à lire et son numéro. Aucune demande qui en laisserait une
    /// autre ne part avant [`Vault::acknowledge`] : une clé de secours neuve
    /// n'est jamais remplacée.
    notice: Option<(u64, Notice)>,
    reader: Option<Reader>,
    owners: u32,
    issues: u64,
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

    /// Rien ne protège le volume, pour autant qu'on le sache.
    pub(crate) const fn unprotected(&self) -> bool {
        matches!(self.view(), View::Clear) || (self.state.is_none() && !self.closed())
    }

    /// « Verrouiller maintenant », d'où que cela vienne. Les vues sont
    /// fermées au retour, quoi que réponde le service. Sur un volume en clair
    /// (et sans protection en cours), rien ne se ferme et le service n'est pas
    /// appelé : le verrou serait feint, et des programmes mourraient pour rien.
    pub(crate) fn ask(&mut self, keys: &Handle) {
        if !self.busy() {
            let state = keys.try_borrow_mut().map(|mut k| k.state());
            if let Ok(clear @ Ok(KeyState::Clear)) = state {
                self.see(clear);
                return;
            }
        }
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

    /// Demande le verrouillage au service, et constate s'il peut. Toujours :
    /// l'état qu'il rend est peut-être une lecture gardée, plus vieille qu'une
    /// preuve en vol, que seul `lock` retire.
    fn push(&mut self, keys: &Handle) {
        let Ok(mut keys) = keys.try_borrow_mut() else {
            self.refused = Some(KeysError::Busy);
            return;
        };
        self.refused = keys.lock().err();
        let state = keys.state();
        // Toujours ouvert : redemandé au prochain relevé, pas ici.
        if state != Ok(KeyState::Unlocked) {
            self.see(state);
        }
    }

    /// Envoie la demande de la fenêtre `owner`. Sans attendre la réponse :
    /// elle vient par [`Vault::poll`]. Une seule à la fois.
    ///
    /// # Errors
    /// Pas partie : [`Answer::Unread`], ou un service occupé, par une
    /// demande ou par une réponse qu'une autre fenêtre n'a pas encore lue.
    pub(crate) fn send(
        &mut self,
        keys: &Handle,
        owner: u32,
        job: Job,
        call: KeysCall<'_>,
        now: Option<u64>,
    ) -> Result<Option<Settled>, Answer> {
        if job.changes() && self.notice.is_some() {
            return Err(Answer::Unread);
        }
        if self.busy() || self.answer.is_some_and(|(to, _)| to != owner) {
            return Err(Answer::Refused(job, KeysError::Busy));
        }
        // Un service encore ouvert malgré le verrou est refermé d'abord.
        self.observe(keys);
        let Ok(mut service) = keys.try_borrow_mut() else {
            return Err(Answer::Refused(job, KeysError::Busy));
        };
        let ticket = self.lock.generation();
        if job.proves() {
            self.step(Event::Sent);
        }
        self.issues = self.issues.saturating_add(1);
        self.flight = Some(Flight {
            owner,
            issue: self.issues,
            job,
            ticket,
            sent: now,
            turns: 0,
            limit: service.deadline(&call),
            late: false,
        });
        let settled = match service.start(call) {
            Started::Done(result) => {
                let state = service.state();
                self.settle(result, state)
            }
            Started::Waiting => None,
        };
        drop(service);
        self.close_again(keys);
        Ok(settled)
    }

    /// Relève la réponse attendue, sans attendre. Si elle a ouvert, ou pu
    /// ouvrir, un volume tenu pour fermé, il est refermé avant le retour.
    pub(crate) fn poll(&mut self, keys: &Handle, now: Option<u64>) -> Option<Settled> {
        let settled = self.receive(keys, now);
        self.close_again(keys);
        settled
    }

    fn close_again(&mut self, keys: &Handle) {
        if core::mem::take(&mut self.relock) {
            self.push(keys);
        }
    }

    fn receive(&mut self, keys: &Handle, now: Option<u64>) -> Option<Settled> {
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
        let (owner, job, issue) = (flight.owner, flight.job, flight.issue);
        if !core::mem::replace(&mut flight.late, true) {
            let answer = match job {
                Job::Change => self.notify(issue, Notice::Changed(Outcome::Unconfirmed)),
                Job::Renew => self.notify(issue, Notice::NoKey),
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
            let reply = Reply::Lost;
            self.relock = self.step(Event::Answered { ticket, reply });
        }
        Some(Settled {
            job,
            result: Err(KeysError::Lost),
            opened: false,
        })
    }

    fn notify(&mut self, issue: u64, notice: Notice) -> Answer {
        self.notice = Some((issue, notice));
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
            issue,
            job,
            ticket,
            late,
            ..
        } = self.flight.take()?;
        let raw = result.as_ref().map(drop).map_err(|e| *e);
        let result = result.and_then(|reply| answer(job, reply));
        // Retirée par un verrouillage : le service rend « occupé ».
        let withdrawn = ticket != self.lock.generation();
        if job.proves() {
            let reply = match result {
                Ok(_) if state == Ok(KeyState::Unlocked) => Reply::Opened,
                // Verrouillé depuis, ou une lecture gardée.
                Ok(_) => Reply::Accepted,
                Err(KeysError::Lost) => Reply::Lost,
                Err(_) => Reply::Refused,
            };
            self.relock = self.step(Event::Answered { ticket, reply });
        }
        let answer = match result {
            Ok(KeysReply::Changed(outcome)) => Some(self.notify(issue, Notice::Changed(outcome))),
            Ok(KeysReply::Renewed(key, outcome)) => {
                Some(self.notify(issue, Notice::Key(key, outcome)))
            }
            Ok(_) if self.closed() => Some(Answer::Overtaken),
            Ok(_) => Some(Answer::Opened),
            // Déjà dit à l'échéance.
            Err(_) if late => None,
            Err(KeysError::Busy) if job.proves() && withdrawn => Some(Answer::Overtaken),
            Err(KeysError::Lost) if job == Job::Change => {
                Some(self.notify(issue, Notice::Changed(Outcome::Unconfirmed)))
            }
            Err(KeysError::Lost) if job == Job::Renew => Some(self.notify(issue, Notice::NoKey)),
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

    /// Ce que la fenêtre `owner` attendait, une fois, et elle seule.
    pub(crate) fn take(&mut self, owner: u32) -> Option<Answer> {
        let (_, answer) = self.answer.take_if(|(to, _)| *to == owner)?;
        Some(answer)
    }

    /// L'issue à lire, si elle peut être montrée. **Le seul accès à une clé
    /// neuve** : volume fermé, elle n'est rendue à personne ; elle revient
    /// quand une phrase de la génération courante l'a rouvert.
    pub(crate) fn notice(&self) -> Option<&Notice> {
        let (_, notice) = self.notice.as_ref()?;
        let hidden = matches!(notice, Notice::Key(..)) && self.closed();
        (!hidden).then_some(notice)
    }

    /// Une issue attend, montrable ou non : rien ne doit la remplacer.
    pub(crate) const fn holds_notice(&self) -> bool {
        self.notice.is_some()
    }

    /// Une clé de secours neuve n'est pas notée, montrable ou non : ce que le
    /// disque a fait de l'ancienne. Jamais la clé.
    pub(crate) const fn unsaved_key(&self) -> Option<Outcome> {
        match self.notice {
            Some((_, Notice::Key(_, outcome))) => Some(outcome),
            _ => None,
        }
    }

    /// Une issue attend, et aucune fenêtre ne la montre ni ne va l'apprendre.
    pub(crate) fn unread(&self) -> bool {
        self.notice().is_some() && self.reader.is_none() && self.answer.is_none()
    }

    /// La fenêtre `owner` montre l'issue.
    pub(crate) fn read(&mut self, owner: u32) {
        self.reader = self.notice.as_ref().map(|(issue, _)| Reader {
            owner,
            issue: *issue,
            nudged: false,
        });
    }

    /// L'utilisateur demande une autre opération de sécurité : la fenêtre qui
    /// montre une issue, s'il y en a une, dira quoi faire
    /// ([`Vault::nudged`]).
    pub(crate) const fn nudge(&mut self) {
        if let Some(reader) = self.reader.as_mut() {
            reader.nudged = true;
        }
    }

    /// La fenêtre `owner` doit-elle insister ? Une fois par demande.
    pub(crate) fn nudged(&mut self, owner: u32) -> bool {
        (self.reader.as_mut())
            .filter(|r| r.owner == owner)
            .is_some_and(|r| core::mem::take(&mut r.nudged))
    }

    /// L'utilisateur a dit l'avoir lue : seul moyen de l'oublier.
    pub(crate) fn acknowledge(&mut self, owner: u32) {
        // Celle qu'elle montre, pas une version plus récente jamais vue.
        let shown = self.reader.filter(|r| r.owner == owner).map(|r| r.issue);
        let kept = self.notice.as_ref().map(|(issue, _)| *issue);
        if shown.is_some() && shown == kept && self.answer.is_none() {
            self.notice = None;
            self.reader = None;
        }
    }

    /// La fenêtre `owner` n'est plus.
    pub(crate) fn leave(&mut self, owner: u32) {
        self.reader.take_if(|r| r.owner == owner);
        if let Some(flight) = self.flight.as_mut().filter(|f| f.owner == owner) {
            flight.owner = NOBODY;
        }
        if let Some((to, answer)) = self.answer {
            self.tell(if to == owner { NOBODY } else { to }, answer);
        }
    }

    /// Garde `answer` pour la fenêtre `owner`. Une issue déjà montrée, dont
    /// la réponse tardive change le texte, va à la fenêtre qui la montre.
    /// Personne ne l'attend plus : elle est jetée, l'issue reste à lire.
    fn tell(&mut self, owner: u32, answer: Answer) {
        let kept = self.notice.as_ref().map(|(issue, _)| *issue);
        let reader = (self.reader)
            .filter(|r| answer == Answer::Notice && Some(r.issue) == kept)
            .map(|r| r.owner);
        let to = reader.unwrap_or(owner);
        self.answer = (to != NOBODY).then_some((to, answer));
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
    pub(crate) fn sample_key(&mut self, outcome: Outcome) {
        let key = crate::fake::SAMPLE_RECOVERY.as_bytes().to_vec();
        self.notice = Some((0, Notice::Key(key, outcome)));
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
        vault.send(keys, 1, Job::Phrase, call, Some(0)).unwrap()
    }

    /// Une issue que sa fenêtre n'a pas encore apprise tient déjà le coffre :
    /// aucune demande ne la remplace, ne prend sa réponse, ni ne la rend à
    /// une autre fenêtre ; lue, elle n'est oubliée que par celle qui la montre.
    #[test]
    fn an_outcome_belongs_to_its_reader_until_it_is_read() {
        let (mut vault, keys, handle) = vault(MemoryKeys::unlocked(PHRASE, SAMPLE_RECOVERY));
        let renew = |vault: &mut Vault, owner: u32| {
            let call = KeysCall::NewRecovery(PHRASE.as_bytes());
            vault.send(&handle, owner, Job::Renew, call, Some(0)).err()
        };
        let change = |vault: &mut Vault, owner: u32| {
            let call = KeysCall::ChangePassphrase {
                old: PHRASE.as_bytes(),
                new: b"une phrase neuve",
            };
            vault.send(&handle, owner, Job::Change, call, Some(0)).err()
        };
        assert_eq!(renew(&mut vault, 1), None);
        let key = keys.borrow().recovery_text().to_vec();
        let kept = |vault: &Vault| matches!(vault.notice(), Some(Notice::Key(k, _)) if **k == *key);
        assert_eq!(renew(&mut vault, 2), Some(Answer::Unread));
        assert_eq!(change(&mut vault, 2), Some(Answer::Unread));
        assert_eq!(vault.take(2), None, "la réponse d'une autre");
        assert_eq!(vault.take(1), Some(Answer::Notice));
        vault.read(1);
        vault.acknowledge(2);
        assert!(kept(&vault), "seule sa fenêtre l'oublie");
        assert_eq!(renew(&mut vault, 2), Some(Answer::Unread));
        vault.nudge();
        assert!(!vault.nudged(2) && vault.nudged(1) && !vault.nudged(1));
        // Déverrouiller reste permis pendant qu'elle attend.
        vault.ask(&handle);
        unlock(&mut vault, &handle, PHRASE);
        assert_eq!(vault.take(1), Some(Answer::Opened));
        assert!(kept(&vault));
        assert!(keys.borrow().phrase_is(PHRASE));
        vault.acknowledge(1);
        assert!(vault.notice().is_none());
        assert_eq!(change(&mut vault, 2), None);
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

    /// Le service de l'assemblage : l'état est la dernière lecture gardée,
    /// une demande attend d'être prise, `lock` retire celle qui ne l'est pas.
    /// Au pire, il ne sait refermer que ce qui est ouvert à cet instant.
    #[derive(Default)]
    struct Boxed {
        read: Option<KeyState>,
        open: bool,
        waiting: bool,
        taken: bool,
        reply: Option<Result<KeysReply, KeysError>>,
        locks: usize,
    }

    impl Boxed {
        fn take(&mut self) {
            self.taken = core::mem::take(&mut self.waiting);
        }

        /// Le service a fini ; `told` : la réponse arrive.
        fn finish(&mut self, told: bool) {
            if core::mem::take(&mut self.taken) {
                self.open = true;
                self.reply = told.then_some(Ok(KeysReply::Done));
            }
        }
    }

    impl Keys for Boxed {
        fn state(&mut self) -> Result<KeyState, KeysError> {
            Ok(self.read.unwrap_or(KeyState::Locked))
        }
        fn unlock(&mut self, _: &[u8]) -> Result<(), KeysError> {
            Err(KeysError::Denied)
        }
        fn unlock_with_recovery(&mut self, _: &[u8]) -> Result<(), KeysError> {
            Err(KeysError::Denied)
        }
        fn activate(&mut self, _: &[u8]) -> Result<Vec<u8>, KeysError> {
            Err(KeysError::Denied)
        }
        fn lock(&mut self) -> Result<(), KeysError> {
            self.locks = self.locks.saturating_add(1);
            self.open = false;
            if core::mem::take(&mut self.waiting) {
                self.reply = Some(Err(KeysError::Busy));
            }
            Ok(())
        }
        fn start(&mut self, _: KeysCall<'_>) -> Started {
            self.waiting = true;
            Started::Waiting
        }
        fn deadline(&self, _: &KeysCall<'_>) -> Option<u64> {
            Some(1_000)
        }
        fn abandon(&mut self) -> bool {
            self.waiting = false;
            true
        }
        fn poll(&mut self) -> Option<Result<KeysReply, KeysError>> {
            self.reply.take()
        }
    }

    fn boxed() -> (Vault, Rc<RefCell<Boxed>>, Handle) {
        let keys = Rc::new(RefCell::new(Boxed::default()));
        let handle: Handle = keys.clone();
        let mut vault = Vault::default();
        vault.observe(&handle);
        assert!(unlock(&mut vault, &handle, PHRASE).is_none());
        (vault, keys, handle)
    }

    /// Verrouiller pendant qu'une phrase est en vol : pas encore prise, le
    /// service l'apprend et elle est retirée, même si son état gardé disait
    /// déjà « verrouillé ».
    #[test]
    fn a_lock_withdraws_a_phrase_not_taken_yet() {
        let (mut vault, keys, handle) = boxed();
        vault.ask(&handle);
        assert_eq!(keys.borrow().locks, 1, "le service l'apprend");
        keys.borrow_mut().take();
        keys.borrow_mut().finish(true);
        assert!(!keys.borrow().open, "la phrase n'est jamais prise");
        assert!(!vault.poll(&handle, Some(1)).unwrap().opened);
        assert_eq!(vault.take(1), Some(Answer::Overtaken));
        assert!(vault.closed());
    }

    /// Déjà prise, elle ouvre après le verrouillage : le volume est refermé
    /// dans le tour qui l'apprend, quoi que dise l'état gardé.
    #[test]
    fn a_phrase_that_opens_after_the_lock_is_locked_again_in_the_same_turn() {
        for read in [KeyState::Locked, KeyState::Unlocked] {
            let (mut vault, keys, handle) = boxed();
            keys.borrow_mut().take();
            vault.ask(&handle);
            keys.borrow_mut().finish(true);
            keys.borrow_mut().read = Some(read);
            assert!(!vault.poll(&handle, Some(1)).unwrap().opened);
            assert!(!keys.borrow().open, "{read:?}");
            assert!(vault.closed());
            assert_eq!(vault.take(1), Some(Answer::Overtaken));
        }
    }

    /// Abandonnée, ou sa réponse perdue, elle a pu ouvrir : refermé dans le
    /// même tour aussi.
    #[test]
    fn a_phrase_without_an_answer_is_locked_again_in_the_same_turn() {
        for lost in [true, false] {
            let (mut vault, keys, handle) = boxed();
            keys.borrow_mut().take();
            keys.borrow_mut().finish(false);
            if lost {
                keys.borrow_mut().reply = Some(Err(KeysError::Lost));
            }
            let now = if lost { 1 } else { 1_000 };
            assert!(!vault.poll(&handle, Some(now)).unwrap().opened);
            assert!(!keys.borrow().open && vault.closed(), "perdue : {lost}");
        }
    }

    /// Rien à verrouiller sur un volume en clair : le service n'est pas
    /// appelé (il tuerait les shells), rien ne se ferme. Une protection en
    /// cours, elle, se verrouille.
    #[test]
    fn a_volume_in_clear_is_not_locked_unless_it_is_being_protected() {
        let keys = Rc::new(RefCell::new(Boxed {
            read: Some(KeyState::Clear),
            ..Boxed::default()
        }));
        let handle: Handle = keys.clone();
        let mut vault = Vault::default();
        vault.ask(&handle);
        assert_eq!((keys.borrow().locks, vault.view()), (0, View::Clear));
        let call = KeysCall::Activate(PHRASE.as_bytes());
        vault
            .send(&handle, 1, Job::Activate, call, Some(0))
            .unwrap();
        vault.ask(&handle);
        assert_eq!(keys.borrow().locks, 1);
        assert!(vault.closed());
    }

    /// Sans horloge, l'échéance se compte en tours.
    #[test]
    fn without_a_clock_the_deadline_counts_turns() {
        let keys = MemoryKeys::locked(PHRASE, SAMPLE_RECOVERY)
            .slow(100)
            .with_deadline(Some(10 * POLL_MS));
        let (mut vault, _, handle) = vault(keys);
        let call = KeysCall::Unlock(PHRASE.as_bytes());
        vault.send(&handle, 1, Job::Phrase, call, None).unwrap();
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
        let call = KeysCall::Unlock(PHRASE.as_bytes());
        let refused = vault.send(&handle, 1, Job::Phrase, call, None).err();
        let busy = Answer::Refused(Job::Phrase, KeysError::Busy);
        assert_eq!(refused, Some(busy));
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
        vault.send(&handle, 1, Job::Change, call, Some(0)).unwrap();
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
