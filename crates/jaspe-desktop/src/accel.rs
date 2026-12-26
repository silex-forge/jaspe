//! La conduite du moteur de rendu accéléré, et le repli.
//!
//! Le rendu sur processeur est le chemin par défaut. Un tour du bureau a deux
//! moitiés : [`Accel::turn`] dit qui fait l'image, puis, l'image du processeur
//! présentée s'il y en a une, [`Accel::after`] fait le reste de la conversation
//! avec le moteur. Trois règles :
//!
//! - **ce qui sort** passe par [`Exit`], fermé par défaut ;
//! - **le bureau tient l'heure** : une image a une échéance, comptée depuis
//!   que l'écran a été décrit, et vérifiée avant chaque étape et après chaque
//!   réponse. Échue, ou à un défaut sans gravité, le processeur recompose tout
//!   **sans un appel de plus au moteur** : l'oubli est demandé après ;
//! - **rien n'est cru** : [`Ask::judge`] borne chaque réponse, et « rien de
//!   neuf » ne vaut que si Jaspe n'a lui-même rien confié de neuf depuis la
//!   dernière image montrée ([`Frame::entrusted`]).
//!
//! Perdre le droit d'accélérer (verrou, secret, réglage coupé, taille changée,
//! condamnation) n'a qu'un chemin, [`Accel::stop`] : l'oubli demandé, l'image
//! du processeur, puis la fermeture. Le moindre doute sur ce que le moteur
//! garde encore **condamne** l'accélération, pour la vie de la session.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use jaspe_geom::{Point, Rect, Size};
use jaspe_gpu::engine::{
    Ask, BlobFault, Image, Limits, MAX_SIDE, OWNER_DESKTOP, OWNER_SYSTEM, Outcome, Residue,
    SYSTEM_PLACES, SceneLayer, Shadow, Unreachable, is_transfer,
};

use crate::exit::Exit;
use crate::session::{EngineFault, EngineNews, EngineState};
use crate::{DesktopError, Layer, LayerId, WindowId};

/// Le temps du moteur pour une image, depuis que l'écran a été décrit. Le
/// reste, jusqu'à la visée de 250 ms, est au processeur, dont la composition
/// n'a pas de borne : une visée, pas une garantie.
const FRAME_MS: u64 = 200;
/// Le travail de chacune des deux moitiés d'un tour, au plus, au dernier appel
/// près.
const TURN_MS: u64 = 8;
/// L'ouverture d'une séance, au plus tard : le processeur dessine pendant ce
/// temps.
const OPEN_MS: u64 = 5000;
/// Les autres demandes où l'écran n'attend rien.
const ASK_MS: u64 = 250;
/// L'oubli, au plus tard : ensuite la séance est fermée, et le bureau le dit.
const WIPE_MS: u64 = 5000;
/// Relance d'un moteur qui n'a pas fini.
const POLL_MS: u64 = 4;
/// Battement où la dernière image est redemandée au pilote.
const BEAT_MS: u64 = crate::HEARTBEAT_MS;
/// Rien à dire au moteur depuis ce temps : lui dire qu'on est là.
const KEEP_MS: u64 = 10_000;
/// Premier repos après un échec ; quatre fois plus long à chaque suivant.
const REST_MS: u64 = 1000;
/// Repos quand la carte n'a plus de place : l'écran n'y perd rien.
const FULL_MS: u64 = 16_000;
/// Échecs au plus : ensuite, le processeur jusqu'à nouvel ordre.
const MAX_FAILURES: u32 = 5;
/// Ce temps sans échec, depuis la fin du dernier repos, efface ceux d'avant.
const HEALTHY_MS: u64 = 60_000;

/// Ombre d'une fenêtre (valeurs du bureau d'essai d'Opale).
const WINDOW_SHADOW: Shadow = Shadow {
    strength: 120,
    reach: 64,
    drop: 10,
};

/// Le droit d'accélérer. Il ne fait que se perdre pour de bon : condamné, rien
/// ne le rend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Acceleration {
    /// Le réglage est coupé, ou n'a pas été lu.
    Off,
    On,
    /// Un doute sur ce que le moteur garde : plus rien ne lui est confié.
    Condemned,
}

/// Qui fait l'image de ce tour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Painter {
    /// Le moteur : l'écran garde son image, ou vient d'en changer.
    Engine,
    Processor,
}

/// Où en est la séance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Closed,
    /// Ouverte, rien en cours.
    Idle,
    /// Une image se prépare : la demande suivante est à choisir.
    Making,
    /// Une demande est en cours.
    Asked,
}

/// Une demande en cours : pas encore d'issue, ou un pas de fait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Wait,
    Done,
    /// L'écran est au processeur.
    Yield,
}

/// Ce qu'une description de l'écran a donné.
enum Described {
    Same,
    New,
    /// Cette scène dépasse ce que le moteur peut porter.
    Unfit,
}

/// Ce qu'il reste à envoyer pour une image.
#[derive(Clone, Copy, Debug)]
enum Work {
    Create(Texture),
    Fill(Texture, Rect),
    Forget(Texture),
}

