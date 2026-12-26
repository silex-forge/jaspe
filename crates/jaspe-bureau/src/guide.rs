//! Le niveau de maîtrise, et tout ce que l'interface dit d'elle-même.
//!
//! **Un seul endroit décide** : [`explain`] rend, pour un sujet et un
//! niveau, ce qu'il faut en montrer (`None` : rien, le réglage est caché).
//! Les pages demandent un sujet par son nom et ne regardent jamais le
//! niveau elles-mêmes.
//!
//! | Niveau | Ce qui paraît | Comment |
//! |---|---|---|
//! | Novice | l'essentiel | une ou deux phrases en clair |
//! | Intermédiaire | tous les réglages courants | une ligne |
//! | Expert | tout | clé, bornes, départ, coût ; pas de phrase |
//!
//! Une clé qui n'a plus sa valeur de départ paraît à tous les niveaux : rien
//! n'agit sur la machine sans se voir dans « Réglages ».
//!
//! Un sujet est une clé du magasin, ou un nom à soi pour ce qui n'en a pas.

use alloc::format;
use alloc::string::String;

use jaspe_desktop::EngineState;
use jaspe_reglages::silex::{
    ACCELERATION, CLOCK, DESKTOP_SCHEMA, DOUBLE_CLICK, LAYOUT, LEFT_HANDED, LEVEL,
    POINTER_ACCELERATION, POINTER_SPEED, SCALE, SCHEME, SCROLL_DIRECTION, SCROLL_LINES, SUPER_KEY,
    TERMINAL_BLINK, TERMINAL_COLORS, TERMINAL_CURSOR, TERMINAL_FOLLOW_KEYS, TERMINAL_FOLLOW_OUTPUT,
    TERMINAL_HISTORY, TERMINAL_SIZE, THEME,
};
use jaspe_reglages::{Initial, KeyDef, Kind, Value};

/// Le niveau de maîtrise choisi dans « Réglages », Général.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Level {
    #[default]
    Novice,
    Intermediate,
    Expert,
}

impl Level {
    /// Du plus simple au plus complet.
    pub(crate) const ALL: [Self; 3] = [Self::Novice, Self::Intermediate, Self::Expert];

    /// Le nom montré.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Novice => "Novice",
            Self::Intermediate => "Intermédiaire",
            Self::Expert => "Expert",
        }
    }

    /// Le niveau que `value` porte pour `key` ; `None` : une autre clé, ou
    /// une valeur inconnue (venue du disque), qui ne change rien.
    pub(crate) fn of(key: &str, value: &Value) -> Option<Self> {
        match (key, value) {
            (LEVEL, Value::Choice(id)) => match id.as_str() {
                "novice" => Some(Self::Novice),
                "intermediaire" => Some(Self::Intermediate),
                "expert" => Some(Self::Expert),
                _ => None,
            },
            _ => None,
        }
    }
}

/// Un contenu écrit aux trois niveaux.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Levels<T> {
    pub novice: T,
    pub intermediate: T,
    pub expert: T,
}

impl<T: Copy> Levels<T> {
    pub(crate) const fn at(&self, level: Level) -> T {
        match level {
            Level::Novice => self.novice,
            Level::Intermediate => self.intermediate,
            Level::Expert => self.expert,
        }
    }
}

/// Un sujet : ce qu'il montre, et à partir de quel niveau.
struct Topic {
    /// Clé du magasin, ou nom du sujet.
    id: &'static str,
    /// Titre ; vide pour une clé, qui porte le sien.
    name: &'static str,
    /// Premier niveau où il paraît.
    from: Level,
    /// Vide : rien à ajouter à ce niveau.
    text: Levels<&'static str>,
}

/// Un sujet essentiel, montré à tous.
const fn all(
    id: &'static str,
    name: &'static str,
    novice: &'static str,
    intermediate: &'static str,
    expert: &'static str,
) -> Topic {
    Topic {
        id,
        name,
        from: Level::Novice,
        text: Levels {
            novice,
            intermediate,
            expert,
        },
    }
}

/// `topic`, caché sous le niveau `from` : ses textes d'en dessous ne servent
/// que si la clé a été modifiée.
const fn from(from: Level, topic: Topic) -> Topic {
    Topic { from, ..topic }
}

