//! « Réglages » : une fenêtre, une barre latérale de catégories à gauche
//! (avec une recherche en tête, qui trouve n'importe quel réglage par un
//! mot), le panneau de la catégorie à droite.
//!
//! L'application ne fait qu'écrire le magasin de réglages
//! (`jaspe-reglages`, derrière le trait [`Settings`]) : c'est le bureau,
//! abonné à ses clés, qui applique un changement. Un panneau qui n'a pas
//! de service derrière lui le dit, sans faux réglage.
//!
//! | Touche | Effet |
//! |---|---|
//! | Tab, Maj+Tab | recherche, catégories, réglages du panneau |
//! | Flèches | changer de catégorie, de choix |
//! | Entrée (catégories) | aller au premier réglage du panneau |
//! | Ctrl+F | la recherche |
//! | Échap (recherche) | effacer la recherche |

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use jaspe_desktop::ClientRequest;
use jaspe_geom::{Fixed, Size};
use jaspe_icons::Atlas;
use jaspe_reglages::silex::{CLOCK, DESKTOP_SCHEMA, SCHEME, SUPER_KEY, THEME};
use jaspe_reglages::{Error, Keeping, KeyDef, Kind, Settings, Value, contains_folded, matches};
use jaspe_theme::{Token, font, height};
use jaspe_ui::{
    Action, ActionKind, Axis, Dim, Edges, Group, Input, Key, Kind as Layout, Reply, Space, Style,
    Ui, UiError, WidgetId,
};
use jaspe_widgets::{Button, ButtonKind, Label, List, ScrollArea, Switch, TextField};

use crate::apps::{App, HARDWARE, Rows};

/// Zone cliente que « Réglages » demande.
pub(crate) const SIZE: Size = Size::new(820, 540);
/// Plus petite zone cliente.
pub(crate) const MIN: Size = Size::new(520, 360);
/// Largeur de la barre latérale.
const SIDEBAR: i32 = 248;

/// Une catégorie de la barre latérale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Category {
    Appearance,
    Desktop,
    About,
}

impl Category {
    /// Les catégories, dans l'ordre de la barre.
    pub(crate) const ALL: [Self; 3] = [Self::Appearance, Self::Desktop, Self::About];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Appearance => "Apparence",
            Self::Desktop => "Bureau et lanceur",
            Self::About => "À propos",
        }
    }

    const fn icon(self) -> &'static str {
        match self {
            Self::Appearance => "picture",
            Self::Desktop => "view-grid-card",
            Self::About => "info",
        }
    }

    /// Mots qui font trouver la catégorie, en plus de son nom.
    const fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::Appearance => &[
                "thème",
                "couleur",
                "accent",
                "fond d'écran",
                "sombre",
                "clair",
            ],
            Self::Desktop => &["panneau", "lanceur", "horloge", "touche silex", "fenêtres"],
            Self::About => &["version", "matériel", "système", "silex", "briques"],
        }
    }

    /// Catégorie d'une clé du magasin.
    fn of(key: &str) -> Option<Self> {
        match key {
            THEME | SCHEME => Some(Self::Appearance),
            CLOCK | SUPER_KEY => Some(Self::Desktop),
            _ => None,
        }
    }
}

/// Réglage trouvable qui n'est pas une clé du magasin (un panneau qui
/// explique, un réglage grisé) : sa catégorie, son libellé, ses mots.
const ITEMS: &[(Category, &str, &[&str])] = &[
    (
        Category::Appearance,
        "Fond d'écran",
        &["image", "papier peint"],
    ),
    (
        Category::Appearance,
        "Transparence",
        &["effets", "verre", "givré"],
    ),
    (Category::Appearance, "Flou", &["effets", "arrière-plan"]),
    (
        Category::About,
        "Version de Silex",
        &["briques", "jaspe", "basalte"],
    ),
    (
        Category::About,
        "Matériel",
        &["processeur", "mémoire", "inventaire"],
    ),
];

/// Ce qu'une rangée de la barre montre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// Une catégorie.
    Category(Category),
    /// Une clé, dans sa catégorie.
    Key(Category, &'static str),
    /// Un réglage sans clé, dans sa catégorie (rang dans [`ITEMS`]).
    Item(Category, usize),
}

impl Target {
    const fn category(self) -> Category {
        match self {
            Self::Category(c) | Self::Key(c, _) | Self::Item(c, _) => c,
        }
    }
}

