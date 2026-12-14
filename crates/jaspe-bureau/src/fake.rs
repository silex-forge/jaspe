//! Services d'essai, pour l'hôte et pour un bureau qui tourne avant ses
//! services : un système de fichiers en mémoire et un inventaire figé.
//! Rien ici ne touche une machine ; ce que ces faux montrent est inventé.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use crate::files::{FileKind, Files, FilesError, Meta, split, valid_path};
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
        self.node(path).map(Node::meta)
    }

    fn read(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize, FilesError> {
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
        self.create(path, Node::File(Vec::new()))
    }

    fn create_dir(&mut self, path: &str) -> Result<(), FilesError> {
        self.create(path, Node::Dir)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), FilesError> {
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
        self.charge(name.len(), split(from).1.len())?;
        let mut moved = self.under(from);
        moved.push(String::from(from));
        for old in moved {
            if let Some(node) = self.nodes.remove(&old) {
                let mut new = String::from(to);
                new.push_str(old.get(from.len()..).unwrap_or(""));
                self.nodes.insert(new, node);
            }
        }
        Ok(())
    }

    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
        Self::write(self, path, data)
    }

    fn remove(&mut self, path: &str) -> Result<(), FilesError> {
        if path.is_empty() {
            return Err(FilesError::Denied);
        }
        let cost = split(path).1.len().saturating_add(self.node(path)?.len());
        if !self.under(path).is_empty() {
            return Err(FilesError::NotEmpty);
        }
        self.nodes.remove(path);
        self.used = self.used.saturating_sub(cost);
        Ok(())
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
