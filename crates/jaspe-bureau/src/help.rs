//! L'aide des applications : la fenêtre que le « ? » de la barre de titre
//! (ou Silex + H) ouvre, une par application, écrite aux trois niveaux.
//!
//! Les textes sont dans une table ([`HelpTexts::FR`]) ; la mise en page ne
//! connaît que deux formes ([`Part`]). La fenêtre suit le niveau choisi dans
//! « Réglages » pendant qu'elle est ouverte.
//!
//! | Touche | Effet |
//! |---|---|
//! | Flèches, Page, Début, Fin, molette | parcourir |
//! | Échap | fermer |

use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::Cell;

use jaspe_desktop::ClientRequest;
use jaspe_desktop::Exposure;
use jaspe_geom::{Fixed, Size};
use jaspe_theme::{Token, font};
use jaspe_ui::{
    Action, Axis, Dim, Group, Input, Key, Kind as Layout, Space, Style, Ui, UiError, WidgetId,
};
use jaspe_widgets::{Label, ScrollArea};

use crate::apps::{App, FILES, HARDWARE, MONITOR, NOTES, SETTINGS, TERMINAL};
use crate::guide::{self, Level, Levels};

/// Zone cliente demandée.
pub(crate) const SIZE: Size = Size::new(460, 420);
/// Plus petite zone cliente.
pub(crate) const MIN: Size = Size::new(300, 200);
/// Largeur de la colonne des touches et des gestes.
const KEYS: i32 = 128;

/// Ce qu'une fenêtre du Terminal dit d'elle ([`Client::help_variant`]) :
/// elle montre le journal du système.
///
/// [`Client::help_variant`]: jaspe_desktop::Client::help_variant
pub(crate) const SHOWS_JOURNAL: u8 = 1;
/// Elle montre une session d'écho.
pub(crate) const SHOWS_ECHO: u8 = 2;

/// Rang de l'aide d'une fenêtre « Journal du système » : pas une application.
pub(crate) const JOURNAL: usize = 14;
/// Rang de l'aide d'une session d'écho, sans programme non plus.
pub(crate) const ECHO: usize = 15;

/// Un morceau d'aide.
#[derive(Debug)]
pub(crate) enum Part {
    /// Un titre et ses phrases.
    Say(&'static str, &'static str),
    /// Un titre, puis des touches ou des termes, chacun et son effet.
    Table(&'static str, &'static [(&'static str, &'static str)]),
}

use Part::{Say, Table};

/// L'aide d'une application.
type Guide = Levels<&'static [Part]>;

/// L'aide de chaque application du bureau.
pub(crate) struct HelpTexts {
    notes: Guide,
    files: Guide,
    hardware: Guide,
    settings: Guide,
    terminal: Guide,
    monitor: Guide,
    journal: Guide,
    echo: Guide,
    /// Au bas de chaque aide : comment en lire plus, ou moins.
    foot: Levels<&'static str>,
}

/// Les textes montrés.
static TEXTS: HelpTexts = HelpTexts::FR;

impl HelpTexts {
    /// L'aide de l'application de rang `app` ; `None` : elle n'en a pas.
    const fn of(&self, app: usize) -> Option<&Guide> {
        Some(match app {
            NOTES => &self.notes,
            FILES => &self.files,
            HARDWARE => &self.hardware,
            SETTINGS => &self.settings,
            TERMINAL => &self.terminal,
            MONITOR => &self.monitor,
            JOURNAL => &self.journal,
            ECHO => &self.echo,
            _ => return None,
        })
    }

