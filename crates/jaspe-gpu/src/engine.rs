//! Le moteur de rendu par carte graphique (Opale), vu du compositeur : la
//! voie qui porte les mots du protocole de scène, sans dépendre d'un noyau
//! ([`Engine`]), et ces mots ([`Ask`], [`Outcome`], [`SceneLayer`]).
//!
//! Le moteur est **moins fiable que le bureau** : il ne reçoit que des
//! copies, dans une mémoire de transfert qu'il ne peut que lire, et rien de
//! ce qu'il répond n'est cru sans être jugé ici. Le repli (le rendu sur
//! processeur) ne dépend jamais de lui.

use jaspe_geom::Rect;

use crate::Fault;

/// Étiquette des messages.
pub const LABEL: u32 = 0x4F50_0001;
/// Demander l'issue de la demande prise.
pub const OP_RESULT: u64 = 2;
/// Ouvrir une séance.
pub const OP_OPEN: u64 = 3;
/// Dessiner la scène.
pub const OP_DRAW: u64 = 4;
/// Fermer la séance.
pub const OP_CLOSE: u64 = 5;
/// Garder la séance.
pub const OP_KEEP: u64 = 6;
/// Prêter la mémoire de transfert.
pub const OP_TRANSFER: u64 = 7;
/// Créer une surface.
pub const OP_SURFACE: u64 = 8;
/// Copier une zone du transfert dans une surface.
pub const OP_UPDATE: u64 = 9;
/// Oublier une surface.
pub const OP_FORGET: u64 = 10;
/// Remplacer la scène.
pub const OP_SCENE: u64 = 11;
/// Tout oublier, sans fermer la séance.
pub const OP_WIPE: u64 = 12;

/// Fait.
pub const STATUS_OK: u64 = 0;
/// Refusé : le mot 1 dit le motif.
pub const STATUS_BAD_REQUEST: u64 = 1;
/// Pas d'accélération sur cette machine.
pub const STATUS_NONE: u64 = 2;
/// Refusé par la carte : la séance est finie, le mot 1 dit ce qui reste
/// ([`Residue`]).
pub const STATUS_DEVICE: u64 = 3;
/// Demande prise : son issue est à demander.
pub const STATUS_PENDING: u64 = 4;
/// Séance d'un autre, ou aucune sortie libre.
pub const STATUS_BUSY: u64 = 5;

/// Motif : plus de place pour une surface.
pub const REASON_PLACES: u64 = 6;
/// Motif : plus d'octets de carte.
pub const REASON_BUDGET: u64 = 7;

/// Surfaces gardées au système, sur celles que le moteur annonce.
pub const SYSTEM_PLACES: usize = 8;
/// Côté d'une surface, au plus.
pub const MAX_SIDE: u32 = 4096;
/// Mots de 32 bits d'une couche.
pub const LAYER_WORDS: usize = 10;

/// Propriétaire : le système.
pub const OWNER_SYSTEM: u32 = 0;
/// Propriétaire : le bureau lui-même (fond, lanceur, sélecteur).
pub const OWNER_DESKTOP: u32 = u32::MAX;

/// Ce qui part avec une demande, outre ses quatre mots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joined {
    /// Rien.
    Nothing,
    /// Un double de la page témoin de vie (`READ`, `MAP`, `TRANSFER`).
    Witness,
    /// Un double de la mémoire de transfert, **sans droit d'écrire**.
    Transfer,
}

/// L'appel n'a pas abouti : le moteur est mort, ou la liaison a échoué. Rien ne
/// dit ce qu'il garde.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unreachable;

/// La voie vers le moteur. **Aucune de ces fonctions n'attend** plus de
/// quelques millisecondes : le bureau continue sans lui.
pub trait Engine {
    /// Envoie les mots `words` et rend la première réponse ; `None` : pas
    /// remise (moteur occupé), à renvoyer telle quelle.
    ///
    /// # Errors
    /// [`Unreachable`].
    fn send(&mut self, words: [u64; 4], joined: Joined) -> Result<Option<[u64; 4]>, Unreachable>;