/// Ce que fait un widget du panneau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    /// Interrupteur d'une clé oui-non, ou d'une clé à deux choix (le
    /// premier à l'arrêt, le second en marche).
    Switch(&'static KeyDef),
    /// Liste des choix d'une clé.
    Choices(&'static KeyDef),
    /// Bouton qui lance une application du lanceur.
    Launch(usize),
}

/// Lignes d'« À propos » données par la plateforme : une brique et sa
/// version, ou un fait sur la machine.
pub type AboutLines = Vec<(String, String)>;

/// L'application.
pub(crate) struct SettingsApp {
    settings: Rc<RefCell<dyn Settings>>,
    about: AboutLines,
    atlas: Atlas<'static>,
    search: WidgetId,
    list: WidgetId,
    title: WidgetId,
    note: WidgetId,
    panel: WidgetId,
    /// Ce que montre chaque rangée de la barre.
    rows: Vec<Target>,
    current: Category,
    controls: Vec<(WidgetId, Control)>,
    ask: Option<ClientRequest>,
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

fn stack(
    ui: &mut Ui<'static, 'static>,
    parent: WidgetId,
    axis: Axis,
    gap: Space,
) -> Result<WidgetId, UiError> {
    let mut style = Style::new(Layout::Stack(axis));
    style.gap = gap;
    ui.add(parent, style, Group::default())
}

/// Ce que l'interface dit de la garde des réglages ; rien quand tout va
/// bien.
pub(crate) const fn keeping_note(keeping: Result<Keeping, Error>) -> &'static str {
    match keeping {
        Ok(Keeping::Disk) => " ",
        Ok(Keeping::Memory) => {
            "Réglages gardés en mémoire seulement : aucun volume persistant, ils seront perdus à l'arrêt."
        }
        Ok(Keeping::DiskFailed) => {
            "Le disque a refusé les réglages : gardés en mémoire seulement jusqu'au prochain démarrage."
        }
        Err(_) => "Le service des réglages ne répond pas : rien ne peut être changé.",
    }
}

impl SettingsApp {
    /// Bâtit la fenêtre dans `ui` (pile horizontale, sans marge) et montre
    /// la première catégorie.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub(crate) fn open(
        ui: &mut Ui<'static, 'static>,
        settings: Rc<RefCell<dyn Settings>>,
        about: AboutLines,
        atlas: &Atlas<'static>,
    ) -> Result<Self, UiError> {
        let root = ui.root();
        let mut side = Style::new(Layout::Stack(Axis::Vertical));
        side.width = Dim::Px(Fixed::from_int(SIDEBAR));
        side.padding = Edges::all(Space::S);
        side.gap = Space::S;
        let sidebar = ui.add(
            root,
            side,
            Group {
                background: Some(Token::Eleve),
            },
        )?;
        let search = TextField::add(ui, sidebar, "Rechercher un réglage", "Rechercher", "")?;
        let list = List::add(ui, sidebar, Box::new(Rows::default()), true)?;
        let mut body = Style::new(Layout::Stack(Axis::Vertical));
        body.width = Dim::Fill(1);
        body.padding = Edges::all(Space::L);
        body.gap = Space::M;
        let body = ui.add(root, body, Group::default())?;
        let title = Label::add(ui, body, " ", font::ENTETE, Token::Texte)?;
        let note = Label::add(ui, body, " ", font::CORPS, Token::TexteDoux)?;
        // Un panneau plus haut que la fenêtre défile au lieu de se
        // tasser : chaque réglage garde sa taille.
        let panel = ScrollArea::add(ui, body)?;
        let mut style = ui.style(panel)?;
        style.gap = Space::L;
        style.height = Dim::Fill(1);
        ui.set_style(panel, style)?;
        let mut app = Self {
            settings,
            about,
            atlas: atlas.clone(),
            search,
            list,
            title,
            note,
            panel,
            rows: Vec::new(),
            current: Category::Appearance,
            controls: Vec::new(),
            ask: None,
        };
        app.refill(ui, "");
        app.show(ui, Category::Appearance);
        app.say_keeping(ui);
        focus(ui, list);
        Ok(app)
    }

    fn say_keeping(&self, ui: &mut Ui<'static, 'static>) {
        let keeping = self
            .settings
            .try_borrow_mut()
            .map_or(Err(Error::Link), |mut s| s.keeping());
        let note = keeping_note(keeping);
        set_label(ui, self.note, note);
        // Rien à dire : la ligne ne prend pas de place.
        let _ = ui.set_hidden(self.note, note == " ");
    }

    /// Remplit la barre : les catégories, ou ce que la recherche trouve.
    fn refill(&mut self, ui: &mut Ui<'static, 'static>, query: &str) {
        self.rows = targets(query);
        let rows = self
            .rows
            .iter()
            .map(|t| {
                let text = match *t {
                    Target::Category(c) => String::from(c.name()),
                    Target::Key(c, key) => {
                        let label = DESKTOP_SCHEMA
                            .keys
                            .iter()
                            .find(|d| d.id == key)
                            .map_or(key, |d| d.label.fr);
                        format!("{label} · {}", c.name())
                    }
                    Target::Item(c, i) => {
                        format!("{} · {}", ITEMS.get(i).map_or("", |it| it.1), c.name())
                    }
                };
                (text, self.atlas.id(t.category().icon()))
            })
            .collect();
        let at = self
            .rows
            .iter()
            .position(|t| *t == Target::Category(self.current))
            .or((!self.rows.is_empty()).then_some(0));
        let _ = ui.update::<List, _>(self.list, |list, _| {
            list.set_model(Box::new(Rows { rows, icons: true }));
            list.select(at);
            (Reply::REPAINT, ())
        });
        if self.rows.is_empty() {
            set_label(ui, self.title, &format!("Aucun réglage pour « {query} »"));
        }
    }

    /// Montre le panneau de `category`.
    fn show(&mut self, ui: &mut Ui<'static, 'static>, category: Category) {
        self.current = category;
        set_label(ui, self.title, category.name());
        let kids: Vec<WidgetId> = ui.children(self.panel).collect();
        for kid in kids {
            let _ = ui.remove(kid);
        }
        self.controls.clear();
        // Un panneau qui manque de budget reste à moitié bâti, la fenêtre
        // avec : rien n'est perdu de ce qui est écrit au magasin.
        let _ = match category {
            Category::Appearance => self.appearance(ui),
            Category::Desktop => self.desktop(ui),
            Category::About => self.about(ui),
        };
    }

    /// Un réglage : son libellé, son contrôle, une phrase d'aide.
    fn setting(
        &mut self,
        ui: &mut Ui<'static, 'static>,
        def: &'static KeyDef,
        help: Option<&str>,
    ) -> Result<(), UiError> {
        let group = stack(ui, self.panel, Axis::Vertical, Space::S)?;
        Label::add(ui, group, def.label.fr, font::CORPS_FORT, Token::Texte)?;
        let value = self
            .settings
            .try_borrow_mut()
            .ok()
            .and_then(|mut s| s.get(def.id).ok())
            .unwrap_or_else(|| Value::from(def.initial));
        let choices = def.choices();
        let control = match (def.kind, &value) {
            (Kind::Bool, Value::Bool(on)) => {
                let mut work = ui.default_work();
                let id = Switch::add(ui, group, "Non", "Oui", *on, &mut work)?;
                (id, Control::Switch(def))
            }
            (Kind::Choice(_), Value::Choice(current)) if choices.len() == 2 => {
                let on = choices.get(1).is_some_and(|c| c.id == current);
                let (off_label, on_label) = (
                    choices.first().map_or("", |c| c.label.fr),
                    choices.get(1).map_or("", |c| c.label.fr),
                );
                let mut work = ui.default_work();
                let id = Switch::add(ui, group, off_label, on_label, on, &mut work)?;
                (id, Control::Switch(def))
            }
            (Kind::Choice(_), Value::Choice(current)) => {
                let rows = choices
                    .iter()
                    .map(|c| (String::from(c.label.fr), None))
                    .collect();
                let id = List::add(ui, group, Box::new(Rows { rows, icons: false }), true)?;
                let row = i32::try_from(height::LIGNE_DENSE).unwrap_or(28);
                let tall = row.saturating_mul(i32::try_from(choices.len()).unwrap_or(1));
                let mut style = ui.style(id)?;
                style.height = Dim::Px(Fixed::from_int(tall));
                style.max_width = Fixed::from_int(320);
                ui.set_style(id, style)?;
                let at = choices.iter().position(|c| c.id == current);
                let _ = ui.update::<List, _>(id, |list, _| {
                    list.select(at);
                    (Reply::REPAINT, ())
                });
                (id, Control::Choices(def))
            }
            _ => return Ok(()),
        };
        self.controls.push(control);
        if let Some(help) = help {
            Label::add(ui, group, help, font::CORPS, Token::TexteDoux)?;
        }
        Ok(())
    }

    /// Un réglage sans service : son nom, ce qui manque, son contrôle
    /// grisé s'il en a un.
    fn absent(
        &mut self,
        ui: &mut Ui<'static, 'static>,
        name: &str,
        why: &str,
        switch: bool,
    ) -> Result<(), UiError> {
        let group = stack(ui, self.panel, Axis::Vertical, Space::S)?;
        Label::add(ui, group, name, font::CORPS_FORT, Token::Texte)?;
        if switch {
            let mut work = ui.default_work();
            let id = Switch::add(ui, group, "Non", "Oui", false, &mut work)?;
            ui.set_disabled(id, true)?;
        }
        Label::add(ui, group, why, font::CORPS, Token::TexteDoux)?;
        Ok(())
    }

    fn key(id: &str) -> Option<&'static KeyDef> {
        DESKTOP_SCHEMA.keys.iter().find(|d| d.id == id)
    }

    fn appearance(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        if let Some(def) = Self::key(THEME) {
            self.setting(ui, def, None)?;
        }
        if let Some(def) = Self::key(SCHEME) {
            self.setting(
                ui,
                def,
                Some("L'accent des boutons choisis, du focus et des icônes."),
            )?;
        }
        self.absent(
            ui,
            "Fond d'écran",
            "Le bureau n'a pas encore d'image de fond : sa couleur suit le thème.",
            false,
        )?;
        self.absent(
            ui,
            "Transparence et flou",
            "Nécessite le rendu par carte graphique : le rendu sur le processeur reste opaque.",
            true,
        )
    }

    fn desktop(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        if let Some(def) = Self::key(CLOCK) {
            self.setting(ui, def, None)?;
        }
        if let Some(def) = Self::key(SUPER_KEY) {
            self.setting(
                ui,
                def,
                Some("Le logo du panneau ouvre toujours le lanceur. Alt-Tab passe d'une fenêtre à l'autre."),
            )?;
        }
        Ok(())
    }

    fn about(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        let group = stack(ui, self.panel, Axis::Vertical, Space::S)?;
        Label::add(
            ui,
            group,
            "Version de Silex",
            font::CORPS_FORT,
            Token::Texte,
        )?;
        let jaspe = format!("Jaspe {} — l'interface", env!("CARGO_PKG_VERSION"));
        Label::add(ui, group, &jaspe, font::CORPS, Token::Texte)?;
        if self.about.is_empty() {
            Label::add(
                ui,
                group,
                "Les versions des autres briques ne sont pas connues de cette plateforme.",
                font::CORPS,
                Token::TexteDoux,
            )?;
        }
        let lines: Vec<String> = self
            .about
            .iter()
            .map(|(name, value)| format!("{name} {value}"))
            .collect();
        for line in &lines {
            Label::add(ui, group, line, font::CORPS, Token::Texte)?;
        }
        let group = stack(ui, self.panel, Axis::Vertical, Space::S)?;
        Label::add(ui, group, "Matériel", font::CORPS_FORT, Token::Texte)?;
        Label::add(
            ui,
            group,
            "Processeur, mémoire, écran, périphériques : l'inventaire lu chez les pilotes.",
            font::CORPS,
            Token::TexteDoux,
        )?;
        let open = Button::add(ui, group, "Ouvrir Matériel", ButtonKind::Normal, false)?;
        self.controls.push((open, Control::Launch(HARDWARE)));
        Ok(())
    }

    fn query(&self, ui: &Ui<'static, 'static>) -> String {
        ui.get::<TextField>(self.search)
            .map(TextField::text)
            .and_then(|t| ui.texts().get(t))
            .and_then(|b| core::str::from_utf8(b).ok())
            .map(String::from)
            .unwrap_or_default()
    }

    /// Écrit `value` dans `def` ; un refus est dit, le panneau revient à
    /// ce que le magasin garde.
    fn write(&mut self, ui: &mut Ui<'static, 'static>, def: &'static KeyDef, value: Value) {
        let done = self
            .settings
            .try_borrow_mut()
            .map_or(Err(Error::Link), |mut s| s.set(def.id, &value));
        match done {
            Ok(()) => self.say_keeping(ui),
            Err(e) => {
                set_label(ui, self.note, &refusal(e));
                let _ = ui.set_hidden(self.note, false);
                self.rebuild(ui, def);
            }
        }
    }

    /// Rebâtit le panneau en gardant le focus sur le contrôle de `def`.
    fn rebuild(&mut self, ui: &mut Ui<'static, 'static>, def: &'static KeyDef) {
        self.show(ui, self.current);
        self.focus_key(ui, def.id);
    }

    fn focus_key(&self, ui: &mut Ui<'static, 'static>, key: &str) -> bool {
        let found = self.controls.iter().find(|(_, c)| match c {
            Control::Switch(d) | Control::Choices(d) => d.id == key,
            Control::Launch(_) => false,
        });
        if let Some((id, _)) = found {
            focus(ui, *id);
        }
        found.is_some()
    }

    /// Va à ce que la rangée `index` désigne : son panneau, et le focus
    /// sur son réglage si `enter`.
    fn go(&mut self, ui: &mut Ui<'static, 'static>, index: usize, enter: bool) {
        let Some(target) = self.rows.get(index).copied() else {
            return;
        };
        if target.category() != self.current {
            self.show(ui, target.category());
        }
        if !enter {
            return;
        }
        let placed = match target {
            Target::Key(_, key) => self.focus_key(ui, key),
            _ => false,
        };
        if !placed && let Some((id, _)) = self.controls.first() {
            focus(ui, *id);
        }
    }
}

