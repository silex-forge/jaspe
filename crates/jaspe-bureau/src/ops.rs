//! Ce que l'explorateur fait des fichiers sans rien montrer : l'historique
//! des dossiers visités, les noms de copie, la copie d'un arbre.
//!
//! Tout est borné : une copie ne dépasse ni [`MAX_COPY_FILE`] octets par
//! fichier ni [`MAX_COPY_ITEMS`] entrées, et un échec laisse, en le disant,
//! ce qui a été fait (le trait [`Files`] n'a ni écriture en flux ni copie côté
//! service : voir « POUR ARDOISE » du journal de l'explorateur).

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::files::{FileKind, Files, FilesError, MAX_ENTRIES, MAX_PATH, Meta, join, split};

/// Octets d'un fichier copié, au plus : le trait `Files` écrit un fichier
/// d'un seul tenant, il faut donc le tenir en mémoire.
pub(crate) const MAX_COPY_FILE: usize = 4 << 20;
/// Entrées (fichiers et dossiers) d'une copie, au plus.
pub(crate) const MAX_COPY_ITEMS: usize = 4096;
/// Dossiers gardés dans chaque sens de l'historique, au plus.
const MAX_HISTORY: usize = 64;
/// Octets lus par appel pendant une copie.
const CHUNK: usize = 16 << 10;
/// Essais de nom de copie, au plus.
const MAX_COPY_NAMES: u32 = 1000;
/// Noms essayés, au plus, quand un autre programme prend celui qui était
/// libre.
const MAX_RACES: u32 = 8;

/// Pourquoi une copie n'a pas eu lieu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyError {
    /// Le service a refusé.
    Files(FilesError),
    /// La destination est dans la source.
    Inside,
    /// Un fichier dépasse [`MAX_COPY_FILE`].
    TooBig,
    /// Plus de [`MAX_COPY_ITEMS`] entrées en tout.
    TooMany,
    /// Un dossier de plus de [`MAX_ENTRIES`] entrées.
    TooWide,
    /// Un chemin de la copie, ou de l'objet de travail, dépasserait
    /// [`MAX_PATH`].
    TooDeep,
    /// Tous les noms de travail du dossier sont pris.
    Crowded,
    /// D'autres programmes prennent, à chaque essai, le nom trouvé libre.
    Contended,
}

impl From<FilesError> for CopyError {
    fn from(error: FilesError) -> Self {
        Self::Files(error)
    }
}

impl CopyError {
    /// Phrase montrée à l'utilisateur.
    pub(crate) const fn text(self) -> &'static str {
        match self {
            Self::Files(e) => e.text(),
            Self::Inside => "Un dossier ne va pas dans lui-même.",
            Self::TooBig => "Un fichier est trop gros pour être copié ici (4 Mio au plus).",
            Self::TooMany => "Trop d'éléments à copier d'un coup (4 096 au plus).",
            Self::TooWide => "Un dossier a trop d'éléments pour être copié (1 024 au plus).",
            Self::TooDeep => "Le chemin de ce dossier est trop long pour y faire cette copie.",
            Self::Crowded => {
                "Trop de copies incomplètes dans ce dossier : supprimez celles qui ne servent plus."
            }
            Self::Contended => "Un autre programme prend les mêmes noms au même moment.",
        }
    }
}

/// Une copie qui n'a pas abouti. Rien n'est supprimé : le trait [`Files`] ne
/// nomme les objets que par leur chemin, et ce chemin peut désigner l'objet
/// d'un autre programme.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failed {
    pub(crate) cause: CopyError,
    pub(crate) left: Left,
}

/// L'objet de travail d'une copie manquée, par son nom dans le dossier de
/// destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Left {
    /// Il n'a pas été créé.
    Nothing,
    /// Une réponse manque, ou un objet n'est plus où il était : il est là,
    /// ou non.
    Perhaps(String),
    /// Il est resté.
    Work(String),
}

impl Failed {
    /// Phrase montrée à l'utilisateur.
    pub(crate) fn text(&self) -> String {
        let cause = match self.cause {
            // Sans « rien n'a été écrit » : un reste dit le contraire.
            CopyError::Files(FilesError::NoEntropy) if self.left != Left::Nothing => {
                "Cette machine ne peut pas tirer de hasard pour l'instant."
            }
            cause => cause.text(),
        };
        match &self.left {
            Left::Nothing => String::from(cause),
            Left::Perhaps(name) => {
                format!("{cause} Une copie incomplète est peut-être restée dans « {name} ».")
            }
            Left::Work(name) => format!("{cause} Copie incomplète laissée dans « {name} »."),
        }
    }
}

impl From<CopyError> for Failed {
    fn from(cause: CopyError) -> Self {
        Self {
            cause,
            left: Left::Nothing,
        }
    }
}

impl From<FilesError> for Failed {
    fn from(error: FilesError) -> Self {
        CopyError::Files(error).into()
    }
}

/// Début du nom des objets de travail ; un numéro suit. Visible : ce qui
/// reste d'une copie manquée se voit et se supprime à la main.
const WORK: &str = "copie incomplète ";
/// Objets de travail d'un dossier, au plus.
const MAX_WORKS: u32 = 64;

/// `name` est-il celui d'un objet de travail ? Une copie de dossier le
/// laisse de côté.
fn is_work(name: &str) -> bool {
    name.strip_prefix(WORK)
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Le nom est-il celui d'une entrée cachée (il commence par un point) ?
pub(crate) fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// `path` est-il `dir`, ou dedans (à un niveau quelconque) ? La racine
/// (vide) contient tout.
pub(crate) fn is_inside(path: &str, dir: &str) -> bool {
    dir.is_empty()
        || path == dir
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Nom de la `n`-ième copie de `name` : « a.txt » devient « a (copie).txt »
/// puis « a (copie 2).txt » ; sans extension (ou pour un nom caché),
/// « a (copie) ».
pub(crate) fn copy_name(name: &str, n: u32) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    };
    let mut out = String::from(stem);
    if n <= 1 {
        out.push_str(" (copie)");
    } else {
        out.push_str(" (copie ");
        out.push_str(&format!("{n}"));
        out.push(')');
    }
    out.push_str(ext);
    out
}

