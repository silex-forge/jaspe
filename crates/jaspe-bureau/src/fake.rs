//! Services d'essai, pour l'hôte et pour un bureau qui tourne avant ses
//! services : un système de fichiers en mémoire et un inventaire figé.
//! Rien ici ne touche une machine ; ce que ces faux montrent est inventé.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use crate::files::{FileKind, Files, FilesError, MAX_PATH, Meta, split, valid_path};
use crate::inventory::{Inventory, Section};

/// Place d'un [`MemoryFiles::new`] : octets des contenus et des noms.
pub const DEFAULT_CAPACITY: usize = 1 << 20;

/// Fichier (son contenu) ou dossier.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Node {
    File(Vec<u8>),
    Dir,
}

impl Node {
    fn meta(&self) -> Meta {
        match self {
            Self::File(bytes) => Meta {
                kind: FileKind::File,
                size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            },
            Self::Dir => Meta {
                kind: FileKind::Dir,
                size: 0,
            },
        }
    }

    /// Octets du contenu.
    fn len(&self) -> usize {
        match self {
            Self::File(bytes) => bytes.len(),
            Self::Dir => 0,
        }
    }
}

/// Système de fichiers en mémoire, à la place bornée : chaque entrée coûte
/// les octets de son nom et ceux de son contenu.
#[derive(Clone, Debug)]
pub struct MemoryFiles {
    /// Entrées par chemin entier ; la racine n'y est pas.
    nodes: BTreeMap<String, Node>,
    capacity: usize,
    used: usize,
    locked: bool,
    /// Les changements se font, leur réponse se perd.
    unanswered: bool,
}

impl Default for MemoryFiles {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryFiles {
    /// Vide, de [`DEFAULT_CAPACITY`] octets.
    #[must_use]
    pub const fn new() -> Self {
        Self::with_capacity(DEFAULT_CAPACITY)
    }

    /// Vide, de `capacity` octets.
    #[must_use]
    pub const fn with_capacity(capacity: usize) -> Self {
        Self {
            nodes: BTreeMap::new(),
            capacity,
            used: 0,
            locked: false,
            unanswered: false,
        }
    }

    /// Un petit jeu d'essai : deux dossiers, un texte, un binaire.
    #[must_use]
    pub fn sample() -> Self {
        let mut fs = Self::new();
        let text = "Silex, pierre par pierre.\n\
            \n\
            Ces fichiers sont en mémoire : rien n'est écrit sur un disque,\n\
            et tout s'efface à l'arrêt.\n\
            \n\
            Entrée ouvre, Retour arrière remonte.\n\
            Ctrl+N : nouveau fichier. Ctrl+Maj+N : nouveau dossier.\n\
            Ctrl+R : renommer. Suppr, deux fois : supprimer.\n";
        // Le jeu d'essai tient dans la place par défaut : aucun refus.
        let _ = fs.create_dir("documents");
        let _ = fs.create_dir("images");
        let _ = fs.write("documents/courses.txt", "pain\nsel\ncafé\n".as_bytes());
        let _ = fs.write(
            "documents/lettre.txt",
            "Chère Ardoise,\n\nun jour tu garderas ces fichiers.\n".as_bytes(),
        );
        let _ = fs.write("lisez-moi.txt", text.as_bytes());
        // Un texte qui n'est pas un « .txt » : l'explorateur le lit lui-même.
        let _ = fs.write(
            "journal.log",
            "démarrage\nbureau prêt\nfichiers : volume en mémoire\n".as_bytes(),
        );
        let _ = fs.write(
            "silex.bin",
            &[
                0x7F, 0x45, 0x4C, 0x46, 0x02, 0x01, 0x01, 0x00, 0xFF, 0xFE, 0x80, 0x00,
            ],
        );
        fs
    }

