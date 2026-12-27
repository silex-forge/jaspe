//! La session du bureau : ce qui relie les pilotes (événements bruts,
//! écran), le bureau ([`Desktop`]) et les applications.
//!
//! Trois traits bornent le bureau, et ce sont les seuls points à brancher :
//!
//! - [`Platform`] — les pilotes : une file d'événements ([`DeviceEvent`]),
//!   un écran ([`Screen`]), une attente ;
//! - [`Shell`] — qui lance les applications ;
//! - [`Client`] — une application, vue du bureau : elle reçoit ses
//!   événements et dessine dans le tampon de sa fenêtre.
//!
//! Tant que le protocole d'affichage de Silex n'existe pas, les
//! applications sont des [`Client`] du même processus ; le protocole
//! fournira un `Client` qui parle à un autre processus par la mémoire
//! partagée, sans rien changer ici.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use jaspe_geom::{Point, Rect, Scale, Size};
use jaspe_gpu::engine::{Engine, Residue};
use jaspe_gpu::{Card, Output, Switch};
use jaspe_icons::{Atlas, IconId};
use jaspe_raster::{CanvasError, Pixels, Surface};
use jaspe_theme::{Scheme, Theme};
use jaspe_ui::Fonts;
use jaspe_widgets::AppList;

use crate::accel::{Accel, Painter};
use crate::desktop::{
    Desktop, DesktopError, DesktopEvent, DesktopTexts, Exposure, Look, RenderStats, Screen,
    WindowSpec, fit_scale,
};
use crate::exit::Exit;
use crate::input::{DeviceEvent, Devices, Layout};
use crate::seat::{ClientEvent, Mode, RawInput};
use crate::stack::WindowId;

/// Tours au plus pour vider les conséquences d'un événement.
const MAX_ROUNDS: usize = 8;

/// Ce que des terminaux gardent en mémoire, lignes de dessin comprises.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// Fenêtres comptées.
    pub terminals: usize,
    /// Lignes : écrans, historique, dernière image.
    pub lines: usize,
    /// Cellules de ces lignes.
    pub cells: usize,
    /// Celles qui portent des caractères combinants.
    pub marked: usize,
    /// Octets de ces combinants, à leur longueur réelle.
    pub mark_bytes: usize,
    /// Octets des tampons : cellules et textes de combinants, à leur
    /// capacité. Ni la table qui les range, ni ce que l'allocateur ajoute.
    pub bytes: usize,
}

impl Held {
    fn add(&mut self, other: &Self) {
        for (mine, more) in [
            (&mut self.terminals, other.terminals),
            (&mut self.lines, other.lines),
            (&mut self.cells, other.cells),
            (&mut self.marked, other.marked),
            (&mut self.mark_bytes, other.mark_bytes),
            (&mut self.bytes, other.bytes),
        ] {
            *mine = mine.saturating_add(more);
        }
    }
}

/// Une application, vue du bureau.
pub trait Client {
    /// Reçoit un événement de sa fenêtre et dessine dans `buffer`, le
    /// tampon de sa zone cliente (à sa taille courante, origine en haut à
    /// gauche). Rend la zone redessinée ([`Rect::EMPTY`] : rien).
    ///
    /// Tout se compte en unités de l'interface : la taille de `Resized`,
    /// le pointeur, la zone rendue. Le tampon, lui, porte l'échelle du
    /// bureau ([`Surface::scale`]) : il a `taille × échelle` pixels, et son
    /// canevas ([`Surface::canvas`]) multiplie formes, textes et icônes.
    /// Une application qui dessine par `jaspe-ui` n'a rien à faire, sinon
    /// mettre en page à [`Surface::logical_size`].
    ///
    /// Le premier événement est toujours [`ClientEvent::Resized`] ; à
    /// chaque `Resized` le tampon est neuf (rempli de `surface`) et
    /// l'application le redessine en entier.
    fn event(&mut self, event: ClientEvent, buffer: &mut Surface, look: Look) -> Rect;

    /// Tour du bureau sans événement pour cette fenêtre : une application
    /// qui vit dans un autre processus ([`crate::RemoteClient`]) y sert ce
    /// qu'elle a demandé depuis le dernier tour et rend la zone à montrer.
    /// Appelé par [`Session::poll`] ; par défaut : rien.
    fn poll(&mut self, _buffer: &mut Surface, _look: Look) -> Rect {
        Rect::EMPTY
    }

    /// Ce que l'application demande au bureau, lu après chaque événement
    /// qu'elle a reçu ; rien par défaut.
    /// relue jusqu'à `None`, quatre fois au plus par événement.
    fn request(&mut self) -> Option<ClientRequest> {
        None
    }

    /// Le volume des fichiers vient de se verrouiller (`locked`) ou de
    /// s'ouvrir : une application qui montre des fichiers ou leur contenu
    /// les retire de l'écran et de sa mémoire (ou les relit), redessine
    /// son tampon et rend la zone redessinée. Idempotent. Par défaut : rien
    /// (l'application ne montre rien du volume).
    ///
    /// Ne doit ni bloquer ni poser de question : le verrouillage n'attend
    /// personne. Un [`ClientRequest::Close`] demandé ici ferme la fenêtre
    /// dans le même tour, son tampon effacé.
    fn volume_locked(&mut self, _locked: bool, _buffer: &mut Surface, _look: Look) -> Rect {
        Rect::EMPTY
    }

    /// L'application montre-t-elle des fichiers ou leur contenu ? Si oui, le
    /// bureau, au verrouillage, remet le titre de sa fenêtre à son nom
    /// (un titre de document est un contenu du volume), efface les aperçus
    /// du sélecteur et ce qu'elle a copié dans le presse-papiers. Par
    /// défaut : non.
    fn shows_volume(&self) -> bool {
        false
    }

    /// Ce que l'application garde d'un terminal, compté maintenant ; `marks`
    /// reçoit les caractères combinants de chaque cellule qui en porte, et
    /// rien d'autre du texte. Par défaut : `None`, ce n'est pas un terminal.
    fn held(&self, _marks: &mut dyn FnMut(&str)) -> Option<Held> {
        None
    }

    /// Laquelle des aides de son application convient à ce que la fenêtre
    /// montre : un terminal sans programme n'a pas de commandes. Un numéro
    /// qui n'a de sens que pour [`Shell::help`], jamais un rang : une
    /// application ne choisit pas ce que le bureau lance. Par défaut : 0,
    /// l'aide ordinaire.
    fn help_variant(&self) -> u8 {
        0
    }

    /// Un secret se tape-t-il (phrase d'un réseau, d'un volume) ? Si oui, et
    /// tant que la fenêtre a le clavier, ni le « ? » d'aucune fenêtre ni
    /// Silex + H n'ouvrent d'aide, qui prendrait le clavier : la suite de la
    /// phrase se taperait ailleurs, en clair. Par défaut : non.
    fn typing_secret(&self) -> bool {
        false
    }

    /// Les pixels de la fenêtre peuvent-ils être copiés chez le moteur de
    /// rendu ? Sans valeur par défaut : chaque application choisit.
    /// [`Exposure::Protected`] dès qu'un secret y est, ou peut y être, montré,
    /// saisi ou masqué, qu'elle ait le clavier ou non ; tant que c'est vrai
    /// d'une fenêtre, rien du bureau n'est confié. Demandé après chaque appel
    /// qui prête le tampon : la réponse parle de ce que le tampon montre
    /// maintenant.
    fn exposure(&self) -> Exposure;

    /// Le bureau peut-il fermer la fenêtre ? Lu juste après
    /// [`ClientEvent::CloseRequested`]. `false` la retient — un document
    /// non enregistré, une question posée — : la fenêtre reste, et
    /// l'application la fermera elle-même par [`ClientRequest::Close`].
    /// Le bouton d'arrêt pose la même question à toutes les fenêtres ; là,
    /// accepter ne ferme rien (la machine s'arrête), et un seul refus
    /// retient l'arrêt. Par défaut : oui.
    ///
    /// Une application qui ne répond plus n'est pas consultée par ce
    /// chemin-là : la tuer est l'affaire du système, pas de ce trait.
    fn may_close(&mut self) -> bool {
        true
    }
}