/// Premier nom libre de `dir` pour une copie de `name` : `name` s'il est
/// libre, sinon ses copies numérotées.
///
/// # Errors
/// [`FilesError::Exists`] si [`MAX_COPY_NAMES`] noms sont pris, ou celle du
/// service.
pub(crate) fn free_name(
    files: &mut dyn Files,
    dir: &str,
    name: &str,
) -> Result<String, FilesError> {
    let mut candidate = String::from(name);
    for n in 0..=MAX_COPY_NAMES {
        let path = join(dir, &candidate)?;
        match files.stat(&path) {
            Err(FilesError::NotFound) => return Ok(candidate),
            Err(e) => return Err(e),
            Ok(_) => candidate = copy_name(name, n.saturating_add(1)),
        }
    }
    Err(FilesError::Exists)
}

/// Les dossiers visités : où revenir, où repartir.
#[derive(Debug, Default)]
pub(crate) struct History {
    back: Vec<String>,
    forward: Vec<String>,
}

impl History {
    /// Oublie les dossiers visités et met leurs noms à zéro.
    pub(crate) fn wipe(&mut self) {
        for path in self.back.iter_mut().chain(self.forward.iter_mut()) {
            crate::apps::wipe_string(path);
        }
        self.back.clear();
        self.forward.clear();
    }

    /// L'utilisateur quitte `from` pour ailleurs : on peut y revenir, et
    /// ce qu'il avait défait ne se refait plus.
    pub(crate) fn visit(&mut self, from: &str) {
        wipe_all(&mut self.forward);
        if self.back.last().map(String::as_str) != Some(from) {
            push_bounded(&mut self.back, String::from(from));
        }
    }

    /// Où « précédent » mène.
    pub(crate) fn peek_back(&self) -> Option<&str> {
        self.back.last().map(String::as_str)
    }

    /// Où « suivant » mène.
    pub(crate) fn peek_forward(&self) -> Option<&str> {
        self.forward.last().map(String::as_str)
    }

    /// « Précédent » a eu lieu, depuis `current`.
    pub(crate) fn step_back(&mut self, current: &str) {
        if let Some(mut left) = self.back.pop() {
            crate::apps::wipe_string(&mut left);
            push_bounded(&mut self.forward, String::from(current));
        }
    }

    /// « Suivant » a eu lieu, depuis `current`.
    pub(crate) fn step_forward(&mut self, current: &str) {
        if let Some(mut left) = self.forward.pop() {
            crate::apps::wipe_string(&mut left);
            push_bounded(&mut self.back, String::from(current));
        }
    }

    /// Oublie `dir` (il n'existe plus).
    pub(crate) fn forget(&mut self, dir: &str) {
        for stack in [&mut self.back, &mut self.forward] {
            for gone in stack.extract_if(.., |d| d == dir) {
                let mut gone = gone;
                crate::apps::wipe_string(&mut gone);
            }
        }
    }
}

/// L'historique mis à zéro quand il tombe (fermeture de la fenêtre).
impl Drop for History {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// Met à zéro chaque chemin de `stack`, puis la vide.
fn wipe_all(stack: &mut Vec<String>) {
    for path in stack.iter_mut() {
        crate::apps::wipe_string(path);
    }
    stack.clear();
}

fn push_bounded(stack: &mut Vec<String>, dir: String) {
    if stack.len() >= MAX_HISTORY {
        let mut oldest = stack.remove(0);
        crate::apps::wipe_string(&mut oldest);
    }
    stack.push(dir);
}

/// Lit tout `path` (au plus [`MAX_COPY_FILE`] octets).
fn read_all(files: &mut dyn Files, path: &str, size: u64) -> Result<Vec<u8>, CopyError> {
    if size > MAX_COPY_FILE as u64 {
        return Err(CopyError::TooBig);
    }
    let mut data: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; CHUNK];
    loop {
        let offset = u64::try_from(data.len()).unwrap_or(u64::MAX);
        let n = files.read(path, offset, &mut chunk)?;
        if n == 0 {
            return Ok(data);
        }
        let Some(read) = chunk.get(..n.min(CHUNK)) else {
            return Ok(data);
        };
        if data.len().saturating_add(read.len()) > MAX_COPY_FILE {
            return Err(CopyError::TooBig);
        }
        data.extend_from_slice(read);
    }
}

/// Un élément à copier, par son chemin sous la source (vide : la source).
struct Item {
    path: String,
    meta: Meta,
}

/// `rel`, à une profondeur quelconque sous `top` (`top` lui-même s'il est
/// vide).
fn under(top: &str, rel: &str) -> Result<String, CopyError> {
    let mut path = String::from(top);
    if !rel.is_empty() {
        path.push('/');
        path.push_str(rel);
    }
    if path.len() > MAX_PATH {
        return Err(CopyError::TooDeep);
    }
    Ok(path)
}

/// Le nom d'une entrée qui existe est valide : refusé, c'est que son chemin
/// est trop long.
fn fit(error: FilesError) -> CopyError {
    match error {
        FilesError::BadName => CopyError::TooDeep,
        e => CopyError::Files(e),
    }
}

