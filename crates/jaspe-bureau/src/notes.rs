//! « Notes » : un texte, ligne par ligne, qui s'ouvre et s'enregistre par
//! le trait [`Files`].
//!
//! Une barre d'outils (Ouvrir, Enregistrer, Enregistrer sous), le nom du
//! fichier, les lignes du document, le champ où l'on écrit, une ligne
//! d'état. Il n'y a pas encore d'éditeur de texte à plusieurs lignes dans
//! Jaspe : on ajoute des lignes à la fin et on retire la ligne choisie.
//!
//! | Touche | Effet |
//! |---|---|
//! | Entrée dans le champ | ajouter la ligne au document |
//! | Ctrl+O | ouvrir : le chemin depuis le dossier personnel, puis Entrée |
//! | Ctrl+S | enregistrer (le chemin est demandé la première fois) |
//! | Ctrl+Maj+S | enregistrer sous : le chemin, puis Entrée |
//! | Suppr, la liste ayant le clavier | retirer la ligne choisie |
//! | Échap | abandonner la question |
//!
//! Fermer la fenêtre ne demande rien : ce qui n'est pas enregistré est
//! perdu.

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use jaspe_geom::Size;
use jaspe_theme::{Token, font};
use jaspe_ui::{
    Action, ActionKind, Axis, Group, Input, Key, Kind, Reply, Style, Ui, UiError, WidgetId,
};
use jaspe_widgets::{Button, ButtonKind, Label, List, TextField, Toolbar};

use crate::apps::{App, Rows};
use crate::files::{Files, FilesError, MAX_PREVIEW, read_start, text_of, valid_path};

/// Zone cliente que « Notes » demande : elle tient, décorée, dans la zone
/// des fenêtres d'un écran de 800 × 600 (744 × 600).
pub(crate) const SIZE: Size = Size::new(420, 360);
/// Plus petite zone cliente.
pub(crate) const MIN: Size = Size::new(300, 260);
/// Lignes d'un document, au plus.
pub(crate) const MAX_LINES: usize = 4096;

const UNTITLED: &str = "Sans titre";
const NO_SERVICE: &str = "Aucun service de fichiers : le texte reste dans cette fenêtre.";

/// La question en cours : le champ attend un chemin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asking {
    Open,
    SaveAs,
}

/// Le bloc-notes d'une fenêtre.
pub(crate) struct Notes {
    files: Option<Rc<RefCell<dyn Files>>>,
    /// Outils : ouvrir, enregistrer, enregistrer sous.
    tools: [WidgetId; 3],
    name: WidgetId,
    list: WidgetId,
    /// Rangée du champ.
    row: WidgetId,
    field: WidgetId,
    add: WidgetId,
    status: WidgetId,
    lines: Vec<String>,
    /// Fichier du document.
    path: Option<String>,
    /// Le document a changé depuis son fichier.
    dirty: bool,
    asking: Option<Asking>,
}

fn set_label(ui: &mut Ui<'static, 'static>, id: WidgetId, text: &str) {
    if let Some(t) = ui.get::<Label>(id).map(Label::text) {
        // Budget de texte épuisé : l'ancien texte reste.
        let _ = ui.set_text(id, t, text.as_bytes());
    }
}

fn focus(ui: &mut Ui<'static, 'static>, id: WidgetId) {
    let mut work = ui.default_work();
    let _ = ui.set_focus(Some(id), true, &mut work);
}

fn line_field(ui: &mut Ui<'static, 'static>, row: WidgetId) -> Result<WidgetId, UiError> {
    TextField::add(ui, row, "Nouvelle ligne", "Écrire, puis Entrée", "")
}