/// Un sujet sans clé, courant, caché au novice.
const fn usual(
    id: &'static str,
    name: &'static str,
    intermediate: &'static str,
    expert: &'static str,
) -> Topic {
    from(Level::Intermediate, all(id, name, "", intermediate, expert))
}

/// Un sujet sans clé, avancé, pour l'expert seul.
const fn advanced(id: &'static str, name: &'static str, expert: &'static str) -> Topic {
    from(Level::Expert, all(id, name, "", "", expert))
}

/// Tout ce que « Réglages » dit de chaque réglage. Le détail d'une clé
/// (nom, valeurs, bornes, départ) est ajouté de lui-même au niveau expert.
static TOPICS: &[Topic] = &[
    // Général
    all(
        LEVEL,
        "",
        "Novice montre l'essentiel et l'explique. Choisissez un autre niveau si vous cherchez un réglage qui n'apparaît pas.",
        "Novice : l'essentiel, expliqué. Intermédiaire : les réglages courants. Expert : tout, avec le détail technique.",
        "s'applique aussitôt à Réglages et aux fenêtres d'aide ouvertes",
    ),
    all(
        "aide",
        "Aide des applications",
        "Le « ? » en haut d'une fenêtre explique comment s'en servir. Cliquez dessus chaque fois que vous hésitez.",
        "Le « ? » de la barre de titre, ou touche Silex + H.",
        "« ? » ou Silex + H : fenêtre active ; Échap ferme l'aide",
    ),
    // Réseau
    all(
        "reseau-absent",
        "Wi-Fi et Ethernet",
        "Le réseau n'est pas disponible sur cette machine pour l'instant. Il n'y a rien à régler ici.",
        "Le bureau n'est relié à aucun service réseau : il ne peut ni montrer ni choisir une connexion.",
        "service réseau (Tourmaline) absent",
    ),
    all(
        "reseau-etat",
        "État",
        "Ce que fait votre connexion en ce moment.",
        "",
        "",
    ),
    all(
        "reseau-wifi",
        "Réseaux Wi-Fi",
        "Choisissez le nom de votre réseau, puis « Se connecter ». Sa phrase secrète est souvent écrite sous votre box.",
        "Choisissez un réseau, puis « Se connecter ».",
        "phrase de 8 à 63 caractères",
    ),
    // Affichage
    all(
        SCALE,
        "",
        "Agrandit tout ce qui est à l'écran : prenez une valeur plus grande si vous avez du mal à lire. Vous aurez dix secondes pour la garder, sinon l'ancienne taille revient.",
        "« Selon l'écran » la déduit de sa hauteur. Une échelle trop grande pour l'écran est refusée.",
        "facteur entier ; il doit rester 640 × 400 unités ; essai de 10 s, enregistrée une fois gardée",
    ),
    usual(
        "resolution",
        "Résolution",
        "Choisie au démarrage, dans le menu du chargeur (Galet) : elle ne change pas tant que Silex tourne.",
        "mode fixé par Galet au démarrage, pas de changement à chaud",
    ),
    advanced(
        "orientation",
        "Orientation",
        "paysage seulement, un seul écran ; le compositeur ne tourne pas l'image",
    ),
    // Apparence
    all(
        THEME,
        "",
        "Des fenêtres sombres ou claires. Le clair se lit mieux en plein jour, le sombre éblouit moins le soir.",
        "Pour toutes les fenêtres, aussitôt.",
        "",
    ),
    all(
        SCHEME,
        "",
        "La couleur des boutons et de ce qui est choisi. C'est une affaire de goût : rien d'autre ne change.",
        "L'accent des boutons choisis, du focus et des icônes.",
        "accent, focus, sélection, icônes",
    ),
    all(
        ACCELERATION,
        "",
        "La carte graphique dessine le bureau et ajoute une ombre sous les fenêtres. Laissez-la éteinte si l'affichage vous paraît étrange.",
        "Une ombre sous les fenêtres. Si la carte graphique ne répond plus, le processeur reprend le dessin.",
        "moteur Opale ; processeur si verrouillé, si un secret est à l'écran, si le moteur n'a pas encore tout reçu, ou s'il dépasse 200 ms pour une image ; éteint au départ, lu au démarrage du bureau ; une copie de chaque fenêtre chez le moteur",
    ),
    usual(
        "fond",
        "Fond d'écran",
        "Le bureau n'a pas encore d'image de fond : sa couleur suit le thème.",
        "pas d'image ; couleur du thème",
    ),
    advanced(
        "transparence",
        "Transparence et flou",
        "aucune surface translucide ; ombre des fenêtres seulement, dessinée par la carte graphique",
    ),
    // Bureau et lanceur
    all(
        CLOCK,
        "",
        "Montre l'heure dans la barre du bureau. Désactivez-la si elle vous distrait.",
        "L'heure de la machine, telle quelle.",
        "montrée : le bureau se réveille à chaque minute",
    ),
    from(
        Level::Intermediate,
        all(
            SUPER_KEY,
            "",
            "Sur « Oui », appuyer sur la touche Silex seule ouvre le lanceur. Le logo du panneau l'ouvre toujours.",
            "Le logo du panneau ouvre toujours le lanceur. Alt-Tab passe d'une fenêtre à l'autre.",
            "touche seule ; les combinaisons Silex + touche restent",
        ),
    ),
    // Clavier et souris
    all(
        LAYOUT,
        "",
        "Prenez celle qui ressemble à votre clavier. À changer si une touche n'écrit pas la bonne lettre.",
        "Appliquée tout de suite à tous les claviers.",
        "claviers PS/2 et USB, sans redémarrer",
    ),
    all(
        POINTER_SPEED,
        "",
        "Augmentez-la si la flèche vous paraît lente, baissez-la si elle vous échappe.",
        "Souris et pavé tactile ; une tablette n'en dépend pas.",
        "% du déplacement brut ; périphériques relatifs seulement",
    ),
    from(
        Level::Intermediate,
        all(
            POINTER_ACCELERATION,
            "",
            "Un geste vif porte la flèche plus loin qu'un geste lent.",
            "Un geste vif porte plus loin qu'un geste lent, jusqu'au double.",
            "gain de 1 à 2 selon la vitesse du geste",
        ),
    ),
    from(
        Level::Intermediate,
        all(
            SCROLL_DIRECTION,
            "",
            "Le sens dans lequel la page avance quand vous tournez la molette.",
            "Classique : la molette vers le bas descend dans la page. Naturel : le contenu suit le doigt.",
            "naturel : signe des crans inversé",
        ),
    ),
    from(
        Level::Intermediate,
        all(
            SCROLL_LINES,
            "",
            "De combien la page avance à chaque cran de la molette.",
            "Dans toutes les fenêtres, Terminal compris.",
            "lignes par cran, Terminal compris",
        ),
    ),
    all(
        LEFT_HANDED,
        "",
        "Échange les deux boutons de la souris. À activer si vous la tenez de la main gauche.",
        "Échange le bouton principal et le bouton secondaire.",
        "échange fait avant toute fenêtre",
    ),
    from(
        Level::Intermediate,
        all(
            DOUBLE_CLICK,
            "",
            "Le temps que vous avez pour cliquer deux fois et ouvrir quelque chose.",
            "Sans limite : un second clic sur l'élément choisi l'ouvre, quel que soit le temps passé.",
            "long 800 ms, moyen 500 ms, court 300 ms",
        ),
    ),
    usual("double-clic", "Essai du double-clic", "", ""),
    all(
        "retablir-souris",
        "Rétablir la souris",
        "Remet tous les réglages de la souris comme au premier jour, mais pas le clavier. Utile si elle ne réagit plus comme vous l'attendez.",
        "Remet la souris à ses valeurs d'origine. Au clavier seul : Ctrl+F, « rétablir », Entrée, Entrée.",
        "les six clés bureau.souris-*",
    ),
    // Terminal
    all(
        "apercu",
        "Aperçu",
        "Ce que vos choix donneront dans la fenêtre Terminal, où l'on écrit des commandes à la machine.",
        "",
        "",
    ),
    all(
        TERMINAL_SIZE,
        "",
        "Agrandissez-le si vous avez du mal à lire. La fenêtre montrera alors un peu moins de lignes.",
        "À taille de fenêtre égale, un texte plus grand laisse voir moins de lignes et de colonnes.",
        "unités (px à 100 %) ; mémoire par fenêtre : 40 Mio au plus, image à part (4 octets par pixel) ; au-delà, moins de lignes",
    ),
    all(
        TERMINAL_COLORS,
        "",
        "Des lettres claires sur fond sombre, ou l'inverse. « Comme le bureau » suit le thème choisi dans Apparence.",
        "Clair ou sombre, ou le même thème que le reste du bureau.",
        "palettes de 16 couleurs du thème",
    ),
    from(
        Level::Intermediate,
        all(
            TERMINAL_CURSOR,
            "",
            "La forme du repère qui montre où vous écrivez.",
            "Un programme peut en demander une autre pendant qu'il tourne.",
            "défaut de DECSCUSR (ESC [ 0 SP q)",
        ),
    ),
    from(
        Level::Intermediate,
        all(
            TERMINAL_BLINK,
            "",
            "Le repère qui montre où vous écrivez s'allume et s'éteint.",
            "Seulement dans la fenêtre qui reçoit la frappe.",
            "600 ms allumé, 600 ms éteint ; un réveil du bureau par changement ; fenêtre active seulement",
        ),
    ),
    from(
        Level::Intermediate,
        all(
            TERMINAL_HISTORY,
            "",
            "Combien de lignes passées vous pouvez relire en remontant.",
            "Ce qu'on peut relire en remontant. Un nombre plus petit efface tout de suite les lignes en trop.",
            "lignes ; 3 Mio au plus par fenêtre (2 000 lignes de 80 colonnes : 2,6 Mio) ; raccourci : effacement immédiat",
        ),
    ),
    from(
        Level::Expert,
        all(
            TERMINAL_FOLLOW_OUTPUT,
            "",
            "Dès qu'une réponse s'affiche, la fenêtre revient en bas, même si vous relisiez plus haut.",
            "Une sortie ramène en bas la vue remontée dans l'historique.",
            "non : la vue remontée ne bouge pas",
        ),
    ),
    from(
        Level::Expert,
        all(
            TERMINAL_FOLLOW_KEYS,
            "",
            "Sur « Non », si vous relisez plus haut, la fenêtre y reste quand vous tapez. Une marque en bas vous le dit : cliquez dessus pour redescendre.",
            "« Non » : la vue remontée ne bouge pas ; une marque dit que la frappe est plus bas.",
            "non : la vue remontée reste en place à la frappe ; marque « saisie plus bas », un clic y descend",
        ),
    ),
    all(
        "retablir-terminal",
        "Rétablir le Terminal",
        "Remet tous les réglages de cette page comme au premier jour. Vos fichiers ne changent pas.",
        "Remet ces réglages à leur valeur d'origine.",
        "les sept clés bureau.terminal-*",
    ),
    // Applications
    all(
        "installees",
        "Installées",
        "Les applications de cette machine. Pour en ouvrir une, cliquez sur le logo en haut du panneau.",
        "",
        "",
    ),
    usual(
        "installer",
        "Installer, retirer",
        "Ces applications font partie du bureau. Installer et retirer d'autres applications viendra avec Géode.",
        "catalogue fixe ; Géode absente",
    ),
    // Confidentialité
    all(
        "atteint",
        "Ce que chaque application atteint",
        "Ce que chaque application peut lire ou changer. Il n'y a rien à régler : c'est pour que vous le sachiez.",
        "",
        "",
    ),
    all(
        "capteurs",
        "Réseau, caméra, micro",
        "Aucune application ne peut vous filmer, vous écouter ni aller sur Internet.",
        "Aucune application n'y a accès.",
        "aucun droit accordé aux applications",
    ),
    usual(
        "revoquer",
        "Révoquer une autorisation",
        "Pas encore possible : ces applications partagent le processus du bureau et ses droits.",
        "applications dans le processus du bureau : droits communs, pas de retrait par application",
    ),
    // Utilisateurs
    all(
        "session",
        "Une seule session",
        "Silex s'ouvre sans compte ni mot de passe. Toute personne qui allume cette machine voit donc le même bureau.",
        "Ni compte ni mot de passe : les utilisateurs et l'écran de connexion ne sont pas encore écrits.",
        "session unique, sans authentification (ni compte ni mot de passe)",
    ),
    // Sécurité
    all(
        "chiffrement-absent",
        "Chiffrement des fichiers",
        "La protection des fichiers par une phrase secrète n'est pas disponible ici. Il n'y a rien à régler.",
        "Aucun service des clés : rien n'est chiffré ni verrouillé par ce bureau.",
        "Aucun service des clés",
    ),
    all(
        "chiffrement-ouvert",
        "Chiffrement des fichiers",
        "Verrouillez avec Silex + L quand vous quittez la machine, et avant de taper une phrase secrète demandée sans raison ; si l'écran répond « Rien n'a été verrouillé », ne la tapez pas. La clé de secours ouvre vos fichiers si vous oubliez la phrase : notez-la sur papier.",
        "Phrase inattendue ? Silex + L ; rien de verrouillé : ne tapez rien. Clé de secours neuve : l'ancienne est annulée.",
        "verrouiller : Silex + L, traité par le bureau, pas par la carte graphique ; d'abord cela si une phrase est demandée hors verrouillage, et ne rien saisir si « Rien n'a été verrouillé » ; phrase changée : clé de secours conservée ; clé neuve : ancienne révoquée",
    ),
    all(
        "chiffrement-demande",
        "Chiffrement des fichiers",
        "Votre phrase secrète rouvre les fenêtres. Si cela dure, éteignez la machine avant de la quitter.",
        "La phrase rouvre les fenêtres. Le bureau redemande le verrouillage tant qu'il n'est pas confirmé.",
        "redemandé toutes les 250 ms ; seule la phrase ou la clé de secours rouvre",
    ),
    all(
        "chiffrement-ferme",
        "Chiffrement des fichiers",
        "Personne ne peut les lire sans elle. Si vous l'avez oubliée, la clé de secours les ouvre aussi.",
        "La clé de secours les ouvre aussi.",
        "phrase ou clé de secours",
    ),
    all(
        "chiffrement-clair",
        "Chiffrement des fichiers",
        "Copiez d'abord ailleurs ce que vous voulez garder. Ensuite, vos fichiers ne s'ouvriront plus sans votre phrase secrète.",
        "Copiez d'abord ailleurs ce que vous voulez garder.",
        "reformate le volume",
    ),
    all(
        "chiffrement-muet",
        "Chiffrement des fichiers",
        "Éteignez puis rallumez la machine si cela dure.",
        "",
        "",
    ),
    // Langue et région
    all(
        "langue",
        "Langue",
        "Silex parle français. Les autres langues viendront plus tard.",
        "Français, la seule langue de l'interface pour l'instant.",
        "Français ; pas de catalogue de traduction",
    ),
    usual(
        "formats",
        "Formats",
        "Heures sur 24 heures, nombres à la française. Le clavier se règle dans Clavier et souris.",
        "24 heures, nombres et tailles à la française, fixes",
    ),
    // Date et heure
    all(
        "heure",
        "Date et heure",
        "L'heure affichée est celle de votre machine. On ne peut pas encore la changer ici.",
        "L'horloge de la machine, telle quelle : ni fuseau horaire, ni mise à l'heure par le réseau.",
        "horloge matérielle brute ; ni fuseau, ni NTP, ni réglage",
    ),
    // Stockage
    all(
        "fichiers",
        "Fichiers",
        "L'endroit où vos documents sont gardés. L'application Fichiers les montre.",
        "",
        "",
    ),
    usual("garde", "Réglages", "", ""),
    usual(
        "place",
        "Place libre",
        "Le service de fichiers ne dit pas encore la place occupée et libre.",
        "non donnée par le service de fichiers",
    ),
    // Mises à jour
    all(
        "nouveautes",
        "Mises à jour",
        "Silex ne se met pas encore à jour tout seul. Pour l'instant, une nouvelle version s'installe à la main.",
        "À la main, en remplaçant l'image de démarrage : Géode, qui s'en chargera, n'est pas encore là.",
        "remplacement de l'image de démarrage ; Géode absente",
    ),
    // À propos
    all(
        "version",
        "Version de Silex",
        "Si vous demandez de l'aide à quelqu'un, donnez-lui ces lignes.",
        "",
        "",
    ),
    all(
        "materiel",
        "Matériel",
        "Ce que Silex a trouvé dans votre machine. À ouvrir si un appareil ne semble pas reconnu.",
        "Processeur, mémoire, écran, périphériques : l'inventaire lu chez les pilotes.",
        "inventaire des pilotes, relu à l'ouverture",
    ),
];