    /// Écrit `bytes` dans le fichier `path`, créé s'il manque, remplacé
    /// sinon.
    ///
    /// # Errors
    /// Celles de [`Files::create_file`] ; [`FilesError::IsDir`] sur un
    /// dossier.
    pub fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), FilesError> {
        let old = match self.node(path) {
            Ok(Node::Dir) => return Err(FilesError::IsDir),
            Ok(node @ Node::File(_)) => Some(node.len()),
            Err(FilesError::NotFound) => None,
            Err(e) => return Err(e),
        };
        match old {
            Some(old) => {
                self.charge(bytes.len(), old)?;
                self.nodes
                    .insert(String::from(path), Node::File(bytes.to_vec()));
                Ok(())
            }
            None => self.create(path, Node::File(bytes.to_vec())),
        }
    }

    /// Octets pris par les noms et les contenus.
    #[must_use]
    pub const fn used(&self) -> usize {
        self.used
    }

    /// Remplace un coût de `old` octets par un coût de `new`, s'il tient.
    /// Ferme ou rouvre le volume, comme le service des clés : fermé,
    /// chaque appel répond [`FilesError::Locked`] et rien ne change.
    pub const fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
    }

    /// Perd désormais la réponse des changements, qui se font quand même :
    /// ils répondent [`FilesError::Unconfirmed`].
    pub const fn set_unanswered(&mut self, unanswered: bool) {
        self.unanswered = unanswered;
    }

    fn told(&self, done: Result<(), FilesError>) -> Result<(), FilesError> {
        match done {
            Ok(()) if self.unanswered => Err(FilesError::Unconfirmed),
            done => done,
        }
    }

    fn ready(&self) -> Result<(), FilesError> {
        if self.locked {
            Err(FilesError::Locked)
        } else {
            Ok(())
        }
    }

    fn charge(&mut self, new: usize, old: usize) -> Result<(), FilesError> {
        let used = self.used.saturating_sub(old).saturating_add(new);
        if used > self.capacity {
            return Err(FilesError::Full);
        }
        self.used = used;
        Ok(())
    }

    /// Entrée de `path` (la racine est un dossier).
    fn node(&self, path: &str) -> Result<&Node, FilesError> {
        if !valid_path(path) {
            return Err(FilesError::BadName);
        }
        if path.is_empty() {
            return Ok(&Node::Dir);
        }
        self.nodes.get(path).ok_or(FilesError::NotFound)
    }

    /// `path` nomme-t-il un dossier ?
    fn dir(&self, path: &str) -> Result<(), FilesError> {
        match self.node(path)? {
            Node::Dir => Ok(()),
            Node::File(_) => Err(FilesError::NotDir),
        }
    }

    /// Pose `node` à `path` : le nom est libre et son parent un dossier.
    fn create(&mut self, path: &str, node: Node) -> Result<(), FilesError> {
        match self.node(path) {
            Ok(_) => return Err(FilesError::Exists),
            Err(FilesError::NotFound) => {}
            Err(e) => return Err(e),
        }
        let (parent, name) = split(path);
        self.dir(parent)?;
        self.charge(name.len().saturating_add(node.len()), 0)?;
        self.nodes.insert(String::from(path), node);
        Ok(())
    }

    /// Chemins des entrées sous le dossier `dir`, à toute profondeur.
    fn under(&self, dir: &str) -> Vec<String> {
        self.nodes
            .keys()
            .filter(|k| inside(k, dir).is_some())
            .cloned()
            .collect()
    }
}

/// Reste du chemin `path` sous le dossier `dir` (`None` s'il n'y est pas ;
/// un nom qui commence comme `dir` n'est pas dedans).
fn inside<'p>(path: &'p str, dir: &str) -> Option<&'p str> {
    if dir.is_empty() {
        return Some(path);
    }
    path.strip_prefix(dir)?.strip_prefix('/')
}

