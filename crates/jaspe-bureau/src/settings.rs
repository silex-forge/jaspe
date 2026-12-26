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
//! | Entrée, Échap (après un changement d'échelle) | la garder, revenir à la précédente |

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use jaspe_desktop::{ClientRequest, EngineState, Exposure, Look, Preference, fit_scale};
use jaspe_geom::{Fixed, Size};
use jaspe_icons::Atlas;
use jaspe_reglages::silex::{
    ACCELERATION, CLOCK, DESKTOP_SCHEMA, LAYOUT, LEVEL, MOUSE, SCALE, SCHEME, SCROLL_LINES,
    SUPER_KEY, TERMINAL, TERMINAL_SIZE, THEME,
};
use jaspe_reglages::{Error, Keeping, KeyDef, Kind, Settings, Value, contains_folded, matches};
use jaspe_reseau::{Error as NetError, Failure, Network, Phase, Prompt, Status, Strength, Visible};
use jaspe_theme::{Token, font, height};
use jaspe_ui::{
    Action, ActionKind, Align, Axis, Dim, Edges, Group, Images, Input, Key, Kind as Layout, Reply,
    Space, Style, Ui, UiError, WidgetId,
};
use jaspe_widgets::{
    Button, ButtonKind, CheckBox, Confirm, Label, List, ScrollArea, SecretField, Slider, Switch,
    TextField,
};

use crate::apps::{App, FILES, HARDWARE, Rows, SECURITY, UNLOCK};
use crate::guide::{self, Level, State};
use crate::keys::{Keys, KeysError};
use crate::terminal;
use crate::unlock::Screen;
use crate::vault::{Vault, View};

/// Zone cliente que « Réglages » demande.
pub(crate) const SIZE: Size = Size::new(820, 540);
/// Plus petite zone cliente.
pub(crate) const MIN: Size = Size::new(520, 360);
/// Largeur de la barre latérale.
const SIDEBAR: i32 = 276;

/// Une catégorie de la barre latérale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Category {
    General,
    Network,
    Display,
    Appearance,
    Desktop,
    Input,
    Terminal,
    Applications,
    Privacy,
    Users,
    Security,
    Language,
    Time,
    Storage,
    Updates,
    About,
}

impl Category {
    /// Les catégories, dans l'ordre de la barre.
    pub(crate) const ALL: [Self; 16] = [
        Self::General,
        Self::Network,
        Self::Display,
        Self::Appearance,
        Self::Desktop,
        Self::Input,
        Self::Terminal,
        Self::Applications,
        Self::Privacy,
        Self::Users,
        Self::Security,
        Self::Language,
        Self::Time,
        Self::Storage,
        Self::Updates,
        Self::About,
    ];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::General => "Général",
            Self::Network => "Réseau",
            Self::Display => "Affichage",
            Self::Appearance => "Apparence",
            Self::Desktop => "Bureau et lanceur",
            Self::Input => "Clavier et souris",
            Self::Terminal => "Terminal",
            Self::Applications => "Applications",
            Self::Privacy => "Confidentialité",
            Self::Users => "Utilisateurs",
            Self::Security => "Sécurité",
            Self::Language => "Langue et région",
            Self::Time => "Date et heure",
            Self::Storage => "Stockage",
            Self::Updates => "Mises à jour",
            Self::About => "À propos",
        }
    }

    const fn icon(self) -> &'static str {
        match self {
            Self::General => "setting-two",
            Self::Network => "router",
            Self::Display => "computer",
            Self::Appearance => "picture",
            Self::Desktop => "view-grid-card",
            Self::Input => "key",
            Self::Terminal => "terminal",
            Self::Applications => "application-one",
            Self::Privacy => "protect",
            Self::Users => "lock",
            Self::Security => "file-lock",
            Self::Language => "earth",
            Self::Time => "history",
            Self::Storage => "hard-disk",
            Self::Updates => "refresh",
            Self::About => "info",
        }
    }

    /// Mots qui font trouver la catégorie, en plus de son nom.
    const fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::General => &["débutant", "facile", "avancé", "mode d'emploi"],
            Self::Network => &[
                "wi-fi",
                "wifi",
                "ethernet",
                "internet",
                "connexion",
                "adresse",
            ],
            Self::Display => &["écran", "résolution", "orientation", "taille", "zoom"],
            Self::Appearance => &[
                "thème",
                "couleur",
                "accent",
                "fond d'écran",
                "sombre",
                "clair",
            ],
            Self::Desktop => &["panneau", "lanceur", "horloge", "touche silex", "fenêtres"],
            Self::Input => &[
                "azerty",
                "qwerty",
                "disposition",
                "pointeur",
                "souris",
                "touches",
            ],
            Self::Terminal => &["console", "shell", "ligne de commande", "commandes"],
            Self::Applications => &["installées", "logiciels", "programmes", "géode"],
            Self::Privacy => &[
                "autorisations",
                "permissions",
                "droits",
                "caméra",
                "micro",
                "révoquer",
            ],
            Self::Users => &["compte", "mot de passe", "connexion", "session"],
            Self::Security => &[
                "phrase secrète",
                "chiffrement",
                "clé de secours",
                "verrouiller",
                "protéger",
            ],
            Self::Language => &["français", "langue", "traduction", "format"],
            Self::Time => &["heure", "date", "fuseau", "horloge", "calendrier"],
            Self::Storage => &[
                "disque",
                "volume",
                "fichiers",
                "ardoise",
                "partition",
                "place",
            ],
            Self::Updates => &["mise à jour", "version", "géode", "nouveautés"],
            Self::About => &["version", "matériel", "système", "silex", "briques"],
        }
    }

    /// Catégorie d'une clé du magasin.
    fn of(key: &str) -> Option<Self> {
        match key {
            LEVEL => Some(Self::General),
            THEME | SCHEME | ACCELERATION => Some(Self::Appearance),
            CLOCK | SUPER_KEY => Some(Self::Desktop),
            SCALE => Some(Self::Display),
            LAYOUT => Some(Self::Input),
            key if MOUSE.contains(&key) => Some(Self::Input),
            key if TERMINAL.contains(&key) => Some(Self::Terminal),
            _ => None,
        }
    }
}

/// Réglage trouvable qui n'est pas une clé du magasin (un panneau qui
/// explique, un réglage grisé) : sa catégorie, son libellé, ses mots, et le
/// sujet de [`guide`] qui dit à quel niveau il paraît.
const ITEMS: &[(Category, &str, &[&str], &str)] = &[
    (
        Category::Appearance,
        "Fond d'écran",
        &["image", "papier peint"],
        "fond",
    ),
    (
        Category::Appearance,
        "Transparence",
        &["effets", "verre", "givré"],
        "transparence",
    ),
    (
        Category::Appearance,
        "Flou",
        &["effets", "arrière-plan"],
        "transparence",
    ),
    (
        Category::Network,
        "Wi-Fi",
        &["sans fil", "tourmaline"],
        "reseau-wifi",
    ),
    (
        Category::Network,
        "Ethernet",
        &["câble", "filaire"],
        "reseau-etat",
    ),
    (
        Category::Display,
        "Résolution",
        &["mode", "pixels", "galet"],
        "resolution",
    ),
    (
        Category::Display,
        "Orientation",
        &["rotation", "portrait", "paysage"],
        "orientation",
    ),
    (
        Category::Input,
        "Rétablir la souris",
        &["défaut", "origine", "réinitialiser"],
        "retablir-souris",
    ),
    (
        Category::Terminal,
        "Rétablir le Terminal",
        &["défaut", "origine", "réinitialiser"],
        "retablir-terminal",
    ),
    (
        Category::Privacy,
        "Caméra",
        &["webcam", "vidéo"],
        "capteurs",
    ),
    (
        Category::Privacy,
        "Micro",
        &["microphone", "son"],
        "capteurs",
    ),
    (
        Category::Users,
        "Mot de passe",
        &["compte", "connexion"],
        "session",
    ),
    (
        Category::Security,
        "Phrase secrète",
        &["chiffrement", "clé de secours", "verrouiller"],
        "chiffrement-ouvert",
    ),
    (
        Category::Time,
        "Fuseau horaire",
        &["heure", "région"],
        "heure",
    ),
    (
        Category::About,
        "Version de Silex",
        &["briques", "jaspe", "basalte"],
        "version",
    ),
    (
        Category::About,
        "Matériel",
        &["processeur", "mémoire", "inventaire"],
        "materiel",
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
    /// Curseur d'une clé entière, et l'étiquette de sa valeur.
    Slider(&'static KeyDef, WidgetId),
    /// La zone d'essai du double-clic, et l'étiquette de ce qu'elle a vu.
    Try(WidgetId),
    /// Remet ces clés à leur valeur de départ.
    Reset(&'static [&'static str]),
    /// Bouton qui lance une application du lanceur.
    Launch(usize),
    /// Ouvre le dialogue « Sécurité » sur cet écran (changer la phrase,
    /// clé de secours neuve).
    Secure(Screen),
    /// Verrouille tout de suite.
    Lock,
    /// Un contrôle du panneau Réseau.
    Net(Net),
}

impl Control {
    /// La clé du magasin que ce contrôle change.
    const fn key(&self) -> Option<&'static str> {
        match self {
            Self::Switch(d) | Self::Choices(d) | Self::Slider(d, _) => Some(d.id),
            _ => None,
        }
    }
}

/// Les contrôles du panneau Réseau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Net {
    /// La liste des réseaux visibles.
    List,
    Connect,
    Disconnect,
    Forget,
    Scan,
    /// Le champ masqué de la phrase secrète.
    Secret,
    /// Valider la phrase.
    Submit,
    /// Renoncer à la phrase demandée.
    Cancel,
    /// Oublier pour de bon.
    Erase,
    /// Garder le réseau.
    Keep,
}

/// Ce que le panneau Réseau montre en ce moment.
#[derive(Default)]
struct NetView {
    /// La ligne d'état.
    status: Option<WidgetId>,
    /// Les réseaux de la liste, dans son ordre.
    rows: Vec<Visible>,
    /// Phase et invite montrées : le panneau est rebâti quand elles
    /// changent.
    shown: Option<(Phase, Option<Prompt>)>,
    /// La dernière ligne d'état écrite.
    line: String,
    /// La case « Retenir ce réseau ».
    remember: Option<WidgetId>,
    /// Le réseau choisi dans la liste, gardé d'un rebâti à l'autre.
    chosen: Option<String>,
    /// Le réseau rejoint, ou en train de l'être.
    joined: Option<String>,
    /// Le réseau surligné dans la liste : celui que les boutons visent.
    marked: Option<String>,
    /// Le réseau à oublier, tant que la question attend sa réponse.
    forgetting: Option<String>,
    /// Le dernier refus du service, jusqu'à la demande suivante.
    refusal: Option<&'static str>,
}

/// Le service des clés et la case où « Sécurité » dit quel écran ouvrir.
#[derive(Clone)]
pub(crate) struct Security {
    pub(crate) keys: Rc<RefCell<dyn Keys>>,
    /// L'écran que le dialogue doit ouvrir.
    pub(crate) ask: Rc<core::cell::Cell<Screen>>,
    /// Le verrou de la session.
    pub(crate) vault: Rc<RefCell<Vault>>,
}

impl Security {
    /// Ce que le bureau sait du volume, relevé à l'instant.
    fn view(&self) -> View {
        let mut vault = self.vault.borrow_mut();
        vault.observe(&self.keys);
        vault.view()
    }
}