impl Notes {
    /// Bâtit l'interface dans `ui` ; avec `open`, ouvre ce fichier.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub(crate) fn open(
        ui: &mut Ui<'static, 'static>,
        files: Option<Rc<RefCell<dyn Files>>>,
        open: Option<&str>,
    ) -> Result<Self, UiError> {
        let root = ui.root();
        let bar = Toolbar::add(ui, root)?;
        // Le jeu d'icônes retenu n'a pas de disquette : « ranger dans un
        // dossier » dit l'enregistrement.
        let tools = [
            Toolbar::add_tool(ui, bar, "folder-open", "Ouvrir (Ctrl+O)")?,
            Toolbar::add_tool(ui, bar, "folder-download", "Enregistrer (Ctrl+S)")?,
            Toolbar::add_tool(ui, bar, "document-folder", "Enregistrer sous (Ctrl+Maj+S)")?,
        ];
        let name = Label::add(ui, root, UNTITLED, font::CORPS, Token::Texte)?;
        let list = List::add(ui, root, Box::new(Rows::default()), true)?;
        let row = ui.add(
            root,
            Style::new(Kind::Stack(Axis::Vertical)),
            Group::default(),
        )?;
        let field = line_field(ui, row)?;
        let add = Button::add(ui, root, "Ajouter", ButtonKind::Primary, false)?;
        let status = Label::add(ui, root, " ", font::CORPS, Token::TexteDoux)?;
        let mut notes = Self {
            files,
            tools,
            name,
            list,
            row,
            field,
            add,
            status,
            lines: Vec::new(),
            path: None,
            dirty: false,
            asking: None,
        };
        focus(ui, field);
        if let Some(path) = open {
            notes.load(ui, path);
        }
        Ok(notes)
    }

    fn say(&self, ui: &mut Ui<'static, 'static>, text: &str) {
        set_label(ui, self.status, text);
    }

    /// Montre les lignes, la dernière en vue, et le nom du document.
    fn show(&self, ui: &mut Ui<'static, 'static>) {
        let rows = self.lines.iter().map(|l| (l.clone(), None)).collect();
        let last = self.lines.len().checked_sub(1);
        let _ = ui.update::<List, _>(self.list, |list, _| {
            list.set_model(Box::new(Rows { rows, icons: false }));
            list.select(last);
            (Reply::REPAINT, ())
        });
        let mut name = String::from(self.path.as_deref().unwrap_or(UNTITLED));
        if self.dirty {
            name.push_str(" (modifié)");
        }
        set_label(ui, self.name, &name);
    }

    /// Remplace le champ : vide pour une ligne, ou prêt pour un chemin.
    fn refield(&mut self, ui: &mut Ui<'static, 'static>, asking: Option<Asking>) {
        let _ = ui.remove(self.field);
        let made = match asking {
            None => line_field(ui, self.row),
            Some(_) => TextField::add(ui, self.row, "Chemin du fichier", "documents/liste.txt", ""),
        };
        if let Ok(field) = made {
            self.field = field;
            focus(ui, field);
        }
        self.asking = asking;
    }

    /// Texte du champ.
    fn typed(&self, ui: &Ui<'static, 'static>) -> Option<String> {
        ui.get::<TextField>(self.field)
            .map(TextField::text)
            .and_then(|t| ui.texts().get(t))
            .and_then(|b| core::str::from_utf8(b).ok())
            .map(String::from)
    }

    fn with<R>(
        &self,
        f: impl FnOnce(&mut dyn Files) -> Result<R, FilesError>,
    ) -> Result<R, FilesError> {
        let Some(files) = &self.files else {
            return Err(FilesError::Unavailable);
        };
        match files.try_borrow_mut() {
            Ok(mut files) => f(&mut *files),
            Err(_) => Err(FilesError::Unavailable),
        }
    }

    /// Pose une question, ou dit pourquoi elle ne se pose pas.
    fn ask(&mut self, ui: &mut Ui<'static, 'static>, asking: Asking) {
        if self.files.is_none() {
            self.say(ui, NO_SERVICE);
            return;
        }
        self.refield(ui, Some(asking));
        self.say(
            ui,
            match asking {
                Asking::Open => "Chemin du fichier à ouvrir, puis Entrée. Échap annule.",
                Asking::SaveAs => "Chemin où enregistrer, puis Entrée. Échap annule.",
            },
        );
    }

    /// Lit `path` et en fait le document ; un refus laisse tout en place
    /// et rend `false`.
    fn load(&mut self, ui: &mut Ui<'static, 'static>, path: &str) -> bool {
        let read = if valid_path(path) && !path.is_empty() {
            self.with(|f| {
                let size = f.stat(path)?.size;
                Ok((read_start(f, path)?, size))
            })
        } else {
            Err(FilesError::BadName)
        };
        let (bytes, size) = match read {
            Ok(read) => read,
            Err(e) => {
                self.say(ui, e.text());
                return false;
            }
        };
        // Un fichier lu en partie serait tronqué à l'enregistrement.
        if u64::try_from(bytes.len()).is_ok_and(|n| n < size) {
            self.say(
                ui,
                &format!("Trop grand pour Notes ({MAX_PREVIEW} octets au plus) : pas ouvert."),
            );
            return false;
        }
        let Some(text) = text_of(&bytes) else {
            self.say(ui, "Ce fichier n'est pas un texte : pas ouvert.");
            return false;
        };
        if text.lines().count() > MAX_LINES {
            self.say(ui, "Trop de lignes pour Notes : pas ouvert.");
            return false;
        }
        self.lines = text.lines().map(|l| l.replace('\t', "    ")).collect();
        self.path = Some(String::from(path));
        self.dirty = false;
        self.show(ui);
        self.say(ui, &format!("« {path} » ouvert."));
        true
    }

    /// Écrit le document dans `path` ; un refus laisse tout en place et
    /// rend `false`.
    fn store(&mut self, ui: &mut Ui<'static, 'static>, path: &str) -> bool {
        if !valid_path(path) || path.is_empty() {
            self.say(ui, FilesError::BadName.text());
            return false;
        }
        let mut text = String::new();
        for line in &self.lines {
            text.push_str(line);
            text.push('\n');
        }
        match self.with(|f| f.write(path, text.as_bytes())) {
            Ok(()) => {
                self.path = Some(String::from(path));
                self.dirty = false;
                self.show(ui);
                self.say(ui, &format!("Enregistré dans « {path} »."));
                true
            }
            Err(e) => {
                self.say(ui, &format!("Pas enregistré. {}", e.text()));
                false
            }
        }
    }

    /// Ctrl+S : dans le fichier du document, ou la question s'il n'en a
    /// pas.
    fn save(&mut self, ui: &mut Ui<'static, 'static>) {
        if self.files.is_none() {
            self.say(ui, NO_SERVICE);
            return;
        }
        match self.path.clone() {
            Some(path) => {
                let _ = self.store(ui, &path);
            }
            None => self.ask(ui, Asking::SaveAs),
        }
    }

    /// Entrée dans le champ, ou le bouton : répond à la question, sinon
    /// ajoute la ligne.
    fn submit(&mut self, ui: &mut Ui<'static, 'static>) {
        let Some(typed) = self.typed(ui) else {
            return;
        };
        match self.asking {
            Some(asking) => {
                let path = typed.trim();
                let done = match asking {
                    Asking::Open => self.load(ui, path),
                    Asking::SaveAs => self.store(ui, path),
                };
                // Un refus laisse la question ouverte.
                if done {
                    self.refield(ui, None);
                }
            }
            None => {
                if typed.trim().is_empty() {
                    return;
                }
                if self.lines.len() >= MAX_LINES {
                    self.say(ui, "Le document est plein.");
                    return;
                }
                self.lines.push(typed);
                self.dirty = true;
                self.show(ui);
                self.refield(ui, None);
                self.say(ui, " ");
            }
        }
    }

    /// Suppr : retire la ligne choisie.
    fn delete(&mut self, ui: &mut Ui<'static, 'static>) {
        let Some(index) = ui
            .get::<List>(self.list)
            .and_then(List::selected)
            .filter(|i| *i < self.lines.len())
        else {
            return;
        };
        self.lines.remove(index);
        self.dirty = true;
        self.show(ui);
        let next = self.lines.len().checked_sub(1).map(|last| index.min(last));
        let _ = ui.update::<List, _>(self.list, |list, _| {
            list.select(next);
            (Reply::REPAINT, ())
        });
    }
}