/// Ce qu'une page montre d'un sujet.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    /// Son titre.
    pub name: &'static str,
    /// Son explication ; `None` : rien à en dire.
    pub text: Option<String>,
}

/// La clé `id` du magasin.
pub(crate) fn key(id: &str) -> Option<&'static KeyDef> {
    DESKTOP_SCHEMA.keys.iter().find(|d| d.id == id)
}

/// Ce que la page dit du moteur de rendu, et d'un réglage qui n'a pas pu être
/// lu.
pub(crate) const fn engine(state: EngineState, unread: bool) -> [Option<&'static str>; 2] {
    let said = match state {
        EngineState::Ready => None,
        EngineState::Absent => {
            Some("Cette machine n'a pas de quoi le faire : le processeur dessine.")
        }
        EngineState::Faulty => Some(
            "La carte graphique n'a pas répondu comme prévu : le processeur dessine. Un nouvel essai se fera tout seul.",
        ),
        EngineState::GivenUp => Some(
            "La carte graphique n'a pas répondu comme prévu, plusieurs fois : le processeur dessine. Pour réessayer, désactivez puis réactivez ce réglage.",
        ),
        EngineState::Unopened => {
            Some("Le dessin par la carte graphique n'a pas pu démarrer : le processeur dessine.")
        }
        EngineState::Condemned => Some(
            "Le dessin par la carte graphique est arrêté jusqu'au prochain démarrage. La carte peut avoir gardé des images du bureau : rien ne permet de le savoir, ni de garantir qu'un redémarrage les efface.",
        ),
    };
    let off = if unread {
        Some(
            "Ce réglage n'a pas pu être lu au démarrage : par prudence, le processeur dessine. Pour l'allumer, utilisez l'interrupteur.",
        )
    } else {
        None
    };
    [said, off]
}

