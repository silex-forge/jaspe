//! Un faux moteur de rendu : il lit les mêmes mots qu'Opale, compose la
//! scène en entiers, offre deux sorties à la fausse carte, et sur commande
//! meurt, se tait, tarde, refuse ou ment.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;

use jaspe_geom::{Rect, Size};

use crate::engine::{
    BUFFERS, Engine, Joined, LAYER_WORDS, MAX_SHARED, MAX_ZONES, Mapping, OP_CLOSE, OP_DAMAGE,
    OP_DRAW, OP_FORGET, OP_KEEP, OP_OPEN, OP_SCENE, OP_SHARE, OP_SURFACE, OP_TRANSFER, OP_UNSHARE,
    OP_UPDATE, OP_WIPE, OWNER_SYSTEM, REASON_BUDGET, REASON_PLACES, REASON_PROTECTED,
    REASON_SHARED, STATUS_BAD_REQUEST, STATUS_BUSY, STATUS_DEVICE, STATUS_OK, STATUS_PENDING,
    Shared, Unreachable, unpack,
};

/// Ce que le moteur offre au pilote, partagé avec la fausse carte.
#[derive(Debug, Default)]
pub struct Offers {
    /// Images offertes ; absente : reprise.
    pub(crate) images: BTreeMap<u32, Vec<u32>>,
    /// Une séance est ouverte.
    pub(crate) open: bool,
    /// Temps pris par les appels, en millisecondes ([`FakeEngine::pace`]).
    pub clock: u64,
    /// L'heure du banc d'essai, hors appels ; avec `clock`, celle du moteur.
    pub now: u64,
    /// L'heure de chaque demande envoyée, avant l'appel : son code, l'heure.
    pub sent: Vec<(u64, u64)>,
    /// Appels au moteur, tous comptés.
    pub calls: usize,
    /// Millisecondes que le pilote met à montrer une image du moteur.
    pub show_cost: u64,
    /// Ce qui s'est passé, dans l'ordre : demandes au moteur (leur numéro),
    /// présentations ordinaires (100) et images du moteur montrées (101).
    pub trace: Vec<u64>,
}

/// Dans [`Offers::trace`] : l'image de balayage présentée.
pub const PRESENTED: u64 = 100;
/// Dans [`Offers::trace`] : une image du moteur montrée.
pub const SHOWN: u64 = 101;
/// Dans [`Offers::trace`] : la projection d'une surface partagée retirée.
pub const UNMAPPED: u64 = 102;
/// Dans [`Offers::trace`] : un retrait que rien ne confirme.
pub const KEPT: u64 = 103;

/// Un travers du faux moteur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Il meurt sans répondre.
    Die,
    /// L'appel échoue ; lui vit, et garde tout ce qu'il a.
    Cut,
    /// Il prend la demande et ne dit plus jamais rien.
    Mute,
    /// L'issue ne vient qu'après tant de relances.
    Slow(u32),
    /// Il prend la demande, mais l'appel dure tant de millisecondes.
    Hold(u64),
    /// Il refuse aussitôt : état et motif.
    Refuse(u64, u64),
    /// Il rend pour issue ces mots, et n'a rien fait.
    Lie([u64; 4]),
}

struct Texture {
    owner: u32,
    size: Size,
    pixels: Vec<u32>,
    protected: bool,
    shared: bool,
}

/// Une mémoire prêtée au bureau : ses deux tampons, bout à bout.
struct Lent {
    place: Shared,
    pixels: Vec<u32>,
    /// Le bureau l'a projetée.
    mapped: bool,
    /// Le moteur l'a reprise : y écrire est une faute.
    revoked: bool,
}