/// Ce que le bureau sait et que les panneaux montrent.
#[derive(Clone, Default)]
pub(crate) struct Context {
    /// Lignes d'« À propos » données par la plateforme : une brique et sa
    /// version, ou un fait sur la machine.
    pub(crate) about: Vec<(String, String)>,
    /// Les applications du lanceur : nom, rôle, ce qu'elles atteignent.
    pub(crate) apps: Vec<(String, String, &'static str)>,
    /// Ce que la plateforme dit du volume des fichiers ; `None` : pas de
    /// service de fichiers.
    pub(crate) storage: Option<String>,
    /// La plateforme a-t-elle un inventaire de la machine ?
    pub(crate) hardware: bool,
    /// Le service réseau.
    pub(crate) network: Option<Rc<RefCell<dyn Network>>>,
    /// Le service des clés et la case où « Sécurité » dit quel écran le
    /// dialogue doit ouvrir.
    pub(crate) security: Option<Security>,
    /// Où en est le moteur de rendu par carte graphique.
    pub(crate) engine: Rc<Cell<EngineState>>,
    /// La carte graphique dessine-t-elle, pour le bureau ?
    pub(crate) accelerated: Rc<Cell<bool>>,
    /// Ce réglage n'a pas pu être lu au démarrage : il est éteint.
    pub(crate) unread: Rc<Cell<bool>>,
    /// Taille de l'écran, en pixels ; vide : inconnue.
    pub(crate) screen: Rc<Cell<Size>>,
    /// L'heure du bureau.
    pub(crate) clock: crate::monitor::Clock,
    /// Levé tant que la fenêtre attend une heure : le bureau se réveille.
    pub(crate) wait: Rc<Cell<bool>>,
    /// L'échelle à l'essai, que le bureau applique sans l'enregistrer.
    pub(crate) preview: Rc<Cell<Option<Preference>>>,
    /// Levé par le bureau quand cette échelle ne tient pas en mémoire.
    pub(crate) refused: Rc<Cell<bool>>,
    /// Le niveau de maîtrise que le bureau applique.
    pub(crate) level: Rc<Cell<Level>>,
    /// Les réglages du Terminal que le bureau applique, pour l'aperçu.
    pub(crate) terminal: Rc<Cell<terminal::Options>>,
    /// Avance quand le magasin change, d'ici ou d'ailleurs.
    pub(crate) revision: Rc<Cell<u32>>,
    /// De quoi faire clignoter le curseur de l'aperçu.
    pub(crate) blinker: terminal::Blinker,
}

/// Temps laissé pour garder une échelle neuve (ms) ; ensuite, l'ancienne
/// revient d'elle-même.
const TRIAL_MS: u64 = 10_000;

/// Une clé illisible est relue à cet intervalle (ms).
const RETRY_MS: u64 = 1_000;

/// « Verrouiller maintenant » est parti, sa réponse n'est pas venue.
const LOCK_UNSURE: &str = "Le service des clés n'a pas répondu : vos fichiers sont peut-être encore \
     ouverts. Par prudence, les fenêtres n'en montrent plus rien.";

/// Le service a refusé de verrouiller.
const LOCK_REFUSED: &str = "Le service des clés n'a pas verrouillé : vos fichiers sont encore \
     ouverts pour lui. Par prudence, les fenêtres n'en montrent plus rien.";

/// Une échelle à l'essai.
struct Trial {
    /// Celle d'avant, toujours enregistrée, qui revient sans réponse.
    before: Value,
    /// Celle à l'essai, enregistrée une fois acceptée.
    now: Value,
    /// Heure du retour ; `None` : pas encore datée.
    until: Option<u64>,
    /// Secondes restantes, telles que montrées.
    left: u64,
}

/// Une clé de la page montrée, telle que lue au magasin.
struct Known {
    def: &'static KeyDef,
    /// Ce que le magasin en gardait ; `None` : illisible.
    held: Option<Value>,
    /// L'étiquette de son explication, si elle en a une.
    text: Option<WidgetId>,
}

/// L'application.
pub(crate) struct SettingsApp {
    settings: Rc<RefCell<dyn Settings>>,
    context: Context,
    atlas: Atlas<'static>,
    search: WidgetId,
    list: WidgetId,
    title: WidgetId,
    note: WidgetId,
    panel: WidgetId,
    /// Ce que montre chaque rangée de la barre.
    rows: Vec<Target>,
    current: Category,
    /// L'état du volume tel que « Sécurité » l'a montré : le panneau se
    /// refait quand il change (déverrouillé ou verrouillé ailleurs).
    shown_view: Option<View>,
    controls: Vec<(WidgetId, Control)>,
    /// Les clés de la page, montrées ou cachées par le niveau.
    known: Vec<Known>,
    /// L'état du moteur de rendu que la page montre.
    engine: EngineState,
    /// Elle dit que le réglage n'a pas été lu.
    unread: bool,
    /// La révision du magasin déjà suivie.
    revision: u32,
    /// Prochaine lecture des clés illisibles ([`RETRY_MS`]).
    retry_at: Option<u64>,
    /// Demandes au bureau, dans l'ordre.
    asks: Vec<ClientRequest>,
    net: NetView,
    trial: Option<Trial>,
    /// « Garder cette échelle ? » : la ligne, son texte, son bouton.
    question: (WidgetId, WidgetId, WidgetId),
    /// L'aperçu du Terminal, sur sa page.
    sample: Option<terminal::Preview>,
    /// Le niveau montré.
    level: Level,
    /// Sujets de la page que ce niveau cache.
    hidden: usize,
}

/// La valeur d'une clé entière, comme elle se lit.
fn amount(def: &KeyDef, v: i64) -> String {
    match (def.id, v) {
        (SCROLL_LINES, 1) => String::from("1 ligne par cran"),
        (SCROLL_LINES, _) => format!("{v} lignes par cran"),
        (TERMINAL_SIZE, _) => format!("{v}"),
        _ => format!("{v} %"),
    }
}

/// Libellé de `value` dans la clé à choix `def`.
fn choice_name(def: &KeyDef, value: &Value) -> &'static str {
    def.choices()
        .iter()
        .find(|c| matches!(value, Value::Choice(id) if id == c.id))
        .map_or("", |c| c.label.fr)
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

/// Un bouton seul sur sa ligne, à sa largeur.
fn lone_button(
    ui: &mut Ui<'static, 'static>,
    parent: WidgetId,
    label: &str,
    kind: ButtonKind,
) -> Result<WidgetId, UiError> {
    let row = stack(ui, parent, Axis::Horizontal, Space::S)?;
    Button::add(ui, row, label, kind, false)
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
        context: Context,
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
        let mut row = Style::new(Layout::Stack(Axis::Horizontal));
        row.gap = Space::S;
        row.align = Align::Center;
        let row = ui.add(body, row, Group::default())?;
        let text = Label::add(ui, row, " ", font::CORPS_FORT, Token::Texte)?;
        let mut style = ui.style(text)?;
        style.width = Dim::Fill(1);
        ui.set_style(text, style)?;
        let keep = Button::add(ui, row, "Garder", ButtonKind::Primary, false)?;
        // La question passe à la ligne ; le bouton garde son mot entier.
        let mut style = ui.style(keep)?;
        style.min_width = Fixed::from_int(96);
        ui.set_style(keep, style)?;
        ui.set_hidden(row, true)?;
        // Un panneau plus haut que la fenêtre défile au lieu de se
        // tasser : chaque réglage garde sa taille.
        let panel = ScrollArea::add(ui, body)?;
        let mut style = ui.style(panel)?;
        style.gap = Space::L;
        // Le texte ne touche pas la barre de défilement.
        style.padding.end = Space::L;
        style.height = Dim::Fill(1);
        ui.set_style(panel, style)?;
        let level = context.level.get();
        let context_revision = context.revision.get();
        let context_engine = context.engine.get();
        let context_unread = context.unread.get();
        let mut app = Self {
            settings,
            context,
            atlas: atlas.clone(),
            search,
            list,
            title,
            note,
            panel,
            rows: Vec::new(),
            current: Category::Appearance,
            shown_view: None,
            controls: Vec::new(),
            known: Vec::new(),
            engine: context_engine,
            unread: context_unread,
            revision: context_revision,
            retry_at: None,
            asks: Vec::new(),
            net: NetView::default(),
            trial: None,
            question: (row, text, keep),
            sample: None,
            level,
            hidden: 0,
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
        let nothing = self.rows.is_empty();
        self.rows = targets(query, self.level, self.engine, |key| self.state(key));
        let rows = self
            .rows
            .iter()
            .map(|t| {
                let text = match *t {
                    Target::Category(c) => String::from(c.name()),
                    // L'icône dit déjà la catégorie : la place est au nom.
                    Target::Key(_, key) => {
                        String::from(guide::key(key).map_or(key, |d| d.label.fr))
                    }
                    Target::Item(_, i) => String::from(ITEMS.get(i).map_or("", |it| it.1)),
                };
                (text, self.atlas.id(t.category().icon()))
            })
            .collect();
        let at = self
            .rows
            .iter()
            .position(|t| *t == Target::Category(self.current))
            .or((!self.rows.is_empty()).then_some(0));
        let _ = ui.update::<List, _>(self.list, |list, texts| {
            list.set_model(texts, Box::new(Rows { rows, icons: true }));
            list.select(at);
            (Reply::REPAINT, ())
        });
        if nothing || self.rows.is_empty() {
            self.show(ui, self.current);
        } else {
            // La page montrée n'a peut-être pas changé, elle : son titre si.
            set_label(ui, self.title, self.current.name());
        }
    }

    /// La recherche ne trouve rien : la page le dit au lieu de garder des
    /// réglages d'avant.
    fn nothing_found(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        let query = self.query(ui);
        let query = query.trim();
        set_label(ui, self.title, "Aucun résultat");
        // Caché à ce niveau : dire où le trouver, pas qu'il n'existe pas.
        let higher = Level::ALL
            .into_iter()
            .find(|l| !targets(query, *l, self.engine, |_| State::Initial).is_empty());
        let (line, advice) = match higher {
            Some(l) => (
                format!("« {query} » se règle au niveau {}.", l.name()),
                "Choisissez ce niveau dans Général, puis cherchez de nouveau.",
            ),
            None => (
                format!("Aucun réglage ne correspond à « {query} »."),
                "Vérifiez l'orthographe, ou essayez un mot plus court. Échap efface la recherche.",
            ),
        };
        let group = stack(ui, self.panel, Axis::Vertical, Space::S)?;
        Label::add(ui, group, &line, font::CORPS, Token::Texte)?;
        Label::add(ui, group, advice, font::CORPS, Token::TexteDoux)?;
        Ok(())
    }

    /// Ce que le magasin garde de `key` ; `None` : illisible. Pour
    /// le dessin par la carte graphique, ce que le bureau en fait.
    fn read(&self, key: &str) -> Option<Value> {
        if key == ACCELERATION {
            // Condamné, il ne dessine plus, quoi qu'on ait choisi.
            let on = self.engine != EngineState::Condemned && self.context.accelerated.get();
            return Some(Value::Bool(on));
        }
        self.settings.try_borrow_mut().ok()?.get(key).ok()
    }

    /// Où en est la clé `key`. Illisible, elle ne se cache pas : elle est
    /// peut-être modifiée.
    fn state(&self, key: &str) -> State {
        guide::key(key).map_or(State::Initial, |d| State::of(d, self.read(key).as_ref()))
    }

    /// Refait les résultats d'une recherche en cours : une clé modifiée ou
    /// revenue à son départ n'y paraît plus pareil. La rangée choisie le
    /// reste si elle y est encore.
    fn search_again(&mut self, ui: &mut Ui<'static, 'static>) {
        let query = self.query(ui);
        if query.trim().is_empty() {
            return;
        }
        let at = ui.get::<List>(self.list).and_then(List::selected);
        let chosen = at.and_then(|i| self.rows.get(i)).copied();
        self.refill(ui, &query);
        let at = (self.rows.iter()).position(|t| Some(*t) == chosen);
        if at.is_some() {
            let _ = ui.update::<List, _>(self.list, |list, _| {
                list.select(at);
                (Reply::REPAINT, ())
            });
        }
    }

    /// Le magasin a changé, ici ou ailleurs : si une clé de la page n'a plus
    /// la valeur montrée, la page se refait. Ce que cette fenêtre vient
    /// d'écrire est déjà à jour ([`SettingsApp::store`]).
    fn follow_store(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        let revision = self.context.revision.get();
        if revision == self.revision {
            return self.read_again(ui);
        }
        self.revision = revision;
        if self.known.iter().any(|k| self.read(k.def.id) != k.held) {
            self.redo(ui);
        } else {
            self.search_again(ui);
        }
        true
    }

    /// Le moteur de rendu a paru, disparu ou fait défaut : ce que la page et
    /// la recherche en disent est refait.
    fn follow_engine(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        let (engine, unread) = (self.context.engine.get(), self.context.unread.get());
        if (engine, unread) == (self.engine, self.unread) {
            return false;
        }
        self.engine = engine;
        self.unread = unread;
        if self.current == Category::Appearance {
            self.redo(ui);
        } else {
            self.search_again(ui);
        }
        true
    }

    /// Une clé de la page ne se lisait pas : elle est relue chaque seconde,
    /// sans que le magasin ait à changer, et la page se refait dès qu'elle
    /// répond.
    fn read_again(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        if self.known.iter().all(|k| k.held.is_some()) {
            self.retry_at = None;
            return false;
        }
        // Le bureau se réveille de lui-même.
        self.context.wait.set(true);
        if let Some(now) = self.context.clock.get() {
            let due = self.retry_at.is_none_or(|at| now >= at);
            if due {
                self.retry_at = Some(now.saturating_add(RETRY_MS));
            }
            if !due {
                return false;
            }
        }
        let back = |k: &Known| k.held.is_none() && self.read(k.def.id).is_some();
        let found = self.known.iter().any(back);
        if found {
            self.redo(ui);
        }
        found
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
        self.known.clear();
        self.sample = None;
        self.hidden = 0;
        if category != Category::Network {
            (self.net.forgetting, self.net.refusal) = (None, None);
        }
        if self.rows.is_empty() {
            let _ = self.nothing_found(ui);
            return;
        }
        // Un panneau qui manque de budget reste à moitié bâti, la fenêtre
        // avec : rien n'est perdu de ce qui est écrit au magasin.
        let _ = match category {
            Category::General => self.general(ui),
            Category::Network => self.network(ui),
            Category::Display => self.display(ui),
            Category::Appearance => self.appearance(ui),
            Category::Desktop => self.desktop(ui),
            Category::Input => self.input_panel(ui),
            Category::Terminal => self.terminal(ui),
            Category::Applications => self.applications(ui),
            Category::Privacy => self.privacy(ui),
            Category::Users => self.topic(ui, "session").map(drop),
            Category::Security => self.security(ui),
            Category::Language => self
                .topic(ui, "langue")
                .and_then(|_| self.topic(ui, "formats"))
                .map(drop),
            Category::Time => self.topic(ui, "heure").map(drop),
            Category::Storage => self.storage(ui),
            Category::Updates => self.topic(ui, "nouveautes").map(drop),
            Category::About => self.about(ui),
        };
        if let Some(line) = guide::more(self.hidden, self.level) {
            let _ = Label::add(ui, self.panel, &line, font::CORPS, Token::TexteDoux);
        }
    }

    /// Le réglage de la clé `key`, s'il paraît à ce niveau : son libellé, son
    /// contrôle, ce que [`guide`] en dit.
    fn setting(&mut self, ui: &mut Ui<'static, 'static>, key: &str) -> Result<(), UiError> {
        let Some(def) = guide::key(key) else {
            return Ok(());
        };
        // Lue une fois : ce qui est montré et ce qui en est dit s'accordent.
        let held = self.read(key);
        let state = State::of(def, held.as_ref());
        self.known.push(Known {
            def,
            held: held.clone(),
            text: None,
        });
        let Some(shown) = guide::explain(key, self.level, state) else {
            self.hidden = self.hidden.saturating_add(1);
            return Ok(());
        };
        let group = stack(ui, self.panel, Axis::Vertical, Space::S)?;
        Label::add(ui, group, shown.name, font::CORPS_FORT, Token::Texte)?;
        let tried = self.trial.as_ref().filter(|_| def.id == SCALE);
        let value = tried
            .map(|t| t.now.clone())
            .or(held)
            .unwrap_or_else(|| Value::from(def.initial));
        let choices = def.choices();
        let control = match (def.kind, &value) {
            (Kind::Bool, Value::Bool(on)) => {
                let mut work = ui.default_work();
                let id = Switch::add(ui, group, "Non", "Oui", *on, &mut work)?;
                (id, Control::Switch(def))
            }
            (Kind::Choice(_), Value::Choice(current))
                if choices.len() == 2 && choices.iter().all(|c| c.label.fr.len() <= 12) =>
            {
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
            (Kind::Int { min, max }, Value::Int(v)) => {
                let mut row = Style::new(Layout::Stack(Axis::Horizontal));
                row.gap = Space::M;
                row.align = Align::Center;
                let row = ui.add(group, row, Group::default())?;
                let range = (min, max);
                let id = Slider::add(ui, row, def.label.fr, range, guide::step(range), *v)?;
                let text = Label::add(ui, row, &amount(def, *v), font::CORPS, Token::Texte)?;
                (id, Control::Slider(def, text))
            }
            _ => return Ok(()),
        };
        self.controls.push(control);
        if let Some(text) = shown.text {
            let text = Label::add(ui, group, &text, font::CORPS, Token::TexteDoux)?;
            if let Some(known) = self.known.last_mut() {
                known.text = Some(text);
            }
        }
        Ok(())
    }

    /// « Général » : le niveau de maîtrise, et où trouver de l'aide.
    fn general(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        self.setting(ui, LEVEL)?;
        self.topic(ui, "aide")?;
        Ok(())
    }

    fn appearance(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        self.setting(ui, THEME)?;
        self.setting(ui, SCHEME)?;
        self.acceleration(ui)?;
        self.topic(ui, "fond")?;
        if let Some(group) = self.topic(ui, "transparence")? {
            let mut work = ui.default_work();
            let id = Switch::add(ui, group, "Non", "Oui", false, &mut work)?;
            ui.set_disabled(id, true)?;
        }
        Ok(())
    }

    /// Le dessin par la carte graphique, et où il en est.
    fn acceleration(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        if !is_offered(ACCELERATION, self.level, self.engine) {
            self.hidden = self.hidden.saturating_add(1);
            return Ok(());
        }
        let before = self.controls.len();
        self.setting(ui, ACCELERATION)?;
        if self.controls.len() == before {
            return Ok(());
        }
        if matches!(self.engine, EngineState::Absent | EngineState::Condemned)
            && let Some((id, _)) = self.controls.last()
        {
            ui.set_disabled(*id, true)?;
        }
        for said in guide::engine(self.engine, self.unread)
            .into_iter()
            .flatten()
        {
            Label::add(ui, self.panel, said, font::CORPS, Token::TexteDoux)?;
        }
        Ok(())
    }

    fn desktop(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        self.setting(ui, CLOCK)?;
        self.setting(ui, SUPER_KEY)
    }

    fn about(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        if let Some(group) = self.topic(ui, "version")? {
            // La plateforme qui nomme Jaspe donne l'ordre des briques ; sinon
            // Jaspe se présente elle-même, en tête.
            if !self.context.about.iter().any(|(name, _)| name == "Jaspe") {
                let jaspe = format!("Jaspe {} — l'interface", env!("CARGO_PKG_VERSION"));
                Label::add(ui, group, &jaspe, font::CORPS, Token::Texte)?;
            }
            for (name, value) in &self.context.about {
                let line = format!("{name} {value}");
                Label::add(ui, group, &line, font::CORPS, Token::Texte)?;
            }
        }
        if let Some(group) = self.topic(ui, "materiel")? {
            if !self.context.hardware {
                let none = "Cette machine ne donne pas d'inventaire : Matériel le dira.";
                Label::add(ui, group, none, font::CORPS, Token::TexteDoux)?;
            }
            let open = lone_button(ui, group, "Ouvrir Matériel", ButtonKind::Normal)?;
            self.controls.push((open, Control::Launch(HARDWARE)));
        }
        Ok(())
    }

    /// Un sujet de la page : son titre et ce que [`guide`] en dit à ce
    /// niveau. `None` : il n'y paraît pas (et la page le compte).
    fn topic(
        &mut self,
        ui: &mut Ui<'static, 'static>,
        id: &str,
    ) -> Result<Option<WidgetId>, UiError> {
        let Some(shown) = guide::explain(id, self.level, State::Initial) else {
            self.hidden = self.hidden.saturating_add(1);
            return Ok(None);
        };
        let group = stack(ui, self.panel, Axis::Vertical, Space::S)?;
        Label::add(ui, group, shown.name, font::CORPS_FORT, Token::Texte)?;
        if let Some(text) = shown.text {
            Label::add(ui, group, &text, font::CORPS, Token::TexteDoux)?;
        }
        Ok(Some(group))
    }

    fn network(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        self.net.status = None;
        self.net.remember = None;
        self.net.shown = None;
        self.net.joined = None;
        self.net.marked = None;
        let Some(network) = self.context.network.clone() else {
            self.topic(ui, "reseau-absent")?;
            return Ok(());
        };
        let status = network.try_borrow_mut().ok().map(|mut n| n.status());
        let status = match status {
            Some(Ok(s)) => s,
            _ => {
                if let Some(group) = self.topic(ui, "reseau-etat")? {
                    let mute = "Le service réseau ne répond pas.";
                    Label::add(ui, group, mute, font::CORPS, Token::Texte)?;
                }
                return Ok(());
            }
        };
        let mut rows = Vec::new();
        if let Ok(mut n) = network.try_borrow_mut() {
            let _ = n.networks(&mut rows);
        }
        let line = status_line(&status);
        if let Some(group) = self.topic(ui, "reseau-etat")? {
            self.net.status = Some(Label::add(ui, group, &line, font::CORPS, Token::Texte)?);
            if status.phase != Phase::AwaitingPassphrase {
                self.refused(ui, group)?;
            }
        }
        if status.phase != Phase::Disconnected {
            self.net.joined.clone_from(&status.ssid);
        }
        self.net.line = line;
        self.net.shown = Some((status.phase, status.prompt));
        if status.phase == Phase::AwaitingPassphrase {
            let target = status.ssid.clone().unwrap_or_default();
            let group = stack(ui, self.panel, Axis::Vertical, Space::S)?;
            Label::add(
                ui,
                group,
                &format!("Phrase secrète de « {target} »"),
                font::CORPS_FORT,
                Token::Texte,
            )?;
            let field = SecretField::add(ui, group, "Phrase secrète", "De 8 à 63 caractères")?;
            let mut style = ui.style(field)?;
            style.max_width = Fixed::from_int(320);
            ui.set_style(field, style)?;
            self.controls.push((field, Control::Net(Net::Secret)));
            self.refused(ui, group)?;
            self.net.remember = Some(CheckBox::add(ui, group, "Retenir ce réseau", true)?);
            let buttons = stack(ui, group, Axis::Horizontal, Space::S)?;
            for (label, kind, which) in [
                ("Valider", ButtonKind::Primary, Net::Submit),
                ("Annuler", ButtonKind::Normal, Net::Cancel),
            ] {
                let id = Button::add(ui, buttons, label, kind, false)?;
                self.controls.push((id, Control::Net(which)));
            }
        }
        let Some(group) = self.topic(ui, "reseau-wifi")? else {
            return Ok(());
        };
        if rows.is_empty() {
            Label::add(
                ui,
                group,
                "Aucun réseau visible.",
                font::CORPS,
                Token::TexteDoux,
            )?;
        } else {
            let texts = rows.iter().map(|v| (row_text(v, &status), None)).collect();
            let list = List::add(
                ui,
                group,
                Box::new(Rows {
                    rows: texts,
                    icons: false,
                }),
                true,
            )?;
            let row = i32::try_from(height::LIGNE_DENSE).unwrap_or(28);
            let tall = row.saturating_mul(i32::try_from(rows.len().min(6)).unwrap_or(1));
            let mut style = ui.style(list)?;
            style.height = Dim::Px(Fixed::from_int(tall));
            ui.set_style(list, style)?;
            let at = self
                .net
                .chosen
                .as_deref()
                .or(status.ssid.as_deref())
                .and_then(|c| rows.iter().position(|v| v.ssid == c))
                .unwrap_or(0);
            let _ = ui.update::<List, _>(list, |l, _| {
                l.select(Some(at));
                (Reply::REPAINT, ())
            });
            self.net.marked = rows.get(at).map(|v| v.ssid.clone());
            self.controls.push((list, Control::Net(Net::List)));
        }
        // Deux lignes : la fenêtre la plus étroite les montre en entier.
        let (normal, primary) = (ButtonKind::Normal, ButtonKind::Primary);
        for line in [
            [
                ("Se connecter", primary, Net::Connect),
                ("Se déconnecter", normal, Net::Disconnect),
            ],
            [
                ("Actualiser", normal, Net::Scan),
                ("Oublier", ButtonKind::Destructive, Net::Forget),
            ],
        ] {
            let buttons = stack(ui, group, Axis::Horizontal, Space::S)?;
            for (label, kind, which) in line {
                let id = Button::add(ui, buttons, label, kind, false)?;
                self.controls.push((id, Control::Net(which)));
            }
        }
        self.net.rows = rows;
        // La question ne vaut que pour le réseau surligné : disparu, elle
        // disparaît avec lui.
        if self.net.forgetting != self.net.marked {
            self.net.forgetting = None;
        }
        if let Some(name) = self.net.forgetting.clone() {
            let ask = format!("Oublier « {name} » ?");
            Label::add(ui, group, &ask, font::CORPS_FORT, Token::Texte)?;
            let what = "Sa phrase secrète sera effacée : il faudra la retaper.";
            Label::add(ui, group, what, font::CORPS, Token::TexteDoux)?;
            let answers = Confirm::add(ui, group, "Annuler", "Oublier ce réseau", false)?;
            self.controls.push((answers.safe, Control::Net(Net::Keep)));
            self.controls
                .push((answers.danger, Control::Net(Net::Erase)));
        }
        self.enable_network(ui);
        Ok(())
    }

    /// Le dernier refus du service, là où l'on vient d'agir.
    fn refused(&self, ui: &mut Ui<'static, 'static>, group: WidgetId) -> Result<(), UiError> {
        if let Some(text) = self.net.refusal {
            Label::add(ui, group, text, font::CORPS, Token::Danger)?;
        }
        Ok(())
    }

    /// Grise les boutons qui ne feraient rien pour le réseau choisi.
    fn enable_network(&self, ui: &mut Ui<'static, 'static>) {
        let chosen = self.chosen();
        let row = self
            .net
            .rows
            .iter()
            .find(|v| Some(&v.ssid) == chosen.as_ref());
        let joined = self.net.joined.is_some();
        for (id, control) in &self.controls {
            let able = match control {
                Control::Net(Net::Connect) => row.is_some_and(|v| {
                    v.security.is_supported() && self.net.joined.as_ref() != Some(&v.ssid)
                }),
                Control::Net(Net::Disconnect) => joined,
                Control::Net(Net::Forget) => row.is_some_and(|v| v.known),
                _ => continue,
            };
            let _ = ui.set_disabled(*id, !able);
        }
    }

    /// Pose, ou retire, la question « oublier ce réseau ? ».
    fn ask_forget(&mut self, ui: &mut Ui<'static, 'static>, name: Option<String>) {
        let to = if name.is_some() { Net::Keep } else { Net::List };
        self.net.forgetting = name;
        self.follow_network(ui, true);
        self.focus_net(ui, to);
    }

    /// Donne le clavier au contrôle `which` du réseau, s'il est là.
    fn focus_net(&self, ui: &mut Ui<'static, 'static>, which: Net) {
        let found = self.controls.iter().find(|c| c.1 == Control::Net(which));
        if let Some((id, _)) = found {
            focus(ui, *id);
        }
    }

    /// `ssid` est-il dans la liste que le service donne maintenant ? Sans
    /// réponse : non.
    fn is_listed(&self, ssid: &str) -> bool {
        let mut rows = Vec::new();
        let listed = self.context.network.as_ref().is_some_and(|network| {
            network
                .try_borrow_mut()
                .is_ok_and(|mut n| n.networks(&mut rows).is_ok())
        });
        listed && rows.iter().any(|v| v.ssid == ssid)
    }

    /// Le réseau que les boutons visent : celui que la liste surligne.
    fn chosen(&self) -> Option<String> {
        self.net.marked.clone()
    }

    /// Vide le champ de la phrase, s'il est là : rien n'en reste, quoi que
    /// réponde le service. `true` s'il y était.
    fn drop_passphrase(&self, ui: &mut Ui<'static, 'static>) -> bool {
        let found = self
            .controls
            .iter()
            .find(|c| c.1 == Control::Net(Net::Secret));
        let Some((field, _)) = found else {
            return false;
        };
        let mut typed = SecretField::take(ui, *field).unwrap_or_default();
        jaspe_widgets::wipe(&mut typed);
        true
    }

    /// Renonce à la phrase, ou quitte le réseau.
    fn leave_network(&mut self, ui: &mut Ui<'static, 'static>) {
        self.drop_passphrase(ui);
        self.ask_network(ui, |n| n.disconnect());
    }

    /// Le panneau « Sécurité » suit l'état du volume : déverrouillé par la
    /// fenêtre de phrase, ou verrouillé ailleurs, il se refait. `true` quand
    /// l'image a changé.
    fn follow_volume(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        if self.current != Category::Security {
            return false;
        }
        let Some(now) = self.context.security.as_ref().map(Security::view) else {
            return false;
        };
        if self.shown_view == Some(now) {
            return false;
        }
        self.show(ui, Category::Security);
        true
    }

    /// Le niveau de maîtrise a changé (ici ou ailleurs) : la barre et la page
    /// se refont, le clavier reste sur le réglage qui l'avait.
    fn follow_level(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        let level = self.context.level.get();
        if level == self.level {
            return false;
        }
        self.level = level;
        self.redo(ui);
        true
    }

    /// Refait la barre et la page ; le clavier reste sur le réglage qui
    /// l'avait.
    fn redo(&mut self, ui: &mut Ui<'static, 'static>) {
        let focused = ui.focused();
        let on_page = focused != Some(self.list) && focused != Some(self.search);
        let on_reset = self
            .controls
            .iter()
            .any(|(id, c)| Some(*id) == focused && matches!(c, Control::Reset(_)));
        let key = self
            .controls
            .iter()
            .find(|(id, _)| Some(*id) == focused)
            .and_then(|(_, c)| c.key());
        self.show(ui, self.current);
        if self.query(ui).trim().is_empty() {
            self.refill(ui, "");
        } else {
            self.search_again(ui);
        }
        let kept = key.is_some_and(|k| self.focus_key(ui, k)) || (on_reset && self.focus_reset(ui));
        if on_page && !kept {
            focus(ui, self.list);
        }
    }

    /// Une demande au service réseau ; un refus est dit.
    fn ask_network(
        &mut self,
        ui: &mut Ui<'static, 'static>,
        f: impl FnOnce(&mut dyn Network) -> Result<(), NetError>,
    ) {
        let Some(network) = self.context.network.clone() else {
            return;
        };
        let done = network
            .try_borrow_mut()
            .map_or(Err(NetError::Unavailable), |mut n| f(&mut *n));
        self.net.refusal = done.err().map(net_refusal);
        self.net.forgetting = None;
        self.follow_network(ui, true);
    }

    /// Relit l'état du réseau : rebâtit le panneau si la phase a changé
    /// (ou si `rebuild`), sinon met la ligne d'état à jour. `true` si
    /// l'interface a changé.
    fn follow_network(&mut self, ui: &mut Ui<'static, 'static>, rebuild: bool) -> bool {
        if self.current != Category::Network {
            return false;
        }
        let Some(network) = self.context.network.clone() else {
            return false;
        };
        let Ok(Ok(status)) = network.try_borrow_mut().map(|mut n| n.status()) else {
            // Après une demande, une page qui ne vaut plus ne reste pas.
            if rebuild {
                self.show(ui, Category::Network);
            }
            return rebuild;
        };
        if rebuild || self.net.shown != Some((status.phase, status.prompt)) {
            let focused = ui.focused();
            let was = self
                .controls
                .iter()
                .find(|(id, _)| Some(*id) == focused)
                .map(|c| c.1);
            self.show(ui, Category::Network);
            let target = if status.phase == Phase::AwaitingPassphrase {
                Some(Control::Net(Net::Secret))
            } else {
                was
            };
            let found = target.and_then(|t| self.controls.iter().find(|(_, c)| *c == t));
            // Une question retirée rend le clavier à la liste, comme un bouton
            // grisé entre-temps.
            let asked = matches!(was, Some(Control::Net(Net::Erase | Net::Keep)));
            if let Some((id, _)) = found {
                focus(ui, *id);
            }
            if found.map_or(asked, |(id, _)| ui.focused() != Some(*id)) {
                self.focus_net(ui, Net::List);
            }
            return true;
        }
        let line = status_line(&status);
        if line != self.net.line {
            if let Some(id) = self.net.status {
                set_label(ui, id, &line);
            }
            self.net.line = line;
            return true;
        }
        false
    }

    /// La phrase tapée part au service ; le champ est vidé, le tampon
    /// mis à zéro.
    fn submit_passphrase(&mut self, ui: &mut Ui<'static, 'static>) {
        let Some(field) = self
            .controls
            .iter()
            .find(|(_, c)| *c == Control::Net(Net::Secret))
            .map(|c| c.0)
        else {
            return;
        };
        let mut secret = SecretField::take(ui, field).unwrap_or_default();
        let remember = self
            .net
            .remember
            .and_then(|id| ui.get::<CheckBox>(id))
            .is_some_and(CheckBox::is_checked);
        let ssid = self
            .context
            .network
            .as_ref()
            .and_then(|n| n.try_borrow_mut().ok().and_then(|mut n| n.status().ok()))
            .and_then(|s| s.ssid)
            .unwrap_or_default();
        self.ask_network(ui, |n| n.passphrase(&ssid, &secret, remember));
        jaspe_widgets::wipe(&mut secret);
    }

    fn display(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        self.setting(ui, SCALE)?;
        self.topic(ui, "resolution")?;
        self.topic(ui, "orientation")?;
        Ok(())
    }

    fn input_panel(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        self.setting(ui, LAYOUT)?;
        for key in MOUSE {
            self.setting(ui, key)?;
        }
        if let Some(group) = self.topic(ui, "double-clic")? {
            let rows = Vec::from([(String::from("Double-cliquez ici"), None)]);
            let list = List::add(ui, group, Box::new(Rows { rows, icons: false }), true)?;
            let mut style = ui.style(list)?;
            style.height = Dim::Px(Fixed::from_int(
                i32::try_from(height::LIGNE_DENSE).unwrap_or(28),
            ));
            style.max_width = Fixed::from_int(320);
            ui.set_style(list, style)?;
            let seen = Label::add(ui, group, TRY_NONE, font::CORPS, Token::TexteDoux)?;
            self.controls.push((list, Control::Try(seen)));
        }
        self.reset_button(ui, "retablir-souris", &MOUSE)
    }

    /// Le bouton qui remet `keys` à leur valeur de départ, au nom du sujet
    /// `id`.
    fn reset_button(
        &mut self,
        ui: &mut Ui<'static, 'static>,
        id: &str,
        keys: &'static [&'static str],
    ) -> Result<(), UiError> {
        let Some(shown) = guide::explain(id, self.level, State::Initial) else {
            self.hidden = self.hidden.saturating_add(1);
            return Ok(());
        };
        let group = stack(ui, self.panel, Axis::Vertical, Space::S)?;
        let reset = lone_button(ui, group, shown.name, ButtonKind::Normal)?;
        self.controls.push((reset, Control::Reset(keys)));
        if let Some(text) = shown.text {
            Label::add(ui, group, &text, font::CORPS, Token::TexteDoux)?;
        }
        Ok(())
    }

    /// « Terminal » : l'aperçu en tête, puis chaque réglage, que les
    /// fenêtres ouvertes prennent aussitôt.
    fn terminal(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        if let Some(group) = self.topic(ui, "apercu")? {
            self.sample = terminal::Preview::add(
                ui,
                group,
                Rc::clone(&self.context.terminal),
                self.context.blinker.clone(),
            )?;
        }
        for key in TERMINAL {
            self.setting(ui, key)?;
        }
        self.reset_button(ui, "retablir-terminal", &TERMINAL)
    }

    fn applications(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        if let Some(group) = self.topic(ui, "installees")? {
            for (name, role, _) in &self.context.apps {
                let line = format!("{name} — {role}");
                Label::add(ui, group, &line, font::CORPS, Token::Texte)?;
            }
        }
        self.topic(ui, "installer")?;
        Ok(())
    }

    fn privacy(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        if let Some(group) = self.topic(ui, "atteint")? {
            for (name, _, reach) in &self.context.apps {
                let line = format!("{name} : {reach}");
                Label::add(ui, group, &line, font::CORPS, Token::Texte)?;
            }
        }
        self.topic(ui, "capteurs")?;
        self.topic(ui, "revoquer")?;
        Ok(())
    }

    /// « Sécurité » : l'état du chiffrement des fichiers, et ce qu'on peut en
    /// faire. Les phrases ne se tapent jamais ici : ces boutons ouvrent une
    /// surface du système (rang `SECURITY` ou `UNLOCK`), qui efface ce qu'elle
    /// a reçu et ne touche pas au presse-papiers.
    fn security(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        let Some(view) = self.context.security.as_ref().map(Security::view) else {
            self.topic(ui, "chiffrement-absent")?;
            return Ok(());
        };
        self.shown_view = Some(view);
        // L'état d'abord, puis ce qu'il faut en savoir.
        let (id, line) = match view {
            View::Open => (
                "chiffrement-ouvert",
                "Vos fichiers sont protégés par une phrase secrète, et ouverts.",
            ),
            View::Asked(None) => (
                "chiffrement-demande",
                "Verrouillage demandé. Les fenêtres ne montrent plus rien de vos fichiers.",
            ),
            View::Asked(Some(KeysError::Unavailable | KeysError::Lost)) => {
                ("chiffrement-demande", LOCK_UNSURE)
            }
            View::Asked(Some(_)) => ("chiffrement-demande", LOCK_REFUSED),
            View::Locked => (
                "chiffrement-ferme",
                "Vos fichiers sont verrouillés : la phrase secrète les ouvre.",
            ),
            View::Clear => (
                "chiffrement-clair",
                "Vos fichiers ne sont pas protégés. Les protéger efface le volume actuel.",
            ),
            View::Silent(e) => ("chiffrement-muet", e.text()),
        };
        let Some(shown) = guide::explain(id, self.level, State::Initial) else {
            return Ok(());
        };
        let group = stack(ui, self.panel, Axis::Vertical, Space::S)?;
        Label::add(ui, group, shown.name, font::CORPS_FORT, Token::Texte)?;
        Label::add(ui, group, line, font::CORPS, Token::Texte)?;
        let (normal, primary) = (ButtonKind::Normal, ButtonKind::Primary);
        let buttons: &[(&str, ButtonKind, Control)] = match view {
            View::Open => &[
                (
                    "Changer la phrase…",
                    normal,
                    Control::Secure(Screen::Change),
                ),
                (
                    "Nouvelle clé de secours…",
                    normal,
                    Control::Secure(Screen::Renew),
                ),
                ("Verrouiller maintenant", normal, Control::Lock),
            ],
            View::Asked(_) => &[
                ("Déverrouiller…", primary, Control::Launch(UNLOCK)),
                ("Verrouiller de nouveau", normal, Control::Lock),
            ],
            View::Locked => &[("Déverrouiller…", primary, Control::Launch(UNLOCK))],
            View::Clear => &[("Protéger mes fichiers…", normal, Control::Launch(UNLOCK))],
            View::Silent(_) => &[],
        };
        // Un par ligne : aucun nom ne se coupe dans une petite fenêtre.
        for (label, kind, control) in buttons {
            let id = lone_button(ui, group, label, *kind)?;
            self.controls.push((id, *control));
        }
        if let Some(text) = shown.text {
            Label::add(ui, group, &text, font::CORPS, Token::TexteDoux)?;
        }
        Ok(())
    }

    fn storage(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        if let Some(group) = self.topic(ui, "fichiers")? {
            match &self.context.storage {
                Some(note) => {
                    Label::add(ui, group, note, font::CORPS, Token::Texte)?;
                    let open = lone_button(ui, group, "Ouvrir Fichiers", ButtonKind::Normal)?;
                    self.controls.push((open, Control::Launch(FILES)));
                }
                None => {
                    let none = "Aucun service de fichiers : rien n'est gardé.";
                    Label::add(ui, group, none, font::CORPS, Token::TexteDoux)?;
                }
            }
        }
        if let Some(group) = self.topic(ui, "garde")? {
            let keeping = self
                .settings
                .try_borrow_mut()
                .map_or(Err(Error::Link), |mut s| s.keeping());
            let line = match keeping {
                Ok(Keeping::Disk) => "Gardés sur le disque, avec les fichiers.",
                other => keeping_note(other),
            };
            Label::add(ui, group, line, font::CORPS, Token::TexteDoux)?;
        }
        self.topic(ui, "place")?;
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

    /// Écrit `value` dans `def` ; une échelle passe d'abord par un essai.
    fn write(&mut self, ui: &mut Ui<'static, 'static>, def: &'static KeyDef, value: Value) {
        if def.id == SCALE {
            if let Some(why) = self.too_big(def, &value) {
                set_label(ui, self.note, &why);
                let _ = ui.set_hidden(self.note, false);
                self.rebuild(ui, def);
                return;
            }
            match self.try_scale(ui, &value) {
                Ok(true) => return,
                Ok(false) => {}
                // Sans l'échelle d'avant, rien ne pourrait revenir : rien
                // n'a été demandé.
                Err(_) => {
                    let mute = "Le service des réglages ne répond pas : rien n'est changé.";
                    set_label(ui, self.note, mute);
                    let _ = ui.set_hidden(self.note, false);
                    return self.rebuild(ui, def);
                }
            }
        }
        self.store(ui, def, &value);
    }

    /// Enregistre `value` ; un refus est dit, le panneau revient à ce que le
    /// magasin garde.
    fn store(&mut self, ui: &mut Ui<'static, 'static>, def: &'static KeyDef, value: &Value) {
        let done = self
            .settings
            .try_borrow_mut()
            .map_or(Err(Error::Link), |mut s| s.set(def.id, value));
        match done {
            Ok(()) => {
                if def.id == ACCELERATION {
                    // Le bureau ne relit pas le magasin : c'est ici qu'il
                    // l'apprend.
                    self.context.accelerated.set(*value == Value::Bool(true));
                    self.context.unread.set(false);
                }
                self.say_keeping(ui);
                self.written(ui, def, value);
            }
            Err(e) => self.refuse(ui, def, e),
        }
    }

    /// `def` vaut maintenant `value`. S'il quitte sa valeur de départ ou y
    /// revient, son explication et la recherche le disent aussitôt ; son
    /// contrôle, peut-être sous le doigt, reste jusqu'à ce que la page se
    /// refasse.
    fn written(&mut self, ui: &mut Ui<'static, 'static>, def: &'static KeyDef, value: &Value) {
        let Some(known) = self.known.iter_mut().find(|k| k.def.id == def.id) else {
            return;
        };
        let before = State::of(def, known.held.as_ref());
        known.held = Some(value.clone());
        let after = State::of(def, Some(value));
        if after == before {
            return;
        }
        let state = if after == State::Initial {
            State::Returned
        } else {
            after
        };
        if let Some(label) = known.text {
            let text = guide::explain(def.id, self.level, state).and_then(|s| s.text);
            set_label(ui, label, text.as_deref().unwrap_or(" "));
        }
        self.search_again(ui);
    }

    fn refuse(&mut self, ui: &mut Ui<'static, 'static>, def: &'static KeyDef, e: Error) {
        set_label(ui, self.note, &refusal(e));
        let _ = ui.set_hidden(self.note, false);
        self.rebuild(ui, def);
    }

    /// Pourquoi l'échelle `value` ne tient pas sur cet écran ; `None` si
    /// elle y tient, ou si l'écran n'est pas connu.
    fn too_big(&self, def: &KeyDef, value: &Value) -> Option<String> {
        let screen = self.context.screen.get();
        let Value::Choice(id) = value else {
            return None;
        };
        let wanted: u8 = id.parse().ok()?;
        let most = fit_scale(wanted, screen).factor();
        (screen != Size::default() && most < wanted).then(|| {
            format!(
                "{} ne tient pas sur cet écran de {} × {} : au plus {} %.",
                choice_name(def, value),
                screen.width,
                screen.height,
                u32::from(most).saturating_mul(100)
            )
        })
    }

    /// Montre l'échelle `now` sans l'enregistrer : elle est à l'essai jusqu'à
    /// une réponse, ou jusqu'à [`TRIAL_MS`]. Une valeur explicite qui donne
    /// la même image que « Selon l'écran » se confirme aussi : elle vaudra
    /// sur un autre écran. `false` si c'est celle déjà enregistrée. Refusée
    /// si celle d'avant ne se lit pas.
    fn try_scale(&mut self, ui: &mut Ui<'static, 'static>, now: &Value) -> Result<bool, Error> {
        self.end_trial();
        let _ = ui.set_hidden(self.question.0, true);
        let before = self
            .settings
            .try_borrow_mut()
            .map_or(Err(Error::Link), |mut s| s.get(SCALE))?;
        if before == *now {
            return Ok(false);
        }
        self.context.refused.set(false);
        self.context.preview.set(crate::prefs::change(SCALE, now));
        self.say_keeping(ui);
        self.trial = Some(Trial {
            before,
            now: now.clone(),
            until: None,
            left: TRIAL_MS / 1000,
        });
        self.context.wait.set(true);
        self.ask_trial(ui);
        let _ = ui.set_hidden(self.question.0, false);
        Ok(true)
    }

    /// L'essai finit : le bureau revient à l'échelle enregistrée.
    fn end_trial(&mut self) -> Option<Trial> {
        self.context.preview.set(None);
        self.trial.take()
    }

    fn ask_trial(&self, ui: &mut Ui<'static, 'static>) {
        if let (Some(t), Some(def)) = (&self.trial, guide::key(SCALE)) {
            let text = format!(
                "Garder cette échelle ? Sinon, retour à « {} » dans {}\u{A0}s (Échap\u{A0}: tout de suite).",
                choice_name(def, &t.before),
                t.left
            );
            set_label(ui, self.question.1, &text);
        }
    }

    /// L'échelle à l'essai est gardée : enregistrée, enfin. Pas avant que le
    /// bureau l'ait montrée : le premier tour après le choix le dit.
    fn keep_scale(&mut self, ui: &mut Ui<'static, 'static>) {
        if self.trial.as_ref().is_none_or(|t| t.until.is_none()) {
            return;
        }
        if let Some(trial) = self.end_trial()
            && let Some(def) = guide::key(SCALE)
        {
            self.store(ui, def, &trial.now);
        }
        // Le bouton qui avait le clavier disparaît : la liste le reprend.
        if ui.focused() == Some(self.question.2) && !self.focus_key(ui, SCALE) {
            focus(ui, self.list);
        }
        let _ = ui.set_hidden(self.question.0, true);
    }

    /// L'échelle d'avant l'essai revient.
    fn revert_scale(&mut self, ui: &mut Ui<'static, 'static>) {
        if self.end_trial().is_none() {
            return;
        }
        let _ = ui.set_hidden(self.question.0, true);
        if self.current == Category::Display
            && let Some(def) = guide::key(SCALE)
        {
            self.rebuild(ui, def);
        } else if ui.focused() == Some(self.question.2) {
            focus(ui, self.list);
        }
    }

    /// Le bureau n'a pas pu montrer l'échelle à l'essai : la liste revient à
    /// celle d'avant, et la page dit pourquoi.
    fn refuse_scale(&mut self, ui: &mut Ui<'static, 'static>) {
        let tried = self.trial.as_ref().zip(guide::key(SCALE));
        let name = tried.map_or("Cette échelle", |(t, def)| choice_name(def, &t.now));
        self.revert_scale(ui);
        let why = format!(
            "{name} ne tient pas en mémoire avec les fenêtres ouvertes. Fermez-en, puis réessayez."
        );
        set_label(ui, self.note, &why);
        let _ = ui.set_hidden(self.note, false);
    }

    /// Le temps de l'essai passe ; `true` si l'interface a changé.
    fn follow_trial(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        let refused = self.context.refused.replace(false);
        let Some(trial) = &mut self.trial else {
            return false;
        };
        if refused {
            self.refuse_scale(ui);
            return true;
        }
        let now = self.context.clock.get().unwrap_or(0);
        let until = *trial.until.get_or_insert(now.saturating_add(TRIAL_MS));
        let left = until.saturating_sub(now).div_ceil(1000);
        if left == 0 {
            self.revert_scale(ui);
            return true;
        }
        self.context.wait.set(true);
        if left == core::mem::replace(&mut trial.left, left) {
            return false;
        }
        self.ask_trial(ui);
        true
    }

    /// Remet à leur valeur de départ celles de `keys` que la page montre au
    /// moment du clic, et elles seules : rien ne change sans se voir.
    fn reset(&mut self, ui: &mut Ui<'static, 'static>, keys: &'static [&'static str]) {
        let shown = |key: &&&str| self.controls.iter().any(|(_, c)| c.key() == Some(**key));
        let done = self
            .settings
            .try_borrow_mut()
            .map_or(Err(Error::Link), |mut s| {
                (keys.iter().filter(shown)).try_for_each(|key| s.reset(key))
            });
        match done {
            Ok(()) => self.say_keeping(ui),
            Err(e) => {
                set_label(ui, self.note, &refusal(e));
                let _ = ui.set_hidden(self.note, false);
            }
        }
        self.show(ui, self.current);
        self.search_again(ui);
        self.focus_reset(ui);
    }

    /// Le clavier va au bouton « Rétablir » de la page, s'il y en a un.
    fn focus_reset(&self, ui: &mut Ui<'static, 'static>) -> bool {
        let found = self
            .controls
            .iter()
            .find(|(_, c)| matches!(c, Control::Reset(_)));
        if let Some((id, _)) = found {
            focus(ui, *id);
        }
        found.is_some()
    }

    /// Rebâtit le panneau en gardant le focus sur le contrôle de `def`.
    fn rebuild(&mut self, ui: &mut Ui<'static, 'static>, def: &'static KeyDef) {
        self.show(ui, self.current);
        self.focus_key(ui, def.id);
    }

    fn focus_key(&self, ui: &mut Ui<'static, 'static>, key: &str) -> bool {
        let found = self.controls.iter().find(|(_, c)| c.key() == Some(key));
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
            Target::Item(Category::Input | Category::Terminal, _) => self.focus_reset(ui),
            _ => false,
        };
        if !placed && let Some((id, _)) = self.controls.first() {
            focus(ui, *id);
        }
    }
}

