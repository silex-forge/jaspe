//! Raccourcis globaux du bureau, **déclarés** : la touche Silex (Super
//! appuyée seule) ouvre et ferme le lanceur, Alt-Tab parcourt les fenêtres.
//!
//! Jaspe expose l'automate et ses événements ; le compositeur, qui seul
//! voit les touches brutes (modificateurs compris), le nourrit et câble les
//! actions. Chaque verdict dit aussi si la touche peut être livrée à
//! l'application au premier plan : **un raccourci global ne l'est jamais**
//! (ni l'appui ni le relâchement de Super, ni le Tab d'un Alt-Tab, ni rien
//! tant que le sélecteur est ouvert).
//!
//! Aucune horloge, aucune allocation : trois booléens et un état.

/// Touche brute, telle que le compositeur la voit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawKey {
    /// Touche Silex (Super, « logo »), gauche ou droite.
    Silex,
    /// Alt, gauche ou droite.
    Alt,
    /// Maj, gauche ou droite.
    Shift,
    /// Tab.
    Tab,
    /// Échap.
    Escape,
    /// Toute autre touche.
    Other,
}

/// Action globale à câbler par le compositeur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalAction {
    /// Ouvrir le lanceur, ou le fermer s'il est ouvert (touche Silex
    /// appuyée puis relâchée seule ; le bouton-logo du panneau fait de
    /// même).
    ToggleLauncher,
    /// Ouvrir le sélecteur, curseur sur la fenêtre d'avant (premier Tab,
    /// Alt tenu) ; avec Maj, sur la dernière.
    SwitcherOpen {
        /// Maj tenue : partir vers l'arrière.
        backward: bool,
    },
    /// Fenêtre suivante (Tab, Alt tenu).
    SwitcherNext,
    /// Fenêtre précédente (Maj+Tab, Alt tenu).
    SwitcherPrevious,
    /// Valider la fenêtre choisie (Alt relâché).
    SwitcherCommit,
    /// Fermer le sélecteur sans changer de fenêtre (Échap, ou perte du
    /// clavier).
    SwitcherCancel,
}

/// Verdict d'une touche : l'action éventuelle, et si l'application au
/// premier plan peut la recevoir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// Action à câbler.
    pub action: Option<GlobalAction>,
    /// La touche peut être livrée à l'application.
    pub deliver: bool,
}

impl Verdict {
    const PASS: Self = Self {
        action: None,
        deliver: true,
    };
    const SWALLOW: Self = Self {
        action: None,
        deliver: false,
    };
    const fn act(action: GlobalAction) -> Self {
        Self {
            action: Some(action),
            deliver: false,
        }
    }
}

/// Automate des raccourcis globaux.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GlobalKeys {
    silex: bool,
    /// Rien d'autre n'a été touché depuis l'appui de la touche Silex.
    silex_alone: bool,
    alt: bool,
    shift: bool,
    switching: bool,
    /// Le Tab d'un Alt-Tab est enfoncé : son relâchement est avalé aussi.
    tab_held: bool,
}

impl GlobalKeys {
    /// Automate au repos.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            silex: false,
            silex_alone: false,
            alt: false,
            shift: false,
            switching: false,
            tab_held: false,
        }
    }

    /// Le sélecteur est ouvert (Alt tenu après un Tab).
    #[must_use]
    pub const fn switching(&self) -> bool {
        self.switching
    }

    /// Le sélecteur a été fermé autrement que par le clavier global (Entrée,
    /// clic) : le prochain Alt+Tab le rouvre.
    pub const fn end_switching(&mut self) {
        self.switching = false;
    }

    /// La touche Silex est enfoncée.
    #[must_use]
    pub const fn silex_held(&self) -> bool {
        self.silex
    }

    /// Une touche est appuyée (`pressed`) ou relâchée. Une répétition
    /// automatique se donne comme un nouvel appui.
    pub fn key(&mut self, key: RawKey, pressed: bool) -> Verdict {
        match (key, pressed) {
            (RawKey::Silex, true) => {
                // Une répétition ne rend pas la touche « seule » à nouveau.
                if !self.silex {
                    self.silex = true;
                    self.silex_alone = !self.switching && !self.alt;
                }
                Verdict::SWALLOW
            }
            (RawKey::Silex, false) => {
                let alone = self.silex && self.silex_alone;
                self.silex = false;
                self.silex_alone = false;
                if alone {
                    Verdict::act(GlobalAction::ToggleLauncher)
                } else {
                    Verdict::SWALLOW
                }
            }
            (RawKey::Alt, true) => {
                self.silex_alone = false;
                self.alt = true;
                self.pass()
            }
            (RawKey::Alt, false) => {
                self.alt = false;
                if self.switching {
                    self.switching = false;
                    Verdict::act(GlobalAction::SwitcherCommit)
                } else {
                    self.pass()
                }
            }
            (RawKey::Shift, down) => {
                self.silex_alone = false;
                self.shift = down;
                self.pass()
            }
            (RawKey::Tab, true) if self.alt && !self.silex => {
                self.tab_held = true;
                if self.switching {
                    Verdict::act(if self.shift {
                        GlobalAction::SwitcherPrevious
                    } else {
                        GlobalAction::SwitcherNext
                    })
                } else {
                    self.switching = true;
                    Verdict::act(GlobalAction::SwitcherOpen {
                        backward: self.shift,
                    })
                }
            }
            (RawKey::Tab, false) if self.tab_held => {
                self.tab_held = false;
                Verdict::SWALLOW
            }
            (RawKey::Escape, true) if self.switching => {
                self.switching = false;
                Verdict::act(GlobalAction::SwitcherCancel)
            }
            (_, true) => {
                self.silex_alone = false;
                self.pass()
            }
            (_, false) => self.pass(),
        }
    }

    /// Un bouton du pointeur est pressé : la touche Silex n'est plus
    /// « seule » (Silex+clic déplace une fenêtre, il n'ouvre pas le
    /// lanceur).
    pub const fn pointer(&mut self) {
        self.silex_alone = false;
    }

    /// Le clavier est perdu (verrouillage, changement de session) : tout
    /// est relâché ; un sélecteur ouvert est annulé.
    pub fn reset(&mut self) -> Option<GlobalAction> {
        let was = self.switching;
        *self = Self::new();
        was.then_some(GlobalAction::SwitcherCancel)
    }

    /// Hors raccourci : livrée, sauf si le sélecteur est ouvert ou si la
    /// touche Silex est tenue (Silex+touche est réservé au système).
    const fn pass(&self) -> Verdict {
        if self.switching || self.silex {
            Verdict::SWALLOW
        } else {
            Verdict::PASS
        }
    }
}