/// Le faux moteur.
pub struct FakeEngine {
    offers: Rc<RefCell<Offers>>,
    transfer: Vec<u32>,
    lent: bool,
    size: Size,
    budget: usize,
    /// Octets de surfaces annoncés à l'ouverture.
    announced: u64,
    pace: u64,
    /// Millisecondes par Mio copié, et par image dessinée.
    copy: u64,
    draw: u64,
    /// L'heure où l'issue en cours sera là.
    ready: u64,
    surfaces: BTreeMap<u32, Texture>,
    scene: Vec<[u32; LAYER_WORDS]>,
    fresh: bool,
    generation: u32,
    /// Sorties dehors : ressource et génération.
    out: Vec<(u32, u32)>,
    outcome: Option<[u64; 4]>,
    late: u32,
    dead: bool,
    /// La plateforme sait sa mort.
    told: bool,
    mute: bool,
    trouble: Option<(u64, u32, Trouble)>,
    /// Il se dit occupé à toute demande de cette sorte.
    busy: Option<u64>,
    counts: BTreeMap<u64, u32>,
    /// Toute couleur jamais écrite dans le transfert ou une mémoire prêtée.
    received: BTreeSet<u32>,
    /// Il connaît les surfaces partagées ; la plateforme sait les projeter.
    shares: bool,
    /// Lui, pourtant, ne les connaît pas.
    old: bool,
    /// La plateforme ne sait plus projeter.
    unmappable: bool,
    lent_out: BTreeMap<u32, Lent>,
    /// La mémoire jointe à l'issue qui vient d'être lue.
    arrived: Option<u32>,
    /// Une issue de partage pas encore lue, et sa surface.
    owed: Option<u32>,
    /// Zones dites, pas encore dessinées : surface, tampon, zone.
    said: Vec<(u32, u32, Rect)>,
    /// Tampons que lit l'image demandée, jusqu'à ce que sa bonne issue soit lue.
    reading: Vec<(u32, u32)>,
    /// L'issue en cours est celle d'une image.
    drawing: bool,
    /// Ceux qu'a lus la dernière image, même finie.
    read: Vec<(u32, u32)>,
    /// Peintures dans un tampon que la carte lisait.
    torn: u32,
    /// Peintures dans un tampon que la dernière image a lu.
    reused: u32,
    /// Peintures reçues, bonnes ou non.
    paints: u32,
    /// Millisecondes que prend chacune.
    brush: u64,
    /// Le noyau ne confirme plus aucun retrait.
    stuck: bool,
    /// Surfaces partagées à la fois, au plus haut.
    most: usize,
    halfway: bool,
    peak: usize,
}

impl core::fmt::Debug for FakeEngine {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FakeEngine")
            .field("surfaces", &self.surfaces.len())
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

/// Les deux sorties.
const OUTPUTS: [u32; 2] = [41, 42];

const BAD: fn(u64) -> [u64; 4] = |reason| [STATUS_BAD_REQUEST, reason, 0, 0];

fn low(word: u64) -> u32 {
    (word & 0xFFFF_FFFF) as u32
}

impl FakeEngine {
    /// Un moteur dont la mémoire de transfert tient `room` mots.
    #[must_use]
    pub fn new(room: usize) -> Self {
        Self {
            offers: Rc::default(),
            transfer: vec![0; room],
            lent: false,
            size: Size::new(0, 0),
            budget: usize::MAX,
            announced: 0,
            pace: 0,
            copy: 0,
            draw: 0,
            ready: 0,
            surfaces: BTreeMap::new(),
            scene: Vec::new(),
            fresh: false,
            generation: 0,
            out: Vec::new(),
            outcome: None,
            late: 0,
            dead: false,
            told: false,
            mute: false,
            trouble: None,
            busy: None,
            counts: BTreeMap::new(),
            received: BTreeSet::new(),
            shares: false,
            old: false,
            unmappable: false,
            lent_out: BTreeMap::new(),
            arrived: None,
            owed: None,
            said: Vec::new(),
            reading: Vec::new(),
            drawing: false,
            read: Vec::new(),
            torn: 0,
            reused: 0,
            paints: 0,
            brush: 0,
            stuck: false,
            halfway: false,
            peak: 0,
            most: 0,
        }
    }

    /// Un moteur qui connaît les surfaces partagées.
    pub const fn sharing(&mut self) {
        self.shares = true;
    }

    /// Un moteur plus ancien, derrière une plateforme qui sait projeter.
    pub const fn older(&mut self) {
        self.shares = true;
        self.old = true;
    }

    /// La plateforme refuse désormais de projeter.
    pub const fn unmappable(&mut self) {
        self.unmappable = true;
    }

    /// Le noyau ne confirme plus le retrait d'une projection.
    pub const fn stuck(&mut self) {
        self.stuck = true;
    }

    /// Projeter s'arrête désormais en route, et le retrait n'est pas confirmé.
    pub const fn halfway(&mut self) {
        self.halfway = true;
        self.stuck = true;
    }