/// La surface d'une couche chez le moteur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Texture {
    layer: LayerId,
    /// Numéro de la couche, stable.
    id: u32,
    /// Numéro de la surface, neuf à chaque taille.
    number: u32,
    owner: u32,
    size: Size,
}

impl Texture {
    fn bytes(&self) -> u64 {
        bytes(self.size)
    }
}

fn bytes(size: Size) -> u64 {
    u64::from(size.width)
        .saturating_mul(u64::from(size.height))
        .saturating_mul(4)
}

/// Ce que le moteur tient, et l'image en préparation ou à l'écran. Tout abandon
/// le jette en entier : aucun dégât n'est tenu pour montré à tort.
#[derive(Debug, Default)]
struct Frame {
    textures: Vec<Texture>,
    work: VecDeque<Work>,
    /// Surfaces remplacées ou en trop, à oublier après la scène.
    old: Vec<Texture>,
    scene: Vec<SceneLayer>,
    /// Le moteur a déjà cette scène.
    described: bool,
    /// Ce qui est sous le sélecteur ouvert.
    under: Vec<(LayerId, Rect)>,
    /// Numéro du dernier changement visible confié.
    entrusted: u64,
    /// Celui que porte la dernière image montrée.
    seen: u64,
    /// Un changement qui se voit peut-être (une ombre) : à redessiner.
    maybe: bool,
    /// Ce que l'image change à l'écran.
    zone: Rect,
    /// Son échéance.
    late: Option<u64>,
    /// Une image du moteur est à l'écran.
    shown: bool,
    /// Image à acquitter : génération, montrée ou laissée.
    owed: Option<(u32, bool)>,
    /// La dernière image a été laissée.
    left: bool,
    /// Du contenu a pu sortir depuis le dernier oubli : l'écran attend cette
    /// image, et un oubli est dû.
    trusted: bool,
}

/// La conduite. Elle vit autant que la session, pas que sa boucle.
#[derive(Debug)]
pub(crate) struct Accel {
    right: Acceleration,
    phase: Phase,
    /// La demande en cours, et si le moteur l'a prise.
    ask: Ask,
    taken: bool,
    deadline: u64,
    /// Le moteur a été vu : sa mémoire de transfert a été effacée.
    met: bool,
    /// La mémoire de transfert est prêtée.
    lent: bool,
    size: Size,
    limits: Limits,
    /// Octets de surfaces qui restent, dit le moteur.
    left: u64,
    frame: Frame,
    /// Dernier numéro donné, à une couche ou à une surface.
    number: u32,
    /// Plus petite génération que la prochaine image peut porter.
    floor: u32,
    /// Ressource de la dernière image montrée.
    on_screen: u32,
    beat: u64,
    keep: u64,
    failures: u32,
    rest: u64,
    /// L'arrêt est demandé : l'oubli, puis la fermeture.
    closing: bool,
    /// À dire à la plateforme, l'image présentée.
    news: Vec<EngineNews>,
    state: EngineState,
}

impl Accel {
    pub(crate) fn new() -> Self {
        Self {
            right: Acceleration::Off,
            phase: Phase::Closed,
            ask: Ask::Keep,
            taken: false,
            deadline: 0,
            met: false,
            lent: false,
            size: Size::new(0, 0),
            limits: Limits::default(),
            left: 0,
            frame: Frame::default(),
            number: 0,
            floor: 1,
            on_screen: 0,
            beat: 0,
            keep: 0,
            failures: 0,
            rest: 0,
            closing: false,
            news: Vec::new(),
            state: EngineState::Absent,
        }
    }

    /// Ce que l'utilisateur doit savoir du moteur.
    pub(crate) const fn state(&self) -> EngineState {
        match self.right {
            Acceleration::Condemned => EngineState::Condemned,
            Acceleration::Off | Acceleration::On => self.state,
        }
    }

    /// Le réglage : une décision de l'utilisateur, qui efface les échecs, mais
    /// pas une condamnation.
    pub(crate) fn allow(&mut self, on: bool) {
        if self.right != Acceleration::Condemned {
            self.right = if on {
                Acceleration::On
            } else {
                Acceleration::Off
            };
            self.failures = 0;
            self.rest = 0;
            if self.state != EngineState::Absent {
                self.state = EngineState::Ready;
            }
        }
    }

    pub(crate) fn is_on(&self) -> bool {
        self.right == Acceleration::On
    }

    /// Le pilote a repris l'écran : vérifier dès ce tour que l'image du
    /// moteur y est encore.
    pub(crate) const fn doubt(&mut self) {
        self.beat = 0;
    }

    /// La boucle reprend. Une issue ne se lit que dans la boucle : son délai
    /// repart d'ici.
    pub(crate) fn resume(&mut self, exit: &mut Exit<'_, '_, '_>) {
        self.deadline = exit.now().saturating_add(WIPE_MS);
    }

