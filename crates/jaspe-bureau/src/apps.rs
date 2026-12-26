//! Les premières applications du bureau, dans le même processus : chacune
//! est une interface `jaspe-ui` rendue dans le tampon de sa fenêtre.
//! Elles tiennent la place des vraies applications de Silex tant que le
//! protocole d'affichage n'existe pas.

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use jaspe_desktop::{
    Client, ClientEvent, ClientRequest, EngineState, Exposure, Launched, Look, Preference, Setup,
    Shell,
};
use jaspe_geom::{Point, Rect, Region, Size};
use jaspe_icons::{Atlas, IconCache, IconId};
use jaspe_raster::Surface;
use jaspe_theme::{Token, app_palette, font};
use jaspe_ui::{
    Action, Align, Axis, Clipboard, Edges, GlyphCache, Group, Images, Input, Kind, MemoryClipboard,
    NoClipboard, Resources, Space, Style, Ui, UiError,
};
use jaspe_widgets::{AppList, Label, ListModel, ScrollArea, SecretField, TextField, Tips};

use crate::Assets;
use crate::explorer::{self, ClipSlot, Explorer};
use crate::files::Files;
use crate::help::{self, HelpApp};
use crate::inventory::{self, Inventory};
use crate::keys::{KeyState, Keys};
use crate::monitor::{self, Monitor};
use crate::notes::{self, Notes};
use crate::power;
use crate::prefs::{self, Follower};
use crate::settings::{self, SettingsApp};
use crate::terminal::{self, EchoSession, Journal, JournalSession, TermSession, Terminal};
use crate::unlock::{self, UnlockApp};
use crate::vault::{POLL_MS, View};
use jaspe_reglages::Settings;
use jaspe_reseau::Network;

/// Octets des caches de glyphes et d'icônes d'une application.
const CACHE: usize = 256 << 10;
/// Chemin du texte que le prochain « Notes » ouvre : l'explorateur l'y
/// dépose avant de demander le lancement.
pub(crate) type OpenSlot = Rc<RefCell<Option<String>>>;

/// Rang de « Notes » dans le [`Catalog`].
pub(crate) const NOTES: usize = 0;
/// Rang de « À propos » dans le [`Catalog`].
pub(crate) const ABOUT: usize = 1;
/// Rang de « Fichiers » dans le [`Catalog`].
pub(crate) const FILES: usize = 2;
/// Rang de « Matériel » dans le [`Catalog`].
pub(crate) const HARDWARE: usize = 3;
/// Rang de « Réglages » dans le [`Catalog`].
pub(crate) const SETTINGS: usize = 4;
/// Rang de « Terminal » dans le [`Catalog`].
pub(crate) const TERMINAL: usize = 5;
/// Rang de « Moniteur » dans le [`Catalog`].
pub(crate) const MONITOR: usize = 6;

/// Rang du dialogue de déverrouillage : il n'est pas au lanceur (rien
/// à y lancer sans phrase à demander), le bureau l'ouvre au démarrage et
/// les applications qui attendent le volume le rappellent.
pub(crate) const UNLOCK: usize = 7;

/// Rang de la confirmation d'arrêt : hors du lanceur, ouverte par le bouton
/// d'alimentation du panneau.
pub(crate) const POWER: usize = 8;

/// Rang du dialogue « Sécurité » (changer la phrase, clé de secours neuve) :
/// hors du lanceur, ouvert par « Réglages › Sécurité », surface du système.
pub(crate) const SECURITY: usize = 9;

/// Rang de l'avis « Rien n'a été verrouillé » (volume sans protection) : hors
/// du lanceur, ouvert par Silex + L, surface du système.
pub(crate) const UNPROTECTED: usize = 10;

/// Rang de l'aide de l'application 0 : celle de l'application `app` est à
/// `HELP + app`. Hors du lanceur, ouverte par le « ? » de sa barre de titre.
const HELP: usize = 16;

/// Zone cliente qu'« À propos » demande.
const ABOUT_SIZE: Size = Size::new(400, 200);
/// Zone cliente que « Matériel » demande : quinze rangées entières.
const HARDWARE_SIZE: Size = Size::new(620, 436);

/// Lance le programme d'une fenêtre de « Terminal » (`None` : refusé).
pub type SpawnProgram = Box<dyn FnMut() -> Option<Box<dyn TermSession>>>;
/// Ouvre un lecteur du journal du système.
pub type OpenJournal = Box<dyn FnMut() -> Box<dyn Journal>>;
/// Ouvre une source de mesures pour une fenêtre de « Moniteur ».
pub type OpenMetrics = Box<dyn FnMut() -> Box<dyn monitor::MetricsSource>>;

/// Ce que la plateforme branche derrière les applications : sans service,
/// l'application s'ouvre et dit qu'elle n'a rien à montrer.
#[derive(Default)]
pub struct Services {
    /// Le système de fichiers de l'explorateur, partagé entre ses fenêtres.
    pub files: Option<Rc<RefCell<dyn Files>>>,
    /// L'inventaire de la machine, relu à chaque ouverture de « Matériel ».
    pub inventory: Option<Box<dyn Inventory>>,
    /// Ce que l'utilisateur doit savoir du volume des fichiers (« en
    /// mémoire : rien ne survit à l'arrêt »), montré par l'explorateur
    /// dans la ligne d'état du dossier personnel.
    pub files_note: Option<String>,
    /// Le magasin de réglages (`reglagesd`), que le bureau suit et que
    /// « Réglages » écrit ; sans lui, un magasin en mémoire dans le
    /// processus, qui part des choix de la plateforme (et Réglages le
    /// dit).
    pub settings: Option<Rc<RefCell<dyn Settings>>>,
    /// Ce qu'« À propos » de Réglages montre en plus de Jaspe : chaque
    /// brique et sa version, ou un fait sur la machine.
    pub about: Vec<(String, String)>,
    /// Le service réseau (Wi-Fi, Ethernet) que Réglages montre et pilote ;
    /// sans lui, le panneau Réseau dit qu'il manque.
    pub network: Option<Rc<RefCell<dyn Network>>>,
    /// Le programme d'un « Terminal » (un interpréteur de commandes sur un
    /// pty), lancé à chaque fenêtre, et relancé dans chacune quand le volume
    /// s'ouvre (son verrouillage ferme le programme) ; `None` (ou un refus) : la session du
    /// journal si la plateforme en donne un, sinon une session d'écho.
    pub terminal: Option<SpawnProgram>,
    /// Le journal du système, lu par « Terminal » quand il n'a pas de
    /// programme ; un lecteur neuf par fenêtre.
    pub journal: Option<OpenJournal>,
    /// Les mesures de la machine, lues par « Moniteur » (une source par
    /// fenêtre) ; sans elles, des mesures simulées, que la fenêtre
    /// annonce comme telles.
    pub metrics: Option<OpenMetrics>,
    /// Le service des clés du volume des fichiers ; sans lui, pas de
    /// dialogue de déverrouillage (volume en clair, ou chiffrement
    /// absent).
    pub keys: Option<Rc<RefCell<dyn Keys>>>,
}

/// Rangées d'une liste : un texte et, peut-être, une icône de tête.
#[derive(Default)]
pub(crate) struct Rows {
    pub rows: Vec<(String, Option<IconId>)>,
    /// Les rangées réservent-elles la place de l'icône ?
    pub icons: bool,
}

/// Les rangées tombent effacées : une liste de noms ou de lignes qu'on
/// remplace ne laisse pas ses textes dans le tas.
impl Drop for Rows {
    fn drop(&mut self) {
        for row in &mut self.rows {
            wipe_string(&mut row.0);
        }
    }
}

/// Met à zéro le texte de `text` et le vide.
pub(crate) fn wipe_string(text: &mut String) {
    let mut bytes = core::mem::take(text).into_bytes();
    jaspe_widgets::wipe(&mut bytes);
}

/// Ce que les fenêtres de fichiers montrent quand le volume est verrouillé.
pub(crate) const LOCKED: &str = "Volume verrouillé";
/// Ce que la ligne d'état en dit.
pub(crate) const LOCKED_NOTE: &str = "Déverrouillez le volume pour revoir vos fichiers.";

impl ListModel for Rows {
    fn len(&self) -> usize {
        self.rows.len()
    }
    fn text(&self, index: usize, out: &mut Vec<u8>) {
        if let Some(row) = self.rows.get(index) {
            out.extend_from_slice(row.0.as_bytes());
        }
    }
    fn icon(&self, index: usize) -> Option<IconId> {
        self.rows.get(index).and_then(|r| r.1)
    }
    fn has_icons(&self) -> bool {
        self.icons
    }
}

/// Ce que chaque application du [`Catalog`] atteint, dans l'ordre des
/// rangs : montré par « Réglages », Confidentialité et autorisations.
pub(crate) const REACHES: [&str; 7] = [
    "Fichiers du dossier personnel, en lecture et en écriture.",
    "Rien.",
    "Fichiers du dossier personnel, en lecture et en écriture.",
    "Inventaire de la machine, en lecture.",
    "Réglages du bureau, en lecture et en écriture.",
    "Le programme de sa session (ou le journal du système, en lecture).",
    "Les mesures de la machine (processeur, mémoire, réseau, disque, processus), en lecture.",
];

/// Applications du lanceur : nom, rôle, icône, dans l'ordre des rangs.
pub(crate) struct Catalog {
    rows: [(&'static str, &'static str, Option<IconId>); 7],
}

impl Catalog {
    pub(crate) fn new(atlas: &Atlas<'_>) -> Self {
        Self {
            rows: [
                ("Notes", "Bloc-notes", atlas.id("file-text")),
                ("À propos", "Silex", Some(IconId::of("silex"))),
                ("Fichiers", "Explorateur", atlas.id("folder-open")),
                ("Matériel", "Inventaire", atlas.id("cpu")),
                ("Réglages", "Paramètres", atlas.id("setting-two")),
                ("Terminal", "Console", atlas.id("terminal")),
                ("Moniteur", "Système", atlas.id("dashboard-one")),
            ],
        }
    }
}

impl AppList for Catalog {
    fn len(&self) -> usize {
        self.rows.len()
    }
    fn name(&self, index: usize) -> &str {
        self.rows.get(index).map_or("", |r| r.0)
    }
    fn role(&self, index: usize) -> &str {
        self.rows.get(index).map_or("", |r| r.1)
    }
    fn icon(&self, index: usize) -> Option<IconId> {
        self.rows.get(index).and_then(|r| r.2)
    }
}