    /// Zones en attente, au plus haut.
    #[must_use]
    pub const fn waiting(&self) -> usize {
        self.peak
    }

    /// Chaque peinture en place prend `ms` millisecondes.
    pub const fn brush(&mut self, ms: u64) {
        self.brush = ms;
    }

    /// Il reprend toutes les mémoires prêtées, sans prévenir.
    pub fn revoke(&mut self) {
        for lent in self.lent_out.values_mut() {
            lent.revoked = true;
        }
    }

    /// Surfaces partagées, à cet instant et au plus haut.
    #[must_use]
    pub fn shared(&self) -> (usize, usize) {
        (self.sharers().count(), self.most)
    }

    /// Projections que tient le bureau.
    #[must_use]
    pub fn mapped(&self) -> usize {
        self.lent_out.values().filter(|l| l.mapped).count()
    }

    /// Peintures dans un tampon que la carte lisait : l'image demandée, son
    /// issue pas encore lue. Le protocole l'interdit.
    #[must_use]
    pub const fn torn(&self) -> u32 {
        self.torn
    }

    /// Peintures dans un tampon que la dernière image a lu, même finie. Le
    /// protocole le permet ; Jaspe alterne, et n'en fait aucune.
    #[must_use]
    pub const fn reused(&self) -> u32 {
        self.reused
    }

    /// Peintures reçues.
    #[must_use]
    pub const fn paints(&self) -> u32 {
        self.paints
    }

    /// Propriétaires des surfaces protégées, et des autres.
    #[must_use]
    pub fn owners(&self, protected: bool) -> Vec<u32> {
        let held = self.surfaces.values();
        held.filter(|s| s.protected == protected)
            .map(|s| s.owner)
            .collect()
    }

    fn sharers(&self) -> impl Iterator<Item = &Texture> {
        self.surfaces.values().filter(|s| s.shared)
    }

    /// Ce qu'il offre, à donner à la fausse carte.
    #[must_use]
    pub fn offers(&self) -> Rc<RefCell<Offers>> {
        Rc::clone(&self.offers)
    }

    /// À la `nth` demande `op` d'ici (depuis 1), ce travers.
    pub fn trouble(&mut self, op: u64, nth: u32, trouble: Trouble) {
        self.trouble = Some((op, self.asked(op) + nth, trouble));
    }

    /// Désormais, il se dit occupé à toute demande `op`.
    pub const fn busy(&mut self, op: u64) {
        self.busy = Some(op);
    }

    /// Il ne tient plus que tant de pixels de surfaces.
    pub const fn limit(&mut self, pixels: usize) {
        self.budget = pixels;
    }

    /// Chaque appel prend `ms` millisecondes, sans jamais manquer.
    pub const fn pace(&mut self, ms: u64) {
        self.pace = ms;
    }

    /// Copier prend `copy` millisecondes par Mio, dessiner `draw` : l'issue
    /// ne vient qu'ensuite, à l'heure de [`Offers::now`] et des appels.
    pub const fn work(&mut self, copy: u64, draw: u64) {
        self.copy = copy;
        self.draw = draw;
    }

    fn time(&self) -> u64 {
        let offers = self.offers.borrow();
        offers.now + offers.clock
    }

    /// Demandes `op` reçues.
    #[must_use]
    pub fn asked(&self, op: u64) -> u32 {
        self.counts.get(&op).copied().unwrap_or(0)
    }

    /// Il meurt : le pilote cesse de montrer ses images.
    pub fn die(&mut self) {
        self.dead = true;
        self.end();
    }

    /// La plateforme apprend sa mort sans l'appeler.
    pub const fn tell_death(&mut self) {
        self.told = true;
    }

    /// Un autre processus prend sa place, sans rien savoir.
    pub fn restart(&mut self) {
        self.end();
        self.dead = false;
        self.told = false;
        self.mute = false;
        self.trouble = None;
    }

    /// Surfaces tenues.
    #[must_use]
    pub fn surfaces(&self) -> usize {
        self.surfaces.len()
    }

    /// Cette couleur est-elle passée par le transfert ?
    #[must_use]
    pub fn received(&self, pixel: u32) -> bool {
        self.received.contains(&pixel)
    }