/// Ce que la zone d'essai du double-clic a vu.
const TRY_NONE: &str = "Pas encore essayé.";
const TRY_ONE: &str = "Un clic vu. Un second, dans le délai et au même endroit, ouvre.";
const TRY_TWO: &str = "Double-clic reconnu.";

/// Ce que dit un refus du magasin.
fn refusal(e: Error) -> String {
    let why = match e {
        Error::Denied => "Réglages n'a pas le droit d'écrire ce réglage.",
        Error::Invalid(_) => "Valeur refusée par le réglage.",
        Error::Link | Error::Malformed => {
            "Le service des réglages n'a pas répondu : le réglage a peut-être changé."
        }
        _ => "Le service des réglages a refusé.",
    };
    String::from(why)
}

/// Les rangées de la barre pour `query` : les catégories quand elle est
/// vide ; sinon les catégories, clés et réglages sans clé qui répondent et
/// qui paraissent à ce niveau, dans l'état que `state` donne à chaque clé.
/// Le réglage `key` est-il proposé, dans sa page comme dans la recherche ? Le
/// dessin par la carte graphique n'a aucun effet sans moteur : le novice ne le
/// voit pas, les autres le voient grisé, et pourquoi.
fn is_offered(key: &str, level: Level, engine: EngineState) -> bool {
    key != ACCELERATION || engine != EngineState::Absent || level != Level::Novice
}