/// Demande d'une application au bureau.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientRequest {
    /// Lancer l'application de ce rang du lanceur, comme l'utilisateur le
    /// ferait : sa fenêtre s'ouvre devant, ou revient si elle est à
    /// instance unique.
    Launch(usize),
    /// Fermer sa propre fenêtre.
    Close,
    /// Changer le titre de son document dans la barre de titre (vide : le
    /// nom de l'application seul).
    Title(String),
    /// Éteindre : demandé par la confirmation d'arrêt, que le bureau
    /// n'honore que d'une **surface du système** ([`Shell::system`]) ; une
    /// application ordinaire qui le demande n'est pas écoutée.
    PowerOff,
    /// `true` : verrouiller maintenant, comme Silex + L ([`Shell::lock`]) ;
    /// `false` : le volume s'est ouvert, ce que [`Shell::closed`] peut
    /// démentir. Le bureau le dit à toutes les applications
    /// ([`Client::volume_locked`]). N'est honorée que d'une **surface du
    /// système**, comme `PowerOff` ([`Shell::may_lock`]).
    VolumeLocked(bool),
}

/// Demandes lues après un événement, au plus.
const MAX_ASKED: usize = 4;

/// Une application lancée : sa fenêtre et elle.
pub struct Launched {
    /// Nom vérifié de l'application (du manifeste).
    pub app: String,
    /// Titre du document (vide : le nom seul).
    pub title: String,
    /// Icône de l'application.
    pub icon: Option<IconId>,
    /// Taille voulue de la zone cliente.
    pub size: Size,
    /// Plus petite zone cliente acceptée.
    pub min: Size,
    /// L'application.
    pub client: Box<dyn Client>,
}

/// Un réglage du bureau à appliquer tout de suite, sans redémarrage : ce
/// que le magasin de réglages a changé, dit par le [`Shell`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preference {
    /// Thème clair ou sombre.
    Theme(Theme),
    /// Schéma de couleurs (l'accent).
    Scheme(Scheme),
    /// Échelle de l'interface ; `None` : déduite de l'écran. Ramenée à la
    /// plus grande que l'écran permet ([`fit_scale`]).
    Scale(Option<Scale>),
    /// Disposition du clavier.
    Layout(Layout),
    /// L'heure dans le panneau.
    Clock(bool),
    /// La touche Silex seule ouvre le lanceur (le bouton-logo, toujours).
    LauncherKey(bool),
    /// Vitesse du pointeur ([`Mouse::speed`]).
    PointerSpeed(u16),
    /// Accélération du pointeur ([`Mouse::acceleration`]).
    PointerAcceleration(bool),
    /// Défilement naturel ([`Mouse::natural`]).
    NaturalScroll(bool),
    /// Lignes par cran de molette ([`Mouse::lines`]).
    ScrollLines(u8),
    /// Boutons échangés, pour la main gauche ([`Mouse::left_handed`]).
    LeftHanded(bool),
    /// Rendu par la carte graphique, si la machine a un moteur.
    Accelerated(bool),
}

/// Préférences lues au plus par tour.
const MAX_PREFERENCES: usize = 16;

/// Qui lance les applications (Géode, à terme).
pub trait Shell {
    /// Lance l'application de rang `app` dans la liste donnée au lanceur.
    /// `None` : lancement refusé ou impossible, rien ne s'ouvre.
    fn launch(&mut self, app: usize) -> Option<Launched>;

    /// L'application de rang `app` se déclare **à instance unique** (dans
    /// son manifeste, à terme) : tant qu'une fenêtre qu'elle a ouverte par
    /// le bureau existe, la relancer ramène cette fenêtre devant au lieu
    /// d'appeler [`Shell::launch`]. Par défaut : non, chaque lancement
    /// ouvre une fenêtre.
    fn single(&self, _app: usize) -> bool {
        false
    }

    /// L'application de rang `app` est une **surface du système** : le
    /// compositeur la signe (cadre `cadre_systeme`, au centre, sans
    /// réduire ni agrandir). Le [`Shell`] est le seul à le décider : une
    /// application ne peut pas s'en donner l'air. Par défaut : non.
    fn system(&self, _app: usize) -> bool {
        false
    }

    /// L'application de rang `from` (`None` : inconnue) peut-elle demander
    /// le lancement de `app` (une [`ClientRequest::Launch`]) ? Par défaut,
    /// une surface du système ne se lance que depuis une autre surface du
    /// système : une application ordinaire ne peut pas faire surgir la
    /// demande de phrase quand elle veut. Un shell qui nomme une exception
    /// (Réglages ouvre « Sécurité ») la déclare ici.
    fn may_launch(&self, from: Option<usize>, app: usize) -> bool {
        !self.system(app) || from.is_some_and(|f| self.system(f))
    }

    /// Rang de l'application qui **confirme l'arrêt** : le bouton
    /// d'alimentation l'ouvre au lieu d'éteindre d'un clic, et elle seule
    /// (une surface du système) peut ensuite demander
    /// [`ClientRequest::PowerOff`]. Par défaut : pas de confirmation, le
    /// bouton éteint (après avoir consulté les fenêtres).
    fn power_dialog(&self) -> Option<usize> {
        None
    }

    /// Rang de l'application qui montre **l'aide** de celle de rang `app` :
    /// ses fenêtres portent alors un « ? » dans leur barre de titre, qui la
    /// lance (comme Silex + H). `variant` : ce que la fenêtre dit d'elle
    /// ([`Client::help_variant`]) ; un numéro inconnu vaut l'aide ordinaire.
    /// Une surface du système n'est jamais une aide : la session la refuse.
    /// Par défaut : pas d'aide.
    fn help(&self, _app: usize, _variant: u8) -> Option<usize> {
        None
    }

    /// L'application de rang `app` est-elle une **aide** ? Une aide ne prend
    /// pas le clavier pendant qu'un secret se tape ni devant une surface du
    /// système, d'où que vienne la demande : bouton « ? », raccourci,
    /// lanceur, [`ClientRequest::Launch`] ou [`Session::launch`]. Par
    /// défaut : non (celle que [`Shell::help`] donne est gardée de toute
    /// façon).
    fn is_help(&self, _app: usize) -> bool {
        false
    }

    /// L'application de rang `from` (`None` : inconnue) peut-elle dire que
    /// le volume se **ferme** ([`ClientRequest::VolumeLocked`]`(true)`) ? Par
    /// défaut, une surface du système seulement ; dire qu'il s'ouvre leur
    /// reste réservé.
    fn may_lock(&self, from: Option<usize>) -> bool {
        from.is_some_and(|f| self.system(f))
    }

    /// Un bouton du pointeur est pressé à l'instant `now` (horloge monotone,
    /// en millisecondes), dit avant que l'appui n'atteigne une fenêtre. Par
    /// défaut : rien.
    fn pressed(&mut self, _now: u64) {}

    /// Taille de l'écran en pixels, à la création de la session et à chaque
    /// changement. Par défaut : rien.
    fn screen(&mut self, _pixels: Size) {}

    /// Où en est le moteur de rendu ([`Platform::engine`]) ; dit quand cela
    /// change, pour que l'utilisateur le sache. Par défaut : rien.
    fn engine(&mut self, _state: EngineState) {}

    /// L'échelle demandée ne tient pas en mémoire : le bureau a gardé celle
    /// d'avant. Dit au tour même, avant que les applications ne le relèvent.
    /// Par défaut : rien.
    fn scale_refused(&mut self) {}

    /// Les réglages du bureau changés depuis la dernière lecture, dans
    /// l'ordre : lus à la création de la session (avant les applications
    /// du démarrage) puis à chaque [`Session::poll`]. Par défaut : aucun.
    fn preferences(&mut self, _out: &mut Vec<Preference>) {}