    /// Une surface tient-elle encore cette couleur ?
    #[must_use]
    pub fn holds(&self, pixel: u32) -> bool {
        self.surfaces.values().any(|s| s.pixels.contains(&pixel))
    }

    /// Oublie les couleurs reçues.
    pub fn forget_received(&mut self) {
        self.received.clear();
    }

    /// Ne tient-il plus rien : ni surface, ni image offerte, ni transfert ?
    #[must_use]
    pub fn is_blank(&self) -> bool {
        self.surfaces.is_empty()
            && self.scene.is_empty()
            && self.offers.borrow().images.is_empty()
            && self.transfer.iter().all(|w| *w == 0)
    }

    fn call(&mut self) {
        let mut offers = self.offers.borrow_mut();
        offers.clock += self.pace;
        offers.calls += 1;
    }

    /// La mémoire de cette surface est reprise, l'image restant au moteur.
    fn take_back(&mut self, number: u32) {
        self.said.retain(|(n, ..)| *n != number);
        self.owed = self.owed.filter(|n| *n != number);
        if let Some(lent) = self.lent_out.get_mut(&number) {
            lent.revoked = true;
            if !lent.mapped {
                self.lent_out.remove(&number);
            }
        }
    }

    fn blank(&mut self) {
        let held: Vec<u32> = self.surfaces.keys().copied().collect();
        for number in held {
            self.take_back(number);
        }
        self.surfaces.clear();
        self.scene.clear();
        self.out.clear();
        self.lent = false;
        self.fresh = true;
        self.offers.borrow_mut().images.clear();
    }

    fn end(&mut self) {
        self.blank();
        self.outcome = None;
        self.offers.borrow_mut().open = false;
    }

    fn act(&mut self, words: [u64; 4], joined: Joined) -> [u64; 4] {
        let [op, a, b, c] = words;
        let wanted = match op {
            OP_OPEN => Joined::Witness,
            OP_TRANSFER => Joined::Transfer,
            _ => Joined::Nothing,
        };
        if joined != wanted {
            return BAD(1);
        }
        if op == OP_OPEN {
            self.end();
            self.offers.borrow_mut().open = true;
            self.size = Size::new(low(a), low(b));
            self.generation = 0;
            let screen = u64::from(self.size.width) * u64::from(self.size.height) * 4;
            self.announced = (screen * 8).clamp(64 << 20, 256 << 20);
            return [
                STATUS_OK,
                self.announced,
                screen.max(8 << 20),
                64 | 64 << 32,
            ];
        }
        if !self.offers.borrow().open {
            return BAD(0);
        }
        match op {
            OP_KEEP => [STATUS_OK, 0, 0, 0],
            OP_TRANSFER if a == self.transfer.len() as u64 * 4 && a.is_multiple_of(4096) => {
                self.lent = true;
                [STATUS_OK, 0, 0, 0]
            }
            OP_SURFACE if c > u64::from(self.shares && !self.old) => BAD(1),
            OP_SURFACE => {
                let size = Size::new(low(b), low(b >> 32));
                self.create(low(a), low(a >> 32), size, c != 0)
            }
            // Un moteur plus ancien ne connaît pas ces demandes.
            OP_SHARE | OP_DAMAGE | OP_UNSHARE if !self.shares || self.old => BAD(0),
            OP_SHARE => self.share(low(a)),
            OP_DAMAGE => self.damage(low(a), low(a >> 32), unpack(b)),
            OP_UNSHARE => self.unshare(low(a)),
            OP_UPDATE if self.lent => self.update(low(a), a >> 32, unpack(b), c),
            OP_FORGET if self.scene.iter().any(|l| u64::from(l[7]) == a) => BAD(8),
            OP_FORGET => match self.surfaces.remove(&low(a)) {
                Some(_) => {
                    self.take_back(low(a));
                    [STATUS_OK, self.left(), 0, 0]
                }
                None => BAD(4),
            },
            OP_SCENE if self.lent => self.describe(low(a) as usize),
            OP_DRAW => self.draw(low(a), b == 0),
            OP_CLOSE => {
                self.end();
                [STATUS_OK, 0, 0, 0]
            }
            OP_WIPE => {
                self.blank();
                [STATUS_OK, u64::from(self.generation) + 1, 0, 0]
            }
            _ => BAD(1),
        }
    }

