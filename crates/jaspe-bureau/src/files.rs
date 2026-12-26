//! Ce que l'explorateur de fichiers demande à un système de fichiers.
//!
//! Le bureau ne connaît aucun disque : la plateforme lui donne un [`Files`]
//! (le service d'Ardoise, à terme ; [`crate::fake::MemoryFiles`] sur
//! l'hôte), et l'explorateur ne parle qu'à lui.
//!
//! **Chemins.** Relatifs au sous-arbre que le service a reçu : des noms
//! séparés par `/`, sans `/` en tête ni en queue, la chaîne vide pour la
//! racine. Un nom n'est ni vide, ni `.`, ni `..`, ne contient ni `/` ni
//! caractère de contrôle ; un chemin fait au plus [`MAX_PATH`] octets.
//! L'explorateur n'envoie que des chemins qui tiennent ces règles
//! ([`valid_name`], [`join`]) ; le service les vérifie quand même.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// Octets d'un chemin, au plus (ceux du protocole d'Ardoise).
pub const MAX_PATH: usize = 255;
/// Entrées d'un dossier que l'explorateur montre, au plus ; il dit quand
/// il en reste.
pub const MAX_ENTRIES: usize = 1024;
/// Octets d'un fichier que l'explorateur lit pour le montrer, au plus.
pub const MAX_PREVIEW: usize = 64 << 10;

/// Nature d'une entrée.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileKind {
    /// Fichier ordinaire.
    File,
    /// Dossier.
    Dir,
}

/// Ce que le système de fichiers sait d'une entrée.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Meta {
    /// Fichier ou dossier.
    pub kind: FileKind,
    /// Octets du fichier (0 pour un dossier).
    pub size: u64,
}

/// Refus du système de fichiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilesError {
    /// Rien à ce chemin (ou son dossier parent manque).
    NotFound,
    /// Le nom est déjà pris.
    Exists,
    /// Un dossier était attendu.
    NotDir,
    /// Un fichier était attendu.
    IsDir,
    /// Le dossier à supprimer n'est pas vide.
    NotEmpty,
    /// Le service refuse cette opération à l'application.
    Denied,
    /// Plus de place sur le volume.
    Full,
    /// La part de place de l'application est épuisée (le volume, lui, peut
    /// en avoir encore).
    QuotaExceeded,
    /// Le volume est en lecture seule.
    ReadOnly,
    /// Le volume est chiffré et fermé : rien ne se lit ni ne s'écrit avant
    /// le déverrouillage. Ce n'est ni une absence ni une panne.
    Locked,
    /// La machine ne peut pas tirer de hasard (pas de source d'aléa) : le
    /// service n'a pu ni chiffrer ni créer ce qui demande une clé. Ce n'est
    /// ni une lecture seule ni un volume plein, et rien n'est perdu.
    NoEntropy,
    /// Nom ou chemin hors des règles.
    BadName,
    /// Le service ne répond pas, ou répond n'importe quoi : rien n'a été
    /// fait.
    Unavailable,
    /// Un changement est parti et sa réponse n'est pas venue à temps : il a
    /// peut-être eu lieu, en entier ou non. **Ni une réussite ni un échec.**
    /// Une lecture sans réponse rend [`FilesError::Unavailable`].
    Unconfirmed,
}

impl FilesError {
    /// Phrase montrée à l'utilisateur.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::NotFound => "Introuvable.",
            Self::Exists => "Ce nom est déjà pris.",
            Self::NotDir => "Ce n'est pas un dossier.",
            Self::IsDir => "C'est un dossier.",
            Self::NotEmpty => "Le dossier n'est pas vide.",
            Self::Denied => "Accès refusé.",
            Self::Full => "Plus de place sur le volume.",
            Self::QuotaExceeded => {
                "Votre part de place est épuisée : supprimez des fichiers, puis recommencez."
            }
            Self::ReadOnly => "Le volume est en lecture seule : rien ne peut y être écrit.",
            Self::Locked => "Vos fichiers sont verrouillés : déverrouillez-les pour y accéder.",
            Self::NoEntropy => {
                "Cette machine ne peut pas tirer de hasard pour l'instant : rien n'a été écrit."
            }
            Self::BadName => "Nom refusé : ni vide, ni « / », ni « . », ni « .. ».",
            Self::Unavailable => "Le service de fichiers ne répond pas.",
            Self::Unconfirmed => {
                "Pas de réponse à temps : le changement a peut-être eu lieu. \
                 Vérifiez avant de recommencer."
            }
        }
    }
}