    /// Un tour : qui fait l'image. `able` : la carte et le curseur matériel le
    /// permettent. Les erreurs sont celles du bureau.
    pub(crate) fn turn(
        &mut self,
        exit: &mut Exit<'_, '_, '_>,
        able: bool,
        owner: &dyn Fn(WindowId) -> u32,
    ) -> Result<Painter, DesktopError> {
        let now = exit.now();
        if !exit.is_there() {
            self.lost(exit, now);
            return Ok(Painter::Processor);
        }
        if !self.met {
            // Ce qu'une autre séance a laissé dans la mémoire partagée.
            exit.wipe();
            self.met = true;
            if self.state == EngineState::Absent {
                self.state = EngineState::Ready;
            }
        }
        if !able || !self.is_on() || !exit.is_open() || self.size != exit.screen() {
            self.stop(exit, now);
            return Ok(Painter::Processor);
        }
        let ready = match self.phase {
            Phase::Idle => self.lent && now >= self.rest,
            Phase::Making => true,
            Phase::Asked => self.frame.late.is_some(),
            Phase::Closed => false,
        };
        if !ready {
            return Ok(Painter::Processor);
        }
        Ok(match self.advance(exit, owner, now)? {
            Ok(painter) => painter,
            Err(fault) => {
                self.fail(exit, fault);
                Painter::Processor
            }
        })
    }

    /// La plateforme n'a plus de moteur, ou le sait mort.
    fn lost(&mut self, exit: &mut Exit<'_, '_, '_>, now: u64) {
        if self.phase != Phase::Closed {
            if self.frame.trusted || self.is_wiping() {
                self.condemn(EngineFault::Unreachable);
            } else if !self.closing {
                self.count(EngineFault::Unreachable, now);
            }
            self.close(exit);
        }
        self.met = false;
        if self.state == EngineState::Ready {
            self.state = EngineState::Absent;
        }
    }

    /// **Le seul arrêt**, avant l'image du processeur : l'oubli est demandé
    /// maintenant, d'un seul appel et sans en attendre l'issue ; la fermeture
    /// vient après l'image ([`Accel::after`]). Rien confié : la fermeture
    /// seule. Une ouverture pas encore partie ne part pas.
    fn stop(&mut self, exit: &mut Exit<'_, '_, '_>, now: u64) {
        let asked = self.phase == Phase::Asked;
        if self.phase == Phase::Closed || (asked && self.ask == Ask::Close) {
            return;
        }
        if asked && !self.taken && matches!(self.ask, Ask::Open(_)) {
            self.close(exit);
            return;
        }
        self.closing = true;
        if self.frame.trusted {
            self.start_wipe(exit, now);
        } else if !self.is_wiping() {
            self.start_close(exit, now);
            return;
        }
        if !self.taken
            && let Err(fault) = self.exchange(exit)
        {
            self.fail(exit, fault);
        }
    }

    /// La suite de la conversation, une fois l'image de ce tour présentée :
    /// ouvrir, prêter, oublier, fermer, garder. Quand revenir au plus tard.
    pub(crate) fn after(&mut self, exit: &mut Exit<'_, '_, '_>) -> Option<u64> {
        // Personne à relancer : le battement du bureau suffit.
        let there = exit.is_there();
        if there {
            self.attend(exit);
        } else {
            let now = exit.now();
            self.lost(exit, now);
        }
        self.report(exit);
        if there { self.wake(exit) } else { None }
    }

    /// La boucle finit, bien ou mal : l'arrêt, pour qu'aucune image présentée
    /// hors d'elle ne précède l'oubli. La suite, à la boucle suivante.
    pub(crate) fn leave(&mut self, exit: &mut Exit<'_, '_, '_>) {
        let now = exit.now();
        if exit.is_there() {
            self.stop(exit, now);
        } else {
            self.lost(exit, now);
        }
        self.report(exit);
    }

    fn report(&mut self, exit: &mut Exit<'_, '_, '_>) {
        for news in self.news.drain(..) {
            exit.tell(news);
        }
    }

    /// À l'arrêt, un seul échange : avec celui de [`Accel::stop`], deux appels
    /// au plus dans le tour. Sinon, aucun ne part après [`TURN_MS`].
    fn attend(&mut self, exit: &mut Exit<'_, '_, '_>) {
        let start = exit.now();
        loop {
            let now = exit.now();
            if now.saturating_sub(start) >= TURN_MS {
                return;
            }
            let step = match self.phase {
                Phase::Closed if self.may_try(exit) && now >= self.rest => {
                    self.size = exit.screen();
                    self.ask(Ask::Open(self.size), now, OPEN_MS);
                    Ok(Step::Done)
                }
                Phase::Idle if !self.lent && now >= self.rest => {
                    let room = exit.room();
                    if is_transfer(room) {
                        self.ask(Ask::Lend(room), now, ASK_MS);
                        Ok(Step::Done)
                    } else {
                        Err(EngineFault::Unsupported)
                    }
                }
                Phase::Idle => self.keep_alive(exit, now).map(|()| Step::Wait),
                Phase::Asked if self.frame.late.is_none() => self.exchange(exit),
                _ => Ok(Step::Wait),
            };
            match step {
                Ok(Step::Done) => {}
                Ok(Step::Wait | Step::Yield) => return,
                Err(fault) => self.fail(exit, fault),
            }
            if self.closing {
                return;
            }
        }
    }