/// Ce que dit un refus du magasin.
fn refusal(e: Error) -> String {
    let why = match e {
        Error::Denied => "Réglages n'a pas le droit d'écrire ce réglage.",
        Error::Invalid(_) => "Valeur refusée par le réglage.",
        Error::Link | Error::Malformed => "Le service des réglages ne répond pas.",
        _ => "Le service des réglages a refusé.",
    };
    String::from(why)
}

/// Les rangées de la barre pour `query` : les catégories quand elle est
/// vide ; sinon les catégories, clés et réglages sans clé qui répondent.
fn targets(query: &str) -> Vec<Target> {
    let query = query.trim();
    if query.is_empty() {
        return Category::ALL.iter().map(|c| Target::Category(*c)).collect();
    }
    let mut out: Vec<Target> = Category::ALL
        .iter()
        .filter(|c| {
            contains_folded(c.name(), query)
                || c.keywords().iter().any(|k| contains_folded(k, query))
        })
        .map(|c| Target::Category(*c))
        .collect();
    for def in DESKTOP_SCHEMA.keys {
        if let Some(c) = Category::of(def.id)
            && matches(def, query)
        {
            out.push(Target::Key(c, def.id));
        }
    }
    for (i, (c, name, words)) in ITEMS.iter().enumerate() {
        if contains_folded(name, query) || words.iter().any(|w| contains_folded(w, query)) {
            out.push(Target::Item(*c, i));
        }
    }
    out
}

