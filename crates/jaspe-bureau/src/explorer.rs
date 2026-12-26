//! « Fichiers » : l'explorateur, derrière le trait [`Files`].
//!
//! Une barre d'outils, le chemin, la liste du dossier (dossiers d'abord),
//! une ligne d'état ; le champ du nom ne paraît que le temps d'une saisie.
//! Tout se fait au clavier, la liste ayant le focus :
//!
//! | Touche | Effet |
//! |---|---|
//! | Flèches, Début, Fin, Page | choisir une entrée |
//! | Entrée, second clic | ouvrir le dossier ; un `.txt` s'ouvre dans « Notes » ; tout autre texte est lu ici |
//! | Retour arrière, Alt+↑ | dossier parent, ou quitter le fichier lu |
//! | Alt+←, Alt+→ | dossier précédent, dossier suivant (l'historique) |
//! | Ctrl+C, Ctrl+X, Ctrl+V | copier, couper, coller l'entrée choisie |
//! | Ctrl+H | montrer ou cacher les entrées dont le nom commence par un point |
//! | Ctrl+N, Ctrl+Maj+N | nouveau fichier, nouveau dossier : le nom, puis Entrée |
//! | F2, Ctrl+R | renommer : le nom, puis Entrée |
//! | Suppr | demander la suppression ; Tab puis Entrée la confirme, comme un clic sur « Supprimer » |
//! | Échap | abandonner la saisie ou la demande ; sinon relire le dossier |

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::fmt::Write as _;

use jaspe_desktop::ClientRequest;
use jaspe_desktop::Exposure;
use jaspe_geom::Size;
use jaspe_icons::{Atlas, IconId};
use jaspe_theme::{Token, font};
use jaspe_ui::{
    Action, ActionKind, Axis, Group, Input, Key, Kind, Reply, Style, Ui, UiError, WidgetId,
};
use jaspe_widgets::{Confirm, Label, List, TextField, Toolbar};

use crate::apps::{App, LOCKED, LOCKED_NOTE, NOTES, OpenSlot, Rows, wipe_string};
use crate::files::{
    FileKind, Files, FilesError, MAX_ENTRIES, Meta, join, read_start, size_text, split, text_of,
    valid_name,
};
use crate::ops::{CopyError, Failed, History, Left, copy_to, is_hidden, is_inside, parent};

/// Zone cliente que « Fichiers » demande.
pub(crate) const SIZE: Size = Size::new(480, 400);
/// Plus petite zone cliente.
pub(crate) const MIN: Size = Size::new(320, 240);

/// Lignes montrées d'un fichier lu, au plus.
const MAX_LINES: usize = 4096;

/// Nom montré du sous-arbre que le service a reçu.
const ROOT: &str = "Dossier personnel";
/// Un dossier sans rien : ce qu'on peut y faire.
const EMPTY: &str = "Ce dossier est vide. Ctrl+N y crée un fichier, Ctrl+Maj+N un dossier.";
/// Refus de modifier quoi que ce soit devant un fichier lu.
const READING: &str = "Retour arrière d'abord : rien ne se modifie pendant la lecture.";

/// Ce que l'utilisateur est en train de demander.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Pending {
    /// Nom d'un nouveau dossier attendu.
    NewDir,
    /// Nom d'un nouveau fichier attendu.
    NewFile,
    /// Nouveau nom de cette entrée attendu.
    Rename(String),
    /// Suppression de cette entrée demandée, pas encore confirmée.
    Delete(String),
}

/// Les noms que la demande porte sont mis à zéro quand elle tombe (terminée,
/// annulée, verrouillage).
impl Drop for Pending {
    fn drop(&mut self) {
        if let Self::Rename(name) | Self::Delete(name) = self {
            wipe_string(name);
        }
    }
}

/// Ce que l'utilisateur a copié ou coupé.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Clip {
    /// Coupé (le collage déplace) ou copié (le collage duplique).
    cut: bool,
    /// Chemin de l'entrée.
    path: String,
}

/// Le presse-papiers des fichiers, partagé entre les fenêtres.
pub(crate) type ClipSlot = Rc<RefCell<Option<Clip>>>;

/// Entrée montrée.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    name: String,
    meta: Meta,
}

/// Le nom d'une entrée est un contenu du volume : mis à zéro quand elle tombe
/// (relecture du dossier, verrouillage, fermeture).
impl Drop for Entry {
    fn drop(&mut self) {
        wipe_string(&mut self.name);
    }
}

/// Rangée à choisir après une relecture du dossier.
enum Choose<'n> {
    First,
    Name(&'n str),
    Index(usize),
}