    fn may_try(&self, exit: &Exit<'_, '_, '_>) -> bool {
        self.is_on() && self.failures < MAX_FAILURES && exit.is_open()
    }

    /// Avance l'image tant que le moteur répond, que le tour dure et que
    /// l'échéance tient.
    fn advance(
        &mut self,
        exit: &mut Exit<'_, '_, '_>,
        owner: &dyn Fn(WindowId) -> u32,
        start: u64,
    ) -> Result<Result<Painter, EngineFault>, DesktopError> {
        loop {
            let now = exit.now();
            if self.is_late(now) {
                self.give_up(exit, now);
                return Ok(Ok(Painter::Processor));
            }
            if now.saturating_sub(start) >= TURN_MS {
                // Une image se prépare, ou vient d'être montrée.
                return Ok(Ok(Painter::Engine));
            }
            let step = match self.phase {
                Phase::Idle => match self.describe(exit, owner, now)? {
                    Described::New => Ok(Step::Done),
                    // La description a fermé la porte.
                    Described::Unfit if !exit.is_open() => {
                        self.stop(exit, now);
                        Ok(Step::Yield)
                    }
                    Described::Unfit => {
                        self.pause(exit, now, REST_MS);
                        Ok(Step::Yield)
                    }
                    Described::Same => {
                        let alive = self.beat(exit, now);
                        return Ok(alive.map(|()| Painter::Engine));
                    }
                },
                Phase::Making => self.next(exit, now),
                Phase::Asked => self.exchange(exit),
                Phase::Closed => Ok(Step::Yield),
            };
            match step {
                Ok(Step::Done) => {}
                Ok(Step::Wait) => return Ok(Ok(Painter::Engine)),
                Ok(Step::Yield) => return Ok(Ok(Painter::Processor)),
                Err(fault) => return Ok(Err(fault)),
            }
        }
    }

    fn is_late(&self, now: u64) -> bool {
        self.frame.late.is_some_and(|late| now >= late)
    }

    /// Quand revenir, si rien d'autre ne presse.
    fn wake(&self, exit: &mut Exit<'_, '_, '_>) -> Option<u64> {
        let now = exit.now();
        let soon = now.saturating_add(POLL_MS);
        let keep = self.keep.max(soon);
        match self.phase {
            Phase::Closed => self.may_try(exit).then(|| self.rest.max(soon)),
            Phase::Idle if now < self.rest => Some(keep.min(self.rest)),
            Phase::Idle if self.frame.shown => Some(keep.min(self.beat.max(soon))),
            // Prête : la première image, dès le prochain tour.
            Phase::Idle if self.lent => Some(now),
            Phase::Idle => Some(soon),
            Phase::Making | Phase::Asked => {
                Some(self.frame.late.map_or(soon, |late| late.min(soon)))
            }
        }
    }

    const fn ask(&mut self, ask: Ask, now: u64, within: u64) {
        self.phase = Phase::Asked;
        self.ask = ask;
        self.taken = false;
        self.deadline = now.saturating_add(within);
        self.keep = now.saturating_add(KEEP_MS);
    }

    /// Envoie la demande en cours, ou en lit l'issue : un appel.
    fn exchange(&mut self, exit: &mut Exit<'_, '_, '_>) -> Result<Step, EngineFault> {
        let answer = if self.taken {
            exit.outcome()?
        } else {
            exit.send(self.ask)?
        };
        let now = exit.now();
        let outcome = answer.map(|words| self.judge(self.ask, words, self.taken));
        if let Some(Outcome::Lie | Outcome::Device(Residue::Mapped)) = outcome {
            // Un doute ne vieillit pas.
        } else if self.is_late(now) {
            // Trop tard, quoi qu'il ait dit.
            return Ok(Step::Done);
        } else if self.frame.late.is_none() && now >= self.deadline {
            return Err(EngineFault::Late);
        }
        match outcome {
            Some(Outcome::Pending) if !self.taken => {
                self.taken = true;
                Ok(Step::Done)
            }
            None | Some(Outcome::Pending | Outcome::Busy) => {
                if outcome == Some(Outcome::Busy) {
                    // Rien n'a changé : la même demande est à refaire.
                    self.taken = false;
                }
                Ok(Step::Wait)
            }
            Some(Outcome::Done(words)) => self.done(exit, words, now).map(|()| Step::Done),
            Some(Outcome::Full) => {
                // Une limite normale de la carte, pas une panne.
                self.pause(exit, now, FULL_MS);
                Ok(Step::Yield)
            }
            Some(refusal) => Err(EngineFault::from(refusal)),
        }
    }

