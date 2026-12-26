//! Ce que l'explorateur fait des fichiers sans rien montrer : l'historique
//! des dossiers visités, les noms de copie, la copie d'un arbre.
//!
//! Tout est borné : une copie ne dépasse ni [`MAX_COPY_FILE`] octets par
//! fichier ni [`MAX_COPY_ITEMS`] entrées, et un échec défait ce qui a été
//! fait (le trait [`Files`] n'a ni écriture en flux ni copie côté
//! service : voir « POUR ARDOISE » du journal de l'explorateur).

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::files::{FileKind, Files, FilesError, MAX_ENTRIES, join, split};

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

/// Pourquoi une copie n'a pas eu lieu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyError {
    /// Le service a refusé.
    Files(FilesError),
    /// La destination est dans la source.
    Inside,
    /// Un fichier dépasse [`MAX_COPY_FILE`].
    TooBig,
    /// Plus de [`MAX_COPY_ITEMS`] entrées, ou un dossier de plus de
    /// [`MAX_ENTRIES`].
    TooMany,
    /// La copie a échoué, pour cette raison, et ce qu'elle avait créé n'est
    /// peut-être pas entièrement retiré.
    Leftover(&'static str),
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
            Self::Leftover(_) => "Un reste de la copie a pu demeurer : vérifiez.",
        }
    }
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
        out.push_str(&alloc::format!("{n}"));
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

/// Copie `from` (fichier ou dossier, avec tout ce qu'il contient) en `to`,
/// qui ne doit pas exister. Un échec défait ce qui a été créé, ou dit qu'un
/// reste a pu demeurer ([`CopyError::Leftover`]).
///
/// # Errors
/// [`CopyError`].
pub(crate) fn copy_tree(files: &mut dyn Files, from: &str, to: &str) -> Result<(), CopyError> {
    if is_inside(to, from) && !from.is_empty() {
        return Err(CopyError::Inside);
    }
    let mut made: Vec<String> = Vec::new();
    copy_into(files, from, to, &mut made).map_err(|cause| {
        // Du plus profond au plus haut ; ce qui ne se retire pas reste, et
        // cela se dit.
        let mut left = false;
        for path in made.iter().rev() {
            left |= !matches!(files.remove(path), Ok(()) | Err(FilesError::NotFound));
        }
        if left {
            CopyError::Leftover(cause.text())
        } else {
            cause
        }
    })
}

fn copy_into(
    files: &mut dyn Files,
    from: &str,
    to: &str,
    made: &mut Vec<String>,
) -> Result<(), CopyError> {
    let mut todo = vec![(String::from(from), String::from(to))];
    let mut count = 0usize;
    while let Some((src, dst)) = todo.pop() {
        count = count.saturating_add(1);
        if count > MAX_COPY_ITEMS {
            return Err(CopyError::TooMany);
        }
        let meta = files.stat(&src)?;
        match meta.kind {
            FileKind::File => {
                let data = read_all(files, &src, meta.size)?;
                made.push(dst.clone());
                files.write(&dst, &data)?;
            }
            FileKind::Dir => {
                files.create_dir(&dst)?;
                made.push(dst.clone());
                let mut names: Vec<String> = Vec::new();
                let mut more = false;
                files.list(&src, &mut |name, _| {
                    if names.len() >= MAX_ENTRIES {
                        more = true;
                        return false;
                    }
                    names.push(String::from(name));
                    true
                })?;
                if more {
                    return Err(CopyError::TooMany);
                }
                for name in names {
                    todo.push((join(&src, &name)?, join(&dst, &name)?));
                }
            }
        }
    }
    Ok(())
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
        copy_tree(&mut fs, "a", "b/a").unwrap();
        let mut buf = [0u8; 8];
        assert_eq!(fs.read("b/a/sous/y", 0, &mut buf), Ok(2));
        assert_eq!(fs.read("b/a/x.txt", 0, &mut buf), Ok(1));
        assert!(fs.stat("a/sous/y").is_ok(), "la source reste");
    }

    #[test]
    fn a_folder_is_not_copied_into_itself() {
        let mut fs = tree();
        assert_eq!(copy_tree(&mut fs, "a", "a/sous/a"), Err(CopyError::Inside));
        assert_eq!(copy_tree(&mut fs, "a", "a"), Err(CopyError::Inside));
        assert_eq!(fs.stat("a/sous/a"), Err(FilesError::NotFound));
    }

    /// Le nettoyage d'une copie manquée reste sans réponse, ou est refusé :
    /// un reste a pu demeurer, et cela se dit avec la cause.
    #[test]
    fn a_cleanup_that_may_have_failed_is_told() {
        for error in [FilesError::Unconfirmed, FilesError::Unavailable] {
            let mut small = Limited::new(tree(), 3);
            small.cleanup = Some(error);
            let err = copy_tree(&mut small, "a", "b/a").unwrap_err();
            let cause = FilesError::QuotaExceeded.text();
            assert_eq!(err, CopyError::Leftover(cause));
        }
        // Rien n'était là : rien ne reste.
        let mut small = Limited::new(tree(), 3);
        small.cleanup = Some(FilesError::NotFound);
        let err = copy_tree(&mut small, "a", "b/a").unwrap_err();
        assert_eq!(err, CopyError::Files(FilesError::QuotaExceeded));
    }

    #[test]
    fn a_failed_copy_leaves_nothing_behind() {
        // Place juste assez pour le dossier et un fichier, pas pour la fin.
        let mut fs = tree();
        let used_before = {
            let mut n = 0usize;
            for dir in ["", "a", "a/sous", "b"] {
                fs.list(dir, &mut |_, _| {
                    n += 1;
                    true
                })
                .unwrap();
            }
            n
        };
        let mut small = Limited::new(fs, 3);
        let err = copy_tree(&mut small, "a", "b/a").unwrap_err();
        assert_eq!(err, CopyError::Files(FilesError::QuotaExceeded));
        let mut fs = small.inner;
        assert_eq!(fs.stat("b/a"), Err(FilesError::NotFound));
        let mut n = 0usize;
        for dir in ["", "a", "a/sous", "b"] {
            fs.list(dir, &mut |_, _| {
                n += 1;
                true
            })
            .unwrap();
        }
        assert_eq!(n, used_before);
    }

    #[test]
    fn a_file_too_big_is_refused_before_it_is_read() {
        let mut fs = MemoryFiles::with_capacity(16 << 20);
        fs.write("gros", &vec![1u8; MAX_COPY_FILE + 1]).unwrap();
        assert_eq!(copy_tree(&mut fs, "gros", "copie"), Err(CopyError::TooBig));
        assert_eq!(fs.stat("copie"), Err(FilesError::NotFound));
    }

    /// Service qui accepte `left` créations ou écritures, puis dit que la
    /// part est épuisée.
    pub(crate) struct Limited {
        inner: MemoryFiles,
        left: usize,
        /// Ce que répond toute suppression, sans rien supprimer.
        pub(crate) cleanup: Option<FilesError>,
    }

    impl Limited {
        pub(crate) fn new(inner: MemoryFiles, left: usize) -> Self {
            Self {
                inner,
                left,
                cleanup: None,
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
        fn rename(&mut self, from: &str, to: &str) -> Result<(), FilesError> {
            self.inner.rename(from, to)
        }
        fn remove(&mut self, path: &str) -> Result<(), FilesError> {
            self.cleanup.map_or_else(|| self.inner.remove(path), Err)
        }
    }
}
