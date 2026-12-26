//! « Notes » : un texte, ligne par ligne, qui s'ouvre et s'enregistre par
//! le trait [`Files`].
//!
//! Une barre d'outils (Ouvrir, Enregistrer, Enregistrer sous), le nom du
//! fichier, les lignes du document, le champ où l'on écrit, une ligne
//! d'état. Il n'y a pas encore d'éditeur de texte à plusieurs lignes dans
//! Jaspe : le document est une liste de lignes, et chacune s'écrit et se
//! corrige dans le champ (curseur, insertion, suppression, sélection).
//!
//! | Touche | Effet |
//! |---|---|
//! | Entrée dans le champ | ajouter la ligne après la ligne choisie |
//! | Entrée sur une ligne, second clic | la corriger dans le champ ; Entrée la remplace |
//! | Suppr, la liste ayant le clavier | retirer la ligne choisie |
//! | Ctrl+O | ouvrir : le chemin depuis le dossier personnel, puis Entrée |
//! | Ctrl+S | enregistrer (le chemin est demandé la première fois) |
//! | Ctrl+Maj+S | enregistrer sous : le chemin, puis Entrée |
//! | Échap | abandonner la question ou la correction |
//!
//! Un texte modifié n'est pas perdu sans qu'on le demande : fermer la
//! fenêtre, arrêter le bureau ou ouvrir un autre fichier pose la question
//! « Enregistrer », « Ne pas enregistrer », « Annuler ». Le titre de la
//! fenêtre porte le nom du fichier et « (modifié) ».

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use jaspe_desktop::ClientRequest;
use jaspe_desktop::Exposure;
use jaspe_geom::Size;
use jaspe_theme::{Token, font};
use jaspe_ui::{
    Action, ActionKind, Axis, Group, Input, Key, Kind, Reply, Space, Style, Ui, UiError, WidgetId,
};
use jaspe_widgets::{Button, ButtonKind, Label, List, MAX_FIELD_BYTES, TextField, Toolbar};

use crate::apps::{App, LOCKED, LOCKED_NOTE, Rows, wipe_string};
use crate::files::{Files, FilesError, MAX_PREVIEW, read_start, text_of, valid_path};

/// Zone cliente que « Notes » demande : elle tient, décorée, dans la zone
/// des fenêtres d'un écran de 800 × 600 (744 × 600).
pub(crate) const SIZE: Size = Size::new(420, 360);
/// Plus petite zone cliente.
pub(crate) const MIN: Size = Size::new(300, 260);
/// Lignes d'un document, au plus.
pub(crate) const MAX_LINES: usize = 4096;

const UNTITLED: &str = "Sans titre";
/// Ni « enregistré » ni « pas enregistré » ([`Kept::Unsure`]).
const UNCONFIRMED: &str = "Enregistrement non confirmé : il a peut-être eu lieu. Vérifiez le fichier avant de recommencer.";
const NO_SERVICE: &str = "Aucun service de fichiers : le texte reste dans cette fenêtre.";

/// Un chemin que le champ attend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asking {
    Open,
    SaveAs,
}

/// Ce que montre la rangée du bas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Le champ d'une ligne neuve et « Ajouter ».
    Write,
    /// Le champ porte la ligne de ce rang, à corriger.
    Edit(usize),
    /// Le champ attend un chemin.
    Ask(Asking),
    /// Les trois boutons de la question « enregistrer ? ».
    Confirm,
}

/// Ce qui attend la réponse à « enregistrer ? ».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    /// Fermer la fenêtre.
    Close,
    /// Demander le chemin d'un fichier à ouvrir.
    Open,
}

/// Où en est le document par rapport à son fichier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kept {
    /// Le fichier porte ce texte.
    Saved,
    /// Le texte a changé depuis son fichier.
    Changed,
    /// Écrit sans réponse : le fichier porte peut-être ce texte. Reste vrai
    /// jusqu'à un enregistrement réussi ou une modification.
    Unsure,
}