    /// Les textes français.
    #[rustfmt::skip]
    const FR: Self = Self {
        notes: Levels {
            novice: &[
                Say("À quoi ça sert", "Notes garde vos textes : une liste, une idée, un pense-bête. Chaque texte est un fichier que vous retrouvez dans Fichiers."),
                Say("Écrire", "Tapez une ligne dans le champ du bas, puis appuyez sur Entrée : elle s'ajoute au texte. Pour la corriger, cliquez deux fois dessus."),
                Say("Garder votre texte", "Appuyez sur Ctrl+S, ou sur la deuxième icône du haut, et donnez un nom. Si vous fermez sans enregistrer, Notes vous demande quoi faire : rien ne se perd par mégarde."),
            ],
            intermediate: &[
                Table("Écrire", &[
                    ("Entrée", "ajoute la ligne après la ligne choisie"),
                    ("Second clic", "corrige une ligne ; Entrée la remplace"),
                    ("Suppr", "retire la ligne choisie"),
                    ("Échap", "abandonne la correction"),
                ]),
                Table("Fichier", &[
                    ("Ctrl+O", "ouvrir"),
                    ("Ctrl+S", "enregistrer"),
                    ("Ctrl+Maj+S", "enregistrer sous un autre nom"),
                ]),
            ],
            expert: &[
                Table("Clavier", &[
                    ("Entrée", "champ : insère ; liste : corrige"),
                    ("Suppr", "liste : retire la ligne"),
                    ("Ctrl+O", "ouvrir, chemin depuis le dossier personnel"),
                    ("Ctrl+S", "enregistrer"),
                    ("Ctrl+Maj+S", "enregistrer sous"),
                    ("Échap", "abandonner"),
                ]),
                Table("Bornes", &[
                    ("Lignes", "4 096 par document"),
                    ("Verrouillage", "enregistré : fermé, à rouvrir ; non enregistré ou non confirmé : gardé en mémoire, caché"),
                ]),
            ],
        },
        files: Levels {
            novice: &[
                Say("À quoi ça sert", "Fichiers montre vos documents, rangés dans des dossiers comme dans un classeur."),
                Say("Ouvrir", "Cliquez deux fois sur un dossier pour y entrer, ou sur un texte pour le lire. La flèche vers le haut ramène au dossier qui le contient."),
                Say("Ranger", "Les boutons du haut créent un dossier, renomment ou suppriment. Pour copier, choisissez un document, appuyez sur Ctrl+C, ouvrez le dossier voulu, puis Ctrl+V : rien n'est jamais remplacé."),
                Say("Supprimer", "Une question vous est posée avant. Ce qui est supprimé ne revient pas : il n'y a pas de corbeille."),
            ],
            intermediate: &[
                Table("Se déplacer", &[
                    ("Entrée", "ouvrir l'entrée choisie"),
                    ("Alt+Haut", "dossier parent"),
                    ("Alt+Gauche, Droite", "dossier précédent, suivant"),
                ]),
                Table("Agir", &[
                    ("Ctrl+C, X, V", "copier, couper, coller"),
                    ("Ctrl+N", "nouveau fichier"),
                    ("Ctrl+Maj+N", "nouveau dossier"),
                    ("F2", "renommer"),
                    ("Suppr", "supprimer, après confirmation, sans corbeille"),
                    ("Ctrl+H", "montrer ou cacher les fichiers cachés"),
                ]),
            ],
            expert: &[
                Table("Clavier", &[
                    ("Entrée", "ouvrir"),
                    ("Alt+Haut, Retour", "parent"),
                    ("Alt+Gauche, Droite", "historique"),
                    ("Ctrl+C, X, V", "copier, couper, coller"),
                    ("Ctrl+N, Ctrl+Maj+N", "fichier, dossier"),
                    ("F2, Ctrl+R", "renommer"),
                    ("Suppr, Tab, Entrée", "supprimer, définitif"),
                    ("Ctrl+H", "noms commençant par un point"),
                    ("Échap", "abandonner, ou relire le dossier"),
                ]),
                Table("Bornes", &[
                    ("Copie", "4 Mio par fichier, 4 096 entrées ; au-delà, refus avant d'écrire"),
                    ("Dossier", "1 024 entrées"),
                    ("Déplacement", "renommage, sans borne de taille"),
                    ("Nom pris", "copie : « (copie) » ; déplacement : refus"),
                    ("Copie manquée", "reste sous « copie incomplète N », jamais supprimée d'office"),
                ]),
            ],
        },
        hardware: Levels {
            novice: &[
                Say("À quoi ça sert", "Matériel montre ce que Silex a trouvé dans votre machine : le processeur, la mémoire, l'écran, les appareils branchés."),
                Say("Quand le regarder", "Quand quelque chose ne marche pas, ou quand on vous demande ce que contient votre machine. Vous ne pouvez rien abîmer ici : tout se lit, rien ne se change."),
            ],
            intermediate: &[
                Say("Contenu", "L'inventaire de la machine, en lecture seule, rangé par famille d'appareils."),
                Table("Clavier", &[
                    ("Flèches, Page", "parcourir la liste"),
                    ("Début, Fin", "première, dernière ligne"),
                ]),
            ],
            expert: &[
                Table("Source", &[
                    ("Service", "inventaire des pilotes, lecture seule"),
                    ("Relevé", "à l'ouverture ; fermer et rouvrir pour relire"),
                    ("PCI", "nom d'après une table embarquée, identifiant brut à côté"),
                ]),
            ],
        },
        settings: Levels {
            novice: &[
                Say("À quoi ça sert", "Réglages adapte Silex à vos habitudes : la taille du texte, les couleurs, la souris."),
                Say("Changer quelque chose", "Choisissez un sujet à gauche, puis changez ce que vous voulez à droite. L'effet est immédiat. Seule l'échelle, qui agrandit tout, se confirme : cliquez sur « Garder » dans les dix secondes, sinon l'ancienne revient."),
                Say("Trouver", "Tapez un mot dans « Rechercher », en haut à gauche, par exemple « souris »."),
                Say("Revenir en arrière", "Les boutons « Rétablir », au bas des pages Clavier et souris et Terminal, remettent la souris ou le Terminal comme au premier jour. Le reste ne change pas."),
                Say("Votre phrase secrète", "Une fenêtre vous la demande sans raison ? Ne tapez rien : appuyez sur Silex + L, puis tapez-la seulement dans l'écran qui vous la demande. Si vous lisez « Rien n'a été verrouillé », vos fichiers n'ont pas de phrase : n'en tapez aucune. Cette touche marche toujours, même si l'écran vous trompe."),
            ],
            intermediate: &[
                Table("Clavier", &[
                    ("Ctrl+F", "rechercher un réglage"),
                    ("Tab", "recherche, catégories, réglages"),
                    ("Flèches", "changer de catégorie ou de choix"),
                    ("Entrée", "aller au premier réglage de la page"),
                    ("Échap", "effacer la recherche"),
                ]),
                Say("Échelle", "Une échelle neuve se confirme dans les dix secondes, sinon l'ancienne revient."),
                Say("Phrase secrète", "Demandée hors de propos : Silex + L d'abord, puis la taper dans l'écran qui la demande. « Rien n'a été verrouillé » : pas de phrase sur ce volume, n'en tapez aucune. Cette touche va toujours au bureau, jamais à la carte graphique."),
            ],
            expert: &[
                Table("Clavier", &[
                    ("Ctrl+F", "recherche ; Entrée : premier résultat"),
                    ("Tab, Flèches", "recherche, catégories, réglages"),
                    ("Entrée, Échap", "échelle à l'essai : garder, revenir"),
                ]),
                Table("Magasin", &[
                    ("Écriture", "à chaque changement, propriétaire « bureau »"),
                    ("Valeur illisible", "ligne ignorée ; la ligne valide d'avant vaut, sinon la valeur de départ"),
                    ("Sans volume", "réglages en mémoire, perdus à l'arrêt"),
                ]),
                Table("Phrase secrète", &[
                    ("Faux dialogue", "possible quand la carte graphique dessine, indicateur compris"),
                    ("Silex + L", "traité par le bureau ; l'écran de phrase est dessiné par le processeur"),
                    ("« Rien n'a été verrouillé »", "volume sans protection : aucune phrase à saisir"),
                ]),
            ],
        },
        terminal: Levels {
            novice: &[
                Say("À quoi ça sert", "Dans Terminal, vous écrivez une commande, un mot que la machine comprend, puis Entrée : la réponse s'affiche en dessous. Tout le reste de Silex marche sans lui."),
                Say("Par où commencer", "Tapez help puis Entrée : la liste des commandes s'affiche. Si une commande ne s'arrête pas, maintenez Ctrl et appuyez sur C."),
                Say("Relire", "Tournez la molette pour remonter dans ce qui est déjà passé, et dans l'autre sens pour revenir en bas."),
                Say("Copier", "Glissez la souris sur le texte, puis Ctrl+Maj+C pour le copier et Ctrl+Maj+V pour le coller. Sans Maj, Ctrl+C arrête la commande au lieu de copier."),
            ],
            intermediate: &[
                Table("Commandes", &[
                    ("help", "liste les commandes"),
                    ("Ctrl+C", "arrête la commande en cours"),
                    ("Ctrl+D", "termine la session"),
                ]),
                Table("Défiler", &[
                    ("Molette", "quelques lignes par cran"),
                    ("Maj+Page", "une page"),
                    ("Maj+Début, Fin", "début de l'historique, retour en bas"),
                ]),
                Table("Copier", &[
                    ("Glisser", "choisir du texte"),
                    ("Ctrl+Maj+C", "copier"),
                    ("Ctrl+Maj+V", "coller ; ou clic du milieu"),
                ]),
            ],
            expert: &[
                Table("Clavier et souris", &[
                    ("help", "commandes intégrées"),
                    ("Ctrl+Maj+C, V", "copier, coller (encadré si demandé)"),
                    ("Clic du milieu", "coller"),
                    ("Maj+Page", "page moins une ligne"),
                    ("Maj+Début, Fin", "haut de l'historique, écran vivant"),
                    ("Maj+glisser", "choisir même si le programme suit la souris"),
                ]),
                Table("Émulation", &[
                    ("Type", "VT/xterm, 16, 256 et 24 bits de couleurs"),
                    ("Écran alternatif", "pas d'historique ; molette : trois flèches par cran"),
                    ("Historique", "2 000 lignes et 3 Mio au plus par fenêtre"),
                    ("Verrouillage", "programme fermé, écran et historique effacés"),
                ]),
            ],
        },
        monitor: Levels {
            novice: &[
                Say("À quoi ça sert", "Moniteur montre à quel point votre machine travaille en ce moment. Vous pouvez tout regarder sans risque : rien ne se change ici."),
                Say("Lire les courbes", "Une courbe haute veut dire que la machine est très occupée. C'est normal pendant un gros travail ; si cela dure sans raison, cherchez le programme responsable."),
                Say("Trouver ce qui ralentit", "Cliquez sur « Processus », en haut : c'est la liste des programmes en marche. Choisissez-en un, puis Entrée pour en savoir plus et Échap pour revenir."),
            ],
            intermediate: &[
                Table("Clavier", &[
                    ("Tab", "vue d'ensemble, processus"),
                    ("Gauche, Droite", "durée montrée, ou colonne de tri"),
                    ("R", "inverser le tri"),
                    ("Entrée, Échap", "détail d'un processus, retour"),
                ]),
                Say("Mesures", "Relevées une fois par seconde. Un bandeau le dit quand elles sont simulées."),
            ],
            expert: &[
                Table("Clavier", &[
                    ("Tab, Maj+Tab", "vue d'ensemble, processus"),
                    ("Gauche, Droite", "60 s, 5 min, 1 h ; processus : colonne de tri"),
                    ("R", "inverser le tri"),
                    ("Entrée", "détail"),
                    ("Échap, Retour", "liste"),
                ]),
                Table("Mesures", &[
                    ("Période", "1 s ; un réveil du bureau par seconde"),
                    ("Grandeurs", "processeur par cœur, mémoire par usage, réseau, disque, interruptions, appels IPC"),
                    ("Sans service", "source simulée, annoncée par un bandeau"),
                ]),
            ],
        },
        journal: Levels {
            novice: &[
                Say("À quoi ça sert", "Cette fenêtre montre ce que votre machine note de son travail, ligne après ligne. Elle se lit seulement : rien ne s'y écrit."),
                Say("Relire", "Tournez la molette pour remonter dans ce qui est déjà passé, et dans l'autre sens pour revenir en bas."),
                Say("Copier", "Glissez la souris sur le texte, puis Ctrl+Maj+C. C'est utile pour montrer un message à quelqu'un qui vous aide."),
            ],
            intermediate: &[
                Say("Contenu", "Le journal du système, en lecture seule : aucun programme ne tourne ici, la frappe est ignorée."),
                Table("Défiler et copier", &[
                    ("Molette", "quelques lignes par cran"),
                    ("Maj+Page", "une page"),
                    ("Maj+Début, Fin", "début de l'historique, retour en bas"),
                    ("Ctrl+Maj+C", "copier le texte choisi en glissant"),
                ]),
            ],
            expert: &[
                Table("Source", &[
                    ("Service", "journal du système, lecture seule ; frappe ignorée"),
                    ("Contrôles", "montrés (^[), jamais exécutés"),
                    ("Historique", "2 000 lignes et 3 Mio au plus par fenêtre"),
                ]),
                Table("Clavier", &[
                    ("Ctrl+Maj+C", "copier"),
                    ("Maj+Page", "page moins une ligne"),
                    ("Maj+Début, Fin", "haut de l'historique, écran vivant"),
                ]),
            ],
        },
        echo: Levels {
            novice: &[
                Say("À quoi ça sert", "Aucun programme ne tourne dans cette fenêtre : ce que vous tapez s'affiche, et c'est tout. Elle sert à essayer le clavier."),
                Say("Copier", "Glissez la souris sur le texte, puis Ctrl+Maj+C pour le copier et Ctrl+Maj+V pour le coller."),
                Say("Finir", "Fermez la fenêtre par la croix, en haut."),
            ],
            intermediate: &[
                Say("Contenu", "Une session d'écho : aucun programme, aucune commande. Ce que vous tapez s'affiche."),
                Table("Clavier", &[
                    ("Ctrl+C", "abandonne la ligne"),
                    ("Ctrl+D", "ligne vide : termine la session"),
                    ("Ctrl+Maj+C, V", "copier, coller"),
                ]),
            ],
            expert: &[
                Table("Session", &[
                    ("Programme", "aucun ; discipline de ligne interne"),
                    ("Ligne", "4 096 octets au plus ; séquences des touches spéciales ignorées"),
                    ("Ctrl+C", "abandonne la ligne"),
                    ("Ctrl+D", "ligne vide : fin"),
                    ("Ctrl+Maj+C, V", "copier, coller"),
                ]),
            ],
        },
        foot: Levels {
            novice: "Pour des explications plus complètes, changez de niveau dans Réglages, page Général.",
            intermediate: "Niveau de détail : Réglages, page Général.",
            expert: "Niveau : bureau.niveau (Réglages, Général)",
        },
    };
}