    /// Octets qui restent aux surfaces ordinaires.
    fn left(&self) -> u64 {
        let used: usize = self.surfaces.values().map(|s| s.pixels.len()).sum();
        let left = (self.announced / 8 * 7).saturating_sub(used as u64 * 4);
        left.min(self.budget.saturating_sub(used).saturating_mul(4) as u64)
    }

    fn create(&mut self, number: u32, owner: u32, size: Size, protected: bool) -> [u64; 4] {
        let area = size.width as usize * size.height as usize;
        let used: usize = self.surfaces.values().map(|s| s.pixels.len()).sum();
        if number == 0 || self.surfaces.contains_key(&number) {
            return BAD(4);
        }
        let screen = self.size.width as usize * self.size.height as usize;
        if size.width > 4096 || size.height > 4096 || area > screen.max(2 << 20) {
            return BAD(5);
        }
        if used.saturating_add(area) > self.budget {
            return BAD(REASON_BUDGET);
        }
        let pixels = vec![0; area];
        self.surfaces.insert(
            number,
            Texture {
                owner,
                size,
                pixels,
                protected,
                shared: false,
            },
        );
        [STATUS_OK, self.left(), 0, 0]
    }

    fn share(&mut self, number: u32) -> [u64; 4] {
        let used: u64 = self
            .sharers()
            .filter_map(|s| Shared::of(s.size))
            .map(|s| s.bytes())
            .sum();
        let count = self.sharers().count();
        let budget = Shared::budget(self.size);
        let Some(surface) = self.surfaces.get_mut(&number) else {
            return BAD(4);
        };
        if surface.protected || surface.owner == OWNER_SYSTEM {
            return BAD(REASON_PROTECTED);
        }
        if surface.shared {
            return BAD(REASON_SHARED);
        }
        if count >= MAX_SHARED {
            return BAD(REASON_PLACES);
        }
        let Some(place) = Shared::of(surface.size).filter(|p| used + p.bytes() <= budget) else {
            return BAD(REASON_BUDGET);
        };
        surface.shared = true;
        self.most = self.most.max(count + 1);
        let words = usize::try_from(place.bytes() / 4).unwrap_or(0);
        self.lent_out.insert(
            number,
            Lent {
                place,
                pixels: vec![0; words],
                mapped: false,
                revoked: false,
            },
        );
        self.owed = Some(number);
        let [bytes, shape, step] = place.words();
        [STATUS_OK, bytes, shape, step]
    }

    fn damage(&mut self, number: u32, buffer: u32, zone: Rect) -> [u64; 4] {
        let Some(surface) = self.surfaces.get(&number) else {
            return BAD(4);
        };
        if !surface.shared {
            return BAD(REASON_SHARED);
        }
        let (w, h) = (surface.size.width, surface.size.height);
        let whole = Rect::from_ltrb(0, 0, w.cast_signed(), h.cast_signed());
        if zone.is_empty() || !whole.contains_rect(&zone) || buffer >= BUFFERS {
            return BAD(5);
        }
        if self.said.len() >= MAX_ZONES as usize {
            return BAD(REASON_PLACES);
        }
        self.said.push((number, buffer, zone));
        self.peak = self.peak.max(self.said.len());
        self.fresh = true;
        [STATUS_OK, 0, 0, 0]
    }

    /// La carte prend les zones dites de cette surface, ou de toutes, et rien
    /// d'autre. Rend les tampons lus.
    fn take_said(&mut self, only: Option<u32>) -> Vec<(u32, u32)> {
        let mut read = Vec::new();
        let (said, others) = core::mem::take(&mut self.said)
            .into_iter()
            .partition(|(n, ..)| only.is_none_or(|o| o == *n));
        self.said = others;
        let said: Vec<_> = said;
        for (number, buffer, zone) in said {
            read.push((number, buffer));
            let (Some(lent), Some(surface)) =
                (self.lent_out.get(&number), self.surfaces.get_mut(&number))
            else {
                continue;
            };
            let side = |v: i32| u32::try_from(v).unwrap_or(0);
            for y in side(zone.y0())..side(zone.y1()) {
                for x in side(zone.x0())..side(zone.x1()) {
                    let from = usize::try_from(lent.place.at(buffer, x, y) / 4).unwrap_or(0);
                    let to = y as usize * surface.size.width as usize + x as usize;
                    surface.pixels[to] = lent.pixels[from];
                }
            }
        }
        read
    }