impl Files for MemoryFiles {
    fn list(
        &mut self,
        dir: &str,
        entry: &mut dyn FnMut(&str, Meta) -> bool,
    ) -> Result<(), FilesError> {
        self.ready()?;
        self.dir(dir)?;
        for (path, node) in &self.nodes {
            let Some(name) = inside(path, dir) else {
                continue;
            };
            if !name.contains('/') && !entry(name, node.meta()) {
                break;
            }
        }
        Ok(())
    }

    fn stat(&mut self, path: &str) -> Result<Meta, FilesError> {
        self.ready()?;
        self.node(path).map(Node::meta)
    }

    fn read(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize, FilesError> {
        self.ready()?;
        let Node::File(bytes) = self.node(path)? else {
            return Err(FilesError::IsDir);
        };
        let rest = usize::try_from(offset)
            .ok()
            .and_then(|o| bytes.get(o..))
            .unwrap_or(&[]);
        let n = rest.len().min(out.len());
        for (to, from) in out.iter_mut().zip(rest) {
            *to = *from;
        }
        Ok(n)
    }

    fn create_file(&mut self, path: &str) -> Result<(), FilesError> {
        self.ready()?;
        let done = self.create(path, Node::File(Vec::new()));
        self.told(done)
    }

    fn create_with(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
        self.ready()?;
        let done = self.create(path, Node::File(data.to_vec()));
        self.told(done)
    }

    fn create_dir(&mut self, path: &str) -> Result<(), FilesError> {
        self.ready()?;
        let done = self.create(path, Node::Dir);
        self.told(done)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), FilesError> {
        self.ready()?;
        if from.is_empty() {
            return Err(FilesError::Denied);
        }
        self.node(from)?;
        if !valid_path(to) || inside(to, from).is_some() {
            return Err(FilesError::BadName);
        }
        if to.is_empty() || self.nodes.contains_key(to) {
            return Err(FilesError::Exists);
        }
        let (parent, name) = split(to);
        self.dir(parent)?;
        let mut moved = self.under(from);
        let longest = moved.iter().map(String::len).max().unwrap_or(0);
        let grown = longest.saturating_sub(from.len()).saturating_add(to.len());
        if grown > MAX_PATH {
            return Err(FilesError::BadName);
        }
        self.charge(name.len(), split(from).1.len())?;
        moved.push(String::from(from));
        for old in moved {
            if let Some(node) = self.nodes.remove(&old) {
                let mut new = String::from(to);
                new.push_str(old.get(from.len()..).unwrap_or(""));
                self.nodes.insert(new, node);
            }
        }
        self.told(Ok(()))
    }

    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
        self.ready()?;
        let done = Self::write(self, path, data);
        self.told(done)
    }

    fn remove(&mut self, path: &str) -> Result<(), FilesError> {
        self.ready()?;
        if path.is_empty() {
            return Err(FilesError::Denied);
        }
        let cost = split(path).1.len().saturating_add(self.node(path)?.len());
        if !self.under(path).is_empty() {
            return Err(FilesError::NotEmpty);
        }
        self.nodes.remove(path);
        self.used = self.used.saturating_sub(cost);
        self.told(Ok(()))
    }
}

/// Inventaire figé, à l'image de ce qu'un portable annonce : les lignes
/// que le service de Quartz sert, plus celles que l'assembleur ajoute
/// (mémoire, écran, entrées).
#[derive(Clone, Copy, Debug, Default)]
pub struct SampleInventory;