/// Lance les applications du [`Catalog`].
pub(crate) struct BuiltIn {
    assets: Assets,
    services: Services,
    /// Le programme d'un « Terminal », que ses fenêtres relancent.
    spawn: Option<Rc<RefCell<SpawnProgram>>>,
    slot: OpenSlot,
    /// Ce que « Fichiers » a copié ou coupé, partagé entre ses fenêtres.
    clip: ClipSlot,
    /// Le magasin de réglages : celui de la plateforme, ou en mémoire.
    settings: Rc<RefCell<dyn Settings>>,
    /// Le bureau, abonné à ses clés.
    follower: Follower,
    /// Le presse-papiers des terminaux, partagé entre leurs fenêtres (le
    /// bureau n'en a pas encore pour tous).
    clipboard: Rc<RefCell<dyn Clipboard>>,
    /// L'heure du bureau (ms), lue par les fenêtres de « Moniteur ».
    clock: monitor::Clock,
    /// Fenêtres de « Moniteur » ouvertes : le bureau se réveille chaque
    /// seconde tant qu'il y en a.
    watchers: Rc<Cell<usize>>,
    /// Ce que les dialogues de déverrouillage et de sécurité partagent avec
    /// le bureau : demandes en attente (réveil tout de suite), réponses
    /// attendues (relevées toutes les 50 ms) et l'heure.
    wake: unlock::Wake,
    /// Heure (ms) où une fenêtre voulue par le bureau peut être retentée.
    wanted_at: u64,
    /// Heure (ms) du dernier relevé de l'état des clés.
    keys_polled_at: Option<u64>,
    /// Une infobulle attend son délai : le bureau se réveille bientôt.
    tip_wait: Rc<Cell<bool>>,
    /// Où en est le moteur de rendu par carte graphique.
    engine: Rc<Cell<EngineState>>,
    /// Taille de l'écran, en pixels (vide : pas encore dite).
    screen: Rc<Cell<Size>>,
    /// Le prochain changement d'un curseur de « Terminal » qui clignote.
    blinker: terminal::Blinker,
}

/// Intervalle entre deux relevés de l'état des clés (ms) : un verrouillage
/// venu d'ailleurs est vu à ce rythme ; celui de « Réglages » l'est tout de
/// suite (relevé demandé avant l'ouverture de toute fenêtre).
const KEYS_POLL_MS: u64 = 250;

impl BuiltIn {
    pub(crate) fn new(assets: Assets, mut services: Services, setup: &Setup) -> Self {
        let settings = prefs::or_in_memory(services.settings.take(), setup);
        let clock: monitor::Clock = Rc::default();
        let follower = Follower::new(Rc::clone(&settings));
        Self {
            assets,
            spawn: services.terminal.take().map(|s| Rc::new(RefCell::new(s))),
            services,
            slot: Rc::new(RefCell::new(None)),
            clip: ClipSlot::default(),
            settings,
            clipboard: Rc::new(RefCell::new(MemoryClipboard::default())),
            clock: Rc::clone(&clock),
            blinker: terminal::Blinker {
                clock: Rc::clone(&clock),
                ..terminal::Blinker::default()
            },
            wake: unlock::Wake {
                clock,
                level: Rc::clone(&follower.level),
                ..unlock::Wake::default()
            },
            follower,
            watchers: Rc::new(Cell::new(0)),
            wanted_at: 0,
            keys_polled_at: None,
            tip_wait: Rc::default(),
            engine: Rc::default(),
            screen: Rc::new(Cell::new(Size::new(0, 0))),
        }
    }

    /// Une réponse, des réglages à relire ou une issue à montrer attendent.
    fn soon(&self) -> bool {
        let vault = self.wake.vault.borrow();
        vault.busy() || vault.unread() || self.wake.reload.get() || self.wake.ask_again.get()
    }

    /// Ce que les infobulles des fenêtres partagent avec le bureau.
    fn tips(&self) -> TipClock {
        TipClock {
            clock: Rc::clone(&self.clock),
            wait: Rc::clone(&self.tip_wait),
            double_click: Rc::clone(&self.follower.double_click),
        }
    }

    /// Interface d'un texte : marges larges, contenu à sa taille.
    fn ui(&self) -> Result<Ui<'static, 'static>, UiError> {
        self.ui_with(Space::L, Space::M, Align::Start, false)
    }

    /// Interface d'une surface du système : elle défile si l'écran est trop
    /// petit pour elle.
    fn system_ui(&self) -> Result<Ui<'static, 'static>, UiError> {
        self.ui_with(Space::L, Space::M, Align::Start, true)
    }

    /// Interface d'une liste : marges fines, contenu sur toute la largeur.
    fn list_ui(&self) -> Result<Ui<'static, 'static>, UiError> {
        self.ui_with(Space::S, Space::S, Align::Stretch, false)
    }

    fn ui_with(
        &self,
        padding: Space,
        gap: Space,
        align: Align,
        scroll: bool,
    ) -> Result<Ui<'static, 'static>, UiError> {
        let mut root = Style::new(Kind::Stack(Axis::Vertical));
        root.padding = Edges::all(padding);
        root.gap = gap;
        root.align = align;
        root.scroll = scroll;
        let mut ui = Ui::new(self.assets.fonts, root)?;
        ui.set_atlas(self.assets.atlas.clone());
        ui.set_icon_draw(crate::draw_logo);
        Ok(ui)
    }

    /// Fenêtre d'une seule phrase : ce qu'une application dit quand son
    /// service manque.
    fn notice(&self, text: &str) -> Result<Ui<'static, 'static>, UiError> {
        let mut ui = self.ui()?;
        let root = ui.root();
        Label::add(&mut ui, root, text, font::CORPS, Token::TexteDoux)?;
        Ok(ui)
    }

    /// Interface de « Matériel » : l'inventaire relu, une section par sujet,
    /// son titre en gras ; la page défile et a le clavier.
    fn hardware_ui(&mut self) -> Result<Ui<'static, 'static>, UiError> {
        let Some(source) = self.services.inventory.as_deref_mut() else {
            return self.notice("Aucun service d'inventaire : le matériel n'est pas connu.");
        };
        let lines = inventory::lines(source);
        let mut ui = self.ui_with(Space::M, Space::S, Align::Stretch, false)?;
        let root = ui.root();
        let page = ScrollArea::add(&mut ui, root)?;
        let mut style = ui.style(page)?;
        style.gap = Space::M;
        ui.set_style(page, style)?;
        let mut group = page;
        for (text, section) in inventory::rows(&lines) {
            let title = section.is_some();
            if title {
                let style = Style {
                    gap: Space::Xs,
                    ..Style::new(Kind::Stack(Axis::Vertical))
                };
                group = ui.add(page, style, Group::default())?;
            }
            let ty = if title { font::CORPS_FORT } else { font::CORPS };
            Label::add(&mut ui, group, &text, ty, Token::Texte)?;
        }
        let mut work = ui.default_work();
        ui.set_focus(Some(page), false, &mut work)?;
        Ok(ui)
    }

    fn hardware(&mut self) -> Result<Launched, UiError> {
        let ui = self.hardware_ui()?;
        Ok(Launched {
            app: String::from("Matériel"),
            title: String::new(),
            icon: self.assets.atlas.id("cpu"),
            size: HARDWARE_SIZE,
            min: Size::new(280, 160),
            client: Box::new(UiClient::new(ui, Still).with_tips(self.tips())),
        })
    }

    fn files(&self) -> Result<Launched, UiError> {
        let launched = |client: Box<dyn Client>| Launched {
            app: String::from("Fichiers"),
            title: String::new(),
            icon: self.assets.atlas.id("folder-open"),
            size: explorer::SIZE,
            min: explorer::MIN,
            client,
        };
        let Some(files) = self.services.files.clone() else {
            let ui = self.notice("Aucun service de fichiers : rien à montrer.")?;
            return Ok(launched(Box::new(
                UiClient::new(ui, Still).with_tips(self.tips()),
            )));
        };
        let mut ui = self.list_ui()?;
        let note = self.services.files_note.clone();
        let slot = Rc::clone(&self.slot);
        let clip = ClipSlot::clone(&self.clip);
        let app = Explorer::open(&mut ui, files, note, (slot, clip), &self.assets.atlas)?;
        Ok(launched(Box::new(
            UiClient::new(ui, app)
                .with_tips(self.tips())
                .with_clipboard(Rc::clone(&self.clipboard)),
        )))
    }

    /// « Réglages » : barre latérale, recherche, panneaux.
    fn settings(&self) -> Result<Launched, UiError> {
        let mut root = Style::new(Kind::Stack(Axis::Horizontal));
        root.align = Align::Stretch;
        let mut ui = Ui::new(self.assets.fonts, root)?;
        ui.set_atlas(self.assets.atlas.clone());
        ui.set_icon_draw(crate::draw_logo);
        let catalog = Catalog::new(&self.assets.atlas);
        let context = settings::Context {
            accelerated: Rc::clone(&self.follower.accelerated),
            unread: Rc::clone(&self.follower.unread),
            about: self.services.about.clone(),
            apps: catalog
                .rows
                .iter()
                .zip(REACHES)
                .map(|(row, reach)| (String::from(row.0), String::from(row.1), reach))
                .collect(),
            storage: self.services.files.is_some().then(|| {
                self.services
                    .files_note
                    .clone()
                    .unwrap_or_else(|| String::from("Volume du service de fichiers."))
            }),
            hardware: self.services.inventory.is_some(),
            network: self.services.network.clone(),
            security: self.services.keys.clone().map(|keys| settings::Security {
                keys,
                ask: Rc::clone(&self.wake.secure),
                vault: Rc::clone(&self.wake.vault),
            }),
            engine: Rc::clone(&self.engine),
            screen: Rc::clone(&self.screen),
            clock: Rc::clone(&self.clock),
            wait: Rc::clone(&self.tip_wait),
            preview: Rc::clone(&self.follower.preview),
            refused: Rc::clone(&self.follower.refused),
            level: Rc::clone(&self.follower.level),
            revision: Rc::clone(&self.follower.revision),
            terminal: Rc::clone(&self.follower.terminal),
            blinker: self.blinker.clone(),
        };
        let app = SettingsApp::open(
            &mut ui,
            Rc::clone(&self.settings),
            context,
            &self.assets.atlas,
        )?;
        Ok(Launched {
            app: String::from("Réglages"),
            title: String::new(),
            icon: self.assets.atlas.id("setting-two"),
            size: settings::SIZE,
            min: settings::MIN,
            client: Box::new(
                UiClient::new(ui, app)
                    .with_tips(self.tips())
                    .with_clipboard(Rc::clone(&self.clipboard)),
            ),
        })
    }

    /// « Notes », sur le texte que l'explorateur vient de déposer s'il y
    /// en a un.
    fn notes(&self) -> Result<Launched, UiError> {
        let mut ui = self.list_ui()?;
        let open = self.slot.borrow_mut().take();
        let app = Notes::open(&mut ui, self.services.files.clone(), open.as_deref())?;
        Ok(Launched {
            app: String::from("Notes"),
            // Le nom du document se lit dans la fenêtre : il change à
            // chaque « Enregistrer sous », le titre d'une fenêtre non.
            title: String::new(),
            icon: self.assets.atlas.id("file-text"),
            size: notes::SIZE,
            min: notes::MIN,
            client: Box::new(
                UiClient::new(ui, app)
                    .with_tips(self.tips())
                    .with_clipboard(Rc::clone(&self.clipboard)),
            ),
        })
    }

    /// « Terminal », devant le programme de la plateforme, ou le journal,
    /// ou une session d'écho.
    fn terminal(&mut self) -> Option<Launched> {
        // Bureau fermé, rien ne se lance, quoi que dise le service.
        let spawn = self.spawn.as_ref().filter(|_| !self.closed());
        let program = spawn.and_then(|s| (s.borrow_mut())());
        // Sans programme, la fenêtre dit ce qu'elle montre.
        let name = if program.is_none() && self.services.journal.is_some() {
            "Journal du système"
        } else {
            "Terminal"
        };
        let (session, shows): (Box<dyn TermSession>, _) =
            match (program, self.services.journal.as_mut()) {
                (Some(program), _) => (program, 0),
                (None, Some(journal)) => (
                    Box::new(JournalSession::new(journal())),
                    help::SHOWS_JOURNAL,
                ),
                (None, None) => (Box::new(EchoSession::new()), help::SHOWS_ECHO),
            };
        let mut client = Terminal::new(session, Rc::clone(&self.clipboard))?
            .with_wheel(Rc::clone(&self.follower.lines))
            .with_options(Rc::clone(&self.follower.terminal), self.blinker.clone())
            .with_help(shows);
        if let Some(spawn) = &self.spawn {
            client = client.with_program(Rc::clone(spawn));
        }
        Some(Launched {
            app: String::from(name),
            title: String::new(),
            icon: self.assets.atlas.id("terminal"),
            size: terminal::SIZE,
            min: terminal::MIN,
            client: Box::new(client),
        })
    }

