//! La conduite du moteur de rendu accéléré, et le repli.
//!
//! Le rendu sur processeur est le chemin par défaut. Un tour du bureau a deux
//! moitiés : [`Accel::turn`] dit qui fait l'image, puis, l'image du processeur
//! présentée s'il y en a une, [`Accel::after`] fait le reste de la conversation
//! avec le moteur. Quatre règles :
//!
//! - **ce qui sort** passe par [`Exit`], fermé par défaut ;
//! - **remplir n'est pas dessiner** : tant que le moteur n'a pas toutes les
//!   surfaces, le processeur dessine. Le remplissage avance après son image,
//!   par tranches ([`Accel::fill`]), sans échéance d'image. Un remplissage
//!   partiel est un contenu confié comme un autre ;
//! - **le bureau tient l'heure** : une image, scène et dessin, a une échéance,
//!   comptée depuis que l'écran a été décrit, et vérifiée avant chaque étape
//!   et après chaque réponse. Échue, le processeur recompose tout **sans un
//!   appel de plus au moteur**, qui garde ce qu'il a ([`Accel::miss`]) ; à un
//!   défaut sans gravité aussi, mais l'oubli est demandé après ;
//! - **rien n'est cru** : [`Ask::judge`] borne chaque réponse, et « rien de
//!   neuf » ne vaut que si Jaspe n'a lui-même rien confié de neuf depuis la
//!   dernière image montrée ([`Frame::entrusted`]).
//!
//! **Les grandes fenêtres visibles sont partagées** ([`Accel::share`]) : le
//! bureau les peint dans une mémoire de la carte et ne dit que les zones
//! repeintes. Ce n'est qu'un raccourci : tout refus ramène à la copie, sans
//! rien perdre à l'écran. Un seul prédicat dit ce qui peut l'être
//! ([`Desktop::may_share`](crate::Desktop::may_share)).
//!
//! Perdre le droit d'accélérer (verrou, secret, réglage coupé, taille changée,
//! condamnation) n'a qu'un chemin, [`Accel::stop`] : l'oubli demandé, l'image
//! du processeur, puis la fermeture. Le moindre doute sur ce que le moteur
//! garde encore **condamne** l'accélération, pour la vie de la session.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use jaspe_geom::{Point, Rect, Size};
use jaspe_gpu::engine::{
    Ask, BUFFERS, BlobFault, Image, Limits, MAX_SIDE, OWNER_DESKTOP, OWNER_SYSTEM, Outcome,
    Residue, SYSTEM_PLACES, SceneLayer, Shadow, Shared, Unreachable, is_transfer,
};

use crate::exit::{Exit, Reclaimed, Target};
use crate::session::{EngineFault, EngineNews, EngineState};
use crate::{DesktopError, Layer, LayerId, WindowId};

// Les temps, du plus court au plus long. Sous Silex, un appel borné à 5 ms a
// pris jusqu'à 23 ms, et une copie environ 25 ms par Mio : une surface de
// 3840 × 2160 prend presque une seconde, un premier remplissage plusieurs.

/// Relance d'un moteur qui n'a pas fini.
const POLL_MS: u64 = 4;
/// Le travail de chacune des deux moitiés d'un tour, au plus, au dernier pas
/// près : un appel, et une tranche ([`SLICE`]) à peindre.
const TURN_MS: u64 = 8;
/// Le temps du moteur pour une image, depuis que l'écran a été décrit : scène
/// et dessin, précédés au plus de quelques petites copies ([`COPIES_MS`]).
/// Ce qui se peint en place l'est avant, d'un seul geste, comme le processeur
/// compose. Le reste, jusqu'à la visée de 250 ms, est au processeur, dont la composition n'a pas
/// de borne : une visée, pas une garantie.
const FRAME_MS: u64 = 200;
/// Ce que ces copies, et les zones à dire, peuvent en prendre, d'après la durée
/// des dernières. Avec plus, plus d'une tranche ou une surface neuve, le processeur dessine
/// d'abord : une copie lente ne fait pas manquer l'image.
const COPIES_MS: u64 = 80;
/// Battement où la dernière image est redemandée au pilote.
const BEAT_MS: u64 = crate::HEARTBEAT_MS;
/// Premier repos après un échec ; quatre fois plus long à chaque suivant.
const REST_MS: u64 = 1000;
/// Une demande quand l'écran n'attend rien, copie d'une tranche comprise. Le
/// moteur s'en donne trois pour une copie.
const ASK_MS: u64 = 2000;
/// L'ouverture d'une séance, au plus tard : le processeur dessine pendant ce
/// temps.
const OPEN_MS: u64 = 5000;
/// L'oubli, au plus tard : ensuite la séance est fermée, et le bureau le dit.
const WIPE_MS: u64 = 5000;
/// Rien à dire au moteur depuis ce temps : lui dire qu'on est là.
const KEEP_MS: u64 = 10_000;
/// Repos quand la carte n'a plus de place : l'écran n'y perd rien.
const FULL_MS: u64 = 16_000;
/// Sans qu'une image du moteur paraisse, remplissages répétés compris, au plus :
/// au-delà, c'est un échec. Mesuré : moins de 4 s en 3840 × 2160.
const FILL_MS: u64 = 30_000;
/// Ce temps sans échec, depuis la fin du dernier repos, efface ceux d'avant.
const HEALTHY_MS: u64 = 60_000;
/// Échecs au plus : ensuite, le processeur jusqu'à nouvel ordre.
const MAX_FAILURES: u32 = 5;
/// Remplissages arrêtés de suite par une fenêtre fermée ou protégée, au plus :
/// ensuite, le processeur, et c'est dit. Un remplissage qui aboutit, ou le
/// réglage coupé puis remis, efface le compte.
const MAX_CUTS: u32 = 16;