impl Inventory for SampleInventory {
    fn read(&mut self, line: &mut dyn FnMut(Section, &str, &str)) {
        const LINES: [(Section, &str, &str); 17] = [
            (Section::Processor, "vendor", "AuthenticAMD"),
            (
                Section::Processor,
                "brand",
                "AMD Ryzen 7 7840U w/ Radeon 780M Graphics",
            ),
            (Section::Processor, "threads", "16"),
            (Section::Memory, "total", "15872 MiB"),
            (Section::Screen, "mode", "2880x1800 bgrx"),
            (Section::Screen, "scale", "2"),
            (Section::Input, "keyboard", "PS/2"),
            (Section::Pci, "00:00.0", "1022:14e8 class 06.00.00"),
            (Section::Pci, "00:02.1", "1022:14ee class 06.04.00"),
            (
                Section::Pci,
                "01:00.0",
                "144d:a80c class 01.08.02 driver quartz-nvme",
            ),
            (Section::Pci, "02:00.0", "14c3:0616 class 02.80.00"),
            (Section::Pci, "c1:00.0", "1002:15bf class 03.00.00"),
            (
                Section::Pci,
                "c1:00.3",
                "1022:15b9 class 0c.03.30 driver quartz-xhci",
            ),
            (Section::Storage, "nvme0", "Samsung SSD 990 PRO 1TB"),
            (Section::Firmware, "vendor", "INSYDE Corp."),
            (Section::Firmware, "version", "03.05"),
            (Section::Acpi, "tables", "FACP APIC HPET MCFG SSDT BGRT"),
        ];
        for (section, label, value) in LINES {
            line(section, label, value);
        }
    }
}

/// Un service des clés en mémoire, pour l'hôte et les essais : il
/// reconnaît la phrase et la clé de secours qu'on lui a données, compte
/// les essais ratés et n'écrit, ne journalise ni ne garde rien d'autre.
/// Le texte de la clé de secours qu'il fabrique est un modèle, pas une
/// clé.
#[derive(Debug)]
pub struct MemoryKeys {
    state: crate::keys::KeyState,
    phrase: Vec<u8>,
    recovery: Vec<u8>,
    misses: u32,
    entropy: bool,
    cut: bool,
    activations: u32,
    /// Tours de `poll` avant la réponse (0 : service synchrone).
    delay: u32,
    /// La réponse en route : tours restants, réponse.
    pending: Option<(u32, Result<crate::keys::KeysReply, crate::keys::KeysError>)>,
    /// Ce que `lock` répond au lieu de verrouiller.
    lock_refusal: Option<crate::keys::KeysError>,
    /// Attente demandée aux fenêtres ([`crate::keys::Keys::deadline`]).
    deadline: Option<u64>,
    /// Le service sait abandonner une demande ([`crate::keys::Keys::abandon`]).
    abandons: bool,
    /// Appels de `start` qui ont attendu (essais).
    waits: u32,
    /// L'issue des prochains changements ; `None` : ils sont faits, mais
    /// leur réponse se perd.
    outcome: Option<crate::keys::Outcome>,
    /// Les changements réussissent sans dire leur issue (service ancien).
    terse: bool,
    /// Le service est mort : `state` échoue ([`crate::KeysError::Unavailable`]).
    dead: bool,
}

/// La clé de secours que fabrique [`MemoryKeys::activate`].
pub const SAMPLE_RECOVERY: &str =
    "0A1B-2C3D-4E5F-6071-8293-A4B5-C6D7-E8F9-0123-4567-89AB-CDEF-FEDC-BA98-7654-3210";

impl MemoryKeys {
    /// Un volume chiffré, fermé, qui s'ouvre par `phrase` ou `recovery`.
    #[must_use]
    pub fn locked(phrase: &str, recovery: &str) -> Self {
        Self {
            state: crate::keys::KeyState::Locked,
            phrase: phrase.as_bytes().to_vec(),
            recovery: recovery.as_bytes().to_vec(),
            misses: 0,
            entropy: true,
            cut: false,
            activations: 0,
            delay: 0,
            pending: None,
            lock_refusal: None,
            deadline: Some(crate::unlock::REPLY_DEADLINE_MS),
            abandons: false,
            waits: 0,
            outcome: Some(crate::keys::Outcome::Settled),
            terse: false,
            dead: false,
        }
    }

    /// Un volume en clair, qui peut être protégé.
    #[must_use]
    pub fn clear() -> Self {
        let mut keys = Self::locked("", "");
        keys.state = crate::keys::KeyState::Clear;
        keys
    }