impl Kept {
    /// La marque à côté du nom.
    const fn mark(self) -> &'static str {
        match self {
            Self::Saved => "",
            Self::Changed => " (modifié)",
            Self::Unsure => " (non confirmé)",
        }
    }

    /// Ce qui se lit à la place du texte, volume verrouillé (deux rangées :
    /// la fenêtre est étroite).
    const fn locked(self) -> &'static [&'static str] {
        match self {
            Self::Saved => &[],
            Self::Changed => &[
                "Votre texte non enregistré est gardé",
                "en mémoire ; il revient au déverrouillage.",
            ],
            Self::Unsure => &[
                "L'enregistrement n'est pas confirmé. Votre texte",
                "est gardé en mémoire ; il revient au déverrouillage.",
            ],
        }
    }
}

/// Le bloc-notes d'une fenêtre.
pub(crate) struct Notes {
    files: Option<Rc<RefCell<dyn Files>>>,
    /// Outils : ouvrir, enregistrer, enregistrer sous.
    tools: [WidgetId; 3],
    name: WidgetId,
    list: WidgetId,
    /// Rangée du bas : le champ et son bouton, ou les trois boutons.
    row: WidgetId,
    /// Ce que la rangée contient, à retirer quand elle change.
    content: Vec<WidgetId>,
    /// Le champ (hors de la question « enregistrer ? »).
    field: Option<WidgetId>,
    /// Le bouton qui valide le champ.
    ok: Option<WidgetId>,
    /// Enregistrer, ne pas enregistrer, annuler.
    choices: Option<[WidgetId; 3]>,
    status: WidgetId,
    lines: Vec<String>,
    /// Fichier du document.
    path: Option<String>,
    kept: Kept,
    mode: Mode,
    after: Option<After>,
    /// Titre de la fenêtre, tel que demandé au bureau.
    title: String,
    /// Demandes au bureau, la plus ancienne en tête.
    asks: Vec<ClientRequest>,
    /// Le volume est verrouillé : le document n'est plus montré (sa mémoire
    /// n'est gardée que s'il est à enregistrer).
    locked: bool,
}