/// Octets peints et copiés d'un coup, au plus : une tranche.
const SLICE: u64 = 1 << 20;

/// Octets d'une fenêtre à partir desquels la partager vaut les appels.
const SHARED_FLOOR: u64 = 256 << 10;
/// Fenêtres partagées à la fois, au plus : une image dit au moins une zone de
/// chacune.
const SHARED_MOST: usize = SHARED_ZONES;
/// Zones dites pour une image, au plus, toutes fenêtres confondues : au-delà,
/// une seule couvre toutes celles d'une fenêtre. Le moteur en garde 64 en
/// attente ; les échecs de suite étant comptés, elles n'y arrivent pas.
const SHARED_ZONES: usize = 4;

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
    /// Tout est confié, ou presque : une image, avec son échéance.
    Image,
    /// Des surfaces manquent au moteur : le processeur dessine.
    Fill,
    /// Cette scène dépasse ce que le moteur peut porter.
    Unfit,
}

/// Ce qu'il reste à envoyer pour une image.
#[derive(Clone, Copy, Debug)]
enum Work {
    Create(Texture),
    Share(Texture),
    Fill(Texture, Rect),
    /// Dire cette zone, peinte dans ce tampon d'une surface partagée.
    Say(Target, Rect),
    /// Rendre la mémoire de cette surface, qui garde son image.
    Unshare(u32),
    /// La scène du moteur, sans les couches dont la surface va être oubliée.
    Trim,
    Forget(u32),
}

impl Work {
    /// L'ordre des changements de partage : rendre avant de prendre, et prendre
    /// une surface neuve avant de la remplir.
    const fn rank(&self) -> u8 {
        match self {
            Self::Trim => 0,
            Self::Forget(_) => 1,
            Self::Unshare(_) => 2,
            Self::Create(_) => 3,
            Self::Share(_) => 4,
            Self::Fill(..) | Self::Say(..) => 5,
        }
    }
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

/// Une surface partagée.
#[derive(Debug)]
struct Held {
    /// Où la peindre : le tampon qu'aucune image en cours ne lit.
    to: Target,
    /// Ce qui y a changé et n'est pas encore peint.
    dirty: Vec<Rect>,
}

impl Held {
    fn soil(&mut self, zone: Rect) {
        if !zone.is_empty() && !self.dirty.iter().any(|d| d.contains_rect(&zone)) {
            self.dirty.push(zone);
        }
        if self.dirty.len() > SHARED_ZONES {
            self.gather();
        }
    }

    /// Une seule zone couvre toutes les siennes. Rien n'est peint encore : elle
    /// le sera en entier.
    fn gather(&mut self) {
        let all = self.dirty.drain(..).reduce(|a, b| a.union(&b));
        self.dirty.extend(all);
    }
}

/// Ce que le moteur tient, et l'image en préparation ou à l'écran. Tout abandon
/// le jette en entier : aucun dégât n'est tenu pour montré à tort.
#[derive(Debug, Default)]
struct Frame {
    textures: Vec<Texture>,
    work: VecDeque<Work>,
    /// Les surfaces partagées. Leurs dégâts s'y accumulent, et se peignent
    /// **d'un seul geste** ([`Accel::paint`]), quand l'écran vient d'être décrit
    /// et que le moteur va le montrer.
    shared: Vec<Held>,
    /// De quelles fenêtres une surface, par son numéro, porte des pixels,
    /// copie préparée comprise : relevé à chaque peinture
    /// ([`Desktop::sources`]).
    ///
    /// [`Desktop::sources`]: crate::Desktop::sources
    sources: Vec<(u32, WindowId)>,
    /// Un remplissage est en cours : une surface neuve, ou plus de [`SLICE`] à
    /// copier. Moins est du régime établi, même derrière le processeur.
    filling: bool,
    /// Surfaces dont une copie n'a pas pu se faire : à remplacer.
    spoiled: Vec<u32>,
    /// La scène que le moteur a.
    scene: Vec<SceneLayer>,
    /// Celle qui lui est demandée.
    sent: Vec<SceneLayer>,
    /// Celle de la dernière description.
    next: Vec<SceneLayer>,
    /// Ce qui est sous le sélecteur ouvert.
    under: Vec<(LayerId, Rect)>,
    /// Numéro du dernier changement visible confié.
    entrusted: u64,
    /// Celui que porte la dernière image montrée.
    seen: u64,
    /// Un changement qui se voit peut-être (une ombre) : à redessiner.
    maybe: bool,
    /// Ce que l'image change à l'écran, depuis la dernière montrée.
    zone: Rect,
    /// Son échéance. Absente : l'écran est au processeur, et ce qui est en
    /// cours se finit derrière lui.
    late: Option<u64>,
    /// La fin du remplissage, au plus tard : elle ne recule pas tant qu'aucune
    /// image n'a été montrée, si souvent qu'il recommence.
    until: Option<u64>,
    /// Le dessin demandé peut répondre « rien de neuf ».
    quiet: bool,
    /// Une image du moteur est à l'écran.
    shown: bool,
    /// Image à acquitter : génération, montrée ou laissée.
    owed: Option<(u32, bool)>,
    /// La dernière image a été laissée.
    left: bool,
    /// Du contenu a pu sortir depuis le dernier oubli, même en partie : un
    /// oubli est dû.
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
    /// Durée d'une copie, de la demande à l'issue : la dernière, ou les trois
    /// quarts de ce qui était retenu si c'est plus.
    copy: u64,
    /// De même, pour dire une zone peinte en place.
    say: u64,
    /// La plateforme sait partager, et rien ne l'a refusé dans cette séance.
    shares: bool,
    /// Une zone dite a été refusée depuis la dernière image montrée.
    refused: bool,
    /// Une projection est restée, et c'est dit.
    remains: bool,
    /// Plus petite génération que la prochaine image peut porter.
    floor: u32,
    /// Ressource de la dernière image montrée.
    on_screen: u32,
    beat: u64,
    keep: u64,
    /// Le signe de vie en cours : sa réponse, au plus tard.
    sign: Option<u64>,
    failures: u32,
    rest: u64,
    /// Remplissages arrêtés de suite par une fenêtre fermée ou protégée.
    cuts: u32,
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
            copy: 0,
            say: 0,
            shares: false,
            refused: false,
            remains: false,
            floor: 1,
            on_screen: 0,
            beat: 0,
            keep: 0,
            sign: None,
            failures: 0,
            rest: 0,
            cuts: 0,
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
            self.cuts = 0;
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
        let painter = self.painter(exit, able, owner)?;
        if painter == Painter::Processor {
            // Son image couvre celle du moteur, qui est donc « laissée » : il
            // en refera une, même si rien d'autre ne change.
            self.frame.shown = false;
            self.frame.left = false;
            if let Some((_, shown)) = &mut self.frame.owed {
                *shown = false;
            }
        }
        exit.follow(self.frame.trusted);
        Ok(painter)
    }