fn targets(
    query: &str,
    level: Level,
    engine: EngineState,
    state: impl Fn(&str) -> State,
) -> Vec<Target> {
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
            && guide::visible(def.id, level, state(def.id))
            && is_offered(def.id, level, engine)
        {
            out.push(Target::Key(c, def.id));
        }
    }
    for (i, (c, name, words, topic)) in ITEMS.iter().enumerate() {
        let found = contains_folded(name, query) || words.iter().any(|w| contains_folded(w, query));
        if found && guide::visible(topic, level, State::Initial) {
            out.push(Target::Item(*c, i));
        }
    }
    out
}

/// Fenêtre disparue sans être fermée : l'essai finit avec elle.
impl Drop for SettingsApp {
    fn drop(&mut self) {
        self.end_trial();
    }
}

impl App for SettingsApp {
    /// Des réglages ; la phrase du Wi-Fi est dans un champ masqué.
    fn exposure(&self) -> Exposure {
        Exposure::Shareable
    }

    fn input(&mut self, ui: &mut Ui<'static, 'static>, input: Input) -> bool {
        let Input::KeyDown(key, mods) = input else {
            return false;
        };
        if mods.alt || mods.logo {
            return false;
        }
        match key {
            Key::Escape if self.trial.is_some() => self.revert_scale(ui),
            // Sur la liste des échelles, Entrée garde celle qui est à
            // l'essai (un second clic, lui, ne répond pas à la question).
            Key::Enter
                if self.trial.is_some()
                    && self.controls.iter().any(|(id, c)| {
                        ui.focused() == Some(*id)
                            && matches!(c, Control::Choices(d) if d.id == SCALE)
                    }) =>
            {
                self.keep_scale(ui);
            }
            Key::Char('f' | 'F') if mods.ctrl => focus(ui, self.search),
            Key::Escape if ui.focused() == Some(self.search) && !self.query(ui).is_empty() => {
                if let Some(t) = ui.get::<TextField>(self.search).map(TextField::text) {
                    let _ = ui.set_text(self.search, t, b"");
                }
                self.refill(ui, "");
                self.show(ui, self.current);
            }
            Key::Escape if self.net.forgetting.is_some() => self.ask_forget(ui, None),
            Key::Escape
                if self.controls.iter().any(|(id, c)| {
                    ui.focused() == Some(*id) && *c == Control::Net(Net::Secret)
                }) =>
            {
                self.leave_network(ui);
            }
            _ => return false,
        }
        true
    }

    /// Un texte du volume collé dans la recherche (un nom de fichier copié dans
    /// « Fichiers ») n'y reste pas quand le volume se verrouille : le champ est
    /// vidé et la liste des réglages revient entière.
    fn volume_locked(&mut self, ui: &mut Ui<'static, 'static>, locked: bool) -> bool {
        if !locked {
            return false;
        }
        // Une phrase commencée ne reste pas derrière le verrou.
        let dropped = self.drop_passphrase(ui);
        if !ui
            .get::<TextField>(self.search)
            .is_some_and(TextField::from_volume)
        {
            return dropped;
        }
        if let Some(t) = ui.get::<TextField>(self.search).map(TextField::text) {
            let _ = ui.set_text(self.search, t, b"");
        }
        self.refill(ui, "");
        self.show(ui, self.current);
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
            ActionKind::Activated if action.id == self.question.2 => self.keep_scale(ui),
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
                    (Control::Slider(def, text), ActionKind::Valued(v)) => {
                        set_label(ui, text, &amount(def, v));
                        self.write(ui, def, Value::Int(v));
                    }
                    (Control::Try(seen), ActionKind::Selected(_)) => {
                        set_label(ui, seen, TRY_ONE);
                    }
                    (Control::Try(seen), ActionKind::Activated) => {
                        set_label(ui, seen, TRY_TWO);
                        // Prête pour un nouvel essai.
                        let _ = ui.update::<List, _>(action.id, |list, _| {
                            list.select(None);
                            (Reply::REPAINT, ())
                        });
                    }
                    (Control::Reset(keys), ActionKind::Activated) => self.reset(ui, keys),
                    (Control::Launch(app), ActionKind::Activated) => {
                        self.asks.push(ClientRequest::Launch(app));
                    }
                    (Control::Secure(screen), ActionKind::Activated) => {
                        if let Some(security) = &self.context.security {
                            security.ask.set(screen);
                            self.asks.push(ClientRequest::Launch(SECURITY));
                        }
                    }
                    // Le bureau ferme tout dans ce tour ; le panneau suit.
                    (Control::Lock, ActionKind::Activated) => {
                        self.asks.push(ClientRequest::VolumeLocked(true));
                    }
                    (Control::Net(Net::List), ActionKind::Selected(i)) => {
                        self.net.chosen = self.net.rows.get(i).map(|v| v.ssid.clone());
                        self.net.marked.clone_from(&self.net.chosen);
                        // La question portait sur un autre réseau.
                        if self.net.forgetting.is_some() {
                            self.ask_forget(ui, None);
                        } else {
                            self.enable_network(ui);
                        }
                    }
                    (
                        Control::Net(Net::List) | Control::Net(Net::Connect),
                        ActionKind::Activated,
                    ) => {
                        if let Some(ssid) = self.chosen() {
                            self.ask_network(ui, |n| n.connect(&ssid));
                        }
                    }
                    (
                        Control::Net(Net::Disconnect) | Control::Net(Net::Cancel),
                        ActionKind::Activated,
                    ) => self.leave_network(ui),
                    (Control::Net(Net::Forget), ActionKind::Activated) => {
                        let name = self.chosen();
                        self.ask_forget(ui, name);
                    }
                    (Control::Net(Net::Keep), ActionKind::Activated) => {
                        self.ask_forget(ui, None);
                    }
                    (Control::Net(Net::Erase), ActionKind::Activated) => {
                        if let Some(ssid) = self.net.forgetting.take() {
                            // La page a pu vieillir : il est encore là ?
                            if self.is_listed(&ssid) {
                                self.ask_network(ui, |n| n.forget(&ssid));
                            } else {
                                self.follow_network(ui, true);
                            }
                            self.focus_net(ui, Net::List);
                        }
                    }
                    (Control::Net(Net::Scan), ActionKind::Activated) => {
                        self.ask_network(ui, |n| n.scan());
                    }
                    (Control::Net(Net::Secret), ActionKind::Submitted)
                    | (Control::Net(Net::Submit), ActionKind::Activated) => {
                        self.submit_passphrase(ui);
                    }
                    _ => {}
                }
            }
        }
    }

    fn request(&mut self) -> Option<ClientRequest> {
        (!self.asks.is_empty()).then(|| self.asks.remove(0))
    }

    fn tick(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        let network = self.follow_network(ui, false);
        let trial = self.follow_trial(ui);
        let sample = self.sample.as_mut().is_some_and(|s| s.follow(ui));
        let level = self.follow_level(ui);
        let store = self.follow_store(ui) | self.follow_engine(ui);
        network | trial | sample | level | store | self.follow_volume(ui)
    }

    fn images(&mut self, look: Look) -> Option<&mut dyn Images> {
        self.sample.as_mut().map(|s| s.under(look))
    }

    /// Fermer sans répondre rend l'échelle d'avant.
    fn close(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        self.revert_scale(ui);
        true
    }
}