    fn unshare(&mut self, number: u32) -> [u64; 4] {
        // Les zones déjà dites sont prises d'abord.
        self.take_said(Some(number));
        match self.surfaces.get_mut(&number) {
            None => BAD(4),
            Some(s) if !s.shared => BAD(REASON_SHARED),
            Some(s) => {
                s.shared = false;
                self.take_back(number);
                [STATUS_OK, self.left(), 0, 0]
            }
        }
    }

    fn update(&mut self, number: u32, stride: u64, zone: Rect, at: u64) -> [u64; 4] {
        let Some(surface) = self.surfaces.get_mut(&number) else {
            return BAD(4);
        };
        let whole = Rect::from_ltrb(
            0,
            0,
            surface.size.width.cast_signed(),
            surface.size.height.cast_signed(),
        );
        if zone.is_empty() || !whole.contains_rect(&zone) {
            return BAD(5);
        }
        if surface.shared {
            return BAD(REASON_SHARED);
        }
        let words = |v: u64| usize::try_from(v / 4).unwrap_or(usize::MAX / 65536);
        let (stride, at) = (words(stride), words(at));
        let side = |v: i32| usize::try_from(v).unwrap_or(0);
        let width = zone.width() as usize;
        for row in 0..zone.height() as usize {
            let from = at + row * stride;
            let to = (side(zone.y0()) + row) * surface.size.width as usize + side(zone.x0());
            let Some(pixels) = self.transfer.get(from..from + width) else {
                return BAD(2);
            };
            surface.pixels[to..to + width].copy_from_slice(pixels);
        }
        self.fresh = true;
        [STATUS_OK, 0, 0, 0]
    }

    /// Juge et prend la scène, comme le protocole le dit.
    fn describe(&mut self, count: usize) -> [u64; 4] {
        let Some(words) = self.transfer.get(..count * LAYER_WORDS) else {
            return BAD(2);
        };
        let mut scene: Vec<[u32; LAYER_WORDS]> = Vec::new();
        let mut system = false;
        for (rank, chunk) in words.chunks_exact(LAYER_WORDS).enumerate() {
            let mut layer = [0; LAYER_WORDS];
            layer.copy_from_slice(chunk);
            let [id, owner, _, _, w, h, kind, surface, look, _] = layer;
            system |= owner == OWNER_SYSTEM;
            let known = self
                .surfaces
                .get(&surface)
                .is_some_and(|s| s.owner == owner && s.size == Size::new(w, h));
            let good = id != 0
                && kind == 1
                && look == 255
                && known
                && (owner == OWNER_SYSTEM || !system)
                && scene.iter().all(|l| l[0] != id);
            if !good {
                return [STATUS_BAD_REQUEST, 9, rank as u64, 0];
            }
            scene.push(layer);
        }
        self.fresh |= scene != self.scene;
        self.scene = scene;
        [STATUS_OK, 0, 0, 0]
    }

    fn draw(&mut self, before: u32, shown: bool) -> [u64; 4] {
        if before != 0 {
            let Some(rank) = self.out.iter().position(|(_, g)| *g == before) else {
                return BAD(10);
            };
            let (resource, _) = self.out.remove(rank);
            self.offers.borrow_mut().images.remove(&resource);
            self.fresh |= !shown;
        }
        if !self.fresh {
            return [STATUS_OK, 0, 0, 0];
        }
        let free = OUTPUTS
            .into_iter()
            .find(|r| self.out.iter().all(|(out, _)| out != r));
        let Some(resource) = free else {
            return [STATUS_BUSY, 0, 0, 0];
        };
        self.fresh = false;
        self.reading = self.take_said(None);
        self.read.clone_from(&self.reading);
        self.drawing = true;
        self.generation += 1;
        self.out.push((resource, self.generation));
        let image = self.compose();
        self.offers.borrow_mut().images.insert(resource, image);
        let whole = Rect::from_ltrb(
            0,
            0,
            self.size.width.cast_signed(),
            self.size.height.cast_signed(),
        );
        let name = u64::from(resource) | u64::from(self.generation) << 32;
        [STATUS_OK, name, crate::engine::pack(whole), 1]
    }

