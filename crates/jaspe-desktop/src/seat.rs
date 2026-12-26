//! Le poste : il reçoit les entrées brutes du clavier et du pointeur et
//! décide de leur sort, sans rien dessiner. Les raccourcis globaux
//! (touche Silex, Alt-Tab) passent d'abord par l'automate
//! [`GlobalKeys`] : ce qu'il avale n'est **jamais** livré à une
//! application. Le reste va à la fenêtre qui a le clavier, à celle que le
//! pointeur survole ou a saisie, au panneau, ou à la surface ouverte
//! par-dessus le bureau (lanceur, sélecteur), qui est modale.
//!
//! Le poste tient la pile des fenêtres ([`Stack`]) et la manœuvre :
//! un clic passe la fenêtre devant, la barre de titre la déplace, les
//! bords la redimensionnent, ses trois boutons la réduisent, l'agrandissent
//! ou demandent sa fermeture. Ce qu'il décide sort en événements
//! ([`Event`]), dans une file bornée que l'appelant vide.

use alloc::vec::Vec;

use jaspe_geom::{Point, Rect, Region, Size};
use jaspe_ui::{Button, Dir, GlobalAction, GlobalKeys, Input, Key, Mods, RawKey};

use crate::stack::{FrameButton, Grip, Stack, WindowId, Zone};

/// Événements en attente au plus : au-delà, les plus récents sont perdus
/// et comptés ([`Seat::lost_events`]).
pub const MAX_EVENTS: usize = 256;
/// Largeur du panneau (px), charte 6.2.
pub const PANEL: u32 = 56;
/// Pas d'un déplacement ou d'un redimensionnement au clavier (px) : celui
/// de la cascade des fenêtres.
pub const KEY_STEP: i32 = 32;

/// Touche, telle que le pilote du clavier la donne au compositeur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    /// Ce que l'automate des raccourcis globaux en voit.
    pub raw: RawKey,
    /// Touche traduite par la disposition du clavier ; `None` pour un
    /// modificateur seul.
    pub key: Option<Key>,
    /// Appuyée (répétition comprise) ou relâchée.
    pub pressed: bool,
    /// Modificateurs tenus.
    pub mods: Mods,
}

/// Entrée brute, en pixels de l'écran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawInput {
    /// Le pointeur bouge.
    PointerMove(Point),
    /// Un bouton est enfoncé.
    PointerDown(Point, Button),
    /// Un bouton est relâché.
    PointerUp(Point, Button),
    /// Molette (crans en pixels, comme [`Input::Wheel`]).
    Wheel {
        /// Position du pointeur.
        at: Point,
        /// Défilement horizontal.
        dx: i32,
        /// Défilement vertical.
        dy: i32,
    },
    /// Touche appuyée ou relâchée.
    Key(KeyEvent),
    /// Texte saisi (un caractère, après composition).
    Text(char),
    /// Le clavier est perdu (verrouillage, changement de session).
    KeyboardLost,
}

/// Ce qu'une application reçoit du compositeur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientEvent {
    /// Entrée, en pixels de sa zone cliente ([`Input::Blur`] : elle perd
    /// le clavier).
    Input(Input),
    /// Elle reçoit le clavier.
    Focused,
    /// Sa zone cliente change de taille.
    Resized(Size),
    /// Le bouton de fermeture a été activé : à elle de répondre.
    CloseRequested,
}

/// Décision du poste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// À livrer à une application.
    Client {
        /// Fenêtre destinataire.
        window: WindowId,
        /// Ce qu'elle reçoit.
        event: ClientEvent,
    },
    /// Entrée du panneau, en pixels du panneau.
    Panel(Input),
    /// Entrée de la surface ouverte par-dessus le bureau, en pixels de
    /// l'écran.
    Overlay(Input),
    /// Raccourci global reconnu (le mode du poste a déjà changé).
    Global(GlobalAction),
    /// L'arrêt de la machine est demandé au clavier (Silex + Maj + Q).
    PowerOff,
    /// L'aide de l'application de cette fenêtre est demandée (bouton « ? »,
    /// ou Silex + H).
    Help(WindowId),
    /// Le verrouillage est demandé au clavier (Silex + L), quoi qu'il y ait à
    /// l'écran.
    Lock,
}