    /// L'issue de la dernière demande prise ([`OP_RESULT`]) ; `None` : pas
    /// encore.
    ///
    /// # Errors
    /// [`Unreachable`].
    fn outcome(&mut self) -> Result<Option<[u64; 4]>, Unreachable>;

    /// Taille de la mémoire de transfert, en mots de 32 bits.
    fn room(&self) -> usize;

    /// Écrit `words` dans la mémoire de transfert à partir du mot `at` ; ce
    /// qui n'y tient pas est ignoré.
    fn write(&mut self, at: usize, words: &[u32]);

    /// Met à zéro toute la mémoire de transfert, par une écriture que le
    /// compilateur ne retire pas.
    fn wipe(&mut self);

    /// Le moteur vit-il, pour ce que la plateforme en sait **sans
    /// l'appeler** ? Vu à chaque tour : c'est ce qui rend bref le noir que le
    /// pilote montre à sa mort. Par défaut : oui.
    fn is_alive(&mut self) -> bool {
        true
    }
}

/// Pourquoi une image du moteur n'a pas été montrée par le pilote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlobFault {
    /// Le moteur l'a reprise : l'écran n'a pas changé.
    Taken,
    /// L'offre est finie : l'écran est noir, ou va l'être.
    Gone,
    /// Le pilote lui-même.
    Card(Fault),
}

/// Ombre portée d'une couche, tirée hors de son rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shadow {
    /// 1 à 255.
    pub strength: u8,
    /// 16, 32 ou 64 pixels.
    pub reach: u8,
    /// Décalage vers le bas, en pixels.
    pub drop: u8,
}

/// Une couche de la scène, toujours une surface de même taille.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneLayer {
    /// Numéro stable d'une scène à l'autre, non nul.
    pub id: u32,
    /// [`OWNER_SYSTEM`], [`OWNER_DESKTOP`] ou le rang d'une application.
    pub owner: u32,
    /// Où elle est à l'écran ; elle peut déborder.
    pub rect: Rect,
    /// Numéro de sa surface.
    pub surface: u32,
    /// Son ombre.
    pub shadow: Option<Shadow>,
}

impl SceneLayer {
    /// Ce qu'elle peut toucher à l'écran, ombre comprise, au plus large.
    #[must_use]
    pub fn footprint(&self) -> Rect {
        let Some(s) = self.shadow else {
            return self.rect;
        };
        let (reach, drop) = (i32::from(s.reach), i32::from(s.drop));
        let r = self.rect;
        Rect::from_ltrb(
            r.x0().saturating_sub(reach),
            r.y0().saturating_sub(reach),
            r.x1().saturating_add(reach),
            r.y1().saturating_add(reach).saturating_add(drop),
        )
    }

    /// Ses mots, tels que le moteur les lit : opaque et sans verre, aucune
    /// surface de Jaspe n'étant translucide.
    #[must_use]
    pub fn words(&self) -> [u32; LAYER_WORDS] {
        let shadow = self
            .shadow
            .map_or(0, |s| u32::from_le_bytes([s.strength, s.reach, s.drop, 0]));
        [
            self.id,
            self.owner,
            self.rect.x0().cast_unsigned(),
            self.rect.y0().cast_unsigned(),
            self.rect.width(),
            self.rect.height(),
            1,
            self.surface,
            255,
            shadow,
        ]
    }
}

/// Une demande.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Ouvrir une séance pour un écran de cette taille.
    Open(jaspe_geom::Size),
    /// Prêter la mémoire de transfert, de tant de mots de 32 bits.
    Lend(usize),
    /// Créer une surface.
    Surface {
        /// Son numéro.
        number: u32,
        /// À qui.
        owner: u32,
        /// Sa taille.
        size: jaspe_geom::Size,
    },
    /// Copier le début du transfert, rangée contre rangée, dans une zone.
    Update {
        /// La surface.
        number: u32,
        /// La zone, dans son repère.
        zone: Rect,
    },
    /// Oublier une surface.
    Forget(u32),
    /// La scène de tant de couches, au début du transfert.
    Scene(usize),
    /// Dessiner ; l'image d'avant (génération) a été montrée, ou laissée.
    Draw(Option<(u32, bool)>),
    /// Garder la séance.
    Keep,
    /// Tout oublier.
    Wipe,
    /// Fermer la séance. Cela n'efface rien chez la carte.
    Close,
}