/// Les lignes du document sont mises à zéro quand la fenêtre tombe.
impl Drop for Notes {
    fn drop(&mut self) {
        for line in &mut self.lines {
            wipe_string(line);
        }
    }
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
            Style {
                gap: Space::S,
                ..Style::new(Kind::Stack(Axis::Vertical))
            },
            Group::default(),
        )?;
        let status = Label::add(ui, root, " ", font::CORPS, Token::TexteDoux)?;
        let mut notes = Self {
            files,
            tools,
            name,
            list,
            row,
            content: Vec::new(),
            field: None,
            ok: None,
            choices: None,
            status,
            lines: Vec::new(),
            path: None,
            kept: Kept::Saved,
            mode: Mode::Write,
            after: None,
            title: String::new(),
            asks: Vec::new(),
            locked: false,
        };
        notes.retool(ui, Mode::Write, "");
        if let Some(path) = open {
            notes.load(ui, path);
        }
        Ok(notes)
    }

    fn say(&self, ui: &mut Ui<'static, 'static>, text: &str) {
        set_label(ui, self.status, text);
    }

    /// Montre les lignes, `chosen` choisie et en vue, le nom du document,
    /// et tient le titre de la fenêtre à jour.
    fn show(&mut self, ui: &mut Ui<'static, 'static>, chosen: Option<usize>) {
        let rows = self.lines.iter().map(|l| (l.clone(), None)).collect();
        let chosen = self
            .lines
            .len()
            .checked_sub(1)
            .map(|last| chosen.map_or(last, |c| c.min(last)));
        let _ = ui.update::<List, _>(self.list, |list, texts| {
            list.set_model(texts, Box::new(Rows { rows, icons: false }));
            list.select(chosen);
            (Reply::REPAINT, ())
        });
        self.mark(ui);
    }

    /// Le nom du document et la marque de [`Kept::mark`], dans la fenêtre et
    /// dans son titre.
    fn mark(&mut self, ui: &mut Ui<'static, 'static>) {
        // Verrouillé : ni nom de fichier ni titre ne sont montrés.
        if self.locked {
            return;
        }
        let mark = self.kept.mark();
        let name = format!("{}{mark}", self.path.as_deref().unwrap_or(UNTITLED));
        set_label(ui, self.name, &name);
        // Dans la barre de titre, le nom du fichier sans son dossier ; un
        // document neuf et intact n'a pas de titre.
        let title = match &self.path {
            Some(path) => format!("{}{mark}", path.rsplit('/').next().unwrap_or(path)),
            None if self.dirty() => format!("{UNTITLED}{mark}"),
            None => String::new(),
        };
        if title != self.title {
            self.title.clone_from(&title);
            self.asks.push(ClientRequest::Title(title));
        }
    }

    /// Un texte à ne pas perdre : modifié, ou peut-être pas enregistré.
    fn dirty(&self) -> bool {
        self.kept != Kept::Saved
    }

    /// Le document change : il est « modifié ».
    fn touch(&mut self, ui: &mut Ui<'static, 'static>, chosen: Option<usize>) {
        self.kept = Kept::Changed;
        self.show(ui, chosen);
    }

    /// Refait la rangée du bas pour `mode` ; `value` est le texte de
    /// départ du champ. Un budget épuisé laisse la rangée vide : les
    /// raccourcis du clavier restent.
    fn retool(&mut self, ui: &mut Ui<'static, 'static>, mode: Mode, value: &str) {
        for id in self.content.drain(..) {
            let _ = ui.remove(id);
        }
        (self.field, self.ok, self.choices) = (None, None, None);
        // Volume verrouillé : seule la question « enregistrer ? » a un
        // contrôle ; aucun champ où taper (la frappe n'entrerait nulle part).
        if self.locked && mode != Mode::Confirm {
            self.mode = Mode::Write;
            return;
        }
        self.mode = mode;
        let made = match mode {
            Mode::Confirm => self.choice_row(ui),
            Mode::Write => {
                self.field_row(ui, "Nouvelle ligne", "Écrire, puis Entrée", "", "Ajouter")
            }
            Mode::Edit(_) => self.field_row(ui, "Ligne à corriger", "", value, "Remplacer"),
            Mode::Ask(Asking::Open) => {
                self.field_row(ui, "Chemin du fichier", "documents/liste.txt", "", "Ouvrir")
            }
            Mode::Ask(Asking::SaveAs) => self.field_row(
                ui,
                "Chemin du fichier",
                "documents/liste.txt",
                "",
                "Enregistrer",
            ),
        };
        if let Ok(first) = made {
            focus(ui, first);
        }
    }

    /// Un champ et le bouton qui le valide ; rend le champ.
    fn field_row(
        &mut self,
        ui: &mut Ui<'static, 'static>,
        name: &str,
        hint: &str,
        value: &str,
        ok: &str,
    ) -> Result<WidgetId, UiError> {
        let field = TextField::add(ui, self.row, name, hint, value)?;
        self.content.push(field);
        self.field = Some(field);
        let ok = Button::add(ui, self.row, ok, ButtonKind::Primary, false)?;
        self.content.push(ok);
        self.ok = Some(ok);
        Ok(field)
    }

    /// Les trois réponses à « enregistrer ? » ; rend la première.
    fn choice_row(&mut self, ui: &mut Ui<'static, 'static>) -> Result<WidgetId, UiError> {
        let group = ui.add(
            self.row,
            Style {
                gap: Space::S,
                ..Style::new(Kind::Stack(Axis::Horizontal))
            },
            Group::default(),
        )?;
        self.content.push(group);
        let save = Button::add(ui, group, "Enregistrer", ButtonKind::Primary, false)?;
        let drop = Button::add(ui, group, "Ne pas enregistrer", ButtonKind::Normal, false)?;
        let cancel = Button::add(ui, group, "Annuler", ButtonKind::Normal, false)?;
        self.choices = Some([save, drop, cancel]);
        Ok(save)
    }

    /// Texte du champ.
    fn typed(&self, ui: &Ui<'static, 'static>) -> Option<String> {
        ui.get::<TextField>(self.field?)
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

    /// Demande un chemin ; sans service de fichiers, le dit et rend
    /// `false`.
    fn ask(&mut self, ui: &mut Ui<'static, 'static>, asking: Asking) -> bool {
        if self.files.is_none() {
            self.say(ui, NO_SERVICE);
            return false;
        }
        self.retool(ui, Mode::Ask(asking), "");
        self.say(
            ui,
            match asking {
                Asking::Open => "Chemin du fichier à ouvrir, puis Entrée. Échap annule.",
                Asking::SaveAs => "Chemin où enregistrer, puis Entrée. Échap annule.",
            },
        );
        true
    }

    /// Pose « enregistrer ? » avant `after`.
    fn confirm(&mut self, ui: &mut Ui<'static, 'static>, after: After) {
        self.after = Some(after);
        self.retool(ui, Mode::Confirm, "");
        self.say(
            ui,
            match (self.kept, after) {
                (Kept::Unsure, After::Close) => {
                    "Enregistrement non confirmé : enregistrer avant de fermer ?"
                }
                (Kept::Unsure, After::Open) => {
                    "Enregistrement non confirmé : enregistrer avant d'en ouvrir un autre ?"
                }
                (_, After::Close) => "Texte modifié : l'enregistrer avant de fermer ?",
                (_, After::Open) => "Texte modifié : l'enregistrer avant d'en ouvrir un autre ?",
            },
        );
    }

    /// Abandonne la question ou la correction en cours : tout reste.
    pub(crate) fn cancel(&mut self, ui: &mut Ui<'static, 'static>) {
        self.after = None;
        self.retool(ui, Mode::Write, "");
        self.say(ui, " ");
    }

    /// Le texte est en sûreté, ou abandonné : fait ce qui attendait.
    fn proceed(&mut self, ui: &mut Ui<'static, 'static>) {
        match self.after.take() {
            Some(After::Close) => self.asks.push(ClientRequest::Close),
            Some(After::Open) => {
                if !self.ask(ui, Asking::Open) {
                    self.retool(ui, Mode::Write, "");
                }
            }
            None => {
                if self.mode != Mode::Write {
                    self.retool(ui, Mode::Write, "");
                }
            }
        }
    }

    /// Ctrl+O ou l'outil : un texte modifié pose d'abord la question.
    fn open_other(&mut self, ui: &mut Ui<'static, 'static>) {
        if self.dirty() {
            self.confirm(ui, After::Open);
        } else {
            self.after = None;
            let _ = self.ask(ui, Asking::Open);
        }
    }

    /// Le bureau veut fermer la fenêtre : `true` s'il n'y a rien à
    /// perdre ; sinon la question se pose et la fenêtre reste.
    pub(crate) fn closing(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        if !self.dirty() {
            return true;
        }
        self.confirm(ui, After::Close);
        false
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
        self.kept = Kept::Saved;
        self.show(ui, None);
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
                self.kept = Kept::Saved;
                self.mark(ui);
                self.say(ui, &format!("Enregistré dans « {path} »."));
                true
            }
            Err(e) => {
                // Le fichier peut être absent, vide ou inchangé : le
                // document reste à enregistrer. Un refus ne tranche pas
                // l'enregistrement incertain d'avant.
                if e == FilesError::Unconfirmed {
                    self.kept = Kept::Unsure;
                } else if self.kept == Kept::Saved {
                    self.kept = Kept::Changed;
                }
                self.mark(ui);
                if e == FilesError::Unconfirmed {
                    self.say(ui, UNCONFIRMED);
                } else {
                    self.say(ui, &format!("Pas enregistré. {}", e.text()));
                }
                false
            }
        }
    }

    /// Ctrl+S, l'outil ou « Enregistrer » : dans le fichier du document,
    /// ou la question du chemin s'il n'en a pas. Ce qui attendait
    /// l'enregistrement suit s'il réussit, et attend encore sinon.
    fn save(&mut self, ui: &mut Ui<'static, 'static>) {
        if self.files.is_none() {
            self.say(ui, NO_SERVICE);
            return;
        }
        match self.path.clone() {
            Some(path) => {
                if self.store(ui, &path) {
                    self.proceed(ui);
                }
            }
            None => {
                let _ = self.ask(ui, Asking::SaveAs);
            }
        }
    }

    /// Entrée dans le champ, ou son bouton : répond à la question,
    /// remplace la ligne corrigée, ou ajoute la ligne.
    fn submit(&mut self, ui: &mut Ui<'static, 'static>) {
        let Some(typed) = self.typed(ui) else {
            return;
        };
        match self.mode {
            Mode::Confirm => {}
            // Un refus laisse la question ouverte.
            Mode::Ask(Asking::Open) => {
                if self.load(ui, typed.trim()) {
                    self.after = None;
                    self.retool(ui, Mode::Write, "");
                }
            }
            Mode::Ask(Asking::SaveAs) => {
                if self.store(ui, typed.trim()) {
                    self.proceed(ui);
                }
            }
            Mode::Edit(index) => {
                if let Some(line) = self.lines.get_mut(index) {
                    *line = typed;
                    self.touch(ui, Some(index));
                }
                self.retool(ui, Mode::Write, "");
                self.say(ui, " ");
            }
            Mode::Write => {
                if typed.trim().is_empty() {
                    return;
                }
                if self.lines.len() >= MAX_LINES {
                    self.say(ui, "Le document est plein.");
                    return;
                }
                // Après la ligne choisie : la dernière, tant qu'on n'en
                // choisit pas une autre.
                let at = self.chosen(ui).map_or(self.lines.len(), |i| {
                    i.saturating_add(1).min(self.lines.len())
                });
                self.lines.insert(at, typed);
                self.touch(ui, Some(at));
                self.retool(ui, Mode::Write, "");
                self.say(ui, " ");
            }
        }
    }

    /// Rang de la ligne choisie.
    fn chosen(&self, ui: &Ui<'static, 'static>) -> Option<usize> {
        ui.get::<List>(self.list)
            .and_then(List::selected)
            .filter(|i| *i < self.lines.len())
    }

    /// Entrée ou second clic sur une ligne : elle passe dans le champ.
    fn edit(&mut self, ui: &mut Ui<'static, 'static>) {
        if self.mode == Mode::Confirm {
            return;
        }
        let Some(index) = self.chosen(ui) else {
            return;
        };
        let line = self.lines.get(index).cloned().unwrap_or_default();
        // Le champ couperait une ligne plus longue que lui.
        if line.len() > MAX_FIELD_BYTES {
            self.say(
                ui,
                &format!(
                    "Ligne trop longue pour être corrigée ici ({MAX_FIELD_BYTES} octets au plus)."
                ),
            );
            return;
        }
        self.after = None;
        self.retool(ui, Mode::Edit(index), &line);
        self.say(
            ui,
            &format!(
                "Ligne {} : Entrée la remplace, Échap abandonne.",
                index.saturating_add(1)
            ),
        );
    }

    /// Suppr : retire la ligne choisie.
    fn delete(&mut self, ui: &mut Ui<'static, 'static>) {
        let Some(index) = self.chosen(ui) else {
            return;
        };
        self.lines.remove(index);
        self.touch(ui, Some(index));
    }
}