/// L'explorateur d'une fenêtre.
pub(crate) struct Explorer {
    files: Rc<RefCell<dyn Files>>,
    /// Ce que la plateforme dit du volume, montré à la racine.
    note: Option<String>,
    folder: Option<IconId>,
    file: Option<IconId>,
    /// Outils : précédent, suivant, parent, nouveau dossier, nouveau
    /// fichier, renommer, supprimer.
    tools: [WidgetId; 7],
    path: WidgetId,
    list: WidgetId,
    /// Ce qui se lit au-dessus de la liste d'un dossier vide.
    empty: WidgetId,
    status: WidgetId,
    /// Rangée du champ du nom, ou des réponses à « supprimer ? ».
    row: WidgetId,
    /// La rangée de ces réponses : elle-même, « Supprimer », « Annuler ».
    choice: Option<Confirm>,
    /// Champ du nom, le temps d'une saisie.
    field: Option<WidgetId>,
    /// Dossier montré (vide : la racine).
    dir: String,
    entries: Vec<Entry>,
    /// Le dossier a plus d'entrées que la liste n'en montre.
    more: bool,
    /// Nom du fichier lu à la place du dossier.
    view: Option<String>,
    pending: Option<Pending>,
    /// Où déposer le chemin du texte que « Notes » doit ouvrir.
    slot: OpenSlot,
    /// Ce qui est copié ou coupé, pour toutes les fenêtres.
    clip: ClipSlot,
    /// Les dossiers visités.
    history: History,
    /// Les entrées dont le nom commence par un point sont montrées.
    show_hidden: bool,
    /// Demande au bureau, à lire après l'événement.
    ask: Option<ClientRequest>,
    /// Le volume est verrouillé : rien n'est montré ni fait sur les
    /// fichiers.
    locked: bool,
}

fn set_label(ui: &mut Ui<'static, 'static>, id: WidgetId, text: &str) {
    if let Some(t) = ui.get::<Label>(id).map(Label::text) {
        // Budget de texte épuisé : l'ancien texte reste.
        let _ = ui.set_text(id, t, text.as_bytes());
    }
}

/// Fil d'Ariane de `path` : jamais de « / », il n'y a pas de racine
/// globale dans Silex (charte 8.2).
fn crumbs(path: &str) -> String {
    let mut out = String::from(ROOT);
    for part in path.split('/').filter(|p| !p.is_empty()) {
        out.push_str(" › ");
        out.push_str(part);
    }
    out
}

/// Le nom finit-il par « .txt », casse ignorée ?
fn is_text_name(name: &str) -> bool {
    name.len() > 4
        && name
            .get(name.len().saturating_sub(4)..)
            .is_some_and(|end| end.eq_ignore_ascii_case(".txt"))
}

fn focus(ui: &mut Ui<'static, 'static>, id: WidgetId) {
    let mut work = ui.default_work();
    let _ = ui.set_focus(Some(id), true, &mut work);
}