    /// **Le seul jugement** d'une réponse, avant tout autre contrôle, l'heure
    /// comprise : ses mots seuls ([`Ask::judge`]), puis ce que Jaspe sait de
    /// la séance.
    fn judge(&self, ask: Ask, words: [u64; 4], taken: bool) -> Outcome {
        let outcome = ask.judge(words, taken);
        let Outcome::Done(words) = outcome else {
            return outcome;
        };
        let possible = match ask {
            Ask::Surface { .. } | Ask::Forget(_) => words[0] <= self.limits.budget,
            Ask::Wipe => words[0] >= u64::from(self.floor),
            Ask::Draw(_) => match Image::of(words, self.floor) {
                Ok(Some(image)) => image.generation < u32::MAX,
                // « Rien de neuf » : Jaspe sait s'il a confié du neuf.
                Ok(None) => !self.frame.left && self.frame.entrusted == self.frame.seen,
                Err(_) => false,
            },
            _ => true,
        };
        if possible { outcome } else { Outcome::Lie }
    }

    /// L'issue de la demande en cours est bonne, et bornée.
    fn done(
        &mut self,
        exit: &mut Exit<'_, '_, '_>,
        words: [u64; 3],
        now: u64,
    ) -> Result<(), EngineFault> {
        // Jusqu'à la fin du contrôle, la demande est en cours : un oubli mal
        // confirmé se reconnaît à cela.
        match self.ask {
            Ask::Open(size) => {
                self.limits = Limits::of(words, size).ok_or(EngineFault::Lied)?;
                self.left = self.limits.budget;
                self.floor = 1;
                self.lent = false;
                self.phase = Phase::Idle;
            }
            Ask::Lend(_) => {
                self.lent = true;
                self.phase = Phase::Idle;
            }
            Ask::Wipe => {
                self.floor = u32::try_from(words[0]).map_err(|_| EngineFault::Lied)?;
                self.left = self.limits.budget;
                self.lent = false;
                self.phase = Phase::Idle;
                if self.closing {
                    self.start_close(exit, now);
                }
            }
            Ask::Close => self.close(exit),
            Ask::Scene(_) => {
                self.phase = Phase::Making;
                self.frame.described = true;
                let old = self.frame.old.drain(..).map(Work::Forget);
                self.frame.work.extend(old);
            }
            Ask::Draw(_) => {
                self.phase = Phase::Making;
                return self.drawn(exit, words, now);
            }
            Ask::Surface { .. } | Ask::Forget(_) => {
                self.left = words[0];
                self.phase = Phase::Making;
            }
            Ask::Update { .. } | Ask::Keep => self.phase = Phase::Making,
        }
        Ok(())
    }

    /// Une image est rendue : le pilote la montre, ou la refuse.
    fn drawn(
        &mut self,
        exit: &mut Exit<'_, '_, '_>,
        words: [u64; 3],
        now: u64,
    ) -> Result<(), EngineFault> {
        let frame = &mut self.frame;
        let Some(image) = Image::of(words, self.floor).map_err(|_| EngineFault::Lied)? else {
            self.settle();
            return Ok(());
        };
        self.floor = image.generation.saturating_add(1);
        // La zone du moteur n'est pas crue seule : ce que Jaspe sait changé
        // y est toujours.
        let screen = Rect::from_origin_size(Point::ORIGIN, self.size);
        let zone = image.zone.union(&frame.zone).intersect(&screen);
        let zones: &[Rect] = if frame.shown && !zone.is_empty() {
            &[zone]
        } else {
            &[]
        };
        match exit.show(image.resource, zones) {
            Ok(()) => {
                frame.owed = Some((image.generation, true));
                frame.shown = true;
                frame.left = false;
                frame.seen = frame.entrusted;
                self.on_screen = image.resource;
                self.beat = now.saturating_add(BEAT_MS);
                self.state = EngineState::Ready;
                // Finie après l'échéance, la présentation ne l'annule pas : le
                // tour verra l'image manquée.
                let shown = exit.now();
                if !self.is_late(shown) {
                    self.settle();
                }
                Ok(())
            }
            Err(BlobFault::Taken) if !frame.left => {
                frame.owed = Some((image.generation, false));
                frame.left = true;
                Ok(())
            }
            Err(BlobFault::Taken) => Err(EngineFault::Lied),
            Err(BlobFault::Gone) => Err(EngineFault::Unreachable),
            Err(BlobFault::Card(_)) => Err(EngineFault::Refused),
        }
    }

    /// L'écran est à jour.
    fn settle(&mut self) {
        self.frame.late = None;
        self.frame.maybe = false;
        self.frame.zone = Rect::default();
        self.phase = Phase::Idle;
    }

    /// Au repos : un signe de vie de part et d'autre. La dernière image
    /// est-elle encore à l'écran ? Le moteur mort, le pilote y met du noir, et
    /// personne d'autre ne le dirait.
    fn beat(&mut self, exit: &mut Exit<'_, '_, '_>, now: u64) -> Result<(), EngineFault> {
        self.keep_alive(exit, now)?;
        if now < self.beat {
            return Ok(());
        }
        self.beat = now.saturating_add(BEAT_MS);
        let pixel = [Rect::from_ltrb(0, 0, 1, 1)];
        match exit.show(self.on_screen, &pixel) {
            // Reprise : l'offre tient, l'écran n'a pas changé.
            Ok(()) | Err(BlobFault::Taken) => Ok(()),
            Err(_) => Err(EngineFault::Unreachable),
        }
    }