impl Notes {
    /// Ce que la liste montre, volume verrouillé.
    fn banner(&self) -> impl Iterator<Item = &'static str> {
        core::iter::once(LOCKED).chain(self.kept.locked().iter().copied())
    }

    /// Le volume se verrouille. Un document intact est effacé de la mémoire
    /// (son chemin reste, pour le rouvrir). Un document modifié, ou
    /// dont l'enregistrement n'est pas confirmé, reste en mémoire, sans être montré : le bureau ne peut ni
    /// l'enregistrer (le volume est fermé) ni le perdre sans le dire. Dans
    /// les deux cas le nom du fichier et le titre de la fenêtre disparaissent,
    /// la rangée du bas n'a plus de champ, et un bandeau le dit.
    fn forget(&mut self, ui: &mut Ui<'static, 'static>) {
        if !self.dirty() {
            for line in &mut self.lines {
                wipe_string(line);
            }
            self.lines.clear();
        }
        // Plus de champ (ligne neuve, chemin tapé) : ce qui y était est
        // retiré, la question « enregistrer ? » aussi.
        for id in self.content.drain(..) {
            let _ = ui.remove(id);
        }
        (self.field, self.ok, self.choices) = (None, None, None);
        self.mode = Mode::Write;
        self.after = None;
        let rows = (self.banner()).map(|line| (String::from(line), None));
        let rows = rows.collect();
        let _ = ui.update::<List, _>(self.list, |list, texts| {
            list.set_model(texts, Box::new(Rows { rows, icons: false }));
            list.select(None);
            (Reply::REPAINT, ())
        });
        set_label(ui, self.name, LOCKED);
        self.say(ui, LOCKED_NOTE);
        if !self.title.is_empty() {
            wipe_string(&mut self.title);
            self.asks.push(ClientRequest::Title(String::new()));
        }
    }

    /// Le volume s'ouvre : un document modifié revient tel quel, un
    /// document intact est relu de son fichier.
    fn reopen(&mut self, ui: &mut Ui<'static, 'static>) {
        self.retool(ui, Mode::Write, "");
        match (self.dirty(), self.path.clone()) {
            (false, Some(path)) => {
                if !self.load(ui, &path) {
                    self.show(ui, None);
                }
            }
            _ => self.show(ui, None),
        }
        if self.kept == Kept::Unsure {
            self.say(ui, UNCONFIRMED);
        }
    }
}