/// Où en est une clé, telle que la page la montre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// À sa valeur de départ (ou un sujet sans clé).
    Initial,
    /// À une autre valeur : elle paraît à tout niveau.
    Changed,
    /// Revenue à sa valeur de départ pendant que la page la montre : elle ne
    /// disparaît pas sous la main, et dit qu'elle le fera.
    Returned,
    /// Illisible : elle est peut-être modifiée, donc elle paraît.
    Unread,
}

impl State {
    /// L'état de `def` dont le magasin garde `held` (`None` : illisible).
    pub(crate) fn of(def: &KeyDef, held: Option<&Value>) -> Self {
        match held {
            None => Self::Unread,
            Some(v) if *v == Value::from(def.initial) => Self::Initial,
            Some(_) => Self::Changed,
        }
    }

    /// Pourquoi la clé est là, alors que le niveau la cacherait (`beyond`) ;
    /// une valeur illisible se dit toujours.
    const fn why(self, beyond: bool) -> &'static str {
        match self {
            Self::Changed if beyond => CHANGED,
            Self::Returned if beyond => RETURNED,
            Self::Unread => UNREAD,
            _ => "",
        }
    }
}

/// Une clé que le niveau cacherait est là parce qu'elle a été modifiée.
const CHANGED: &str = "Montré ici parce qu'il a été modifié.";
/// La même, revenue à son départ.
const RETURNED: &str = "Revenu à sa valeur de départ : il ne sera plus montré ici.";
/// Le contrôle montre alors la valeur de départ, qui n'est peut-être pas la
/// bonne.
const UNREAD: &str = "Sa valeur n'a pas pu être lue : celle de départ est affichée.";