const fn pair(low: u32, high: u32) -> u64 {
    low as u64 | (high as u64) << 32
}

/// Un rectangle en un mot : quatre `u16`, `x0` en bas ; vide : 0.
#[must_use]
pub fn pack(rect: Rect) -> u64 {
    // Écrêté d'abord, jugé vide ensuite, comme le pilote.
    let edge = |v: i32| u64::from(u16::try_from(v.clamp(0, 16_384)).unwrap_or(0));
    let (x0, y0) = (edge(rect.x0()), edge(rect.y0()));
    let (x1, y1) = (edge(rect.x1()), edge(rect.y1()));
    if x0 >= x1 || y0 >= y1 {
        return 0;
    }
    x0 | y0 << 16 | x1 << 32 | y1 << 48
}

/// Le rectangle d'un mot ; vide s'il ne dit rien de sensé.
#[must_use]
pub fn unpack(word: u64) -> Rect {
    let edge = |shift: u32| i32::try_from(word >> shift & 0xFFFF).unwrap_or(0);
    Rect::from_ltrb(edge(0), edge(16), edge(32), edge(48))
}

impl Ask {
    /// Ses quatre mots.
    #[must_use]
    pub fn words(&self) -> [u64; 4] {
        match *self {
            Self::Open(size) => [OP_OPEN, size.width.into(), size.height.into(), 0],
            Self::Lend(room) => [OP_TRANSFER, (room as u64).saturating_mul(4), 0, 0],
            Self::Surface {
                number,
                owner,
                size,
            } => [
                OP_SURFACE,
                pair(number, owner),
                pair(size.width, size.height),
                0,
            ],
            Self::Update { number, zone } => [
                OP_UPDATE,
                pair(number, zone.width().saturating_mul(4)),
                pack(zone),
                0,
            ],
            Self::Forget(number) => [OP_FORGET, number.into(), 0, 0],
            Self::Scene(layers) => [OP_SCENE, layers as u64, 0xFF00_0000, 0],
            Self::Draw(before) => {
                let (generation, shown) = before.unwrap_or((0, true));
                [OP_DRAW, generation.into(), u64::from(!shown), 0]
            }
            Self::Keep => [OP_KEEP, 0, 0, 0],
            Self::Wipe => [OP_WIPE, 0, 0, 0],
            Self::Close => [OP_CLOSE, 0, 0, 0],
        }
    }

    /// Ce qui part avec elle.
    #[must_use]
    pub const fn joined(&self) -> Joined {
        match self {
            Self::Open(_) => Joined::Witness,
            Self::Lend(_) => Joined::Transfer,
            _ => Joined::Nothing,
        }
    }
}

/// Une image remise par le moteur, telle qu'il la dit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image {
    /// Sa ressource : le pilote la juge.
    pub resource: u32,
    /// Sa génération, non nulle.
    pub generation: u32,
    /// Ce qui a changé, dit le moteur.
    pub zone: Rect,
}

/// Une réponse du moteur, jugée selon la demande ([`Ask::judge`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Fait ; ces mots sont dans leurs bornes.
    Done([u64; 3]),
    /// Demande prise, l'issue viendra.
    Pending,
    /// Occupé : rien n'a changé, la même demande se refait.
    Busy,
    /// Plus de place pour une surface : rien n'a changé, la séance vit.
    Full,
    /// Une demande refusée ; la séance vit encore, mais ne sert plus.
    Refused,
    /// Le moteur n'a pas, ou plus, de séance.
    NoSession,
    /// La carte en faute : la séance est finie, et voici ce qui reste. La
    /// demande a pu être faite en partie.
    Device(Residue),
    /// Pas d'accélération sur cette machine.
    Never,
    /// Une réponse que le protocole ne permet pas.
    Lie,
}