    /// Sans hasard : l'activation est refusée ([`crate::KeysError::NoEntropy`]).
    #[must_use]
    pub const fn without_entropy(mut self) -> Self {
        self.entropy = false;
        self
    }

    /// L'activation est coupée après la validation : le service ne répond
    /// plus ([`crate::KeysError::Unavailable`]), le volume reste en clair.
    #[must_use]
    pub const fn cut_activation(mut self) -> Self {
        self.cut = true;
        self
    }

    /// Les changements de phrase et de clé de secours auront cette issue ;
    /// `None` : ils sont faits, mais leur réponse se perd
    /// ([`crate::KeysError::Lost`]).
    #[must_use]
    pub const fn ending(mut self, outcome: Option<crate::keys::Outcome>) -> Self {
        self.outcome = outcome;
        self
    }

    /// Un service d'avant les issues : il répond « fait » à un changement de
    /// phrase, et la clé seule à une clé de secours neuve.
    #[must_use]
    pub const fn without_outcome(mut self) -> Self {
        self.terse = true;
        self
    }

    /// Un service qui répond **plus tard** : `start` rend `Waiting` et la
    /// réponse arrive au `n`-ième `poll`.
    #[must_use]
    pub const fn slow(mut self, polls: u32) -> Self {
        self.delay = polls;
        self
    }

    /// Change le délai d'un service lent (essais).
    pub const fn set_delay(&mut self, polls: u32) {
        self.delay = polls;
    }

    /// Le service des clés meurt (`true`) ou revient : `state` échoue tant
    /// qu'il est mort (essais).
    pub const fn set_dead(&mut self, dead: bool) {
        self.dead = dead;
    }

    /// Demandes qui ont dû attendre leur réponse.
    #[must_use]
    pub const fn waits(&self) -> u32 {
        self.waits
    }

    /// Un volume ouvert, sous `phrase` et `recovery` (pour « Sécurité »).
    #[must_use]
    pub fn unlocked(phrase: &str, recovery: &str) -> Self {
        let mut keys = Self::locked(phrase, recovery);
        keys.state = crate::keys::KeyState::Unlocked;
        keys
    }

    /// La phrase actuelle est-elle `phrase` ? (essais)
    #[must_use]
    pub fn phrase_is(&self, phrase: &str) -> bool {
        self.phrase == phrase.as_bytes()
    }

    /// La clé de secours actuelle. (essais)
    #[must_use]
    pub fn recovery_text(&self) -> &[u8] {
        &self.recovery
    }

    /// Essais ratés depuis le début.
    #[must_use]
    pub const fn misses(&self) -> u32 {
        self.misses
    }

    /// Activations menées à terme.
    #[must_use]
    pub const fn activations(&self) -> u32 {
        self.activations
    }

    /// Le volume est-il ouvert ?
    #[must_use]
    pub fn is_unlocked(&self) -> bool {
        self.state == crate::keys::KeyState::Unlocked
    }

    fn open(&mut self, good: bool) -> Result<(), crate::keys::KeysError> {
        if self.state != crate::keys::KeyState::Locked {
            return Err(crate::keys::KeysError::Denied);
        }
        if good {
            self.state = crate::keys::KeyState::Unlocked;
            Ok(())
        } else {
            self.misses = self.misses.saturating_add(1);
            Err(crate::keys::KeysError::WrongSecret)
        }
    }
}

impl crate::keys::Keys for MemoryKeys {
    fn state(&mut self) -> Result<crate::keys::KeyState, crate::keys::KeysError> {
        if self.dead {
            return Err(crate::keys::KeysError::Unavailable);
        }
        Ok(self.state)
    }

    fn unlock(&mut self, phrase: &[u8]) -> Result<(), crate::keys::KeysError> {
        let good = !self.phrase.is_empty() && phrase == self.phrase;
        self.open(good)
    }