/// Le sujet `id` paraît-il à ce niveau ?
pub(crate) fn visible(id: &str, level: Level, state: State) -> bool {
    TOPICS
        .iter()
        .any(|t| t.id == id && (state != State::Initial || t.from <= level))
}

/// Ce qu'il faut montrer du sujet `id` à ce niveau ([`visible`]) ; `None` :
/// rien.
pub(crate) fn explain(id: &str, level: Level, state: State) -> Option<Shown> {
    let topic = TOPICS
        .iter()
        .find(|t| t.id == id && (state != State::Initial || t.from <= level))?;
    let def = key(id);
    let text = topic.text.at(level);
    let mut text = match def.filter(|_| level == Level::Expert) {
        Some(def) if text.is_empty() => technical(def),
        Some(def) => format!("{}\n{text}", technical(def)),
        None => String::from(text),
    };
    let why = state.why(topic.from > level);
    if !text.is_empty() && !why.is_empty() {
        text.push(' ');
    }
    text.push_str(why);
    let text = spaced(&text);
    Some(Shown {
        name: def.map_or(topic.name, |d| d.label.fr),
        text: (!text.is_empty()).then_some(text),
    })
}

/// `text` avec des espaces insécables à l'intérieur des guillemets et devant
/// la ponctuation double : une ligne ne commence jamais par « » » ou « ; ».
pub(crate) fn spaced(text: &str) -> String {
    let mut out = String::from(text).replace("« ", "«\u{A0}");
    for mark in ["»", ":", ";", "?", "!", "%"] {
        out = out.replace(&format!(" {mark}"), &format!("\u{A0}{mark}"));
    }
    out
}