    /// Dit au moteur que le bureau est là. Il répond aussitôt, ou au tour
    /// suivant : l'écran n'attend pas.
    fn keep_alive(&mut self, exit: &mut Exit<'_, '_, '_>, now: u64) -> Result<(), EngineFault> {
        if now < self.keep {
            return Ok(());
        }
        let answer = exit.send(Ask::Keep)?;
        match answer.map(|words| self.judge(Ask::Keep, words, false)) {
            Some(Outcome::Done(_)) => {
                self.keep = now.saturating_add(KEEP_MS);
                Ok(())
            }
            None | Some(Outcome::Busy) if now < self.keep.saturating_add(ASK_MS) => Ok(()),
            None | Some(Outcome::Busy) => Err(EngineFault::Late),
            Some(refusal) => Err(EngineFault::from(refusal)),
        }
    }

    /// Décrit l'écran et prépare ce qui doit partir.
    fn describe(
        &mut self,
        exit: &mut Exit<'_, '_, '_>,
        owner: &dyn Fn(WindowId) -> u32,
        now: u64,
    ) -> Result<Described, DesktopError> {
        let mut layers = exit.layers()?;
        if !exit.is_open() {
            // La description a pu ouvrir le sélecteur et prendre un aperçu.
            return Ok(Described::Unfit);
        }
        self.merge_switcher(&mut layers);
        let screen = Rect::from_origin_size(Point::ORIGIN, self.size);
        let room = exit.room();
        let before = core::mem::take(&mut self.frame.textures);
        let mut scene = Vec::with_capacity(layers.len());
        // Ce qui change à coup sûr à l'écran.
        let mut zone = Rect::default();
        for l in &layers {
            let size = l.rect.size();
            let known = before.iter().find(|t| t.layer == l.id);
            let texture = match known {
                Some(t) if t.size == size => *t,
                _ => {
                    let id = known.map_or_else(|| self.fresh(), |t| t.id);
                    let t = Texture {
                        layer: l.id,
                        id,
                        number: self.fresh(),
                        owner: match l.id {
                            LayerId::Window(w) => owner(w),
                            _ if l.system => OWNER_SYSTEM,
                            _ => OWNER_DESKTOP,
                        },
                        size,
                    };
                    self.frame.work.push_back(Work::Create(t));
                    t
                }
            };
            let whole = [Rect::from_origin_size(Point::ORIGIN, size)];
            let changed = if known == Some(&texture) {
                l.damage.as_slice()
            } else {
                &whole
            };
            for d in changed {
                zone = zone.union(&d.translate(l.rect.x0(), l.rect.y0()).intersect(&screen));
                self.tiles(texture, *d, room);
            }
            scene.push(SceneLayer {
                id: texture.id,
                owner: texture.owner,
                rect: l.rect,
                surface: texture.number,
                shadow: matches!(l.id, LayerId::Window(_)).then_some(WINDOW_SHADOW),
            });
            self.frame.textures.push(texture);
        }
        let kept = &self.frame.textures;
        let gone = before.iter().filter(|t| !kept.contains(t));
        self.frame.old.extend(gone.copied());
        if !self.fits(&layers) {
            return Ok(Described::Unfit);
        }
        self.frame.described = scene == self.frame.scene;
        let mut wide = zone;
        if !self.frame.described {
            for layer in changes(&self.frame.scene, &scene) {
                zone = zone.union(&layer.rect.intersect(&screen));
                wide = wide.union(&layer.footprint().intersect(&screen));
            }
            self.frame.scene = scene;
        }
        if !self.frame.shown {
            zone = screen;
        }
        if self.frame.described && self.frame.work.is_empty() && self.frame.shown {
            return Ok(Described::Same);
        }
        if !zone.is_empty() {
            self.frame.entrusted = self.frame.entrusted.saturating_add(1);
        }
        self.frame.zone = wide.union(&zone);
        self.frame.maybe = !self.frame.zone.is_empty();
        self.frame.trusted = true;
        self.frame.late = Some(now.saturating_add(FRAME_MS));
        self.phase = Phase::Making;
        Ok(Described::New)
    }

    /// Cette scène tient-elle dans ce que le moteur a annoncé, surfaces
    /// remplacées comprises ?
    fn fits(&self, layers: &[Layer]) -> bool {
        let side = |v: u32| (1..=MAX_SIDE).contains(&v);
        let weight = |all: bool| {
            let held = self.frame.textures.iter().chain(&self.frame.old);
            held.filter(|t| all || t.owner != OWNER_SYSTEM)
                .fold(0_u64, |sum, t| sum.saturating_add(t.bytes()))
        };
        let count = |system: bool| layers.iter().filter(|l| l.system == system).count();
        let places = usize::try_from(self.limits.surfaces).unwrap_or(0);
        layers.iter().all(|l| {
            let size = l.rect.size();
            l.id != LayerId::Cursor
                && side(size.width)
                && side(size.height)
                && bytes(size) <= self.limits.surface
        }) && count(false).saturating_add(self.frame.old.len())
            <= places.saturating_sub(SYSTEM_PLACES)
            && layers.len() <= usize::try_from(self.limits.layers).unwrap_or(0)
            && count(true) <= SYSTEM_PLACES
            && weight(false) <= self.limits.ordinary()
            && weight(true) <= self.limits.budget
    }