    /// Le volume est-il fermé, vu du poste ? `None` : il n'en sait rien.
    /// Demandé à chaque tour ; un état inchangé n'est pas redit aux
    /// applications. `urgent` : le bureau veut un relevé tout de suite (avant
    /// d'ouvrir une fenêtre), sans attendre le prochain relevé périodique.
    /// L'avis aux vues ne dépend d'aucune fenêtre. Par défaut : jamais.
    fn volume_locked(&mut self, _urgent: bool) -> Option<bool> {
        None
    }

    /// Verrouiller **maintenant** : Silex + L, une application qui en a le
    /// droit ([`Shell::may_lock`]), ou l'hôte ([`Session::volume_locked`]).
    /// Au retour, [`Shell::closed`] dit si le poste tient le volume pour
    /// fermé. Rend l'application à ouvrir ensuite : la demande de phrase,
    /// ou, le poste restant ouvert, celle qui dit que rien n'est protégé.
    /// Ne doit pas attendre. Par défaut : rien à verrouiller.
    fn lock(&mut self) -> Option<usize> {
        None
    }

    /// Le poste tient-il le volume pour fermé ? Tant que c'est vrai, **rien**
    /// ne rouvre les vues, d'où que vienne la demande. Par défaut : non.
    fn closed(&self) -> bool {
        false
    }

    /// L'application à montrer quand `app` est demandée : une autre, si elle
    /// montre ce que l'utilisateur doit lire d'abord. Par défaut : `app`.
    fn instead(&mut self, app: usize) -> usize {
        app
    }

    /// Une application que le poste veut ouvrir de lui-même : une issue que
    /// l'utilisateur doit lire. Lu une fois par tour. Par défaut : aucune.
    fn wanted(&mut self) -> Option<usize> {
        None
    }

    /// Le bureau vient de dire `locked` à ses applications
    /// ([`Session::volume_locked`], quelle qu'en soit l'origine) : le poste
    /// efface ce qui est à lui (un presse-papiers rempli depuis le volume).
    /// Par défaut : rien.
    fn volume_notice(&mut self, _locked: bool) {}

    /// L'heure monotone (ms), donnée à chaque tour du bureau : les
    /// applications qui suivent le temps (un moniteur) la lisent par là,
    /// puisqu'un client n'a pas d'horloge. Rend l'échéance (même horloge)
    /// à laquelle le bureau doit se réveiller pour elles, ou `None`.
    /// Par défaut : rien à suivre.
    fn tick(&mut self, _now: u64) -> Option<u64> {
        None
    }
}

/// Les pilotes, vus du bureau.
pub trait Platform {
    /// Prochain événement d'un périphérique d'entrée, sans attendre.
    fn next_event(&mut self) -> Option<DeviceEvent>;
    /// L'écran. Sa taille ([`Screen::size`]) est relue à chaque tour de
    /// [`Session::run`] : si elle change, le bureau la prend
    /// ([`Session::resize`]) avant de dessiner.
    fn screen(&mut self) -> &mut dyn Screen;
    /// L'heure, lue une fois par tour de la boucle.
    fn time(&mut self) -> Time;
    /// La plateforme envoie-t-elle un relâchement pour chaque touche
    /// relâchée ? Un second appui sans relâchement est alors la répétition
    /// d'une touche tenue, et le bureau répète lui-même les autres. Par
    /// défaut : non, ce n'est pas déclaré, et le bureau ne répète rien.
    fn sends_releases(&self) -> bool {
        false
    }
    /// Attend le prochain événement (le bureau n'a plus rien à faire), au
    /// plus tard jusqu'à l'instant `deadline` de l'horloge monotone
    /// ([`Time::now`]) ; `None` : sans limite. Revenir à l'échéance sans
    /// événement est normal, revenir plus tôt aussi.
    /// `false` : les pilotes s'arrêtent, [`Session::run`] rend la main.
    fn wait(&mut self, deadline: Option<u64>) -> bool;
    /// Le bureau demande quelque chose au système. La boucle continue :
    /// à la plateforme d'obéir (et de faire rendre `false` à `wait` si la
    /// machine s'arrête), de demander confirmation ou de refuser.
    fn request(&mut self, request: Request);
    /// La carte graphique, s'il y a un pilote à qui la demander ; par
    /// défaut aucune. Avec une carte, [`Session::run`] lui demande à
    /// chaque battement ([`HEARTBEAT_MS`]) ce qu'elle offre, compose dans
    /// son image dès qu'elle en prête une (le curseur devient matériel),
    /// et revient à [`Platform::screen`] quand elle se tait.
    fn card(&mut self) -> Option<&mut dyn Card> {
        None
    }
    /// Le moteur de rendu accéléré, s'il y en a un ; par défaut aucun. Il ne
    /// sert qu'avec une [`Platform::card`] qui a un curseur matériel et sait
    /// montrer ses images ([`Card::show_blob`]). Pour que le noir laissé par
    /// un moteur mort soit bref, [`Platform::wait`] peut rendre la main dès
    /// qu'il l'apprend.
    fn engine(&mut self) -> Option<&mut dyn Engine> {
        None
    }
    /// Ce qui arrive au moteur de rendu, pour le journal ; à
    /// [`EngineNews::Condemned`], la plateforme devrait aussi le tuer. Par
    /// défaut : rien.
    fn engine_news(&mut self, _news: EngineNews) {}
}

/// Battement de la carte graphique, en millisecondes : le bureau
/// redemande au pilote ce qu'il offre (définition changée, pilote relancé,
/// carte revenue).
pub const HEARTBEAT_MS: u64 = 250;

/// Plus grande image de carte graphique que le bureau prend : un écran
/// 4K ; au-delà, il reste sur [`Platform::screen`].
pub const MAX_CARD: Size = Size::new(3840, 2160);

/// L'écran du tour : l'image de la carte si elle est tenue, sinon celui de
/// la plateforme.
struct Shown<'a> {
    output: &'a mut Output,
    platform: &'a mut dyn Platform,
    size: Size,
}

impl Screen for Shown<'_> {
    fn size(&self) -> Size {
        self.size
    }

    fn present(&mut self, frame: &Pixels<'_>, rects: &[Rect]) {
        // La carte ne présente qu'à la fin du tour, toutes les zones d'un
        // coup ([`Output::finish`]).
        if let Some(card) = self.platform.card()
            && rects.iter().all(|r| self.output.write(card, frame, *r))
        {
            return;
        }
        self.platform.screen().present(frame, rects);
    }
}

/// Ce que le bureau demande au système.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Arrêter la machine (bouton d'arrêt du panneau).
    PowerOff,
}

/// Demandes gardées au plus entre deux lectures.
const MAX_REQUESTS: usize = 16;

/// L'heure, vue des pilotes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Time {
    /// Horloge monotone, en millisecondes depuis une origine quelconque.
    pub now: u64,
    /// Heure locale, en secondes depuis minuit ; `None` : inconnue (pas
    /// d'horloge murale), le panneau ne montre alors pas l'heure.
    pub day: Option<u32>,
}

/// Secondes d'une journée.
const DAY: u32 = 86_400;

/// Réglages d'une session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    /// Taille de l'écran, en pixels.
    pub screen: Size,
    /// Apparence, échelle de l'interface comprise ([`Look::scale`]).
    pub look: Look,
    /// Disposition du clavier.
    pub layout: Layout,
    /// Applications ouvertes au démarrage, par leur rang dans la liste du
    /// lanceur, dans l'ordre : la dernière est devant. Un rang inconnu ou
    /// un lancement refusé n'ouvre rien.
    pub autostart: &'static [usize],
}