    /// La scène, de l'arrière vers l'avant ; les ombres ne sont pas tirées.
    fn compose(&self) -> Vec<u32> {
        let (width, height) = (self.size.width as usize, self.size.height as usize);
        let mut image = vec![0xFF00_0000; width * height];
        for [_, owner, x, y, w, h, _, surface, ..] in &self.scene {
            let Some(surface) = self.surfaces.get(surface) else {
                continue;
            };
            let (x, y) = (x.cast_signed() as isize, y.cast_signed() as isize);
            for row in 0..*h as usize {
                let Some(line) = y
                    .checked_add_unsigned(row)
                    .and_then(|l| usize::try_from(l).ok())
                else {
                    continue;
                };
                for column in 0..*w as usize {
                    let at = x
                        .checked_add_unsigned(column)
                        .and_then(|c| usize::try_from(c).ok());
                    let Some(at) = at.filter(|c| *c < width && line < height) else {
                        continue;
                    };
                    let mut pixel = surface.pixels[row * *w as usize + column];
                    if *owner == OWNER_SYSTEM {
                        pixel |= 0xFF00_0000;
                    }
                    let to = &mut image[line * width + at];
                    *to = jaspe_raster::blend_premultiplied(*to, pixel);
                }
            }
        }
        image
    }
}

impl Engine for FakeEngine {
    fn send(&mut self, words: [u64; 4], joined: Joined) -> Result<Option<[u64; 4]>, Unreachable> {
        let now = self.time();
        self.offers.borrow_mut().sent.push((words[0], now));
        self.call();
        if self.dead {
            // L'appel échoue, et la plateforme va voir pourquoi.
            self.told = true;
            return Err(Unreachable);
        }
        let op = words[0];
        self.offers.borrow_mut().trace.push(op);
        self.arrived = None;
        if self.mute {
            return Ok(None);
        }
        let now = self.time();
        if now < self.ready && !matches!(op, OP_WIPE | OP_CLOSE) {
            return Ok(Some([STATUS_BUSY, 0, 0, 0]));
        }
        let count = self.counts.entry(op).or_insert(0);
        *count += 1;
        let count = *count;
        if self.busy == Some(op) {
            return Ok(Some([STATUS_BUSY, 0, 0, 0]));
        }
        let trouble = match self.trouble {
            Some((at, nth, trouble)) if (at, nth) == (op, count) => {
                self.trouble = None;
                Some(trouble)
            }
            _ => None,
        };
        match trouble {
            Some(Trouble::Die) => {
                self.die();
                self.told = true;
                return Err(Unreachable);
            }
            Some(Trouble::Cut) => return Err(Unreachable),
            Some(Trouble::Refuse(status, reason)) => {
                if status == STATUS_DEVICE {
                    // La séance finit avec ce refus.
                    self.end();
                }
                return Ok(Some([status, reason, 0, 0]));
            }
            Some(Trouble::Lie(words)) => {
                self.outcome = Some(words);
                return Ok(Some([STATUS_PENDING, 0, 0, 0]));
            }
            Some(Trouble::Mute) => self.mute = true,
            Some(Trouble::Slow(n)) => self.late = n,
            Some(Trouble::Hold(ms)) => self.offers.borrow_mut().clock += ms,
            None => {}
        }
        let done = self.act(words, joined);
        // Aussitôt : la forme, une demande inconnue, une génération qui n'est
        // pas dehors, occupé. Le reste vient avec l'issue ; un refus immédiat
        // garde l'issue d'avant.
        let at_once = matches!(
            done,
            [STATUS_BUSY, ..] | [STATUS_BAD_REQUEST, 0 | 1 | 10, ..]
        );
        if matches!(op, OP_KEEP | OP_DAMAGE) || at_once {
            return Ok(Some(done));
        }
        if op != OP_SHARE {
            self.owed = None;
        }
        self.outcome = Some(done);
        let cost = match op {
            OP_UPDATE => (unpack(words[2]).area() * 4 * self.copy).div_ceil(1 << 20),
            OP_DRAW => self.draw,
            _ => 0,
        };
        // Un oubli attend la fin de la demande en cours.
        self.ready = self.ready.max(now) + cost;
        Ok(Some([STATUS_PENDING, 0, 0, 0]))
    }