    /// « Déverrouillage », si le service des clés dit qu'il y a quelque
    /// chose à demander (volume fermé, ou encore en clair).
    fn unlock(&self) -> Option<Launched> {
        let keys = Rc::clone(self.services.keys.as_ref()?);
        let view = {
            let mut vault = self.wake.vault.borrow_mut();
            vault.observe(&keys);
            vault.view()
        };
        let state = match view {
            View::Clear => KeyState::Clear,
            View::Asked(_) | View::Locked => KeyState::Locked,
            View::Open | View::Silent(_) => return None,
        };
        let mut ui = self.system_ui().ok()?;
        let app = UnlockApp::open(
            &mut ui,
            keys,
            state,
            self.wake.clone(),
            Some(Rc::clone(&self.settings)),
        )
        .ok()??;
        Some(Launched {
            app: String::from("Déverrouillage"),
            title: String::new(),
            icon: self.assets.atlas.id("lock"),
            size: app.screen().sizes().0,
            min: app.screen().sizes().1,
            client: Box::new(UiClient::new(ui, app).with_tips(self.tips())),
        })
    }

    /// Le dialogue « Sécurité » (changer la phrase, clé de secours neuve),
    /// surface du système, sur un volume ouvert ; ou l'issue à lire.
    fn security(&self, ask: unlock::Screen) -> Option<Launched> {
        let keys = self.services.keys.as_ref();
        let keys = keys.map_or_else(
            || Rc::new(RefCell::new(crate::keys::NoKeys)) as _,
            Rc::clone,
        );
        let mut ui = self.system_ui().ok()?;
        let app = UnlockApp::open_security(
            &mut ui,
            keys,
            ask,
            self.wake.clone(),
            Some(Rc::clone(&self.settings)),
        )
        .ok()??;
        let (name, icon) = match app.screen() {
            unlock::Screen::Renew | unlock::Screen::Note(_) | unlock::Screen::NoKey => {
                ("Clé de secours", "key")
            }
            _ => ("Sécurité", "file-lock"),
        };
        Some(Launched {
            app: String::from(name),
            title: String::new(),
            icon: self.assets.atlas.id(icon),
            size: app.screen().sizes().0,
            min: app.screen().sizes().1,
            client: Box::new(UiClient::new(ui, app).with_tips(self.tips())),
        })
    }

    /// La confirmation d'arrêt, surface du système.
    fn power(&self) -> Option<Launched> {
        let mut ui = self.system_ui().ok()?;
        let app = power::PowerApp::open(&mut ui, self.wake.clone()).ok()?;
        let (size, min) = app.sizes();
        Some(Launched {
            app: String::from("Éteindre"),
            title: String::new(),
            icon: self.assets.atlas.id("power"),
            size,
            min,
            client: Box::new(UiClient::new(ui, app).with_tips(self.tips())),
        })
    }

    /// L'aide de l'application de rang `app`.
    fn help_window(&self, app: usize) -> Option<Launched> {
        let mut ui = self
            .ui_with(Space::L, Space::M, Align::Stretch, false)
            .ok()?;
        let client = HelpApp::open(&mut ui, app, Rc::clone(&self.follower.level)).ok()??;
        let catalog = Catalog::new(&self.assets.atlas);
        // Les fenêtres sans programme ont le nom de ce qu'elles montrent.
        let (title, icon) = match app {
            help::JOURNAL => ("Journal du système", TERMINAL),
            help::ECHO => ("Session d'écho", TERMINAL),
            _ => (catalog.name(app), app),
        };
        Some(Launched {
            app: String::from("Aide"),
            title: String::from(title),
            icon: catalog.icon(icon),
            size: help::SIZE,
            min: help::MIN,
            client: Box::new(UiClient::new(ui, client).with_tips(self.tips())),
        })
    }

    /// « Moniteur » : les mesures de la plateforme, ou simulées.
    fn monitor(&mut self) -> Option<Launched> {
        let source = match self.services.metrics.as_mut() {
            Some(open) => open(),
            None => Box::new(monitor::SimulatedMetrics::new(2026)),
        };
        let client = Monitor::new(
            source,
            self.assets.atlas.clone(),
            (Rc::clone(&self.clock), Rc::clone(&self.watchers)),
        )?;
        Some(Launched {
            app: String::from("Moniteur"),
            title: String::new(),
            icon: self.assets.atlas.id("dashboard-one"),
            size: monitor::SIZE,
            min: monitor::MIN,
            client: Box::new(client),
        })
    }

    /// Interface d'« À propos ».
    fn about_ui(&self) -> Result<Ui<'static, 'static>, UiError> {
        let mut ui = self.ui()?;
        let root = ui.root();
        Label::add(&mut ui, root, "Silex", font::TITRE, Token::Texte)?;
        let told = self.services.about.iter();
        let version = told
            .map(|(name, value)| alloc::format!("{name} {value}"))
            .find(|line| line.starts_with("Silex "));
        let jaspe = concat!("Interface : Jaspe ", env!("CARGO_PKG_VERSION"));
        for (line, ink) in [
            (version.as_deref(), Token::Texte),
            (Some(jaspe), Token::Texte),
            (
                Some("Un système écrit en Rust, pierre par pierre."),
                Token::TexteDoux,
            ),
            (
                Some("Touche Silex : le lanceur. Alt+Tab : les fenêtres."),
                Token::TexteDoux,
            ),
            (
                Some("Toutes les versions : Réglages, À propos."),
                Token::TexteDoux,
            ),
        ] {
            if let Some(line) = line {
                Label::add(&mut ui, root, line, font::CORPS, ink)?;
            }
        }
        Ok(ui)
    }

    fn about(&self) -> Result<Launched, UiError> {
        let ui = self.about_ui()?;
        Ok(Launched {
            app: String::from("À propos"),
            title: String::new(),
            icon: Some(IconId::of("silex")),
            size: ABOUT_SIZE,
            min: Size::new(240, 120),
            client: Box::new(UiClient::new(ui, Still).with_tips(self.tips())),
        })
    }
}

/// Les applications à instance unique.
const fn is_single(app: usize) -> bool {
    app == ABOUT
        || app == HARDWARE
        || app == SETTINGS
        || app == UNLOCK
        || app == POWER
        || app == SECURITY
        || app == UNPROTECTED
        || app >= HELP
}

/// Les rangs des surfaces du système.
const fn is_system(app: usize) -> bool {
    matches!(app, UNLOCK | POWER | SECURITY | UNPROTECTED)
}

/// Qui peut en lancer quel autre : une surface du système (phrase, sécurité,
/// arrêt) ne s'ouvre que depuis une autre surface du système, ou depuis
/// « Réglages » pour la phrase et la sécurité.
const fn may_launch(from: Option<usize>, app: usize) -> bool {
    let from_system = match from {
        Some(f) => is_system(f),
        None => false,
    };
    let from_settings = matches!(from, Some(SETTINGS));
    !is_system(app) || from_system || (from_settings && (app == UNLOCK || app == SECURITY))
}

impl Shell for BuiltIn {
    fn launch(&mut self, app: usize) -> Option<Launched> {
        match app {
            NOTES => self.notes().ok(),
            ABOUT => self.about().ok(),
            FILES => self.files().ok(),
            HARDWARE => self.hardware().ok(),
            SETTINGS => self.settings().ok(),
            TERMINAL => self.terminal(),
            MONITOR => self.monitor(),
            UNLOCK => self.unlock(),
            POWER => self.power(),
            SECURITY => self.security(self.wake.secure.get()),
            UNPROTECTED => self.security(unlock::Screen::Unprotected),
            _ => self.help_window(app.checked_sub(HELP)?),
        }
    }

    /// Le déverrouillage demande la phrase secrète : c'est le système qui
    /// parle, le compositeur le signe.
    fn system(&self, app: usize) -> bool {
        is_system(app)
    }

    /// « Réglages » ouvre les surfaces du système qui le concernent (phrase,
    /// sécurité) ; aucune autre application ordinaire n'ouvre le système.
    fn may_launch(&self, from: Option<usize>, app: usize) -> bool {
        may_launch(from, app)
    }

    /// Toute fenêtre d'aide, d'où que vienne sa demande.
    fn is_help(&self, app: usize) -> bool {
        app >= HELP
    }

    /// « Réglages » a le bouton « Verrouiller maintenant ».
    fn may_lock(&self, from: Option<usize>) -> bool {
        from.is_some_and(|f| f == SETTINGS || is_system(f))
    }

    fn power_dialog(&self) -> Option<usize> {
        Some(POWER)
    }

    fn help(&self, app: usize, variant: u8) -> Option<usize> {
        let guide = help::guide_of(app, variant);
        help::exists(guide).then(|| HELP.saturating_add(guide))
    }

    /// « À propos », « Matériel » et « Réglages » n'ont rien à montrer
    /// deux fois ; « Notes » ouvre un document par fenêtre, « Fichiers » un
    /// dossier. « Sécurité » est unique elle aussi : sa fenêtre suit l'écran
    /// demandé, ou l'issue à lire.
    fn single(&self, app: usize) -> bool {
        is_single(app)
    }

    /// Donne l'heure aux fenêtres de « Moniteur » et demande un réveil à
    /// la seconde suivante tant qu'il y en a une.
    fn tick(&mut self, now: u64) -> Option<u64> {
        self.clock.set(Some(now));
        // La réponse du service des clés, qu'une fenêtre l'attende ou non.
        if let Some(keys) = &self.services.keys {
            let settled = self.wake.vault.borrow_mut().poll(keys, Some(now));
            if let Some(settled) = settled {
                self.wake.settled(settled, Some(&self.settings));
            }
        }
        // Des réglages pris quand le volume s'est ouvert : relus maintenant.
        if self.wake.reload.get()
            && let Ok(mut settings) = self.settings.try_borrow_mut()
        {
            self.wake.reload.set(false);
            let _ = settings.reload();
        }
        // Une infobulle attend : se réveiller pour la montrer.
        let tip = self
            .tip_wait
            .replace(false)
            .then(|| now.saturating_add(100));
        let second = (self.watchers.get() > 0).then(|| {
            now.saturating_add(1000_u64.saturating_sub(now.checked_rem(1000).unwrap_or(0)))
        });
        // Un service des clés : le bureau se réveille de lui-même pour relever
        // son état, même sans entrée ni horloge visible (un verrouillage venu
        // d'ailleurs ne doit pas attendre la minute suivante).
        // L'échéance est « dernier relevé + 250 ms » : un événement qui arrive
        // avant ne la repousse pas (échue, elle repart de ce tour-ci).
        let keys = self.services.keys.is_some().then(|| {
            self.keys_polled_at
                .map(|t| t.saturating_add(KEYS_POLL_MS))
                .filter(|due| *due > now)
                .unwrap_or_else(|| now.saturating_add(KEYS_POLL_MS))
        });
        let earliest = |a: Option<u64>, b: Option<u64>| match (a, b) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // Une demande en attente : tout de suite.
        let due = if self.wake.asking.get() > 0 {
            Some(now)
        } else if self.soon() {
            let soon = now.saturating_add(POLL_MS);
            earliest(earliest(second, keys), Some(soon))
        } else {
            earliest(second, keys)
        };
        earliest(earliest(due, tip), self.blinker.due(now))
    }