impl Explorer {
    /// Bâtit l'interface dans `ui` et montre la racine.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub(crate) fn open(
        ui: &mut Ui<'static, 'static>,
        files: Rc<RefCell<dyn Files>>,
        note: Option<String>,
        (slot, clip): (OpenSlot, ClipSlot),
        atlas: &Atlas<'_>,
    ) -> Result<Self, UiError> {
        let root = ui.root();
        let bar = Toolbar::add(ui, root)?;
        let tools = [
            Toolbar::add_directional_tool(ui, bar, "left", "right", "Précédent (Alt+Gauche)")?,
            Toolbar::add_directional_tool(ui, bar, "right", "left", "Suivant (Alt+Droite)")?,
            Toolbar::add_tool(ui, bar, "up", "Dossier parent (Retour arrière)")?,
            Toolbar::add_tool(ui, bar, "folder-plus", "Nouveau dossier (Ctrl+Maj+N)")?,
            Toolbar::add_tool(ui, bar, "plus", "Nouveau fichier (Ctrl+N)")?,
            Toolbar::add_tool(ui, bar, "notepad", "Renommer (F2)")?,
            Toolbar::add_tool(ui, bar, "delete", "Supprimer (Suppr)")?,
        ];
        let path = Label::add(ui, root, ROOT, font::CORPS, Token::Texte)?;
        let empty = Label::add(ui, root, EMPTY, font::CORPS, Token::TexteDoux)?;
        let list = List::add(ui, root, Box::new(Rows::default()), true)?;
        let status = Label::add(ui, root, " ", font::CORPS, Token::TexteDoux)?;
        let row = ui.add(
            root,
            Style::new(Kind::Stack(Axis::Vertical)),
            Group::default(),
        )?;
        let mut explorer = Self {
            files,
            note,
            folder: atlas.id("folder-close"),
            file: atlas.id("file-text"),
            tools,
            path,
            list,
            empty,
            status,
            row,
            choice: None,
            field: None,
            dir: String::new(),
            entries: Vec::new(),
            more: false,
            view: None,
            pending: None,
            slot,
            clip,
            history: History::default(),
            show_hidden: false,
            ask: None,
            locked: false,
        };
        explorer.reload(ui, &Choose::First);
        focus(ui, list);
        explorer.enable_tools(ui);
        Ok(explorer)
    }

    /// Appelle le système de fichiers ; occupé ailleurs, il ne répond pas.
    fn with<R>(
        &self,
        f: impl FnOnce(&mut dyn Files) -> Result<R, FilesError>,
    ) -> Result<R, FilesError> {
        match self.files.try_borrow_mut() {
            Ok(mut files) => f(&mut *files),
            Err(_) => Err(FilesError::Unavailable),
        }
    }

    fn say(&self, ui: &mut Ui<'static, 'static>, text: &str) {
        set_label(ui, self.status, text);
    }

    /// Grise les outils qui ne feraient rien ici.
    fn enable_tools(&self, ui: &mut Ui<'static, 'static>) {
        let reading = self.view.is_some();
        let chosen = self.chosen(ui).is_some();
        let able = [
            reading || self.history.peek_back().is_some(),
            !reading && self.history.peek_forward().is_some(),
            reading || !self.dir.is_empty(),
            !reading,
            !reading,
            chosen,
            chosen,
        ];
        for (tool, able) in self.tools.into_iter().zip(able) {
            let _ = ui.set_disabled(tool, self.locked || !able);
        }
    }

    /// Entrée choisie dans la liste du dossier.
    fn chosen(&self, ui: &Ui<'static, 'static>) -> Option<(usize, &Entry)> {
        if self.view.is_some() {
            return None;
        }
        let index = ui.get::<List>(self.list).and_then(List::selected)?;
        self.entries.get(index).map(|e| (index, e))
    }

    /// Ce que la ligne d'état dit de l'entrée choisie.
    fn describe(&self, ui: &mut Ui<'static, 'static>) {
        let mut text = match self.entries.len() {
            0 => String::from("Dossier vide"),
            1 => String::from("1 élément"),
            n => format!("{n} éléments"),
        };
        if self.more {
            text.push_str(" montrés, il y en a d'autres");
        }
        match self.chosen(ui) {
            None => {}
            Some((_, e)) => {
                let what = match e.meta.kind {
                    FileKind::Dir => String::from("dossier"),
                    FileKind::File => size_text(e.meta.size),
                };
                let _ = write!(text, " — {}, {what}", e.name);
            }
        }
        if let Some(note) = self.note.as_deref().filter(|_| self.dir.is_empty()) {
            let _ = write!(text, ". {note}");
        }
        self.say(ui, &text);
    }

    /// Remplace les rangées de la liste et choisit `at`.
    fn show(&self, ui: &mut Ui<'static, 'static>, rows: Rows, at: Option<usize>) {
        let _ = ui.update::<List, _>(self.list, |list, texts| {
            list.set_model(texts, Box::new(rows));
            list.select(at);
            (Reply::REPAINT, ())
        });
        let _ = ui.set_hidden(self.empty, true);
    }

    /// Relit le dossier courant et le montre.
    fn load(
        &mut self,
        ui: &mut Ui<'static, 'static>,
        choose: &Choose<'_>,
    ) -> Result<(), FilesError> {
        let mut entries: Vec<Entry> = Vec::new();
        let mut more = false;
        let listed = self.with(|files| {
            files.list(&self.dir, &mut |name, meta| {
                if entries.len() >= MAX_ENTRIES {
                    more = true;
                    return false;
                }
                // Un nom hors des règles ne pourrait pas être rouvert.
                if valid_name(name) && (self.show_hidden || !is_hidden(name)) {
                    entries.push(Entry {
                        name: String::from(name),
                        meta,
                    });
                }
                true
            })
        });
        entries.sort_by(|a, b| {
            (a.meta.kind != FileKind::Dir, &a.name).cmp(&(b.meta.kind != FileKind::Dir, &b.name))
        });
        let last = entries.len().checked_sub(1);
        let at = match *choose {
            Choose::First => last.map(|_| 0),
            Choose::Name(name) => entries
                .iter()
                .position(|e| e.name == name)
                .or(last.map(|_| 0)),
            Choose::Index(index) => last.map(|l| index.min(l)),
        };
        let rows = entries
            .iter()
            .map(|e| {
                let icon = match e.meta.kind {
                    FileKind::Dir => self.folder,
                    FileKind::File => self.file,
                };
                (e.name.clone(), icon)
            })
            .collect();
        self.entries = entries;
        self.more = more;
        self.view = None;
        self.show(ui, Rows { rows, icons: true }, at);
        let _ = ui.set_hidden(self.empty, listed.is_err() || !self.entries.is_empty());
        set_label(ui, self.path, &crumbs(&self.dir));
        listed
    }

    /// [`Explorer::load`], la ligne d'état disant l'entrée choisie ou le
    /// refus.
    fn reload(&mut self, ui: &mut Ui<'static, 'static>, choose: &Choose<'_>) {
        match self.load(ui, choose) {
            Ok(()) => self.describe(ui),
            Err(e) => self.refuse(ui, e),
        }
    }

    /// Dit un refus, ou un changement dont l'issue est inconnue. Si c'est le
    /// service qui ne répond pas, la liste
    /// montrée n'est plus qu'un souvenir : le dossier est relu, et ce qui
    /// ne se lit plus n'est plus montré (un dossier disparu ramène au
    /// dossier personnel).
    fn refuse(&mut self, ui: &mut Ui<'static, 'static>, error: FilesError) {
        if !matches!(error, FilesError::Unavailable | FilesError::Unconfirmed) {
            self.say(ui, error.text());
            return;
        }
        self.finish(ui);
        self.refresh(ui);
        // La liste relue ne dit pas à elle seule ce qui s'est passé.
        if error == FilesError::Unconfirmed {
            self.say(ui, error.text());
        }
    }

    /// Relit le dossier courant en gardant, s'il existe encore, le choix.
    fn refresh(&mut self, ui: &mut Ui<'static, 'static>) {
        let chosen = self.chosen(ui).map(|(_, e)| e.name.clone());
        let choose = chosen.as_deref().map_or(Choose::First, Choose::Name);
        let mut read = self.load(ui, &choose);
        if read == Err(FilesError::NotFound) && !self.dir.is_empty() {
            wipe_string(&mut self.dir);
            read = self.load(ui, &Choose::First);
        }
        match read {
            Ok(()) => self.describe(ui),
            Err(FilesError::Unavailable) => self.say(
                ui,
                "Le service de fichiers ne répond pas. Échap : relire le dossier.",
            ),
            Err(e) => self.say(ui, e.text()),
        }
    }

    /// Change de dossier : l'ancien chemin est mis à zéro.
    fn set_dir(&mut self, dir: String) {
        let mut old = core::mem::replace(&mut self.dir, dir);
        wipe_string(&mut old);
    }

    /// Oublie la demande en cours et retire le champ du nom, ou les réponses
    /// à « supprimer ? ».
    fn finish(&mut self, ui: &mut Ui<'static, 'static>) {
        self.pending = None;
        if let Some(choice) = self.choice.take() {
            let held = ui.focused();
            let _ = ui.remove(choice.row);
            if held == Some(choice.safe) || held == Some(choice.danger) {
                focus(ui, self.list);
            }
        }
        if let Some(field) = self.field.take() {
            let _ = ui.remove(field);
            focus(ui, self.list);
        }
    }

    /// Ouvre la saisie d'un nom pour `pending`.
    fn begin(&mut self, ui: &mut Ui<'static, 'static>, pending: Pending) {
        if self.view.is_some() {
            self.say(ui, READING);
            return;
        }
        let (value, text) = match &pending {
            Pending::NewDir => ("", "Nom du nouveau dossier, puis Entrée. Échap annule."),
            Pending::NewFile => ("", "Nom du nouveau fichier, puis Entrée. Échap annule."),
            Pending::Rename(name) => (name.as_str(), "Nouveau nom, puis Entrée. Échap annule."),
            Pending::Delete(_) => return,
        };
        self.finish(ui);
        if let Ok(field) = TextField::add(ui, self.row, "Nom", "Nom", value) {
            self.field = Some(field);
            focus(ui, field);
            self.say(ui, text);
            self.pending = Some(pending);
        }
    }

    fn begin_rename(&mut self, ui: &mut Ui<'static, 'static>) {
        match self.chosen(ui).map(|(_, e)| e.name.clone()) {
            Some(name) => self.begin(ui, Pending::Rename(name)),
            None if self.view.is_some() => self.say(ui, READING),
            None => self.say(ui, "Rien à renommer."),
        }
    }

    /// Entrée dans le champ : crée ou renomme. Un refus laisse la saisie
    /// ouverte.
    fn submit(&mut self, ui: &mut Ui<'static, 'static>) {
        let Some(typed) = self
            .field
            .and_then(|f| ui.get::<TextField>(f))
            .map(TextField::text)
            .and_then(|t| ui.texts().get(t))
            .and_then(|b| core::str::from_utf8(b).ok())
            .map(|s| String::from(s.trim()))
        else {
            return;
        };
        let (result, done) = match &self.pending {
            Some(Pending::NewDir) => (
                join(&self.dir, &typed).and_then(|p| self.with(|f| f.create_dir(&p))),
                format!("Dossier « {typed} » créé."),
            ),
            Some(Pending::NewFile) => (
                join(&self.dir, &typed).and_then(|p| self.with(|f| f.create_file(&p))),
                format!("Fichier « {typed} » créé."),
            ),
            Some(Pending::Rename(old)) if *old == typed => (Ok(()), String::from(" ")),
            Some(Pending::Rename(old)) => (
                join(&self.dir, old).and_then(|from| {
                    let to = join(&self.dir, &typed)?;
                    self.with(|f| f.rename(&from, &to))
                }),
                format!("« {old} » renommé en « {typed} »."),
            ),
            Some(Pending::Delete(_)) | None => return,
        };
        match result {
            Ok(()) => {
                self.finish(ui);
                match self.load(ui, &Choose::Name(&typed)) {
                    Ok(()) => self.say(ui, &done),
                    Err(e) => self.refuse(ui, e),
                }
            }
            Err(e) => self.refuse(ui, e),
        }
    }

    /// Suppr : demande la suppression de l'entrée choisie. Déjà demandée,
    /// Suppr n'y répond pas ([`Confirm`]).
    fn delete(&mut self, ui: &mut Ui<'static, 'static>) {
        if self.view.is_some() {
            self.say(ui, READING);
            return;
        }
        let Some(name) = self.chosen(ui).map(|(_, e)| e.name.clone()) else {
            return;
        };
        if self.pending == Some(Pending::Delete(name.clone())) {
            return;
        }
        self.finish(ui);
        // Sans place pour les réponses, la question ne se pose pas.
        self.choice = Confirm::add(ui, self.row, "Annuler", "Supprimer", false).ok();
        if self.choice.is_some() {
            self.say(ui, &format!("Supprimer « {name} » pour toujours ?"));
            self.pending = Some(Pending::Delete(name));
        }
    }

    /// « Supprimer » : supprime l'entrée dont la question parle.
    fn erase(&mut self, ui: &mut Ui<'static, 'static>) {
        let name = match &self.pending {
            Some(Pending::Delete(name)) => name.clone(),
            _ => return,
        };
        let index = self.chosen(ui).map_or(0, |(i, _)| i);
        self.finish(ui);
        match join(&self.dir, &name).and_then(|p| self.with(|f| f.remove(&p))) {
            Ok(()) => match self.load(ui, &Choose::Index(index)) {
                Ok(()) => self.say(ui, &format!("« {name} » supprimé.")),
                Err(e) => self.refuse(ui, e),
            },
            Err(e) => self.refuse(ui, e),
        }
    }

    /// Retour arrière : quitte le fichier lu, sinon remonte d'un dossier.
    fn up(&mut self, ui: &mut Ui<'static, 'static>) {
        self.finish(ui);
        if let Some(name) = self.view.take() {
            self.reload(ui, &Choose::Name(&name));
            return;
        }
        if self.dir.is_empty() {
            self.say(ui, "Rien au-dessus du dossier personnel.");
            return;
        }
        let (above, name) = split(&self.dir);
        let (above, name) = (String::from(above), String::from(name));
        self.history.visit(&self.dir);
        self.set_dir(above);
        self.reload(ui, &Choose::Name(&name));
    }

    /// Alt+← ou Alt+→ : va au dossier d'avant ou d'après. Un fichier lu
    /// est d'abord quitté. Un dossier qui ne s'ouvre plus est oublié.
    fn go(&mut self, ui: &mut Ui<'static, 'static>, back: bool) {
        self.finish(ui);
        if let Some(name) = self.view.take() {
            self.reload(ui, &Choose::Name(&name));
            return;
        }
        let target = if back {
            self.history.peek_back()
        } else {
            self.history.peek_forward()
        };
        let Some(target) = target.map(String::from) else {
            let way = if back { "précédent" } else { "suivant" };
            self.say(ui, &format!("Pas de dossier {way}."));
            return;
        };
        let from = core::mem::replace(&mut self.dir, target.clone());
        // On retrouve, si on vient d'un sous-dossier, celui qu'on quittait.
        let left = from
            .strip_prefix(target.as_str())
            .map(|rest| rest.trim_start_matches('/'))
            .and_then(|rest| rest.split('/').next())
            .filter(|n| !n.is_empty())
            .map(String::from);
        let choose = left.as_deref().map_or(Choose::First, Choose::Name);
        match self.load(ui, &choose) {
            Ok(()) => {
                if back {
                    self.history.step_back(&from);
                } else {
                    self.history.step_forward(&from);
                }
                self.describe(ui);
            }
            Err(e) => {
                self.set_dir(from);
                self.history.forget(&target);
                let _ = self.load(ui, &Choose::First);
                self.refuse(ui, e);
            }
        }
    }

    /// Ctrl+H : montre ou cache les entrées qui commencent par un point.
    fn toggle_hidden(&mut self, ui: &mut Ui<'static, 'static>) {
        if self.view.is_some() {
            self.say(ui, READING);
            return;
        }
        self.finish(ui);
        self.show_hidden = !self.show_hidden;
        let chosen = self.chosen(ui).map(|(_, e)| e.name.clone());
        let choose = chosen.as_deref().map_or(Choose::First, Choose::Name);
        match self.load(ui, &choose) {
            Ok(()) => {
                let text = if self.show_hidden {
                    "Fichiers cachés montrés."
                } else {
                    "Fichiers cachés masqués."
                };
                self.say(ui, text);
            }
            Err(e) => self.refuse(ui, e),
        }
    }

    /// Ctrl+C ou Ctrl+X : retient l'entrée choisie pour la coller.
    fn remember(&mut self, ui: &mut Ui<'static, 'static>, cut: bool) {
        if self.view.is_some() {
            self.say(ui, READING);
            return;
        }
        self.finish(ui);
        let Some(name) = self.chosen(ui).map(|(_, e)| e.name.clone()) else {
            self.say(ui, "Rien à copier.");
            return;
        };
        match join(&self.dir, &name) {
            Ok(path) => {
                *self.clip.borrow_mut() = Some(Clip { cut, path });
                let what = if cut { "coupé" } else { "copié" };
                self.say(ui, &format!("« {name} » {what} : Ctrl+V pour le coller."));
            }
            Err(e) => self.say(ui, e.text()),
        }
    }

    /// Ctrl+V : déplace ou copie ce qui a été retenu dans le dossier
    /// montré. Rien n'est jamais écrasé ni supprimé.
    fn paste(&mut self, ui: &mut Ui<'static, 'static>) {
        if self.view.is_some() {
            self.say(ui, READING);
            return;
        }
        self.finish(ui);
        let Some(clip) = self.clip.borrow().clone() else {
            self.say(ui, "Rien à coller : copiez ou coupez d'abord.");
            return;
        };
        let name = String::from(split(&clip.path).1);
        let dir = self.dir.clone();
        if clip.cut && parent(&clip.path) == dir {
            self.say(ui, &format!("« {name} » est déjà dans ce dossier."));
            return;
        }
        let outcome = if clip.cut {
            (self.move_here(&clip.path, &dir, &name)).map_err(Failed::from)
        } else {
            self.copy_here(&clip.path, &dir, &name)
        };
        match outcome {
            Ok(new) => {
                if clip.cut {
                    *self.clip.borrow_mut() = None;
                }
                let done = match (clip.cut, new == name) {
                    (true, _) => format!("« {name} » déplacé ici."),
                    (false, true) => format!("« {name} » copié ici."),
                    (false, false) => format!("« {name} » copié ici, sous le nom « {new} »."),
                };
                // Une entrée cachée collée sans les cachés n'est pas montrée.
                match self.load(ui, &Choose::Name(&new)) {
                    Ok(()) => self.say(ui, &done),
                    Err(e) => self.refuse(ui, e),
                }
            }
            Err(failed) => {
                // Ce qui reste d'une copie manquée se voit dans la liste.
                if failed.left != Left::Nothing || matches!(failed.cause, CopyError::Files(_)) {
                    self.refresh(ui);
                }
                self.say(ui, &failed.text());
            }
        }
    }

    /// Déplace `from` dans `dir` sous `name`, sans rien écraser.
    fn move_here(&self, from: &str, dir: &str, name: &str) -> Result<String, CopyError> {
        if is_inside(dir, from) {
            return Err(CopyError::Inside);
        }
        let to = join(dir, name)?;
        self.with(|f| f.rename(from, &to))?;
        Ok(String::from(name))
    }

    /// Copie `from` dans `dir`, sous `name` ou, s'il est pris, sous un nom
    /// de copie.
    fn copy_here(&self, from: &str, dir: &str, name: &str) -> Result<String, Failed> {
        let mut files = self
            .files
            .try_borrow_mut()
            .map_err(|_| FilesError::Unavailable)?;
        copy_to(&mut *files, from, dir, name)
    }

    /// Entrée : ouvre le dossier choisi, lit le fichier choisi.
    fn enter(&mut self, ui: &mut Ui<'static, 'static>) {
        self.finish(ui);
        let Some(entry) = self.chosen(ui).map(|(_, e)| e.clone()) else {
            return;
        };
        let path = match join(&self.dir, &entry.name) {
            Ok(path) => path,
            Err(e) => {
                self.say(ui, e.text());
                return;
            }
        };
        match entry.meta.kind {
            FileKind::Dir => {
                let from = core::mem::replace(&mut self.dir, path);
                if let Err(e) = self.load(ui, &Choose::First) {
                    // Le dossier ne s'ouvre pas : on reste où l'on était.
                    self.set_dir(from);
                    let _ = self.load(ui, &Choose::Name(&entry.name));
                    self.refuse(ui, e);
                } else {
                    self.history.visit(&from);
                    self.describe(ui);
                }
            }
            // Un texte s'ouvre dans « Notes », où il se modifie ; tout
            // autre fichier est lu ici.
            FileKind::File if is_text_name(&entry.name) => {
                *self.slot.borrow_mut() = Some(path);
                self.ask = Some(ClientRequest::Launch(NOTES));
                self.say(ui, &format!("« {} » ouvert dans Notes.", entry.name));
            }
            FileKind::File => self.read(ui, &entry, &path),
        }
    }

    /// Lit le début du fichier et le montre s'il est un texte.
    fn read(&mut self, ui: &mut Ui<'static, 'static>, entry: &Entry, path: &str) {
        let bytes = match self.with(|f| read_start(f, path)) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.refuse(ui, e);
                return;
            }
        };
        let len = bytes.len();
        let Some(text) = text_of(&bytes) else {
            self.say(
                ui,
                &format!(
                    "« {} » n'est pas un texte ({}) : rien à lire.",
                    entry.name,
                    size_text(entry.meta.size)
                ),
            );
            return;
        };
        let rows = text
            .lines()
            .take(MAX_LINES)
            .map(|l| (l.replace('\t', "    "), None))
            .collect();
        self.show(ui, Rows { rows, icons: false }, None);
        self.view = Some(entry.name.clone());
        set_label(ui, self.path, &crumbs(path));
        let whole = u64::try_from(len).is_ok_and(|n| n >= entry.meta.size);
        self.say(
            ui,
            &format!(
                "{}{}. Retour arrière : revenir au dossier.",
                size_text(entry.meta.size),
                if whole { "" } else { ", début seulement" }
            ),
        );
    }
}