    fn painter(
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
        let closed = self.frame.sources.iter().any(|(_, w)| !exit.has(*w));
        let secret = !exit.is_open() && !exit.is_shut();
        if self.frame.filling && (closed || secret) {
            self.cut();
            self.stop(exit, now);
            return Ok(Painter::Processor);
        }
        if !able || !self.is_on() || !exit.is_open() || self.size != exit.screen() {
            self.stop(exit, now);
            return Ok(Painter::Processor);
        }
        let step = match self.phase {
            // Une fenêtre fermée quitte le moteur même pendant un repos.
            Phase::Idle if self.lent && (now >= self.rest || closed) => {
                match self.describe(exit, owner, now)? {
                    Described::Image => self.compose(exit, now),
                    Described::Fill => Ok(Painter::Processor),
                    // La description a fermé la porte.
                    Described::Unfit if !exit.is_open() => {
                        self.stop(exit, now);
                        Ok(Painter::Processor)
                    }
                    Described::Unfit => {
                        self.pause(exit, now, REST_MS);
                        Ok(Painter::Processor)
                    }
                    Described::Same => self.beat(exit, now).map(|()| Painter::Engine),
                }
            }
            Phase::Making | Phase::Asked => self.compose(exit, now),
            Phase::Idle | Phase::Closed => Ok(Painter::Processor),
        };
        Ok(step.unwrap_or_else(|fault| {
            self.fail(exit, fault);
            Painter::Processor
        }))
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

    /// Une fenêtre s'est fermée, ou protégée, en plein remplissage : pas
    /// d'exception à l'arrêt, puis tout recommence. Ce n'est pas un échec, mais
    /// il y a une borne.
    fn cut(&mut self) {
        self.cuts = self.cuts.saturating_add(1);
        if self.cuts > MAX_CUTS && self.failures < MAX_FAILURES {
            self.failures = MAX_FAILURES;
            self.state = EngineState::GivenUp;
            self.news.push(EngineNews::GivenUp);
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
        exit.follow(false);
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
                Phase::Making | Phase::Asked if self.frame.late.is_none() => self.fill(exit, now),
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

    /// Un pas derrière l'image du processeur : la suite du remplissage, ou la
    /// fin d'une demande que l'écran n'attend plus.
    fn fill(&mut self, exit: &mut Exit<'_, '_, '_>, now: u64) -> Result<Step, EngineFault> {
        let asked = self.phase == Phase::Asked;
        if asked && (self.taken || !self.ask.entrusts()) {
            return self.exchange(exit);
        }
        if !exit.is_open() {
            // Le tour suivant commence par l'arrêt.
            return Ok(Step::Wait);
        }
        if asked {
            self.exchange(exit)
        } else {
            self.next(exit, now)
        }
    }

    /// Le remplissage a passé sa borne, ou la demande en cours la sienne : une
    /// image, elle, a son échéance.
    fn is_over(&self, now: u64) -> bool {
        let asked = self.phase == Phase::Asked && self.frame.late.is_none();
        self.frame.until.is_some_and(|by| now >= by) || (asked && now >= self.deadline)
    }

    fn may_try(&self, exit: &Exit<'_, '_, '_>) -> bool {
        self.is_on() && self.failures < MAX_FAILURES && exit.is_open()
    }

    /// Avance l'image tant que le moteur répond, que le tour dure et que
    /// l'échéance tient. Sans échéance, il n'y a pas d'image en route : l'écran
    /// est au processeur, et rien n'est demandé ici ([`Accel::fill`]).
    fn compose(&mut self, exit: &mut Exit<'_, '_, '_>, start: u64) -> Result<Painter, EngineFault> {
        while let Some(late) = self.frame.late {
            let now = exit.now();
            if now >= late {
                self.miss(exit, now);
                return Ok(Painter::Processor);
            }
            if now.saturating_sub(start) >= TURN_MS {
                // Tout est confié : l'écran attend cette image.
                return Ok(Painter::Engine);
            }
            let step = if self.phase == Phase::Making {
                self.next(exit, now)?
            } else {
                self.exchange(exit)?
            };
            match step {
                Step::Done => {}
                Step::Wait => return Ok(Painter::Engine),
                Step::Yield => return Ok(Painter::Processor),
            }
        }
        // Montrée, ou rendue au processeur en route.
        Ok(if self.phase == Phase::Idle && self.frame.shown {
            Painter::Engine
        } else {
            Painter::Processor
        })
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
            // Une image à peindre, sans rien attendre du moteur.
            Phase::Making if self.frame.late.is_some() => Some(now),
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
        self.sign = None;
    }

    /// Envoie la demande en cours, ou en lit l'issue : un appel.
    /// Rien ne part une fois la borne passée.
    fn exchange(&mut self, exit: &mut Exit<'_, '_, '_>) -> Result<Step, EngineFault> {
        let now = exit.now();
        if self.is_over(now) {
            return Err(EngineFault::Late);
        }
        if let Ask::Update { number, .. } | Ask::Damage { number, .. } = self.ask
            && !self.taken
            && self.is_spoiled(exit, number)
        {
            // Préparée pour une fenêtre fermée depuis : elle ne part pas, et
            // l'image, à qui elle manque, est au processeur.
            exit.wipe();
            self.behind(now);
            self.phase = Phase::Making;
            return Ok(Step::Done);
        }
        let answer = if self.taken {
            exit.outcome()?
        } else {
            exit.send(self.ask)?
        };
        let now = exit.now();
        let before = self.taken;
        let outcome = answer.map(|words| self.judge(self.ask, words, before));
        match outcome {
            // Prise, même trop tard : elle ne se demande pas deux fois.
            Some(Outcome::Pending) => self.taken = true,
            // Rien n'a changé : la même demande est à refaire.
            Some(Outcome::Busy) => self.taken = false,
            _ => {}
        }
        if let Some(Outcome::Lie | Outcome::Device(Residue::Mapped)) = outcome {
            // Un doute ne vieillit pas.
        } else if self.is_over(now) {
            return Err(EngineFault::Late);
        } else if self.is_late(now) {
            // Trop tard, quoi qu'il ait dit.
            return Ok(Step::Done);
        }
        match outcome {
            Some(Outcome::Pending) if !before => Ok(Step::Done),
            None | Some(Outcome::Pending | Outcome::Busy) => Ok(Step::Wait),
            Some(Outcome::Done(words)) => self.done(exit, words, now).map(|()| Step::Done),
            Some(refusal @ (Outcome::Apart | Outcome::Unsure)) => {
                self.part(refusal == Outcome::Unsure, now);
                Ok(Step::Done)
            }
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
            Ask::Surface { .. } | Ask::Forget(_) | Ask::Unshare(_) => {
                words[0] <= self.limits.budget
            }
            Ask::Wipe => words[0] >= u64::from(self.floor),
            Ask::Draw(_) => match Image::of(words, self.floor) {
                Ok(Some(image)) => image.generation < u32::MAX,
                // « Rien de neuf » : Jaspe sait s'il a confié du neuf.
                Ok(None) => self.frame.quiet,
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
                self.shares = exit.shares();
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
                self.frame.scene = core::mem::take(&mut self.frame.sent);
            }
            Ask::Draw(_) => {
                self.phase = Phase::Making;
                return self.drawn(exit, words, now);
            }
            Ask::Surface { .. } | Ask::Forget(_) | Ask::Unshare(_) => {
                self.left = words[0];
                self.phase = Phase::Making;
            }
            Ask::Share { number, size } => {
                self.phase = Phase::Making;
                let place = Shared::of(size).ok_or(EngineFault::Lied)?;
                if exit.map(number, place.bytes()) {
                    let to = Target {
                        number,
                        place,
                        buffer: 0,
                    };
                    let dirty = Vec::new();
                    self.frame.shared.push(Held { to, dirty });
                } else {
                    // Le moteur la croit partagée : elle ne se copie pas ainsi.
                    self.unshare(number);
                }
            }
            Ask::Damage { .. } => {
                self.phase = Phase::Making;
                let took = now.saturating_add(ASK_MS).saturating_sub(self.deadline);
                self.say = took.max(self.say.saturating_mul(3) / 4);
            }
            Ask::Update { .. } => {
                self.phase = Phase::Making;
                let took = now.saturating_add(ASK_MS).saturating_sub(self.deadline);
                self.copy = took.max(self.copy.saturating_mul(3) / 4);
            }
            Ask::Keep => self.phase = Phase::Making,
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
            if frame.late.is_some() {
                self.settle();
            } else {
                // L'image d'avant est couverte et déjà acquittée : rien ne la
                // ramène. Repartir de zéro, sans échec.
                self.pause(exit, now, 0);
            }
            return Ok(());
        };
        self.floor = image.generation.saturating_add(1);
        if frame.late.is_none() {
            // Trop tard : le processeur a l'écran.
            frame.owed = Some((image.generation, false));
            return Ok(());
        }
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
                self.refused = false;
                self.on_screen = image.resource;
                self.beat = now.saturating_add(BEAT_MS);
                self.state = EngineState::Ready;
                // Finie après l'échéance, la présentation ne l'annule pas : le
                // tour verra l'image manquée.
                let shown = exit.now();
                if self.is_over(shown) {
                    return Err(EngineFault::Late);
                }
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
        self.frame.until = None;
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
        let now = exit.now();
        let by = *self.sign.get_or_insert(now.saturating_add(ASK_MS));
        if now >= by {
            return Err(EngineFault::Late);
        }
        let answer = exit.send(Ask::Keep)?;
        let late = exit.now() >= by;
        match answer.map(|words| self.judge(Ask::Keep, words, false)) {
            // Un doute ne vieillit pas.
            Some(doubt @ (Outcome::Lie | Outcome::Device(Residue::Mapped))) => Err(doubt.into()),
            _ if late => Err(EngineFault::Late),
            Some(Outcome::Done(_)) => {
                self.keep = now.saturating_add(KEEP_MS);
                self.sign = None;
                Ok(())
            }
            None | Some(Outcome::Busy) => Ok(()),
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
                Some(t) if t.size == size && !self.is_spoiled(exit, t.number) => *t,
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
            // Chaque copie est un appel : petites, une seule les couvre.
            let around = [(l.damage.iter()).fold(Rect::default(), |all, d| all.union(d))];
            let mut shared = self.frame.shared.iter_mut();
            let shared = shared.find(|h| h.to.number == texture.number);
            let changed = if known != Some(&texture) {
                &whole
            } else if shared.is_none() && bytes(around[0].size()) <= SLICE && !around[0].is_empty()
            {
                &around
            } else {
                l.damage.as_slice()
            };
            for d in changed {
                zone = zone.union(&d.translate(l.rect.x0(), l.rect.y0()).intersect(&screen));
            }
            if let Some(held) = shared {
                changed.iter().for_each(|d| held.soil(*d));
            } else {
                changed.iter().for_each(|d| self.tiles(texture, *d, room));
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
        // Avant toute copie, ce qui ne sert plus : la scène sans lui, puis son
        // oubli.
        let frame = &mut self.frame;
        for t in before.iter().filter(|t| !frame.textures.contains(t)) {
            frame.work.push_front(Work::Forget(t.number));
        }
        if matches!(frame.work.front(), Some(Work::Forget(_))) {
            frame.work.push_front(Work::Trim);
        }
        let held = |n: u32| frame.textures.iter().any(|t| t.number == n);
        frame.sources.retain(|(n, _)| held(*n));
        frame.spoiled.clear();
        if !self.fits(&layers) {
            return Ok(Described::Unfit);
        }
        let mut wide = zone;
        for layer in changes(&self.frame.scene, &scene) {
            zone = zone.union(&layer.rect.intersect(&screen));
            wide = wide.union(&layer.footprint().intersect(&screen));
        }
        let frame = &mut self.frame;
        frame.next = scene;
        let clean = frame.shared.iter().all(|h| h.dirty.is_empty());
        if frame.next == frame.scene && frame.work.is_empty() && clean && frame.shown {
            if !self.share(exit, &layers) {
                return Ok(Described::Same);
            }
            // Rien ne presse ni ne change à l'écran, qui garde son image.
            self.frame.maybe = false;
            self.frame.late = Some(now.saturating_add(FRAME_MS));
            self.phase = Phase::Making;
            return Ok(Described::Image);
        }
        if !frame.shown {
            zone = screen;
        }
        if !zone.is_empty() {
            frame.entrusted = frame.entrusted.saturating_add(1);
        }
        frame.zone = frame.zone.union(&wide).union(&zone);
        frame.maybe = !frame.zone.is_empty();
        frame.trusted = true;
        let forgets = matches!(frame.work.front(), Some(Work::Trim));
        let (mut copies, mut copied) = (0_u64, 0_u64);
        for w in &frame.work {
            let more = match w {
                Work::Trim
                | Work::Forget(_)
                | Work::Share(_)
                | Work::Unshare(_)
                | Work::Say(..) => continue,
                Work::Create(_) => u64::MAX,
                Work::Fill(_, zone) => bytes(zone.size()),
            };
            copies = copies.saturating_add(1);
            copied = copied.saturating_add(more);
        }
        frame.filling = copied > SLICE;
        let zones = u64::try_from(few(&mut frame.shared)).unwrap_or(u64::MAX);
        let copying = copies.saturating_mul(self.copy);
        let saying = zones.saturating_mul(self.say);
        let short = copying.saturating_add(saying) <= COPIES_MS;
        if !short {
            // Rien ne la mesurera tant que l'écran est au processeur.
            self.say = self.say.saturating_mul(3) / 4;
        }
        let quick = !frame.filling && short && !forgets;
        self.behind(now);
        self.phase = Phase::Making;
        // Prendre et rendre retarderaient l'image : elle est au processeur.
        if self.share(exit, &layers) || !quick || !self.paint(exit, now) {
            return Ok(Described::Fill);
        }
        self.frame.late = Some(exit.now().saturating_add(FRAME_MS));
        Ok(Described::Image)
    }

    /// Peint **d'un seul geste** tout ce qui a changé dans les surfaces
    /// partagées : aucune application ne dessine entre-temps, et une image du
    /// moteur montre donc un seul état de chaque fenêtre. Les zones se disent
    /// ensuite. Faux : il en manque, et l'écran est au processeur.
    fn paint(&mut self, exit: &mut Exit<'_, '_, '_>, now: u64) -> bool {
        let shared = self.frame.shared.iter_mut();
        let all: Vec<_> = shared
            .map(|h| (h.to, core::mem::take(&mut h.dirty)))
            .collect();
        let mut whole = true;
        for (to, dirty) in all {
            let mut held = self.frame.textures.iter();
            let Some(t) = held.find(|t| t.number == to.number).copied() else {
                continue;
            };
            for zone in dirty {
                let mut good = true;
                for tile in self.split(zone, usize::MAX) {
                    match exit.paint(t.layer, t.size, tile, to) {
                        Ok(Some(sources)) => self.record(t.number, sources),
                        Ok(None) => good = false,
                        Err(Reclaimed) => {
                            // Le bureau continue sans.
                            if core::mem::take(&mut self.shares) {
                                self.news.push(EngineNews::Unshared);
                            }
                            self.release(exit, t.number);
                            good = false;
                        }
                    }
                    if !good {
                        break;
                    }
                }
                if !good {
                    self.spoil(t.number, now);
                    whole = false;
                    break;
                }
                self.frame.work.push_back(Work::Say(to, zone));
            }
        }
        whole
    }

    /// Cette surface porte désormais des pixels de ces fenêtres.
    fn record(&mut self, number: u32, sources: Vec<WindowId>) {
        for w in sources {
            if !self.frame.sources.contains(&(number, w)) {
                self.frame.sources.push((number, w));
            }
        }
    }

    /// Prépare les changements de partage que demande cette description, s'il y
    /// en a : partagées, les plus grandes fenêtres visibles, dans ce que la
    /// carte leur laisse ; rendue, toute autre. Prendre et rendre coûtent
    /// quelques dizaines de millisecondes : l'écran n'attend rien, ou passe au
    /// processeur.
    fn share(&mut self, exit: &mut Exit<'_, '_, '_>, layers: &[Layer]) -> bool {
        let screen = Rect::from_origin_size(Point::ORIGIN, self.size);
        let mut wanted: Vec<Texture> = Vec::new();
        if self.shares {
            for (rank, l) in layers.iter().enumerate() {
                let seen = l.rect.intersect(&screen);
                let above = layers.get(rank.saturating_add(1)..).unwrap_or(&[]);
                let texture = self.frame.textures.iter().find(|t| t.layer == l.id);
                if let Some(t) = texture
                    && is_seen(seen, above)
                    && t.bytes() >= SHARED_FLOOR
                    && exit.may_share(l.id)
                {
                    wanted.push(*t);
                }
            }
        }
        wanted.sort_by_key(|t| core::cmp::Reverse(t.bytes()));
        let mut left = Shared::budget(self.size);
        wanted.retain(|t| {
            let bytes = Shared::of(t.size).map_or(u64::MAX, |s| s.bytes());
            let fits = bytes <= left;
            if fits {
                left = left.saturating_sub(bytes);
            }
            fits
        });
        wanted.truncate(SHARED_MOST);
        let frame = &mut self.frame;
        let before = frame.work.len();
        let is = |t: &Texture, h: &Held| t.number == h.to.number;
        for h in &frame.shared {
            // Oubliée, elle est rendue avec le reste.
            if frame.textures.iter().any(|t| is(t, h)) && !wanted.iter().any(|t| is(t, h)) {
                frame.work.push_back(Work::Unshare(h.to.number));
            }
        }
        for t in wanted {
            if !frame.shared.iter().any(|h| is(&t, h)) {
                frame.work.push_back(Work::Share(t));
            }
        }
        if frame.work.len() == before {
            return false;
        }
        // Stable : la suite des tranches d'une surface ne change pas.
        frame.work.make_contiguous().sort_by_key(Work::rank);
        true
    }

    /// Une demande du partage n'a pas eu lieu : la surface se copiera, et le
    /// partage ne se redemande pas de la séance. Une zone refusée ne coûte que
    /// sa surface, refaite ; à la seconde sans image entre elles, tout se copie.
    fn part(&mut self, unsure: bool, now: u64) {
        self.phase = Phase::Making;
        let zone = matches!(self.ask, Ask::Damage { .. });
        self.shares &= zone && !self.refused;
        self.refused |= zone;
        match self.ask {
            Ask::Share { number, .. } if unsure => self.unshare(number),
            // Un moteur plus ancien : la même demande, sans le drapeau.
            Ask::Surface { number, .. } => {
                let mut held = self.frame.textures.iter();
                if let Some(t) = held.find(|t| t.number == number) {
                    self.frame.work.push_front(Work::Create(*t));
                }
            }
            // Peinte et pas prise, ou rendue de travers : la surface est à refaire.
            Ask::Damage { number, .. } | Ask::Unshare(number) => self.spoil(number, now),
            _ => {}
        }
    }

    /// Cette surface est à rendre avant toute autre demande ; le partage ne se
    /// redemande pas de la séance.
    fn unshare(&mut self, number: u32) {
        self.shares = false;
        self.frame.work.push_front(Work::Unshare(number));
    }

    /// Un morceau manque à cette surface : la prochaine description l'oubliera
    /// ou la refera, et l'image de ce tour est au processeur.
    fn spoil(&mut self, number: u32, now: u64) {
        self.frame.spoiled.push(number);
        self.behind(now);
    }

    /// Le bureau ne peint plus dans cette surface : sa projection est retirée,
    /// avant que le moteur ne reprenne la mémoire. Rend ce qui n'y était pas
    /// encore peint.
    fn release(&mut self, exit: &mut Exit<'_, '_, '_>, number: u32) -> Vec<Rect> {
        let mut held = self.frame.shared.iter();
        let Some(rank) = held.position(|h| h.to.number == number) else {
            return Vec::new();
        };
        let held = self.frame.shared.remove(rank);
        if !exit.unmap(Some(number)) {
            self.remains();
        }
        held.dirty
    }

    /// Toutes les projections retirées, le transfert effacé.
    fn retire(&mut self, exit: &mut Exit<'_, '_, '_>) {
        let held = !self.frame.shared.is_empty();
        self.frame.shared.clear();
        if !exit.retire(held) {
            self.remains();
        }
    }

    /// Le retrait d'une projection n'est pas confirmé. **Il n'est jamais tenu
    /// pour fait** : plus rien n'est peint dans la mémoire du moteur, qui ne
    /// sert plus jusqu'au prochain démarrage du bureau, et c'est dit. L'arrêt
    /// garde son ordre : l'oubli, puis l'image du processeur.
    fn remains(&mut self) {
        self.shares = false;
        let told = core::mem::replace(&mut self.remains, true);
        if !told && self.right == Acceleration::Condemned {
            // Condamné pour autre chose : ceci se dit aussi.
            self.news.push(EngineNews::Failed(EngineFault::Held));
        }
        self.condemn(EngineFault::Held);
    }

    /// Cette scène tient-elle dans ce que le moteur a annoncé ? Les surfaces
    /// remplacées seront oubliées avant.
    fn fits(&self, layers: &[Layer]) -> bool {
        let side = |v: u32| (1..=MAX_SIDE).contains(&v);
        let weight = |all: bool| {
            let held = self.frame.textures.iter();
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
        }) && count(false) <= places.saturating_sub(SYSTEM_PLACES)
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
        for tile in self.split(zone, room.min(usize::try_from(SLICE / 4).unwrap_or(room))) {
            self.frame.work.push_back(Work::Fill(texture, tile));
        }
    }

    /// Les morceaux de `zone`, d'au plus `words` pixels, qui tiennent dans le
    /// brouillon du bureau.
    fn split(&self, zone: Rect, words: usize) -> Vec<Rect> {
        let slack = u32::from(crate::MAX_SCALE).saturating_mul(2);
        let side = |v: u32| v.saturating_sub(slack).max(1);
        let words = u32::try_from(words).unwrap_or(u32::MAX).max(1);
        let width = zone.width().min(side(self.size.width)).min(words).max(1);
        let rows = words.checked_div(width).unwrap_or(1).max(1);
        let height = side(self.size.height).min(rows);
        let step = |v: u32| usize::try_from(v).unwrap_or(1).max(1);
        let mut out = Vec::new();
        for y in (zone.y0()..zone.y1()).step_by(step(height)) {
            for x in (zone.x0()..zone.x1()).step_by(step(width)) {
                let tile = Rect::from_origin_size(Point::new(x, y), Size::new(width, height));
                out.push(tile.intersect(&zone));
            }
        }
        out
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
                protected: self.shares && !exit.may_share(t.layer),
            },
            // Protégée depuis, ou refusée : elle se copie.
            Some(Work::Share(t)) if !self.shares || !exit.may_share(t.layer) => {
                return Ok(Step::Done);
            }
            Some(Work::Share(t)) => Ask::Share {
                number: t.number,
                size: t.size,
            },
            Some(Work::Unshare(number)) => {
                // Ce qui n'y était pas peint se copiera, une fois rendue.
                let left = self.release(exit, number);
                let mut held = self.frame.textures.iter();
                if let Some(t) = held.find(|t| t.number == number).copied() {
                    let room = exit.room();
                    left.iter().for_each(|d| self.tiles(t, *d, room));
                }
                Ask::Unshare(number)
            }
            Some(Work::Say(to, zone)) => Ask::Damage {
                number: to.number,
                buffer: to.buffer,
                zone,
            },
            Some(Work::Fill(t, zone)) => {
                let mut shared = self.frame.shared.iter_mut();
                if let Some(held) = shared.find(|h| h.to.number == t.number) {
                    // Partagée depuis : peinte avec le reste, à la prochaine
                    // description.
                    held.soil(zone);
                    return Ok(Step::Done);
                }
                let painted = if self.is_spoiled(exit, t.number) {
                    None
                } else {
                    exit.pixels(t.layer, t.size, zone)
                };
                let Some(sources) = painted else {
                    // Fermée, d'une autre taille, ou cachée : la prochaine
                    // description oubliera ou refera sa surface.
                    self.spoil(t.number, now);
                    return Ok(Step::Done);
                };
                self.record(t.number, sources);
                Ask::Update {
                    number: t.number,
                    zone,
                }
            }
            Some(Work::Trim) => {
                let held = |l: &&SceneLayer| {
                    let mut kept = self.frame.textures.iter();
                    kept.any(|t| t.number == l.surface)
                };
                let kept = self.frame.scene.iter().filter(held).copied().collect();
                self.describe_as(exit, kept)?
            }
            Some(Work::Forget(number)) => {
                self.release(exit, number);
                Ask::Forget(number)
            }
            None if self.frame.late.is_none() => {
                // Tout est parti : l'écran est à décrire de nouveau, et
                // l'image ne demandera que ce qui a changé depuis.
                self.phase = Phase::Idle;
                // Des copies manquent ? Il n'a pas abouti.
                if core::mem::take(&mut self.frame.filling) && self.frame.spoiled.is_empty() {
                    self.cuts = 0;
                }
                return Ok(Step::Done);
            }
            None if self.frame.next != self.frame.scene => {
                let next = self.frame.next.clone();
                self.describe_as(exit, next)?
            }
            // Rien de cela n'est à l'écran : pas d'image à demander.
            None if !self.frame.maybe && !self.frame.left => {
                self.settle();
                return Ok(Step::Done);
            }
            None => {
                let frame = &mut self.frame;
                frame.quiet = frame.shown && !frame.left && frame.entrusted == frame.seen;
                // La carte lit les tampons peints jusqu'à la bonne issue de ce
                // dessin : la suite se peint dans l'autre.
                for h in &mut frame.shared {
                    h.to.buffer = h.to.buffer.saturating_add(1) % BUFFERS;
                }
                Ask::Draw(frame.owed.take())
            }
        };
        self.ask(ask, now, ASK_MS);
        Ok(Step::Done)
    }

    /// Écrit cette scène, à demander.
    fn describe_as(
        &mut self,
        exit: &mut Exit<'_, '_, '_>,
        scene: Vec<SceneLayer>,
    ) -> Result<Ask, EngineFault> {
        if !exit.scene(&scene) {
            return Err(EngineFault::Unsupported);
        }
        self.frame.sent = scene;
        Ok(Ask::Scene(self.frame.sent.len()))
    }

    /// Cette surface ne peut plus servir : une copie manque, ou une fenêtre dont
    /// elle porte des pixels s'est fermée.
    fn is_spoiled(&self, exit: &Exit<'_, '_, '_>, number: u32) -> bool {
        let mut sources = self.frame.sources.iter();
        self.frame.spoiled.contains(&number) || sources.any(|(n, w)| *n == number && !exit.has(*w))
    }

    /// Ce qui reste à faire se fera derrière l'image du processeur.
    const fn behind(&mut self, now: u64) {
        self.frame.late = None;
        if self.frame.until.is_none() {
            self.frame.until = Some(now.saturating_add(FILL_MS));
        }
    }

    /// Retire les projections, efface le transfert et demande au moteur de tout
    /// oublier ; le processeur reprend l'écran.
    fn start_wipe(&mut self, exit: &mut Exit<'_, '_, '_>, now: u64) {
        self.retire(exit);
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
        self.rest = self.rest.max(now.saturating_add(rest));
    }

    /// Une image manquée, petites copies comprises : elle est au processeur, et
    /// c'est un échec. Le moteur garde ce qu'il a, et finit derrière. Le
    /// dernier échec est un arrêt.
    fn miss(&mut self, exit: &mut Exit<'_, '_, '_>, now: u64) {
        self.behind(now);
        self.count(EngineFault::Late, now);
        // Le repos n'est pas du remplissage.
        self.frame.until = Some(self.rest.saturating_add(FILL_MS));
        if self.failures >= MAX_FAILURES {
            self.stop(exit, now);
        }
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
        self.retire(exit);
        self.phase = Phase::Closed;
        self.lent = false;
        self.closing = false;
        self.frame = Frame::default();
    }
}

impl From<Outcome> for EngineFault {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Refused | Outcome::Full | Outcome::Apart | Outcome::Unsure => Self::Refused,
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

/// Combien de zones à dire pour cette image, une fois réunies s'il le faut.
fn few(shared: &mut [Held]) -> usize {
    let count = |shared: &[Held]| shared.iter().map(|h| h.dirty.len()).sum();
    if count(shared) > SHARED_ZONES {
        shared.iter_mut().for_each(Held::gather);
    }
    count(shared)
}

/// Reste-t-il quelque chose à voir de `seen`, derrière toutes ces couches
/// ensemble ? Trop morcelé pour le dire : oui.
fn is_seen(seen: Rect, above: &[Layer]) -> bool {
    const PIECES: usize = 64;
    let mut left = alloc::vec![seen];
    for a in above {
        left = left.iter().flat_map(|r| r.without(&a.rect)).collect();
        left.retain(|r| !r.is_empty());
        if left.len() > PIECES {
            return true;
        }
    }
    left.iter().any(|r| !r.is_empty())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(x0: i32, y0: i32, x1: i32, y1: i32) -> Layer {
        Layer {
            id: LayerId::Panel,
            rect: Rect::from_ltrb(x0, y0, x1, y1),
            opacity: 255,
            damage: Vec::new(),
            system: false,
        }
    }

    #[test]
    fn several_layers_hide_a_window_together() {
        let window = Rect::from_ltrb(10, 10, 110, 90);
        let (left, right) = (layer(0, 0, 60, 100), layer(60, 0, 120, 100));
        assert!(is_seen(window, &[]));
        assert!(is_seen(window, core::slice::from_ref(&left)));
        assert!(!is_seen(window, &[left.clone(), right]));
        // Une colonne reste entre les deux.
        assert!(is_seen(window, &[left, layer(61, 0, 120, 100)]));
        assert!(!is_seen(Rect::default(), &[]), "hors de l'écran");
        // Trop morcelé pour le dire : elle se voit.
        let dots: Vec<_> = (0..40)
            .map(|n| layer(11 + n * 2, 20, 12 + n * 2, 21))
            .collect();
        assert!(is_seen(window, &dots));
    }

    /// Au-delà de quatre, une seule zone couvre tout, avant d'être peinte.
    #[test]
    fn the_zones_of_a_shared_surface_are_few() {
        let held = || Held {
            to: Target {
                number: 1,
                place: Shared {
                    stride: 64,
                    step: 4096,
                },
                buffer: 0,
            },
            dirty: Vec::new(),
        };
        let mut all = [held(), held(), held()];
        let mut held = held();
        let dot = |n: i32| Rect::from_ltrb(n * 10, n * 10, n * 10 + 1, n * 10 + 1);
        held.soil(Rect::default());
        assert!(held.dirty.is_empty());
        for n in 0..4 {
            held.soil(dot(n));
            held.soil(dot(n));
        }
        assert_eq!(held.dirty.len(), 4);
        held.soil(dot(4));
        assert_eq!(held.dirty, [Rect::from_ltrb(0, 0, 41, 41)]);
        // De même pour toutes ensemble : quatre passent, cinq se réunissent.
        all[0].soil(dot(0));
        all[0].soil(dot(1));
        all[1].soil(dot(2));
        all[1].soil(dot(3));
        assert_eq!(few(&mut all), 4);
        all[1].soil(dot(4));
        assert_eq!(few(&mut all), 2);
        assert_eq!(all[0].dirty, [Rect::from_ltrb(0, 0, 11, 11)]);
        assert_eq!(all[1].dirty, [Rect::from_ltrb(20, 20, 41, 41)]);
    }
}