    /// Le verrou de la session, le service des clés relevé au plus toutes les
    /// 250 ms (tout de suite si `urgent`). Un service occupé ne change rien ;
    /// un service muet vaut fermé.
    fn volume_locked(&mut self, urgent: bool) -> Option<bool> {
        let keys = self.services.keys.as_ref()?;
        let now = self.clock.get().unwrap_or(0);
        let due = self
            .keys_polled_at
            .is_none_or(|t| now.saturating_sub(t) >= KEYS_POLL_MS);
        let mut vault = self.wake.vault.borrow_mut();
        if urgent || due {
            let before = vault.view();
            vault.observe(keys);
            self.keys_polled_at = Some(now);
            // Le service revient, le volume reste fermé : la phrase se demande.
            if matches!(before, View::Silent(_))
                && matches!(vault.view(), View::Asked(_) | View::Locked)
            {
                self.wake.prompt.set(true);
            }
        }
        Some(vault.closed())
    }

    /// Ferme le volume, quoi que réponde le service, puis demande la phrase.
    /// Sans protection, rien ne se ferme, et une fenêtre le dit.
    fn lock(&mut self) -> Option<usize> {
        if let Some(keys) = &self.services.keys {
            self.wake.vault.borrow_mut().ask(keys);
        }
        Some(if self.closed() { UNLOCK } else { UNPROTECTED })
    }

    fn closed(&self) -> bool {
        self.wake.vault.borrow().closed()
    }

    /// « Sécurité » redemandée : une issue à lire (une clé neuve à noter)
    /// passe avant toute autre opération, dans sa fenêtre, qui est unique.
    fn instead(&mut self, app: usize) -> usize {
        if app == SECURITY {
            self.wake.vault.borrow_mut().nudge();
        }
        app
    }

    /// L'issue d'un changement que personne ne montre, ou la demande de
    /// phrase quand le service revient. Refusée (plus de place, plus de
    /// mémoire), l'issue est retentée au relevé suivant.
    fn wanted(&mut self) -> Option<usize> {
        if self.wake.prompt.take() {
            return Some(UNLOCK);
        }
        if self.wake.ask_again.take() {
            return Some(POWER);
        }
        let now = self.clock.get().unwrap_or(0);
        if now < self.wanted_at || !self.wake.vault.borrow().unread() {
            return None;
        }
        self.wanted_at = now.saturating_add(KEYS_POLL_MS);
        Some(SECURITY)
    }

    /// Verrouillé, ce qui a été copié depuis le volume (nom, ligne d'un
    /// document, texte d'un shell) est effacé du presse-papiers partagé ; ce
    /// qui vient d'ailleurs (le journal, un champ des réglages) reste.
    fn volume_notice(&mut self, locked: bool) {
        if locked && let Ok(mut clipboard) = self.clipboard.try_borrow_mut() {
            clipboard.forget_volume();
        }
    }

    /// Un appui est daté tout de suite : le double-clic se juge là-dessus.
    fn pressed(&mut self, now: u64) {
        self.clock.set(Some(now));
    }

    fn screen(&mut self, pixels: Size) {
        self.screen.set(pixels);
    }

    /// « Réglages » ouvert montre l'état neuf à son prochain tour.
    fn engine(&mut self, state: EngineState) {
        self.engine.set(state);
    }

    fn scale_refused(&mut self) {
        self.follower.refused.set(true);
    }

    /// Ce que le magasin de réglages a changé pour le bureau.
    fn preferences(&mut self, out: &mut Vec<Preference>) {
        self.follower.changes(out);
    }
}

/// Ce qu'une application fait des entrées et des actions de son interface.
pub(crate) trait App {
    /// Ses pixels peuvent-ils être copiés chez le moteur de rendu ? Chaque
    /// application le dit ; un champ masqué l'emporte.
    fn exposure(&self) -> Exposure;

    /// Vue avant l'interface : `true` quand l'application a pris l'entrée
    /// (un raccourci), que l'interface ne voit alors pas.
    fn input(&mut self, _ui: &mut Ui<'static, 'static>, _input: Input) -> bool {
        false
    }

    fn action(&mut self, ui: &mut Ui<'static, 'static>, action: Action);

    /// Avant chaque image : accorder à l'interface ce qui la suit (le nom
    /// d'un bouton). Par défaut : rien.
    fn settle(&mut self, _ui: &mut Ui<'static, 'static>) {}

    /// Le volume vient de se verrouiller (`true`) ou de s'ouvrir : retirer
    /// de l'écran et de la mémoire ce qui vient du volume, ou le relire.
    /// `true` si l'interface a changé (le tampon est alors effacé et
    /// redessiné). Par défaut : rien à retirer.
    fn volume_locked(&mut self, _ui: &mut Ui<'static, 'static>, _locked: bool) -> bool {
        false
    }

    /// L'application montre-t-elle des fichiers ou leur contenu (titre de
    /// fenêtre, presse-papiers, aperçus) ? Par défaut : non.
    fn shows_volume(&self) -> bool {
        false
    }

    /// Ce que l'application demande au bureau, lu après chaque événement.
    fn request(&mut self) -> Option<ClientRequest> {
        None
    }

    /// Le bureau veut fermer la fenêtre : `false` la retient (une
    /// question est posée dans l'interface).
    fn close(&mut self, _ui: &mut Ui<'static, 'static>) -> bool {
        true
    }

    /// Les images fixes de l'interface ([`jaspe_ui::Item::Image`]), prêtes à
    /// être dessinées sous `look`. Par défaut : aucune.
    fn images(&mut self, _look: Look) -> Option<&mut dyn Images> {
        None
    }

    /// Tour du bureau sans événement : l'application suit un service
    /// (l'état du réseau) ; `true` si l'interface a changé.
    fn tick(&mut self, _ui: &mut Ui<'static, 'static>) -> bool {
        false
    }
}

/// Application sans action.
struct Still;

impl App for Still {
    /// Rien que des textes.
    fn exposure(&self) -> Exposure {
        Exposure::Shareable
    }
    fn action(&mut self, _ui: &mut Ui<'static, 'static>, _action: Action) {}
}

/// Une interface `jaspe-ui` comme cliente du bureau.
struct UiClient<A> {
    ui: Ui<'static, 'static>,
    app: A,
    glyphs: GlyphCache,
    icons: IconCache,
    /// Réponse de l'application à la dernière demande de fermeture.
    held: bool,
    /// Un champ masqué est peut-être encore dans le tampon : levé seulement
    /// par un dessin réussi de toute la fenêtre, sans lui.
    tainted: bool,
    /// Le presse-papiers du bureau, partagé entre les applications de
    /// texte. `None` : pas de presse-papiers (les surfaces du système et
    /// tout ce qui porte un secret : jamais de copie).
    clipboard: Option<Rc<RefCell<dyn Clipboard>>>,
    /// Les infobulles de la fenêtre.
    tips: Tips,
    /// L'heure et l'attente partagées avec le bureau (`None` : pas
    /// d'infobulle au pointeur ; au clavier, elle vient sans délai).
    tip_clock: Option<TipClock>,
}

/// Ce que les fenêtres partagent avec le bureau pour ce qui dépend du
/// temps : son heure, un drapeau levé quand une infobulle attend son délai,
/// et le délai du double-clic.
#[derive(Clone)]
struct TipClock {
    clock: monitor::Clock,
    wait: Rc<Cell<bool>>,
    /// Le délai de double-clic des réglages.
    double_click: Rc<Cell<Option<u64>>>,
}

impl<A: App> UiClient<A> {
    fn new(ui: Ui<'static, 'static>, app: A) -> Self {
        Self {
            ui,
            app,
            glyphs: GlyphCache::new(CACHE),
            icons: IconCache::new(CACHE),
            held: false,
            tainted: false,
            clipboard: None,
            tips: Tips::default(),
            tip_clock: None,
        }
    }

    /// Avec l'heure du bureau pour les infobulles.
    fn with_tips(mut self, clock: TipClock) -> Self {
        self.tip_clock = Some(clock);
        self
    }

    /// Met les infobulles au point ; `true` si l'interface a changé.
    fn update_tips(&mut self) -> bool {
        let now = self
            .tip_clock
            .as_ref()
            .and_then(|c| c.clock.get())
            .unwrap_or(0);
        let changed = self.tips.update(&mut self.ui, now);
        if self.tips.pending()
            && let Some(c) = &self.tip_clock
        {
            c.wait.set(true);
        }
        changed
    }

    /// Avec le presse-papiers partagé du bureau.
    fn with_clipboard(mut self, clipboard: Rc<RefCell<dyn Clipboard>>) -> Self {
        self.clipboard = Some(clipboard);
        self
    }
}

/// Le presse-papiers partagé, vu d'une interface le temps d'un événement.
/// Le second champ dit si l'application qui l'utilise montre le volume : ce
/// qu'elle copie est alors marqué pour être effacé au verrouillage.
struct Shared(Rc<RefCell<dyn Clipboard>>, bool);

impl Clipboard for Shared {
    fn write(&mut self, text: &[u8]) {
        if let Ok(mut c) = self.0.try_borrow_mut() {
            if self.1 {
                c.write_from_volume(text);
            } else {
                c.write(text);
            }
        }
    }

    fn write_from_volume(&mut self, text: &[u8]) {
        if let Ok(mut c) = self.0.try_borrow_mut() {
            c.write_from_volume(text);
        }
    }

    fn holds_volume(&self) -> bool {
        self.0.try_borrow().is_ok_and(|c| c.holds_volume())
    }

    fn read(&mut self, out: &mut Vec<u8>, max: usize) -> Result<(), jaspe_ui::ClipboardError> {
        out.clear();
        match self.0.try_borrow_mut() {
            Ok(mut c) => c.read(out, max),
            Err(_) => Err(jaspe_ui::ClipboardError::Refused),
        }
    }
}

impl<A: App> UiClient<A> {
    /// Met en page et dessine ce qui a changé (tout si `whole`).
    fn draw(&mut self, buffer: &mut Surface, look: Look, whole: bool) -> Rect {
        self.app.settle(&mut self.ui);
        let size = buffer.logical_size();
        let mut work = self.ui.default_work();
        #[cfg(test)]
        if tests::STARVED.get() {
            work = jaspe_geom::Work::new(0);
        }
        if self.ui.frame(size, &mut work).is_err() {
            return Rect::EMPTY;
        }
        let secret = self.holds_secret();
        // Le champ est parti : rien de l'ancien tampon ne reste.
        let clean = self.tainted && !secret;
        if clean {
            buffer.wipe();
        }
        self.tainted |= secret;
        let mut region: Region = self.ui.take_damage();
        if whole || clean {
            // Tampon neuf : tout est à redessiner.
            region.add(Rect::from_origin_size(Point::ORIGIN, size));
        }
        // Un champ montré, une clé de secours : leurs glyphes, et l'ordre où
        // ils ont servi, ne vivent que le temps de cette image.
        let private =
            self.app.exposure() == Exposure::Protected || SecretField::any_revealed(&self.ui);
        let mut once = GlyphCache::new(CACHE);
        let mut res = Resources {
            palette: app_palette(look.scheme, look.theme),
            glyphs: if private { &mut once } else { &mut self.glyphs },
            icons: &mut self.icons,
        };
        let mut canvas = buffer.canvas();
        let _ = match self.app.images(look) {
            Some(images) => {
                self.ui
                    .render_with(&mut canvas, Point::ORIGIN, &region, &mut res, images)
            }
            None => self
                .ui
                .render(&mut canvas, Point::ORIGIN, &region, &mut res),
        };
        once.forget();
        if clean {
            self.tainted = false;
        }
        #[cfg(test)]
        tests::SEEN.set(self.ui.text_boxes());
        region.bounds()
    }