    fn unlock_with_recovery(&mut self, key: &[u8]) -> Result<(), crate::keys::KeysError> {
        // Le service lit la clé sans tenir compte des tirets, des espaces
        // ni de la casse.
        let clean = |t: &[u8]| -> Vec<u8> {
            t.iter()
                .filter(|b| **b != b'-' && **b != b' ')
                .map(u8::to_ascii_uppercase)
                .collect()
        };
        let good = !self.recovery.is_empty() && clean(key) == clean(&self.recovery);
        self.open(good)
    }

    fn activate(&mut self, phrase: &[u8]) -> Result<Vec<u8>, crate::keys::KeysError> {
        if self.state != crate::keys::KeyState::Clear {
            return Err(crate::keys::KeysError::Denied);
        }
        if !self.entropy {
            return Err(crate::keys::KeysError::NoEntropy);
        }
        if self.cut {
            return Err(crate::keys::KeysError::Unavailable);
        }
        self.phrase = phrase.to_vec();
        self.recovery = SAMPLE_RECOVERY.as_bytes().to_vec();
        self.state = crate::keys::KeyState::Unlocked;
        self.activations = self.activations.saturating_add(1);
        Ok(self.recovery.clone())
    }

    fn change_passphrase(
        &mut self,
        old: &[u8],
        new: &[u8],
    ) -> Result<crate::keys::Outcome, crate::keys::KeysError> {
        if !self.is_open() {
            return Err(crate::keys::KeysError::Denied);
        }
        if self.phrase.is_empty() || old != self.phrase {
            self.misses = self.misses.saturating_add(1);
            return Err(crate::keys::KeysError::WrongSecret);
        }
        jaspe_widgets::wipe(&mut self.phrase);
        self.phrase = new.to_vec();
        self.outcome.ok_or(crate::keys::KeysError::Lost)
    }

    fn new_recovery(
        &mut self,
        phrase: &[u8],
    ) -> Result<(Vec<u8>, crate::keys::Outcome), crate::keys::KeysError> {
        if !self.is_open() {
            return Err(crate::keys::KeysError::Denied);
        }
        if !self.entropy {
            return Err(crate::keys::KeysError::NoEntropy);
        }
        if self.phrase.is_empty() || phrase != self.phrase {
            self.misses = self.misses.saturating_add(1);
            return Err(crate::keys::KeysError::WrongSecret);
        }
        jaspe_widgets::wipe(&mut self.recovery);
        // Une clé « neuve » : le modèle, à l'envers, pour qu'elle diffère.
        let mut text = SAMPLE_RECOVERY.as_bytes().to_vec();
        text.reverse();
        self.recovery = text.clone();
        let outcome = self.outcome.ok_or(crate::keys::KeysError::Lost)?;
        Ok((text, outcome))
    }

    fn lock(&mut self) -> Result<(), crate::keys::KeysError> {
        if let Some(e) = self.lock_refusal {
            return Err(e);
        }
        if self.state == crate::keys::KeyState::Clear {
            return Err(crate::keys::KeysError::Denied);
        }
        self.state = crate::keys::KeyState::Locked;
        Ok(())
    }