/// L'application de rang `app` a-t-elle une aide ?
pub(crate) const fn exists(app: usize) -> bool {
    TEXTS.of(app).is_some()
}

/// L'aide de l'application `app`, selon ce que sa fenêtre dit d'elle ; seul
/// le Terminal en a plusieurs, et tout autre numéro vaut la sienne.
pub(crate) const fn guide_of(app: usize, variant: u8) -> usize {
    match (app, variant) {
        (TERMINAL, SHOWS_JOURNAL) => JOURNAL,
        (TERMINAL, SHOWS_ECHO) => ECHO,
        _ => app,
    }
}

/// La fenêtre d'aide d'une application.
pub(crate) struct HelpApp {
    guide: &'static Guide,
    level: Rc<Cell<Level>>,
    /// Le niveau montré.
    shown: Level,
    area: WidgetId,
    ask: Option<ClientRequest>,
}

impl HelpApp {
    /// Bâtit l'aide de l'application `app` dans `ui` ; `None` : elle n'en a
    /// pas.
    pub(crate) fn open(
        ui: &mut Ui<'static, 'static>,
        app: usize,
        level: Rc<Cell<Level>>,
    ) -> Result<Option<Self>, UiError> {
        let Some(guide) = TEXTS.of(app) else {
            return Ok(None);
        };
        let root = ui.root();
        let area = ScrollArea::add(ui, root)?;
        let mut style = ui.style(area)?;
        style.gap = Space::L;
        style.height = Dim::Fill(1);
        ui.set_style(area, style)?;
        let shown = level.get();
        let mut help = Self {
            guide,
            level,
            shown,
            area,
            ask: None,
        };
        help.fill(ui)?;
        let mut work = ui.default_work();
        ui.set_focus(Some(area), false, &mut work)?;
        Ok(Some(help))
    }