impl Explorer {
    /// Le volume se verrouille : liste, noms, historique, chemin, texte lu
    /// et presse-papiers de chemins sont mis à zéro et retirés ; un bandeau
    /// les remplace. Vider d'abord, dire ensuite : rien ici ne peut empêcher
    /// le verrouillage.
    fn forget(&mut self, ui: &mut Ui<'static, 'static>) {
        self.finish(ui);
        for entry in &mut self.entries {
            wipe_string(&mut entry.name);
        }
        self.entries.clear();
        self.history.wipe();
        wipe_string(&mut self.dir);
        if let Some(mut name) = self.view.take() {
            wipe_string(&mut name);
        }
        self.more = false;
        self.ask = None;
        if let Ok(mut clip) = self.clip.try_borrow_mut()
            && let Some(mut kept) = clip.take()
        {
            wipe_string(&mut kept.path);
        }
        if let Ok(mut slot) = self.slot.try_borrow_mut()
            && let Some(mut path) = slot.take()
        {
            wipe_string(&mut path);
        }
        let banner = Rows {
            rows: alloc::vec![(String::from(LOCKED), None)],
            icons: false,
        };
        self.show(ui, banner, None);
        set_label(ui, self.path, LOCKED);
        self.say(ui, LOCKED_NOTE);
        for tool in self.tools {
            let _ = ui.set_disabled(tool, true);
        }
    }