    /// Un champ masqué est dans la fenêtre, si profond soit-il et sans le
    /// clavier.
    fn holds_secret(&self) -> bool {
        !SecretField::all(&self.ui).is_empty()
    }

    /// Dessine après un événement. `was` : un champ était montré avant ; s'il
    /// ne l'est plus, le tampon est effacé et rendu en entier, même si la
    /// mise en page n'aboutit pas.
    fn redraw(&mut self, was: bool, buffer: &mut Surface, look: Look, whole: bool) -> Rect {
        if !was || SecretField::any_revealed(&self.ui) {
            return self.draw(buffer, look, whole);
        }
        buffer.wipe();
        self.draw(buffer, look, true);
        Rect::from_origin_size(Point::ORIGIN, buffer.logical_size())
    }

    /// Une touche tenue qui répondrait ou détruirait : Entrée et Espace
    /// partout, Suppr hors d'un champ. Seule une nouvelle pression, après
    /// relâchement, le peut ; la règle est ici, pour toutes les applications.
    fn insists(&self, input: Input) -> bool {
        let Input::KeyDown(key, mods) = input else {
            return false;
        };
        let field = || {
            let id = self.ui.focused();
            id.is_some_and(|id| {
                self.ui.get::<TextField>(id).is_some() || self.ui.get::<SecretField>(id).is_some()
            })
        };
        mods.repeat
            && match key {
                jaspe_ui::Key::Enter | jaspe_ui::Key::Space => true,
                jaspe_ui::Key::Delete => !field(),
                _ => false,
            }
    }

    fn actions(&mut self) {
        let actions: Vec<Action> = self.ui.drain_actions().collect();
        for action in actions {
            self.app.action(&mut self.ui, action);
        }
    }
}

impl<A: App> Client for UiClient<A> {
    fn event(&mut self, event: ClientEvent, buffer: &mut Surface, look: Look) -> Rect {
        self.ui.set_direction(look.dir);
        let was = SecretField::any_revealed(&self.ui);
        // Ce qui n'est pas une entrée de la fenêtre qui a le clavier
        // l'interrompt : aucun champ n'y reste montré.
        if !matches!(event, ClientEvent::Input(input) if input != Input::Blur) {
            SecretField::mask_all(&mut self.ui);
        }
        if event == ClientEvent::CloseRequested {
            self.held = !self.app.close(&mut self.ui);
        }
        if let ClientEvent::Input(input) = event
            && !self.insists(input)
            // L'interface apprend toujours qu'elle perd le clavier : ce qui y
            // était pressé ne l'est plus.
            && (!self.app.input(&mut self.ui, input) || input == Input::Blur)
        {
            if let Some(c) = &self.tip_clock {
                self.ui
                    .set_click_time(c.clock.get().unwrap_or(0), c.double_click.get());
            }
            let mut work = self.ui.default_work();
            // Un budget épuisé laisse l'interface cohérente : l'entrée
            // est perdue, pas l'application.
            let _ = match self.clipboard.clone() {
                Some(shared) => {
                    let from_volume = self.app.shows_volume();
                    self.ui
                        .dispatch(input, &mut Shared(shared, from_volume), &mut work)
                }
                None => self.ui.dispatch(input, &mut NoClipboard, &mut work),
            };
        }
        self.actions();
        self.update_tips();
        self.redraw(was, buffer, look, matches!(event, ClientEvent::Resized(_)))
    }

    fn poll(&mut self, buffer: &mut Surface, look: Look) -> Rect {
        let was = SecretField::any_revealed(&self.ui);
        let ticked = self.app.tick(&mut self.ui);
        let tipped = self.update_tips();
        if !ticked && !tipped {
            return Rect::EMPTY;
        }
        self.actions();
        self.redraw(was, buffer, look, false)
    }

    fn request(&mut self) -> Option<ClientRequest> {
        self.app.request()
    }

    fn volume_locked(&mut self, locked: bool, buffer: &mut Surface, look: Look) -> Rect {
        let was = SecretField::any_revealed(&self.ui);
        SecretField::mask_all(&mut self.ui);
        if !self.app.volume_locked(&mut self.ui, locked) && !was {
            return Rect::EMPTY;
        }
        self.actions();
        // Rien du contenu d'avant ne reste dans le tampon : mis à zéro,
        // puis tout est redessiné.
        buffer.wipe();
        if was {
            return self.redraw(was, buffer, look, true);
        }
        self.draw(buffer, look, true)
    }

    fn shows_volume(&self) -> bool {
        self.app.shows_volume()
    }

    /// Le curseur est dans un champ masqué, quelle que soit l'application.
    fn typing_secret(&self) -> bool {
        (self.ui.focused()).is_some_and(|id| self.ui.get::<SecretField>(id).is_some())
    }

    /// Ce que l'application dit d'elle, sauf si un champ masqué est dans la
    /// fenêtre, ou encore dans son tampon : protégée.
    fn exposure(&self) -> Exposure {
        if self.tainted || self.holds_secret() {
            return Exposure::Protected;
        }
        self.app.exposure()
    }