/// Tout ce qu'il y a à copier, les dossiers avant leur contenu. Rien n'est
/// encore créé : une copie trop grosse est refusée ici.
fn plan(files: &mut dyn Files, from: &str) -> Result<Vec<Item>, CopyError> {
    let mut items = vec![Item {
        path: String::new(),
        meta: files.stat(from)?,
    }];
    let mut next = 0usize;
    while let Some(item) = items.get(next) {
        next = next.saturating_add(1);
        if item.meta.kind == FileKind::File {
            if item.meta.size > MAX_COPY_FILE as u64 {
                return Err(CopyError::TooBig);
            }
            continue;
        }
        let dir = item.path.clone();
        let (mut found, mut seen) = (Vec::new(), 0usize);
        files.list(&under(from, &dir)?, &mut |name, meta| {
            seen = seen.saturating_add(1);
            if !is_work(name) {
                found.push((String::from(name), meta));
            }
            seen <= MAX_ENTRIES
        })?;
        if seen > MAX_ENTRIES {
            return Err(CopyError::TooWide);
        }
        if items.len().saturating_add(found.len()) > MAX_COPY_ITEMS {
            return Err(CopyError::TooMany);
        }
        for (name, meta) in found {
            let path = join(&dir, &name)?;
            items.push(Item { path, meta });
        }
    }
    Ok(items)
}

/// Copie `from` (fichier ou dossier, avec tout ce qu'il contient) dans `dir`,
/// sous `name` ou, s'il est pris, sous un nom de copie ; rend le nom donné.
///
/// Tout se fait dans un objet de travail créé pour elle ([`WORK`]), puis
/// installé d'un seul renommage, qui refuse un nom pris. Rien n'est remplacé
/// et **rien n'est supprimé** : une copie manquée laisse son objet de travail
/// et dit où.
///
/// # Errors
/// [`Failed`].
pub(crate) fn copy_to(
    files: &mut dyn Files,
    from: &str,
    dir: &str,
    name: &str,
) -> Result<String, Failed> {
    if is_inside(dir, from) && !from.is_empty() {
        return Err(CopyError::Inside.into());
    }
    let items = plan(files, from)?;
    let wanted = free_name(files, dir, name).map_err(fit)?;
    // Le plus long nom de travail, et le nom voulu : tout doit y tenir avant
    // de créer quoi que ce soit.
    let longest = work_name(MAX_WORKS.saturating_sub(1));
    for top in [&longest, &wanted] {
        holds(dir, top, &items)?;
    }
    let Some((first, rest)) = items.split_first() else {
        return Err(FilesError::NotFound.into());
    };
    let work = begin(files, from, dir, name, first)?;
    let left = |cause: CopyError| Failed {
        cause,
        left: match cause {
            // Peut-être déjà installé, ou ôté par un autre.
            CopyError::Files(
                FilesError::Unconfirmed | FilesError::NotFound | FilesError::NotDir,
            ) => Left::Perhaps(work.clone()),
            _ => Left::Work(work.clone()),
        },
    };
    let path = join(dir, &work)?;
    for item in rest {
        make(files, from, &path, item).map_err(left)?;
    }
    install(files, &path, dir, name, &items).map_err(left)
}

/// Le chemin de chaque élément tient-il sous le nom `top` de `dir` ?
fn holds(dir: &str, top: &str, items: &[Item]) -> Result<String, CopyError> {
    let top = join(dir, top).map_err(fit)?;
    for item in items {
        under(&top, &item.path)?;
    }
    Ok(top)
}

fn work_name(n: u32) -> String {
    format!("{WORK}{n}")
}

/// Crée l'objet de travail dans `dir` : un fichier déjà entier, ou un
/// dossier vide. Un nom pris n'est jamais repris, ni celui qui est demandé
/// (`name`) : il ne doit désigner qu'une copie entière. Rend son nom.
fn begin(
    files: &mut dyn Files,
    from: &str,
    dir: &str,
    name: &str,
    first: &Item,
) -> Result<String, Failed> {
    for work in (0..MAX_WORKS).map(work_name).filter(|w| w != name) {
        match make(files, from, &join(dir, &work)?, first) {
            Ok(()) => return Ok(work),
            Err(CopyError::Files(FilesError::Exists)) => {}
            Err(cause @ CopyError::Files(FilesError::Unconfirmed)) => {
                return Err(Failed {
                    cause,
                    left: Left::Perhaps(work),
                });
            }
            Err(cause) => return Err(cause.into()),
        }
    }
    Err(CopyError::Crowded.into())
}

/// Crée la copie de `item` sous `top`, sans rien remplacer.
fn make(files: &mut dyn Files, from: &str, top: &str, item: &Item) -> Result<(), CopyError> {
    let to = under(top, &item.path)?;
    match item.meta.kind {
        FileKind::Dir => files.create_dir(&to)?,
        FileKind::File => {
            let data = read_all(files, &under(from, &item.path)?, item.meta.size)?;
            files.create_with(&to, &data)?;
        }
    }
    Ok(())
}