/// Un système de fichiers, vu de l'explorateur. Chaque appel est borné :
/// il rend la main sans attendre l'utilisateur.
pub trait Files {
    /// Appelle `entry(nom, métadonnées)` pour chaque entrée du dossier
    /// `dir`, dans l'ordre du service, tant qu'elle rend `true`.
    ///
    /// # Errors
    /// [`FilesError::NotFound`], [`FilesError::NotDir`], ou tout autre
    /// refus du service.
    fn list(
        &mut self,
        dir: &str,
        entry: &mut dyn FnMut(&str, Meta) -> bool,
    ) -> Result<(), FilesError>;

    /// Métadonnées de `path`.
    ///
    /// # Errors
    /// [`FilesError::NotFound`], ou tout autre refus du service.
    fn stat(&mut self, path: &str) -> Result<Meta, FilesError>;

    /// Lit le fichier `path` à partir de l'octet `offset` dans `out` ; rend
    /// le nombre d'octets lus (0 : fin du fichier).
    ///
    /// # Errors
    /// [`FilesError::NotFound`], [`FilesError::IsDir`], ou tout autre refus
    /// du service.
    fn read(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize, FilesError>;

    /// Fait de `data` le contenu entier du fichier `path`, créé s'il
    /// manque. Après un refus, le fichier peut être absent, vide ou
    /// inchangé : l'appelant garde ses données et le dit.
    ///
    /// # Errors
    /// [`FilesError::IsDir`], [`FilesError::NotFound`] (dossier parent),
    /// [`FilesError::Full`], [`FilesError::QuotaExceeded`],
    /// [`FilesError::ReadOnly`], ou tout autre refus du service.
    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError>;

    /// Crée le fichier vide `path`.
    ///
    /// # Errors
    /// [`FilesError::Exists`], [`FilesError::NotFound`] (dossier parent),
    /// [`FilesError::Full`], ou tout autre refus du service.
    fn create_file(&mut self, path: &str) -> Result<(), FilesError>;

    /// Crée le fichier `path` avec le contenu `data`, d'un coup, **sans
    /// jamais remplacer** : un nom déjà pris, même à l'instant, est refusé et
    /// rien de ce qu'il désigne ne change. C'est au service de le garantir :
    /// un [`Files::stat`] suivi d'un [`Files::write`] ne suffit pas, un autre
    /// programme peut passer entre les deux.
    ///
    /// Après un refus, sauf [`FilesError::Unconfirmed`], rien n'a été créé.
    ///
    /// Par défaut : refusé. Rien dans ce trait ne permet de le faire sans
    /// risque, un fichier créé vide puis écrit pouvant être celui d'un autre
    /// entre les deux.
    ///
    /// # Errors
    /// [`FilesError::Exists`], [`FilesError::Unavailable`] (par défaut), ou
    /// celles de [`Files::write`].
    fn create_with(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
        let _ = (path, data);
        Err(FilesError::Unavailable)
    }

    /// Crée le dossier vide `path`.
    ///
    /// # Errors
    /// Celles de [`Files::create_file`].
    fn create_dir(&mut self, path: &str) -> Result<(), FilesError>;

    /// Renomme ou déplace `from` en `to`, sans rien écraser : si `to` est
    /// pris au moment où le service renomme, il refuse. Regarder d'abord,
    /// renommer ensuite, ne suffit pas. Un dossier dont un descendant aurait un
    /// chemin de plus de [`MAX_PATH`] octets est refusé de même
    /// ([`FilesError::BadName`]).
    ///
    /// # Errors
    /// [`FilesError::NotFound`], [`FilesError::Exists`], ou tout autre
    /// refus du service.
    fn rename(&mut self, from: &str, to: &str) -> Result<(), FilesError>;

    /// Supprime le fichier ou le dossier vide `path`.
    ///
    /// # Errors
    /// [`FilesError::NotFound`], [`FilesError::NotEmpty`], ou tout autre
    /// refus du service.
    fn remove(&mut self, path: &str) -> Result<(), FilesError>;
}

/// `name` peut-il nommer une entrée ?
#[must_use]
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_PATH
        && name != "."
        && name != ".."
        && !name.chars().any(|c| c == '/' || c.is_control())
}

/// `path` tient-il les règles des chemins (la racine, vide, comprise) ?
#[must_use]
pub fn valid_path(path: &str) -> bool {
    path.len() <= MAX_PATH && (path.is_empty() || path.split('/').all(valid_name))
}