/// La session du bureau.
pub struct Session<'f, 'a> {
    desktop: Desktop<'f, 'a>,
    devices: Devices,
    /// À qui allaient les touches au dernier relevé
    /// ([`Session::hand_over`]) : le mode du poste et la fenêtre au clavier.
    typing: (Mode, Option<WindowId>),
    shell: Box<dyn Shell>,
    /// Fenêtres des applications, avec le rang de celles que le bureau a
    /// lancées lui-même (lanceur, démarrage, [`Session::launch`]).
    clients: Vec<(WindowId, Option<usize>, Box<dyn Client>)>,
    /// Demandes au système, pas encore lues.
    requests: Vec<Request>,
    /// Lancements demandés par les applications, pas encore faits.
    asked: Vec<usize>,
    /// L'arrêt confirmé par une surface du système, à traiter au prochain tour.
    powering: bool,
    /// Le volume verrouillé (ou ouvert) que dit une surface du système, à
    /// dire aux applications au prochain tour.
    locking: Option<bool>,
    /// Le volume est fermé : les fenêtres ouvertes ensuite le savent.
    locked: bool,
    /// Fenêtres que leur application demande à fermer.
    closing: Vec<WindowId>,
    /// L'heure est-elle montrée dans le panneau ?
    clock_shown: bool,
    /// L'échelle que les réglages demandent, avant d'être ramenée à ce que
    /// l'écran permet ; `None` : déduite de l'écran, ou choisie par la
    /// plateforme.
    wanted: Option<Scale>,
    /// Le panneau dit « mémoire pleine » jusqu'à cette heure.
    short_until: Option<u64>,
    /// Le rendu accéléré : son droit survit à [`Session::run`].
    accel: Accel,
    /// Ce que le poste sait de lui ([`Shell::engine`]).
    told: EngineState,
}

/// À qui est une fenêtre, dit au moteur de rendu : le rang de son
/// application. Ni 0 (le système), ni le dernier (le bureau).
fn owner(clients: &[(WindowId, Option<usize>, Box<dyn Client>)], window: WindowId) -> u32 {
    let rank = clients.iter().find(|c| c.0 == window).and_then(|c| c.1);
    rank.and_then(|r| u32::try_from(r).ok())
        .map_or(u32::MAX.saturating_sub(1), |r| {
            r.saturating_add(1).min(u32::MAX.saturating_sub(2))
        })
}

/// Pourquoi le moteur de rendu a été laissé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineFault {
    /// Mort, un appel a échoué, ou son offre a fini.
    Unreachable,
    /// Pas de réponse, ou pas d'image, à l'échéance.
    Late,
    /// Il a refusé une demande, ou le pilote a refusé son image.
    Refused,
    /// Il n'a plus de séance.
    NoSession,
    /// Sa carte est en faute : la séance est finie, et voici ce qui reste.
    Device(Residue),
    /// Une réponse impossible, ou hors de ses bornes.
    Lied,
    /// Pas d'accélération sur cette machine, ou une mémoire de transfert que
    /// le protocole ne permet pas.
    Unsupported,
    /// Une mémoire du moteur projetée chez le bureau, dont le retrait n'est pas
    /// confirmé : plus rien n'y est peint, mais elle est peut-être encore là.
    Held,
}

/// Ce qui arrive au moteur de rendu ([`Platform::engine_news`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineNews {
    /// Le processeur a repris l'écran.
    Failed(EngineFault),
    /// Trop d'échecs : plus d'essai avant que le réglage soit coupé puis
    /// remis.
    GivenUp,
    /// Un doute sur ce que le moteur garde du bureau : plus rien ne lui est
    /// confié avant le prochain démarrage du bureau. Pourquoi.
    Condemned(EngineFault),
    /// Une peinture dans la mémoire du moteur n'a pas eu lieu (reprise, ou le
    /// noyau n'y veille plus) : les fenêtres se copient, jusqu'à la prochaine
    /// séance.
    Unshared,
}

/// Où en est le moteur de rendu ([`Shell::engine`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EngineState {
    /// La machine n'en a pas.
    #[default]
    Absent,
    /// Il est là, sans faute connue.
    Ready,
    /// Il a fait défaut ; un autre essai viendra.
    Faulty,
    /// Il a trop fait défaut.
    GivenUp,
    /// Le dernier essai n'a pas pu ouvrir de séance : la carte a refusé, et le
    /// protocole ne dit pas pourquoi.
    Unopened,
    /// Un doute sur ce qu'il garde : arrêté pour la vie de la session.
    Condemned,
}

/// Durée (ms) de « mémoire pleine » dans le panneau.
const SHORT_MS: u64 = 10_000;

impl core::fmt::Debug for Session<'_, '_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Session")
            .field("desktop", &self.desktop)
            .field("clients", &self.clients.len())
            .finish_non_exhaustive()
    }
}

impl<'f, 'a> Session<'f, 'a> {
    /// Session d'un bureau : lanceur sur `apps`, lancements confiés à
    /// `shell`, pointeur au milieu de l'écran, applications de
    /// [`Setup::autostart`] ouvertes.
    ///
    /// # Errors
    /// Celles de [`Desktop::new`] et de [`Session::launch`].
    pub fn new(
        fonts: Fonts<'f, 'a>,
        atlas: Atlas<'a>,
        setup: Setup,
        apps: Box<dyn AppList>,
        shell: Box<dyn Shell>,
        texts: &DesktopTexts<'_>,
    ) -> Result<Self, DesktopError> {
        let mut desktop = Desktop::new(fonts, atlas, setup.screen, setup.look, apps, texts)?;
        // Le pointeur vit en unités de l'interface, comme le bureau.
        let devices = Devices::new(desktop.screen(), setup.layout);
        desktop.set_cursor(true);
        desktop.handle(RawInput::PointerMove(devices.pointer()))?;
        let mut session = Self {
            desktop,
            devices,
            typing: (Mode::Normal, None),
            shell,
            clients: Vec::new(),
            requests: Vec::new(),
            asked: Vec::new(),
            powering: false,
            locking: None,
            locked: false,
            closing: Vec::new(),
            clock_shown: true,
            wanted: None,
            short_until: None,
            accel: Accel::new(),
            told: EngineState::default(),
        };
        session.shell.screen(session.desktop.device());
        // Les réglages d'abord : les fenêtres du démarrage naissent sous
        // la bonne apparence.
        session.preferences()?;
        for app in setup.autostart {
            session.launch(*app)?;
        }
        Ok(session)
    }

    /// Lance l'application de rang `app` dans la liste du lanceur, comme
    /// si l'utilisateur l'y avait choisie : sa fenêtre passe devant, le
    /// lanceur ou le sélecteur ouvert se ferme. `None` : lancement refusé
    /// par le [`Shell`], trop de fenêtres, plus assez de mémoire (le panneau
    /// le dit) ou aide pendant la saisie d'un secret : rien ne s'ouvre.
    ///
    /// Une application à instance unique ([`Shell::single`]) déjà ouverte
    /// n'est pas relancée : sa fenêtre revient devant, reparaît si elle
    /// était réduite, reprend le clavier, et c'est elle qui est rendue.
    ///
    /// # Errors
    /// Celles de [`Session::open`], sauf
    /// [`DesktopError::TooManyWindows`] et le manque de mémoire.
    pub fn launch(&mut self, app: usize) -> Result<Option<WindowId>, DesktopError> {
        let opened = self.bring(app, false, true);
        self.dispatch()?;
        opened
    }

    /// Fenêtre de l'application de rang `app` si elle est à instance
    /// unique et déjà ouverte.
    fn running(&self, app: usize) -> Option<WindowId> {
        if !self.shell.single(app) {
            return None;
        }
        self.clients.iter().find(|c| c.1 == Some(app)).map(|c| c.0)
    }

    /// Ce que les terminaux ouverts gardent ensemble ([`Client::held`]).
    /// Parcourt toutes leurs lignes : pour un essai ou un diagnostic, pas à
    /// chaque tour.
    pub fn held(&self, marks: &mut dyn FnMut(&str)) -> Held {
        let mut all = Held::default();
        for (_, _, client) in &self.clients {
            if let Some(one) = client.held(marks) {
                all.add(&one);
            }
        }
        all
    }

    /// Titre de la fenêtre `window` (barre de titre et sélecteur).
    #[must_use]
    pub fn title(&self, window: WindowId) -> Option<&str> {
        self.desktop.title(window)
    }

    /// Heure montrée par le panneau (heures, minutes).
    #[must_use]
    pub const fn clock(&self) -> Option<(u8, u8)> {
        self.desktop.clock()
    }