impl App for SettingsApp {
    fn input(&mut self, ui: &mut Ui<'static, 'static>, input: Input) -> bool {
        let Input::KeyDown(key, mods) = input else {
            return false;
        };
        if mods.alt || mods.logo {
            return false;
        }
        match key {
            Key::Char('f' | 'F') if mods.ctrl => focus(ui, self.search),
            Key::Escape if ui.focused() == Some(self.search) && !self.query(ui).is_empty() => {
                if let Some(t) = ui.get::<TextField>(self.search).map(TextField::text) {
                    let _ = ui.set_text(self.search, t, b"");
                }
                self.refill(ui, "");
                self.show(ui, self.current);
            }
            _ => return false,
        }
        true
    }

    fn action(&mut self, ui: &mut Ui<'static, 'static>, action: Action) {
        match action.kind {
            ActionKind::Changed if action.id == self.search => {
                let query = self.query(ui);
                self.refill(ui, &query);
                if let Some(first) = self.rows.first().copied()
                    && first.category() != self.current
                {
                    self.show(ui, first.category());
                }
            }
            ActionKind::Submitted if action.id == self.search => self.go(ui, 0, true),
            ActionKind::Selected(i) if action.id == self.list => self.go(ui, i, false),
            ActionKind::Activated if action.id == self.list => {
                let at = ui
                    .get::<List>(self.list)
                    .and_then(List::selected)
                    .unwrap_or(0);
                self.go(ui, at, true);
            }
            kind => {
                let Some(control) = self
                    .controls
                    .iter()
                    .find(|(id, _)| *id == action.id)
                    .map(|c| c.1)
                else {
                    return;
                };
                match (control, kind) {
                    (Control::Switch(def), ActionKind::Toggled(on)) => {
                        let value = match def.kind {
                            Kind::Bool => Value::Bool(on),
                            _ => {
                                let i = usize::from(on);
                                let Some(c) = def.choices().get(i) else {
                                    return;
                                };
                                Value::Choice(String::from(c.id))
                            }
                        };
                        self.write(ui, def, value);
                    }
                    (Control::Choices(def), ActionKind::Selected(i)) => {
                        if let Some(c) = def.choices().get(i) {
                            self.write(ui, def, Value::Choice(String::from(c.id)));
                        }
                    }
                    (Control::Launch(app), ActionKind::Activated) => {
                        self.ask = Some(ClientRequest::Launch(app));
                    }
                    _ => {}
                }
            }
        }
    }

    fn request(&mut self) -> Option<ClientRequest> {
        self.ask.take()
    }
}