/// Ce qui est ouvert par-dessus le bureau.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Rien : les fenêtres reçoivent les entrées.
    #[default]
    Normal,
    /// Le lanceur d'applications.
    Launcher,
    /// Le sélecteur Alt-Tab.
    Switcher,
}

/// État de la décoration d'une fenêtre, pour qui la dessine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chrome {
    /// Elle a le clavier.
    pub active: bool,
    /// Elle est agrandie.
    pub maximized: bool,
    /// Surface du système : seul le bouton de fermeture existe.
    pub fixed: bool,
    /// L'application a une aide : le bouton « ? » est là.
    pub help: bool,
    /// Bouton survolé.
    pub hover: Option<FrameButton>,
    /// Bouton enfoncé (pointeur dessus).
    pub pressed: Option<FrameButton>,
}

/// Saisie du pointeur : ce qu'un bouton enfoncé a commencé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grab {
    Move {
        id: WindowId,
        dx: i32,
        dy: i32,
    },
    Resize {
        id: WindowId,
        grip: Grip,
        from: Rect,
        at: Point,
    },
    Button {
        id: WindowId,
        button: FrameButton,
    },
    Client {
        id: WindowId,
    },
    Panel,
    Overlay,
    /// Appui dans le vide (fond du bureau, bouton secondaire sur une
    /// décoration) : rien ne suit.
    Void,
}

/// Ce que le pointeur survole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hover {
    Nothing,
    Panel,
    Overlay,
    Window(WindowId, Zone),
}

/// Le poste.
#[derive(Clone, Debug)]
pub struct Seat {
    stack: Stack,
    screen: Size,
    keys: GlobalKeys,
    /// La touche Silex seule ouvre-t-elle le lanceur ?
    launcher_key: bool,
    mode: Mode,
    grab: Option<(Grab, Button)>,
    hover: Hover,
    pointer: Option<Point>,
    /// Fenêtre à qui le clavier a été annoncé.
    told: Option<WindowId>,
    events: Vec<Event>,
    lost: u32,
    /// Un secret se tape ([`Seat::guard_secret`]).
    secret: bool,
}