/// La ligne d'état du réseau.
fn status_line(s: &Status) -> String {
    let name = s.ssid.as_deref().unwrap_or("");
    match s.phase {
        Phase::Disconnected => {
            let why = match s.failure {
                Some(Failure::Association) => {
                    " La dernière connexion a échoué : le point d'accès n'a pas répondu."
                }
                Some(Failure::Authentication) => {
                    " La dernière connexion a échoué : phrase secrète refusée."
                }
                Some(Failure::Addressing) => {
                    " La dernière connexion a échoué : aucune adresse obtenue."
                }
                None => "",
            };
            format!("Déconnecté.{why}")
        }
        Phase::Connecting => format!("Connexion à « {name} »…"),
        Phase::AwaitingPassphrase => match s.prompt {
            Some(Prompt::Rejected) => {
                format!("Phrase secrète refusée par « {name} » : saisissez-la de nouveau.")
            }
            _ => format!("« {name} » demande une phrase secrète."),
        },
        Phase::Connected => {
            let address = s
                .address
                .map(|a| format!(" — adresse {a}"))
                .unwrap_or_default();
            if s.wifi {
                format!("Connecté à « {name} »{address}.")
            } else {
                format!("Connecté par câble{address}.")
            }
        }
    }
}

/// Une rangée de la liste des réseaux.
fn row_text(v: &Visible, s: &Status) -> String {
    let mut text = format!(
        "{} — {}, {}",
        v.ssid,
        Strength::of(v.signal_dbm).name(),
        v.security.name()
    );
    if !v.security.is_supported() {
        text.push_str(" (pas encore pris en charge)");
    } else if s.phase == Phase::Connected && s.ssid.as_deref() == Some(v.ssid.as_str()) {
        text.push_str(", connecté");
    } else if v.known {
        text.push_str(", retenu");
    }
    text
}