impl App for Notes {
    fn input(&mut self, ui: &mut Ui<'static, 'static>, input: Input) -> bool {
        let Input::KeyDown(key, mods) = input else {
            return false;
        };
        if mods.alt || mods.logo {
            return false;
        }
        match key {
            Key::Escape if self.asking.is_some() => {
                self.refield(ui, None);
                self.say(ui, " ");
            }
            Key::Char(c) if mods.ctrl => match (c.to_ascii_lowercase(), mods.shift) {
                ('o', false) => self.ask(ui, Asking::Open),
                ('s', false) => self.save(ui),
                ('s', true) => self.ask(ui, Asking::SaveAs),
                _ => return false,
            },
            Key::Delete if ui.focused() == Some(self.list) && !mods.ctrl && !mods.shift => {
                self.delete(ui);
            }
            _ => return false,
        }
        true
    }

    fn action(&mut self, ui: &mut Ui<'static, 'static>, action: Action) {
        let [open, save, save_as] = self.tools;
        match action.kind {
            ActionKind::Submitted if action.id == self.field => self.submit(ui),
            ActionKind::Activated if action.id == self.add => self.submit(ui),
            ActionKind::Activated if action.id == open => self.ask(ui, Asking::Open),
            ActionKind::Activated if action.id == save => self.save(ui),
            ActionKind::Activated if action.id == save_as => self.ask(ui, Asking::SaveAs),
            _ => {}
        }
    }
}