/// Pas d'une clé entière, pour son curseur.
pub(crate) const fn step(range: (i64, i64)) -> i64 {
    if range.1.saturating_sub(range.0) > 100 {
        25
    } else {
        1
    }
}

/// Le détail d'une clé : son nom, ses valeurs, son départ.
fn technical(def: &KeyDef) -> String {
    let values = match def.kind {
        Kind::Bool => String::from("oui, non"),
        Kind::Int { min, max } => format!("{min} à {max}, pas de {}", step((min, max))),
        _ => {
            let mut out = String::new();
            for c in def.choices() {
                if !out.is_empty() {
                    out.push_str(", ");
                }
                out.push_str(c.id);
            }
            out
        }
    };
    let initial = match def.initial {
        Initial::Bool(true) => String::from("oui"),
        Initial::Bool(false) => String::from("non"),
        Initial::Int(v) => format!("{v}"),
        Initial::Choice(id) => String::from(id),
        _ => String::from("vide"),
    };
    format!("{} : {values} ; départ {initial}", def.id)
}

/// Ce qu'une page ajoute quand elle cache `hidden` sujets.
pub(crate) fn more(hidden: usize, level: Level) -> Option<String> {
    let next = match level {
        Level::Novice => "« Intermédiaire » ou « Expert »",
        _ => "« Expert »",
    };
    let count = match hidden {
        0 => return None,
        1 => String::from("Un réglage de plus"),
        n => format!("{n} réglages de plus"),
    };
    Some(spaced(&format!("{count} au niveau {next}, dans Général.")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    /// Chaque clé du bureau a ses textes ; chaque sujet, un seul article, un
    /// titre, et une explication dès le niveau où il paraît.
    #[test]
    fn every_key_is_explained_at_every_level() {
        for def in DESKTOP_SCHEMA.keys {
            assert!(TOPICS.iter().any(|t| t.id == def.id), "{}", def.id);
        }
        let mut seen = Vec::new();
        for t in TOPICS {
            assert!(!seen.contains(&t.id), "{} en double", t.id);
            seen.push(t.id);
            assert_eq!(t.name.is_empty(), key(t.id).is_some(), "{}", t.id);
            for level in Level::ALL {
                for state in [
                    State::Initial,
                    State::Changed,
                    State::Returned,
                    State::Unread,
                ] {
                    let shown = state != State::Initial || t.from <= level;
                    assert_eq!(explain(t.id, level, state).is_some(), shown);
                    assert_eq!(visible(t.id, level, state), shown);
                }
                // Illisible : dit partout, même quand il n'y a rien d'autre.
                let unread = explain(t.id, level, State::Unread).unwrap();
                assert!(unread.text.unwrap().contains("n'a pas pu être lue"));
            }
            // Une clé peut paraître à tout niveau : elle y est expliquée.
            if t.from == Level::Novice || key(t.id).is_some() {
                assert!(t.text.novice.ends_with('.'), "{} : une phrase", t.id);
            }
            if key(t.id).is_some() {
                assert!(t.text.intermediate.ends_with('.'), "{}", t.id);
            }
        }
        assert_eq!(explain("inconnu", Level::Expert, State::Changed), None);
        let blink = |level, state| explain(TERMINAL_BLINK, level, state)?.text;
        assert_eq!(blink(Level::Novice, State::Initial), None);
        let said = |state| blink(Level::Novice, state).unwrap();
        assert!(said(State::Changed).ends_with(CHANGED));
        assert!(said(State::Returned).ends_with(&spaced(RETURNED)));
        assert!(!said(State::Returned).contains(CHANGED));
        for state in [State::Changed, State::Returned] {
            assert_eq!(
                blink(Level::Expert, state),
                blink(Level::Expert, State::Initial)
            );
        }
    }

    /// Novice : une ou deux phrases, sans mot de métier. Intermédiaire :
    /// court. Expert : pas de phrase.
    #[test]
    fn each_level_keeps_its_tone() {
        const JARGON: [&str; 14] = [
            "Galet",
            "Géode",
            "Tourmaline",
            "Ardoise",
            "Basalte",
            "processus",
            "service",
            "plateforme",
            "compositeur",
            "volume",
            "focus",
            "accent",
            "pilote",
            "USB",
        ];
        for t in TOPICS {
            let n = t.text.novice;
            for word in JARGON {
                assert!(!n.contains(word), "{} : « {word} »", t.id);
            }
            let sentences = n.matches(". ").count() + usize::from(!n.is_empty());
            assert!(sentences <= 2, "{} : {sentences} phrases", t.id);
            assert!(t.text.intermediate.chars().count() <= 115, "{}", t.id);
            assert!(!t.text.expert.ends_with('.'), "{}", t.id);
        }
    }

    /// L'expert lit la clé, ses bornes, son pas et son départ, tirés du
    /// schéma lui-même.
    #[test]
    fn the_expert_text_comes_from_the_schema() {
        let text = |id| {
            explain(id, Level::Expert, State::Initial)
                .unwrap()
                .text
                .unwrap()
        };
        assert!(text(POINTER_SPEED).starts_with(&spaced(
            "bureau.souris-vitesse : 50 à 300, pas de 25 ; départ 100\n"
        )));
        assert_eq!(
            text(THEME),
            spaced("bureau.theme : sombre, clair ; départ sombre")
        );
        assert!(text(TERMINAL_BLINK).contains(&spaced("oui, non ; départ non")));
        assert!(text(TERMINAL_HISTORY).contains("3 Mio"));
    }

    /// Une valeur inconnue ne change pas le niveau ; la valeur de départ est
    /// novice.
    #[test]
    fn a_hostile_level_is_ignored() {
        let choice = |id: &str| Value::Choice(id.into());
        assert_eq!(Level::of(LEVEL, &choice("expert")), Some(Level::Expert));
        for value in [
            choice("EXPERT"),
            choice(""),
            Value::Int(2),
            Value::Bool(true),
        ] {
            assert_eq!(Level::of(LEVEL, &value), None);
        }
        assert_eq!(Level::of(THEME, &choice("expert")), None);
        let def = key(LEVEL).unwrap();
        let initial = Value::from(def.initial);
        assert_eq!(Level::of(LEVEL, &initial), Some(Level::default()));
        let named: Vec<_> = def.choices().iter().map(|c| c.label.fr).collect();
        assert_eq!(named, Level::ALL.map(Level::name));
    }

    #[test]
    fn hidden_settings_are_counted() {
        assert_eq!(more(0, Level::Novice), None);
        assert_eq!(
            more(1, Level::Intermediate).unwrap(),
            spaced("Un réglage de plus au niveau « Expert », dans Général.")
        );
        assert!(more(3, Level::Novice).unwrap().starts_with("3 réglages"));
    }
}