    fn may_close(&mut self) -> bool {
        !self.held
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;

    /// Une application ordinaire n'ouvre pas le système ; « Réglages » ouvre
    /// la phrase et la sécurité (pas l'arrêt) ; le système ouvre le système.
    #[test]
    fn only_the_system_and_settings_may_launch_system_surfaces() {
        use super::{FILES, NOTES, POWER, SECURITY, SETTINGS, UNLOCK, UNPROTECTED, may_launch};
        for app in [UNLOCK, POWER, SECURITY, UNPROTECTED] {
            assert!(!may_launch(Some(FILES), app), "Fichiers ne le peut pas");
            assert!(!may_launch(Some(NOTES), app), "Notes ne le peut pas");
            assert!(!may_launch(None, app), "un inconnu non plus");
            assert!(may_launch(Some(UNLOCK), app), "le système le peut");
        }
        assert!(may_launch(Some(SETTINGS), UNLOCK));
        assert!(may_launch(Some(SETTINGS), SECURITY));
        assert!(!may_launch(Some(SETTINGS), POWER), "l'arrêt a son bouton");
        assert!(
            may_launch(Some(FILES), NOTES),
            "les applications entre elles"
        );
    }

    use super::*;
    use crate::{ABOUT, NOTES};

    std::thread_local! {
        /// Les textes du dernier dessin d'une cliente `jaspe-ui`.
        pub(super) static SEEN: std::cell::Cell<Vec<(Rect, Rect)>> =
            const { std::cell::Cell::new(Vec::new()) };
        /// Budget de la prochaine mise en page : épuisé d'avance.
        pub(super) static STARVED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
    }
    use jaspe_text::Font;
    use jaspe_ui::{Fonts, WidgetId};
    use std::vec;

    /// Un champ d'une application qui ne montre pas le volume (la recherche de
    /// « Réglages ») qui a reçu un collage marqué recopie, lui, avec la marque ;
    /// le presse-papiers partagé dit d'où vient son contenu.
    #[test]
    fn the_shared_clipboard_passes_the_volume_mark_through() {
        let inner: Rc<RefCell<dyn Clipboard>> = Rc::new(RefCell::new(MemoryClipboard::default()));
        let mut from_notes = Shared(Rc::clone(&inner), true);
        let mut from_settings = Shared(Rc::clone(&inner), false);
        from_notes.write(b"ligne");
        assert!(
            from_settings.holds_volume(),
            "l'écriture de Notes est marquée"
        );
        from_settings.write(b"autre");
        assert!(
            !from_notes.holds_volume(),
            "une écriture d'ailleurs ne l'est pas"
        );
        from_settings.write_from_volume(b"collage-recopie");
        assert!(from_notes.holds_volume(), "la marque suit la recopie");
        inner.borrow_mut().forget_volume();
        let mut out = Vec::new();
        assert!(
            inner.borrow_mut().read(&mut out, 100).is_err(),
            "effacé : plus rien à coller"
        );
    }

    /// Une application qui ne fait rien.
    struct Still;

    impl App for Still {
        /// Rien que des textes.
        fn exposure(&self) -> Exposure {
            Exposure::Shareable
        }
        fn action(&mut self, _: &mut Ui<'static, 'static>, _: Action) {}
    }

    fn focus(ui: &mut Ui<'static, 'static>, id: WidgetId) {
        let mut work = ui.default_work();
        ui.set_focus(Some(id), true, &mut work).unwrap();
    }

    /// Tenue, une touche ne répond à rien et ne supprime rien, dans aucune
    /// application ; dans un champ, Suppr efface toujours.
    #[test]
    fn a_held_key_never_answers() {
        #[derive(Default)]
        struct Count(usize);
        impl App for Count {
            fn exposure(&self) -> Exposure {
                Exposure::Shareable
            }
            fn input(&mut self, _: &mut Ui<'static, 'static>, input: Input) -> bool {
                self.0 += usize::from(matches!(input, Input::KeyDown(..)));
                false
            }
            fn action(&mut self, _: &mut Ui<'static, 'static>, _: Action) {
                self.0 += 100;
            }
        }
        use jaspe_ui::{Key, Mods};
        let mut ui = crate::notes::bench();
        let root = ui.root();
        let kind = jaspe_widgets::ButtonKind::Danger;
        let button = jaspe_widgets::Button::add(&mut ui, root, "Oui", kind, false).unwrap();
        let field = TextField::add(&mut ui, root, "Nom", "", "").unwrap();
        let mut client = UiClient::new(ui, Count::default());
        let mut buffer = Surface::new(300, 200, jaspe_raster::Color::rgb(0, 0, 0)).unwrap();
        let mut press = |client: &mut UiClient<Count>, key, repeat| {
            let mods = Mods {
                repeat,
                ..Mods::NONE
            };
            let input = ClientEvent::Input(Input::KeyDown(key, mods));
            client.event(input, &mut buffer, Look::default());
            core::mem::take(&mut client.app.0)
        };
        focus(&mut client.ui, button);
        for key in [Key::Enter, Key::Space] {
            assert_eq!(press(&mut client, key, true), 0, "{key:?}");
            assert_eq!(press(&mut client, key, false), 101, "{key:?}");
        }
        assert_eq!(press(&mut client, Key::Delete, true), 0);
        assert_eq!(press(&mut client, Key::Delete, false), 1);
        assert_eq!(press(&mut client, Key::Down, true), 1, "se déplacer");
        focus(&mut client.ui, field);
        assert_eq!(press(&mut client, Key::Delete, true), 1, "effacer");
        assert_eq!(press(&mut client, Key::Enter, true), 0);
    }

    /// Une entrée, comme `UiClient` la donne, sans dire qu'elle est répétée.
    fn give<A: App>(ui: &mut Ui<'static, 'static>, app: &mut A, key: jaspe_ui::Key) {
        let input = Input::KeyDown(key, jaspe_ui::Mods::NONE);
        if !app.input(ui, input) {
            let mut work = ui.default_work();
            ui.dispatch(input, &mut NoClipboard, &mut work).unwrap();
        }
        let actions: Vec<Action> = ui.drain_actions().collect();
        for action in actions {
            app.action(ui, action);
        }
    }

    /// La question que pose `ask` : aucune touche qui a pu l'ouvrir n'y
    /// répond « oui », tenue ou non, même si la plateforme ne dit ni
    /// relâchement ni répétition ; Tab puis Entrée, si.
    fn safe_by_default<A: App, W>(
        what: &str,
        ask: impl Fn() -> (Ui<'static, 'static>, A, W),
        done: impl Fn(&mut A, &W) -> bool,
    ) {
        use jaspe_ui::Key;
        for key in [Key::Enter, Key::Space, Key::Delete] {
            let (mut ui, mut app, world) = ask();
            let safe = ui.focused().expect(what);
            assert!(ui.get::<jaspe_widgets::Button>(safe).is_some(), "{what}");
            for _ in 0..8 {
                give(&mut ui, &mut app, key);
                assert!(!done(&mut app, &world), "{what} : {key:?} tenue");
            }
        }
        for key in [Key::Enter, Key::Space] {
            let (mut ui, mut app, world) = ask();
            give(&mut ui, &mut app, Key::Tab);
            give(&mut ui, &mut app, key);
            assert!(done(&mut app, &world), "{what} : Tab, {key:?}");
        }
    }

    /// Toutes les confirmations destructives du bureau : le choix par défaut
    /// est le sûr. Un bouton `Danger` posé ailleurs que par
    /// [`jaspe_widgets::Confirm`] échapperait à la règle : le seul est
    /// « Effacer et protéger », grisé tant que sa case n'est pas cochée.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "quatre applications, polices entières ; sur l'hôte ; sous Miri, the_safe_answer_has_the_keyboard (jaspe-widgets) parcourt la règle"
    )]
    fn every_confirmation_starts_on_the_safe_answer() {
        use crate::files::Files;
        use jaspe_reseau::Network;
        safe_by_default(
            "Notes, remplacer",
            crate::notes::asked_to_replace,
            |_, w| {
                let mut out = [0; 8];
                let n = w.borrow_mut().read("a.txt", 0, &mut out).unwrap();
                out.get(..n) != Some(b"ancien")
            },
        );
        safe_by_default(
            "Notes, ne pas enregistrer",
            crate::notes::asked_to_close,
            |app, ()| core::iter::from_fn(|| app.request()).any(|r| r == ClientRequest::Close),
        );
        safe_by_default(
            "Fichiers, supprimer",
            crate::explorer::asked_to_delete,
            |_, w| w.borrow_mut().stat("photos").is_err(),
        );
        safe_by_default(
            "Réseau, oublier",
            crate::settings::tests::asked_to_forget,
            |_, w| {
                let mut rows = Vec::new();
                w.borrow_mut().networks(&mut rows).unwrap();
                !rows.iter().any(|v| v.known)
            },
        );
        let power = || {
            let mut ui = crate::notes::bench();
            let app = crate::power::PowerApp::open(&mut ui, unlock::Wake::default()).unwrap();
            (ui, app, ())
        };
        safe_by_default("Éteindre", power, |app, ()| {
            core::iter::from_fn(|| app.request()).any(|r| r == ClientRequest::PowerOff)
        });
        let sources = [
            ("apps", include_str!("apps.rs")),
            ("explorer", include_str!("explorer.rs")),
            ("help", include_str!("help.rs")),
            ("notes", include_str!("notes.rs")),
            ("power", include_str!("power.rs")),
            ("settings", include_str!("settings.rs")),
            ("terminal", include_str!("terminal/mod.rs")),
            ("unlock", include_str!("unlock.rs")),
        ];
        for (name, source) in sources {
            let product = source.split("mod tests {").next().unwrap();
            let count = product.matches("ButtonKind::Danger").count();
            assert_eq!(count, usize::from(name == "unlock"), "{name}");
            // « Oublier », dans Réglages, ouvre la question.
            let count = product.matches("ButtonKind::Destructive").count();
            assert_eq!(count, usize::from(name == "settings"), "{name}");
        }
    }

    /// Montré, un champ ne le reste à travers rien de ce qui interrompt la
    /// fenêtre, et ses glyphes n'entrent jamais dans le cache.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, a_shown_field_masks_itself_when_it_loses_the_keyboard (jaspe-widgets) parcourt le champ"
    )]
    fn a_shown_field_survives_nothing_and_never_reaches_the_cache() {
        let size = Size::new(300, 200);
        let look = Look::default();
        type Break = fn(&mut UiClient<Still>, &mut Surface);
        let breaks: [(&str, Break); 6] = [
            ("clavier parti", |c, b| {
                c.event(ClientEvent::Input(Input::Blur), b, Look::default());
            }),
            ("clavier rendu", |c, b| {
                c.event(ClientEvent::Focused, b, Look::default());
            }),
            ("fermeture", |c, b| {
                c.event(ClientEvent::CloseRequested, b, Look::default());
            }),
            ("autre taille", |c, b| {
                let size = ClientEvent::Resized(Size::new(300, 200));
                c.event(size, b, Look::default());
            }),
            ("verrouillage", |c, b| {
                assert!(!c.volume_locked(true, b, Look::default()).is_empty());
            }),
            ("budget épuisé", |c, b| {
                STARVED.set(true);
                let drawn = c.volume_locked(true, b, Look::default());
                STARVED.set(false);
                assert_eq!(drawn, b.bounds(), "tout est présenté");
                assert!(b.data().iter().all(|p| p & 0x00FF_FFFF == 0), "effacé");
                c.event(ClientEvent::Focused, b, Look::default());
            }),
        ];
        for (what, stop) in breaks {
            let ui = crate::notes::bench();
            let root = ui.root();
            let mut client = UiClient::new(ui, Still);
            let field = SecretField::add(&mut client.ui, root, "Phrase", "").unwrap();
            let mut buffer = Surface::new(300, 200, jaspe_raster::Color::rgb(0, 0, 0)).unwrap();
            client.event(ClientEvent::Resized(size), &mut buffer, look);
            focus(&mut client.ui, field);
            for c in "pierre-WQ@".chars() {
                client.event(ClientEvent::Input(Input::Text(c)), &mut buffer, look);
            }
            let cache = |c: &UiClient<Still>| {
                let g = &c.glyphs;
                (g.len(), g.used_bytes(), g.rasterized())
            };
            let (dots, kept) = (buffer.data().to_vec(), cache(&client));
            SecretField::reveal(&mut client.ui, field, true);
            client.draw(&mut buffer, look, true);
            assert!(buffer.data() != dots, "{what} : montré");
            assert_eq!(cache(&client), kept, "{what} : rien au cache");
            stop(&mut client, &mut buffer);
            assert!(!SecretField::any_revealed(&client.ui), "{what}");
            client.draw(&mut buffer, look, true);
            assert!(buffer.data() == dots, "{what} : remasqué");
            assert_eq!(cache(&client), kept, "{what} : toujours rien au cache");
        }
    }

    /// Un champ masqué ne dessine que des points : deux secrets de même
    /// longueur donnent la même image et le même cache de glyphes.
    #[test]
    #[cfg_attr(miri, ignore = "police entière ; sur l'hôte")]
    fn no_glyph_of_a_secret_enters_the_cache() {
        let seen = |secret: &str| {
            let ui = crate::notes::bench();
            let root = ui.root();
            let mut client = UiClient::new(ui, Still);
            let field = SecretField::add(&mut client.ui, root, "Phrase", "").unwrap();
            let mut buffer = Surface::new(300, 200, jaspe_raster::Color::rgb(0, 0, 0)).unwrap();
            let look = Look::default();
            client.event(ClientEvent::Resized(Size::new(300, 200)), &mut buffer, look);
            focus(&mut client.ui, field);
            for c in secret.chars() {
                client.event(ClientEvent::Input(Input::Text(c)), &mut buffer, look);
            }
            let g = &client.glyphs;
            let cache = (g.len(), g.used_bytes(), g.rasterized());
            (cache, buffer.data().to_vec())
        };
        assert!(seen("pierre-WQ@") == seen("il1.,;:!'j"));
    }

    /// Un champ secret compte dès qu'il est dans la fenêtre, si profond
    /// soit-il et sans le clavier : le moteur de rendu ne la reçoit pas.
    #[test]
    #[cfg_attr(miri, ignore = "police entière ; sur l'hôte")]
    fn a_secret_field_counts_even_without_the_keyboard() {
        use jaspe_ui::{Axis, Group, Kind as Layout, Style};
        let mut ui = Ui::new(
            crate::unlock::tests::fonts(),
            Style::new(Layout::Stack(Axis::Vertical)),
        )
        .unwrap();
        let root = ui.root();
        let inner = Style::new(Layout::Stack(Axis::Vertical));
        let outer = ui.add(root, inner, Group::default()).unwrap();
        let group = ui.add(outer, inner, Group::default()).unwrap();
        let mut client = UiClient::new(ui, Still);
        assert_eq!(client.exposure(), Exposure::Shareable);
        SecretField::add(&mut client.ui, group, "Phrase", "").unwrap();
        assert!(!client.typing_secret());
        assert_eq!(client.exposure(), Exposure::Protected);
    }

    /// Le champ retiré, le tampon le montre encore tant qu'il n'a pas été
    /// redessiné : budget épuisé ou aucun dessin, la fenêtre reste protégée.
    #[test]
    #[cfg_attr(miri, ignore = "police entière ; sur l'hôte")]
    fn a_buffer_that_showed_a_secret_stays_protected_until_redrawn() {
        use jaspe_ui::{Axis, Kind as Layout, Style};
        let look = Look::default();
        let size = Size::new(200, 100);
        let blank = || Surface::new(200, 100, jaspe_raster::Color::rgb(0, 0, 0)).unwrap();
        let bare = || {
            let style = Style::new(Layout::Stack(Axis::Vertical));
            let ui = Ui::new(crate::unlock::tests::fonts(), style).unwrap();
            UiClient::new(ui, Still)
        };
        let (mut client, mut buffer) = (bare(), blank());
        let root = client.ui.root();
        let field = SecretField::add(&mut client.ui, root, "Phrase", "").unwrap();
        client.event(ClientEvent::Resized(size), &mut buffer, look);
        client.ui.remove(field).unwrap();
        assert_eq!(client.exposure(), Exposure::Protected, "pas redessiné");
        STARVED.set(true);
        for event in [ClientEvent::Focused, ClientEvent::Resized(size)] {
            client.event(event, &mut buffer, look);
            assert_eq!(client.exposure(), Exposure::Protected, "budget épuisé");
        }
        STARVED.set(false);
        // Une image réussie efface tout l'ancien tampon, pas ses seuls dégâts.
        client.event(ClientEvent::Focused, &mut buffer, look);
        assert_eq!(client.exposure(), Exposure::Shareable);
        let mut never = blank();
        bare().event(ClientEvent::Resized(size), &mut never, look);
        let (seen, want) = (buffer.pixels(), never.pixels());
        assert!((0..100).all(|y| seen.pixel_row(y) == want.pixel_row(y)));
    }

    #[test]
    fn the_shared_clipboard_carries_text_between_clients() {
        let shared: Rc<RefCell<dyn Clipboard>> = Rc::new(RefCell::new(MemoryClipboard::default()));
        let (mut one, mut two) = (Shared(Rc::clone(&shared), false), Shared(shared, false));
        let mut out = vec![1u8, 2];
        assert!(two.read(&mut out, 64).is_err() && out.is_empty());
        one.write(b"pain");
        assert!(two.read(&mut out, 64).is_ok());
        assert_eq!(out, b"pain");
    }

    /// Ce qui ne va pas dans les textes `boxes` d'une fenêtre : deux qui se
    /// recouvrent, ou un coupé sur le côté. Un pixel de tolérance : le
    /// débordement qu'un widget rogne et l'arrondi des hauteurs.
    #[allow(clippy::arithmetic_side_effects)]
    pub(crate) fn defects(
        at: &str,
        boxes: &[(Rect, Rect)],
        failures: &mut std::collections::BTreeSet<String>,
    ) {
        for (i, (all, seen)) in boxes.iter().enumerate() {
            if !seen.is_empty() && (seen.x0() > all.x0() + 1 || seen.x1() < all.x1() - 1) {
                failures.insert(std::format!("{at} coupé {all:?} {seen:?}"));
            }
            for (_, other) in &boxes[i + 1..] {
                if seen.inset(1).intersects(&other.inset(1)) {
                    failures.insert(std::format!("{at} {seen:?} / {other:?}"));
                }
            }
        }
    }

    /// Dans toute application `jaspe-ui`, à toute taille d'écran (de
    /// 640 × 480 à 3840 × 2400, échelles 1 et 2), aucun texte n'en recouvre
    /// un autre ni n'est coupé sur les côtés. Le Moniteur, qui dessine
    /// lui-même, a son essai ; le Terminal est une grille.
    #[test]
    #[cfg_attr(miri, ignore = "des centaines de fenêtres entières ; sur l'hôte")]
    #[allow(clippy::arithmetic_side_effects)]
    fn no_text_of_any_application_overlaps_or_is_cut_at_any_screen_size() {
        use crate::fake::{MemoryFiles, SampleInventory};
        use jaspe_geom::Scale;
        use jaspe_raster::Color;
        let mut built_in = built_in();
        built_in.services.files = Some(Rc::new(RefCell::new(MemoryFiles::sample())));
        built_in.services.inventory = Some(Box::new(SampleInventory));
        built_in.services.files_note = Some(String::from(
            "Volume en mémoire : rien ne survit à l'arrêt.",
        ));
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
        let mut failures = std::collections::BTreeSet::new();
        let mut shown = 0usize;
        for app in 0..=UNPROTECTED {
            if app == TERMINAL || app == MONITOR {
                continue;
            }
            for (sw, sh) in screens {
                for wanted in [1u8, 2] {
                    // L'échelle que le bureau prendrait : jamais moins de
                    // 640 × 400 unités.
                    let k = jaspe_desktop::fit_scale(wanted, Size::new(sw, sh)).factor();
                    let Some(mut launched) = built_in.launch(app) else {
                        continue;
                    };
                    let max = Size::new(sw / u32::from(k) - 56, sh / u32::from(k) - 32);
                    let def = Size::new(
                        launched.size.width.min(max.width),
                        launched.size.height.min(max.height),
                    );
                    for size in [def, max] {
                        let mut buffer =
                            Surface::scaled(size, Scale::new(k).unwrap(), Color::rgb(0, 0, 0))
                                .unwrap();
                        // La fenêtre telle qu'elle s'ouvre, puis, au clavier,
                        // chaque rangée de sa barre latérale ou de sa liste.
                        let down = Input::KeyDown(jaspe_ui::Key::Down, jaspe_ui::Mods::NONE);
                        let tab = Input::KeyDown(jaspe_ui::Key::Tab, jaspe_ui::Mods::NONE);
                        let steps = [ClientEvent::Resized(size), ClientEvent::Input(tab)]
                            .into_iter()
                            .chain([ClientEvent::Input(down); 14]);
                        for (step, event) in steps.enumerate() {
                            launched.client.event(event, &mut buffer, Look::default());
                            let boxes = SEEN.take();
                            shown = shown.saturating_add(boxes.len());
                            let name = &launched.app;
                            let at = std::format!(
                                "{name} {}x{}x{k} pas {step}",
                                size.width,
                                size.height
                            );
                            defects(&at, &boxes, &mut failures);
                        }
                    }
                }
            }
        }
        assert!(shown > 1000, "les textes sont bien relevés : {shown}");
        assert!(
            failures.is_empty(),
            "{} défauts, dont : {:#?}",
            failures.len(),
            failures.iter().take(40).collect::<Vec<_>>()
        );
    }

    /// Chaque aide, aux trois niveaux, à toute taille d'écran et à la plus
    /// petite fenêtre : aucun texte n'en recouvre un autre ni n'est coupé.
    /// Elle suit le niveau, et Échap la ferme.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "des centaines de fenêtres entières ; sur l'hôte ; sous Miri, les essais de help.rs parcourent tous les textes"
    )]
    #[allow(clippy::arithmetic_side_effects)]
    fn every_help_window_fits_and_follows_the_level() {
        use jaspe_geom::Scale;
        use jaspe_raster::Color;
        let mut built_in = built_in();
        let mut failures = std::collections::BTreeSet::new();
        let look = Look::default();
        for app in (0..=UNPROTECTED).chain([help::JOURNAL, help::ECHO]) {
            let expected = (app <= MONITOR || app > UNPROTECTED) && app != ABOUT;
            assert_eq!(built_in.help(app, 0).is_some(), expected, "{app}");
            let Some(rank) = built_in.help(app, 0) else {
                assert!(built_in.launch(HELP + app).is_none());
                continue;
            };
            assert!(built_in.help(rank, 0).is_none() && built_in.single(rank));
            assert!(!built_in.system(rank));
            for (sw, sh, k) in [
                (640, 480, 1),
                (1280, 800, 2),
                (1280, 720, 1),
                (3840, 2400, 2),
            ] {
                built_in.follower.level.set(crate::guide::Level::Novice);
                let mut launched = built_in.launch(rank).unwrap();
                let max = Size::new(sw / k - 56, sh / k - 32);
                let def = Size::new(
                    launched.size.width.min(max.width),
                    launched.size.height.min(max.height),
                );
                for size in [def, max, launched.min] {
                    let scale = Scale::new(u8::try_from(k).unwrap()).unwrap();
                    let mut buffer = Surface::scaled(size, scale, Color::rgb(0, 0, 0)).unwrap();
                    let resized = ClientEvent::Resized(size);
                    launched.client.event(resized, &mut buffer, look);
                    let mut texts = Vec::new();
                    for level in [
                        crate::guide::Level::Intermediate,
                        crate::guide::Level::Expert,
                        crate::guide::Level::Novice,
                    ] {
                        built_in.follower.level.set(level);
                        assert!(!launched.client.poll(&mut buffer, look).is_empty());
                        let boxes = SEEN.take();
                        let at = std::format!("{app} {} {size:?} x{k}", level.name());
                        defects(&at, &boxes, &mut failures);
                        texts.push(boxes.len());
                    }
                    assert!(texts.iter().all(|n| *n > 3), "{texts:?}");
                }
                let mut buffer = Surface::new(def.width, def.height, Color::rgb(0, 0, 0)).unwrap();
                let escape = Input::KeyDown(jaspe_ui::Key::Escape, jaspe_ui::Mods::NONE);
                launched
                    .client
                    .event(ClientEvent::Input(escape), &mut buffer, look);
                assert_eq!(launched.client.request(), Some(ClientRequest::Close));
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    /// Sans programme à faire tourner, la fenêtre dit ce qu'elle est : le
    /// journal du système, et pas un terminal muet.
    #[test]
    #[cfg_attr(miri, ignore = "police entière ; sur l'hôte")]
    fn without_a_program_the_terminal_window_is_named_after_the_journal() {
        let mut built_in = built_in();
        built_in.services.journal =
            Some(Box::new(|| Box::new(crate::terminal::MemoryJournal::new())));
        let journal = built_in.launch(TERMINAL).unwrap();
        assert_eq!(journal.app, "Journal du système");
        built_in.services.journal = None;
        let echo = built_in.launch(TERMINAL).unwrap();
        assert_eq!(echo.app, "Terminal");
        // Chacune a son aide, qui ne promet aucune commande.
        for (window, title) in [(journal, "Journal du système"), (echo, "Session d'écho")] {
            let rank = built_in.help(TERMINAL, window.client.help_variant());
            let help = built_in.launch(rank.unwrap()).unwrap();
            assert_eq!((help.app.as_str(), help.title.as_str()), ("Aide", title));
        }
        // Avec un programme, l'aide du Terminal.
        built_in.spawn = Some(Rc::new(RefCell::new(Box::new(|| {
            Some(Box::new(EchoSession::new()) as Box<dyn TermSession>)
        }))));
        assert_eq!(built_in.launch(TERMINAL).unwrap().client.help_variant(), 0);
        // Aucun numéro ne mène ailleurs que dans les aides.
        for app in 0..=UNPROTECTED {
            for variant in 0..=u8::MAX {
                if let Some(rank) = built_in.help(app, variant) {
                    assert!(rank >= HELP && !is_system(rank), "{app}, {variant}");
                }
            }
        }
    }

    /// Verrouillé, le bureau ne rouvre que sur la phrase : ni un service qui
    /// n'a rien fait, ni un service qui revient. Revenu, il fait redemander la
    /// phrase, une fois.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, les essais de lock.rs et de vault.rs parcourent tout le verrou"
    )]
    fn nothing_but_the_phrase_reopens_the_desktop() {
        use crate::fake::{MemoryKeys, SAMPLE_RECOVERY};
        let keys = Rc::new(RefCell::new(MemoryKeys::unlocked("silex", SAMPLE_RECOVERY)));
        let mut desk = built_in();
        desk.services.keys = Some(keys.clone());
        assert_eq!(desk.volume_locked(true), Some(false));
        keys.borrow_mut()
            .refuse_lock(Some(crate::KeysError::Unavailable));
        assert_eq!(desk.lock(), Some(UNLOCK));
        for dead in [false, true, false] {
            keys.borrow_mut().set_dead(dead);
            assert_eq!(desk.volume_locked(true), Some(true));
            assert!(desk.closed());
        }
        // Muet alors que rien n'était demandé, puis revenu.
        let (keys, mut desk) = (keys, built_in());
        keys.borrow_mut().refuse_lock(None);
        keys.borrow_mut().set_dead(true);
        desk.services.keys = Some(keys.clone());
        assert_eq!(desk.volume_locked(true), Some(true));
        assert_eq!(desk.wanted(), None);
        keys.borrow_mut().set_dead(false);
        assert_eq!(desk.volume_locked(true), Some(true));
        assert_eq!((desk.wanted(), desk.wanted()), (Some(UNLOCK), None));
        let handle: Rc<RefCell<dyn Keys>> = keys;
        let call = crate::KeysCall::Unlock(b"silex");
        let job = crate::vault::Job::Phrase;
        let settled = desk
            .wake
            .vault
            .borrow_mut()
            .send(&handle, 1, job, call, None);
        assert!(settled.unwrap().unwrap().opened);
        assert_eq!(desk.volume_locked(true), Some(false));
        assert!(!desk.closed());
    }

    /// Un volume sans protection, ou sans service des clés, ne se verrouille
    /// pas : rien ne se ferme, et la fenêtre « Sécurité » le dit.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, vault::tests::a_volume_in_clear_is_not_locked_unless_it_is_being_protected parcourt le même refus"
    )]
    fn locking_an_unprotected_volume_closes_nothing_and_says_so() {
        for clear in [true, false] {
            let mut desk = built_in();
            if clear {
                desk.services.keys = Some(Rc::new(RefCell::new(crate::fake::MemoryKeys::clear())));
            }
            assert_eq!(desk.lock(), Some(UNPROTECTED));
            assert!(!desk.closed());
            assert_eq!(desk.launch(UNPROTECTED).unwrap().app, "Sécurité");
            assert_ne!(desk.volume_locked(true), Some(true));
        }
    }

    /// Bureau fermé : aucun programme ne se lance, même si le service dit
    /// encore le volume ouvert.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, les essais de lock.rs et de vault.rs parcourent tout le verrou"
    )]
    fn a_closed_desktop_starts_no_program() {
        use crate::fake::{MemoryKeys, SAMPLE_RECOVERY};
        let mut keys = MemoryKeys::unlocked("silex", SAMPLE_RECOVERY);
        keys.refuse_lock(Some(crate::KeysError::Denied));
        let started = Rc::new(Cell::new(0_u32));
        let mut desk = built_in();
        desk.services.keys = Some(Rc::new(RefCell::new(keys)));
        let count = Rc::clone(&started);
        let spawn: crate::SpawnProgram = Box::new(move || {
            count.set(count.get().saturating_add(1));
            None
        });
        desk.spawn = Some(Rc::new(RefCell::new(spawn)));
        assert!(desk.terminal().is_some());
        assert_eq!(started.get(), 1);
        assert_eq!(desk.lock(), Some(UNLOCK));
        assert!(desk.terminal().is_some());
        assert_eq!(started.get(), 1, "bureau fermé");
    }

    fn built_in() -> BuiltIn {
        let font = Font::parse(crate::FONT).unwrap();
        let (regular, strong) = (vec![font.with_weight(400)], vec![font.with_weight(600)]);
        let fonts: Fonts<'static, 'static> = Fonts {
            regular: Box::leak(regular.into_boxed_slice()),
            strong: Box::leak(strong.into_boxed_slice()),
        };
        let atlas = Atlas::parse(jaspe_iconpark::ATLAS).unwrap();
        let setup = Setup {
            screen: Size::new(800, 600),
            look: Look::default(),
            layout: jaspe_desktop::Layout::Fr,
            autostart: &[],
        };
        BuiltIn::new(Assets { fonts, atlas }, Services::default(), &setup)
    }

    /// Une surface du système plus petite que son contenu défile : ce qui prend
    /// le clavier est amené tout entier dans la fenêtre.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, keyboard_focus_reveals_the_widget (jaspe-ui) parcourt le même défilement"
    )]
    fn a_system_surface_scrolls_to_what_has_the_keyboard_on_a_tiny_screen() {
        use jaspe_ui::{Mods, NoClipboard};
        let tiny = Size::new(160, 58);
        let desk = built_in();
        let mut power = desk.system_ui().unwrap();
        power::PowerApp::open(&mut power, desk.wake.clone()).unwrap();
        let keys = crate::fake::MemoryKeys::locked("pierre à feu", crate::fake::SAMPLE_RECOVERY);
        let mut phrase = desk.system_ui().unwrap();
        UnlockApp::open(
            &mut phrase,
            Rc::new(RefCell::new(keys)),
            crate::keys::KeyState::Locked,
            desk.wake.clone(),
            None,
        )
        .unwrap();
        for ui in [&mut power, &mut phrase] {
            let mut seen = std::collections::BTreeSet::new();
            for _ in 0..8 {
                let mut work = ui.default_work();
                ui.frame(tiny, &mut work).unwrap();
                let tab = Input::KeyDown(jaspe_ui::Key::Tab, Mods::NONE);
                ui.dispatch(tab, &mut NoClipboard, &mut work).unwrap();
                ui.frame(tiny, &mut work).unwrap();
                let id = ui.focused().unwrap();
                let r = ui.rect(id).unwrap();
                assert!(r.y0() >= 0 && r.y1() <= 58, "{r:?}");
                seen.insert(std::format!("{id:?}"));
            }
            assert!(seen.len() >= 2, "{seen:?}");
        }
    }

    /// Verrouillé, « Fichiers » ne garde aucune copie des noms dans le magasin
    /// de textes de sa fenêtre : ni la liste, ni le fil d'Ariane, ni ce que le
    /// champ du nom ou la ligne d'état portaient (recherche dans toute la
    /// réserve, pas seulement les effacements vus).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, jaspe-ui (TextStore::set) et jaspe-widgets (List::set_model) parcourent l'effacement"
    )]
    fn the_explorer_leaves_no_name_in_its_text_store_when_locked() {
        use crate::explorer::Explorer;
        use crate::fake::MemoryFiles;
        let built_in = built_in();
        let mut ui = built_in.list_ui().unwrap();
        let files: Rc<RefCell<dyn Files>> = Rc::new(RefCell::new(MemoryFiles::sample()));
        let mut app = Explorer::open(
            &mut ui,
            files,
            None,
            (OpenSlot::default(), ClipSlot::default()),
            &built_in.assets.atlas,
        )
        .unwrap();
        let mut work = ui.default_work();
        ui.frame(crate::explorer::SIZE, &mut work).unwrap();
        // Dans le dossier « documents » : ses noms et le fil d'Ariane.
        ui.dispatch(
            Input::KeyDown(jaspe_ui::Key::Enter, jaspe_ui::Mods::NONE),
            &mut NoClipboard,
            &mut work,
        )
        .unwrap();
        for a in ui.drain_actions().collect::<Vec<_>>() {
            app.action(&mut ui, a);
        }
        ui.frame(crate::explorer::SIZE, &mut work).unwrap();
        assert!(
            ui.texts_mut().residue(b"courses.txt") >= 1,
            "le détecteur voit le nom montré"
        );
        assert!(app.volume_locked(&mut ui, true));
        ui.frame(crate::explorer::SIZE, &mut work).unwrap();
        for needle in ["courses.txt", "lettre.txt", "documents", "images"] {
            assert_eq!(ui.texts_mut().residue(needle.as_bytes()), 0, "{needle}");
        }
    }

    /// « Notes » verrouillé : les lignes du document, ce qui était tapé dans le
    /// champ et le titre ne restent dans aucun texte du magasin. Fermer puis
    /// « Annuler » ne recrée pas de champ de saisie.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, jaspe-ui (TextStore::set) et jaspe-widgets (List::set_model) parcourent l'effacement"
    )]
    fn notes_leaves_no_line_in_its_text_store_and_makes_no_field_when_locked() {
        use crate::fake::MemoryFiles;
        let built_in = built_in();
        let mut ui = built_in.list_ui().unwrap();
        let files: Rc<RefCell<dyn Files>> = Rc::new(RefCell::new(MemoryFiles::sample()));
        let mut app = Notes::open(&mut ui, Some(files), Some("documents/courses.txt")).unwrap();
        let mut work = ui.default_work();
        ui.frame(crate::notes::SIZE, &mut work).unwrap();
        // Une ligne tapée puis validée (document modifié), une autre tapée
        // dans le champ.
        for c in "pierre-de-silex".chars() {
            ui.dispatch(Input::Text(c), &mut NoClipboard, &mut work)
                .unwrap();
        }
        assert!(ui.texts_mut().residue(b"pierre-de-silex") >= 1);
        ui.dispatch(
            Input::KeyDown(jaspe_ui::Key::Enter, jaspe_ui::Mods::NONE),
            &mut NoClipboard,
            &mut work,
        )
        .unwrap();
        for a in ui.drain_actions().collect::<Vec<_>>() {
            app.action(&mut ui, a);
        }
        ui.frame(crate::notes::SIZE, &mut work).unwrap();
        for c in "brouillon-du-champ".chars() {
            ui.dispatch(Input::Text(c), &mut NoClipboard, &mut work)
                .unwrap();
        }
        // Un retour arrière laisse la fin effacée derrière la longueur : elle
        // n'y reste pas non plus.
        for _ in 0..8 {
            ui.dispatch(
                Input::KeyDown(jaspe_ui::Key::Backspace, jaspe_ui::Mods::NONE),
                &mut NoClipboard,
                &mut work,
            )
            .unwrap();
        }
        assert_eq!(ui.texts_mut().residue(b"du-champ"), 0, "fin du brouillon");
        assert!(app.volume_locked(&mut ui, true));
        ui.frame(crate::notes::SIZE, &mut work).unwrap();
        for needle in ["pierre-de-silex", "brouillon", "café", "courses"] {
            assert_eq!(ui.texts_mut().residue(needle.as_bytes()), 0, "{needle}");
        }
        // Fermer (la question), puis annuler : pas de champ recréé.
        let fields = |ui: &Ui<'static, 'static>| {
            ui.children(ui.root())
                .flat_map(|c| ui.children(c).collect::<Vec<_>>())
                .filter(|w| ui.get::<jaspe_widgets::TextField>(*w).is_some())
                .count()
        };
        assert!(!app.close(&mut ui), "un texte modifié pose la question");
        app.cancel(&mut ui);
        ui.frame(crate::notes::SIZE, &mut work).unwrap();
        assert_eq!(fields(&ui), 0, "aucune frappe ne peut entrer verrouillé");
    }

    /// À la taille qu'elle demande, chaque application montre tout son
    /// contenu — aucun widget ne sort de la fenêtre, aucune ligne
    /// d'« À propos » n'est repliée.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "police entière ; sur l'hôte ; sous Miri, les tests de jaspe-ui et de jaspe-widgets mettent en page les mêmes widgets"
    )]
    fn each_application_shows_all_its_content_at_its_own_size() {
        let built_in = built_in();
        let mut notes = built_in.list_ui().unwrap();
        Notes::open(&mut notes, None, None).unwrap();
        for (app, lines) in [(NOTES, None), (ABOUT, Some(20))] {
            let (mut ui, size) = match app {
                NOTES => (
                    core::mem::replace(&mut notes, built_in.list_ui().unwrap()),
                    notes::SIZE,
                ),
                _ => (built_in.about_ui().unwrap(), ABOUT_SIZE),
            };
            let mut work = ui.default_work();
            ui.frame(size, &mut work).unwrap();
            let whole = Rect::from_origin_size(Point::ORIGIN, size);
            let children: Vec<WidgetId> = ui.children(ui.root()).collect();
            assert!(children.len() >= 3);
            for (i, child) in children.iter().enumerate() {
                let rect = ui.rect(*child).unwrap();
                assert!(whole.contains_rect(&rect), "{rect:?} hors de {whole:?}");
                // Sous le titre, chaque phrase tient sur une ligne.
                if let (Some(line), true) = (lines, i > 0) {
                    assert_eq!(rect.height(), line, "ligne {i} repliée");
                }
            }
        }
    }
}