    /// Le volume s'ouvre : la racine est relue.
    fn reopen(&mut self, ui: &mut Ui<'static, 'static>) {
        self.reload(ui, &Choose::First);
        focus(ui, self.list);
        self.enable_tools(ui);
    }
}

impl Explorer {
    /// Les raccourcis de la fenêtre ; vrai : la touche est prise.
    fn shortcut(&mut self, ui: &mut Ui<'static, 'static>, input: Input) -> bool {
        let Input::KeyDown(key, mods) = input else {
            return false;
        };
        // Verrouillé : aucun raccourci de fichiers (Suppr, Ctrl+N, Alt+←…).
        if self.locked {
            return mods.ctrl || mods.alt || matches!(key, Key::Delete | Key::Backspace | Key::F2);
        }
        if mods.logo || mods.ctrl && mods.alt {
            return false;
        }
        if mods.alt {
            match key {
                Key::Left if !mods.shift => self.go(ui, true),
                Key::Right if !mods.shift => self.go(ui, false),
                Key::Up if !mods.shift => self.up(ui),
                _ => return false,
            }
            return true;
        }
        let on_list = ui.focused() == Some(self.list);
        match key {
            Key::Escape if self.pending.is_some() => {
                self.finish(ui);
                self.describe(ui);
            }
            // Échap sans rien à abandonner : relire le dossier.
            Key::Escape if on_list && self.view.is_none() => self.refresh(ui),
            Key::Char(c) if mods.ctrl => match (c.to_ascii_lowercase(), mods.shift) {
                ('n', true) => self.begin(ui, Pending::NewDir),
                ('n', false) => self.begin(ui, Pending::NewFile),
                ('r', false) => self.begin_rename(ui),
                ('h', false) => self.toggle_hidden(ui),
                // Dans le champ du nom, Ctrl+C, X et V sont au champ.
                ('c', false) if on_list => self.remember(ui, false),
                ('x', false) if on_list => self.remember(ui, true),
                ('v', false) if on_list => self.paste(ui),
                _ => return false,
            },
            Key::F2 if !mods.ctrl && !mods.shift => self.begin_rename(ui),
            Key::Backspace if on_list && !mods.ctrl && !mods.shift => self.up(ui),
            Key::Delete if on_list && !mods.ctrl && !mods.shift => self.delete(ui),
            _ => return false,
        }
        true
    }
}