    /// Le sélecteur est un bandeau posé sur le bureau, panneau compris : il
    /// passerait devant une couche du système. Ouvert, il est donc la seule
    /// couche, le bureau entier déjà composé ; il porte ce que les autres
    /// ont d'abîmé, à l'écran.
    fn merge_switcher(&mut self, layers: &mut Vec<Layer>) {
        let Some(at) = layers.iter().position(|l| l.id == LayerId::Switcher) else {
            self.frame.under.clear();
            return;
        };
        let mut top = layers.remove(at);
        let whole = Rect::from_origin_size(Point::ORIGIN, top.rect.size());
        let under: Vec<_> = layers.iter().map(|l| (l.id, l.rect)).collect();
        if under == self.frame.under {
            for l in layers.iter() {
                let there = |d: &Rect| d.translate(l.rect.x0(), l.rect.y0()).intersect(&whole);
                let seen = l.damage.iter().map(there).filter(|d| !d.is_empty());
                top.damage.extend(seen);
            }
        } else {
            // Une fenêtre a paru, bougé ou disparu dessous.
            top.damage = alloc::vec![whole];
            self.frame.under = under;
        }
        layers.clear();
        layers.push(top);
    }

    const fn fresh(&mut self) -> u32 {
        // Zéro n'est pas un numéro.
        self.number = self.number.wrapping_add(1);
        if self.number == 0 {
            self.number = 1;
        }
        self.number
    }

    /// Découpe `zone` en morceaux qui tiennent dans le brouillon du bureau
    /// (l'écran, moins ce que l'échelle arrondit) et dans la mémoire de
    /// transfert.
    fn tiles(&mut self, texture: Texture, zone: Rect, room: usize) {
        let slack = u32::from(crate::MAX_SCALE).saturating_mul(2);
        let side = |v: u32| v.saturating_sub(slack).max(1);
        let words = u32::try_from(room).unwrap_or(u32::MAX).max(1);
        let width = zone.width().min(side(self.size.width)).min(words).max(1);
        let rows = words.checked_div(width).unwrap_or(1).max(1);
        let height = side(self.size.height).min(rows);
        let step = |v: u32| usize::try_from(v).unwrap_or(1).max(1);
        for y in (zone.y0()..zone.y1()).step_by(step(height)) {
            for x in (zone.x0()..zone.x1()).step_by(step(width)) {
                let tile = Rect::from_origin_size(Point::new(x, y), Size::new(width, height));
                self.frame
                    .work
                    .push_back(Work::Fill(texture, tile.intersect(&zone)));
            }
        }
    }

    /// Choisit et prépare la demande suivante de l'image.
    fn next(&mut self, exit: &mut Exit<'_, '_, '_>, now: u64) -> Result<Step, EngineFault> {
        let ask = match self.frame.work.pop_front() {
            Some(Work::Create(t)) if t.bytes() > self.left => {
                self.pause(exit, now, FULL_MS);
                return Ok(Step::Yield);
            }
            Some(Work::Create(t)) => Ask::Surface {
                number: t.number,
                owner: t.owner,
                size: t.size,
            },
            Some(Work::Fill(t, zone)) => {
                if !exit.pixels(t.layer, t.size, zone) {
                    // La fenêtre a changé pendant l'image : le processeur la
                    // montre, le moteur repart de zéro.
                    self.pause(exit, now, REST_MS);
                    return Ok(Step::Yield);
                }
                Ask::Update {
                    number: t.number,
                    zone,
                }
            }
            Some(Work::Forget(t)) => Ask::Forget(t.number),
            None if !self.frame.described => {
                if !exit.scene(&self.frame.scene) {
                    return Err(EngineFault::Unsupported);
                }
                Ask::Scene(self.frame.scene.len())
            }
            // Rien de cela n'est à l'écran : pas d'image à demander.
            None if !self.frame.maybe && !self.frame.left => {
                self.settle();
                return Ok(Step::Done);
            }
            None => Ask::Draw(self.frame.owed.take()),
        };
        self.ask(ask, now, FRAME_MS);
        Ok(Step::Done)
    }

    /// Efface le transfert et demande au moteur de tout oublier ; le
    /// processeur reprend l'écran.
    fn start_wipe(&mut self, exit: &mut Exit<'_, '_, '_>, now: u64) {
        exit.wipe();
        self.frame = Frame::default();
        self.ask(Ask::Wipe, now, WIPE_MS);
    }

    /// Le moteur ne peut pas porter cette scène : plus tard, peut-être. Ce
    /// n'est pas un échec.
    fn pause(&mut self, exit: &mut Exit<'_, '_, '_>, now: u64, rest: u64) {
        if self.frame.trusted {
            self.start_wipe(exit, now);
        } else {
            self.frame = Frame::default();
            self.phase = Phase::Idle;
        }
        self.rest = now.saturating_add(rest);
    }