impl App for Notes {
    /// Un document, volume ouvert ; verrouillé, rien ne sort.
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
        let Input::KeyDown(key, mods) = input else {
            return false;
        };
        // Verrouillé : pas d'ouverture, de ligne corrigée, de suppression ni
        // d'enregistrement ; le volume est fermé, le texte reste gardé.
        if self.locked {
            let shortcut = mods.ctrl || mods.alt || mods.logo || key == Key::Delete;
            if shortcut {
                self.say(ui, LOCKED_NOTE);
            }
            return shortcut;
        }
        if mods.alt || mods.logo {
            return false;
        }
        match key {
            Key::Escape if self.mode != Mode::Write => self.cancel(ui),
            Key::Char(c) if mods.ctrl => match (c.to_ascii_lowercase(), mods.shift) {
                // La question posée attend sa réponse.
                ('o', false) if self.mode != Mode::Confirm => self.open_other(ui),
                ('o', false) => {}
                ('s', false) => self.save(ui),
                ('s', true) if self.mode != Mode::Confirm => {
                    let _ = self.ask(ui, Asking::SaveAs);
                }
                ('s', true) => {}
                _ => return false,
            },
            Key::Delete
                if self.mode == Mode::Write
                    && ui.focused() == Some(self.list)
                    && !mods.ctrl
                    && !mods.shift =>
            {
                self.delete(ui);
            }
            _ => return false,
        }
        true
    }

    fn action(&mut self, ui: &mut Ui<'static, 'static>, action: Action) {
        // Verrouillé : seule la question « enregistrer ? » (fermer la
        // fenêtre) répond ; ni liste, ni outils, ni champ.
        if self.locked && self.choices.is_none() {
            return;
        }
        let [open, save, save_as] = self.tools;
        let id = Some(action.id);
        match action.kind {
            ActionKind::Submitted if id == self.field => self.submit(ui),
            ActionKind::Activated if id == self.ok => self.submit(ui),
            ActionKind::Activated if action.id == self.list => self.edit(ui),
            ActionKind::Activated => {
                if let Some([yes, no, cancel]) = self.choices {
                    if action.id == yes {
                        self.save(ui);
                    } else if action.id == no {
                        self.proceed(ui);
                    } else if action.id == cancel {
                        self.cancel(ui);
                    }
                } else if action.id == open {
                    self.open_other(ui);
                } else if action.id == save {
                    self.save(ui);
                } else if action.id == save_as {
                    let _ = self.ask(ui, Asking::SaveAs);
                }
            }
            _ => {}
        }
    }

    fn close(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        self.closing(ui)
    }

    fn request(&mut self) -> Option<ClientRequest> {
        (!self.asks.is_empty()).then(|| self.asks.remove(0))
    }
}