/// Chemin de l'entrée `name` du dossier `dir`.
///
/// # Errors
/// [`FilesError::BadName`] si le nom est hors des règles ou si le chemin
/// dépasse [`MAX_PATH`].
pub fn join(dir: &str, name: &str) -> Result<String, FilesError> {
    if !valid_name(name) {
        return Err(FilesError::BadName);
    }
    let mut path = String::from(dir);
    if !path.is_empty() {
        path.push('/');
    }
    path.push_str(name);
    if path.len() > MAX_PATH {
        return Err(FilesError::BadName);
    }
    Ok(path)
}

/// Dossier parent de `path` et nom de sa dernière partie (la racine est
/// son propre parent, de nom vide).
#[must_use]
pub fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

/// `n` écrit par groupes de trois chiffres, séparés d'une espace fine
/// insécable (charte 11.5).
fn grouped(n: u64) -> String {
    let digits = format!("{n}");
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && digits.len().saturating_sub(i).is_multiple_of(3) {
            out.push('\u{202F}');
        }
        out.push(c);
    }
    out
}

/// Taille d'un fichier, dite à l'utilisateur (charte 11.5) : octets, puis
/// ko, Mo, Go — de mille en mille — à une décimale tronquée, jamais
/// arrondie au-dessus.
pub(crate) fn size_text(size: u64) -> String {
    const UNITS: [(u64, &str); 3] = [(1_000_000_000, "Go"), (1_000_000, "Mo"), (1_000, "ko")];
    for (unit, name) in UNITS {
        if size >= unit {
            let whole = size.checked_div(unit).unwrap_or(0);
            let tenth = size
                .checked_rem(unit)
                .unwrap_or(0)
                .saturating_mul(10)
                .checked_div(unit)
                .unwrap_or(0);
            return format!("{},{tenth} {name}", grouped(whole));
        }
    }
    match size {
        0 => String::from("vide"),
        1 => String::from("1 octet"),
        n => format!("{n} octets"),
    }
}

/// Appels de lecture pour un fichier, au plus : un service qui rend un
/// octet à la fois ne retient pas l'application.
const MAX_READS: usize = 1024;

/// Lit le début de `path`, [`MAX_PREVIEW`] octets au plus.
///
/// # Errors
/// Celles de [`Files::read`].
pub(crate) fn read_start(files: &mut dyn Files, path: &str) -> Result<Vec<u8>, FilesError> {
    let mut bytes = vec![0u8; MAX_PREVIEW];
    let mut len = 0usize;
    for _ in 0..MAX_READS {
        let Some(rest) = bytes.get_mut(len..).filter(|r| !r.is_empty()) else {
            break;
        };
        let room = rest.len();
        let offset = u64::try_from(len).unwrap_or(u64::MAX);
        match files.read(path, offset, rest)? {
            0 => break,
            n => len = len.saturating_add(n.min(room)),
        }
    }
    bytes.truncate(len);
    Ok(bytes)
}

/// Le texte de `bytes`, s'ils en sont un : de l'UTF-8 sans caractère de
/// commande autre que la fin de ligne et la tabulation. Un caractère coupé
/// par la borne de lecture n'est pas une faute : le texte s'arrête avant.
pub(crate) fn text_of(bytes: &[u8]) -> Option<&str> {
    let text = match core::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) if e.error_len().is_none() => {
            core::str::from_utf8(bytes.get(..e.valid_up_to())?).ok()?
        }
        Err(_) => return None,
    };
    (!text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')))
    .then_some(text)
}

#[cfg(test)]
mod tests {
    use super::size_text;

    /// Octets exacts sous mille, puis une décimale tronquée ; les milliers
    /// groupés ; rien ne déborde jusqu'à la plus grande taille.
    #[test]
    fn sizes_are_said_as_the_charter_writes_them() {
        for (size, text) in [
            (0, "vide"),
            (1, "1 octet"),
            (2, "2 octets"),
            (999, "999 octets"),
            (1000, "1,0 ko"),
            (4200, "4,2 ko"),
            (4299, "4,2 ko"),
            (999_999, "999,9 ko"),
            (1_000_000, "1,0 Mo"),
            (5_290_000, "5,2 Mo"),
            (1_000_000_000, "1,0 Go"),
            (1_234_500_000_000, "1\u{202F}234,5 Go"),
            (u64::MAX, "18\u{202F}446\u{202F}744\u{202F}073,7 Go"),
        ] {
            assert_eq!(size_text(size), text);
        }
    }
}