    /// Montre l'aide au niveau courant, depuis le haut.
    fn fill(&mut self, ui: &mut Ui<'static, 'static>) -> Result<(), UiError> {
        self.shown = self.level.get();
        let kids: Vec<WidgetId> = ui.children(self.area).collect();
        for kid in kids {
            let _ = ui.remove(kid);
        }
        let stack = |ui: &mut Ui<'static, 'static>, parent, axis, gap| {
            let mut style = Style::new(Layout::Stack(axis));
            style.gap = gap;
            ui.add(parent, style, Group::default())
        };
        for part in self.guide.at(self.shown) {
            let group = stack(ui, self.area, Axis::Vertical, Space::S)?;
            match part {
                Say(title, text) => {
                    Label::add(ui, group, title, font::CORPS_FORT, Token::Texte)?;
                    Label::add(ui, group, &guide::spaced(text), font::CORPS, Token::Texte)?;
                }
                Table(title, rows) => {
                    Label::add(ui, group, title, font::CORPS_FORT, Token::Texte)?;
                    for (key, effect) in *rows {
                        let row = stack(ui, group, Axis::Horizontal, Space::M)?;
                        let key = Label::add(ui, row, key, font::CORPS, Token::Texte)?;
                        let mut style = ui.style(key)?;
                        style.width = Dim::Px(Fixed::from_int(KEYS));
                        ui.set_style(key, style)?;
                        let effect = Label::add(
                            ui,
                            row,
                            &guide::spaced(effect),
                            font::CORPS,
                            Token::TexteDoux,
                        )?;
                        let mut style = ui.style(effect)?;
                        style.width = Dim::Fill(1);
                        ui.set_style(effect, style)?;
                    }
                }
            }
        }
        let foot = TEXTS.foot.at(self.shown);
        Label::add(ui, self.area, foot, font::CORPS, Token::TexteDoux)?;
        let _ = ui.set_scroll(self.area, 0);
        Ok(())
    }
}