/// Une interface vide, pour les essais des applications.
#[cfg(test)]
pub(crate) fn bench() -> Ui<'static, 'static> {
    let fonts = crate::unlock::tests::fonts();
    let mut ui = Ui::new(fonts, Style::new(Kind::Stack(Axis::Vertical))).unwrap();
    ui.set_atlas(jaspe_icons::Atlas::parse(jaspe_iconpark::ATLAS).unwrap());
    ui
}

/// Ce que dit le texte `label`.
#[cfg(test)]
pub(crate) fn read(ui: &Ui<'static, 'static>, label: WidgetId) -> String {
    let text = ui.get::<Label>(label).unwrap().text();
    String::from(core::str::from_utf8(ui.texts().get(text).unwrap()).unwrap())
}

/// Tout ce que la fenêtre montre.
#[cfg(test)]
pub(crate) fn tree(ui: &mut Ui<'static, 'static>) -> String {
    let mut work = ui.default_work();
    ui.frame(jaspe_geom::Size::new(480, 360), &mut work)
        .unwrap();
    let mut out = String::new();
    ui.write_tree(&mut out).unwrap();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::MemoryFiles;

    /// Un enregistrement sans réponse n'est dit ni fait ni manqué ; le
    /// document reste modifié, et le suivant l'enregistre.
    #[test]
    fn a_save_without_an_answer_is_said_unconfirmed() {
        let files = Rc::new(RefCell::new(MemoryFiles::new()));
        files.borrow_mut().set_unanswered(true);
        let mut ui = bench();
        let mut app = Notes::open(&mut ui, Some(files.clone()), None).unwrap();
        app.lines.push(String::from("pain"));
        assert!(!app.store(&mut ui, "a.txt"));
        assert_eq!(read(&ui, app.status), UNCONFIRMED);
        assert!(app.dirty());
        // Verrouillé puis rouvert : toujours ni fait ni manqué.
        assert!(app.volume_locked(&mut ui, true));
        let hidden = tree(&mut ui);
        let banner = |app: &Notes| app.banner().collect::<Vec<_>>().join(" ");
        assert_eq!(app.lines, ["pain"]);
        assert!(!banner(&app).contains("non enregistré"));
        assert!(banner(&app).contains("n'est pas confirmé"));
        assert!(!hidden.contains("pain") && !hidden.contains("a.txt"));
        assert!(app.volume_locked(&mut ui, false));
        assert_eq!(read(&ui, app.status), UNCONFIRMED);
        assert_eq!(app.lines, ["pain"]);
        // Fermer pose la question, sans parler d'un texte modifié.
        assert!(!app.closing(&mut ui));
        assert!(read(&ui, app.status).contains("non confirmé"));
        app.cancel(&mut ui);
        // Un refus franc ne tranche pas l'enregistrement d'avant.
        files.borrow_mut().set_locked(true);
        assert!(!app.store(&mut ui, "a.txt"));
        files.borrow_mut().set_locked(false);
        app.volume_locked(&mut ui, true);
        assert!(!banner(&app).contains("non enregistré"));
        app.volume_locked(&mut ui, false);
        // Modifié depuis, le texte n'est pas enregistré : cela se dit.
        app.touch(&mut ui, None);
        app.volume_locked(&mut ui, true);
        assert!(banner(&app).contains("non enregistré"));
        app.volume_locked(&mut ui, false);
        files.borrow_mut().set_unanswered(false);
        assert!(app.store(&mut ui, "a.txt"));
        assert!(!app.dirty() && read(&ui, app.status).starts_with("Enregistré"));
    }
}