/// Ce que dit un refus de la carte ([`STATUS_DEVICE`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Residue {
    /// Rien de plus à en dire.
    Unsaid,
    /// La carte, son pilote ou l'hôte a refusé, ou s'est tu.
    Card,
    /// Une sortie n'a pas été reprise au pilote, qui peut encore la montrer.
    Output,
    /// La mémoire de transfert est peut-être **encore projetée** chez lui :
    /// seule sa mort la retire.
    Mapped,
    /// Plus aucune génération à donner.
    Spent,
    /// Copie trop longue, ou client tenu pour mort.
    TooLong,
}

impl Residue {
    const fn of(word: u64) -> Option<Self> {
        Some(match word {
            0 => Self::Unsaid,
            1 => Self::Card,
            2 => Self::Output,
            3 => Self::Mapped,
            4 => Self::Spent,
            5 => Self::TooLong,
            _ => return None,
        })
    }
}

/// Octets de surfaces qu'un moteur peut annoncer, au plus.
const MAX_BUDGET: u64 = 256 << 20;
/// Octets qu'une surface peut toujours atteindre.
const SURFACE_FLOOR: u64 = 8 << 20;

/// Une mémoire de transfert de `room` mots est-elle permise ? Des pages
/// entières, jusqu'à 64 Mio.
#[must_use]
pub fn is_transfer(room: usize) -> bool {
    let bytes = (room as u64).saturating_mul(4);
    (4096..=64 << 20).contains(&bytes) && bytes.is_multiple_of(4096)
}

/// Ce que le moteur a annoncé à l'ouverture, borné. Par défaut : rien.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    /// Octets de toutes les surfaces.
    pub budget: u64,
    /// Octets d'une surface.
    pub surface: u64,
    /// Surfaces à la fois.
    pub surfaces: u32,
    /// Couches d'une scène.
    pub layers: u32,
}

impl Limits {
    /// Octets des surfaces ordinaires : un huitième du budget n'est qu'au
    /// système.
    #[must_use]
    pub const fn ordinary(&self) -> u64 {
        self.budget.saturating_sub(self.budget / 8)
    }

    /// Les limites que disent les mots d'une ouverture pour un écran `size` ;
    /// `None` : hors de ce que le protocole permet.
    #[must_use]
    pub fn of([budget, surface, counts]: [u64; 3], size: jaspe_geom::Size) -> Option<Self> {
        let screen = u64::from(size.width)
            .saturating_mul(size.height.into())
            .saturating_mul(4);
        let (surfaces, layers) = (low(counts), low(counts >> 32));
        let count = |n: u32| (1..=64).contains(&n);
        let good = (screen..=screen.max(SURFACE_FLOOR)).contains(&surface)
            && (surface..=MAX_BUDGET).contains(&budget)
            && count(surfaces)
            && count(layers);
        good.then_some(Self {
            budget,
            surface,
            surfaces,
            layers,
        })
    }
}

fn low(word: u64) -> u32 {
    u32::try_from(word & 0xFFFF_FFFF).unwrap_or(0)
}

impl Ask {
    /// Porte-t-elle, ou fait-elle paraître, du contenu du bureau ?
    #[must_use]
    pub const fn entrusts(&self) -> bool {
        match self {
            Self::Surface { .. } | Self::Update { .. } | Self::Scene(_) | Self::Draw(_) => true,
            Self::Open(_)
            | Self::Lend(_)
            | Self::Forget(_)
            | Self::Keep
            | Self::Wipe
            | Self::Close => false,
        }
    }