impl App for HelpApp {
    /// Des textes d'aide.
    fn exposure(&self) -> Exposure {
        Exposure::Shareable
    }

    fn input(&mut self, _ui: &mut Ui<'static, 'static>, input: Input) -> bool {
        if let Input::KeyDown(Key::Escape, mods) = input
            && !(mods.ctrl || mods.alt || mods.logo)
        {
            self.ask = Some(ClientRequest::Close);
            return true;
        }
        false
    }

    fn action(&mut self, _ui: &mut Ui<'static, 'static>, _action: Action) {}

    fn request(&mut self) -> Option<ClientRequest> {
        self.ask.take()
    }

    /// Le niveau a changé dans « Réglages » : l'aide se réécrit.
    fn tick(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        if self.level.get() == self.shown {
            return false;
        }
        // Une aide qui manque de budget reste à moitié bâtie.
        let _ = self.fill(ui);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::ABOUT;

    const HELPED: [usize; 8] = [
        NOTES, FILES, HARDWARE, SETTINGS, TERMINAL, MONITOR, JOURNAL, ECHO,
    ];

    /// Tout ce qu'une aide dit à un niveau, bout à bout.
    fn all(app: usize, level: Level) -> alloc::string::String {
        let mut out = alloc::string::String::new();
        for part in TEXTS.of(app).unwrap().at(level) {
            let (title, rows): (_, &[_]) = match part {
                Say(title, text) => (title, &[("", *text)]),
                Table(title, rows) => (title, rows),
            };
            for t in core::iter::once(*title).chain(rows.iter().flat_map(|r| [r.0, r.1])) {
                out.push_str(t);
                out.push('\n');
            }
        }
        out
    }

    /// Chaque application du bureau a son aide, écrite trois fois ; au
    /// novice, en phrases et sans jargon.
    #[test]
    fn every_application_is_explained_at_three_levels() {
        assert!(!exists(ABOUT));
        for app in HELPED {
            assert!(exists(app));
            let texts = Level::ALL.map(|l| all(app, l));
            assert!(texts.iter().all(|t| t.len() > 80), "{app}");
            assert!(texts[0] != texts[1] && texts[1] != texts[2], "{app}");
            let novice = TEXTS.of(app).unwrap().novice;
            for part in novice {
                assert!(matches!(part, Say(_, t) if t.ends_with('.')), "{part:?}");
            }
            for word in [
                "processus",
                "service",
                "Mio",
                "IPC",
                "PCI",
                "volume",
                "xterm",
            ] {
                assert!(!texts[0].contains(word), "{app} : « {word} »");
            }
        }
    }

    /// Ce que l'aide promet est ce que l'application fait : Notes garde ce qui
    /// n'est pas enregistré, l'échelle se confirme, et « Rétablir » ne touche
    /// ni au clavier ni au reste.
    #[test]
    fn the_help_promises_only_what_is_true() {
        assert!(all(NOTES, Level::Expert).contains("non confirmé : gardé en mémoire"));
        let settings = all(SETTINGS, Level::Novice);
        assert!(settings.contains("dix secondes"));
        assert!(!settings.contains("rien d'autre n'est à valider"));
        assert!(!settings.contains("remettent tout"));
        for level in Level::ALL {
            assert!(all(SETTINGS, level).contains("Silex + L"), "{level:?}");
        }
    }

    /// Une fenêtre sans programme n'a ni commandes ni session à terminer.
    #[test]
    fn a_window_without_a_program_promises_no_command() {
        for level in Level::ALL {
            for app in [JOURNAL, ECHO] {
                let text = all(app, level);
                assert!(!text.contains("help"), "{app} {level:?}");
                assert!(text.contains("Ctrl+Maj+C"), "{app} {level:?}");
            }
            assert!(!all(JOURNAL, level).contains("Ctrl+D"), "{level:?}");
        }
    }

    /// Le Terminal dit à chacun comment lister les commandes, défiler et
    /// copier.
    #[test]
    fn the_terminal_help_says_the_essentials() {
        for level in Level::ALL {
            let text = all(TERMINAL, level);
            for word in ["help", "Ctrl+Maj+C", "olette"] {
                assert!(text.contains(word), "{level:?} : {word}");
            }
        }
    }
}
