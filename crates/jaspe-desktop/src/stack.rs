//! La pile des fenêtres : rectangles, ordre d'empilement, ordre d'usage
//! récent, focus, placement, déplacement et redimensionnement bornés,
//! zones d'une fenêtre sous un point. Rien ici ne dessine ni ne lit une
//! entrée : c'est la géométrie du bureau, vérifiable seule.

use alloc::vec::Vec;

use jaspe_geom::{Point, Rect, Region, Size};
use jaspe_ui::Dir;

/// Fenêtres au plus (ce que le sélecteur sait lire).
pub const MAX_WINDOWS: usize = 64;

/// Places gardées, au-delà de [`MAX_WINDOWS`], aux surfaces du système :
/// l'une d'elles porte parfois ce qui ne se montre qu'une fois (une clé de
/// secours neuve).
pub const SYSTEM_WINDOWS: usize = 4;
/// Hauteur de la barre de titre (px), charte 6.1.
pub const TITLE_BAR: i32 = 36;
/// Pan d'une fenêtre (px), charte 4.2.
pub const WINDOW_PAN: u32 = 6;
/// Décalage de la strate d'une fenêtre (px), charte 4.4.
pub const STRATE: i32 = 4;
/// Bouton de la barre de titre : largeur et hauteur (px), charte 6.1.
pub const FRAME_BUTTON: (i32, i32) = (32, 28);
/// Marge entre le dernier bouton et le bord de la fenêtre (px).
const BUTTON_END: i32 = 2;
/// Pas de la cascade des nouvelles fenêtres (px), charte 8.1.
pub const CASCADE: i32 = 32;
/// Bande de saisie des bords pour redimensionner (px).
pub const GRIP: i32 = 6;
/// Longueur des coins de saisie (px).
pub const CORNER: i32 = 16;
/// Largeur de barre de titre gardée dans la zone des fenêtres (px) : une
/// fenêtre ne peut pas être poussée hors d'atteinte.
pub const KEEP: i32 = 64;
/// Plus petite fenêtre : largeur et hauteur (px), ou la zone des fenêtres si
/// elle est encore plus petite.
pub const MIN_SIZE: (u32, u32) = (240, 120);
/// Plus grand côté d'une fenêtre (px) : celui d'un canevas.
pub const MAX_SIDE: u32 = 16_384;

/// Identifiant générationnel d'une fenêtre : celui d'une fenêtre fermée ne
/// désigne jamais celle qui reprend sa place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId {
    index: u32,
    generation: u32,
}

impl WindowId {
    /// Rang de l'emplacement (borné par [`MAX_WINDOWS`] + [`SYSTEM_WINDOWS`]) : clé d'une table
    /// parallèle.
    #[must_use]
    pub fn slot(self) -> usize {
        usize::try_from(self.index).unwrap_or(usize::MAX)
    }

    /// Nombre unique tant que la fenêtre vit (identifiant d'image d'un
    /// aperçu).
    #[must_use]
    pub fn raw(self) -> u64 {
        (u64::from(self.generation) << 32) | u64::from(self.index)
    }
}

/// Bouton de la barre de titre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrameButton {
    /// Réduire.
    Minimize,
    /// L'aide de l'application (« ? »), si elle en a une.
    Help,
    /// Agrandir, ou rendre sa taille.
    Maximize,
    /// Fermer.
    Close,
}

impl FrameButton {
    /// Les boutons, dans l'ordre de lecture.
    pub const ALL: [Self; 4] = [Self::Help, Self::Minimize, Self::Maximize, Self::Close];
}

/// Bords saisis pour redimensionner : −1 (début physique : gauche, haut),
/// 0 (aucun) ou 1 (droite, bas) sur chaque axe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Grip {
    /// Bord vertical saisi.
    pub dx: i8,
    /// Bord horizontal saisi.
    pub dy: i8,
}

/// Zone d'une fenêtre sous un point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Zone {
    /// Barre de titre (déplacement).
    Title,
    /// Bouton de la barre de titre.
    Button(FrameButton),
    /// Bord ou coin (redimensionnement).
    Resize(Grip),
    /// Zone cliente : à l'application.
    Client,
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    generation: u32,
    live: bool,
    rect: Rect,
    /// Rectangle d'avant l'agrandissement.
    restore: Option<Rect>,
    minimized: bool,
    min: Size,
    /// Surface du système : au centre, sans réduire ni agrandir, sans
    /// poignées.
    fixed: bool,
    /// L'application a une aide : le bouton « ? » est là.
    help: bool,
}