    /// Vide les demandes du bureau au système ([`Session::run`] les donne
    /// à [`Platform::request`]).
    pub fn take_requests(&mut self) -> impl Iterator<Item = Request> + '_ {
        self.requests.drain(..)
    }

    /// Le temps a passé : répète la touche tenue si son heure est venue,
    /// met l'horloge à l'heure et rend l'échéance du bureau — l'instant
    /// monotone de la prochaine répétition ou du prochain changement de
    /// minute, le plus proche —, à donner à [`Platform::wait`]. `None` :
    /// aucune échéance.
    ///
    /// # Errors
    /// Celles de [`Desktop::set_clock`].
    pub fn tick(&mut self, time: Time) -> Result<Option<u64>, DesktopError> {
        self.hand_over();
        // Une touche tenue répète (si le clavier ne le fait pas lui-même).
        for input in self.devices.tick(time.now) {
            self.desktop.handle(input)?;
        }
        self.dispatch()?;
        let wake = self.shell.tick(time.now);
        let short = self.follow_memory(time.now)?;
        let wake = match (wake, short) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.observe_volume(false)?;
        if let Some(app) = self.shell.wanted() {
            self.start(app)?;
        }
        // Ce tour a pu ouvrir ou fermer une fenêtre : pas de réveil pour une
        // touche qui ne répète plus.
        self.hand_over();
        let repeat = self.devices.deadline();
        let repeat = match (repeat, wake) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let Some(day) = time.day.filter(|_| self.clock_shown) else {
            self.desktop.set_clock(None)?;
            return Ok(repeat);
        };
        let day = day.checked_rem(DAY).unwrap_or(0);
        let (hour, minute, second) = (day / 3600, day / 60 % 60, day % 60);
        self.desktop
            .set_clock(u8::try_from(hour).ok().zip(u8::try_from(minute).ok()))?;
        let left = u64::from(60_u32.saturating_sub(second)).saturating_mul(1000);
        let minute = time.now.saturating_add(left);
        Ok(Some(repeat.map_or(minute, |r| r.min(minute))))
    }

    /// « Mémoire pleine » paraît dans le panneau quand une fenêtre vient
    /// d'être refusée ou retenue, et repart ; rend l'heure de ce départ.
    fn follow_memory(&mut self, now: u64) -> Result<Option<u64>, DesktopError> {
        if self.desktop.take_short() {
            self.short_until = Some(now.saturating_add(SHORT_MS));
            self.desktop.show_short(true)?;
        } else if self.short_until.is_some_and(|until| now >= until) {
            self.short_until = None;
            self.desktop.show_short(false)?;
        }
        Ok(self.short_until)
    }

    /// Le panneau dit-il « mémoire pleine » ?
    #[must_use]
    pub const fn short_of_memory(&self) -> bool {
        self.short_until.is_some()
    }

    /// Le bureau.
    #[must_use]
    pub const fn desktop(&self) -> &Desktop<'f, 'a> {
        &self.desktop
    }

    /// Le bureau, pour le régler (apparence, icônes, applications).
    pub const fn desktop_mut(&mut self) -> &mut Desktop<'f, 'a> {
        &mut self.desktop
    }

    /// Les touches vont ailleurs qu'au dernier relevé (autre fenêtre, aucune,
    /// lanceur, sélecteur) : celles qui sont encore enfoncées ne comptent pas pour elle
    /// ([`Devices::hand_over`]). Relevé avant chaque lecture des
    /// périphériques, d'où que vienne le changement.
    fn hand_over(&mut self) {
        let seat = self.desktop.seat();
        let typing = (seat.mode(), seat.stack().focused());
        if typing != self.typing {
            self.typing = typing;
            self.devices.hand_over();
        }
    }

    /// Position du pointeur.
    #[must_use]
    pub const fn pointer(&self) -> Point {
        self.devices.pointer()
    }

    /// Change la disposition du clavier.
    pub const fn set_layout(&mut self, layout: Layout) {
        self.devices.set_layout(layout);
    }

    /// Montre ou masque l'heure du panneau.
    ///
    /// # Errors
    /// Celles de [`Desktop::set_clock`].
    pub fn set_clock_shown(&mut self, shown: bool) -> Result<(), DesktopError> {
        self.clock_shown = shown;
        if !shown {
            self.desktop.set_clock(None)?;
        }
        Ok(())
    }

    /// La touche Silex seule ouvre-t-elle le lanceur ?
    pub const fn set_launcher_key(&mut self, on: bool) {
        self.desktop.set_launcher_key(on);
    }

    /// Applique ce que le [`Shell`] dit des réglages du bureau.
    ///
    /// # Errors
    /// Celles de [`Session::set_look`].
    fn preferences(&mut self) -> Result<(), DesktopError> {
        let mut changed = Vec::new();
        self.shell.preferences(&mut changed);
        let mut look = self.desktop.look();
        let mut mouse = self.devices.mouse();
        for preference in changed.into_iter().take(MAX_PREFERENCES) {
            match preference {
                Preference::Theme(theme) => look.theme = theme,
                Preference::Scheme(scheme) => look.scheme = scheme,
                Preference::Scale(scale) => {
                    self.wanted = scale;
                    look.scale = scale.map(|s| fit_scale(s.factor(), self.desktop.device()));
                }
                Preference::Layout(layout) => self.set_layout(layout),
                Preference::Clock(shown) => self.set_clock_shown(shown)?,
                Preference::LauncherKey(on) => self.set_launcher_key(on),
                Preference::PointerSpeed(speed) => mouse.speed = speed,
                Preference::PointerAcceleration(on) => mouse.acceleration = on,
                Preference::NaturalScroll(on) => mouse.natural = on,
                Preference::ScrollLines(lines) => mouse.lines = lines,
                Preference::LeftHanded(on) => mouse.left_handed = on,
                Preference::Accelerated(on) => self.accel.allow(on),
            }
        }
        if mouse != self.devices.mouse() {
            self.devices.set_mouse(mouse);
        }
        if look != self.desktop.look() {
            self.set_look(look)?;
        }
        Ok(())
    }

    /// Nombre d'applications ouvertes.
    #[must_use]
    pub fn windows(&self) -> usize {
        self.clients.len()
    }

    /// L'écran change de taille (`screen`, en pixels). Aucune fenêtre n'en
    /// sort ; une application dont la taille ou l'échelle change reçoit un
    /// tampon neuf et [`ClientEvent::Resized`]. L'échelle que les réglages
    /// demandent est ramenée à ce que le nouvel écran permet.
    ///
    /// # Errors
    /// Celles de [`Desktop::resize`].
    pub fn resize(&mut self, screen: Size) -> Result<(), DesktopError> {
        let (scale, sizes) = (self.desktop.scale(), self.sizes());
        self.shell.screen(screen);
        if let Some(wanted) = self.wanted {
            self.desktop.ask_scale(fit_scale(wanted.factor(), screen));
        }
        self.desktop.resize(screen)?;
        self.tell_refused_scale();
        self.rescaled(scale, &sizes)
    }

    fn tell_refused_scale(&mut self) {
        if self.desktop.take_refused_scale() {
            self.shell.scale_refused();
        }
    }

    /// Change l'apparence ; comme [`Session::resize`] si l'échelle change.
    ///
    /// # Errors
    /// Celles de [`Desktop::set_look`].
    pub fn set_look(&mut self, look: Look) -> Result<(), DesktopError> {
        let (scale, sizes) = (self.desktop.scale(), self.sizes());
        let before = self.desktop.look();
        self.desktop.set_look(look)?;
        self.tell_refused_scale();
        self.rescaled(scale, &sizes)?;
        // Autre palette, même échelle : chaque application redessine tout
        // sous la nouvelle (le tampon garde l'ancienne image).
        if (before.theme, before.scheme) != (look.theme, look.scheme)
            && self.desktop.scale() == scale
        {
            self.redraw_all()?;
        }
        Ok(())
    }

    /// Après un changement d'écran ou d'apparence : le pointeur est ramené
    /// dans le bureau et, si l'échelle n'est plus `before`, chaque
    /// application redessine dans un tampon à la nouvelle ; sinon, celles
    /// dont la fenêtre n'a plus sa taille de `sizes`.
    fn rescaled(&mut self, before: Scale, sizes: &[(WindowId, Size)]) -> Result<(), DesktopError> {
        self.devices.set_screen(self.desktop.screen());
        self.desktop
            .handle(RawInput::PointerMove(self.devices.pointer()))?;
        self.dispatch()?;
        if self.desktop.scale() != before {
            return self.redraw_all();
        }
        for (id, size) in self.sizes() {
            if !sizes.contains(&(id, size)) {
                self.deliver(id, ClientEvent::Resized(size))?;
            }
        }
        Ok(())
    }

    /// Taille de la zone cliente de chaque application.
    fn sizes(&self) -> Vec<(WindowId, Size)> {
        let stack = self.desktop.seat().stack();
        self.clients
            .iter()
            .filter_map(|c| Some((c.0, stack.client_rect(c.0)?.size())))
            .collect()
    }

    /// Chaque application reçoit [`ClientEvent::Resized`] à sa taille et
    /// redessine tout.
    fn redraw_all(&mut self) -> Result<(), DesktopError> {
        for (id, size) in self.sizes() {
            self.deliver(id, ClientEvent::Resized(size))?;
        }
        Ok(())
    }

    /// Ouvre la fenêtre d'une application lancée : elle dessine, passe
    /// devant et reçoit le clavier.
    ///
    /// # Errors
    /// Celles de [`Desktop::open_window`] ; rien n'est alors ouvert.
    pub fn open(&mut self, launched: Launched) -> Result<WindowId, DesktopError> {
        let id = self.open_quietly(launched, None)?;
        self.dispatch()?;
        Ok(id)
    }

    /// Reçoit un événement d'un pilote.
    ///
    /// # Errors
    /// [`DesktopError::Ui`] si une interface du bureau épuise son budget.
    pub fn feed(&mut self, event: DeviceEvent) -> Result<(), DesktopError> {
        self.hand_over();
        if let DeviceEvent::Presence { device, present } = event {
            self.desktop.set_present(device, present)?;
        }
        // Dit avant l'entrée : un clic sur un « ? » ne donne pas le clavier à
        // sa fenêtre pendant qu'un secret se tape dans une autre.
        self.desktop.guard_secret(self.typing_secret());
        for input in self.devices.feed(event) {
            self.desktop.handle(input)?;
        }
        self.dispatch()
    }

    /// Recompose les zones abîmées et les présente à `screen`. Hors de
    /// [`Session::run`], qui ne finit pas sans avoir demandé au moteur de
    /// rendu d'oublier : rien ne lui est alors confié.
    ///
    /// # Errors
    /// Celles de [`Desktop::render`].
    pub fn render(&mut self, screen: &mut dyn Screen) -> Result<RenderStats, DesktopError> {
        self.desktop.render(screen)
    }

    /// La boucle du bureau : vide les événements des pilotes, lit l'heure,
    /// transmet ses demandes ([`Platform::request`]), suit la taille de l'écran si
    /// elle a changé, recompose une fois, attend jusqu'à son échéance ; jusqu'à ce que
    /// [`Platform::wait`] rende `false`.
    ///
    /// # Errors
    /// Celles de [`Session::feed`] et de [`Session::render`].
    pub fn run(&mut self, platform: &mut dyn Platform) -> Result<(), DesktopError> {
        let condemned = self.accel.is_condemned();
        self.accel
            .resume(&mut Exit::new(platform, &mut self.desktop, condemned));
        let ended = self.turns(platform);
        let condemned = self.accel.is_condemned();
        self.accel
            .leave(&mut Exit::new(platform, &mut self.desktop, condemned));
        self.tell_engine();
        ended
    }

    /// Dit au poste où en est le moteur, s'il ne le sait pas déjà.
    fn tell_engine(&mut self) {
        let state = self.accel.state();
        if state != self.told {
            self.told = state;
            self.shell.engine(state);
        }
    }

    fn turns(&mut self, platform: &mut dyn Platform) -> Result<(), DesktopError> {
        let mut output = Output::new(MAX_CARD);
        self.devices.set_releases(platform.sends_releases());
        loop {
            while let Some(event) = platform.next_event() {
                // L'heure du dernier tour est celle d'avant l'attente : un
                // appui est daté, pour juger d'un double-clic.
                if matches!(event, DeviceEvent::Button { pressed: true, .. }) {
                    self.shell.pressed(platform.time().now);
                }
                self.feed(event)?;
            }
            let time = platform.time();
            let mut deadline = self.tick(time)?;
            for request in self.requests.drain(..) {
                platform.request(request);
            }
            // La carte graphique, à chaque battement : prise dès qu'elle
            // répond, reprise à une génération nouvelle, quittée quand
            // elle se tait.
            if let Some(card) = platform.card() {
                let switch = output.tick(card);
                self.switched(switch, &output);
                if switch != Switch::Stay {
                    self.accel.doubt();
                }
                let beat = time.now.saturating_add(HEARTBEAT_MS);
                deadline = Some(deadline.map_or(beat, |at| at.min(beat)));
            }
            // L'écran peut changer de taille en cours de route (un
            // bandeau qui rend ses lignes, une autre résolution, la carte
            // prise ou quittée) : le bureau le suit avant de dessiner.
            let size = match output.card() {
                Some(size) => size,
                None => platform.screen().size(),
            };
            if size != self.desktop.device() {
                self.resize(size)?;
            }
            // Ce que les applications d'autres processus ont dessiné
            // depuis le dernier tour.
            self.poll()?;
            // Une fenêtre a pu être refusée depuis le début du tour : dit
            // dans l'image de ce tour, et l'attente en tient compte.
            if let Some(at) = self.follow_memory(time.now)? {
                deadline = Some(deadline.map_or(at, |d| d.min(at)));
            }
            let able = output.hardware_cursor() && output.card() == Some(size);
            // Avant toute image du processeur : si rien ne doit sortir, le
            // moteur est prié d'oublier d'abord, sans être attendu.
            self.expose(able && self.accel.is_on() && platform.engine().is_some());
            let (clients, desktop) = (&self.clients, &mut self.desktop);
            let owner = |window| owner(clients, window);
            let mut exit = Exit::new(platform, desktop, self.accel.is_condemned());
            let painter = self.accel.turn(&mut exit, able, &owner)?;
            if painter == Painter::Processor {
                self.render(&mut Shown {
                    output: &mut output,
                    platform: &mut *platform,
                    size,
                })?;
            }
            if let Some(card) = platform.card() {
                let mut switch = output.finish(card);
                if switch == Switch::Stay {
                    let image = self.desktop.cursor_image();
                    switch = output.cursor(card, &image, self.desktop.pointer());
                }
                if switch != Switch::Stay {
                    // Carte reprise ou quittée : tout est à redessiner,
                    // tout de suite.
                    self.switched(switch, &output);
                    deadline = Some(time.now);
                }
            }
            // L'image est présentée : le reste de ce qu'il y a à dire au moteur.
            let mut exit = Exit::new(platform, &mut self.desktop, self.accel.is_condemned());
            if let Some(at) = self.accel.after(&mut exit) {
                deadline = Some(deadline.map_or(at, |d| d.min(at)));
            }
            self.tell_engine();
            if !platform.wait(deadline) {
                return Ok(());
            }
        }
    }

    /// Dit au bureau ce que chaque application déclare de sa fenêtre, et s'il
    /// est ouvert ; fermé, sans rien demander, si le moteur ne sert pas. Une
    /// fenêtre sans application reste protégée.
    fn expose(&mut self, serves: bool) {
        self.desktop
            .set_shut(!serves || self.locked || self.shell.closed());
        if !serves {
            return;
        }
        let windows: Vec<WindowId> = self.clients.iter().map(|c| c.0).collect();
        for window in windows {
            self.declare(window);
        }
    }

    /// L'application vient de toucher son tampon, protégé depuis
    /// ([`Desktop::buffer`]) : ce qu'elle en dit maintenant, pour le moteur
    /// de rendu et pour le sélecteur, qui ne montre pas une protégée.
    fn declare(&mut self, window: WindowId) {
        let client = self.clients.iter().find(|c| c.0 == window);
        if let Some((_, _, client)) = client {
            self.desktop.set_exposure(window, client.exposure());
        }
    }

    /// La carte est prise ou quittée : le curseur est matériel ou dessiné,
    /// et tout est à redessiner.
    fn switched(&mut self, switch: Switch, output: &Output) {
        if switch != Switch::Stay {
            self.desktop.set_cursor(!output.hardware_cursor());
            self.desktop.damage_all();
        }
    }

    /// Les réglages que le [`Shell`] dit changés sont appliqués
    /// ([`Shell::preferences`]), puis un tour pour chaque application, sans
    /// événement ([`Client::poll`]) :
    /// ce que celles d'autres processus ont dessiné entre dans leurs
    /// fenêtres, leurs demandes (fermer, titre) sont suivies.
    /// [`Session::run`] le fait à chaque tour ; qui conduit la session
    /// lui-même l'appelle quand une application le réveille.
    ///
    /// # Errors
    /// Celles de [`Session::feed`].
    pub fn poll(&mut self) -> Result<(), DesktopError> {
        self.preferences()?;
        let windows: Vec<WindowId> = self.clients.iter().map(|c| c.0).collect();
        for window in windows {
            self.turn(window, None)?;
        }
        self.dispatch()
    }

    /// Donne `event` à l'application de la fenêtre et abîme ce qu'elle a
    /// redessiné.
    fn deliver(&mut self, window: WindowId, event: ClientEvent) -> Result<(), DesktopError> {
        self.turn(window, Some(event))
    }

    /// Un tour de l'application de `window` : `event`, ou rien de neuf.
    fn turn(&mut self, window: WindowId, event: Option<ClientEvent>) -> Result<(), DesktopError> {
        let Some((_, _, client)) = self.clients.iter_mut().find(|c| c.0 == window) else {
            return Ok(());
        };
        let look = self.desktop.look();
        let buffer = self.desktop.buffer(window)?;
        let size = buffer.logical_size();
        let whole = Rect::from_origin_size(Point::ORIGIN, size);
        // La taille du tampon, pas celle d'un ordre déjà dépassé, ou d'une
        // image refusée faute de mémoire.
        let event = event.map(|e| match e {
            ClientEvent::Resized(_) => ClientEvent::Resized(size),
            e => e,
        });
        let drawn = match event {
            Some(event) => client.event(event, buffer, look),
            None => client.poll(buffer, look),
        };
        self.declare(window);
        self.gather(window);
        // Un tampon neuf est à montrer en entier, quoi qu'en dise
        // l'application.
        let damage = if matches!(event, Some(ClientEvent::Resized(_))) {
            whole
        } else {
            drawn
        };
        self.desktop.damage_client(window, damage);
        Ok(())
    }

    /// Range ce que l'application de `window` demande au bureau, selon ses
    /// droits.
    fn gather(&mut self, window: WindowId) {
        let Some((_, rank, client)) = self.clients.iter_mut().find(|c| c.0 == window) else {
            return;
        };
        let rank = *rank;
        let trusted = rank.is_some_and(|a| self.shell.system(a));
        let mut asked = Vec::new();
        for _ in 0..MAX_ASKED {
            match client.request() {
                Some(request) => asked.push(request),
                None => break,
            }
        }
        for request in asked {
            match request {
                ClientRequest::Launch(app)
                    if self.asked.len() < MAX_REQUESTS && self.shell.may_launch(rank, app) =>
                {
                    self.asked.push(app);
                }
                ClientRequest::Close if self.closing.len() < MAX_REQUESTS => {
                    self.closing.push(window);
                }
                ClientRequest::Title(title) => match self.desktop.set_title(window, &title) {
                    // Titre refusé (budget de texte) : l'ancien reste.
                    Ok(()) | Err(_) => jaspe_wipe::wipe(&mut title.into_bytes()),
                },
                ClientRequest::PowerOff if trusted => self.powering = true,
                ClientRequest::VolumeLocked(locked)
                    if trusted || (locked && self.shell.may_lock(rank)) =>
                {
                    self.locking = Some(locked);
                }
                ClientRequest::Launch(_)
                | ClientRequest::Close
                | ClientRequest::PowerOff
                | ClientRequest::VolumeLocked(_) => {}
            }
        }
    }

    /// Ce que le bureau demande : événements des applications, fermetures,
    /// lancements.
    fn dispatch(&mut self) -> Result<(), DesktopError> {
        for _ in 0..MAX_ROUNDS {
            let events: Vec<DesktopEvent> = self.desktop.drain().collect();
            let asked = core::mem::take(&mut self.asked);
            let closing = core::mem::take(&mut self.closing);
            let powering = core::mem::take(&mut self.powering);
            let locking = self.locking.take();
            if events.is_empty()
                && asked.is_empty()
                && closing.is_empty()
                && !powering
                && locking.is_none()
            {
                break;
            }
            // Le verrouillage passe avant tout : les vues sont vidées avant
            // qu'un lancement ou une fermeture de ce tour n'ouvre autre chose.
            match locking {
                Some(true) => self.lock(true)?,
                Some(false) => self.tell_volumes(false)?,
                None => {}
            }
            if powering {
                self.power_off()?;
            }
            for e in events {
                match e {
                    DesktopEvent::Client {
                        window,
                        event: ClientEvent::CloseRequested,
                    } => {
                        // L'application voit la demande, puis dit si
                        // sa fenêtre peut partir.
                        if self.consult(window)? {
                            self.close(window)?;
                        }
                    }
                    DesktopEvent::Client { window, event } => self.deliver(window, event)?,
                    DesktopEvent::PowerOff => match self.shell.power_dialog() {
                        // Le bouton demande d'abord confirmation.
                        Some(app) => self.start(app)?,
                        None => self.power_off()?,
                    },
                    DesktopEvent::Launch(app) => self.start(app)?,
                    DesktopEvent::Lock => self.lock(false)?,
                    DesktopEvent::Help(window) => {
                        let client = self.clients.iter().find(|c| c.0 == window);
                        let help = client
                            .and_then(|c| self.shell.help(c.1?, c.2.help_variant()))
                            .filter(|help| !self.shell.system(*help));
                        if let Some(help) = help {
                            self.bring(help, true, false)?;
                        }
                    }
                }
            }
            // Ce que les applications ont demandé pendant ce tour ; les
            // tours sont bornés, une application qui en redemande sans
            // fin ne retient pas le bureau.
            for app in asked {
                self.start(app)?;
            }
            for window in closing {
                self.close(window)?;
            }
        }
        Ok(())
    }

    /// La fenêtre qui a le clavier y reçoit un secret.
    fn typing_secret(&self) -> bool {
        let focused = self.desktop.seat().stack().focused();
        (self.clients.iter()).any(|c| Some(c.0) == focused && c.2.typing_secret())
    }

    /// Remet [`ClientEvent::CloseRequested`] à l'application de `window`
    /// et rend sa réponse ; une fenêtre sans application peut partir.
    fn consult(&mut self, window: WindowId) -> Result<bool, DesktopError> {
        self.deliver(window, ClientEvent::CloseRequested)?;
        Ok(self
            .clients
            .iter_mut()
            .find(|c| c.0 == window)
            .is_none_or(|c| c.2.may_close()))
    }

    /// Ferme `window` et oublie son application.
    fn close(&mut self, window: WindowId) -> Result<(), DesktopError> {
        self.clients.retain(|c| c.0 != window);
        match self.desktop.close_window(window) {
            Ok(()) | Err(DesktopError::UnknownWindow) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// « Verrouiller maintenant » : le poste ferme, les vues se vident dans ce
    /// tour, puis la demande de phrase s'ouvre. `sure` : les vues se vident
    /// même si le poste ne sait rien verrouiller ; pas s'il ouvre de quoi dire
    /// que rien n'est protégé.
    fn lock(&mut self, sure: bool) -> Result<(), DesktopError> {
        let prompt = self.shell.lock();
        let told = if self.shell.closed() || (sure && prompt.is_none()) {
            self.tell_volumes(true)
        } else {
            Ok(())
        };
        if let Some(app) = prompt {
            self.bring(app, false, true)?;
        }
        told
    }

    /// L'hôte dit que le volume se verrouille (`true`) ou s'ouvre (`false`) ;
    /// un poste qui tient le volume pour fermé ([`Shell::closed`]) dément une
    /// ouverture. Chaque application retire de son écran et de sa mémoire ce
    /// qu'elle montre du volume (ou le relit), redessine son tampon, et ce
    /// qu'elle a redessiné est montré. À appeler par qui détient les clés
    /// (l'assemblage) **immédiatement après `Keys::lock`** : c'est l'appel
    /// recommandé, qui vide les vues dans le même tour. Le bureau relève aussi
    /// l'état des clés lui-même (au plus toutes les 250 ms, réveil demandé),
    /// filet pour un verrouillage dont personne n'a prévenu la session ; les
    /// surfaces du système de Jaspe le demandent par
    /// [`ClientRequest::VolumeLocked`]. Idempotent, et sans attente : le
    /// verrouillage ne dépend d'aucune application.
    ///
    /// # Errors
    /// Un tampon de fenêtre qui ne se rend pas ([`DesktopError`]).
    pub fn volume_locked(&mut self, locked: bool) -> Result<(), DesktopError> {
        if locked {
            self.shell.lock();
        }
        self.tell_volumes(locked)
    }

    fn tell_volumes(&mut self, locked: bool) -> Result<(), DesktopError> {
        if !locked && self.shell.closed() {
            return Ok(());
        }
        self.locked = locked;
        self.shell.volume_notice(locked);
        // Un bouton pressé avant ne fait rien, relâché après.
        let interrupted = if locked {
            self.desktop.interrupt()
        } else {
            Ok(())
        };
        let windows: Vec<WindowId> = self.clients.iter().map(|c| c.0).collect();
        // Une fenêtre en erreur n'empêche pas les suivantes d'être prévenues :
        // la première erreur est rendue à la fin.
        let mut failed = interrupted.err();
        for window in windows {
            if let Err(e) = self.tell_volume(window, locked)
                && failed.is_none()
            {
                failed = Some(e);
            }
        }
        // Une fenêtre qui n'a plus rien à montrer part maintenant, avant que
        // la demande de phrase ne s'ouvre ou qu'une image ne soit montrée.
        for window in core::mem::take(&mut self.closing) {
            if let Err(e) = self.close(window)
                && failed.is_none()
            {
                failed = Some(e);
            }
        }
        if locked {
            // Les aperçus du sélecteur portaient ces contenus : refaits (ou
            // effacés) dans ce tour, l'écran entier est recomposé.
            if let Err(e) = self.desktop.forget_previews()
                && failed.is_none()
            {
                failed = Some(e);
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// Dit l'état du volume à la fenêtre `window` : son titre redevient son
    /// nom (si elle montre le volume), son tampon est refait par son client.
    fn tell_volume(&mut self, window: WindowId, locked: bool) -> Result<(), DesktopError> {
        let Some((_, _, client)) = self.clients.iter_mut().find(|c| c.0 == window) else {
            return Ok(());
        };
        let shows = client.shows_volume();
        let look = self.desktop.look();
        let buffer = self.desktop.buffer(window)?;
        let drawn = client.volume_locked(locked, buffer, look);
        self.declare(window);
        self.desktop.damage_client(window, drawn);
        self.gather(window);
        if locked && shows {
            // Dans le même tour : sans attendre que le client le demande.
            self.desktop.forget_window_title(window)?;
        }
        Ok(())
    }

    /// Relit l'état du volume auprès du poste et le dit aux applications s'il
    /// a changé. `urgent` : avant d'ouvrir une fenêtre.
    fn observe_volume(&mut self, urgent: bool) -> Result<(), DesktopError> {
        match self.shell.volume_locked(urgent) {
            Some(locked) if locked != self.locked => self.tell_volumes(locked),
            _ => Ok(()),
        }
    }

    /// Toutes les fenêtres sont consultées, aucune n'est fermée ; la
    /// première qui refuse revient devant et retient l'arrêt.
    fn power_off(&mut self) -> Result<(), DesktopError> {
        let windows: Vec<WindowId> = self.clients.iter().map(|c| c.0).collect();
        let mut held = None;
        for window in windows {
            if !self.consult(window)? && held.is_none() {
                held = Some(window);
            }
        }
        match held {
            Some(window) => match self.desktop.focus_window(window) {
                Ok(()) | Err(DesktopError::UnknownWindow) => {}
                Err(e) => return Err(e),
            },
            None if self.requests.len() < MAX_REQUESTS => {
                self.requests.push(Request::PowerOff);
            }
            None => {}
        }
        Ok(())
    }

    /// Lance `app` au milieu d'un tour.
    fn start(&mut self, app: usize) -> Result<(), DesktopError> {
        self.bring(app, false, false).map(drop)
    }

    /// Le **seul chemin** par lequel le bureau ouvre une application par son
    /// rang, ou ramène devant celle qui n'a qu'une fenêtre. `help` : la
    /// demande vient d'une aide, quoi qu'en dise [`Shell::is_help`] ;
    /// `uncover` : le lanceur ou le sélecteur ouvert se ferme.
    fn bring(
        &mut self,
        app: usize,
        help: bool,
        uncover: bool,
    ) -> Result<Option<WindowId>, DesktopError> {
        // L'état du volume d'abord : les vues sont vidées avant qu'aucune
        // fenêtre ne s'ouvre, même si ce lancement est perdu ensuite.
        self.observe_volume(true)?;
        // Une aide ne prend le clavier ni à un secret qui se tape, dans
        // quelque fenêtre que ce soit, ni à une surface du système.
        if (help || self.shell.is_help(app))
            && (self.typing_secret() || self.desktop.seat().guarded())
        {
            return Ok(None);
        }
        let app = self.shell.instead(app);
        if let Some(id) = self.running(app) {
            // Instance unique déjà ouverte : elle revient.
            if uncover {
                self.desktop.close_overlay()?;
            }
            return match self.desktop.focus_window(id) {
                Ok(()) => Ok(Some(id)),
                Err(DesktopError::UnknownWindow) => Ok(None),
                Err(e) => Err(e),
            };
        }
        let Some(launched) = self.shell.launch(app) else {
            return Ok(None);
        };
        if uncover {
            self.desktop.close_overlay()?;
        }
        match self.open_quietly(launched, Some(app)) {
            Ok(id) => Ok(Some(id)),
            // Trop de fenêtres, ou plus de quoi tenir l'image : le lancement
            // est perdu, le bureau continue (et dit le manque de mémoire).
            Err(DesktopError::TooManyWindows | DesktopError::Canvas(CanvasError::Memory)) => {
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// [`Session::open`] sans vider la file (l'appelant le fait) ; `app` :
    /// le rang de l'application si le bureau l'a lancée lui-même.
    fn open_quietly(
        &mut self,
        launched: Launched,
        app: Option<usize>,
    ) -> Result<WindowId, DesktopError> {
        let spec = WindowSpec {
            app: &launched.app,
            title: &launched.title,
            icon: launched.icon,
            size: launched.size,
            min: launched.min,
        };
        let id = if app.is_some_and(|a| self.shell.system(a)) {
            self.desktop.open_system_window(&spec)?
        } else {
            self.desktop.open_window(&spec)?
        };
        if app.is_some_and(|a| self.shell.help(a, 0).is_some()) {
            self.desktop.set_help(id, true)?;
        }
        self.clients.push((id, app, launched.client));
        let size = self
            .desktop
            .seat()
            .stack()
            .client_rect(id)
            .map_or(launched.size, |r| r.size());
        if self.locked {
            // Une fenêtre ouverte sur un volume fermé le sait avant tout le
            // reste (et relira ses fichiers à l'ouverture du volume).
            self.tell_volume(id, true)?;
        }
        self.deliver(id, ClientEvent::Resized(size))?;
        Ok(id)
    }
}