impl App for Explorer {
    /// Des noms de fichiers, volume ouvert ; verrouillé, rien ne sort.
    fn exposure(&self) -> Exposure {
        Exposure::Shareable
    }

    fn shows_volume(&self) -> bool {
        true
    }

    fn volume_locked(&mut self, ui: &mut Ui<'static, 'static>, locked: bool) -> bool {
        if locked == self.locked {
            return false;
        }
        self.locked = locked;
        if locked {
            self.forget(ui);
        } else {
            self.reopen(ui);
        }
        true
    }

    fn input(&mut self, ui: &mut Ui<'static, 'static>, input: Input) -> bool {
        let taken = self.shortcut(ui, input);
        if taken && !self.locked {
            self.enable_tools(ui);
        }
        taken
    }

    fn request(&mut self) -> Option<ClientRequest> {
        self.ask.take()
    }

    fn action(&mut self, ui: &mut Ui<'static, 'static>, action: Action) {
        if self.locked {
            return;
        }
        let [back, forward, up, new_dir, new_file, rename, delete] = self.tools;
        match action.kind {
            ActionKind::Selected(_) if action.id == self.list => {
                // Choisir autre chose retire la demande de suppression.
                if matches!(self.pending, Some(Pending::Delete(_))) {
                    self.finish(ui);
                }
                if self.view.is_none() {
                    self.describe(ui);
                }
            }
            ActionKind::Activated if action.id == self.list => self.enter(ui),
            ActionKind::Activated if action.id == back => self.go(ui, true),
            ActionKind::Activated if action.id == forward => self.go(ui, false),
            ActionKind::Activated if action.id == up => self.up(ui),
            ActionKind::Activated if action.id == new_dir => self.begin(ui, Pending::NewDir),
            ActionKind::Activated if action.id == new_file => self.begin(ui, Pending::NewFile),
            ActionKind::Activated if action.id == rename => self.begin_rename(ui),
            ActionKind::Activated if action.id == delete => self.delete(ui),
            ActionKind::Activated if self.choice.is_some_and(|c| c.danger == action.id) => {
                self.erase(ui);
            }
            ActionKind::Activated if self.choice.is_some_and(|c| c.safe == action.id) => {
                self.finish(ui);
                self.describe(ui);
            }
            ActionKind::Submitted if Some(action.id) == self.field => self.submit(ui),
            _ => {}
        }
        // Un outil rend le clavier à la liste, sauf si un nom ou une réponse
        // est attendu.
        if self.tools.contains(&action.id) && self.field.is_none() && self.choice.is_none() {
            focus(ui, self.list);
        }
        self.enable_tools(ui);
    }
}