/// Ce que dit un refus du service réseau.
const fn net_refusal(e: NetError) -> &'static str {
    match e {
        NetError::Unavailable => "Le service réseau ne répond pas.",
        NetError::Refused => {
            "Ce réseau ne peut pas être rejoint : sécurité pas encore prise en charge, ou rien n'est attendu."
        }
        NetError::BadPassphrase => {
            "Une phrase secrète a de 8 à 63 caractères (ou 64 chiffres hexadécimaux)."
        }
        NetError::Unknown => "Ce réseau n'est plus visible.",
        NetError::Malformed => "Réponse incomprise du service réseau.",
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use jaspe_desktop::Scale;
    extern crate std;

    use super::*;
    use crate::apps::REACHES;
    use jaspe_reglages::silex::{
        DOUBLE_CLICK, LEFT_HANDED, POINTER_ACCELERATION, POINTER_SPEED, SCROLL_DIRECTION,
    };
    use jaspe_text::Font;
    use jaspe_ui::Fonts;
    use std::vec;

    /// La fenêtre ouverte sur un magasin neuf, en mémoire.
    fn open(context: Context) -> (Ui<'static, 'static>, SettingsApp) {
        let font = Font::parse(crate::FONT).unwrap();
        let (regular, strong) = (vec![font.with_weight(400)], vec![font.with_weight(600)]);
        let fonts: Fonts<'static, 'static> = Fonts {
            regular: Box::leak(regular.into_boxed_slice()),
            strong: Box::leak(strong.into_boxed_slice()),
        };
        let atlas = Atlas::parse(jaspe_iconpark::ATLAS).unwrap();
        let mut root = Style::new(Layout::Stack(Axis::Horizontal));
        root.align = jaspe_ui::Align::Stretch;
        let mut ui = Ui::new(fonts, root).unwrap();
        ui.set_atlas(atlas.clone());
        let app = SettingsApp::open(&mut ui, crate::prefs::fresh(), context, &atlas).unwrap();
        (ui, app)
    }

    /// Un contexte vide au niveau `level`.
    fn at(level: Level) -> Context {
        let context = Context::default();
        context.level.set(level);
        context
    }

    fn tree(ui: &mut Ui<'static, 'static>) -> String {
        let mut work = ui.default_work();
        ui.frame(SIZE, &mut work).unwrap();
        let mut out = String::new();
        ui.write_tree(&mut out).unwrap();
        out
    }

    /// Chacun des panneaux, pleinement fourni, aux trois niveaux, à toute taille
    /// d'écran (échelles 1 et 2) : aucun texte n'en recouvre un autre ni
    /// n'est coupé sur les côtés.
    #[test]
    #[cfg_attr(miri, ignore = "des centaines de panneaux entiers ; sur l'hôte")]
    #[allow(clippy::arithmetic_side_effects)]
    fn no_text_of_any_panel_overlaps_or_is_cut_at_any_screen_size() {
        use crate::fake::{MemoryKeys, SAMPLE_RECOVERY};
        use crate::keys::Keys;
        let keys: Rc<RefCell<dyn Keys>> = Rc::new(RefCell::new(MemoryKeys::unlocked(
            "pierre à feu",
            SAMPLE_RECOVERY,
        )));
        let context = Context {
            about: vec![
                (String::from("Silex"), String::from("0.48.1")),
                (String::from("Basalte"), String::from("0.37.0 (0123abc)")),
                (String::from("Jaspe"), String::from("0.74.0 (0123abc)")),
            ],
            apps: vec![(
                String::from("Notes"),
                String::from("Bloc-notes"),
                REACHES[0],
            )],
            storage: Some(String::from(
                "Volume en mémoire : rien ne survit à l'arrêt.",
            )),
            hardware: true,
            network: Some({
                let mut net = jaspe_reseau::fake::SimNetwork::new();
                net.add(
                    "Réseau au nom assez long 1234",
                    -55,
                    jaspe_reseau::Security::Wpa2Personal,
                );
                Rc::new(RefCell::new(net))
            }),
            security: Some(Security {
                keys,
                ask: Rc::default(),
                vault: Rc::default(),
            }),
            ..Context::default()
        };
        let (mut ui, mut app) = open(context);
        let mut failures = std::collections::BTreeSet::new();
        let screens = [
            (640, 480),
            (800, 600),
            (1024, 768),
            (1280, 720),
            (1280, 800),
            (1360, 768),
            (1920, 1080),
            (2560, 1600),
            (3840, 2400),
        ];
        let mut shown = 0;
        // Puis les pages que des réglages modifiés allongent.
        let longer = [
            (Level::Novice, Category::Desktop),
            (Level::Novice, Category::Input),
            (Level::Novice, Category::Terminal),
            (Level::Intermediate, Category::Terminal),
        ];
        // Et l'apparence, quand le moteur de rendu a quelque chose à dire.
        let engines = [
            EngineState::Ready,
            EngineState::Faulty,
            EngineState::GivenUp,
            EngineState::Unopened,
            EngineState::Condemned,
        ];
        let told = Level::ALL
            .into_iter()
            .flat_map(|l| engines.map(|e| (l, Category::Appearance, false, e)));
        let quiet = EngineState::Absent;
        let pages = Level::ALL
            .into_iter()
            .flat_map(|l| Category::ALL.map(|c| (l, c, false, quiet)))
            .chain(told)
            .chain(longer.map(|(l, c)| (l, c, true, quiet)));
        for (level, category, changed, engine) in pages {
            if changed {
                let mut store = app.settings.borrow_mut();
                for def in DESKTOP_SCHEMA.keys {
                    if ![SCALE, LEVEL].contains(&def.id) {
                        store.set(def.id, &another(def)).unwrap();
                    }
                }
            }
            app.context.level.set(level);
            app.follow_level(&mut ui);
            app.context.engine.set(engine);
            app.context.unread.set(engine != EngineState::Absent);
            app.follow_engine(&mut ui);
            app.show(&mut ui, category);
            for (sw, sh) in screens {
                for wanted in [1u8, 2] {
                    let k = jaspe_desktop::fit_scale(wanted, Size::new(sw, sh)).factor();
                    let max = Size::new(sw / u32::from(k) - 56, sh / u32::from(k) - 32);
                    let def = Size::new(SIZE.width.min(max.width), SIZE.height.min(max.height));
                    // La plus petite fenêtre aussi : c'est elle qui décide de
                    // la plus grande échelle.
                    for size in [def, max, MIN] {
                        let mut work = ui.default_work();
                        ui.frame(size, &mut work).unwrap();
                        let boxes = ui.text_boxes();
                        shown += boxes.len();
                        let at = std::format!(
                            "{} {} {}x{}x{k}",
                            level.name(),
                            category.name(),
                            size.width,
                            size.height
                        );
                        crate::apps::tests::defects(&at, &boxes, &mut failures);
                        // Un bouton dit son nom entier, sauf dans la plus
                        // petite des fenêtres.
                        if size == MIN {
                            continue;
                        }
                        for (id, _) in &app.controls {
                            let Some(text) = ui.get::<Button>(*id).map(Button::label) else {
                                continue;
                            };
                            let mut work = ui.default_work();
                            let wide = ui.texts_mut().measure_natural(text, &mut work).unwrap();
                            let has = ui.rect(*id).unwrap().width();
                            if wide.0.ceil() + 20 > i32::try_from(has).unwrap() {
                                let name = ui.texts().get(text).unwrap();
                                let name = String::from_utf8_lossy(name).into_owned();
                                failures.insert(format!("bouton coupé : {name}, {at}"));
                            }
                        }
                    }
                }
            }
        }
        assert!(shown > 5000, "les textes sont bien relevés : {shown}");
        assert!(
            failures.is_empty(),
            "{} défauts, dont : {:#?}",
            failures.len(),
            failures.iter().take(40).collect::<Vec<_>>()
        );
    }

    /// Le dessin par la carte graphique : sans moteur, le novice ne le voit
    /// pas, les autres le voient grisé et savent pourquoi ; avec, il est à
    /// tous les niveaux, chacun son texte.
    #[test]
    #[cfg_attr(miri, ignore = "police entière ; sur l'hôte")]
    fn the_graphics_card_setting_says_when_the_machine_cannot() {
        let shown = |level, engine| {
            let context = at(level);
            context.engine.set(engine);
            let (mut ui, mut app) = open(context);
            app.show(&mut ui, Category::Appearance);
            let mut switches = app.controls.iter();
            let there =
                switches.any(|(_, c)| matches!(c, Control::Switch(d) if d.id == ACCELERATION));
            let text = tree(&mut ui);
            // « Transparence » a le sien, toujours grisé.
            let grey = |l: &&str| l.contains("switch") && l.contains(" disabled");
            let others = usize::from(text.contains("translucide"));
            let on = text.lines().filter(grey).count() == others;
            (there.then_some(on), text)
        };
        let (name, none) = ("Dessin par la carte graphique", "pas de quoi le faire");
        let (on, text) = shown(Level::Novice, EngineState::Absent);
        assert!(on.is_none() && !text.contains(name), "{text}");
        for level in [Level::Intermediate, Level::Expert] {
            let (on, text) = shown(level, EngineState::Absent);
            assert_eq!(on, Some(false));
            assert!(text.contains(name) && text.contains(none), "{text}");
        }
        for (level, words) in [
            (Level::Novice, "Laissez-la éteinte si"),
            (Level::Intermediate, "le processeur reprend"),
            (Level::Expert, "moteur Opale"),
        ] {
            let (on, text) = shown(level, EngineState::Ready);
            assert_eq!(on, Some(true), "{level:?}");
            assert!(text.contains(words) && !text.contains(none), "{text}");
            // Un moteur en défaut est dit, à tous les niveaux.
            for (state, words) in [
                (EngineState::Faulty, "nouvel essai se fera"),
                (EngineState::GivenUp, "désactivez puis réactivez"),
                (EngineState::Unopened, "n'a pas pu démarrer"),
                (EngineState::Condemned, "jusqu'au prochain démarrage"),
            ] {
                let (on, text) = shown(level, state);
                // Condamné, l'interrupteur ne peut plus rien : grisé.
                let live = state != EngineState::Condemned;
                assert_eq!(on, Some(live), "{level:?}, {state:?}");
                assert!(text.contains(words), "{state:?} : {text}");
            }
        }
    }

    /// La page ouverte suit le moteur : elle propose le réglage quand il
    /// paraît, et dit son défaut. La recherche ne trouve que ce que la page
    /// montre.
    #[test]
    #[cfg_attr(miri, ignore = "police entière ; sur l'hôte")]
    fn an_open_page_follows_the_engine() {
        let context = at(Level::Novice);
        let engine = Rc::clone(&context.engine);
        let (mut ui, mut app) = open(context);
        app.show(&mut ui, Category::Appearance);
        let name = "Dessin par la carte graphique";
        assert!(!tree(&mut ui).contains(name));
        for (state, words) in [
            (EngineState::Ready, name),
            (EngineState::Faulty, "nouvel essai se fera"),
        ] {
            engine.set(state);
            assert!(app.tick(&mut ui));
            assert!(tree(&mut ui).contains(words), "{state:?}");
            assert!(!app.tick(&mut ui), "refaite une seule fois");
        }
        // Choisi, mais plus lisible : l'interrupteur montre ce qui est.
        let switch = |ui: &Ui<'static, 'static>, app: &SettingsApp| {
            let of = |c: &Control| matches!(c, Control::Switch(d) if d.id == ACCELERATION);
            let id = app.controls.iter().find(|(_, c)| of(c)).unwrap().0;
            ui.get::<Switch>(id).unwrap().is_on()
        };
        assert!(!switch(&ui, &app), "éteint au départ");
        let def = guide::key(ACCELERATION).unwrap();
        let (told, unread) = (
            Rc::clone(&app.context.accelerated),
            Rc::clone(&app.context.unread),
        );
        unread.set(true);
        assert!(app.tick(&mut ui));
        assert!(tree(&mut ui).contains("n'a pas pu être lu"));
        assert!(!switch(&ui, &app), "éteint, et montré éteint");
        // Le magasin change seul : la page montre ce que le bureau fait.
        let yes = Value::Bool(true);
        app.settings.borrow_mut().set(ACCELERATION, &yes).unwrap();
        app.show(&mut ui, Category::Appearance);
        assert!(!switch(&ui, &app));
        // L'interrupteur l'apprend au bureau.
        app.write(&mut ui, def, yes);
        assert!(told.get() && !unread.get());
        app.tick(&mut ui);
        assert!(switch(&ui, &app));
        // Condamné : il montre Non.
        engine.set(EngineState::Condemned);
        assert!(app.tick(&mut ui));
        assert!(!switch(&ui, &app));
        let found = |level, state| {
            targets("carte graphique", level, state, |_| State::Initial)
                .iter()
                .any(|t| matches!(t, Target::Key(_, key) if *key == ACCELERATION))
        };
        assert!(!found(Level::Novice, EngineState::Absent));
        assert!(found(Level::Novice, EngineState::Ready));
        assert!(found(Level::Expert, EngineState::Absent));
    }

    /// « À propos » montre les briques dans l'ordre de la plateforme, et
    /// Jaspe une seule fois : sa propre ligne ne s'ajoute que si la
    /// plateforme ne la donne pas.
    #[test]
    #[cfg_attr(miri, ignore = "police entière ; sur l'hôte")]
    fn about_names_jaspe_once_and_keeps_the_given_order() {
        let line = |name: &str| (String::from(name), String::from("1.0.0"));
        let shown = |about| {
            let (mut ui, mut app) = open(Context {
                about,
                ..Context::default()
            });
            app.show(&mut ui, Category::About);
            tree(&mut ui)
        };
        let given = shown(vec![line("Silex"), line("Jaspe")]);
        assert_eq!(given.matches("Jaspe 1.0.0").count(), 1, "{given}");
        assert!(!given.contains("— l'interface"), "{given}");
        assert!(given.find("Silex 1.0.0").unwrap() < given.find("Jaspe 1.0.0").unwrap());
        let alone = shown(vec![line("Silex")]);
        assert_eq!(alone.matches("— l'interface").count(), 1, "{alone}");
    }

    /// Les catégories, dans l'ordre prévu, chacune avec son icône
    /// dans l'atlas.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "lit l'atlas d'icônes entier ; sur l'hôte ; sous Miri, jaspe-icons parcourt l'atlas"
    )]
    fn sixteen_categories_in_order_each_with_its_icon() {
        let names: Vec<&str> = Category::ALL.iter().map(|c| c.name()).collect();
        assert_eq!(
            names,
            [
                "Général",
                "Réseau",
                "Affichage",
                "Apparence",
                "Bureau et lanceur",
                "Clavier et souris",
                "Terminal",
                "Applications",
                "Confidentialité",
                "Utilisateurs",
                "Sécurité",
                "Langue et région",
                "Date et heure",
                "Stockage",
                "Mises à jour",
                "À propos",
            ]
        );
        let atlas = Atlas::parse(jaspe_iconpark::ATLAS).unwrap();
        for c in Category::ALL {
            assert!(atlas.id(c.icon()).is_some(), "{}", c.icon());
        }
        // Chaque clé du bureau est dans un panneau.
        for def in DESKTOP_SCHEMA.keys {
            assert!(Category::of(def.id).is_some(), "{}", def.id);
        }
    }

    /// Chaque panneau se bâtit et dit ce qu'il a : un vrai réglage quand
    /// une clé existe, sinon ce qui manque, sans contrôle qui ne fait rien.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière, tous les panneaux ; sur l'hôte ; sous Miri, prefs.rs et jaspe-reglages parcourent le magasin"
    )]
    fn every_panel_says_what_it_has_and_what_is_missing() {
        let context = Context {
            about: vec![(String::from("Silex"), String::from("0.29.0"))],
            apps: vec![
                (
                    String::from("Notes"),
                    String::from("Bloc-notes"),
                    REACHES[0],
                ),
                (
                    String::from("Matériel"),
                    String::from("Inventaire"),
                    REACHES[3],
                ),
            ],
            storage: Some(String::from("Volume de la partition d'essai.")),
            hardware: true,
            ..at(Level::Intermediate)
        };
        let (mut ui, mut app) = open(context);
        let expected: [(Category, &[&str], usize); 15] = [
            (Category::General, &["Niveau de maîtrise", "Silex + H"], 1),
            (Category::Network, &["aucun service réseau"], 0),
            (
                Category::Display,
                &["Échelle de l'interface", "Galet", "Un réglage de plus"],
                1,
            ),
            (
                Category::Appearance,
                &["Thème", "Dessin par la carte graphique", "image de fond"],
                3,
            ),
            (Category::Desktop, &["Heure dans le panneau"], 2),
            (
                Category::Input,
                &[
                    "Disposition du clavier",
                    "tous les claviers",
                    "Vitesse du pointeur",
                    "100 %",
                    "3 lignes par cran",
                    "Essai du double-clic",
                    "Rétablir la souris",
                ],
                9,
            ),
            (Category::Applications, &["Notes — Bloc-notes", "Géode"], 0),
            (
                Category::Privacy,
                &["Matériel : Inventaire", "caméra", "processus"],
                0,
            ),
            (Category::Users, &["mot de passe"], 0),
            (Category::Security, &["Aucun service des clés"], 0),
            (Category::Language, &["Français"], 0),
            (Category::Time, &["fuseau"], 0),
            (
                Category::Storage,
                &["partition d'essai", "Ouvrir Fichiers", "mémoire seulement"],
                1,
            ),
            (Category::Updates, &["Géode"], 0),
            (Category::About, &["Silex 0.29.0", "Ouvrir Matériel"], 1),
        ];
        for (category, phrases, controls) in expected {
            app.show(&mut ui, category);
            let text = tree(&mut ui);
            for phrase in phrases {
                assert!(
                    text.contains(phrase),
                    "{category:?} sans « {phrase} » :\n{text}"
                );
            }
            assert_eq!(app.controls.len(), controls, "{category:?}");
        }
        // Sans service de fichiers : dit, et pas de bouton.
        let (mut ui, mut app) = open(Context::default());
        app.show(&mut ui, Category::Storage);
        assert!(tree(&mut ui).contains("Aucun service de fichiers"));
        assert!(app.controls.is_empty());
        app.show(&mut ui, Category::About);
        assert!(tree(&mut ui).contains("pas d'inventaire"));
    }

    fn secure(
        keys: crate::fake::MemoryKeys,
    ) -> (
        Ui<'static, 'static>,
        SettingsApp,
        Rc<core::cell::Cell<Screen>>,
        Rc<RefCell<crate::fake::MemoryKeys>>,
    ) {
        let keys = Rc::new(RefCell::new(keys));
        let ask = Rc::new(core::cell::Cell::new(Screen::Change));
        let shared: Rc<RefCell<dyn Keys>> = keys.clone();
        let context = Context {
            security: Some(Security {
                keys: shared,
                ask: Rc::clone(&ask),
                vault: Rc::default(),
            }),
            ..Context::default()
        };
        let (ui, app) = open(context);
        (ui, app, ask, keys)
    }

    /// « Sécurité » dit l'état du volume et n'offre que ce qui se peut :
    /// changer la phrase et la clé sur un volume ouvert (dans une surface du
    /// système, jamais dans « Réglages »), verrouiller, déverrouiller ou
    /// protéger sinon.
    /// Le panneau suit l'état du volume : verrouillé ailleurs, ou ouvert par
    /// la fenêtre de phrase, il se refait au tour suivant sans qu'on le
    /// quitte.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, unlock::tests::the_security_window_closes_when_the_volume_gets_locked parcourt le même suivi"
    )]
    fn the_security_panel_follows_the_volume_state() {
        use crate::fake::{MemoryKeys, SAMPLE_RECOVERY};
        use crate::keys::Keys;
        let (mut ui, mut app, _ask, keys) =
            secure(MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY));
        app.show(&mut ui, Category::Security);
        assert!(!app.tick(&mut ui), "rien n'a changé : rien à refaire");
        keys.borrow_mut().lock().unwrap();
        assert!(app.tick(&mut ui), "verrouillé ailleurs : le panneau change");
        let text = tree(&mut ui);
        assert!(text.contains("Vos fichiers sont verrouillés"), "{text}");
        assert!(!text.contains("Changer la phrase"), "{text}");
        // Rouvert sans la phrase : le bureau le reverrouille.
        keys.borrow_mut().unlock("pierre à feu".as_bytes()).unwrap();
        assert!(!app.tick(&mut ui), "toujours fermé");
        assert!(!keys.borrow().is_unlocked());
        let security = app.context.security.clone().unwrap();
        let call = crate::KeysCall::Unlock("pierre à feu".as_bytes());
        security
            .vault
            .borrow_mut()
            .send(&security.keys, 1, crate::vault::Job::Phrase, call, None)
            .unwrap();
        assert!(
            app.tick(&mut ui),
            "ouvert par la phrase : le panneau change"
        );
        let text = tree(&mut ui);
        assert!(text.contains("Changer la phrase…"), "{text}");
        assert!(!app.tick(&mut ui));
    }

    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, unlock::tests::changing_the_phrase_checks_both_phrases_and_leaves_nothing_behind parcourt les mêmes écrans"
    )]
    fn security_offers_what_the_volume_state_allows() {
        use crate::fake::{MemoryKeys, SAMPLE_RECOVERY};
        let (mut ui, mut app, ask, keys) =
            secure(MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY));
        app.show(&mut ui, Category::Security);
        let text = tree(&mut ui);
        assert!(
            text.contains("Changer la phrase…") && text.contains("Verrouiller maintenant"),
            "{text}"
        );
        assert_eq!(app.controls.len(), 3);
        // Aucun champ de saisie dans le panneau : les phrases se tapent dans
        // la surface du système. Le seul champ de l'arbre est la recherche
        // de la barre latérale (le rôle s'écrit en minuscules : « textfield »,
        // y compris pour le champ secret).
        assert_eq!(
            text.matches("textfield").count(),
            1,
            "la recherche seule : {text}"
        );
        // « Nouvelle clé de secours… » : le dialogue le sait, la demande part.
        let renew = app
            .controls
            .iter()
            .find(|c| c.1 == Control::Secure(Screen::Renew))
            .unwrap()
            .0;
        app.action(
            &mut ui,
            Action {
                id: renew,
                kind: ActionKind::Activated,
            },
        );
        assert_eq!(ask.get(), Screen::Renew);
        assert_eq!(app.request(), Some(ClientRequest::Launch(SECURITY)));
        // « Verrouiller » : le volume se ferme, le panneau le dit, la phrase
        // est redemandée.
        let lock = app
            .controls
            .iter()
            .find(|c| c.1 == Control::Lock)
            .unwrap()
            .0;
        app.action(
            &mut ui,
            Action {
                id: lock,
                kind: ActionKind::Activated,
            },
        );
        // Le bureau ferme ; le panneau suit.
        assert_eq!(app.request(), Some(ClientRequest::VolumeLocked(true)));
        assert_eq!(app.request(), None);
        let security = app.context.security.clone().unwrap();
        security.vault.borrow_mut().ask(&security.keys);
        assert!(!keys.borrow().is_unlocked());
        assert!(app.tick(&mut ui));
        let text = tree(&mut ui);
        assert!(text.contains("Vos fichiers sont verrouillés"), "{text}");
        assert!(app.controls.iter().any(|c| c.1 == Control::Launch(UNLOCK)));
        // Volume en clair : protéger, avec le dialogue du déverrouillage.
        let (mut ui, mut app, _, _) = secure(MemoryKeys::clear());
        app.show(&mut ui, Category::Security);
        assert!(tree(&mut ui).contains("ne sont pas protégés"));
        assert!(app.controls.iter().any(|c| c.1 == Control::Launch(UNLOCK)));
    }

    /// Un texte du volume collé dans la recherche (la marque du presse-papiers
    /// suit le collage) n'y reste pas au verrouillage ; une saisie ordinaire
    /// reste.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, jaspe-widgets (champ de saisie, collage marqué) parcourt le même collage"
    )]
    fn a_volume_text_pasted_in_the_search_is_removed_at_the_lock() {
        use jaspe_ui::{Clipboard, MemoryClipboard, Mods};
        for (from_volume, kept) in [(true, false), (false, true)] {
            let (mut ui, mut app) = open(Context::default());
            let mut work = ui.default_work();
            ui.frame(SIZE, &mut work).unwrap();
            focus(&mut ui, app.search);
            let mut clip = MemoryClipboard::default();
            if from_volume {
                clip.write_from_volume(b"carnet-secret");
            } else {
                clip.write(b"carnet-secret");
            }
            ui.dispatch(
                Input::KeyDown(Key::Char('v'), Mods::CTRL),
                &mut clip,
                &mut work,
            )
            .unwrap();
            assert_eq!(app.query(&ui), "carnet-secret");
            assert_eq!(app.volume_locked(&mut ui, true), !kept);
            assert_eq!(
                app.query(&ui) == "carnet-secret",
                kept,
                "marqué : vidé ; ordinaire : gardé"
            );
            if !kept {
                assert_eq!(ui.texts_mut().residue(b"carnet-secret"), 0);
            }
        }
    }

    /// Le niveau change la page aussitôt, sans perdre le clavier : le novice
    /// n'a que l'essentiel et sait qu'il y a plus ; l'expert a tout, chaque
    /// clé une fois, avec son nom.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière, tous les panneaux ; sur l'hôte ; sous Miri, les essais de guide.rs parcourent chaque sujet à chaque niveau"
    )]
    fn the_level_decides_what_every_page_shows() {
        let (mut ui, mut app) = open(at(Level::Novice));
        app.show(&mut ui, Category::Input);
        assert!(app.focus_key(&mut ui, POINTER_SPEED));
        let novice = tree(&mut ui);
        assert!(novice.contains("Augmentez-la si la flèche"), "{novice}");
        assert!(novice.contains("5 réglages de plus"), "{novice}");
        assert!(!novice.contains("Accélération"), "{novice}");
        assert!(!app.follow_level(&mut ui), "rien n'a changé");
        app.context.level.set(Level::Expert);
        assert!(app.follow_level(&mut ui));
        let expert = tree(&mut ui);
        assert!(expert.contains("50 à 300, pas de 25"), "{expert}");
        assert!(!expert.contains("Augmentez-la"), "{expert}");
        let focused = app.controls.iter().find(|c| Some(c.0) == ui.focused());
        assert_eq!(focused.and_then(|c| c.1.key()), Some(POINTER_SPEED));

        let mut keys: Vec<&str> = Vec::new();
        for level in Level::ALL {
            app.context.level.set(level);
            app.follow_level(&mut ui);
            keys.clear();
            for category in Category::ALL {
                app.show(&mut ui, category);
                keys.extend(app.controls.iter().filter_map(|c| c.1.key()));
                assert_eq!(app.hidden > 0, tree(&mut ui).contains("de plus au niveau"));
                if level == Level::Expert {
                    assert_eq!(app.hidden, 0, "{}", category.name());
                }
                let shown = ui.children(app.panel).count();
                assert!(shown > 0, "{} vide", category.name());
            }
        }
        let mut all: Vec<&str> = DESKTOP_SCHEMA.keys.iter().map(|d| d.id).collect();
        keys.sort_unstable();
        all.sort_unstable();
        assert_eq!(keys, all, "chaque clé, une fois, à l'expert");
    }

    /// Un réglage caché à ce niveau n'est pas dit inexistant.
    #[test]
    #[cfg_attr(miri, ignore = "police entière ; sur l'hôte")]
    fn the_search_says_at_which_level_a_setting_is() {
        let (mut ui, mut app) = open(at(Level::Novice));
        let mut title = |query: &str| {
            search(&mut ui, &mut app, query);
            assert!(app.rows.is_empty(), "{query}");
            assert!(app.controls.is_empty(), "la page d'avant n'est plus là");
            tree(&mut ui)
        };
        assert!(title("clignotant").contains("« clignotant » se règle au niveau Intermédiaire."));
        assert!(title("rotation").contains("au niveau Expert."));
        let nothing = title("zzz");
        assert!(nothing.contains("Aucun réglage ne correspond à « zzz »."));
        assert!(nothing.contains("Aucun résultat"));
        // Des résultats sur la page déjà montrée : son titre revient.
        app.show(&mut ui, Category::Terminal);
        search(&mut ui, &mut app, "clignotant");
        search(&mut ui, &mut app, "Terminal");
        assert!(!app.rows.is_empty() && !app.controls.is_empty());
        assert!(!tree(&mut ui).contains("au niveau Intermédiaire."));
    }

    /// Un service réseau qui se tait dès que `mute` est posé.
    struct Fading(jaspe_reseau::fake::SimNetwork, Rc<core::cell::Cell<bool>>);

    impl Fading {
        fn net(&mut self) -> Result<&mut jaspe_reseau::fake::SimNetwork, NetError> {
            if self.1.get() {
                return Err(NetError::Unavailable);
            }
            Ok(&mut self.0)
        }
    }

    impl Network for Fading {
        fn status(&mut self) -> Result<Status, NetError> {
            self.net()?.status()
        }
        fn networks(&mut self, out: &mut Vec<Visible>) -> Result<(), NetError> {
            self.net()?.networks(out)
        }
        fn scan(&mut self) -> Result<(), NetError> {
            self.net()?.scan()
        }
        fn connect(&mut self, ssid: &str) -> Result<(), NetError> {
            self.net()?.connect(ssid)
        }
        fn passphrase(&mut self, s: &str, p: &[u8], keep: bool) -> Result<(), NetError> {
            self.net()?.passphrase(s, p, keep)
        }
        fn disconnect(&mut self) -> Result<(), NetError> {
            self.net()?.disconnect()
        }
        fn forget(&mut self, ssid: &str) -> Result<(), NetError> {
            self.net()?.forget(ssid)
        }
    }

    /// La phrase commencée part avec « Annuler », même si le service se tait,
    /// et avec le verrou ; aucun bouton ne la montre.
    #[test]
    #[cfg_attr(miri, ignore = "police entière ; sur l'hôte")]
    fn a_started_passphrase_leaves_with_cancel_and_with_the_lock() {
        let mute = Rc::new(core::cell::Cell::new(false));
        let net = Fading(jaspe_reseau::fake::SimNetwork::new(), mute.clone());
        let mut context = at(Level::Novice);
        context.network = Some(Rc::new(RefCell::new(net)));
        let (mut ui, mut app) = open(context);
        app.show(&mut ui, Category::Network);
        let field = |app: &SettingsApp| {
            let found = app
                .controls
                .iter()
                .find(|c| c.1 == Control::Net(Net::Secret));
            found.map(|c| c.0)
        };
        act(&mut ui, &mut app, ActionKind::Activated, |c| {
            *c == Control::Net(Net::Connect)
        });
        let typed = |ui: &Ui<'static, 'static>, id| ui.get::<SecretField>(id).unwrap().chars();
        let kind = |ui: &mut Ui<'static, 'static>, id| {
            let mut work = ui.default_work();
            ui.set_focus(Some(id), true, &mut work).unwrap();
            for c in "pierre".chars() {
                ui.dispatch(Input::Text(c), &mut jaspe_ui::NoClipboard, &mut work)
                    .unwrap();
            }
        };
        let id = field(&app).unwrap();
        kind(&mut ui, id);
        assert_eq!(typed(&ui, id), 6);
        assert!(!tree(&mut ui).contains("Afficher"));
        assert!(app.volume_locked(&mut ui, true));
        assert_eq!(typed(&ui, id), 0, "vidé par le verrou");
        kind(&mut ui, id);
        mute.set(true);
        act(&mut ui, &mut app, ActionKind::Activated, |c| {
            *c == Control::Net(Net::Cancel)
        });
        assert_eq!(field(&app), None, "le champ est parti");
        assert!(tree(&mut ui).contains("Le service réseau ne répond pas."));
    }

    /// Le réseau rejoint, deuxième de la liste, est surligné sans qu'on l'ait
    /// choisi : c'est lui que les boutons visent.
    #[test]
    #[cfg_attr(miri, ignore = "police entière ; sur l'hôte")]
    fn the_buttons_aim_at_the_highlighted_network() {
        use jaspe_reseau::fake::{OPEN, SimNetwork};
        let mut net = SimNetwork::new();
        net.connect(OPEN).unwrap();
        while net.status().unwrap().phase != Phase::Connected {}
        let mut context = at(Level::Novice);
        context.network = Some(Rc::new(RefCell::new(net)));
        let (mut ui, mut app) = open(context);
        app.show(&mut ui, Category::Network);
        let list = app.controls.iter().find(|c| c.1 == Control::Net(Net::List));
        let marked = ui.get::<List>(list.unwrap().0).unwrap().selected().unwrap();
        assert!(marked > 0);
        assert_eq!(app.net.rows[marked].ssid, OPEN);
        assert_eq!(app.chosen().as_deref(), Some(OPEN));
        act(&mut ui, &mut app, ActionKind::Activated, |c| {
            *c == Control::Net(Net::Forget)
        });
        assert_eq!(app.net.forgetting.as_deref(), Some(OPEN));
    }

    /// Le réseau dont on demande l'oubli disparaît : la question part avec
    /// lui, et rien ne vise plus que le réseau surligné.
    #[test]
    #[cfg_attr(miri, ignore = "police entière ; sur l'hôte")]
    fn a_network_that_vanishes_takes_its_question_with_it() {
        use jaspe_reseau::fake::{OPEN, SimNetwork};
        struct Vanishing(
            SimNetwork,
            Rc<core::cell::Cell<bool>>,
            Rc<core::cell::Cell<u8>>,
        );
        impl Network for Vanishing {
            fn status(&mut self) -> Result<Status, NetError> {
                self.0.status()
            }
            fn networks(&mut self, out: &mut Vec<Visible>) -> Result<(), NetError> {
                self.0.networks(out)?;
                if self.1.get() {
                    out.retain(|v| v.ssid != OPEN);
                }
                Ok(())
            }
            fn scan(&mut self) -> Result<(), NetError> {
                self.0.scan()
            }
            fn connect(&mut self, ssid: &str) -> Result<(), NetError> {
                self.0.connect(ssid)
            }
            fn passphrase(&mut self, s: &str, p: &[u8], keep: bool) -> Result<(), NetError> {
                self.0.passphrase(s, p, keep)
            }
            fn disconnect(&mut self) -> Result<(), NetError> {
                self.0.disconnect()
            }
            fn forget(&mut self, ssid: &str) -> Result<(), NetError> {
                self.2.set(self.2.get().saturating_add(1));
                self.0.forget(ssid)
            }
        }
        let (gone, forgot) = (Rc::default(), Rc::default());
        let mut net = SimNetwork::new();
        net.connect(OPEN).unwrap();
        while net.status().unwrap().phase != Phase::Connected {}
        let net = Vanishing(net, Rc::clone(&gone), Rc::clone(&forgot));
        let mut context = at(Level::Novice);
        context.network = Some(Rc::new(RefCell::new(net)));
        let (mut ui, mut app) = open(context);
        app.show(&mut ui, Category::Network);
        let ask = |ui: &mut Ui<'static, 'static>, app: &mut SettingsApp| {
            act(ui, app, ActionKind::Activated, |c| {
                *c == Control::Net(Net::Forget)
            });
        };
        ask(&mut ui, &mut app);
        // La page n'a pas été relue : « Oublier ce réseau » le voit.
        gone.set(true);
        act(&mut ui, &mut app, ActionKind::Activated, |c| {
            *c == Control::Net(Net::Erase)
        });
        assert_eq!(forgot.get(), 0, "disparu, il n'est plus visé");
        assert_eq!(app.net.forgetting, None);
        gone.set(false);
        app.follow_network(&mut ui, true);
        ask(&mut ui, &mut app);
        assert!(tree(&mut ui).contains("Oublier « "));
        assert_eq!(app.net.forgetting, app.chosen());
        gone.set(true);
        app.follow_network(&mut ui, true);
        assert_eq!(app.net.forgetting, None);
        assert!(!tree(&mut ui).contains("Oublier « "));
        assert!(app.chosen().is_some_and(|name| name != OPEN));
        let erase = |c: &(WidgetId, Control)| c.1 == Control::Net(Net::Erase);
        assert!(!app.controls.iter().any(erase), "plus rien à confirmer");
        let list = app.controls.iter().find(|c| c.1 == Control::Net(Net::List));
        assert_eq!(ui.focused(), list.map(|c| c.0));
        assert_eq!(forgot.get(), 0);
    }

    /// La page « Réseau » qui demande s'il faut oublier un réseau retenu, et
    /// le réseau : pour l'essai de toutes les confirmations (`apps.rs`).
    pub(crate) fn asked_to_forget() -> (
        Ui<'static, 'static>,
        SettingsApp,
        Rc<RefCell<jaspe_reseau::fake::SimNetwork>>,
    ) {
        use jaspe_reseau::fake::{HOME, HOME_SECRET, SimNetwork};
        let mut net = SimNetwork::new();
        net.connect(HOME).unwrap();
        net.passphrase(HOME, HOME_SECRET, true).unwrap();
        while net.status().unwrap().phase != Phase::Connected {}
        let net = Rc::new(RefCell::new(net));
        let mut context = at(Level::Novice);
        context.network = Some(net.clone());
        let (mut ui, mut app) = open(context);
        app.show(&mut ui, Category::Network);
        act(&mut ui, &mut app, ActionKind::Activated, |c| {
            *c == Control::Net(Net::Forget)
        });
        (ui, app, net)
    }

    /// Tape `query` dans la recherche.
    fn search(ui: &mut Ui<'static, 'static>, app: &mut SettingsApp, query: &str) {
        let text = ui.get::<TextField>(app.search).map(TextField::text);
        ui.set_text(app.search, text.unwrap(), query.as_bytes())
            .unwrap();
        app.refill(ui, query);
    }

    /// Chaque résultat de recherche se lit en entier dans la barre.
    #[test]
    #[cfg_attr(miri, ignore = "police entière ; sur l'hôte")]
    fn every_search_result_fits_the_sidebar() {
        let (mut ui, _) = open(at(Level::Expert));
        // Marges de la barre et de la rangée, icône et son écart, barre de
        // défilement.
        let room = SIDEBAR - 2 * 8 - 2 * 12 - 24 - 12;
        let mut cut = Vec::new();
        let names = DESKTOP_SCHEMA.keys.iter().map(|d| d.label.fr);
        let names = names.chain(ITEMS.iter().map(|i| i.1));
        for name in names.chain(Category::ALL.iter().map(|c| c.name())) {
            let style = jaspe_ui::TextStyle::label(font::CORPS);
            let text = ui.add_text(name.as_bytes(), style, 1).unwrap();
            let mut work = ui.default_work();
            let size = ui.texts_mut().measure_natural(text, &mut work).unwrap();
            if size.0.ceil() > room {
                cut.push((name, size.0.ceil()));
            }
        }
        assert!(cut.is_empty(), "place : {room} px ; coupés : {cut:?}");
    }

    /// Réseau : ce qui ne ferait rien est grisé, oublier se confirme, la
    /// phrase se montre et s'abandonne, un refus se lit là où l'on agit.
    #[test]
    #[cfg_attr(miri, ignore = "police entière ; sur l'hôte")]
    fn the_network_page_says_what_can_be_done() {
        use jaspe_reseau::fake::{HOME, HOME_SECRET, SimNetwork};
        let net = Rc::new(RefCell::new(SimNetwork::new()));
        let mut context = at(Level::Novice);
        context.network = Some(net.clone());
        let (mut ui, mut app) = open(context);
        app.show(&mut ui, Category::Network);
        let off = |ui: &Ui<'static, 'static>, app: &SettingsApp, which: Net| {
            let id = app.controls.iter().find(|c| c.1 == Control::Net(which));
            ui.state(id.unwrap().0).unwrap().disabled
        };
        let press = |ui: &mut Ui<'static, 'static>, app: &mut SettingsApp, which: Net| {
            act(ui, app, ActionKind::Activated, |c| {
                *c == Control::Net(which)
            });
        };
        assert!(!off(&ui, &app, Net::Connect));
        assert!(off(&ui, &app, Net::Disconnect) && off(&ui, &app, Net::Forget));
        // La phrase demandée : la montrer, y renoncer.
        press(&mut ui, &mut app, Net::Connect);
        assert!(tree(&mut ui).contains("Phrase secrète de"));
        press(&mut ui, &mut app, Net::Submit);
        assert!(tree(&mut ui).contains("de 8 à 63 caractères"), "le refus");
        press(&mut ui, &mut app, Net::Cancel);
        assert_eq!(
            net.borrow_mut().status().unwrap().phase,
            Phase::Disconnected
        );
        assert!(!tree(&mut ui).contains("de 8 à 63 caractères"));
        // Connecté : l'inverse.
        press(&mut ui, &mut app, Net::Connect);
        net.borrow_mut()
            .passphrase(HOME, HOME_SECRET, true)
            .unwrap();
        for _ in 0..8 {
            app.tick(&mut ui);
        }
        assert_eq!(net.borrow_mut().status().unwrap().phase, Phase::Connected);
        assert!(off(&ui, &app, Net::Connect) && !off(&ui, &app, Net::Disconnect));
        assert!(!off(&ui, &app, Net::Forget));
        // Oublier : la question d'abord, « Annuler » garde tout.
        let known = || {
            let mut seen = Vec::new();
            net.borrow_mut().networks(&mut seen).unwrap();
            seen.iter().any(|v| v.ssid == HOME && v.known)
        };
        press(&mut ui, &mut app, Net::Forget);
        assert!(tree(&mut ui).contains("Oublier « Maison » ?") && known());
        press(&mut ui, &mut app, Net::Keep);
        assert!(!tree(&mut ui).contains("Oublier « Maison » ?") && known());
        press(&mut ui, &mut app, Net::Forget);
        press(&mut ui, &mut app, Net::Erase);
        assert!(!known() && off(&ui, &app, Net::Forget));
    }

    /// Un réglage que le niveau cacherait paraît, expliqué, dès qu'il n'a
    /// plus sa valeur de départ : rien n'agit sans se voir, et « Rétablir »
    /// ne remet que ce qui est montré.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, les essais de guide.rs parcourent chaque sujet à chaque niveau"
    )]
    fn a_changed_setting_is_never_hidden() {
        for (level, category, keys) in [
            (Level::Novice, Category::Input, &MOUSE[..]),
            (Level::Novice, Category::Terminal, &TERMINAL[..]),
            (Level::Intermediate, Category::Terminal, &TERMINAL[..]),
        ] {
            let (mut ui, mut app) = open(at(level));
            for key in keys {
                app.show(&mut ui, category);
                let def = guide::key(key).unwrap();
                let hidden = !guide::visible(key, level, State::Initial);
                let shown =
                    |app: &SettingsApp| app.controls.iter().any(|c| c.1.key() == Some(*key));
                assert_eq!(shown(&app), !hidden, "{key}");
                app.settings.borrow_mut().set(key, &another(def)).unwrap();
                app.show(&mut ui, category);
                assert!(shown(&app), "{key} changé, {}", level.name());
                let page = tree(&mut ui);
                assert_eq!(page.contains("parce qu'il a été modifié"), hidden, "{key}");
                app.refill(&mut ui, def.label.fr);
                assert!(app.rows.contains(&Target::Key(category, key)), "{key}");
                act(&mut ui, &mut app, ActionKind::Activated, |c| {
                    matches!(c, Control::Reset(_))
                });
                assert_eq!(held(&app, key), Value::from(def.initial));
                assert_eq!(shown(&app), !hidden, "{key} rétabli");
            }
        }
    }

    /// Un magasin dont certaines clés ne se lisent pas, et qui note ce qu'on
    /// lui remet.
    struct Partial {
        inner: Rc<RefCell<dyn Settings>>,
        unread: Rc<RefCell<Vec<&'static str>>>,
        reset: Rc<RefCell<Vec<String>>>,
    }

    impl Settings for Partial {
        fn get(&mut self, key: &str) -> Result<Value, Error> {
            if self.unread.borrow().contains(&key) {
                return Err(Error::Link);
            }
            self.inner.borrow_mut().get(key)
        }
        fn set(&mut self, key: &str, value: &Value) -> Result<(), Error> {
            self.inner.borrow_mut().set(key, value)
        }
        fn reset(&mut self, key: &str) -> Result<(), Error> {
            self.reset.borrow_mut().push(key.into());
            self.inner.borrow_mut().reset(key)
        }
        fn subscribe(&mut self, prefix: &str) -> Result<u32, Error> {
            self.inner.borrow_mut().subscribe(prefix)
        }
        fn changes(&mut self, id: u32, out: &mut Vec<(String, Value)>) -> Result<(), Error> {
            self.inner.borrow_mut().changes(id, out)
        }
        fn keeping(&mut self) -> Result<Keeping, Error> {
            Ok(Keeping::Disk)
        }
    }

    fn shows(app: &SettingsApp, key: &str) -> bool {
        app.controls.iter().any(|c| c.1.key() == Some(key))
    }

    /// Une lecture qui échoue ne fait passer aucun réglage pour non modifié ;
    /// « Rétablir » n'écrit que ce que la page montre au clic, même si le
    /// magasin a bougé depuis.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, les essais de guide.rs parcourent chaque sujet à chaque niveau"
    )]
    fn what_cannot_be_read_is_shown_and_what_is_hidden_is_not_reset() {
        let (mut ui, mut app) = open(at(Level::Novice));
        let inner = Rc::clone(&app.settings);
        let unread = Rc::new(RefCell::new(vec![POINTER_ACCELERATION]));
        let reset = Rc::new(RefCell::new(Vec::new()));
        app.settings = Rc::new(RefCell::new(Partial {
            inner: Rc::clone(&inner),
            unread: Rc::clone(&unread),
            reset: Rc::clone(&reset),
        }));
        inner
            .borrow_mut()
            .set(POINTER_ACCELERATION, &Value::Bool(true))
            .unwrap();
        app.show(&mut ui, Category::Input);
        assert!(shows(&app, POINTER_ACCELERATION));
        assert!(tree(&mut ui).contains("n'a pas pu être lue"));
        assert!(!shows(&app, SCROLL_LINES));
        // Lisible de nouveau : la page le suit d'elle-même, au plus une
        // seconde plus tard, sans que le magasin ait changé.
        app.context.clock.set(Some(5_000));
        app.context.wait.set(false);
        assert!(!app.tick(&mut ui), "toujours illisible");
        assert!(app.context.wait.get(), "le bureau se réveillera");
        unread.borrow_mut().clear();
        app.context.clock.set(Some(5_000 + RETRY_MS - 1));
        assert!(!app.tick(&mut ui), "pas à chaque tour");
        app.context.clock.set(Some(5_000 + RETRY_MS));
        assert!(app.tick(&mut ui));
        app.context.wait.set(false);
        assert!(!app.tick(&mut ui));
        assert!(!app.context.wait.get(), "plus rien à relire");
        assert!(shows(&app, POINTER_ACCELERATION));
        assert!(!tree(&mut ui).contains("n'a pas pu être lue"));
        // Modifié ailleurs juste avant le clic, et pas encore montré : intact.
        inner
            .borrow_mut()
            .set(SCROLL_LINES, &Value::Int(7))
            .unwrap();
        act(&mut ui, &mut app, ActionKind::Activated, |c| {
            matches!(c, Control::Reset(_))
        });
        assert_eq!(held(&app, SCROLL_LINES), Value::Int(7));
        assert_eq!(held(&app, POINTER_ACCELERATION), Value::Bool(false));
        assert!(!reset.borrow().iter().any(|k| k == SCROLL_LINES));
        assert!(reset.borrow().iter().any(|k| k == POINTER_ACCELERATION));
        assert!(shows(&app, SCROLL_LINES), "la page refaite le montre");
    }

    /// Un réglage changé ailleurs paraît dans la page et dans la recherche
    /// déjà ouvertes, le clavier restant où il est.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, les essais de guide.rs parcourent chaque sujet à chaque niveau"
    )]
    fn an_open_page_follows_the_store() {
        let (mut ui, mut app) = open(at(Level::Novice));
        app.show(&mut ui, Category::Input);
        let query = ui
            .get::<TextField>(app.search)
            .map(TextField::text)
            .unwrap();
        // Deux réglages de la page, dont un caché à ce niveau.
        ui.set_text(app.search, query, b"pointeur").unwrap();
        app.refill(&mut ui, "pointeur");
        assert!(!app.rows.is_empty());
        let target = Target::Key(Category::Input, POINTER_ACCELERATION);
        assert!(!app.rows.contains(&target));
        assert!(app.focus_key(&mut ui, POINTER_SPEED));
        assert!(!app.tick(&mut ui), "rien n'a changé");
        app.settings
            .borrow_mut()
            .set(POINTER_ACCELERATION, &Value::Bool(true))
            .unwrap();
        app.context.revision.set(1);
        assert!(app.tick(&mut ui));
        assert!(shows(&app, POINTER_ACCELERATION) && app.rows.contains(&target));
        let focused = app.controls.iter().find(|c| Some(c.0) == ui.focused());
        assert_eq!(focused.and_then(|c| c.1.key()), Some(POINTER_SPEED));
        // « Rétablir » le cache : la recherche ne le propose plus.
        act(&mut ui, &mut app, ActionKind::Activated, |c| {
            matches!(c, Control::Reset(_))
        });
        assert!(!shows(&app, POINTER_ACCELERATION) && !app.rows.contains(&target));
    }

    /// Remis à la main à sa valeur de départ, un réglage ne se dit plus
    /// modifié ; il ne disparaît pas sous le doigt, mais à la page suivante.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, les essais de guide.rs parcourent chaque sujet à chaque niveau"
    )]
    fn a_setting_put_back_by_hand_says_so() {
        let (mut ui, mut app) = open(at(Level::Novice));
        app.settings
            .borrow_mut()
            .set(POINTER_ACCELERATION, &Value::Bool(true))
            .unwrap();
        app.show(&mut ui, Category::Input);
        assert!(app.focus_key(&mut ui, POINTER_ACCELERATION));
        let focused = ui.focused();
        for (on, said) in [
            (false, "Revenu à sa valeur de départ"),
            (true, "parce qu'il a été modifié"),
            (false, "Revenu à sa valeur de départ"),
        ] {
            act(&mut ui, &mut app, ActionKind::Toggled(on), |c| {
                c.key() == Some(POINTER_ACCELERATION)
            });
            app.context.revision.set(app.context.revision.get() + 1);
            app.tick(&mut ui);
            let page = tree(&mut ui);
            assert!(page.contains(said), "{page}");
            assert_eq!(page.matches("il a été modifié").count(), usize::from(on));
            assert_eq!(ui.focused(), focused, "le clavier ne bouge pas");
        }
        app.show(&mut ui, Category::Input);
        assert!(!shows(&app, POINTER_ACCELERATION));
    }

    fn search_reaches(words: &[(&str, Category)]) {
        for &(query, category) in words {
            assert!(
                targets(query, Level::Expert, EngineState::Ready, |_| State::Initial)
                    .iter()
                    .any(|t| t.category() == category),
                "« {query} »"
            );
        }
    }

    /// La recherche trouve les nouveaux panneaux par leurs mots (en deux
    /// essais : ensemble, ils dépassent le plafond d'un essai sous Miri).
    #[test]
    fn search_reaches_every_new_panel() {
        search_reaches(&[
            ("wifi", Category::Network),
            ("résolution", Category::Display),
            ("qwerty", Category::Input),
            ("molette", Category::Input),
            ("main gauche", Category::Input),
            ("retablir", Category::Input),
            ("rétablir", Category::Terminal),
            ("console", Category::Terminal),
            ("historique", Category::Terminal),
            ("clignot", Category::Terminal),
        ]);
    }

    #[test]
    fn search_reaches_the_panels_of_the_system() {
        search_reaches(&[
            ("camera", Category::Privacy),
            ("mot de passe", Category::Users),
            ("clé de secours", Category::Security),
            ("chiffrement", Category::Security),
            ("fuseau", Category::Time),
            ("disque", Category::Storage),
            ("mise a jour", Category::Updates),
            ("echelle", Category::Display),
        ]);
    }

    /// Une valeur que `def` admet, autre que celle de départ.
    fn another(def: &KeyDef) -> Value {
        match (def.kind, Value::from(def.initial)) {
            (Kind::Bool, Value::Bool(on)) => Value::Bool(!on),
            (Kind::Int { max, .. }, _) => Value::Int(max),
            (_, initial) => (def.choices().iter())
                .map(|c| Value::Choice(c.id.into()))
                .find(|v| *v != initial)
                .unwrap(),
        }
    }

    /// Signale `kind` pour le contrôle que `which` choisit.
    fn act(
        ui: &mut Ui<'static, 'static>,
        app: &mut SettingsApp,
        kind: ActionKind,
        which: impl Fn(&Control) -> bool,
    ) {
        let id = app.controls.iter().find(|(_, c)| which(c)).unwrap().0;
        app.action(ui, Action { id, kind });
    }

    fn held(app: &SettingsApp, key: &str) -> Value {
        app.settings.borrow_mut().get(key).unwrap()
    }

    /// Un curseur écrit chaque valeur qu'il traverse ; « Rétablir » remet
    /// les six réglages de la souris, et eux seuls, à leur départ, et garde
    /// le clavier.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, prefs.rs parcourt le même chemin du magasin au bureau, et l'essai d'une échelle"
    )]
    fn the_mouse_settings_are_written_and_restored() {
        let (mut ui, mut app) = open(at(Level::Expert));
        app.show(&mut ui, Category::Input);
        let initial: Vec<Value> = MOUSE.iter().map(|k| held(&app, k)).collect();
        let is = |key: &'static str| move |c: &Control| matches!(c, Control::Slider(d, _) | Control::Switch(d) | Control::Choices(d) if d.id == key);
        for v in [125, 150] {
            act(&mut ui, &mut app, ActionKind::Valued(v), is(POINTER_SPEED));
            assert_eq!(held(&app, POINTER_SPEED), Value::Int(v));
            assert!(tree(&mut ui).contains(&std::format!("{v} %")));
        }
        act(&mut ui, &mut app, ActionKind::Valued(1), is(SCROLL_LINES));
        assert!(tree(&mut ui).contains("1 ligne par cran"));
        for key in [POINTER_ACCELERATION, SCROLL_DIRECTION, LEFT_HANDED] {
            act(&mut ui, &mut app, ActionKind::Toggled(true), is(key));
        }
        act(&mut ui, &mut app, ActionKind::Selected(3), is(DOUBLE_CLICK));
        act(&mut ui, &mut app, ActionKind::Selected(1), is(LAYOUT));
        for (key, was) in MOUSE.iter().zip(&initial) {
            assert_ne!(held(&app, key), *was, "{key}");
        }
        act(&mut ui, &mut app, ActionKind::Activated, |c| {
            matches!(c, Control::Reset(_))
        });
        for (key, was) in MOUSE.iter().zip(&initial) {
            assert_eq!(held(&app, key), *was, "{key}");
        }
        assert_eq!(held(&app, LAYOUT), Value::Choice("us".into()), "à part");
        let button = app
            .controls
            .iter()
            .find(|c| matches!(c.1, Control::Reset(_)));
        assert_eq!(ui.focused(), button.map(|c| c.0));
    }

    /// Chaque réglage du Terminal s'écrit, et « Rétablir » les remet tous,
    /// sans toucher à la souris.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "polices entières ; sur l'hôte ; sous Miri, prefs.rs et terminal/options.rs parcourent le chemin du magasin aux fenêtres"
    )]
    fn the_terminal_settings_are_written_and_restored() {
        let (mut ui, mut app) = open(at(Level::Expert));
        app.show(&mut ui, Category::Terminal);
        assert!(app.sample.is_some(), "l'aperçu est là");
        let initial: Vec<Value> = TERMINAL.iter().map(|k| held(&app, k)).collect();
        app.settings
            .borrow_mut()
            .set(POINTER_SPEED, &Value::Int(150))
            .unwrap();
        for key in TERMINAL {
            let (id, control) = *app
                .controls
                .iter()
                .find(|(_, c)| matches!(c, Control::Slider(d, _) | Control::Switch(d) | Control::Choices(d) if d.id == key))
                .unwrap();
            let kind = match control {
                Control::Slider(..) => ActionKind::Valued(20),
                Control::Choices(_) => ActionKind::Selected(1),
                _ => ActionKind::Toggled(held(&app, key) == Value::Bool(false)),
            };
            app.action(&mut ui, Action { id, kind });
        }
        for (key, was) in TERMINAL.iter().zip(&initial) {
            assert_ne!(held(&app, key), *was, "{key}");
        }
        act(&mut ui, &mut app, ActionKind::Activated, |c| {
            matches!(c, Control::Reset(_))
        });
        for (key, was) in TERMINAL.iter().zip(&initial) {
            assert_eq!(held(&app, key), *was, "{key}");
        }
        assert_eq!(held(&app, POINTER_SPEED), Value::Int(150), "à part");
        app.show(&mut ui, Category::About);
        assert!(app.sample.is_none(), "l'aperçu part avec sa page");
    }

    /// Une fenêtre sur un écran de `screen` pixels, à la page Affichage.
    fn on_screen(screen: Size) -> (Ui<'static, 'static>, SettingsApp) {
        let context = Context::default();
        context.screen.set(screen);
        context.clock.set(Some(0));
        let (ui, app) = open(context);
        let mut opened = (ui, app);
        opened.1.show(&mut opened.0, Category::Display);
        opened
    }

    fn choose_scale(ui: &mut Ui<'static, 'static>, app: &mut SettingsApp, rank: usize) {
        act(
            ui,
            app,
            ActionKind::Selected(rank),
            |c| matches!(c, Control::Choices(d) if d.id == SCALE),
        );
    }

    /// Une ligne abîmée du fichier ne condamne pas l'échelle : le panneau
    /// montre la valeur de départ, et en enregistre une autre.
    #[test]
    #[cfg_attr(miri, ignore = "police entière ; sur l'hôte")]
    fn a_damaged_scale_is_repaired_from_the_panel() {
        use jaspe_reglages::silex::{DESKTOP, SCHEMAS};
        use jaspe_reglages::{Client, Local, Service, Store, file};
        let (mut ui, mut app) = on_screen(Size::new(3840, 2400));
        let mut store = Store::new(&SCHEMAS).unwrap();
        let text = "# reglages 1\nbureau.echelle=enorme\nbureau.horloge=false\n";
        assert_eq!(file::decode(&mut store, text.as_bytes()).rejected, 1);
        let service = Rc::new(RefCell::new(Service::new(store, None)));
        app.settings = Rc::new(RefCell::new(Client::new(Local::new(service, DESKTOP))));
        app.show(&mut ui, Category::Display);
        choose_scale(&mut ui, &mut app, 2);
        assert_eq!(tried(&app), Some(2), "à l'essai");
        app.tick(&mut ui);
        app.keep_scale(&mut ui);
        assert_eq!(held(&app, SCALE), Value::Choice("2".into()));
    }

    /// L'échelle à l'essai, telle que le bureau la reçoit.
    fn tried(app: &SettingsApp) -> Option<u8> {
        match app.context.preview.get()? {
            Preference::Scale(s) => s.map(Scale::factor),
            other => panic!("{other:?}"),
        }
    }

    const ESCAPE: Input = Input::KeyDown(Key::Escape, jaspe_ui::Mods::NONE);

    /// Une échelle neuve est à l'essai dix secondes ; sans réponse, la
    /// dernière gardée revient, même après plusieurs essais.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, prefs.rs parcourt le même chemin du magasin au bureau, et l'essai d'une échelle"
    )]
    fn an_unanswered_scale_goes_back() {
        let (mut ui, mut app) = on_screen(Size::new(3840, 2400));
        let auto = held(&app, SCALE);
        assert_eq!(ui.hidden(app.question.0), Some(true));
        choose_scale(&mut ui, &mut app, 2);
        choose_scale(&mut ui, &mut app, 1);
        assert_eq!(tried(&app), Some(1), "montrée");
        assert_eq!(held(&app, SCALE), auto, "pas encore enregistrée");
        assert!(app.context.wait.get(), "le bureau se réveillera");
        app.context.clock.set(Some(50_000));
        app.tick(&mut ui);
        assert_eq!(ui.hidden(app.question.0), Some(false));
        assert!(tree(&mut ui).contains("« Selon l'écran » dans 10\u{A0}s"));
        app.context.clock.set(Some(53_500));
        app.context.wait.set(false);
        assert!(app.tick(&mut ui), "le décompte avance");
        assert!(app.context.wait.get());
        assert!(tree(&mut ui).contains("dans 7\u{A0}s"));
        assert_eq!(tried(&app), Some(1));
        app.context.clock.set(Some(60_000));
        assert!(app.tick(&mut ui));
        assert_eq!((tried(&app), held(&app, SCALE)), (None, auto));
        assert_eq!(ui.hidden(app.question.0), Some(true));
    }

    /// Échap et la fermeture rendent l'échelle d'avant tout de suite ;
    /// « Garder » et Entrée la gardent.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, prefs.rs parcourt le même chemin du magasin au bureau, et l'essai d'une échelle"
    )]
    fn a_scale_is_kept_only_when_told_so() {
        let two = Value::Choice("2".into());
        let late = |ui: &mut Ui<'static, 'static>, app: &mut SettingsApp| {
            app.context.clock.set(Some(1_000_000));
            app.tick(ui);
            app.context.clock.set(Some(2_000_000));
            app.tick(ui);
            assert_eq!(tried(app), None, "plus à l'essai");
            held(app, SCALE)
        };
        let big = Size::new(3840, 2400);
        let (mut ui, mut app) = on_screen(big);
        let auto = held(&app, SCALE);
        choose_scale(&mut ui, &mut app, 2);
        assert_eq!((tried(&app), held(&app, SCALE)), (Some(2), auto.clone()));
        // Le panneau refait montre celle qui est à l'essai.
        app.show(&mut ui, Category::Display);
        assert_eq!(tried(&app), Some(2));
        assert!(app.input(&mut ui, ESCAPE));
        assert_eq!((tried(&app), held(&app, SCALE)), (None, auto.clone()));
        assert!(!app.input(&mut ui, ESCAPE), "plus rien à rendre");
        choose_scale(&mut ui, &mut app, 2);
        assert!(app.close(&mut ui));
        assert_eq!((tried(&app), held(&app, SCALE)), (None, auto.clone()));
        // La fenêtre disparue sans être fermée (session interrompue).
        {
            let (mut ui, mut app) = on_screen(big);
            choose_scale(&mut ui, &mut app, 2);
            let preview = Rc::clone(&app.context.preview);
            assert!(preview.get().is_some());
            drop(app);
            assert_eq!(preview.get(), None);
        }
        // Le bouton.
        choose_scale(&mut ui, &mut app, 2);
        app.tick(&mut ui);
        let id = app.question.2;
        focus(&mut ui, id);
        let kind = ActionKind::Activated;
        app.action(&mut ui, Action { id, kind });
        assert_eq!(late(&mut ui, &mut app), two);
        assert_ne!(ui.focused(), Some(id), "le clavier n'est pas perdu");
        // Entrée, sur la liste.
        let (mut ui, mut app) = on_screen(big);
        choose_scale(&mut ui, &mut app, 2);
        app.focus_key(&mut ui, SCALE);
        let enter = Input::KeyDown(Key::Enter, jaspe_ui::Mods::NONE);
        assert!(app.input(&mut ui, enter));
        assert_eq!((tried(&app), held(&app, SCALE)), (Some(2), auto), "pas vue");
        app.tick(&mut ui);
        assert!(app.input(&mut ui, enter));
        assert_eq!(late(&mut ui, &mut app), two);
    }

    /// Le bureau n'a pas de quoi montrer l'échelle : l'essai finit, la liste
    /// revient, la page dit pourquoi, et rien ne peut l'enregistrer.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, prefs.rs parcourt le même chemin du magasin au bureau, et l'essai d'une échelle"
    )]
    fn a_scale_the_desktop_cannot_show_is_never_kept() {
        let (mut ui, mut app) = on_screen(Size::new(3840, 2400));
        let auto = held(&app, SCALE);
        choose_scale(&mut ui, &mut app, 2);
        app.context.refused.set(true);
        assert!(app.tick(&mut ui));
        assert_eq!((tried(&app), held(&app, SCALE)), (None, auto.clone()));
        assert_eq!(ui.hidden(app.question.0), Some(true));
        let text = tree(&mut ui);
        assert!(text.contains("200 % ne tient pas en mémoire"), "{text}");
        app.focus_key(&mut ui, SCALE);
        app.input(&mut ui, Input::KeyDown(Key::Enter, jaspe_ui::Mods::NONE));
        assert_eq!(held(&app, SCALE), auto);
        // Un refus d'avant ne compte pas pour l'essai suivant.
        app.context.refused.set(true);
        choose_scale(&mut ui, &mut app, 2);
        app.tick(&mut ui);
        assert_eq!(tried(&app), Some(2));
    }

    /// Un magasin qui ne rend pas l'échelle d'avant n'en reçoit pas de
    /// neuve : sans elle, rien ne pourrait revenir, donc rien à essayer.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, prefs.rs parcourt le même chemin du magasin au bureau, et l'essai d'une échelle"
    )]
    fn a_scale_is_not_written_when_the_stored_one_cannot_be_read() {
        struct Blind(Rc<Cell<bool>>);
        impl Settings for Blind {
            fn get(&mut self, _: &str) -> Result<Value, Error> {
                Err(Error::Link)
            }
            fn set(&mut self, _: &str, _: &Value) -> Result<(), Error> {
                self.0.set(true);
                Ok(())
            }
            fn reset(&mut self, _: &str) -> Result<(), Error> {
                Ok(())
            }
            fn subscribe(&mut self, _: &str) -> Result<u32, Error> {
                Ok(0)
            }
            fn changes(&mut self, _: u32, _: &mut Vec<(String, Value)>) -> Result<(), Error> {
                Ok(())
            }
            fn keeping(&mut self) -> Result<Keeping, Error> {
                Ok(Keeping::Disk)
            }
        }
        let (mut ui, mut app) = on_screen(Size::new(1920, 1200));
        let written = Rc::new(Cell::new(false));
        app.settings = Rc::new(RefCell::new(Blind(Rc::clone(&written))));
        let def = guide::key(SCALE).unwrap();
        app.write(&mut ui, def, Value::Choice("2".into()));
        assert!(!written.get());
        assert_eq!(tried(&app), None);
        assert_eq!(ui.hidden(app.note), Some(false), "le refus est dit");
    }

    /// Une échelle où cette fenêtre ne tiendrait plus est refusée, et dit
    /// laquelle convient.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, prefs.rs parcourt le même chemin du magasin au bureau, et l'essai d'une échelle"
    )]
    fn a_scale_too_big_for_the_screen_is_refused() {
        for screen in [Size::new(800, 600), Size::new(1024, 768)] {
            let (mut ui, mut app) = on_screen(screen);
            let auto = held(&app, SCALE);
            for rank in [2, 3] {
                choose_scale(&mut ui, &mut app, rank);
                assert_eq!(held(&app, SCALE), auto);
                let text = tree(&mut ui);
                assert!(text.contains("ne tient pas sur cet écran"), "{text}");
                assert!(text.contains("au plus 100 %"), "{text}");
                assert_eq!(ui.hidden(app.question.0), Some(true));
            }
            // 100 % a déjà cette taille, mais vaudra sur un autre écran.
            choose_scale(&mut ui, &mut app, 1);
            assert_eq!(ui.hidden(app.question.0), Some(false), "à confirmer");
            assert_eq!((held(&app, SCALE), tried(&app)), (auto.clone(), Some(1)));
            app.context.clock.set(Some(1_000));
            app.tick(&mut ui);
            app.context.clock.set(Some(1_000_000));
            app.tick(&mut ui);
            assert_eq!((held(&app, SCALE), tried(&app)), (auto, None));
            choose_scale(&mut ui, &mut app, 1);
            app.tick(&mut ui);
            assert!(app.input(&mut ui, Input::KeyDown(Key::Enter, jaspe_ui::Mods::NONE)));
            assert_eq!(held(&app, SCALE), Value::Choice("1".into()));
            // Choisir ce qui est déjà gardé ne demande rien.
            choose_scale(&mut ui, &mut app, 1);
            assert_eq!(ui.hidden(app.question.0), Some(true));
        }
    }

    /// « Verrouiller maintenant » sans confirmation du service : la page dit
    /// que ce n'est pas fait, et offre de recommencer.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, jaspe-desktop parcourt l'avis du bureau"
    )]
    fn a_lock_without_an_answer_says_so_and_offers_another() {
        use crate::fake::{MemoryKeys, SAMPLE_RECOVERY};
        for (answer, words) in [
            (KeysError::Unavailable, "peut-être encore ouverts"),
            (KeysError::Lost, "peut-être encore ouverts"),
            (KeysError::Denied, "encore ouverts pour lui"),
        ] {
            let (mut ui, mut app, _, keys) =
                secure(MemoryKeys::unlocked("pierre à feu", SAMPLE_RECOVERY));
            app.show(&mut ui, Category::Security);
            keys.borrow_mut().refuse_lock(Some(answer));
            let security = app.context.security.clone().unwrap();
            security.vault.borrow_mut().ask(&security.keys);
            assert!(app.tick(&mut ui));
            assert!(tree(&mut ui).contains(words), "{answer:?}");
            act(&mut ui, &mut app, ActionKind::Activated, |c| {
                *c == Control::Lock
            });
            assert_eq!(app.request(), Some(ClientRequest::VolumeLocked(true)));
            // Le service répond de nouveau.
            keys.borrow_mut().refuse_lock(None);
            assert!(app.tick(&mut ui));
            assert!(!tree(&mut ui).contains("encore ouverts"));
        }
    }
}