/// Donne à l'objet de travail `work` son nom dans `dir`. Un nom trouvé libre
/// peut être pris avant de servir : le renommage le refuse, et un autre est
/// cherché, [`MAX_RACES`] fois au plus. Chacun doit laisser la place des
/// chemins de `items`.
fn install(
    files: &mut dyn Files,
    work: &str,
    dir: &str,
    name: &str,
    items: &[Item],
) -> Result<String, CopyError> {
    for _ in 0..MAX_RACES {
        let new = free_name(files, dir, name).map_err(fit)?;
        match files.rename(work, &holds(dir, &new, items)?) {
            Ok(()) => return Ok(new),
            Err(FilesError::Exists) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(CopyError::Contended)
}

/// Dossier parent de `path`.
pub(crate) fn parent(path: &str) -> &str {
    split(path).0
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::fake::MemoryFiles;

    fn tree() -> MemoryFiles {
        let mut fs = MemoryFiles::new();
        fs.create_dir("a").unwrap();
        fs.create_dir("a/sous").unwrap();
        fs.write("a/x.txt", b"x").unwrap();
        fs.write("a/sous/y", b"yy").unwrap();
        fs.create_dir("b").unwrap();
        fs
    }

    #[test]
    fn copy_names_keep_the_extension() {
        assert_eq!(copy_name("a.txt", 1), "a (copie).txt");
        assert_eq!(copy_name("a.txt", 2), "a (copie 2).txt");
        assert_eq!(copy_name("a.tar.gz", 1), "a.tar (copie).gz");
        assert_eq!(copy_name("notes", 3), "notes (copie 3)");
        assert_eq!(copy_name(".bashrc", 1), ".bashrc (copie)");
    }

    #[test]
    fn a_free_name_is_kept_and_a_taken_one_is_numbered() {
        let mut fs = tree();
        assert_eq!(free_name(&mut fs, "b", "x.txt").as_deref(), Ok("x.txt"));
        fs.write("b/x.txt", b"").unwrap();
        assert_eq!(
            free_name(&mut fs, "b", "x.txt").as_deref(),
            Ok("x (copie).txt")
        );
        fs.write("b/x (copie).txt", b"").unwrap();
        assert_eq!(
            free_name(&mut fs, "b", "x.txt").as_deref(),
            Ok("x (copie 2).txt")
        );
    }

    #[test]
    fn inside_means_the_folder_or_below() {
        assert!(is_inside("a", "a"));
        assert!(is_inside("a/b", "a"));
        assert!(!is_inside("ab", "a"));
        assert!(is_inside("a", ""));
        assert!(!is_inside("a", "a/b"));
    }

    #[test]
    fn history_goes_back_and_forward_and_forgets_the_undone() {
        let mut h = History::default();
        h.visit("");
        h.visit("a");
        assert_eq!(h.peek_back(), Some("a"));
        h.step_back("a/b");
        assert_eq!(h.peek_back(), Some(""));
        assert_eq!(h.peek_forward(), Some("a/b"));
        h.step_forward("a");
        assert_eq!(h.peek_forward(), None);
        h.step_back("a/b");
        h.visit("a");
        assert_eq!(
            h.peek_forward(),
            None,
            "un nouveau chemin efface le suivant"
        );
        h.forget("a");
        assert_eq!(h.peek_back(), Some(""));
    }

    #[test]
    fn history_is_bounded() {
        let mut h = History::default();
        for i in 0..200 {
            h.visit(&alloc::format!("d{i}"));
        }
        assert_eq!(h.back.len(), MAX_HISTORY);
        assert_eq!(h.peek_back(), Some("d199"));
    }

    #[test]
    fn a_tree_is_copied_whole() {
        let mut fs = tree();
        // Le reste d'une copie manquée n'est pas recopié avec le dossier.
        fs.create_dir("a/copie incomplète 3").unwrap();
        fs.write("a/copie incomplète 3/z", b"z").unwrap();
        fs.write("a/copie incomplète", b"un vrai nom").unwrap();
        assert_eq!(copy_to(&mut fs, "a", "b", "a").as_deref(), Ok("a"));
        let mut buf = [0u8; 8];
        assert_eq!(fs.read("b/a/sous/y", 0, &mut buf), Ok(2));
        assert_eq!(fs.read("b/a/x.txt", 0, &mut buf), Ok(1));
        assert!(fs.stat("b/a/copie incomplète").is_ok());
        assert!(fs.stat("a/sous/y").is_ok(), "la source reste");
        assert_eq!(fs.stat("b/a/copie incomplète 3"), Err(FilesError::NotFound));
        assert_eq!(fs.stat("b/copie incomplète 0"), Err(FilesError::NotFound));
    }

    #[test]
    fn a_folder_is_not_copied_into_itself() {
        let mut fs = tree();
        for dir in ["a", "a/sous"] {
            let done = copy_to(&mut fs, "a", dir, "a");
            assert_eq!(done, Err(CopyError::Inside.into()));
        }
        assert_eq!(fs.stat("a/sous/a"), Err(FilesError::NotFound));
    }

    fn left_in(name: &str, cause: CopyError) -> Failed {
        let left = Left::Work(String::from(name));
        Failed { cause, left }
    }

    /// Une copie qui casse en route laisse son objet de travail, dit où, et
    /// le nom voulu n'apparaît jamais à moitié fait. La suivante en prend un
    /// autre.
    #[test]
    fn a_failed_copy_says_where_it_left_its_work() {
        let mut small = Limited::new(tree(), 2);
        for n in ["copie incomplète 0", "copie incomplète 1"] {
            small.left = 2;
            let failed = copy_to(&mut small, "a", "b", "a").unwrap_err();
            let cause = CopyError::Files(FilesError::QuotaExceeded);
            assert_eq!(failed, left_in(n, cause));
            assert!(failed.text().contains(&format!("laissée dans « {n} »")));
            assert_eq!(small.stat("b/a"), Err(FilesError::NotFound));
        }
        // Rien n'a pu être créé : rien ne reste.
        small.left = 0;
        let cause = CopyError::Files(FilesError::QuotaExceeded);
        assert_eq!(copy_to(&mut small, "a", "b", "a"), Err(cause.into()));
        assert_eq!(
            small.stat("b/copie incomplète 2"),
            Err(FilesError::NotFound)
        );
    }

    /// Les noms de travail épuisés ont leur phrase, et rien n'est touché.
    #[test]
    fn taken_work_names_are_told_as_such() {
        let mut fs = tree();
        for n in 0..MAX_WORKS {
            fs.create_file(&join("b", &work_name(n)).unwrap()).unwrap();
        }
        for from in ["a", "a/x.txt"] {
            let done = copy_to(&mut fs, from, "b", "n");
            assert_eq!(done, Err(CopyError::Crowded.into()));
        }
        assert_eq!(fs.stat("b/n"), Err(FilesError::NotFound));
    }

    /// Copier un objet de travail, sur demande : il garde son nom, et celui
    /// de la copie en prend un autre. Une panne ne laisse rien sous le nom
    /// demandé.
    #[test]
    fn a_work_object_can_be_copied_on_purpose() {
        let mut fs = tree();
        let name = work_name(0);
        fs.write(&name, b"reste").unwrap();
        assert_eq!(copy_to(&mut fs, &name, "b", &name), Ok(name));
        assert_eq!(fs.stat("b/copie incomplète 1"), Err(FilesError::NotFound));
        let mut small = Limited::new(tree(), 2);
        let failed = copy_to(&mut small, "a", "b", &work_name(0)).unwrap_err();
        assert_eq!(failed.left, Left::Work(work_name(1)));
        assert_eq!(
            small.stat("b/copie incomplète 0"),
            Err(FilesError::NotFound)
        );
    }

    /// Le nom voulu est pris au dernier moment, et le suivant rendrait un
    /// chemin trop long : rien n'est publié.
    #[test]
    fn every_name_tried_leaves_room_for_the_whole_tree() {
        let mut fs = Raced::new(None, 0);
        let (dir, child) = ("d".repeat(20), "e".repeat(210));
        let name = "un nom de vingt oct.";
        fs.inner.create_dir(&dir).unwrap();
        fs.inner.write(&format!("a/{child}"), b"x").unwrap();
        fs.at_rename = true;
        fs.times = 1;
        let done = copy_to(&mut fs, "a", &dir, name);
        assert_eq!(done, Err(left_in(&work_name(0), CopyError::TooDeep)));
        assert_eq!(fs.names(&dir), [work_name(0).as_str(), name]);
    }

    /// Chaque limite a sa phrase ; un reste n'est affirmé que s'il est sûr,
    /// et « rien n'a été écrit » ne se dit pas à côté de lui.
    #[test]
    fn a_failure_never_says_more_than_is_known() {
        let mut fs = tree();
        for n in 0..=MAX_ENTRIES {
            fs.create_file(&format!("b/{n}")).unwrap();
        }
        let failed = copy_to(&mut fs, "b", "a", "b").unwrap_err();
        assert!(failed.text().contains("1 024"), "{}", failed.text());
        // Un autre ôte l'objet de travail avant le renommage.
        let mut fs = Raced::new(None, 0);
        fs.thief = true;
        let failed = copy_to(&mut fs, "x.txt", "b", "x.txt").unwrap_err();
        assert!(failed.text().contains("peut-être restée"));
        let cause = CopyError::Files(FilesError::NoEntropy);
        assert!(!left_in("w", cause).text().contains("rien n'a été écrit"));
        assert!(Failed::from(cause).text().contains("rien n'a été écrit"));
    }

    /// Un chemin trop long, de la copie ou de l'objet de travail, est refusé
    /// avant toute création.
    #[test]
    fn a_path_too_long_is_refused_before_anything_is_made() {
        let mut fs = tree();
        let deep = "d".repeat(240);
        fs.create_dir(&deep).unwrap();
        for (from, name) in [("a", "a"), ("a/x.txt", "x"), ("a", "un nom bien trop long")] {
            let done = copy_to(&mut fs, from, &deep, name);
            assert_eq!(done, Err(CopyError::TooDeep.into()));
        }
        let mut empty = true;
        fs.list(&deep, &mut |_, _| {
            empty = false;
            true
        })
        .unwrap();
        assert!(empty);
    }

    /// Un service qui ne sait pas créer un fichier entier refuse la copie
    /// d'un fichier sans rien créer.
    #[test]
    fn a_service_that_cannot_create_whole_refuses() {
        let mut fs = Meddler::new(usize::MAX, 0, usize::MAX, false);
        let done = copy_to(&mut fs, "a/x.txt", "b", "x.txt");
        assert_eq!(done, Err(FilesError::Unavailable.into()));
        assert!(fs.walk("b").is_empty());
    }

    #[test]
    fn a_file_too_big_is_refused_before_anything_is_made() {
        let mut fs = MemoryFiles::with_capacity(16 << 20);
        fs.create_dir("d").unwrap();
        fs.write("d/gros", &vec![1u8; MAX_COPY_FILE + 1]).unwrap();
        for from in ["d", "d/gros"] {
            let done = copy_to(&mut fs, from, "", "copie");
            assert_eq!(done, Err(CopyError::TooBig.into()));
        }
        assert_eq!(fs.stat("copie"), Err(FilesError::NotFound));
        assert_eq!(fs.stat("copie incomplète 0"), Err(FilesError::NotFound));
    }

    /// Un autre programme, plus rapide : chaque nom trouvé libre est pris
    /// (`rival` : ce qu'il y met ; `None`, un dossier) avant que l'appelant
    /// ne s'en serve, `times` fois. De même la cible d'un déplacement.
    struct Raced {
        inner: MemoryFiles,
        rival: Option<&'static [u8]>,
        times: usize,
        /// Créations et écritures de contenu permises à la copie.
        left: usize,
        /// Il n'agit qu'au renommage.
        at_rename: bool,
        /// Il ôte ce qui va être renommé.
        thief: bool,
    }

    const RIVAL: &[u8] = b"travail d'un autre";

    impl Raced {
        fn new(rival: Option<&'static [u8]>, times: usize) -> Self {
            let mut inner = tree();
            inner.write("x.txt", b"x").unwrap();
            Self {
                inner,
                rival,
                times,
                left: usize::MAX,
                at_rename: false,
                thief: false,
            }
        }
        fn intrude(&mut self, path: &str) {
            if let Some(times) = self.times.checked_sub(1) {
                self.times = times;
                match self.rival {
                    Some(bytes) => self.inner.write(path, bytes).unwrap(),
                    None => self.inner.create_dir(path).unwrap(),
                }
            }
        }
        fn spend(&mut self) -> Result<(), FilesError> {
            self.left = self.left.checked_sub(1).ok_or(FilesError::QuotaExceeded)?;
            Ok(())
        }
        fn text(&mut self, path: &str) -> Vec<u8> {
            let mut out = vec![0; 64];
            let n = self.inner.read(path, 0, &mut out).unwrap();
            out.truncate(n);
            out
        }
        fn names(&mut self, dir: &str) -> Vec<String> {
            let mut names = Vec::new();
            let list = self.inner.list(dir, &mut |name, _| {
                names.push(String::from(name));
                true
            });
            list.unwrap();
            names
        }
    }

    impl Files for Raced {
        fn list(
            &mut self,
            dir: &str,
            entry: &mut dyn FnMut(&str, crate::files::Meta) -> bool,
        ) -> Result<(), FilesError> {
            self.inner.list(dir, entry)
        }
        fn stat(&mut self, path: &str) -> Result<crate::files::Meta, FilesError> {
            let found = self.inner.stat(path);
            if found == Err(FilesError::NotFound) && !self.at_rename {
                self.intrude(path);
            }
            found
        }
        fn read(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize, FilesError> {
            self.inner.read(path, offset, out)
        }
        fn write(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
            self.spend()?;
            self.inner.write(path, data)
        }
        fn create_file(&mut self, path: &str) -> Result<(), FilesError> {
            self.spend()?;
            self.inner.create_file(path)
        }
        fn create_dir(&mut self, path: &str) -> Result<(), FilesError> {
            self.spend()?;
            self.inner.create_dir(path)
        }
        fn create_with(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
            self.spend()?;
            self.inner.create_with(path, data)
        }
        fn rename(&mut self, from: &str, to: &str) -> Result<(), FilesError> {
            self.spend()?;
            self.intrude(to);
            if self.thief {
                self.inner.remove(from)?;
            }
            self.inner.rename(from, to)
        }
        fn remove(&mut self, path: &str) -> Result<(), FilesError> {
            self.inner.remove(path)
        }
    }

    /// Un autre programme agit juste avant l'appel numéro `at` : il ôte un
    /// objet que la copie vient de créer et met le sien à la place, de même
    /// nature et de même taille. Dès l'appel `broken`, le service ne crée
    /// plus rien.
    struct Meddler {
        inner: MemoryFiles,
        calls: usize,
        at: usize,
        /// Lequel des objets de la copie, du premier créé au dernier.
        which: usize,
        broken: usize,
        /// Le service sait créer un fichier avec son contenu.
        whole: bool,
        /// Les objets de la copie encore à elle.
        made: Vec<String>,
        /// Ce que l'autre programme a posé, suivi dans ses renommages ;
        /// `lost` : supprimé.
        rival: Option<(String, FileKind)>,
        lost: bool,
        /// La panne a refusé un appel.
        hit: bool,
    }

    impl Meddler {
        fn new(at: usize, which: usize, broken: usize, whole: bool) -> Self {
            Self {
                inner: tree(),
                calls: 0,
                at,
                which,
                broken,
                whole,
                made: Vec::new(),
                rival: None,
                lost: false,
                hit: false,
            }
        }
        /// Un appel arrive.
        fn enter(&mut self) {
            let now = self.calls;
            self.calls = now.saturating_add(1);
            if now != self.at {
                return;
            }
            let Some(path) = self.made.get(self.which).cloned() else {
                return;
            };
            let Ok(meta) = self.inner.stat(&path) else {
                return;
            };
            for old in self.made.iter().rev() {
                if is_inside(old, &path) {
                    let _ = self.inner.remove(old);
                }
            }
            match meta.kind {
                FileKind::File => {
                    let size = usize::try_from(meta.size).unwrap();
                    self.inner.write(&path, &vec![b'z'; size]).unwrap();
                }
                FileKind::Dir => self.inner.create_dir(&path).unwrap(),
            }
            self.rival = Some((path, meta.kind));
        }
        fn change(
            &mut self,
            path: &str,
            act: impl FnOnce(&mut MemoryFiles) -> Result<(), FilesError>,
        ) -> Result<(), FilesError> {
            self.enter();
            if self.calls > self.broken {
                self.hit = true;
                return Err(FilesError::QuotaExceeded);
            }
            act(&mut self.inner)?;
            if self.rival.is_none() && !self.made.iter().any(|m| m == path) {
                self.made.push(String::from(path));
            }
            Ok(())
        }
        /// Tout ce que `dir` contient, à toute profondeur.
        fn walk(&mut self, dir: &str) -> Vec<(String, FileKind)> {
            let mut found: Vec<(String, FileKind)> = Vec::new();
            let mut todo = vec![String::from(dir)];
            while let Some(dir) = todo.pop() {
                let list = self.inner.list(&dir, &mut |name, meta| {
                    let path = join(&dir, name).unwrap();
                    if meta.kind == FileKind::Dir {
                        todo.push(path.clone());
                    }
                    found.push((path, meta.kind));
                    true
                });
                list.unwrap();
            }
            found
        }
        /// Ce que l'autre a posé est-il encore là, lui et pas un autre ?
        fn rival_lives(&mut self) -> bool {
            let Some((path, kind)) = self.rival.clone() else {
                return true;
            };
            let mut out = [0; 8];
            !self.lost
                && self.inner.stat(&path).is_ok_and(|m| m.kind == kind)
                && (kind == FileKind::Dir
                    || self.inner.read(&path, 0, &mut out).unwrap() > 0 && out[0] == b'z')
        }
    }

    impl Files for Meddler {
        fn list(
            &mut self,
            dir: &str,
            entry: &mut dyn FnMut(&str, Meta) -> bool,
        ) -> Result<(), FilesError> {
            self.enter();
            self.inner.list(dir, entry)
        }
        fn stat(&mut self, path: &str) -> Result<Meta, FilesError> {
            self.enter();
            self.inner.stat(path)
        }
        fn read(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize, FilesError> {
            self.enter();
            self.inner.read(path, offset, out)
        }
        fn write(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
            self.change(path, |f| Files::write(f, path, data))
        }
        fn create_file(&mut self, path: &str) -> Result<(), FilesError> {
            self.change(path, |f| f.create_file(path))
        }
        fn create_with(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
            if self.whole {
                self.change(path, |f| f.create_with(path, data))
            } else {
                // Le corps par défaut du trait, sur ce service.
                Plain(self).create_with(path, data)
            }
        }
        fn create_dir(&mut self, path: &str) -> Result<(), FilesError> {
            self.change(path, |f| f.create_dir(path))
        }
        fn rename(&mut self, from: &str, to: &str) -> Result<(), FilesError> {
            self.enter();
            if self.calls > self.broken {
                self.hit = true;
                return Err(FilesError::QuotaExceeded);
            }
            self.inner.rename(from, to)?;
            if let Some((path, _)) = self.rival.as_mut().filter(|r| is_inside(&r.0, from)) {
                *path = format!("{to}{}", &path[from.len()..]);
            }
            Ok(())
        }
        fn remove(&mut self, path: &str) -> Result<(), FilesError> {
            self.enter();
            self.inner.remove(path)?;
            self.lost |= self.rival.as_ref().is_some_and(|r| r.0 == path);
            Ok(())
        }
    }

    /// Un service qui n'écrit pas `create_with`.
    struct Plain<'a>(&'a mut Meddler);

    impl Files for Plain<'_> {
        fn list(
            &mut self,
            dir: &str,
            entry: &mut dyn FnMut(&str, Meta) -> bool,
        ) -> Result<(), FilesError> {
            self.0.list(dir, entry)
        }
        fn stat(&mut self, path: &str) -> Result<Meta, FilesError> {
            self.0.stat(path)
        }
        fn read(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize, FilesError> {
            self.0.read(path, offset, out)
        }
        fn write(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
            self.0.write(path, data)
        }
        fn create_file(&mut self, path: &str) -> Result<(), FilesError> {
            self.0.create_file(path)
        }
        fn create_dir(&mut self, path: &str) -> Result<(), FilesError> {
            self.0.create_dir(path)
        }
        fn rename(&mut self, from: &str, to: &str) -> Result<(), FilesError> {
            self.0.rename(from, to)
        }
        fn remove(&mut self, path: &str) -> Result<(), FilesError> {
            self.0.remove(path)
        }
    }

    /// Un objet de la copie est remplacé par celui d'un autre avant chacun
    /// des appels, et le service casse à chacun d'eux, ou jamais : ce que
    /// l'autre a posé existe toujours à la fin.
    fn no_substitution_is_ever_lost(from: &str, whole: bool) {
        let mut calm = Meddler::new(usize::MAX, 0, usize::MAX, whole);
        let _ = copy_to(&mut calm, from, "b", "copie");
        let (last, objects) = (calm.calls, calm.made.len());
        let (mut met, mut hits) = (0usize, 0usize);
        for at in 0..=last {
            for which in 0..objects {
                for broken in (at..last).chain([usize::MAX]) {
                    let mut fs = Meddler::new(at, which, broken, whole);
                    let done = copy_to(&mut fs, from, "b", "copie");
                    met = usize::from(fs.rival.is_some()).saturating_add(met);
                    hits = usize::from(fs.hit).saturating_add(hits);
                    let found = fs.walk("b");
                    assert!(
                        done.is_err() || (broken == usize::MAX && !fs.hit),
                        "{from}, appel {at}, objet {which}, panne {broken} : réussie"
                    );
                    assert!(
                        fs.rival_lives(),
                        "{from}, appel {at}, objet {which}, panne {broken} : {done:?} {found:?}"
                    );
                }
            }
        }
        assert!((met > 0 && hits > 0) || objects == 0, "rien n'a été essayé");
    }

    #[test]
    fn a_substituted_file_is_never_lost() {
        no_substitution_is_ever_lost("a/x.txt", true);
    }

    #[test]
    #[cfg_attr(
        miri,
        ignore = "chaque appel, chaque objet et chaque panne d'un arbre, 344 s sous Miri ; sur l'hôte ; sous Miri, ops::tests::a_substituted_file_is_never_lost et ops::tests::nothing_is_lost_on_a_service_that_cannot_create_whole parcourent les mêmes chemins"
    )]
    fn a_substituted_piece_of_a_tree_is_never_lost() {
        no_substitution_is_ever_lost("a", true);
    }

    #[test]
    fn nothing_is_lost_on_a_service_that_cannot_create_whole() {
        no_substitution_is_ever_lost("a/x.txt", false);
        no_substitution_is_ever_lost("a", false);
    }

    /// Un autre programme prend le nom juste après qu'il a été trouvé libre :
    /// son fichier reste tel quel, la copie prend le nom suivant.
    #[test]
    fn a_name_taken_meanwhile_is_never_overwritten() {
        let mut fs = Raced::new(Some(RIVAL), 1);
        let new = copy_to(&mut fs, "x.txt", "b", "x.txt");
        assert_eq!(fs.text("b/x.txt"), RIVAL);
        assert_eq!(new.as_deref(), Ok("x (copie).txt"));
        assert_eq!(fs.text("b/x (copie).txt"), b"x");
        assert_eq!(fs.names("b").len(), 2, "aucun objet de travail ne reste");
        // Un dossier copié, un dossier de même nom apparu : pas de mélange.
        let mut fs = Raced::new(None, 1);
        let new = copy_to(&mut fs, "a", "b", "a");
        assert_eq!(new.as_deref(), Ok("a (copie)"));
        assert_eq!(fs.names("b/a"), [""; 0]);
        assert_eq!(fs.names("b/a (copie)").len(), 2);
    }

    /// Un autre programme prend chaque nom, sans fin : la copie renonce et
    /// dit où elle est restée ; ce qui est à lui est intact.
    #[test]
    fn a_race_lost_every_time_ends_with_a_sentence() {
        let mut fs = Raced::new(Some(RIVAL), usize::MAX);
        let lost = copy_to(&mut fs, "x.txt", "b", "x.txt");
        assert_eq!(lost, Err(left_in(&work_name(0), CopyError::Contended)));
        let names = fs.names("b");
        let (work, rivals): (Vec<_>, Vec<_>) = names.iter().partition(|n| is_work(n));
        assert_eq!(work.len(), 1);
        assert!(rivals.len() >= 8);
        assert!((rivals.iter()).all(|n| fs.text(&join("b", n).unwrap()) == RIVAL));
    }

    /// Une création, puis un renommage, sans réponse : l'objet de travail a
    /// pu rester, et cela se dit ainsi.
    #[test]
    fn an_answer_that_never_comes_is_told_as_a_doubt() {
        let doubt = Err(Failed {
            cause: CopyError::Files(FilesError::Unconfirmed),
            left: Left::Perhaps(work_name(0)),
        });
        for from in ["a", "a/x.txt"] {
            let mut fs = tree();
            fs.set_unanswered(true);
            assert_eq!(copy_to(&mut fs, from, "b", "n"), doubt);
            assert!(fs.stat("b/copie incomplète 0").is_ok());
            let mut fs = Limited::new(tree(), usize::MAX);
            fs.mute_rename = true;
            assert_eq!(copy_to(&mut fs, from, "b", "n"), doubt);
            assert!(fs.stat("b/n").is_ok(), "installé, sans réponse");
        }
    }

    /// La copie échoue après qu'un autre a pris le nom : le nettoyage ne
    /// supprime pas son fichier, ni son dossier vide.
    #[test]
    fn a_failed_copy_never_removes_what_another_made() {
        // Ce que la copie entière demande : créations, puis le renommage.
        for (from, rival, needs) in [
            ("x.txt", Some(RIVAL), 2),
            ("a", None, 5),
            ("a", Some(RIVAL), 5),
        ] {
            for left in 0..needs {
                let mut fs = Raced::new(rival, 1);
                fs.left = left;
                assert!(copy_to(&mut fs, from, "b", from).is_err());
                let kept = join("b", from).unwrap();
                match rival {
                    Some(bytes) => assert_eq!(fs.text(&kept), bytes),
                    None => assert!(fs.inner.stat(&kept).is_ok()),
                }
            }
        }
    }

    /// Un déplacement vers un nom pris à l'instant est refusé : ni l'un ni
    /// l'autre n'est touché.
    #[test]
    fn a_move_never_overwrites_a_name_taken_meanwhile() {
        let mut fs = Raced::new(Some(RIVAL), 1);
        assert_eq!(fs.rename("x.txt", "b/x.txt"), Err(FilesError::Exists));
        assert_eq!(fs.text("b/x.txt"), RIVAL);
        assert_eq!(fs.text("x.txt"), b"x");
    }

    /// Service qui accepte `left` créations ou écritures, puis dit que la
    /// part est épuisée.
    pub(crate) struct Limited {
        inner: MemoryFiles,
        left: usize,
        /// Les renommages se font, leur réponse se perd.
        mute_rename: bool,
    }

    impl Limited {
        pub(crate) fn new(inner: MemoryFiles, left: usize) -> Self {
            Self {
                inner,
                left,
                mute_rename: false,
            }
        }
        fn spend(&mut self) -> Result<(), FilesError> {
            self.left = self.left.checked_sub(1).ok_or(FilesError::QuotaExceeded)?;
            Ok(())
        }
    }

    impl Files for Limited {
        fn list(
            &mut self,
            dir: &str,
            entry: &mut dyn FnMut(&str, crate::files::Meta) -> bool,
        ) -> Result<(), FilesError> {
            self.inner.list(dir, entry)
        }
        fn stat(&mut self, path: &str) -> Result<crate::files::Meta, FilesError> {
            self.inner.stat(path)
        }
        fn read(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize, FilesError> {
            self.inner.read(path, offset, out)
        }
        fn write(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
            self.spend()?;
            self.inner.write(path, data)
        }
        fn create_file(&mut self, path: &str) -> Result<(), FilesError> {
            self.spend()?;
            self.inner.create_file(path)
        }
        fn create_dir(&mut self, path: &str) -> Result<(), FilesError> {
            self.spend()?;
            self.inner.create_dir(path)
        }
        fn create_with(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
            self.spend()?;
            self.inner.create_with(path, data)
        }
        fn rename(&mut self, from: &str, to: &str) -> Result<(), FilesError> {
            self.inner.rename(from, to)?;
            if self.mute_rename {
                return Err(FilesError::Unconfirmed);
            }
            Ok(())
        }
        fn remove(&mut self, path: &str) -> Result<(), FilesError> {
            self.inner.remove(path)
        }
    }
}