/// La pile des fenêtres.
#[derive(Clone, Debug)]
pub struct Stack {
    slots: Vec<Slot>,
    /// Du fond vers le dessus (fenêtres réduites comprises).
    order: Vec<WindowId>,
    /// De la plus récemment utilisée à la plus ancienne.
    recent: Vec<WindowId>,
    focus: Option<WindowId>,
    area: Rect,
    dir: Dir,
    /// Rang de la prochaine fenêtre dans la cascade.
    cascade: i32,
    damage: Region,
}

fn px(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

impl Stack {
    /// Pile vide ; les fenêtres vivent dans `area` (l'écran sans le
    /// panneau), le début est à gauche ou à droite selon `dir`.
    #[must_use]
    pub const fn new(area: Rect, dir: Dir) -> Self {
        Self {
            slots: Vec::new(),
            order: Vec::new(),
            recent: Vec::new(),
            focus: None,
            area,
            dir,
            cascade: 0,
            damage: Region::new(),
        }
    }

    /// Zone des fenêtres.
    #[must_use]
    pub const fn area(&self) -> Rect {
        self.area
    }

    /// Sens de l'interface.
    #[must_use]
    pub const fn dir(&self) -> Dir {
        self.dir
    }

    /// Change la zone des fenêtres ou le sens : les fenêtres agrandies la
    /// suivent, les autres sont ramenées tout entières dedans, rétrécies si
    /// elles sont plus grandes qu'elle.
    pub fn set_area(&mut self, area: Rect, dir: Dir) {
        self.damage.add(self.area);
        self.damage.add(area);
        self.area = area;
        self.dir = dir;
        for i in 0..self.slots.len() {
            let Some(s) = self.slots.get(i).copied().filter(|s| s.live) else {
                continue;
            };
            // Le rectangle à rendre d'une fenêtre agrandie tient lui aussi.
            let restore = s.restore.map(|r| self.fit(r));
            let rect = if restore.is_some() {
                area
            } else {
                self.fit(s.rect)
            };
            let min = Size::new(
                s.min.width.min(area.width().max(1)),
                s.min.height.min(area.height().max(1)),
            );
            if let Some(s) = self.slots.get_mut(i) {
                s.rect = rect;
                s.restore = restore;
                s.min = min;
            }
        }
    }

    fn get(&self, id: WindowId) -> Option<&Slot> {
        self.slots
            .get(id.slot())
            .filter(|s| s.live && s.generation == id.generation)
    }

    fn get_mut(&mut self, id: WindowId) -> Option<&mut Slot> {
        self.slots
            .get_mut(id.slot())
            .filter(|s| s.live && s.generation == id.generation)
    }

    /// La fenêtre existe ?
    #[must_use]
    pub fn contains(&self, id: WindowId) -> bool {
        self.get(id).is_some()
    }

    /// Nombre de fenêtres.
    #[must_use]
    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// Aucune fenêtre ?
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Fenêtres du fond vers le dessus (réduites comprises).
    #[must_use]
    pub fn order(&self) -> &[WindowId] {
        &self.order
    }

    /// Fenêtres de la plus récemment utilisée à la plus ancienne (l'ordre
    /// du sélecteur Alt-Tab).
    #[must_use]
    pub fn recent(&self) -> &[WindowId] {
        &self.recent
    }

    /// Fenêtre qui a le clavier.
    #[must_use]
    pub const fn focused(&self) -> Option<WindowId> {
        self.focus
    }

    /// Rectangle de la fenêtre, décorations comprises.
    #[must_use]
    pub fn rect(&self, id: WindowId) -> Option<Rect> {
        self.get(id).map(|s| s.rect)
    }

    /// Ce que la fenêtre couvre à l'écran : son rectangle et sa strate.
    #[must_use]
    pub fn footprint(&self, id: WindowId) -> Option<Rect> {
        self.rect(id).map(footprint)
    }

    /// Zone cliente : sous la barre de titre, dans le contour de 1 px.
    #[must_use]
    pub fn client_rect(&self, id: WindowId) -> Option<Rect> {
        self.rect(id).map(|r| {
            Rect::from_ltrb(
                r.x0().saturating_add(1),
                r.y0().saturating_add(TITLE_BAR),
                r.x1().saturating_sub(1),
                r.y1().saturating_sub(1),
            )
        })
    }

    /// La fenêtre est réduite ?
    #[must_use]
    pub fn is_minimized(&self, id: WindowId) -> bool {
        self.get(id).is_some_and(|s| s.minimized)
    }

    /// La fenêtre est agrandie ?
    #[must_use]
    pub fn is_maximized(&self, id: WindowId) -> bool {
        self.get(id).is_some_and(|s| s.restore.is_some())
    }

    /// La fenêtre est-elle une surface du système (fixe, au centre) ?
    #[must_use]
    pub fn is_fixed(&self, id: WindowId) -> bool {
        self.get(id).is_some_and(|s| s.fixed)
    }

    /// La fenêtre porte-t-elle le bouton « ? » ? Jamais une surface du
    /// système.
    #[must_use]
    pub fn has_help(&self, id: WindowId) -> bool {
        self.get(id).is_some_and(|s| s.help && !s.fixed)
    }

    /// Donne ou retire son aide à la fenêtre (le bouton « ? »).
    pub fn set_help(&mut self, id: WindowId, help: bool) {
        if let Some(s) = self.get_mut(id) {
            s.help = help;
        }
        self.touch(id);
    }

    /// Une surface du système est-elle ouverte ? (Elle est alors devant :
    /// `keep_system_above`.)
    #[must_use]
    pub fn has_system(&self) -> bool {
        self.order.last().is_some_and(|w| self.is_fixed(*w))
    }

    /// Ouvre une surface du système : [`Stack::open`], puis au centre de
    /// la zone des fenêtres ; elle ne se réduit pas, ne s'agrandit pas et
    /// ne se redimensionne pas (son bouton de fermeture reste). Elle a ses
    /// places à elle : `None` au-delà de [`MAX_WINDOWS`] + [`SYSTEM_WINDOWS`].
    pub fn open_fixed(&mut self, size: Size, min: Size) -> Option<WindowId> {
        let id = self.place(size, min)?;
        let area = self.area;
        let slot = self.get_mut(id)?;
        slot.fixed = true;
        let (w, h) = (px(slot.rect.width()), px(slot.rect.height()));
        let x = area
            .x0()
            .saturating_add(area.x1().saturating_sub(area.x0()).saturating_sub(w) / 2);
        let y = area
            .y0()
            .saturating_add(area.y1().saturating_sub(area.y0()).saturating_sub(h) / 2);
        let rect = Rect::from_origin_size(
            Point::new(x.max(area.x0()), y.max(area.y0())),
            slot.rect.size(),
        );
        self.set_rect(id, rect);
        self.focus(id);
        Some(id)
    }

    /// Rectangle du bouton `button` de la barre de titre : 32 × 28 px,
    /// côté fin, dans l'ordre aide (si l'application en a une), réduire,
    /// agrandir, fermer. Une surface du système n'a que le bouton de
    /// fermeture.
    #[must_use]
    pub fn button_rect(&self, id: WindowId, button: FrameButton) -> Option<Rect> {
        if button != FrameButton::Close && self.is_fixed(id) {
            return None;
        }
        if button == FrameButton::Help && !self.has_help(id) {
            return None;
        }
        Some(button_slot(self.rect(id)?, self.dir, button))
    }

    /// Ouvre une fenêtre de taille `size` (décorations comprises, ramenée
    /// entre `min` et la zone des fenêtres), en cascade de 32 px depuis le
    /// coin haut côté début ; elle passe devant et prend le clavier.
    /// `None` au-delà de [`MAX_WINDOWS`], surfaces du système non comptées.
    pub fn open(&mut self, size: Size, min: Size) -> Option<WindowId> {
        let ordinary = self.order.iter().filter(|id| !self.is_fixed(**id));
        if ordinary.count() >= MAX_WINDOWS {
            return None;
        }
        self.place(size, min)
    }

    fn place(&mut self, size: Size, min: Size) -> Option<WindowId> {
        if self.order.len() >= MAX_WINDOWS.saturating_add(SYSTEM_WINDOWS) {
            return None;
        }
        // Le minimum ne dépasse ni la zone, ni ce qu'une fenêtre peut être.
        let least = |min: u32, floor: u32, area: u32| min.max(floor).min(area.max(1)).min(MAX_SIDE);
        let min = Size::new(
            least(min.width, MIN_SIZE.0, self.area.width()),
            least(min.height, MIN_SIZE.1, self.area.height()),
        );
        let most = |area: u32, min: u32| area.clamp(min, MAX_SIDE);
        let w = px(size
            .width
            .clamp(min.width, most(self.area.width(), min.width)));
        let h = px(size
            .height
            .clamp(min.height, most(self.area.height(), min.height)));
        // La cascade repart du coin quand la fenêtre sortirait de la zone.
        let mut step = self.cascade.saturating_add(1);
        let fits = |k: i32| {
            let d = CASCADE.saturating_mul(k);
            d.saturating_add(w) <= px(self.area.width())
                && d.saturating_add(h) <= px(self.area.height())
        };
        if !fits(step) {
            step = if fits(1) { 1 } else { 0 };
        }
        self.cascade = step;
        let d = CASCADE.saturating_mul(step);
        let y = self.area.y0().saturating_add(d);
        let x = match self.dir {
            Dir::Ltr => self.area.x0().saturating_add(d),
            Dir::Rtl => self.area.x1().saturating_sub(d).saturating_sub(w),
        };
        let rect = Rect::from_ltrb(x, y, x.saturating_add(w), y.saturating_add(h));
        let slot = Slot {
            generation: 0,
            live: true,
            rect,
            restore: None,
            minimized: false,
            min,
            fixed: false,
            help: false,
        };
        let index = match self.slots.iter().position(|s| !s.live) {
            Some(i) => {
                let generation = self.slots.get(i).map_or(0, |s| s.generation);
                if let Some(s) = self.slots.get_mut(i) {
                    *s = Slot { generation, ..slot };
                }
                i
            }
            None => {
                self.slots.push(slot);
                self.slots.len().saturating_sub(1)
            }
        };
        let id = WindowId {
            index: u32::try_from(index).ok()?,
            generation: self.slots.get(index).map_or(0, |s| s.generation),
        };
        self.order.push(id);
        self.recent.insert(0, id);
        self.set_focus(Some(id));
        self.keep_system_above();
        self.damage.add(footprint(rect));
        Some(id)
    }

    /// Ferme la fenêtre ; le clavier va à la fenêtre visible la plus
    /// récemment utilisée. Rend `false` si elle n'existe pas.
    pub fn close(&mut self, id: WindowId) -> bool {
        let Some(s) = self.get_mut(id) else {
            return false;
        };
        s.live = false;
        s.generation = s.generation.wrapping_add(1);
        let (rect, hidden) = (s.rect, s.minimized);
        if !hidden {
            self.damage.add(footprint(rect));
        }
        self.order.retain(|w| *w != id);
        self.recent.retain(|w| *w != id);
        if self.focus == Some(id) {
            self.focus = None;
            self.focus_next();
        }
        if self.order.is_empty() {
            self.cascade = 0;
        }
        true
    }

    /// Passe la fenêtre devant, lui donne le clavier et la met en tête de
    /// l'ordre d'usage ; une fenêtre réduite reparaît. Rend `false` si elle
    /// n'existe pas.
    pub fn focus(&mut self, id: WindowId) -> bool {
        let Some(s) = self.get_mut(id) else {
            return false;
        };
        let was_hidden = core::mem::replace(&mut s.minimized, false);
        let rect = s.rect;
        let top = self.order.last() == Some(&id);
        if was_hidden || !top {
            self.damage.add(footprint(rect));
        }
        self.order.retain(|w| *w != id);
        self.order.push(id);
        self.recent.retain(|w| *w != id);
        self.recent.insert(0, id);
        self.set_focus(Some(id));
        self.keep_system_above();
        true
    }

    /// Réduit la fenêtre : elle disparaît de l'écran, reste dans l'ordre
    /// d'usage ; si elle avait le clavier, il va à la suivante visible.
    pub fn minimize(&mut self, id: WindowId) -> bool {
        let Some(s) = self.get_mut(id) else {
            return false;
        };
        if s.fixed {
            return true;
        }
        if s.minimized {
            return true;
        }
        s.minimized = true;
        let rect = s.rect;
        self.damage.add(footprint(rect));
        if self.focus == Some(id) {
            self.set_focus(None);
            self.focus_next();
        }
        true
    }

    /// Agrandit la fenêtre à toute la zone, ou lui rend son rectangle.
    pub fn toggle_maximize(&mut self, id: WindowId) -> bool {
        if self.is_fixed(id) {
            return self.get(id).is_some();
        }
        let area = self.area;
        let Some(restore) = self.get(id).map(|s| s.restore) else {
            return false;
        };
        // Le rectangle rendu est ramené à portée : la zone a pu changer.
        let back = restore.map(|r| self.reach(r));
        let Some(s) = self.get_mut(id) else {
            return false;
        };
        let old = s.rect;
        match back {
            Some(r) => {
                s.restore = None;
                s.rect = r;
            }
            None => {
                s.restore = Some(old);
                s.rect = area;
            }
        }
        let new = s.rect;
        if !self.is_minimized(id) {
            self.damage.add(footprint(old));
            self.damage.add(footprint(new));
        }
        true
    }

    /// La plus petite zone cliente que la fenêtre puisse avoir : sa taille
    /// même pour une surface du système.
    pub(crate) fn least_client(&self, id: WindowId) -> Option<Size> {
        let now = self.client_rect(id)?.size();
        let s = self.get(id)?;
        if s.fixed {
            return Some(now);
        }
        let bar = u32::try_from(TITLE_BAR).unwrap_or(0).saturating_add(1);
        let min = Size::new(
            s.min.width.saturating_sub(2),
            s.min.height.saturating_sub(bar),
        );
        Some(Size::new(
            now.width.min(min.width),
            now.height.min(min.height),
        ))
    }

    /// La fenêtre prend la zone cliente `client`, sans agrandissement ; si
    /// c'est la taille d'avant l'agrandissement, elle y revient aussi en
    /// place. Rien ne bouge si elle est déjà plus petite.
    pub(crate) fn shrink(&mut self, id: WindowId, client: Size) {
        let outer = |s: Size| {
            let bar = u32::try_from(TITLE_BAR).unwrap_or(0).saturating_add(1);
            Size::new(s.width.saturating_add(2), s.height.saturating_add(bar))
        };
        let Some(s) = self.get(id).copied() else {
            return;
        };
        let to = outer(client);
        if to.width >= s.rect.width() && to.height >= s.rect.height() {
            return;
        }
        let rect = match s.restore.map(|r| self.reach(r)) {
            Some(r) if r.size() == to => r,
            _ => Rect::from_origin_size(s.rect.origin(), to),
        };
        if let Some(s) = self.get_mut(id) {
            s.restore = None;
        }
        self.set_rect(id, rect);
    }

    /// Déplace la fenêtre : son coin haut gauche va en `origin`, ramené à
    /// portée (la barre de titre reste dans la zone des fenêtres, sur
    /// [`KEEP`] px au moins) ; une surface du système reste tout entière dans
    /// la zone. Sans effet sur une fenêtre agrandie.
    pub fn move_to(&mut self, id: WindowId, origin: Point) -> bool {
        let Some(s) = self.get(id).copied() else {
            return false;
        };
        if s.restore.is_some() {
            return true;
        }
        let size = s.rect.size();
        let to = if s.fixed {
            self.fit_at(origin, size)
        } else {
            self.reach_at(origin, size)
        };
        self.set_rect(id, to);
        true
    }

    /// Redimensionne la fenêtre saisie par `grip` : les bords saisis de
    /// `from` (son rectangle à la saisie) suivent le pointeur de
    /// (`dx`, `dy`), sans passer sous la taille minimale ni sortir de
    /// portée ; les autres bords ne bougent pas. Sans effet sur une fenêtre
    /// agrandie.
    pub fn resize(&mut self, id: WindowId, from: Rect, grip: Grip, dx: i32, dy: i32) -> bool {
        let Some(s) = self.get(id).copied() else {
            return false;
        };
        if s.restore.is_some() || s.fixed {
            return true;
        }
        let (min_w, min_h) = (px(s.min.width), px(s.min.height));
        let max = px(MAX_SIDE);
        let (mut x0, mut y0, mut x1, mut y1) = (from.x0(), from.y0(), from.x1(), from.y1());
        match grip.dx {
            d if d < 0 => {
                x0 = x0
                    .saturating_add(dx)
                    .min(x1.saturating_sub(min_w))
                    .min(self.area.x1().saturating_sub(KEEP))
                    .max(x1.saturating_sub(max));
            }
            d if d > 0 => {
                x1 = x1
                    .saturating_add(dx)
                    .max(x0.saturating_add(min_w))
                    .max(self.area.x0().saturating_add(KEEP))
                    .min(x0.saturating_add(max));
            }
            _ => {}
        }
        match grip.dy {
            d if d < 0 => {
                y0 = y0
                    .saturating_add(dy)
                    .min(y1.saturating_sub(min_h))
                    .max(self.area.y0());
            }
            d if d > 0 => {
                y1 = y1
                    .saturating_add(dy)
                    .max(y0.saturating_add(min_h))
                    .min(y0.saturating_add(max));
            }
            _ => {}
        }
        // `from` peut dater d'avant un changement de zone : le résultat est
        // ramené à portée quoi qu'il arrive.
        self.set_rect(id, self.reach(Rect::from_ltrb(x0, y0, x1, y1)));
        true
    }

    /// Fenêtre visible la plus haute sous `p`, et la zone touchée.
    #[must_use]
    pub fn hit(&self, p: Point) -> Option<(WindowId, Zone)> {
        self.order.iter().rev().find_map(|&id| {
            let s = self.get(id)?;
            if s.minimized || !s.rect.contains(p) {
                return None;
            }
            Some((id, self.zone(id, s, p)))
        })
    }

    fn zone(&self, id: WindowId, s: &Slot, p: Point) -> Zone {
        let r = s.rect;
        if s.restore.is_none() && !s.fixed {
            let left = p.x.saturating_sub(r.x0());
            let right = r.x1().saturating_sub(1).saturating_sub(p.x);
            let top = p.y.saturating_sub(r.y0());
            let bottom = r.y1().saturating_sub(1).saturating_sub(p.y);
            let on_x = left < GRIP || right < GRIP;
            let on_y = top < GRIP || bottom < GRIP;
            if on_x || on_y {
                // Sur une bande, le coin s'étend le long de l'autre axe.
                let reach_x = if on_y { CORNER } else { GRIP };
                let reach_y = if on_x { CORNER } else { GRIP };
                let side = |near: i32, far: i32, reach: i32| -> i8 {
                    if near < reach && near <= far {
                        -1
                    } else if far < reach {
                        1
                    } else {
                        0
                    }
                };
                return Zone::Resize(Grip {
                    dx: side(left, right, reach_x),
                    dy: side(top, bottom, reach_y),
                });
            }
        }
        if p.y < r.y0().saturating_add(TITLE_BAR) {
            for b in FrameButton::ALL {
                if self.button_rect(id, b).is_some_and(|q| q.contains(p)) {
                    return Zone::Button(b);
                }
            }
            return Zone::Title;
        }
        Zone::Client
    }

    /// Rend et vide la région de l'écran que les changements ont abîmée.
    pub fn take_damage(&mut self) -> Region {
        core::mem::take(&mut self.damage)
    }

    /// Abîme ce que couvre la fenêtre (sa décoration a changé).
    pub fn touch(&mut self, id: WindowId) {
        if let Some(s) = self.get(id).filter(|s| !s.minimized) {
            let r = footprint(s.rect);
            self.damage.add(r);
        }
    }

    /// Abîme la barre de titre de la fenêtre (un de ses boutons a changé).
    pub fn touch_bar(&mut self, id: WindowId) {
        if let Some(s) = self.get(id).filter(|s| !s.minimized) {
            let r = s.rect;
            self.damage.add(Rect::from_ltrb(
                r.x0(),
                r.y0(),
                r.x1(),
                r.y0().saturating_add(TITLE_BAR).min(r.y1()),
            ));
        }
    }

    fn set_rect(&mut self, id: WindowId, rect: Rect) {
        let Some(s) = self.get_mut(id) else { return };
        if s.rect == rect {
            return;
        }
        let old = core::mem::replace(&mut s.rect, rect);
        if !s.minimized {
            self.damage.add(footprint(old));
            self.damage.add(footprint(rect));
        }
    }

    /// Le clavier change de fenêtre : les deux barres de titre changent.
    /// Une surface du système reste devant toutes les fenêtres des
    /// applications, et garde le clavier tant qu'elle est là : une
    /// application ne recouvre pas une invite et ne reçoit pas ce qu'on
    /// croit lui taper.
    fn keep_system_above(&mut self) {
        let mut order = core::mem::take(&mut self.order);
        order.sort_by_key(|w| self.is_fixed(*w));
        self.order = order;
        if self.has_system() {
            self.set_focus(self.order.last().copied());
        }
    }

    fn set_focus(&mut self, id: Option<WindowId>) {
        if self.focus == id {
            return;
        }
        for w in [self.focus, id].into_iter().flatten() {
            self.touch(w);
        }
        self.focus = id;
    }

    /// Donne le clavier à la fenêtre visible la plus récemment utilisée.
    fn focus_next(&mut self) {
        let next = self
            .recent
            .iter()
            .copied()
            .find(|w| self.get(*w).is_some_and(|s| !s.minimized));
        match next {
            Some(w) => {
                self.focus(w);
            }
            None => self.set_focus(None),
        }
    }

    /// Ramène `rect` tout entier dans la zone ([`Stack::fit_at`]).
    fn fit(&self, rect: Rect) -> Rect {
        self.fit_at(rect.origin(), rect.size())
    }

    /// Rectangle de taille `size` tout entier dans la zone, au plus près de
    /// `origin` : rétréci s'il est plus grand qu'elle.
    fn fit_at(&self, origin: Point, size: Size) -> Rect {
        let a = self.area;
        let size = Size::new(
            size.width.min(a.width().max(1)),
            size.height.min(a.height().max(1)),
        );
        let last = |end: i32, side: u32, start: i32| end.saturating_sub(px(side)).max(start);
        let x = origin.x.clamp(a.x0(), last(a.x1(), size.width, a.x0()));
        let y = origin.y.clamp(a.y0(), last(a.y1(), size.height, a.y0()));
        Rect::from_origin_size(Point::new(x, y), size)
    }

    /// Ramène `rect` à portée ([`Stack::reach_at`]).
    fn reach(&self, rect: Rect) -> Rect {
        self.reach_at(rect.origin(), rect.size())
    }

    /// Rectangle de taille `size` dont le coin haut gauche est au plus
    /// près de `origin` en restant à portée : barre de titre dans la zone
    /// en hauteur, et [`KEEP`] px au moins dans la zone en largeur.
    fn reach_at(&self, origin: Point, size: Size) -> Rect {
        let a = self.area;
        let w = px(size.width);
        let max_y = a.y1().saturating_sub(TITLE_BAR).max(a.y0());
        let y = origin.y.clamp(a.y0(), max_y);
        let min_x = a.x0().saturating_add(KEEP).saturating_sub(w);
        let max_x = a.x1().saturating_sub(KEEP).max(min_x);
        let x = origin.x.clamp(min_x, max_x);
        Rect::from_origin_size(Point::new(x, y), size)
    }
}

/// Rectangle et strate d'une fenêtre.
fn footprint(rect: Rect) -> Rect {
    Rect::from_ltrb(
        rect.x0(),
        rect.y0(),
        rect.x1(),
        rect.y1().saturating_add(STRATE),
    )
}

/// Rectangle du bouton `button` dans une fenêtre (ou sa barre de titre) de
/// coin haut `frame`.
pub(crate) fn button_slot(frame: Rect, dir: Dir, button: FrameButton) -> Rect {
    let from_end = match button {
        FrameButton::Close => 0,
        FrameButton::Maximize => 1,
        FrameButton::Minimize => 2,
        FrameButton::Help => 3,
    };
    let (w, h) = FRAME_BUTTON;
    let off = BUTTON_END
        .saturating_add(1)
        .saturating_add(w.saturating_mul(from_end));
    let y = frame.y0().saturating_add(TITLE_BAR.saturating_sub(h) / 2);
    let x1 = match dir {
        Dir::Ltr => frame.x1().saturating_sub(off),
        Dir::Rtl => frame.x0().saturating_add(off).saturating_add(w),
    };
    Rect::from_ltrb(x1.saturating_sub(w), y, x1, y.saturating_add(h))
}