    /// Une image manquée : le processeur dessine dans ce tour, l'oubli sera
    /// demandé après.
    fn give_up(&mut self, exit: &mut Exit<'_, '_, '_>, now: u64) {
        self.count(EngineFault::Late, now);
        self.forget(exit, now);
    }

    /// Après un échec sans doute : l'oubli partira après l'image. Au dernier,
    /// la séance finit : c'est un arrêt.
    fn forget(&mut self, exit: &mut Exit<'_, '_, '_>, now: u64) {
        if self.failures >= MAX_FAILURES {
            self.stop(exit, now);
        } else {
            self.start_wipe(exit, now);
        }
    }

    fn is_wiping(&self) -> bool {
        self.phase == Phase::Asked && self.ask == Ask::Wipe
    }

    /// Compte un échec, à dire. Soixante secondes sans échec, depuis la fin
    /// du dernier repos, effacent les anciens.
    fn count(&mut self, fault: EngineFault, now: u64) {
        if self.failures < MAX_FAILURES && now.saturating_sub(self.rest) >= HEALTHY_MS {
            self.failures = 0;
        }
        let rest = 4_u64.saturating_pow(self.failures).saturating_mul(REST_MS);
        self.rest = now.saturating_add(rest);
        self.failures = if fault == EngineFault::Unsupported {
            MAX_FAILURES
        } else {
            self.failures.saturating_add(1)
        };
        self.news.push(EngineNews::Failed(fault));
        self.state = EngineState::Faulty;
        if self.failures >= MAX_FAILURES {
            let opening = self.phase == Phase::Asked && matches!(self.ask, Ask::Open(_));
            self.state = if opening && matches!(fault, EngineFault::Device(_)) {
                EngineState::Unopened
            } else {
                EngineState::GivenUp
            };
            self.news.push(EngineNews::GivenUp);
        }
    }

    /// Un défaut. Un doute condamne : l'oubli manqué, quelle qu'en soit la
    /// raison, une réponse impossible, un transfert peut-être encore projeté.
    fn fail(&mut self, exit: &mut Exit<'_, '_, '_>, fault: EngineFault) {
        let now = exit.now();
        let (wiping, asked) = (self.is_wiping(), self.phase == Phase::Asked);
        let over = matches!(fault, EngineFault::Device(_) | EngineFault::NoSession);
        let leaving = asked && self.ask == Ask::Close;
        let doubt = matches!(
            fault,
            EngineFault::Lied | EngineFault::Device(Residue::Mapped)
        );
        if wiping || doubt {
            self.condemn(fault);
        } else if !leaving {
            self.count(fault, now);
        }
        if over || leaving {
            // Plus de séance où demander quoi que ce soit.
            self.close(exit);
        } else if wiping || (asked && matches!(self.ask, Ask::Open(_))) {
            self.start_close(exit, now);
        } else if doubt {
            self.stop(exit, now);
        } else {
            self.forget(exit, now);
        }
    }

    fn condemn(&mut self, why: EngineFault) {
        if self.right != Acceleration::Condemned {
            self.right = Acceleration::Condemned;
            self.news.push(EngineNews::Condemned(why));
        }
    }

    /// Demande la fermeture : elle part après l'image de ce tour.
    fn start_close(&mut self, exit: &mut Exit<'_, '_, '_>, now: u64) {
        self.close(exit);
        self.closing = true;
        self.ask(Ask::Close, now, WIPE_MS);
    }

    /// Plus de séance.
    fn close(&mut self, exit: &mut Exit<'_, '_, '_>) {
        exit.wipe();
        self.phase = Phase::Closed;
        self.lent = false;
        self.closing = false;
        self.frame = Frame::default();
    }
}

impl From<Outcome> for EngineFault {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Refused | Outcome::Full => Self::Refused,
            Outcome::NoSession => Self::NoSession,
            Outcome::Device(left) => Self::Device(left),
            Outcome::Never => Self::Unsupported,
            // Rien de cela n'est un refus : une réponse hors de propos.
            Outcome::Lie | Outcome::Done(_) | Outcome::Pending | Outcome::Busy => Self::Lied,
        }
    }
}

impl From<Unreachable> for EngineFault {
    fn from(_: Unreachable) -> Self {
        Self::Unreachable
    }
}

/// Les couches qui diffèrent d'une scène à l'autre, avant et après : parues,
/// parties, changées, ou qui se sont croisées.
fn changes<'s>(old: &'s [SceneLayer], new: &'s [SceneLayer]) -> Vec<&'s SceneLayer> {
    let lacks = |among: &[SceneLayer], l: &SceneLayer| !among.contains(l);
    let mut out: Vec<_> = old.iter().filter(|l| lacks(new, l)).collect();
    out.extend(new.iter().filter(|l| lacks(old, l)));
    let held = |among: &[SceneLayer], l: &SceneLayer| among.iter().any(|o| o.id == l.id);
    let before = old.iter().filter(|l| held(new, l));
    let after = new.iter().filter(|l| held(old, l));
    for (was, is) in before.zip(after).filter(|(was, is)| was.id != is.id) {
        out.extend([was, is]);
    }
    out
}