    /// Juge ces quatre mots, première réponse ou issue (`taken`) d'une demande
    /// prise. Un refus vaut le même, qu'il vienne aussitôt ou avec l'issue.
    #[must_use]
    pub fn judge(&self, words: [u64; 4], taken: bool) -> Outcome {
        match words {
            // Seul OP_KEEP est fait aussitôt ; il n'a pas d'issue.
            [STATUS_OK, a, b, c] if taken != matches!(self, Self::Keep) => {
                if self.may_yield([a, b, c]) {
                    Outcome::Done([a, b, c])
                } else {
                    Outcome::Lie
                }
            }
            // L'issue, elle, est finie ou ne vient pas.
            [STATUS_PENDING, 0, 0, 0] if !taken && !matches!(self, Self::Keep) => Outcome::Pending,
            [STATUS_BUSY, 0, 0, 0] => Outcome::Busy,
            [STATUS_BAD_REQUEST, 0, 0, 0] => Outcome::NoSession,
            [STATUS_BAD_REQUEST, reason, rank, 0] if self.may_refuse(reason, rank) => {
                if matches!(reason, REASON_PLACES | REASON_BUDGET) {
                    Outcome::Full
                } else {
                    Outcome::Refused
                }
            }
            [STATUS_DEVICE, left, 0, 0] => match Residue::of(left) {
                Some(left) if self.may_leave(left) => Outcome::Device(left),
                _ => Outcome::Lie,
            },
            [STATUS_NONE, 0, 0, 0] if matches!(self, Self::Open(_)) => Outcome::Never,
            _ => Outcome::Lie,
        }
    }

    /// Le moteur peut-il refuser cette demande pour ce motif, à ce rang ? La
    /// forme (1), à toutes ; les autres, celles que nomme le protocole. Un rang
    /// n'accompagne que la couche refusée (9), et c'est une de celles envoyées.
    fn may_refuse(&self, reason: u64, rank: u64) -> bool {
        match (self, reason) {
            (Self::Scene(layers), 9) => rank < *layers as u64,
            (_, 1)
            | (Self::Open(_) | Self::Lend(_), 3)
            | (Self::Surface { .. }, 4 | 5 | REASON_PLACES | REASON_BUDGET)
            | (Self::Update { .. }, 2 | 4 | 5)
            | (Self::Forget(_), 4 | 8)
            | (Self::Scene(_), 2)
            | (Self::Draw(_), 10) => rank == 0,
            _ => false,
        }
    }

    /// Un refus de la carte à cette demande peut-il laisser cela ? Une sortie
    /// ou les générations : à qui y touche. Une copie : à qui en fait une.
    const fn may_leave(&self, left: Residue) -> bool {
        match left {
            Residue::Unsaid | Residue::Card | Residue::Mapped => true,
            Residue::Output | Residue::Spent => matches!(self, Self::Draw(_) | Self::Wipe),
            Residue::TooLong => matches!(self, Self::Update { .. }),
        }
    }

    /// Une issue heureuse peut-elle porter ces mots ?
    fn may_yield(&self, words: [u64; 3]) -> bool {
        match (self, words) {
            (Self::Open(size), _) => Limits::of(words, *size).is_some(),
            (Self::Surface { .. } | Self::Forget(_), [left, 0, 0]) => left <= MAX_BUDGET,
            (Self::Wipe, [next, 0, 0]) => (1..=u64::from(u32::MAX)).contains(&next),
            // L'image a son propre juge.
            (Self::Draw(_), _) => true,
            (_, words) => words == [0; 3],
        }
    }
}

/// Le moteur ment : ces mots ne disent aucune image possible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Impossible;

impl Image {
    /// L'image que disent les mots d'une issue de dessin. `Ok(None)` : rien
    /// de neuf ; à qui a demandé de juger si c'est possible. `Err` : ces mots
    /// ne disent aucune image possible, ou une génération plus petite que
    /// `floor`.
    ///
    /// # Errors
    /// [`Impossible`].
    pub fn of([name, zone, time]: [u64; 3], floor: u32) -> Result<Option<Self>, Impossible> {
        if [name, zone, time] == [0; 3] {
            return Ok(None);
        }
        let (resource, generation) = (low(name), low(name >> 32));
        if resource == 0 || generation == 0 || generation < floor || unpack(zone).is_empty() {
            return Err(Impossible);
        }
        Ok(Some(Self {
            resource,
            generation,
            zone: unpack(zone),
        }))
    }
}