fn px(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

/// Rectangle du panneau et zone des fenêtres d'un écran.
fn split(screen: Size, dir: Dir) -> (Rect, Rect) {
    let (w, h) = (px(screen.width), px(screen.height));
    let p = px(PANEL).min(w);
    match dir {
        Dir::Ltr => (Rect::from_ltrb(0, 0, p, h), Rect::from_ltrb(p, 0, w, h)),
        Dir::Rtl => (
            Rect::from_ltrb(w.saturating_sub(p), 0, w, h),
            Rect::from_ltrb(0, 0, w.saturating_sub(p), h),
        ),
    }
}

impl Seat {
    /// Poste d'un écran de taille `screen`, panneau côté début.
    #[must_use]
    pub fn new(screen: Size, dir: Dir) -> Self {
        Self {
            stack: Stack::new(split(screen, dir).1, dir),
            screen,
            keys: GlobalKeys::new(),
            launcher_key: true,
            mode: Mode::Normal,
            grab: None,
            hover: Hover::Nothing,
            pointer: None,
            told: None,
            events: Vec::new(),
            lost: 0,
            secret: false,
        }
    }

    /// La pile des fenêtres.
    #[must_use]
    pub const fn stack(&self) -> &Stack {
        &self.stack
    }

    /// Taille de l'écran.
    #[must_use]
    pub const fn screen(&self) -> Size {
        self.screen
    }

    /// Rectangle du panneau.
    #[must_use]
    pub fn panel_rect(&self) -> Rect {
        split(self.screen, self.stack.dir()).0
    }

    /// Ce qui est ouvert par-dessus le bureau.
    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.mode
    }

    /// La touche Silex seule ouvre (et ferme) le lanceur, ou non ; ses
    /// raccourcis avec d'autres touches restent.
    pub const fn set_launcher_key(&mut self, on: bool) {
        self.launcher_key = on;
    }

    /// Automate des raccourcis globaux (lecture).
    #[must_use]
    pub const fn keys(&self) -> &GlobalKeys {
        &self.keys
    }

    /// Dernière position connue du pointeur.
    #[must_use]
    pub const fn pointer(&self) -> Option<Point> {
        self.pointer
    }

    /// L'écran change de taille ou de sens.
    pub fn set_screen(&mut self, screen: Size, dir: Dir) {
        self.screen = screen;
        let sizes = self.client_sizes();
        self.stack.set_area(split(screen, dir).1, dir);
        self.tell_resized(&sizes);
        self.settle();
    }

    /// Ouvre ou ferme une surface par-dessus le bureau (le lanceur congédié
    /// par Échap, par exemple). Une saisie en cours est abandonnée ; les
    /// applications perdent le clavier tant que la surface est ouverte.
    ///
    /// Rend `false`, sans rien changer, si une surface du système est là
    /// ([`Seat::guarded`]) : rien ne s'ouvre par-dessus elle, d'où que
    /// vienne la demande (raccourci, panneau, session).
    pub fn set_mode(&mut self, mode: Mode) -> bool {
        if self.mode == mode {
            return true;
        }
        if mode != Mode::Normal && self.guarded() {
            return false;
        }
        self.grab = None;
        self.leave();
        // Fermé par Entrée ou un clic, Alt encore tenu : le moteur doit
        // rouvrir au prochain Tab, pas avancer.
        if self.mode == Mode::Switcher {
            self.keys.end_switching();
        }
        self.mode = mode;
        self.settle();
        true
    }

    /// Abandonne la saisie du pointeur : ce qui était pressé l'apprend
    /// ([`Input::Blur`]) et son relâchement n'arrivera pas. La fenêtre qui a
    /// le clavier le perd, puis le reprend.
    pub fn interrupt(&mut self) {
        match self.grab.take() {
            Some((Grab::Panel, _)) => self.push(Event::Panel(Input::Blur)),
            Some((Grab::Overlay, _)) => self.push(Event::Overlay(Input::Blur)),
            Some((Grab::Client { id }, _)) if self.told != Some(id) => {
                self.client(id, ClientEvent::Input(Input::Blur));
            }
            Some((Grab::Button { id, .. }, _)) => self.stack.touch_bar(id),
            _ => {}
        }
        if let Some(old) = self.told.take() {
            self.client(old, ClientEvent::Input(Input::Blur));
        }
        self.settle();
    }

    /// La fenêtre qui a le clavier y reçoit un secret (ou plus) : tant que
    /// c'est vrai, les « ? » ne répondent pas.
    pub fn guard_secret(&mut self, typing: bool) {
        self.secret = typing;
    }

    /// Une surface du système (déverrouillage, confirmation) est ouverte :
    /// le lanceur et le sélecteur ne s'ouvrent pas, aucune fenêtre ne
    /// s'agrandit, et le clavier est à elle.
    #[must_use]
    pub fn guarded(&self) -> bool {
        self.stack.has_system()
    }

    /// Ouvre une fenêtre ([`Stack::open`]) : elle passe devant et reçoit
    /// le clavier.
    pub fn open(&mut self, size: Size, min: Size) -> Option<WindowId> {
        let id = self.stack.open(size, min)?;
        self.settle();
        Some(id)
    }

    /// Ouvre une surface du système ([`Stack::open_fixed`]) ; le lanceur ou
    /// le sélecteur ouvert se ferme, sans rien choisir, et la saisie en
    /// cours (une fenêtre qu'on déplace) est lâchée.
    pub fn open_fixed(&mut self, size: Size, min: Size) -> Option<WindowId> {
        let id = self.stack.open_fixed(size, min)?;
        // En mode normal, `set_mode` ne fait rien : lâcher la saisie ici.
        self.grab = None;
        self.leave();
        self.set_mode(Mode::Normal);
        self.settle();
        Some(id)
    }

    /// Ferme une fenêtre ([`Stack::close`]).
    pub fn close(&mut self, id: WindowId) -> bool {
        if self.grab.is_some_and(|(g, _)| grabbed(g) == Some(id)) {
            self.grab = None;
        }
        if matches!(self.hover, Hover::Window(w, _) if w == id) {
            self.hover = Hover::Nothing;
        }
        if self.told == Some(id) {
            self.told = None;
        }
        let closed = self.stack.close(id);
        self.settle();
        closed
    }

    /// Passe une fenêtre devant et lui donne le clavier ([`Stack::focus`]).
    pub fn focus(&mut self, id: WindowId) -> bool {
        let done = self.stack.focus(id);
        self.settle();
        done
    }

    /// Donne ou retire son aide à une fenêtre ([`Stack::set_help`]).
    pub fn set_help(&mut self, id: WindowId, help: bool) {
        self.stack.set_help(id, help);
    }

    /// Réduit une fenêtre ([`Stack::minimize`]).
    pub fn minimize(&mut self, id: WindowId) -> bool {
        let done = self.stack.minimize(id);
        self.settle();
        done
    }

    /// Agrandit une fenêtre ou lui rend sa taille
    /// ([`Stack::toggle_maximize`]) ; elle en est prévenue. Rend `false`
    /// tant qu'une surface du système est là ([`Seat::guarded`]).
    pub fn toggle_maximize(&mut self, id: WindowId) -> bool {
        let done = self.maximize(id);
        self.settle();
        done
    }

    fn maximize(&mut self, id: WindowId) -> bool {
        if self.guarded() {
            return false;
        }
        let sizes = self.client_sizes();
        let done = self.stack.toggle_maximize(id);
        self.tell_resized(&sizes);
        done
    }

    /// La zone cliente de la fenêtre ne peut pas dépasser `client`
    /// ([`Stack::shrink`]) ; elle en est prévenue.
    pub(crate) fn shrink(&mut self, id: WindowId, client: Size) {
        let sizes = self.client_sizes();
        self.stack.shrink(id, client);
        self.tell_resized(&sizes);
        self.settle();
    }

    /// État de la décoration de la fenêtre.
    #[must_use]
    pub fn chrome(&self, id: WindowId) -> Option<Chrome> {
        if !self.stack.contains(id) {
            return None;
        }
        let over = match self.hover {
            Hover::Window(w, Zone::Button(b)) if w == id => Some(b),
            _ => None,
        };
        let held = match self.grab {
            Some((Grab::Button { id: w, button }, _)) if w == id => Some(button),
            _ => None,
        };
        Some(Chrome {
            active: self.told == Some(id),
            maximized: self.stack.is_maximized(id),
            fixed: self.stack.is_fixed(id),
            help: self.stack.has_help(id),
            // Pendant un appui, seul le bouton enfoncé réagit.
            hover: if self.grab.is_some() { None } else { over },
            pressed: held.filter(|b| over == Some(*b)),
        })
    }

    /// Rend et vide la région de l'écran abîmée par les fenêtres.
    pub fn take_damage(&mut self) -> Region {
        self.stack.take_damage()
    }

    /// Vide la file des événements.
    pub fn drain(&mut self) -> impl Iterator<Item = Event> + '_ {
        self.events.drain(..)
    }

    /// Événements perdus faute de place dans la file.
    #[must_use]
    pub const fn lost_events(&self) -> u32 {
        self.lost
    }

    /// Reçoit une entrée brute.
    pub fn handle(&mut self, input: RawInput) {
        match input {
            RawInput::Key(k) => self.key(k),
            RawInput::Text(c) => {
                // Un caractère saisi pendant un raccourci global n'est à
                // personne.
                if !self.keys.switching() && !self.keys.silex_held() {
                    self.typed(Input::Text(c));
                }
            }
            RawInput::KeyboardLost => {
                if let Some(a) = self.keys.reset() {
                    self.global(a);
                }
            }
            RawInput::PointerMove(p) => self.pointer_move(p),
            RawInput::PointerDown(p, b) => self.pointer_down(p, b),
            RawInput::PointerUp(p, b) => self.pointer_up(p, b),
            RawInput::Wheel { at, dx, dy } => self.wheel(at, dx, dy),
        }
        self.settle();
    }

    fn push(&mut self, event: Event) {
        if self.events.len() >= MAX_EVENTS {
            self.lost = self.lost.saturating_add(1);
        } else {
            self.events.push(event);
        }
    }

    fn client(&mut self, window: WindowId, event: ClientEvent) {
        if self.stack.contains(window) {
            self.push(Event::Client { window, event });
        }
    }

    /// Point de l'écran dans la zone cliente de la fenêtre.
    fn local(&self, id: WindowId, p: Point) -> Point {
        let o = self
            .stack
            .client_rect(id)
            .map_or(Point::ORIGIN, |r| r.origin());
        p.offset(o.x.saturating_neg(), o.y.saturating_neg())
    }

    fn in_panel(&self, p: Point) -> Point {
        let o = self.panel_rect().origin();
        p.offset(o.x.saturating_neg(), o.y.saturating_neg())
    }

    fn key(&mut self, k: KeyEvent) {
        let verdict = self.keys.key(k.raw, k.pressed);
        // Touche Silex sans le lanceur (réglage) : elle reste avalée, et
        // le bouton-logo du panneau l'ouvre toujours.
        if let Some(a) = verdict.action
            && (self.launcher_key || a != GlobalAction::ToggleLauncher)
        {
            self.global(a);
        }
        // Verrouiller ne dépend de rien d'affiché : ni surface du système, ni
        // lanceur, ni absence de fenêtre.
        if k.pressed && self.keys.silex_held() && k.key == Some(Key::Char('l')) && !k.mods.shift {
            self.push(Event::Lock);
            return;
        }
        // Touche Silex tenue : les fenêtres se manœuvrent au clavier.
        if k.pressed
            && k.raw != RawKey::Silex
            && self.keys.silex_held()
            && self.mode == Mode::Normal
            && let Some(key) = k.key
        {
            self.manage(key, k.mods.shift);
        }
        // Un raccourci global n'est jamais livré ; un relâchement non plus
        // (les widgets ne connaissent que l'appui). Le sélecteur, lui, reçoit
        // ses touches de déplacement, que le moteur avale tant qu'il est
        // ouvert.
        if !(verdict.deliver || self.mode == Mode::Switcher) || !k.pressed {
            return;
        }
        if let Some(key) = k.key {
            let mods = Mods {
                logo: false,
                ..k.mods
            };
            self.typed(Input::KeyDown(key, mods));
        }
    }

    /// Manœuvre au clavier, la touche Silex tenue (jamais livrée à une
    /// application) : les flèches déplacent la fenêtre qui a le clavier de
    /// [`KEY_STEP`] px, Maj + flèches déplacent son coin bas droit, Entrée
    /// l'agrandit ou la restaure, R la réduit, Q demande sa fermeture, H
    /// ouvre son aide si elle en a une ;
    /// Maj + Q demande l'arrêt de la machine.
    fn manage(&mut self, key: Key, shift: bool) {
        if (key, shift) == (Key::Char('q'), true) {
            self.push(Event::PowerOff);
            return;
        }
        let Some(id) = self.stack.focused() else {
            return;
        };
        let step = match key {
            Key::Left => Some((KEY_STEP.saturating_neg(), 0)),
            Key::Right => Some((KEY_STEP, 0)),
            Key::Up => Some((0, KEY_STEP.saturating_neg())),
            Key::Down => Some((0, KEY_STEP)),
            _ => None,
        };
        match (key, step, shift) {
            (_, Some((dx, dy)), false) => {
                if let Some(r) = self.stack.rect(id) {
                    self.stack.move_to(id, r.origin().offset(dx, dy));
                }
            }
            (_, Some((dx, dy)), true) => {
                if let Some(r) = self.stack.rect(id) {
                    let sizes = self.client_sizes();
                    self.stack.resize(id, r, Grip { dx: 1, dy: 1 }, dx, dy);
                    self.tell_resized(&sizes);
                }
            }
            (Key::Enter, _, _) => self.press(id, FrameButton::Maximize),
            (Key::Char('r'), _, false) => self.press(id, FrameButton::Minimize),
            (Key::Char('q'), _, false) => self.press(id, FrameButton::Close),
            (Key::Char('h'), _, false) if self.stack.has_help(id) => {
                self.press(id, FrameButton::Help);
            }
            _ => {}
        }
    }

    /// Entrée du clavier : à la surface ouverte, sinon à la fenêtre qui a
    /// le clavier.
    fn typed(&mut self, input: Input) {
        match self.mode {
            Mode::Normal => {
                if let Some(w) = self.stack.focused() {
                    self.client(w, ClientEvent::Input(input));
                }
            }
            Mode::Launcher => self.push(Event::Overlay(input)),
            // Le sélecteur, ouvert par les raccourcis globaux, ne reçoit
            // que les touches qui déplacent ou valident le choix.
            Mode::Switcher => {
                if matches!(
                    input,
                    Input::KeyDown(
                        Key::Left | Key::Right | Key::Home | Key::End | Key::Enter,
                        _
                    )
                ) {
                    self.push(Event::Overlay(input));
                }
            }
        }
    }

    fn global(&mut self, action: GlobalAction) {
        let mode = match action {
            GlobalAction::ToggleLauncher => {
                if self.mode == Mode::Launcher {
                    Mode::Normal
                } else {
                    Mode::Launcher
                }
            }
            GlobalAction::SwitcherOpen { .. } => Mode::Switcher,
            GlobalAction::SwitcherNext | GlobalAction::SwitcherPrevious => self.mode,
            GlobalAction::SwitcherCommit | GlobalAction::SwitcherCancel => {
                if self.mode == Mode::Switcher {
                    Mode::Normal
                } else {
                    self.mode
                }
            }
        };
        if self.set_mode(mode) {
            self.push(Event::Global(action));
        } else {
            // Refusé : Alt encore tenu ne retient pas les touches de la
            // surface du système, et son relâchement ne valide rien.
            self.keys.end_switching();
        }
    }

    fn pointer_down(&mut self, p: Point, button: Button) {
        self.keys.pointer();
        self.pointer = Some(p);
        if let Some((grab, _)) = self.grab {
            // Un second bouton pendant une saisie suit la même route.
            match grab {
                Grab::Client { id } => {
                    let at = self.local(id, p);
                    self.client(id, ClientEvent::Input(Input::PointerDown(at, button)));
                }
                Grab::Panel => {
                    let at = self.in_panel(p);
                    self.push(Event::Panel(Input::PointerDown(at, button)));
                }
                Grab::Overlay => self.push(Event::Overlay(Input::PointerDown(p, button))),
                _ => {}
            }
            return;
        }
        self.hover_at(p);
        let grab = match self.hover {
            Hover::Overlay => {
                self.push(Event::Overlay(Input::PointerDown(p, button)));
                Grab::Overlay
            }
            Hover::Panel => {
                let at = self.in_panel(p);
                self.push(Event::Panel(Input::PointerDown(at, button)));
                Grab::Panel
            }
            Hover::Nothing => Grab::Void,
            // Un secret se tape : l'aide ne s'ouvrira pas, et son bouton ne
            // prend pas le clavier non plus.
            Hover::Window(_, Zone::Button(FrameButton::Help)) if self.secret => Grab::Void,
            Hover::Window(id, zone) => {
                // Un clic sur une fenêtre la passe devant, où qu'il tombe.
                self.stack.focus(id);
                let rect = self.stack.rect(id).unwrap_or(Rect::EMPTY);
                match (zone, button) {
                    (Zone::Client, _) => {
                        let at = self.local(id, p);
                        self.client(id, ClientEvent::Input(Input::PointerDown(at, button)));
                        Grab::Client { id }
                    }
                    (Zone::Title, Button::Primary) => Grab::Move {
                        id,
                        dx: p.x.saturating_sub(rect.x0()),
                        dy: p.y.saturating_sub(rect.y0()),
                    },
                    (Zone::Button(b), Button::Primary) => {
                        self.stack.touch_bar(id);
                        Grab::Button { id, button: b }
                    }
                    (Zone::Resize(grip), Button::Primary) => Grab::Resize {
                        id,
                        grip,
                        from: rect,
                        at: p,
                    },
                    _ => Grab::Void,
                }
            }
        };
        self.grab = Some((grab, button));
    }

    fn pointer_move(&mut self, p: Point) {
        self.pointer = Some(p);
        let Some((grab, _)) = self.grab else {
            self.hover_at(p);
            return;
        };
        match grab {
            Grab::Move { id, dx, dy } => {
                let to = Point::new(p.x.saturating_sub(dx), p.y.saturating_sub(dy));
                self.stack.move_to(id, to);
            }
            Grab::Resize { id, grip, from, at } => {
                let sizes = self.client_sizes();
                self.stack.resize(
                    id,
                    from,
                    grip,
                    p.x.saturating_sub(at.x),
                    p.y.saturating_sub(at.y),
                );
                self.tell_resized(&sizes);
            }
            Grab::Button { id, .. } => {
                // Le bouton enfoncé se relève quand le pointeur le quitte.
                let before = self.chrome(id);
                self.hover = self.target(p);
                if self.chrome(id) != before {
                    self.stack.touch_bar(id);
                }
            }
            Grab::Client { id } => {
                let at = self.local(id, p);
                self.client(id, ClientEvent::Input(Input::PointerMove(at)));
            }
            Grab::Panel => {
                let at = self.in_panel(p);
                self.push(Event::Panel(Input::PointerMove(at)));
            }
            Grab::Overlay => self.push(Event::Overlay(Input::PointerMove(p))),
            Grab::Void => {}
        }
    }

    fn pointer_up(&mut self, p: Point, button: Button) {
        self.pointer = Some(p);
        let Some((grab, held)) = self.grab else {
            return;
        };
        let ends = button == held;
        match grab {
            Grab::Client { id } => {
                let at = self.local(id, p);
                self.client(id, ClientEvent::Input(Input::PointerUp(at, button)));
            }
            Grab::Panel => {
                let at = self.in_panel(p);
                self.push(Event::Panel(Input::PointerUp(at, button)));
            }
            Grab::Overlay => self.push(Event::Overlay(Input::PointerUp(p, button))),
            Grab::Button { id, button: b } if ends => {
                self.stack.touch_bar(id);
                if self.stack.hit(p) == Some((id, Zone::Button(b))) {
                    self.grab = None;
                    self.press(id, b);
                }
            }
            _ => {}
        }
        if ends {
            self.grab = None;
            // Ce que le pointeur survole maintenant l'apprend.
            self.hover_at(p);
        }
    }

    /// Un bouton de barre de titre est activé.
    fn press(&mut self, id: WindowId, button: FrameButton) {
        match button {
            FrameButton::Minimize => {
                self.stack.minimize(id);
            }
            FrameButton::Maximize => {
                self.maximize(id);
            }
            FrameButton::Close => self.client(id, ClientEvent::CloseRequested),
            FrameButton::Help => self.push(Event::Help(id)),
        }
    }

    fn wheel(&mut self, at: Point, dx: i32, dy: i32) {
        self.pointer = Some(at);
        match self.target(at) {
            Hover::Overlay => self.push(Event::Overlay(Input::Wheel { at, dx, dy })),
            Hover::Panel => {
                let at = self.in_panel(at);
                self.push(Event::Panel(Input::Wheel { at, dx, dy }));
            }
            Hover::Window(id, Zone::Client) => {
                let at = self.local(id, at);
                self.client(id, ClientEvent::Input(Input::Wheel { at, dx, dy }));
            }
            _ => {}
        }
    }

    /// Ce qui est sous le point `p`.
    fn target(&self, p: Point) -> Hover {
        if self.mode != Mode::Normal {
            Hover::Overlay
        } else if self.panel_rect().contains(p) {
            Hover::Panel
        } else {
            self.stack
                .hit(p)
                .map_or(Hover::Nothing, |(id, zone)| Hover::Window(id, zone))
        }
    }

    /// Le pointeur, sans saisie, est en `p` : ce qu'il quitte et ce qu'il
    /// survole l'apprennent.
    fn hover_at(&mut self, p: Point) {
        let new = self.target(p);
        if receiver(self.hover) != receiver(new) {
            self.leave();
            // Un bouton de barre de titre survolé se redessine.
            if let Hover::Window(id, Zone::Button(_)) = new {
                self.stack.touch_bar(id);
            }
        }
        self.hover = new;
        match new {
            Hover::Panel => {
                let at = self.in_panel(p);
                self.push(Event::Panel(Input::PointerMove(at)));
            }
            Hover::Overlay => self.push(Event::Overlay(Input::PointerMove(p))),
            Hover::Window(id, Zone::Client) => {
                let at = self.local(id, p);
                self.client(id, ClientEvent::Input(Input::PointerMove(at)));
            }
            Hover::Window(..) | Hover::Nothing => {}
        }
    }

    /// Le pointeur quitte ce qu'il survolait.
    fn leave(&mut self) {
        match core::mem::replace(&mut self.hover, Hover::Nothing) {
            Hover::Panel => self.push(Event::Panel(Input::PointerLeave)),
            Hover::Overlay => self.push(Event::Overlay(Input::PointerLeave)),
            Hover::Window(id, Zone::Client) => {
                self.client(id, ClientEvent::Input(Input::PointerLeave));
            }
            Hover::Window(id, Zone::Button(_)) => self.stack.touch_bar(id),
            Hover::Window(..) | Hover::Nothing => {}
        }
    }

    /// Après tout changement : le survol suit les fenêtres qui ont bougé
    /// sous un pointeur immobile, et le clavier est annoncé à qui l'a.
    fn settle(&mut self) {
        if self.grab.is_none()
            && let Some(p) = self.pointer
            && self.target(p) != self.hover
        {
            self.hover_at(p);
        }
        let owner = if self.mode == Mode::Normal {
            self.stack.focused()
        } else {
            None
        };
        if owner != self.told {
            if let Some(old) = self.told.take() {
                self.client(old, ClientEvent::Input(Input::Blur));
                self.stack.touch(old);
            }
            if let Some(new) = owner {
                self.client(new, ClientEvent::Focused);
                self.stack.touch(new);
            }
            self.told = owner;
        }
    }

    fn client_sizes(&self) -> Vec<(WindowId, Size)> {
        self.stack
            .order()
            .iter()
            .filter_map(|&id| Some((id, self.stack.client_rect(id)?.size())))
            .collect()
    }

    /// Prévient les fenêtres dont la zone cliente a changé de taille.
    fn tell_resized(&mut self, before: &[(WindowId, Size)]) {
        for &(id, old) in before {
            if let Some(new) = self.stack.client_rect(id).map(|r| r.size())
                && new != old
            {
                self.client(id, ClientEvent::Resized(new));
            }
        }
    }
}

/// Fenêtre tenue par une saisie.
const fn grabbed(grab: Grab) -> Option<WindowId> {
    match grab {
        Grab::Move { id, .. }
        | Grab::Resize { id, .. }
        | Grab::Button { id, .. }
        | Grab::Client { id } => Some(id),
        Grab::Panel | Grab::Overlay | Grab::Void => None,
    }
}

/// Qui reçoit le survol : rien, le panneau, la surface ouverte, la zone
/// cliente d'une fenêtre ou un bouton de sa barre de titre.
fn receiver(hover: Hover) -> Hover {
    match hover {
        Hover::Window(_, Zone::Title | Zone::Resize(_)) => Hover::Nothing,
        other => other,
    }
}