/// « Fichiers » qui demande s'il faut supprimer « photos ».
#[cfg(test)]
pub(crate) fn asked_to_delete() -> (
    Ui<'static, 'static>,
    Explorer,
    Rc<RefCell<crate::fake::MemoryFiles>>,
) {
    let mut fs = crate::fake::MemoryFiles::new();
    fs.create_dir("photos").unwrap();
    let files = Rc::new(RefCell::new(fs));
    let mut ui = crate::notes::bench();
    let atlas = Atlas::parse(jaspe_iconpark::ATLAS).unwrap();
    let slots = (OpenSlot::default(), ClipSlot::default());
    let mut app = Explorer::open(&mut ui, files.clone(), None, slots, &atlas).unwrap();
    app.delete(&mut ui);
    (ui, app, files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::MemoryFiles;
    use crate::notes::bench;

    /// Un dossier créé, puis renommé, puis supprimé, sans réponse : la liste
    /// relue montre ce qui est, et la phrase n'annonce ni échec ni réussite.
    #[test]
    fn a_change_without_an_answer_is_said_unconfirmed() {
        let mut fs = MemoryFiles::new();
        fs.set_unanswered(true);
        let files = Rc::new(RefCell::new(fs));
        let mut ui = bench();
        let atlas = Atlas::parse(jaspe_iconpark::ATLAS).unwrap();
        let slots = (OpenSlot::default(), ClipSlot::default());
        let mut app = Explorer::open(&mut ui, files.clone(), None, slots, &atlas).unwrap();
        let unsure = |app: &Explorer, ui: &Ui<'static, 'static>| {
            assert_eq!(
                crate::notes::read(ui, app.status),
                FilesError::Unconfirmed.text()
            );
        };
        app.begin(&mut ui, Pending::NewDir);
        let field = app.field.unwrap();
        let text = ui.get::<TextField>(field).unwrap().text();
        ui.set_text(field, text, b"photos").unwrap();
        app.submit(&mut ui);
        unsure(&app, &ui);
        assert!(app.field.is_none(), "rien à redemander sans vérifier");
        assert_eq!(app.entries.len(), 1, "la liste est relue");
        app.delete(&mut ui);
        app.erase(&mut ui);
        unsure(&app, &ui);
        assert!(app.entries.is_empty());
    }

    /// Les outils sans effet sont grisés, un outil rend le clavier à la liste,
    /// un dossier vide le dit, et « supprimer ? » se répond aussi à la souris.
    #[test]
    fn tools_and_questions_follow_what_can_be_done() {
        let mut fs = MemoryFiles::new();
        fs.create_dir("photos").unwrap();
        let files = Rc::new(RefCell::new(fs));
        let mut ui = bench();
        let atlas = Atlas::parse(jaspe_iconpark::ATLAS).unwrap();
        let slots = (OpenSlot::default(), ClipSlot::default());
        let mut app = Explorer::open(&mut ui, files.clone(), None, slots, &atlas).unwrap();
        let able = |app: &Explorer, ui: &Ui<'static, 'static>| {
            app.tools.map(|t| !ui.state(t).unwrap().disabled)
        };
        let press = |app: &mut Explorer, ui: &mut Ui<'static, 'static>, id| {
            let kind = ActionKind::Activated;
            app.action(ui, Action { id, kind });
        };
        assert_eq!(
            able(&app, &ui),
            [false, false, false, true, true, true, true]
        );
        let list = app.list;
        press(&mut app, &mut ui, list);
        assert_eq!(
            able(&app, &ui),
            [true, false, true, true, true, false, false]
        );
        assert_eq!(ui.hidden(app.empty), Some(false), "vide, et dit");
        let up = app.tools[2];
        focus(&mut ui, up);
        press(&mut app, &mut ui, up);
        assert_eq!(ui.focused(), Some(app.list));
        assert_eq!(ui.hidden(app.empty), Some(true));
        // La question, « Annuler », puis « Supprimer ».
        let delete = app.tools[6];
        press(&mut app, &mut ui, delete);
        let no = app.choice.unwrap().safe;
        press(&mut app, &mut ui, no);
        assert!(app.choice.is_none() && app.pending.is_none());
        assert_eq!(app.entries.len(), 1);
        press(&mut app, &mut ui, delete);
        let yes = app.choice.unwrap().danger;
        focus(&mut ui, yes);
        press(&mut app, &mut ui, yes);
        assert!(app.choice.is_none() && app.entries.is_empty());
        assert_eq!(ui.focused(), Some(app.list));
        assert!(files.borrow_mut().stat("photos").is_err());
    }

    /// Une copie manquée : la cause et l'endroit où elle est restée se
    /// lisent, et la liste relue la montre.
    #[test]
    fn a_failed_copy_says_where_it_was_left_and_reads_again() {
        let mut fs = MemoryFiles::new();
        fs.create_dir("photos").unwrap();
        fs.write("photos/a", b"a").unwrap();
        let fs = crate::ops::tests::Limited::new(fs, 1);
        let mut ui = bench();
        let atlas = Atlas::parse(jaspe_iconpark::ATLAS).unwrap();
        let clip = Clip {
            cut: false,
            path: String::from("photos"),
        };
        let slots = (OpenSlot::default(), Rc::new(RefCell::new(Some(clip))));
        let files = Rc::new(RefCell::new(fs));
        let mut app = Explorer::open(&mut ui, files, None, slots, &atlas).unwrap();
        assert_eq!(app.entries.len(), 1);
        app.paste(&mut ui);
        let said = crate::notes::read(&ui, app.status);
        assert!(said.contains(FilesError::QuotaExceeded.text()), "{said}");
        assert!(said.contains("laissée dans « copie incomplète 0 »"));
        assert!(app.entries.iter().any(|e| e.name == "copie incomplète 0"));
    }
}