    fn start(&mut self, call: crate::keys::KeysCall<'_>) -> crate::keys::Started {
        use crate::keys::{KeysCall, KeysReply, Started};
        // Une réponse en vol n'est pas écrasée : un service fidèle refuse.
        if self.pending.is_some() {
            return Started::Done(Err(crate::keys::KeysError::Busy));
        }
        // La réponse est calculée tout de suite ; un service lent ne la
        // rend qu'au n-ième `poll`.
        let reply: Result<KeysReply, crate::keys::KeysError> = match call {
            KeysCall::Unlock(p) => self.unlock(p).map(|()| KeysReply::Done),
            KeysCall::UnlockWithRecovery(k) => {
                self.unlock_with_recovery(k).map(|()| KeysReply::Done)
            }
            KeysCall::Activate(p) => self.activate(p).map(KeysReply::Recovery),
            KeysCall::ChangePassphrase { old, new } => {
                self.change_passphrase(old, new).map(KeysReply::Changed)
            }
            KeysCall::NewRecovery(p) => self
                .new_recovery(p)
                .map(|(key, outcome)| KeysReply::Renewed(key, outcome)),
            KeysCall::Lock => self.lock().map(|()| KeysReply::Done),
        };
        let reply = match reply {
            Ok(KeysReply::Changed(_)) if self.terse => Ok(KeysReply::Done),
            Ok(KeysReply::Renewed(key, _)) if self.terse => Ok(KeysReply::Recovery(key)),
            other => other,
        };
        if self.delay == 0 {
            return Started::Done(reply);
        }
        self.waits = self.waits.saturating_add(1);
        self.pending = Some((self.delay, reply));
        Started::Waiting
    }

    fn deadline(&self, _call: &crate::keys::KeysCall<'_>) -> Option<u64> {
        self.deadline
    }

    fn abandon(&mut self) -> bool {
        if self.abandons {
            self.pending = None;
        }
        self.abandons
    }

    fn poll(&mut self) -> Option<Result<crate::keys::KeysReply, crate::keys::KeysError>> {
        let (left, _) = self.pending.as_mut()?;
        if *left > 1 {
            *left = left.saturating_sub(1);
            return None;
        }
        self.pending.take().map(|(_, reply)| reply)
    }
}

impl MemoryKeys {
    /// « Verrouiller » répond `error` et ne verrouille pas ; `None` : comme
    /// d'ordinaire.
    pub const fn refuse_lock(&mut self, error: Option<crate::keys::KeysError>) {
        self.lock_refusal = error;
    }

    /// Le service demande `limit` millisecondes d'attente au plus
    /// (`None` : sans limite).
    #[must_use]
    pub const fn with_deadline(mut self, limit: Option<u64>) -> Self {
        self.deadline = limit;
        self
    }

    /// Le service sait abandonner une demande passée son échéance.
    #[must_use]
    pub const fn abandoning(mut self) -> Self {
        self.abandons = true;
        self
    }

    fn is_open(&self) -> bool {
        self.state == crate::keys::KeyState::Unlocked
    }
}

impl Drop for MemoryKeys {
    fn drop(&mut self) {
        jaspe_widgets::wipe(&mut self.phrase);
        jaspe_widgets::wipe(&mut self.recovery);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locked_volume_refuses_everything_and_resumes_when_opened() {
        let mut fs = MemoryFiles::sample();
        let first = {
            let mut name = String::new();
            fs.list("", &mut |n, _| {
                name = String::from(n);
                false
            })
            .unwrap();
            name
        };
        fs.set_locked(true);
        let mut seen = 0;
        assert_eq!(
            fs.list("", &mut |_, _| {
                seen += 1;
                true
            }),
            Err(FilesError::Locked)
        );
        assert_eq!(seen, 0, "rien n'est dit d'un dossier fermé");
        assert_eq!(fs.stat(&first), Err(FilesError::Locked));
        assert_eq!(fs.read(&first, 0, &mut [0; 4]), Err(FilesError::Locked));
        assert_eq!(Files::write(&mut fs, "x", b"y"), Err(FilesError::Locked));
        assert_eq!(Files::create_file(&mut fs, "x"), Err(FilesError::Locked));
        assert_eq!(Files::create_dir(&mut fs, "d"), Err(FilesError::Locked));
        assert_eq!(Files::rename(&mut fs, &first, "z"), Err(FilesError::Locked));
        assert_eq!(Files::remove(&mut fs, &first), Err(FilesError::Locked));
        fs.set_locked(false);
        assert!(fs.stat(&first).is_ok());
        assert!(
            Files::create_file(&mut fs, "x").is_ok(),
            "rien n'a été écrit en route"
        );
    }
}
