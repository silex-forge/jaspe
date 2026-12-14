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
//! | Retour arrière | dossier parent, ou quitter le fichier lu |
//! | Ctrl+N, Ctrl+Maj+N | nouveau fichier, nouveau dossier : le nom, puis Entrée |
//! | F2, Ctrl+R | renommer : le nom, puis Entrée |
//! | Suppr, deux fois | supprimer (la première demande, la seconde confirme) |
//! | Échap | abandonner la saisie ou la demande ; sinon relire le dossier |

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::fmt::Write as _;

use jaspe_desktop::ClientRequest;
use jaspe_geom::Size;
use jaspe_icons::{Atlas, IconId};
use jaspe_theme::{Token, font};
use jaspe_ui::{
    Action, ActionKind, Axis, Group, Input, Key, Kind, Reply, Style, Ui, UiError, WidgetId,
};
use jaspe_widgets::{Label, List, TextField, Toolbar};

use crate::apps::{App, NOTES, OpenSlot, Rows};
use crate::files::{
    FileKind, Files, FilesError, MAX_ENTRIES, Meta, join, read_start, size_text, split, text_of,
    valid_name,
};

/// Zone cliente que « Fichiers » demande.
pub(crate) const SIZE: Size = Size::new(480, 400);
/// Plus petite zone cliente.
pub(crate) const MIN: Size = Size::new(320, 240);

/// Lignes montrées d'un fichier lu, au plus.
const MAX_LINES: usize = 4096;

/// Nom montré du sous-arbre que le service a reçu.
const ROOT: &str = "Dossier personnel";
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

/// Entrée montrée.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    name: String,
    meta: Meta,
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
    /// Outils : parent, nouveau dossier, nouveau fichier, renommer,
    /// supprimer.
    tools: [WidgetId; 5],
    path: WidgetId,
    list: WidgetId,
    status: WidgetId,
    /// Rangée du champ du nom.
    row: WidgetId,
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
    /// Demande au bureau, à lire après l'événement.
    ask: Option<ClientRequest>,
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
        slot: OpenSlot,
        atlas: &Atlas<'_>,
    ) -> Result<Self, UiError> {
        let root = ui.root();
        let bar = Toolbar::add(ui, root)?;
        let tools = [
            Toolbar::add_tool(ui, bar, "up", "Dossier parent (Retour arrière)")?,
            Toolbar::add_tool(ui, bar, "folder-plus", "Nouveau dossier (Ctrl+Maj+N)")?,
            Toolbar::add_tool(ui, bar, "plus", "Nouveau fichier (Ctrl+N)")?,
            Toolbar::add_tool(ui, bar, "notepad", "Renommer (Ctrl+R)")?,
            Toolbar::add_tool(ui, bar, "delete", "Supprimer (Suppr, deux fois)")?,
        ];
        let path = Label::add(ui, root, ROOT, font::CORPS, Token::Texte)?;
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
            status,
            row,
            field: None,
            dir: String::new(),
            entries: Vec::new(),
            more: false,
            view: None,
            pending: None,
            slot,
            ask: None,
        };
        explorer.reload(ui, &Choose::First);
        focus(ui, list);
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
        let _ = ui.update::<List, _>(self.list, |list, _| {
            list.set_model(Box::new(rows));
            list.select(at);
            (Reply::REPAINT, ())
        });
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
                if valid_name(name) {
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

    /// Dit un refus. Si c'est le service qui ne répond pas, la liste
    /// montrée n'est plus qu'un souvenir : le dossier est relu, et ce qui
    /// ne se lit plus n'est plus montré (un dossier disparu ramène au
    /// dossier personnel).
    fn refuse(&mut self, ui: &mut Ui<'static, 'static>, error: FilesError) {
        if error != FilesError::Unavailable {
            self.say(ui, error.text());
            return;
        }
        self.finish(ui);
        self.refresh(ui);
    }

    /// Relit le dossier courant en gardant, s'il existe encore, le choix.
    fn refresh(&mut self, ui: &mut Ui<'static, 'static>) {
        let chosen = self.chosen(ui).map(|(_, e)| e.name.clone());
        let choose = chosen.as_deref().map_or(Choose::First, Choose::Name);
        let mut read = self.load(ui, &choose);
        if read == Err(FilesError::NotFound) && !self.dir.is_empty() {
            self.dir.clear();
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

    /// Oublie la demande en cours et retire le champ du nom.
    fn finish(&mut self, ui: &mut Ui<'static, 'static>) {
        self.pending = None;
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

    /// Suppr : demande la suppression de l'entrée choisie, ou la fait si
    /// elle vient d'être demandée.
    fn delete(&mut self, ui: &mut Ui<'static, 'static>) {
        if self.view.is_some() {
            self.say(ui, READING);
            return;
        }
        let Some((index, name)) = self.chosen(ui).map(|(i, e)| (i, e.name.clone())) else {
            return;
        };
        let confirmed = self.pending == Some(Pending::Delete(name.clone()));
        self.finish(ui);
        if !confirmed {
            self.pending = Some(Pending::Delete(name.clone()));
            self.say(
                ui,
                &format!("Supprimer « {name} » ? Suppr encore pour confirmer, Échap pour garder."),
            );
            return;
        }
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
        let (parent, name) = split(&self.dir);
        let (parent, name) = (String::from(parent), String::from(name));
        self.dir = parent;
        self.reload(ui, &Choose::Name(&name));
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
                    self.dir = from;
                    let _ = self.load(ui, &Choose::Name(&entry.name));
                    self.refuse(ui, e);
                } else {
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

impl App for Explorer {
    fn input(&mut self, ui: &mut Ui<'static, 'static>, input: Input) -> bool {
        let Input::KeyDown(key, mods) = input else {
            return false;
        };
        if mods.alt || mods.logo {
            return false;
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
                _ => return false,
            },
            Key::F2 if !mods.ctrl && !mods.shift => self.begin_rename(ui),
            Key::Backspace if on_list && !mods.ctrl && !mods.shift => self.up(ui),
            Key::Delete if on_list && !mods.ctrl && !mods.shift => self.delete(ui),
            _ => return false,
        }
        true
    }

    fn request(&mut self) -> Option<ClientRequest> {
        self.ask.take()
    }

    fn action(&mut self, ui: &mut Ui<'static, 'static>, action: Action) {
        let [up, new_dir, new_file, rename, delete] = self.tools;
        match action.kind {
            ActionKind::Selected(_) if action.id == self.list => {
                // Choisir autre chose retire la demande de suppression.
                if matches!(self.pending, Some(Pending::Delete(_))) {
                    self.pending = None;
                }
                if self.view.is_none() {
                    self.describe(ui);
                }
            }
            ActionKind::Activated if action.id == self.list => self.enter(ui),
            ActionKind::Activated if action.id == up => self.up(ui),
            ActionKind::Activated if action.id == new_dir => self.begin(ui, Pending::NewDir),
            ActionKind::Activated if action.id == new_file => self.begin(ui, Pending::NewFile),
            ActionKind::Activated if action.id == rename => self.begin_rename(ui),
            ActionKind::Activated if action.id == delete => self.delete(ui),
            ActionKind::Submitted if Some(action.id) == self.field => self.submit(ui),
            _ => {}
        }
    }
}