    fn outcome(&mut self) -> Result<Option<[u64; 4]>, Unreachable> {
        self.call();
        if self.dead {
            // L'appel échoue, et la plateforme va voir pourquoi.
            self.told = true;
            return Err(Unreachable);
        }
        if self.mute {
            return Ok(None);
        }
        if self.time() < self.ready {
            return Ok(None);
        }
        if self.late > 0 {
            self.late -= 1;
            return Ok(None);
        }
        // La mémoire ne vient qu'avec la première lecture.
        self.arrived = self.owed.take().or(self.arrived);
        if core::mem::take(&mut self.drawing) {
            // Bonne et lue : ses tampons sont rendus.
            self.reading.clear();
        }
        // Relisible tant qu'aucune autre demande n'est prise.
        Ok(Some(self.outcome.unwrap_or(BAD(0))))
    }

    fn room(&self) -> usize {
        self.transfer.len()
    }

    fn write(&mut self, at: usize, words: &[u32]) {
        self.received.extend(words);
        for (to, from) in self.transfer.iter_mut().skip(at).zip(words) {
            *to = *from;
        }
    }

    fn wipe(&mut self) {
        self.transfer.fill(0);
    }

    fn is_alive(&mut self) -> bool {
        !(self.dead && self.told)
    }

    fn shares(&self) -> bool {
        self.shares
    }

    fn map(&mut self, number: u32, bytes: u64) -> Mapping {
        let came = self.arrived.take() == Some(number) && !self.unmappable;
        let Some(lent) = self.lent_out.get_mut(&number).filter(|l| !l.revoked) else {
            return Mapping::Refused;
        };
        lent.mapped = came && bytes == lent.place.bytes();
        if lent.mapped && self.halfway {
            // Projetée à moitié, et pas retirée.
            self.offers.borrow_mut().trace.push(KEPT);
            return Mapping::Left;
        }
        if lent.mapped {
            Mapping::Done
        } else {
            Mapping::Refused
        }
    }

    fn paint(&mut self, number: u32, at: u64, stride: u32, width: usize, pixels: &[u32]) -> bool {
        self.paints += 1;
        self.offers.borrow_mut().clock += self.brush;
        let Some(lent) = self.lent_out.get_mut(&number).filter(|l| l.mapped) else {
            return false;
        };
        // Les bornes du produit (`jaspe-lent`) : tout ou rien.
        let Some(line) = (width as u64).checked_mul(4) else {
            return false;
        };
        let whole = width != 0 && !pixels.is_empty() && pixels.len().is_multiple_of(width);
        let placed = at.is_multiple_of(4) && stride.is_multiple_of(4) && u64::from(stride) >= line;
        let end = (pixels.len() as u64 * 4)
            .checked_div(line)
            .and_then(|rows| rows.checked_sub(1)?.checked_mul(stride.into()))
            .and_then(|b| b.checked_add(line)?.checked_add(at));
        if lent.revoked || !whole || !placed || end.is_none_or(|end| end > lent.place.bytes()) {
            return false;
        }
        // Mort, il ne lit plus rien, mais sa mémoire est encore là.
        self.received.extend(pixels);
        let buffer = u32::try_from(at / lent.place.step).unwrap_or(BUFFERS);
        if self.reading.contains(&(number, buffer)) {
            self.torn += 1;
        }
        if self.read.contains(&(number, buffer)) {
            self.reused += 1;
        }
        let word = |v: u64| usize::try_from(v / 4).unwrap_or(usize::MAX);
        for (row, line) in pixels.chunks_exact(width).enumerate() {
            let from = word(at) + row * word(stride.into());
            lent.pixels[from..from + width].copy_from_slice(line);
        }
        true
    }

    fn unmap(&mut self, number: Option<u32>) -> bool {
        self.arrived = None;
        if self.stuck {
            // Rien n'est tenu pour cette surface : rien à retirer.
            let held = |n: &u32| self.lent_out.get(n).is_some_and(|l| l.mapped);
            let gone = number.map_or(self.mapped() == 0, |n| !held(&n));
            if !gone {
                self.offers.borrow_mut().trace.push(KEPT);
            }
            return gone;
        }
        let held = self.lent_out.iter_mut();
        for (_, lent) in held.filter(|(n, l)| l.mapped && number.is_none_or(|w| w == **n)) {
            lent.mapped = false;
            self.offers.borrow_mut().trace.push(UNMAPPED);
        }
        self.lent_out.retain(|_, l| l.mapped || !l.revoked);
        true
    }
}
