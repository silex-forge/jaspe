//! [`Ui`] : l'arbre retenu des widgets d'une fenêtre, au-dessus de
//! l'arbre de mise en page.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::any::Any;
use core::fmt;

use jaspe_geom::{Fixed, PanRect, Point, Rect, Region, Size, Work};
use jaspe_icons::{Atlas, IconCache, IconId, IconSize, Paint};
use jaspe_layout::{Axis, Dir, Frame, Kind, LayoutError, NodeId, Style, Tree};
use jaspe_raster::{Canvas, Color};
use jaspe_theme::{AppPalette, Token};

use crate::display::{DisplayList, ImageId, Item, Material, Painter, TextRef};
use crate::event::{Action, Button, Clipboard, Event, Input, Key, Mods, Reply};
use crate::source::GlyphCache;
use crate::text::{Fonts, TextId, TextStore, TextStyle};
use crate::widget::{Actions, EventCx, PaintCx, Requests, Role, Scroll, State, Widget};

/// Widgets vivants au plus (un nœud de mise en page chacun).
pub const MAX_WIDGETS: usize = jaspe_layout::MAX_NODES;

/// Changements de focus demandés par les widgets (`EventCx::request_focus`)
/// appliqués au plus pour une entrée, après celui qu'elle fait elle-même.
/// Les demandes sont différées : faites pendant `FocusIn` ou `FocusOut`,
/// elles ne réentrent jamais dans le changement en cours ; au-delà de ce
/// nombre de tours (deux widgets qui se disputent le focus), elles sont
/// comptées et perdues ([`Ui::dropped_focus_requests`]).
pub const MAX_FOCUS_ROUNDS: usize = 4;

/// Pas d'un [`Ui::frame`] par widget, en plus de la mise en page et des
/// textes : budget par défaut de [`Ui::default_work`].
pub const WORK_PER_WIDGET: u64 = 1024;

/// Images épuisées de suite au bout desquelles plus aucun octet de texte
/// n'est mis en forme (64 Kio divisés par quatre, neuf fois).
const MAX_STARVED: u8 = 9;

/// Couches flottantes ouvertes au plus ([`Ui::open_layer`]) : un menu et
/// ses sous-menus.
pub const MAX_LAYERS: usize = 8;

/// Placement d'une couche contre son ancre ; la couche reste dans la
/// fenêtre (retournée de l'autre côté de l'ancre, puis poussée).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Placement {
    /// Sous l'ancre, alignée à son début (menu d'un bouton, menu
    /// contextuel à une ancre vide) ; au-dessus s'il manque de place.
    Below,
    /// Après l'ancre, alignée en haut (sous-menu) ; avant s'il manque de
    /// place.
    After,
}

/// Ancre d'une couche flottante.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Anchor {
    /// Rectangle physique fixe.
    Rect(Rect),
    /// Point physique (clic secondaire d'un menu contextuel) : la couche
    /// part de ce point.
    Point(Point),
    /// Rectangle courant d'un widget (bouton, élément de menu) : la
    /// couche le suit quand il bouge ; s'il disparaît, elle garde sa
    /// dernière place.
    Widget(WidgetId),
}

impl From<Rect> for Anchor {
    fn from(r: Rect) -> Self {
        Self::Rect(r)
    }
}

impl From<Point> for Anchor {
    fn from(p: Point) -> Self {
        Self::Point(p)
    }
}

impl From<WidgetId> for Anchor {
    fn from(id: WidgetId) -> Self {
        Self::Widget(id)
    }
}

/// Effets d'une couche flottante, réservés pour une version future
/// (`docs/design/effets.md`) : posés par [`Ui::set_layer_effects`], ils
/// mettent un [`Item::Effect`] en tête de la liste de la racine ; le rendu
/// actuel les ignore (repli opaque). Par défaut : opaque, à plat, sans
/// matériau — et rien n'est ajouté ni compté.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LayerEffects {
    /// Opacité de groupe (255 : opaque).
    pub opacity: u8,
    /// Élévation (0 : à plat).
    pub elevation: u8,
    /// Matériau d'arrière-plan déclaré.
    pub material: Option<Material>,
}

impl Default for LayerEffects {
    fn default() -> Self {
        Self {
            opacity: u8::MAX,
            elevation: 0,
            material: None,
        }
    }
}

/// Une couche flottante ouverte.
#[derive(Clone, Copy, Debug)]
struct Layer {
    root: u32,
    effects: LayerEffects,
    anchor: Anchor,
    /// Derniers bords de l'ancre (gauche, haut, droite, bas) : ceux d'un
    /// point sont confondus, ce qu'un [`Rect`] vide ne garderait pas.
    last: [i32; 4],
    placement: Placement,
    /// Focus à l'ouverture, rendu à la fermeture s'il est encore là.
    opener: Option<WidgetId>,
    /// Début de son sous-arbre dans l'ordre de dessin.
    start: usize,
    /// Infobulle : ni pointeur, ni focus, ni tabulation, ne ferme rien.
    passive: bool,
}

/// Identifiant stable d'un widget ; périmé quand le widget est retiré
/// (une case réutilisée ne ressuscite pas l'ancien identifiant).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WidgetId {
    index: u32,
    generation: u32,
}

/// Erreurs de l'interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiError {
    /// Identifiant inconnu ou périmé.
    UnknownWidget,
    /// [`MAX_WIDGETS`] widgets vivants.
    TooManyWidgets,
    /// Refus de la mise en page (profondeur, feuille sans enfant…).
    Layout(LayoutError),
    /// Budget de travail épuisé : ce qui reste à faire l'est au passage
    /// suivant.
    Exhausted,
    /// [`MAX_LAYERS`] couches déjà ouvertes.
    TooManyLayers,
}

impl fmt::Display for UiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownWidget => f.write_str("widget inconnu"),
            Self::TooManyWidgets => f.write_str("trop de widgets"),
            Self::Layout(e) => write!(f, "mise en page : {e}"),
            Self::Exhausted => f.write_str("budget de l'interface dépassé"),
            Self::TooManyLayers => f.write_str("trop de couches flottantes"),
        }
    }
}

impl From<LayoutError> for UiError {
    fn from(e: LayoutError) -> Self {
        match e {
            LayoutError::Exhausted => Self::Exhausted,
            LayoutError::TooManyNodes => Self::TooManyWidgets,
            e => Self::Layout(e),
        }
    }
}

/// Compteurs d'un [`Ui::frame`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// La mise en page a été recalculée.
    pub laid_out: bool,
    /// Widgets dont la géométrie a été relue.
    pub placed: u32,
    /// Widgets redessinés (liste refaite).
    pub painted: u32,
    /// Widgets dont la liste a changé (dégâts posés).
    pub changed: u32,
    /// Listes redessinées qui portent un [`Item::Effect`] (0 tant
    /// qu'aucune couche n'a d'effets : ils ne coûtent rien inutilisés).
    pub effects: u32,
}

/// Une case de l'arène.
struct Slot {
    generation: u32,
    live: bool,
    widget: Option<Box<dyn Widget>>,
    node: Option<NodeId>,
    parent: Option<u32>,
    children: Vec<u32>,
    state: State,
    /// Inactif par lui-même ([`Ui::set_disabled`]) ; `state.disabled` y
    /// ajoute l'inactivité héritée des ancêtres.
    own_disabled: bool,
    /// Caché par lui-même ([`Ui::set_hidden`]) ; `hidden` y ajoute les
    /// ancêtres cachés et le délestage de la mise en page.
    own_hidden: bool,
    hidden: bool,
    /// Cadre physique (24.8) et rectangle arrondi au dernier passage.
    frame: Frame,
    rect: Rect,
    /// Rognage hérité des zones défilantes ancêtres.
    clip: Rect,
    list: DisplayList,
    /// Pixels touchés par la liste, rognage compris.
    bounds: Rect,
    /// Rognage avec lequel la liste a été gardée : le rendu dessine la
    /// liste gardée dans ce rognage, et non dans celui d'une géométrie
    /// relue depuis (un passage épuisé entre le placement et le dessin
    /// laisserait sinon peindre hors de `bounds`).
    list_clip: Rect,
    queued: bool,
    /// Groupe à focus itinérant : dernier membre focalisé.
    roving_last: Option<u32>,
    /// Défilement d'une pile défilante au dernier placement.
    scroll: Option<Scroll>,
}

impl Slot {
    const fn dead(generation: u32) -> Self {
        Self {
            generation,
            live: false,
            widget: None,
            node: None,
            parent: None,
            children: Vec::new(),
            state: State {
                hovered: false,
                pressed: false,
                focused: false,
                focus_visible: false,
                disabled: false,
            },
            own_disabled: false,
            own_hidden: false,
            hidden: false,
            frame: Frame {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
                width: Fixed::ZERO,
                height: Fixed::ZERO,
            },
            rect: Rect::EMPTY,
            clip: Rect::EMPTY,
            list: DisplayList::new(),
            bounds: Rect::EMPTY,
            list_clip: Rect::EMPTY,
            queued: false,
            roving_last: None,
            scroll: None,
        }
    }
}

/// Conteneur sans dessin, ou d'un fond uni.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Group {
    /// Fond (aucun : transparent sur le parent).
    pub background: Option<Token>,
}

impl Widget for Group {
    fn role(&self) -> Role {
        Role::Group
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        if let Some(color) = self.background {
            out.push(Item::Rect {
                rect: cx.rect(),
                color,
            });
        }
    }
}

/// Arrondi au pixel d'un cadre (chaque bord à part, comme
/// [`Tree::rect`]).
/// Bords (gauche, haut, droite, bas) d'un rectangle.
const fn edges(r: Rect) -> [i32; 4] {
    [r.x0(), r.y0(), r.x1(), r.y1()]
}

fn frame_rect(f: Frame) -> Rect {
    let r = |v: Fixed| v.saturating_add(Fixed::from_raw(128)).floor();
    Rect::from_ltrb(
        r(f.x),
        r(f.y),
        r(f.x.saturating_add(f.width)),
        r(f.y.saturating_add(f.height)),
    )
}

/// Pixels entiers (arrondis) d'une longueur 24.8.
fn px64(v: Fixed) -> i64 {
    i64::from(v.saturating_add(Fixed::from_raw(128)).floor())
}

/// Défilement du nœud `node` placé en `frame`, s'il est une pile défilante.
fn scroll_of(tree: &Tree, node: NodeId, frame: Frame) -> Option<Scroll> {
    let style = tree.style(node).ok()?;
    let Kind::Stack(axis) = style.kind else {
        return None;
    };
    if !style.scroll {
        return None;
    }
    let vp = tree.viewport_at(frame, node)?;
    let (width, height) = tree.content_size(node)?;
    let (content, view) = match axis {
        Axis::Horizontal => (width, vp.width),
        Axis::Vertical => (height, vp.height),
    };
    Some(Scroll {
        axis,
        view: i32::try_from(px64(view)).unwrap_or(i32::MAX),
        content: px64(content),
        offset: px64(tree.scroll(node).unwrap_or(Fixed::ZERO)),
    })
}

/// Écart, en unités, sous lequel deux appuis sont « au même endroit ».
#[cfg(feature = "engine")]
const CLICK_SLOP: u32 = 8;

/// De quoi juger un double-clic.
#[cfg(feature = "engine")]
#[derive(Clone, Copy, Debug, Default)]
struct Clicks {
    now: u64,
    within: Option<u64>,
    /// Le dernier appui, s'il peut commencer un double-clic.
    last: Option<(u64, Point)>,
    /// L'appui en cours est le second d'un double-clic.
    repeated: bool,
}

#[cfg(feature = "engine")]
impl Clicks {
    /// Un appui du bouton principal en `at`.
    fn press(&mut self, at: Point) {
        self.repeated = self.within.is_none_or(|within| {
            self.last.is_some_and(|(then, p)| {
                self.now.saturating_sub(then) <= within
                    && p.x.abs_diff(at.x) <= CLICK_SLOP
                    && p.y.abs_diff(at.y) <= CLICK_SLOP
            })
        });
        // Le second d'un double-clic n'en commence pas un autre.
        self.last = (self.within.is_none() || !self.repeated).then_some((self.now, at));
    }
}

/// L'interface d'une fenêtre.
pub struct Ui<'f, 'a> {
    tree: Tree,
    texts: TextStore<'f, 'a>,
    slots: Vec<Slot>,
    free: Vec<u32>,
    live: usize,
    root: u32,
    /// Ordre de dessin (préfixe) ; refait quand la structure change.
    order: Vec<u32>,
    order_dirty: bool,
    layout_dirty: bool,
    geometry_dirty: bool,
    queue: Vec<u32>,
    stack: Vec<u32>,
    scratch: DisplayList,
    owned: Vec<TextId>,
    damage: Region,
    size: Size,
    dir: Dir,
    background: Token,
    /// Le fond est peint sous tout dégât avant le dessin.
    opaque: bool,
    pointer: Option<Point>,
    hover: Option<u32>,
    focus: Option<u32>,
    capture: Option<u32>,
    #[cfg(feature = "engine")]
    clicks: Clicks,
    /// Zone à rendre visible au prochain passage : widget et rectangle
    /// relatif à son coin haut gauche (la géométrie n'est à jour qu'après
    /// la mise en page).
    pending_reveal: Option<(u32, Rect)>,
    /// Demande de focus différée (la dernière l'emporte) : widget et
    /// anneau visible.
    focus_request: Option<u32>,
    /// Demandes de focus perdues au-delà de [`MAX_FOCUS_ROUNDS`].
    dropped_focus: u64,
    /// Événements dus à un widget désactivé ([`Ui::set_disabled`], qui n'a
    /// ni budget ni presse-papiers) : `PointerCancel` à celui qui
    /// capturait, `FocusOut` à celui qui avait le focus. Livrés au début
    /// de l'entrée, de l'image ou du changement de focus suivants ; une
    /// place chacun suffit, puisque ni la capture ni le focus ne se
    /// reprennent sans passer par l'un d'eux.
    pending_cancel: Option<u32>,
    pending_focus_out: Option<u32>,
    actions: Actions,
    atlas: Option<Atlas<'a>>,
    /// Dessin des icônes, posé par [`Ui::set_atlas`] seulement : une
    /// interface sans atlas (le menu de démarrage) n'embarque ni le
    /// rastériseur des icônes ni leur cache (l'éditeur de liens les
    /// retire, ≈ 13 Kio).
    icon_fn: Option<IconFn>,
    /// Dessin d'icônes pré-rendues, posé par [`Ui::set_icon_draw`] : sans
    /// atlas ni rastériseur (profil de démarrage).
    icon_draw: Option<IconDraw>,
    image_draw: Option<ImageDraw>,
    /// Couches flottantes, de la plus basse à la plus haute.
    layers: Vec<Layer>,
    /// Fermeture demandée par un widget pendant l'entrée : son widget et
    /// « toutes ».
    close_request: Option<(u32, bool)>,
    growth: u64,
    /// Textes de listes gardées sans mise en forme dessinée (compteur).
    missing_texts: u32,
    /// Images épuisées de suite ([`Ui::frame`]) : chacune divise par
    /// quatre la longueur des textes mis en forme.
    starved: u8,
    /// Budget de la dernière image épuisée : un budget plus grand efface
    /// la dégradation.
    starved_at: u64,
}

/// Ce que le rendu d'un fil emprunte : palette du thème courant et caches
/// propres au fil (glyphes, icônes teintées).
#[derive(Debug)]
pub struct Resources<'r> {
    /// Palette du schéma et du thème.
    pub palette: AppPalette,
    /// Cache de glyphes du fil.
    pub glyphs: &'r mut GlyphCache,
    /// Cache d'icônes du fil.
    pub icons: &'r mut IconCache,
}

impl fmt::Debug for Ui<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ui")
            .field("widgets", &self.live)
            .field("size", &self.size)
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

/// Ajoute `v` à `vec` en comptant les agrandissements dans `growth`.
fn push_counted<T>(vec: &mut Vec<T>, v: T, growth: &mut u64) {
    if vec.len() == vec.capacity() {
        *growth = growth.saturating_add(1);
    }
    vec.push(v);
}

impl<'f, 'a> Ui<'f, 'a> {
    /// Interface vide : une racine [`Group`] de style `root`, peinte sur
    /// le fond `surface`.
    ///
    /// # Errors
    /// [`UiError::Layout`] si `root` est refusé.
    pub fn new(fonts: Fonts<'f, 'a>, root: Style) -> Result<Self, UiError> {
        let mut tree = Tree::new();
        let node = tree.add(root)?;
        let mut slot = Slot::dead(0);
        slot.live = true;
        slot.widget = Some(Box::new(Group::default()));
        slot.node = Some(node);
        slot.queued = true;
        let slots = alloc::vec![slot];
        let queue = alloc::vec![0];
        Ok(Self {
            tree,
            texts: TextStore::new(fonts),
            slots,
            free: Vec::new(),
            live: 1,
            root: 0,
            order: Vec::new(),
            order_dirty: true,
            layout_dirty: true,
            geometry_dirty: true,
            queue,
            stack: Vec::new(),
            scratch: DisplayList::new(),
            owned: Vec::new(),
            damage: Region::new(),
            size: Size::new(0, 0),
            dir: Dir::Ltr,
            background: Token::Surface,
            opaque: true,
            pointer: None,
            hover: None,
            focus: None,
            capture: None,
            #[cfg(feature = "engine")]
            clicks: Clicks::default(),
            pending_reveal: None,
            focus_request: None,
            dropped_focus: 0,
            pending_cancel: None,
            pending_focus_out: None,
            actions: Actions::default(),
            atlas: None,
            icon_fn: None,
            icon_draw: None,
            image_draw: None,
            layers: Vec::new(),
            close_request: None,
            growth: 0,
            missing_texts: 0,
            starved: 0,
            starved_at: 0,
        })
    }

    // ---- Identités ----------------------------------------------------

    fn index(&self, id: WidgetId) -> Result<u32, UiError> {
        let s = usize::try_from(id.index)
            .ok()
            .and_then(|i| self.slots.get(i))
            .ok_or(UiError::UnknownWidget)?;
        if s.live && s.generation == id.generation {
            Ok(id.index)
        } else {
            Err(UiError::UnknownWidget)
        }
    }

    fn slot(&self, i: u32) -> Option<&Slot> {
        self.slots.get(usize::try_from(i).ok()?)
    }

    fn slot_mut(&mut self, i: u32) -> Option<&mut Slot> {
        self.slots.get_mut(usize::try_from(i).ok()?)
    }

    fn id_of(&self, i: u32) -> WidgetId {
        WidgetId {
            index: i,
            generation: self.slot(i).map_or(0, |s| s.generation),
        }
    }

    /// Racine.
    #[must_use]
    pub fn root(&self) -> WidgetId {
        self.id_of(self.root)
    }

    /// Widgets vivants.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.live
    }

    /// Seule la racine ?
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.live <= 1
    }

    /// L'identifiant désigne-t-il un widget vivant ?
    #[must_use]
    pub fn contains(&self, id: WidgetId) -> bool {
        self.index(id).is_ok()
    }

    /// Parent.
    #[must_use]
    pub fn parent(&self, id: WidgetId) -> Option<WidgetId> {
        let i = self.index(id).ok()?;
        self.slot(i)?.parent.map(|p| self.id_of(p))
    }

    // ---- Structure ----------------------------------------------------

    /// Ajoute `widget` à la fin des enfants de `parent`, avec le style de
    /// mise en page `style`.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`], [`UiError::TooManyWidgets`],
    /// [`UiError::Layout`] (profondeur, parent feuille).
    pub fn add<W: Widget>(
        &mut self,
        parent: WidgetId,
        style: Style,
        widget: W,
    ) -> Result<WidgetId, UiError> {
        self.add_boxed(parent, style, Box::new(widget))
    }

    /// [`Ui::add`] d'un widget déjà en boîte.
    ///
    /// # Errors
    /// Voir [`Ui::add`].
    pub fn add_boxed(
        &mut self,
        parent: WidgetId,
        style: Style,
        widget: Box<dyn Widget>,
    ) -> Result<WidgetId, UiError> {
        let p = self.index(parent)?;
        let pnode = self
            .slot(p)
            .and_then(|s| s.node)
            .ok_or(UiError::UnknownWidget)?;
        let node = self.tree.add(style)?;
        if let Err(e) = self.tree.push_child(pnode, node) {
            let _ = self.tree.remove(node);
            return Err(e.into());
        }
        let i = if let Some(i) = self.free.pop() {
            i
        } else {
            let Ok(i) = u32::try_from(self.slots.len()) else {
                let _ = self.tree.remove(node);
                return Err(UiError::TooManyWidgets);
            };
            push_counted(&mut self.slots, Slot::dead(0), &mut self.growth);
            i
        };
        let disabled = self.slot(p).is_some_and(|s| s.state.disabled);
        if let Some(s) = self.slot_mut(i) {
            let generation = s.generation;
            // La liste de la case (vidée au retrait) est reprise avec sa
            // capacité et son compteur de croissance.
            let list = core::mem::take(&mut s.list);
            *s = Slot::dead(generation);
            s.list = list;
            s.live = true;
            s.widget = Some(widget);
            s.node = Some(node);
            s.parent = Some(p);
            s.state.disabled = disabled;
        }
        if let Some(ps) = self.slots.get_mut(usize::try_from(p).unwrap_or(usize::MAX)) {
            push_counted(&mut ps.children, i, &mut self.growth);
        }
        self.live = self.live.saturating_add(1);
        self.order_dirty = true;
        self.layout_dirty = true;
        self.enqueue(i);
        Ok(self.id_of(i))
    }

    /// Retire le widget et tout son sous-arbre ; leurs pixels sont
    /// abîmés, leurs textes rendus, et le survol, la capture et le focus
    /// qu'ils tenaient sont lâchés. La racine ne se retire pas.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`] (et pour la racine).
    pub fn remove(&mut self, id: WidgetId) -> Result<(), UiError> {
        let i = self.index(id)?;
        if i == self.root {
            return Err(UiError::UnknownWidget);
        }
        let parent = self.slot(i).and_then(|s| s.parent);
        let node = self.slot(i).and_then(|s| s.node);
        if let Some(p) = parent.and_then(|p| self.slot_mut(p)) {
            p.children.retain(|&c| c != i);
        }
        if let Some(n) = node {
            self.tree.remove(n)?;
        }
        self.stack.clear();
        push_counted(&mut self.stack, i, &mut self.growth);
        while let Some(k) = self.stack.pop() {
            let Some(s) = self.slots.get_mut(usize::try_from(k).unwrap_or(usize::MAX)) else {
                continue;
            };
            let bounds = s.bounds;
            let children = core::mem::take(&mut s.children);
            let widget = s.widget.take();
            let gone = WidgetId {
                index: k,
                generation: s.generation,
            };
            let generation = s.generation.wrapping_add(1);
            // La liste (vidée, capacité gardée) passe au prochain widget de
            // la case : `add_boxed` la reprend.
            let mut list = core::mem::take(&mut s.list);
            list.clear();
            *s = Slot::dead(generation);
            s.list = list;
            self.damage.add(bounds);
            for c in children {
                push_counted(&mut self.stack, c, &mut self.growth);
            }
            if let Some(w) = widget {
                self.owned.clear();
                w.texts(&mut self.owned);
                for t in &self.owned {
                    self.texts.remove_owned(*t, gone);
                }
            }
            for held in [&mut self.hover, &mut self.focus, &mut self.capture] {
                if *held == Some(k) {
                    *held = None;
                }
            }
            if self.pending_reveal.is_some_and(|(p, _)| p == k) {
                self.pending_reveal = None;
            }
            for pending in [
                &mut self.focus_request,
                &mut self.pending_cancel,
                &mut self.pending_focus_out,
            ] {
                if *pending == Some(k) {
                    *pending = None;
                }
            }
            push_counted(&mut self.free, k, &mut self.growth);
            self.live = self.live.saturating_sub(1);
        }
        // Une couche dont la racine est retirée est fermée ; un texte non
        // déclaré que dessinait un widget retiré est à qui le dessinera.
        let slots = &self.slots;
        self.texts.disown(|w| {
            usize::try_from(w.index)
                .ok()
                .and_then(|i| slots.get(i))
                .is_some_and(|s| s.live && s.generation == w.generation)
        });
        self.layers.retain(|l| {
            usize::try_from(l.root)
                .ok()
                .and_then(|r| slots.get(r))
                .is_some_and(|s| s.live)
        });
        if self
            .close_request
            .is_some_and(|(w, _)| !self.slot(w).is_some_and(|s| s.live))
        {
            self.close_request = None;
        }
        self.order_dirty = true;
        self.layout_dirty = true;
        Ok(())
    }

    // ---- Couches flottantes -------------------------------------------

    /// Ouvre une couche flottante : `widget` en est la racine, de style
    /// `style`, mise en page à sa taille naturelle (bornée par la fenêtre)
    /// et posée contre `anchor` selon `placement`. Ses enfants
    /// s'ajoutent par [`Ui::add`]. Le focus courant est noté : il lui est
    /// rendu à la fermeture. La couche se ferme par Échap, par un clic
    /// hors de toutes les couches, par [`Ui::close_layer`] ou à la demande
    /// d'un de ses widgets ([`EventCx::close_layer`]) ; l'action
    /// [`crate::ActionKind::Closed`] le signale.
    ///
    /// # Errors
    /// [`UiError::TooManyLayers`], [`UiError::TooManyWidgets`],
    /// [`UiError::Layout`].
    pub fn open_layer<W: Widget>(
        &mut self,
        anchor: impl Into<Anchor>,
        placement: Placement,
        style: Style,
        widget: W,
    ) -> Result<WidgetId, UiError> {
        // Une couche qui s'ouvre prend la place de l'infobulle.
        self.close_tip();
        self.open_layer_as(anchor.into(), placement, style, widget, false)
    }

    /// Ouvre une **infobulle** : une couche passive, dessinée au-dessus de
    /// tout mais qui ne prend ni le pointeur (il atteint ce qu'elle
    /// recouvre), ni le focus, ni la tabulation, et qui ne ferme rien en
    /// s'ouvrant ; une seule à la fois (la précédente est retirée). Elle se
    /// ferme sur un clic, une touche, la molette, Échap ou
    /// [`Ui::close_tip`] ; l'application la rouvre si elle la veut encore.
    ///
    /// # Errors
    /// [`UiError::TooManyLayers`] sous un menu ouvert (pas d'infobulle sous
    /// une couche modale), et celles de [`Ui::open_layer`].
    pub fn open_tip<W: Widget>(
        &mut self,
        anchor: impl Into<Anchor>,
        placement: Placement,
        style: Style,
        widget: W,
    ) -> Result<WidgetId, UiError> {
        if self.modal() {
            return Err(UiError::TooManyLayers);
        }
        self.close_tip();
        self.open_layer_as(anchor.into(), placement, style, widget, true)
    }

    /// Texte de l'infobulle de `id` (`None` : ce widget n'en a pas).
    #[must_use]
    pub fn tip_text(&self, id: WidgetId) -> Option<&[u8]> {
        #[cfg(feature = "engine")]
        {
            let i = self.index(id).ok()?;
            let t = self.slot(i)?.widget.as_ref()?.tip()?;
            self.texts.get(t)
        }
        #[cfg(not(feature = "engine"))]
        {
            let _ = id;
            None
        }
    }

    /// Racine de l'infobulle ouverte.
    #[must_use]
    pub fn tip(&self) -> Option<WidgetId> {
        // Sans `engine` (démarrage), il n'y en a jamais : tout ce qui les
        // ferme disparaît à la compilation.
        if !cfg!(feature = "engine") {
            return None;
        }
        self.layers
            .first()
            .filter(|l| l.passive)
            .map(|l| self.id_of(l.root))
    }

    /// Ferme l'infobulle ouverte (rien si elle n'y est pas).
    pub fn close_tip(&mut self) {
        if let Some(id) = self.tip() {
            let _ = self.remove(id);
            if self.order_dirty {
                self.rebuild_order();
            }
        }
    }

    /// Une couche modale (menu) est-elle ouverte ? (Une infobulle n'en est
    /// pas une.)
    fn modal(&self) -> bool {
        self.layers.first().is_some_and(|l| !l.passive)
    }

    fn open_layer_as<W: Widget>(
        &mut self,
        anchor: Anchor,
        placement: Placement,
        style: Style,
        widget: W,
        passive: bool,
    ) -> Result<WidgetId, UiError> {
        if self.layers.len() >= MAX_LAYERS {
            return Err(UiError::TooManyLayers);
        }
        let last = match anchor {
            Anchor::Rect(r) => edges(r),
            Anchor::Point(p) => [p.x, p.y, p.x, p.y],
            Anchor::Widget(w) => edges(self.rect(w).ok_or(UiError::UnknownWidget)?),
        };
        let node = self.tree.add(style)?;
        let i = if let Some(i) = self.free.pop() {
            i
        } else {
            let Ok(i) = u32::try_from(self.slots.len()) else {
                let _ = self.tree.remove(node);
                return Err(UiError::TooManyWidgets);
            };
            push_counted(&mut self.slots, Slot::dead(0), &mut self.growth);
            i
        };
        if let Some(s) = self.slot_mut(i) {
            let generation = s.generation;
            let list = core::mem::take(&mut s.list);
            *s = Slot::dead(generation);
            s.list = list;
            s.live = true;
            s.widget = Some(Box::new(widget));
            s.node = Some(node);
        }
        self.live = self.live.saturating_add(1);
        let opener = self.focus.map(|f| self.id_of(f));
        push_counted(
            &mut self.layers,
            Layer {
                root: i,
                anchor,
                last,
                placement,
                opener,
                start: 0,
                effects: LayerEffects::default(),
                passive,
            },
            &mut self.growth,
        );
        self.order_dirty = true;
        self.layout_dirty = true;
        self.enqueue(i);
        Ok(self.id_of(i))
    }

    /// Effets de la couche de racine `id` (réservés : le rendu actuel les
    /// ignore, `docs/design/effets.md`) ; la racine est redessinée.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`] si `id` n'est pas la racine d'une couche
    /// ouverte.
    pub fn set_layer_effects(
        &mut self,
        id: WidgetId,
        effects: LayerEffects,
    ) -> Result<(), UiError> {
        let i = self.index(id)?;
        let layer = self
            .layers
            .iter_mut()
            .find(|l| l.root == i)
            .ok_or(UiError::UnknownWidget)?;
        if layer.effects != effects {
            layer.effects = effects;
            self.enqueue(i);
        }
        Ok(())
    }

    /// Effets de la couche de racine `id` (`None` hors d'une racine).
    #[must_use]
    pub fn layer_effects(&self, id: WidgetId) -> Option<LayerEffects> {
        let i = self.index(id).ok()?;
        self.layers.iter().find(|l| l.root == i).map(|l| l.effects)
    }

    /// Ferme la couche de racine `id` et celles qui sont au-dessus ; le
    /// focus, s'il y était, revient à l'ouvreur de `id`.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`] si `id` n'est pas la racine d'une couche
    /// ouverte.
    pub fn close_layer(&mut self, id: WidgetId, work: &mut Work) -> Result<(), UiError> {
        let i = self.index(id)?;
        let k = self
            .layers
            .iter()
            .position(|l| l.root == i)
            .ok_or(UiError::UnknownWidget)?;
        let clipboard = &mut crate::event::NoClipboard;
        self.flush_deferred(clipboard, work);
        self.close_from(k, clipboard, work)?;
        self.settle_focus(clipboard, work)
    }

    /// Racines des couches ouvertes, de la plus basse à la plus haute.
    pub fn layers(&self) -> impl Iterator<Item = WidgetId> + '_ {
        self.layers.iter().map(|l| self.id_of(l.root))
    }

    /// Racine de la couche ouverte qui contient `id` (`None` : dans
    /// l'arbre).
    #[must_use]
    pub fn layer(&self, id: WidgetId) -> Option<WidgetId> {
        let i = self.index(id).ok()?;
        let k = self.layer_of(i)?;
        self.layers.get(k).map(|l| self.id_of(l.root))
    }

    /// Enfants, dans l'ordre.
    pub fn children(&self, id: WidgetId) -> impl Iterator<Item = WidgetId> + '_ {
        let kids = self
            .index(id)
            .ok()
            .and_then(|i| self.slot(i))
            .map_or(&[][..], |s| s.children.as_slice());
        kids.iter().map(|&c| self.id_of(c))
    }

    /// Couche de `i` : celle dont la racine est son plus lointain ancêtre
    /// (au plus `MAX_DEPTH` ancêtres).
    fn layer_of(&self, i: u32) -> Option<usize> {
        if self.layers.is_empty() {
            return None;
        }
        let mut cur = i;
        for _ in 0..=jaspe_layout::MAX_DEPTH {
            match self.slot(cur).and_then(|s| s.parent) {
                Some(p) => cur = p,
                None => break,
            }
        }
        self.layers.iter().position(|l| l.root == cur)
    }

    /// Ferme les couches `k` et au-dessus, de la plus haute à la plus
    /// basse ; le focus, s'il y était, revient à l'ouvreur de `k` (avec
    /// l'anneau s'il était visible).
    fn close_from(
        &mut self,
        k: usize,
        clipboard: &mut dyn Clipboard,
        work: &mut Work,
    ) -> Result<(), UiError> {
        let Some(layer) = self.layers.get(k).copied() else {
            return Ok(());
        };
        let inside = self
            .focus
            .and_then(|f| self.layer_of(f))
            .is_some_and(|l| l >= k);
        let visible = self
            .focus
            .and_then(|f| self.slot(f))
            .is_some_and(|s| s.state.focus_visible);
        while self.layers.len() > k {
            let Some(top) = self.layers.last().copied() else {
                break;
            };
            let id = self.id_of(top.root);
            self.actions.push(Action {
                id,
                kind: crate::event::ActionKind::Closed,
            });
            // Retire aussi l'entrée de la couche.
            self.remove(id)?;
        }
        if inside {
            let back = layer
                .opener
                .and_then(|o| self.index(o).ok())
                .filter(|&o| self.focusable(o));
            self.move_focus(back, visible, clipboard, work)?;
        }
        Ok(())
    }

    /// Le point `p` est-il dans une couche ? Rend la plus haute.
    fn layer_at(&self, p: Point) -> Option<usize> {
        self.layers
            .iter()
            .rposition(|l| self.slot(l.root).is_some_and(|s| s.rect.contains(p)))
    }

    /// Position d'une couche de taille `size` contre son ancre.
    fn layer_origin(&self, layer: &Layer, size: Size) -> Point {
        let (w, h) = (
            i32::try_from(size.width).unwrap_or(i32::MAX),
            i32::try_from(size.height).unwrap_or(i32::MAX),
        );
        let (ww, wh) = (
            i32::try_from(self.size.width).unwrap_or(i32::MAX),
            i32::try_from(self.size.height).unwrap_or(i32::MAX),
        );
        let [ax0, ay0, ax1, ay1] = match layer.anchor {
            Anchor::Widget(w) => self.rect(w).map_or(layer.last, edges),
            Anchor::Rect(r) => edges(r),
            Anchor::Point(p) => [p.x, p.y, p.x, p.y],
        };
        let ltr = self.dir == Dir::Ltr;
        let fits_x = |x: i32| x >= 0 && x.saturating_add(w) <= ww;
        let fits_y = |y: i32| y >= 0 && y.saturating_add(h) <= wh;
        let (x, y) = match layer.placement {
            Placement::Below => {
                let x = if ltr { ax0 } else { ax1.saturating_sub(w) };
                let below = ay1;
                let above = ay0.saturating_sub(h);
                let y = if fits_y(below) || !fits_y(above) {
                    below
                } else {
                    above
                };
                (x, y)
            }
            Placement::After => {
                let after = if ltr { ax1 } else { ax0.saturating_sub(w) };
                let before = if ltr { ax0.saturating_sub(w) } else { ax1 };
                let x = if fits_x(after) || !fits_x(before) {
                    after
                } else {
                    before
                };
                (x, ay0)
            }
        };
        // Poussée dans la fenêtre (au coin haut gauche si elle est plus
        // grande).
        let clampv = |v: i32, len: i32, room: i32| v.min(room.saturating_sub(len)).max(0);
        Point::new(clampv(x, w, ww), clampv(y, h, wh))
    }

    // ---- Widgets cachés -----------------------------------------------

    /// Cache (ou montre) le widget et son sous-arbre : ni place dans la
    /// mise en page, ni dessin, ni pointeur, ni focus. Un widget caché
    /// perd survol, pression, capture et focus comme un widget inactif.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`], [`UiError::Layout`].
    pub fn set_hidden(&mut self, id: WidgetId, hidden: bool) -> Result<(), UiError> {
        let i = self.index(id)?;
        let node = self
            .slot(i)
            .and_then(|s| s.node)
            .ok_or(UiError::UnknownWidget)?;
        let mut style = self.tree.style(node)?;
        if style.collapsed != hidden {
            style.collapsed = hidden;
            self.tree.set_style(node, style)?;
            self.layout_dirty = true;
        }
        if let Some(s) = self.slot_mut(i) {
            s.own_hidden = hidden;
        }
        // Effet immédiat, avant le prochain passage (qui le confirme).
        self.stack.clear();
        push_counted(&mut self.stack, i, &mut self.growth);
        while let Some(k) = self.stack.pop() {
            let inherited = self
                .slot(k)
                .and_then(|s| s.parent)
                .and_then(|p| self.slot(p))
                .is_some_and(|p| p.hidden);
            let own = self.slot(k).is_some_and(|s| s.own_hidden);
            self.set_hidden_index(k, own || inherited);
            let n = self.slot(k).map_or(0, |s| s.children.len());
            for c in 0..n {
                let child = self.slot(k).and_then(|s| s.children.get(c).copied());
                if let Some(child) = child {
                    push_counted(&mut self.stack, child, &mut self.growth);
                }
            }
        }
        Ok(())
    }

    /// Caché (par lui-même, un ancêtre ou le délestage) ?
    #[must_use]
    pub fn hidden(&self, id: WidgetId) -> Option<bool> {
        let i = self.index(id).ok()?;
        self.slot(i).map(|s| s.hidden)
    }

    /// Note que `k` est caché ou non ; caché, il perd survol, pression,
    /// capture et focus (événements différés, comme pour un inactif).
    fn set_hidden_index(&mut self, k: u32, hidden: bool) {
        let Some(s) = self.slots.get_mut(usize::try_from(k).unwrap_or(usize::MAX)) else {
            return;
        };
        if s.hidden == hidden {
            return;
        }
        s.hidden = hidden;
        if hidden {
            s.state.hovered = false;
            s.state.pressed = false;
            s.state.focused = false;
            s.state.focus_visible = false;
            if self.hover == Some(k) {
                self.hover = None;
            }
            if self.focus == Some(k) {
                self.focus = None;
                self.pending_focus_out = Some(k);
            }
            if self.capture == Some(k) {
                self.capture = None;
                self.pending_cancel = Some(k);
            }
        }
        self.enqueue(k);
    }

    /// Style de mise en page.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`].
    pub fn style(&self, id: WidgetId) -> Result<Style, UiError> {
        let i = self.index(id)?;
        let node = self
            .slot(i)
            .and_then(|s| s.node)
            .ok_or(UiError::UnknownWidget)?;
        Ok(self.tree.style(node)?)
    }

    /// Délesté au dernier placement ([`jaspe_layout::Shed::Drop`] dans une
    /// pile trop étroite), et non caché par [`Ui::set_hidden`] : ce qu'un
    /// menu de débordement doit reprendre.
    #[must_use]
    pub fn shed(&self, id: WidgetId) -> Option<bool> {
        let s = self.slot(self.index(id).ok()?)?;
        let node = s.node?;
        let style = self.tree.style(node).ok()?;
        Some(
            !s.own_hidden
                && style.shed == jaspe_layout::Shed::Drop
                && self.tree.shown(node) == Some(false),
        )
    }

    /// Change le style de mise en page.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`], [`UiError::Layout`].
    pub fn set_style(&mut self, id: WidgetId, style: Style) -> Result<(), UiError> {
        let i = self.index(id)?;
        let node = self
            .slot(i)
            .and_then(|s| s.node)
            .ok_or(UiError::UnknownWidget)?;
        self.tree.set_style(node, style)?;
        self.layout_dirty = true;
        Ok(())
    }

    /// L'heure `now` (ms, horloge monotone) des prochains appuis, et le
    /// délai `within` (ms) sous lequel deux appuis au même endroit font un
    /// double-clic. `None` : sans limite, comme au départ.
    #[cfg(feature = "engine")]
    pub const fn set_click_time(&mut self, now: u64, within: Option<u64>) {
        self.clicks.now = now;
        self.clicks.within = within;
    }

    /// Sens de l'interface : cadres en miroir, textes des libellés dans ce
    /// sens. Rien n'est remis en page (le miroir est exact) ; tout est
    /// redessiné.
    pub fn set_direction(&mut self, dir: Dir) {
        if dir != self.dir {
            self.dir = dir;
            self.tree.set_direction(dir);
            self.texts.set_dir(dir);
            self.geometry_dirty = true;
            for i in 0..self.slots.len() {
                if let Ok(i) = u32::try_from(i) {
                    self.enqueue(i);
                }
            }
        }
    }

    /// Sens de l'interface.
    #[must_use]
    pub const fn direction(&self) -> Dir {
        self.dir
    }

    /// Jeton du fond posé sous tout dégât avant le dessin (`surface` par
    /// défaut).
    pub fn set_background(&mut self, token: Token) {
        if token != self.background {
            self.background = token;
            self.damage
                .add(Rect::from_origin_size(Point::ORIGIN, self.size));
        }
    }

    /// Le fond est-il peint sous tout dégât ?
    #[must_use]
    pub const fn opaque(&self) -> bool {
        self.opaque
    }

    /// Interface opaque (par défaut) ou posée sur ce que l'appelant a déjà
    /// composé : non opaque, [`Ui::render`] ne peint aucun fond, seulement
    /// les widgets. C'est le cas de la décoration d'une fenêtre, peinte
    /// sur la forme à pans de la fenêtre, et d'un bandeau posé sur le
    /// bureau. Ce n'est pas une transparence : aucun pixel n'est mélangé,
    /// et l'appelant recompose lui-même ce qu'il y a dessous avant chaque
    /// rendu d'une zone abîmée.
    pub fn set_opaque(&mut self, opaque: bool) {
        if opaque != self.opaque {
            self.opaque = opaque;
            self.damage
                .add(Rect::from_origin_size(Point::ORIGIN, self.size));
        }
    }

    /// Atlas d'icônes de l'interface ; toutes les listes sont refaites et
    /// toute la fenêtre est abîmée (une même liste peut citer une icône
    /// dont le dessin a changé).
    pub fn set_atlas(&mut self, atlas: Atlas<'a>) {
        self.atlas = Some(atlas);
        self.icon_fn = Some(paint_icon);
        self.redo_all();
    }

    /// Dessin d'icônes pré-rendues par `draw` : un jeu fermé d'icônes
    /// rendues à la construction (profil de démarrage) ou à l'installation
    /// (logos d'applications du lanceur) se dessine ainsi sans rastériseur
    /// ni cache. Avec un atlas ([`Ui::set_atlas`]), les deux sont appelés :
    /// chacun ne dessine que ses icônes (l'appelant garde ses identifiants
    /// hors de l'atlas). Toutes les listes sont refaites et toute la fenêtre
    /// est abîmée.
    pub fn set_icon_draw(&mut self, draw: IconDraw) {
        self.icon_draw = Some(draw);
        self.redo_all();
    }

    /// Dessin des images fixes ([`Item::Image`] : aperçus de fenêtres du
    /// sélecteur) par `draw`, qui en garde les pixels ; sans lui, une image
    /// ne dessine rien. Toutes les listes sont refaites et toute la fenêtre
    /// est abîmée.
    pub fn set_image_draw(&mut self, draw: ImageDraw) {
        self.image_draw = Some(draw);
        self.redo_all();
    }

    /// Toute la mise en page et toutes les listes à refaire (la mise en
    /// forme de textes a changé sans que leur contenu change).
    fn relayout_all(&mut self) {
        for s in &self.slots {
            if let Some(n) = s.node.filter(|_| s.live) {
                let _ = self.tree.mark_dirty(n);
            }
        }
        self.layout_dirty = true;
        self.redo_all();
    }

    /// Toute la fenêtre abîmée, toutes les listes à refaire.
    fn redo_all(&mut self) {
        self.damage
            .add(Rect::from_origin_size(Point::ORIGIN, self.size));
        for i in 0..self.slots.len() {
            if let Ok(i) = u32::try_from(i) {
                self.enqueue(i);
            }
        }
    }

    // ---- Textes -------------------------------------------------------

    /// Ajoute un texte (voir [`TextStore::add`]).
    ///
    /// # Errors
    /// [`UiError::TooManyWidgets`] au-delà de 2³² textes.
    pub fn add_text(
        &mut self,
        text: &[u8],
        style: TextStyle,
        lines: u8,
    ) -> Result<TextId, UiError> {
        self.texts
            .add(text, style, lines)
            .ok_or(UiError::TooManyWidgets)
    }

    /// Magasin des textes.
    #[must_use]
    pub const fn texts(&self) -> &TextStore<'f, 'a> {
        &self.texts
    }

    /// Magasin des textes, en écriture (mesure d'avance, textes sans
    /// propriétaire unique) : un widget dont un texte change doit être
    /// remis en page ([`Ui::relayout`]).
    pub const fn texts_mut(&mut self) -> &mut TextStore<'f, 'a> {
        &mut self.texts
    }

    /// Salit la mise en page et le dessin du widget.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`].
    pub fn relayout(&mut self, id: WidgetId) -> Result<(), UiError> {
        let i = self.index(id)?;
        self.relayout_index(i);
        Ok(())
    }

    /// Salit le dessin du widget.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`].
    pub fn repaint(&mut self, id: WidgetId) -> Result<(), UiError> {
        let i = self.index(id)?;
        self.enqueue(i);
        Ok(())
    }

    /// Remplace un texte possédé par `owner` : `owner` est remis en page
    /// et redessiné s'il change.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`].
    pub fn set_text(
        &mut self,
        owner: WidgetId,
        text: TextId,
        bytes: &[u8],
    ) -> Result<bool, UiError> {
        let i = self.index(owner)?;
        let changed = self.texts.set(text, bytes);
        if changed {
            self.relayout_index(i);
        }
        Ok(changed)
    }

    // ---- Widgets ------------------------------------------------------

    /// Widget de type `T`.
    #[must_use]
    pub fn get<T: Widget>(&self, id: WidgetId) -> Option<&T> {
        let i = self.index(id).ok()?;
        let w: &dyn Any = self.slot(i)?.widget.as_deref()?;
        w.downcast_ref::<T>()
    }

    /// Modifie le widget de type `T` ; la réponse de `f` dit ce qui est à
    /// refaire (dessin, mise en page).
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`] si le widget n'existe pas ou n'est pas un
    /// `T`.
    pub fn update<T: Widget, R>(
        &mut self,
        id: WidgetId,
        f: impl FnOnce(&mut T, &mut TextStore<'f, 'a>) -> (Reply, R),
    ) -> Result<R, UiError> {
        let i = self.index(id)?;
        let s = self
            .slots
            .get_mut(usize::try_from(i).unwrap_or(usize::MAX))
            .ok_or(UiError::UnknownWidget)?;
        let w: &mut dyn Any = s.widget.as_deref_mut().ok_or(UiError::UnknownWidget)?;
        let w = w.downcast_mut::<T>().ok_or(UiError::UnknownWidget)?;
        let (reply, r) = f(w, &mut self.texts);
        self.apply(i, reply);
        Ok(r)
    }

    /// État d'interaction.
    #[must_use]
    pub fn state(&self, id: WidgetId) -> Option<State> {
        let i = self.index(id).ok()?;
        self.slot(i).map(|s| s.state)
    }

    /// Rectangle physique au dernier [`Ui::frame`].
    #[must_use]
    pub fn rect(&self, id: WidgetId) -> Option<Rect> {
        let i = self.index(id).ok()?;
        self.slot(i).map(|s| s.rect)
    }

    /// Pixels touchés par la liste du widget au dernier [`Ui::frame`].
    #[must_use]
    pub fn bounds(&self, id: WidgetId) -> Option<Rect> {
        let i = self.index(id).ok()?;
        self.slot(i).map(|s| s.bounds)
    }

    /// Défilement du widget au dernier [`Ui::frame`], s'il est une pile
    /// défilante (`Style::scroll`).
    #[must_use]
    pub fn scroll(&self, id: WidgetId) -> Option<Scroll> {
        let i = self.index(id).ok()?;
        self.slot(i).and_then(|s| s.scroll)
    }

    /// Demande le décalage `offset` (borné à `[0, contenu − vue]`) pour la
    /// pile défilante `id`, appliqué au prochain [`Ui::frame`] ; sans effet
    /// sur un autre widget.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`].
    pub fn set_scroll(&mut self, id: WidgetId, offset: i64) -> Result<(), UiError> {
        let i = self.index(id)?;
        self.set_offset(i, offset);
        Ok(())
    }

    /// Demande le décalage de la pile défilante `i` ; la géométrie est
    /// relue au passage suivant.
    fn set_offset(&mut self, i: u32, offset: i64) {
        let Some(node) = self.slot(i).and_then(|s| s.node) else {
            return;
        };
        if !self.tree.style(node).is_ok_and(|st| st.scroll) {
            return;
        }
        // Borné au contenu au placement suivant (la géométrie n'est peut-être
        // pas encore connue : une zone neuve garde le décalage demandé).
        let wanted = i32::try_from(offset.clamp(0, i64::from(i32::MAX))).unwrap_or(0);
        let wanted = Fixed::from_int(wanted);
        if self.tree.scroll(node) != Some(wanted) {
            let _ = self.tree.set_scroll(node, wanted);
            self.geometry_dirty = true;
        }
    }

    /// Liste d'affichage au dernier [`Ui::frame`].
    #[must_use]
    pub fn display_list(&self, id: WidgetId) -> Option<&DisplayList> {
        let i = self.index(id).ok()?;
        self.slot(i).map(|s| &s.list)
    }

    /// Les textes dessinés au dernier [`Ui::frame`] : la boîte entière de
    /// chaque paragraphe et ce que les rognages en laissent voir. Pour les
    /// essais, qui vérifient qu'aucun texte n'en recouvre un autre ni n'est
    /// coupé.
    #[cfg(any(test, feature = "witness"))]
    pub fn text_boxes(&mut self) -> alloc::vec::Vec<(Rect, Rect)> {
        let mut work = self.default_work();
        let mut boxes = alloc::vec::Vec::new();
        // Ce qu'une infobulle recouvre ne se voit pas : la couche, opaque,
        // vient en fin d'ordre.
        let tip = self.tip();
        let cover = tip.and_then(|t| self.rect(t));
        let mut under = cover.is_some();
        for i in self.order.clone() {
            let id = self.id_of(i);
            if tip == Some(id) {
                under = false;
            }
            let Some(s) = self.slot(i).filter(|s| s.live) else {
                continue;
            };
            let mut clips = alloc::vec![s.list_clip];
            let items = s.list.items().to_vec();
            for item in items {
                let clip = clips.last().copied().unwrap_or(Rect::EMPTY);
                match item {
                    Item::PushClip(r) => clips.push(clip.intersect(&r)),
                    Item::PopClip => {
                        clips.pop();
                    }
                    Item::Text {
                        origin,
                        text,
                        width,
                        lines,
                        ..
                    } => {
                        let Some(Ok((p, _))) = self
                            .texts
                            .paint_paragraph(id, text, width, lines, &mut work)
                        else {
                            continue;
                        };
                        let all = Rect::from_ltrb(
                            origin.x,
                            origin.y,
                            origin.x.saturating_add(p.width().ceil()),
                            origin.y.saturating_add(p.height().ceil()),
                        );
                        let visible = all.intersect(&clip);
                        if !(under && cover.is_some_and(|c| !c.intersect(&visible).is_empty())) {
                            boxes.push((all, visible));
                        }
                    }
                    _ => {}
                }
            }
        }
        boxes
    }

    /// Rend le widget inactif (ou actif) ; son sous-arbre hérite de son
    /// inactivité. Un widget est inactif s'il l'est lui-même ou si un
    /// ancêtre l'est : réactiver un enfant d'un parent inactif ne le
    /// réactive pas. Un widget qui devient inactif perd survol, pression,
    /// capture et focus ; celui qui capturait reçoit `PointerCancel`, celui
    /// qui avait le focus `FocusOut`, au début de l'entrée ou de l'image
    /// suivante.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`].
    pub fn set_disabled(&mut self, id: WidgetId, disabled: bool) -> Result<(), UiError> {
        let i = self.index(id)?;
        if let Some(s) = self.slot_mut(i) {
            s.own_disabled = disabled;
        }
        self.stack.clear();
        push_counted(&mut self.stack, i, &mut self.growth);
        while let Some(k) = self.stack.pop() {
            // Parent traité avant ses enfants (pile en profondeur).
            let inherited = self
                .slot(k)
                .and_then(|s| s.parent)
                .and_then(|p| self.slot(p))
                .is_some_and(|p| p.state.disabled);
            let Some(s) = self.slots.get_mut(usize::try_from(k).unwrap_or(usize::MAX)) else {
                continue;
            };
            let now = s.own_disabled || inherited;
            if s.state.disabled != now {
                s.state.disabled = now;
                if now {
                    s.state.hovered = false;
                    s.state.pressed = false;
                    s.state.focused = false;
                    s.state.focus_visible = false;
                }
                self.enqueue(k);
                if now {
                    if self.hover == Some(k) {
                        self.hover = None;
                    }
                    if self.focus == Some(k) {
                        self.focus = None;
                        self.pending_focus_out = Some(k);
                    }
                    if self.capture == Some(k) {
                        self.capture = None;
                        self.pending_cancel = Some(k);
                    }
                }
            }
            let n = self.slot(k).map_or(0, |s| s.children.len());
            for c in 0..n {
                let child = self.slot(k).and_then(|s| s.children.get(c).copied());
                if let Some(child) = child {
                    push_counted(&mut self.stack, child, &mut self.growth);
                }
            }
        }
        Ok(())
    }

    /// Livre les événements dus aux désactivations (voir
    /// `pending_cancel`).
    fn flush_deferred(&mut self, clipboard: &mut dyn Clipboard, work: &mut Work) {
        if let Some(c) = self.pending_cancel.take() {
            self.call(c, &Event::PointerCancel, clipboard, work);
        }
        if let Some(f) = self.pending_focus_out.take() {
            self.call(f, &Event::FocusOut, clipboard, work);
        }
    }

    /// Widget focalisé.
    #[must_use]
    pub fn focused(&self) -> Option<WidgetId> {
        self.focus.map(|i| self.id_of(i))
    }

    /// Widget survolé.
    #[must_use]
    pub fn hovered(&self) -> Option<WidgetId> {
        self.hover.map(|i| self.id_of(i))
    }

    /// Widget qui capture le pointeur.
    #[must_use]
    pub fn captured(&self) -> Option<WidgetId> {
        self.capture.map(|i| self.id_of(i))
    }

    /// Donne le focus (programme) ; `visible` : anneau dessiné. `None` :
    /// plus aucun focus.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`] si le widget n'existe pas, est inactif ou
    /// ne prend pas le focus.
    pub fn set_focus(
        &mut self,
        id: Option<WidgetId>,
        visible: bool,
        work: &mut Work,
    ) -> Result<(), UiError> {
        let target = match id {
            Some(id) => {
                let i = self.index(id)?;
                if !self.focusable(i) {
                    return Err(UiError::UnknownWidget);
                }
                Some(i)
            }
            None => None,
        };
        let clipboard = &mut crate::event::NoClipboard;
        self.flush_deferred(clipboard, work);
        let moved = self.move_focus(target, visible, clipboard, work);
        let settled = self.settle_focus(clipboard, work);
        moved.and(settled)
    }

    /// Demandes de focus perdues depuis la création : au-delà de
    /// [`MAX_FOCUS_ROUNDS`] changements demandés pour une même entrée.
    #[must_use]
    pub const fn dropped_focus_requests(&self) -> u64 {
        self.dropped_focus
    }

    // ---- Actions ------------------------------------------------------

    /// Vide et rend les actions signalées par les widgets, dans l'ordre.
    pub fn drain_actions(&mut self) -> impl Iterator<Item = Action> + '_ {
        self.actions.queue.drain(..)
    }

    /// Actions perdues parce que la file était pleine.
    #[must_use]
    pub const fn lost_actions(&self) -> u32 {
        self.actions.lost
    }

    // ---- Compteurs ----------------------------------------------------

    /// Agrandissements de tampons, mises en forme et englobants de glyphes
    /// gardés depuis la création : constant en régime établi (aucune
    /// allocation par image).
    #[must_use]
    pub fn allocations(&self) -> u64 {
        let lists = self
            .slots
            .iter()
            .map(|s| u64::from(s.list.grew()))
            .fold(u64::from(self.scratch.grew()), u64::saturating_add);
        self.growth
            .saturating_add(lists)
            .saturating_add(self.texts.shaped())
            .saturating_add(self.texts.ink_outlines())
    }

    /// Textes qu'un widget a voulu dessiner et que le rendu ne dessinera
    /// pas, comptés à chaque dessin de widget depuis la création ; 0
    /// attendu. Deux causes, toutes deux des fautes du widget : le texte
    /// appartient à un autre (un texte du magasin est au premier widget
    /// qui le dessine ; le dessin est refusé, rien n'entre dans la liste),
    /// ou le même widget l'a dessiné à deux largeurs dans la même liste
    /// (un texte n'a qu'une mise en forme dessinée : la dernière demandée
    /// l'emporte, l'élément de l'autre reste sans paragraphe).
    #[must_use]
    pub const fn missing_texts(&self) -> u32 {
        self.missing_texts
    }

    /// Budget par défaut d'un [`Ui::frame`] ou d'un [`Ui::dispatch`] :
    /// celui de la mise en page, plus [`WORK_PER_WIDGET`] pas par widget
    /// et [`Work::PER_BYTE`] (256) par octet de texte vivant
    /// ([`TextStore::bytes`]). Un texte courant en coûte une trentaine par
    /// octet pour une image entière : ce budget couvre tout contenu borné
    /// (un texte de [`MAX_TEXT_BYTES`] compris) avec une marge de huit.
    ///
    /// [`MAX_TEXT_BYTES`]: crate::text::MAX_TEXT_BYTES
    #[must_use]
    pub fn default_work(&self) -> Work {
        let widgets = u64::try_from(self.live).unwrap_or(u64::MAX);
        Work::new(
            self.tree
                .default_work()
                .saturating_add(widgets.saturating_mul(WORK_PER_WIDGET))
                .saturating_add(self.texts.bytes().saturating_mul(Work::PER_BYTE)),
        )
    }

    /// Textes mis en forme tronqués parce que des images se sont épuisées
    /// ([`Ui::frame`]) ; 0 en temps normal.
    #[must_use]
    pub fn truncated_texts(&self) -> usize {
        self.texts.truncated()
    }

    // ---- Invalidation -------------------------------------------------

    fn enqueue(&mut self, i: u32) {
        let Some(s) = self.slots.get_mut(usize::try_from(i).unwrap_or(usize::MAX)) else {
            return;
        };
        if s.live && !s.queued {
            s.queued = true;
            push_counted(&mut self.queue, i, &mut self.growth);
        }
    }

    fn relayout_index(&mut self, i: u32) {
        if let Some(n) = self.slot(i).and_then(|s| s.node) {
            let _ = self.tree.mark_dirty(n);
            self.layout_dirty = true;
        }
        self.enqueue(i);
    }

    fn apply(&mut self, i: u32, reply: Reply) {
        if reply.layout {
            self.relayout_index(i);
        } else if reply.paint {
            self.enqueue(i);
        }
    }

    fn set_state(&mut self, i: u32, f: impl FnOnce(&mut State)) {
        let Some(s) = self.slots.get_mut(usize::try_from(i).unwrap_or(usize::MAX)) else {
            return;
        };
        let before = s.state;
        f(&mut s.state);
        if s.state != before {
            self.enqueue(i);
        }
    }

    // ---- Passage d'image -----------------------------------------------

    /// Met l'interface à jour pour une fenêtre de `size` : mise en page si
    /// besoin, géométrie relue si elle a pu changer, listes refaites pour
    /// les seuls widgets salis ; les pixels à refaire s'accumulent dans la
    /// région de [`Ui::take_damage`].
    ///
    /// **Budget épuisé : dégradation sûre.** L'image qui s'épuise n'est
    /// pas faite (les listes gardées, donc l'image d'avant, restent). Pour
    /// que la fenêtre ne reste jamais vide indéfiniment, chaque image
    /// épuisée de suite divise par quatre la longueur des textes mis en
    /// forme ([`TextStore::cap`] : 64 Kio, 16 Kio, 4 Kio… puis 0, à la
    /// neuvième) : les textes plus longs sont mis en forme et dessinés
    /// tronqués, le reste de l'interface en entier. C'est déterministe (la
    /// même suite de budgets donne la même suite de bornes) et signalé :
    /// [`Ui::truncated_texts`] compte les textes tronqués. Un budget plus
    /// grand que celui de la dernière image épuisée efface la dégradation,
    /// et tout est remis en forme en entier. Avec [`Ui::default_work`],
    /// rien de cela n'arrive à un contenu borné.
    ///
    /// # Errors
    /// [`UiError::Exhausted`] si `work` est dépassé : l'appelant rappelle
    /// `frame` (image suivante), qui coupe davantage. Un budget sous ce
    /// que demande l'interface sans aucun texte échoue toujours ;
    /// [`UiError::Layout`].
    pub fn frame(&mut self, size: Size, work: &mut Work) -> Result<FrameStats, UiError> {
        let left = work.limit().saturating_sub(work.spent());
        if left > self.starved_at {
            self.starved = 0;
        }
        let cap = crate::text::MAX_TEXT_BYTES
            .checked_shr(u32::from(self.starved).saturating_mul(2))
            .unwrap_or(0);
        if self.texts.set_cap(cap) {
            self.relayout_all();
        }
        let result = self.frame_within(size, work);
        if matches!(result, Err(UiError::Exhausted)) {
            self.starved = self.starved.saturating_add(1).min(MAX_STARVED);
            self.starved_at = left;
        }
        result
    }

    fn frame_within(&mut self, size: Size, work: &mut Work) -> Result<FrameStats, UiError> {
        let mut stats = FrameStats::default();
        if self.pending_cancel.is_some() || self.pending_focus_out.is_some() {
            let clipboard = &mut crate::event::NoClipboard;
            self.flush_deferred(clipboard, work);
            self.settle_focus(clipboard, work)?;
        }
        if size != self.size {
            let old = Rect::from_origin_size(Point::ORIGIN, self.size);
            let new = Rect::from_origin_size(Point::ORIGIN, size);
            // La zone découverte n'est couverte par aucune liste.
            self.damage.add(new);
            let _ = old;
            self.size = size;
            self.layout_dirty = true;
        }
        if self.order_dirty {
            self.rebuild_order();
        }
        if self.layout_dirty {
            let root = self
                .slot(self.root)
                .and_then(|s| s.node)
                .ok_or(UiError::UnknownWidget)?;
            let w = Fixed::from_int(i32::try_from(size.width).unwrap_or(i32::MAX));
            let h = Fixed::from_int(i32::try_from(size.height).unwrap_or(i32::MAX));
            self.tree.compute_with(root, w, h, &mut self.texts, work)?;
            for k in 0..self.layers.len() {
                let node = self
                    .layers
                    .get(k)
                    .and_then(|l| self.slot(l.root))
                    .and_then(|s| s.node);
                if let Some(node) = node {
                    self.tree.compute_fit(node, w, h, &mut self.texts, work)?;
                }
            }
            self.layout_dirty = false;
            self.geometry_dirty = true;
            stats.laid_out = true;
        }
        if self.geometry_dirty {
            stats.placed = self.place_all(work)?;
            self.geometry_dirty = false;
        }
        if let Some((i, rel)) = self.pending_reveal.take() {
            if let Some(o) = self.slot(i).filter(|s| s.live).map(|s| s.rect.origin()) {
                self.reveal(i, rel.translate(o.x, o.y));
            }
            if self.geometry_dirty {
                stats.placed = stats.placed.saturating_add(self.place_all(work)?);
                self.geometry_dirty = false;
            }
        }
        let (painted, changed, effects) = self.paint_queued(work)?;
        stats.painted = painted;
        stats.changed = changed;
        stats.effects = effects;
        Ok(stats)
    }

    /// Ordre de dessin : l'arbre, puis chaque couche de la plus basse à la
    /// plus haute (chacune en préfixe, d'un seul tenant).
    fn rebuild_order(&mut self) {
        self.order.clear();
        for k in 0..=self.layers.len() {
            let top = match k.checked_sub(1) {
                None => self.root,
                Some(l) => {
                    let Some(layer) = self.layers.get_mut(l) else {
                        break;
                    };
                    layer.start = self.order.len();
                    layer.root
                }
            };
            self.stack.clear();
            push_counted(&mut self.stack, top, &mut self.growth);
            while let Some(i) = self.stack.pop() {
                push_counted(&mut self.order, i, &mut self.growth);
                let Some(s) = self.slots.get(usize::try_from(i).unwrap_or(usize::MAX)) else {
                    continue;
                };
                for &c in s.children.iter().rev() {
                    if self.stack.len() == self.stack.capacity() {
                        self.growth = self.growth.saturating_add(1);
                    }
                    self.stack.push(c);
                }
            }
        }
        self.order_dirty = false;
    }

    /// Tranche de l'ordre où cherchent le pointeur (toutes les couches)
    /// quand une couche est ouverte.
    fn pointer_range(&self) -> core::ops::Range<usize> {
        if !self.modal() {
            return self.layer_range(None);
        }
        let start = self.layers.first().map_or(0, |l| l.start);
        start..self.order.len()
    }

    /// Tranche de l'ordre de la couche `k` (`None` : l'arbre sans couche).
    fn layer_range(&self, k: Option<usize>) -> core::ops::Range<usize> {
        let end_of = |k: usize| {
            self.layers
                .get(k.saturating_add(1))
                .map_or(self.order.len(), |l| l.start)
        };
        match k {
            None => 0..self.layers.first().map_or(self.order.len(), |l| l.start),
            Some(k) => self.layers.get(k).map_or(0, |l| l.start)..end_of(k),
        }
    }

    /// Relit les cadres de haut en bas (l'ordre préfixe place le parent
    /// avant ses enfants) ; un widget déplacé ou dont le rognage change est
    /// redessiné.
    fn place_all(&mut self, work: &mut Work) -> Result<u32, UiError> {
        let mut placed = 0u32;
        let window = Rect::from_origin_size(Point::ORIGIN, self.size);
        for k in 0..self.order.len() {
            if !work.spend(1) {
                return Err(UiError::Exhausted);
            }
            let Some(&i) = self.order.get(k) else { break };
            let Some(s) = self.slot(i) else { continue };
            let Some(node) = s.node else { continue };
            let parent_hidden = s
                .parent
                .and_then(|p| self.slot(p))
                .is_some_and(|p| p.hidden);
            let hidden = s.own_hidden || parent_hidden || self.tree.shown(node) == Some(false);
            let (frame, clip) = match s.parent.and_then(|p| self.slot(p)) {
                None => {
                    let f = self.tree.frame(node).unwrap_or_default();
                    let origin = self
                        .layers
                        .iter()
                        .find(|l| l.root == i)
                        .map_or(Point::ORIGIN, |l| {
                            self.layer_origin(l, frame_rect(f).size())
                        });
                    (
                        Frame {
                            x: Fixed::from_int(origin.x),
                            y: Fixed::from_int(origin.y),
                            ..f
                        },
                        window,
                    )
                }
                Some(p) => {
                    let pnode = p.node.ok_or(UiError::UnknownWidget)?;
                    let frame = self
                        .tree
                        .place_child(p.frame, node)
                        .ok_or(UiError::UnknownWidget)?;
                    let scrolls = self.tree.style(pnode).is_ok_and(|st| st.scroll);
                    let clip = if scrolls {
                        let vp = self.tree.viewport_at(p.frame, pnode).unwrap_or(p.frame);
                        p.clip.intersect(&frame_rect(vp))
                    } else {
                        p.clip
                    };
                    (frame, clip)
                }
            };
            // Caché : rien ne se dessine ni ne se touche.
            let clip = if hidden { Rect::EMPTY } else { clip };
            // Une couche garde la dernière place de son widget d'ancre.
            if let Some(k) = self.layers.iter().position(|l| l.root == i)
                && let Some(Anchor::Widget(w)) = self.layers.get(k).map(|l| l.anchor)
                && let Some(r) = self.rect(w)
                && let Some(l) = self.layers.get_mut(k)
            {
                l.last = edges(r);
            }
            self.set_hidden_index(i, hidden);
            let rect = frame_rect(frame);
            // Le décalage demandé est gardé borné : un dépassement ne
            // s'accumule pas.
            if let Some(off) = self.tree.scroll(node) {
                let _ = self.tree.set_scroll(node, off);
            }
            let scroll = scroll_of(&self.tree, node, frame);
            let s = self
                .slots
                .get_mut(usize::try_from(i).unwrap_or(usize::MAX))
                .ok_or(UiError::UnknownWidget)?;
            s.frame = frame;
            // Un nouveau décalage (ou contenu) redessine la zone elle-même :
            // sa barre en dépend.
            if s.rect != rect || s.clip != clip || s.scroll != scroll {
                s.rect = rect;
                s.clip = clip;
                s.scroll = scroll;
                self.enqueue(i);
            }
            placed = placed.saturating_add(1);
        }
        Ok(placed)
    }

    /// Refait la liste des widgets salis ; une liste qui change abîme son
    /// ancienne et sa nouvelle emprise.
    fn paint_queued(&mut self, work: &mut Work) -> Result<(u32, u32, u32), UiError> {
        let mut painted = 0u32;
        let mut changed = 0u32;
        let mut effects = 0u32;
        let mut k = 0usize;
        while let Some(&i) = self.queue.get(k) {
            if !work.spend(1) {
                // Le reste de la file attend le passage suivant.
                self.queue.drain(..k);
                return Err(UiError::Exhausted);
            }
            k = k.saturating_add(1);
            let idx = usize::try_from(i).unwrap_or(usize::MAX);
            let Some(s) = self.slots.get_mut(idx) else {
                continue;
            };
            s.queued = false;
            if !s.live {
                continue;
            }
            let Some(mut widget) = s.widget.take() else {
                continue;
            };
            let (rect, clip, state) = (s.rect, s.clip, s.state);
            self.scratch.clear();
            if let Some(e) = self
                .layers
                .iter()
                .find(|l| l.root == i)
                .map(|l| l.effects)
                .filter(|e| *e != LayerEffects::default())
            {
                self.scratch.push(Item::Effect {
                    rect,
                    opacity: e.opacity,
                    elevation: e.elevation,
                    material: e.material,
                });
                effects = effects.saturating_add(1);
            }
            let mut cx = PaintCx {
                id: WidgetId {
                    index: i,
                    generation: s.generation,
                },
                rect,
                state,
                dir: self.dir,
                texts: &mut self.texts,
                atlas: self.atlas.as_ref(),
                work,
                scroll: s.scroll,
            };
            widget.paint(&mut cx, &mut self.scratch);
            self.missing_texts = self.missing_texts.saturating_add(self.texts.take_refused());
            let items = self.scratch.items().len();
            let s = self.slots.get_mut(idx).ok_or(UiError::UnknownWidget)?;
            s.widget = Some(widget);
            if !work.spend(items) {
                // La liste refaite n'est pas gardée : le widget reste sale.
                s.queued = true;
                self.queue.drain(..k.saturating_sub(1));
                return Err(UiError::Exhausted);
            }
            painted = painted.saturating_add(1);
            // La liste refaite est gardée : ses textes deviennent ceux que
            // le rendu dessine.
            self.texts.commit(&self.scratch);
            let (bounds, missing) = jaspe_display::bounds(
                self.scratch.items(),
                clip,
                &ListPainter {
                    texts: &self.texts,
                    atlas: None,
                    icon_fn: None,
                    icon_draw: None,
                    image_draw: None,
                    images: None,
                    caches: None,
                },
            );
            self.missing_texts = self.missing_texts.saturating_add(missing);
            let s = self.slots.get_mut(idx).ok_or(UiError::UnknownWidget)?;
            if s.list.same_items(&self.scratch) && s.bounds == bounds && s.list_clip == clip {
                continue;
            }
            changed = changed.saturating_add(1);
            self.damage.add(s.bounds);
            self.damage.add(bounds);
            s.bounds = bounds;
            s.list_clip = clip;
            s.list.assign(&self.scratch);
        }
        self.queue.clear();
        Ok((painted, changed, effects))
    }

    /// Rend et vide la région abîmée depuis le dernier appel (rognée à la
    /// fenêtre).
    pub fn take_damage(&mut self) -> Region {
        let mut d = core::mem::take(&mut self.damage);
        d.clip(&Rect::from_origin_size(Point::ORIGIN, self.size));
        d
    }

    /// Région abîmée en attente (sans la vider).
    #[must_use]
    pub const fn damage(&self) -> &Region {
        &self.damage
    }

    // ---- Rendu --------------------------------------------------------

    /// Dessine dans `canvas` les zones `region` ; le pixel (0, 0) du
    /// canevas est le point `origin` de la fenêtre (rendu d'une bande :
    /// des bandes disjointes se dessinent sur des fils différents, `&self`
    /// est partagé). Chaque zone reçoit d'abord le fond, puis les listes
    /// des widgets qui la touchent, dans l'ordre de l'arbre. Textes et
    /// icônes passent par les caches du fil (`res`). Chaque texte est rogné
    /// à son emprise (l'encre de sa mise en forme), celle que les dégâts
    /// couvrent.
    ///
    /// Rend le nombre de textes que le rendu n'a pas trouvés (0 attendu ;
    /// sinon un texte modifié sans que son widget soit redessiné, ou un
    /// même texte dessiné à deux clés).
    pub fn render(
        &self,
        canvas: &mut Canvas<'_>,
        origin: Point,
        region: &Region,
        res: &mut Resources<'_>,
    ) -> u32 {
        self.render_images(canvas, origin, region, res, None)
    }

    /// Comme [`Ui::render`], les images fixes ([`Item::Image`]) étant
    /// dessinées par `images` plutôt que par le crochet
    /// [`Ui::set_image_draw`].
    pub fn render_with(
        &self,
        canvas: &mut Canvas<'_>,
        origin: Point,
        region: &Region,
        res: &mut Resources<'_>,
        images: &mut dyn Images,
    ) -> u32 {
        self.render_images(canvas, origin, region, res, Some(images))
    }

    fn render_images(
        &self,
        canvas: &mut Canvas<'_>,
        origin: Point,
        region: &Region,
        res: &mut Resources<'_>,
        images: Option<&mut dyn Images>,
    ) -> u32 {
        let palette = res.palette;
        let color = |t: Token| Color::from_argb(palette.get(t).argb());
        let mut painter = ListPainter {
            texts: &self.texts,
            atlas: self.atlas.as_ref(),
            icon_fn: self.icon_fn,
            icon_draw: self.icon_draw,
            image_draw: self.image_draw,
            images,
            caches: Some((&mut *res.glyphs, &mut *res.icons)),
        };
        // En unités de l'interface : le canevas porte l'échelle.
        let band = Rect::from_origin_size(origin, canvas.logical_size());
        let (dx, dy) = (origin.x.saturating_neg(), origin.y.saturating_neg());
        let mut missing = 0u32;
        for r in region.rects() {
            let area = r.intersect(&band);
            if area.is_empty() {
                continue;
            }
            canvas.set_clip(PanRect::plain(area.translate(dx, dy)));
            if self.opaque {
                canvas.fill_rect(area.translate(dx, dy), color(self.background));
            }
            for &i in &self.order {
                let Some(s) = self.slot(i) else { continue };
                if !s.live || !s.bounds.intersects(&area) {
                    continue;
                }
                let base = area.intersect(&s.list_clip);
                let lost = jaspe_display::draw(
                    canvas,
                    s.list.items(),
                    base,
                    (dx, dy),
                    &palette,
                    &mut painter,
                );
                missing = missing.saturating_add(lost);
            }
        }
        canvas.reset_clip();
        missing
    }

    // ---- Entrées ------------------------------------------------------

    fn focusable(&self, i: u32) -> bool {
        self.slot(i).is_some_and(|s| {
            s.live
                && !s.state.disabled
                && !s.hidden
                && s.widget.as_ref().is_some_and(|w| w.focusable())
        })
    }

    /// Widget interactif le plus haut sous `p` (le dernier dessiné), même
    /// inactif : un widget inactif cache ceux qu'il recouvre.
    fn hit(&self, p: Point, work: &mut Work) -> Result<Option<u32>, UiError> {
        let range = self.pointer_range();
        for &i in self.order.get(range).unwrap_or_default().iter().rev() {
            if !work.spend(1) {
                return Err(UiError::Exhausted);
            }
            let Some(s) = self.slot(i) else { continue };
            if s.live
                && s.rect.contains(p)
                && s.clip.contains(p)
                && s.widget.as_ref().is_some_and(|w| w.interactive())
            {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }

    /// Widget le plus profond sous `p`, interactif ou non (molette).
    fn deepest(&self, p: Point, work: &mut Work) -> Result<Option<u32>, UiError> {
        let range = self.pointer_range();
        for &i in self.order.get(range).unwrap_or_default().iter().rev() {
            if !work.spend(1) {
                return Err(UiError::Exhausted);
            }
            let Some(s) = self.slot(i) else { continue };
            if s.live && s.rect.contains(p) && s.clip.contains(p) {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }

    /// Livre `event` au widget `i` ; rend sa réponse.
    fn call(
        &mut self,
        i: u32,
        event: &Event,
        clipboard: &mut dyn Clipboard,
        work: &mut Work,
    ) -> Reply {
        let idx = usize::try_from(i).unwrap_or(usize::MAX);
        let Some(s) = self.slots.get_mut(idx) else {
            return Reply::IGNORED;
        };
        if !s.live {
            return Reply::IGNORED;
        }
        let Some(mut widget) = s.widget.take() else {
            return Reply::IGNORED;
        };
        let mut cx = EventCx {
            id: WidgetId {
                index: i,
                generation: s.generation,
            },
            rect: s.rect,
            state: s.state,
            dir: self.dir,
            texts: &mut self.texts,
            actions: &mut self.actions,
            clipboard,
            work,
            requests: Requests::default(),
            // Décalage courant (une demande faite par une entrée précédente
            // du même passage compte déjà), étendue du dernier placement.
            scroll: s.node.and_then(|n| scroll_of(&self.tree, n, s.frame)),
            #[cfg(feature = "engine")]
            repeated: self.clicks.repeated,
        };
        let reply = widget.event(event, &mut cx);
        let requests = cx.requests;
        if let Some(s) = self.slots.get_mut(idx) {
            s.widget = Some(widget);
        }
        self.apply(i, reply);
        if let Some(r) = requests.reveal {
            let o = self.slot(i).map_or(Point::ORIGIN, |s| s.rect.origin());
            self.pending_reveal =
                Some((i, r.translate(o.x.saturating_neg(), o.y.saturating_neg())));
        }
        // Différée : appliquée par `settle_focus` à la fin de l'entrée,
        // jamais au milieu d'un changement de focus.
        if requests.focus {
            self.focus_request = Some(i);
        }
        if let Some(offset) = requests.scroll {
            self.set_offset(i, offset);
        }
        if let Some(all) = requests.close {
            let all = all || self.close_request.is_some_and(|(_, a)| a);
            self.close_request = Some((i, all));
        }
        reply
    }

    /// Applique la fermeture demandée par un widget pendant l'entrée.
    fn apply_close(
        &mut self,
        clipboard: &mut dyn Clipboard,
        work: &mut Work,
    ) -> Result<(), UiError> {
        let Some((i, all)) = self.close_request.take() else {
            return Ok(());
        };
        let k = if all { Some(0) } else { self.layer_of(i) };
        match k {
            Some(k) if k < self.layers.len() => self.close_from(k, clipboard, work),
            _ => Ok(()),
        }
    }

    /// Livre `event` à `i` puis à ses ancêtres tant qu'il n'est pas
    /// consommé ; rend `true` s'il l'est.
    fn bubble(
        &mut self,
        mut i: u32,
        event: &Event,
        clipboard: &mut dyn Clipboard,
        work: &mut Work,
    ) -> Result<bool, UiError> {
        loop {
            if !work.spend(1) {
                return Err(UiError::Exhausted);
            }
            let inactive = self.slot(i).is_none_or(|s| s.state.disabled);
            if !inactive && self.call(i, event, clipboard, work).handled {
                return Ok(true);
            }
            match self.slot(i).and_then(|s| s.parent) {
                Some(p) => i = p,
                None => return Ok(false),
            }
        }
    }

    /// Applique les demandes de focus différées, au plus
    /// [`MAX_FOCUS_ROUNDS`] tours (un changement par tour ; ses `FocusIn`
    /// et `FocusOut` peuvent en demander un autre, appliqué au tour
    /// suivant). Rien n'est récursif : la profondeur de pile ne dépend
    /// pas des widgets.
    fn settle_focus(
        &mut self,
        clipboard: &mut dyn Clipboard,
        work: &mut Work,
    ) -> Result<(), UiError> {
        for _ in 0..MAX_FOCUS_ROUNDS {
            let Some(i) = self.focus_request.take() else {
                return Ok(());
            };
            if !work.spend(1) {
                return Err(UiError::Exhausted);
            }
            if self.focusable(i) && self.focus != Some(i) {
                // L'anneau suit celui du focus qui part : au clavier, il
                // reste visible.
                let visible = self
                    .focus
                    .and_then(|f| self.slot(f))
                    .is_some_and(|s| s.state.focus_visible);
                self.move_focus(Some(i), visible, clipboard, work)?;
            }
        }
        if self.focus_request.take().is_some() {
            self.dropped_focus = self.dropped_focus.saturating_add(1);
        }
        Ok(())
    }

    fn move_focus(
        &mut self,
        to: Option<u32>,
        visible: bool,
        clipboard: &mut dyn Clipboard,
        work: &mut Work,
    ) -> Result<(), UiError> {
        let from = self.focus;
        if from == to {
            if let Some(i) = to {
                self.set_state(i, |s| s.focus_visible = visible);
            }
            return Ok(());
        }
        self.focus = to;
        if let Some(i) = from {
            self.set_state(i, |s| {
                s.focused = false;
                s.focus_visible = false;
            });
            self.call(i, &Event::FocusOut, clipboard, work);
        }
        if let Some(i) = to {
            if let Some(g) = self.roving_group(i)
                && let Some(s) = self.slots.get_mut(usize::try_from(g).unwrap_or(usize::MAX))
            {
                s.roving_last = Some(i);
            }
            self.set_state(i, |s| {
                s.focused = true;
                s.focus_visible = visible;
            });
            self.call(i, &Event::FocusIn, clipboard, work);
            if visible {
                let size = self.slot(i).map_or(Size::new(0, 0), |s| s.rect.size());
                self.pending_reveal = Some((i, Rect::from_origin_size(Point::ORIGIN, size)));
            }
        }
        Ok(())
    }

    /// Fait défiler les zones défilantes ancêtres de `i` pour que `r` soit
    /// visible (le moins possible).
    fn reveal(&mut self, i: u32, r: Rect) {
        let mut cur = self.slot(i).and_then(|s| s.parent);
        let mut r = r;
        while let Some(p) = cur {
            let Some(s) = self.slot(p) else { break };
            cur = s.parent;
            let Some(node) = s.node else { continue };
            let Ok(style) = self.tree.style(node) else {
                continue;
            };
            let Kind::Stack(axis) = style.kind else {
                continue;
            };
            if !style.scroll {
                continue;
            }
            let Some(vp) = self.tree.viewport_at(s.frame, node).map(frame_rect) else {
                continue;
            };
            let (lo, hi, vlo, vhi) = match axis {
                Axis::Vertical => (r.y0(), r.y1(), vp.y0(), vp.y1()),
                Axis::Horizontal => (r.x0(), r.x1(), vp.x0(), vp.x1()),
            };
            // Déplacement à l'écran qui amène `r` dans la vue.
            let shift = if lo < vlo {
                lo.saturating_sub(vlo)
            } else if hi > vhi {
                hi.saturating_sub(vhi).min(lo.saturating_sub(vlo))
            } else {
                0
            };
            // En droite-à-gauche, le défilement horizontal avance vers la
            // gauche : le décalage change à l'inverse de l'écran.
            let delta = if axis == Axis::Horizontal && self.dir == Dir::Rtl {
                shift.saturating_neg()
            } else {
                shift
            };
            if delta != 0 {
                let off = self.tree.scroll(node).unwrap_or(Fixed::ZERO);
                let _ = self
                    .tree
                    .set_scroll(node, off.saturating_add(Fixed::from_int(delta)));
                self.geometry_dirty = true;
                // Pour l'ancêtre suivant, `r` suit le contenu à l'écran,
                // dans les deux sens (relecture 2, M3 : il suivait le
                // décalage, à l'envers en droite-à-gauche).
                r = match axis {
                    Axis::Vertical => r.translate(0, shift.saturating_neg()),
                    Axis::Horizontal => r.translate(shift.saturating_neg(), 0),
                };
            }
        }
    }

    /// Prochain widget focalisable dans l'ordre de l'arbre (sens logique,
    /// le même en droite-à-gauche), en bouclant.
    fn next_focus(&self, back: bool, work: &mut Work) -> Result<Option<u32>, UiError> {
        // Dans la couche du focus, ou la plus haute ; sans couche, l'arbre.
        let range = if !self.modal() {
            self.layer_range(None)
        } else {
            let k = self
                .focus
                .and_then(|f| self.layer_of(f))
                .unwrap_or(self.layers.len().saturating_sub(1));
            self.layer_range(Some(k))
        };
        let order = self.order.get(range).unwrap_or_default();
        let n = order.len();
        if n == 0 {
            return Ok(None);
        }
        let start = self.focus.and_then(|f| order.iter().position(|&i| i == f));
        for step in 1..=n {
            if !work.spend(1) {
                return Err(UiError::Exhausted);
            }
            let k = match (start, back) {
                (Some(s), false) => s.saturating_add(step).checked_rem(n).unwrap_or(0),
                (Some(s), true) => s
                    .saturating_add(n.saturating_mul(2))
                    .saturating_sub(step)
                    .checked_rem(n)
                    .unwrap_or(0),
                (None, false) => step.saturating_sub(1),
                (None, true) => n.saturating_sub(step),
            };
            if let Some(&i) = order.get(k)
                && self.focusable(i)
                && self.tab_stop(i, work)?
            {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }

    /// Groupe à focus itinérant de `i` : son plus proche ancêtre qui en
    /// est un (au plus `MAX_DEPTH` ancêtres).
    fn roving_group(&self, i: u32) -> Option<u32> {
        let mut cur = self.slot(i).and_then(|s| s.parent);
        for _ in 0..jaspe_layout::MAX_DEPTH {
            let p = cur?;
            let s = self.slot(p)?;
            if s.widget.as_ref().is_some_and(|w| w.roving().is_some()) {
                return Some(p);
            }
            cur = s.parent;
        }
        None
    }

    /// Le focalisable `i` est-il un arrêt de tabulation ? Hors d'un groupe
    /// itinérant, oui ; dans un groupe, s'il en est le membre retenu, ou
    /// le premier membre focalisable quand le retenu ne l'est plus.
    fn tab_stop(&self, i: u32, work: &mut Work) -> Result<bool, UiError> {
        let Some(g) = self.roving_group(i) else {
            return Ok(true);
        };
        let kept = self
            .slot(g)
            .and_then(|s| s.roving_last)
            .filter(|&m| self.focusable(m) && self.roving_group(m) == Some(g));
        if let Some(m) = kept {
            return Ok(m == i);
        }
        Ok(self.roving_member(g, None, false, work)? == Some(i))
    }

    /// Membre focalisable de `g` : après `from` (avant si `back`) dans
    /// l'ordre de l'arbre, ou le premier (le dernier si `back`) sans
    /// `from`.
    fn roving_member(
        &self,
        g: u32,
        from: Option<u32>,
        back: bool,
        work: &mut Work,
    ) -> Result<Option<u32>, UiError> {
        let mut seen = from.is_none();
        let mut found = None;
        for &i in &self.order {
            if !work.spend(1) {
                return Err(UiError::Exhausted);
            }
            if Some(i) == from {
                if back {
                    return Ok(found);
                }
                seen = true;
                continue;
            }
            if self.focusable(i) && self.roving_group(i) == Some(g) {
                if back {
                    found = Some(i);
                } else if seen {
                    return Ok(Some(i));
                }
            }
        }
        Ok(if back && from.is_none() { found } else { None })
    }

    /// Flèche, Début ou Fin non consommée dans un groupe itinérant : le
    /// membre où va le focus.
    fn roving_target(&self, key: Key, work: &mut Work) -> Result<Option<u32>, UiError> {
        let Some(f) = self.focus else { return Ok(None) };
        let Some(g) = self.roving_group(f) else {
            return Ok(None);
        };
        let Some(roving) = self
            .slot(g)
            .and_then(|s| s.widget.as_ref())
            .and_then(|w| w.roving())
        else {
            return Ok(None);
        };
        let rtl = self.dir == Dir::Rtl;
        let next = match (roving.axis, key) {
            (_, Key::Home) => return self.roving_member(g, None, false, work),
            (_, Key::End) => return self.roving_member(g, None, true, work),
            (Axis::Horizontal, Key::Right) | (Axis::Vertical, Key::Down) => {
                !(rtl && roving.axis == Axis::Horizontal)
            }
            (Axis::Horizontal, Key::Left) => rtl,
            (Axis::Vertical, Key::Up) => false,
            _ => return Ok(None),
        };
        let to = self.roving_member(g, Some(f), !next, work)?;
        if to.is_some() || !roving.wrap {
            return Ok(to);
        }
        self.roving_member(g, None, !next, work)
    }

    fn update_hover(&mut self, at: Option<Point>, work: &mut Work) -> Result<(), UiError> {
        let hit = match at {
            Some(p) => self.hit(p, work)?,
            None => None,
        };
        // Pendant une capture, seul le widget capturant peut être survolé.
        let hit = match self.capture {
            Some(c) if hit != Some(c) => None,
            _ => hit,
        };
        let hit = hit.filter(|&i| self.slot(i).is_some_and(|s| !s.state.disabled));
        if hit != self.hover {
            if let Some(old) = self.hover {
                self.set_state(old, |s| s.hovered = false);
            }
            if let Some(new) = hit {
                self.set_state(new, |s| s.hovered = true);
            }
            self.hover = hit;
        }
        if let Some(c) = self.capture {
            let inside = hit == Some(c);
            self.set_state(c, |s| s.pressed = inside);
        }
        Ok(())
    }

    /// Route une entrée : pointeur au widget capturant ou à celui sous le
    /// pointeur, molette du plus profond vers ses ancêtres, clavier au
    /// widget focalisé puis à ses ancêtres ; Tab et Maj+Tab font tourner
    /// le focus si personne ne les consomme. Les géométries utilisées sont
    /// celles du dernier [`Ui::frame`].
    ///
    /// # Errors
    /// [`UiError::Exhausted`] si `work` est dépassé.
    pub fn dispatch(
        &mut self,
        input: Input,
        clipboard: &mut dyn Clipboard,
        work: &mut Work,
    ) -> Result<(), UiError> {
        self.flush_deferred(clipboard, work);
        let routed = self.route(input, clipboard, work);
        // Même après un budget épuisé : les demandes faites pendant
        // l'entrée sont appliquées ou perdues, jamais gardées pour une
        // autre entrée.
        let closed = self.apply_close(clipboard, work);
        let settled = self.settle_focus(clipboard, work);
        routed.and(closed).and(settled)
    }

    fn route(
        &mut self,
        input: Input,
        clipboard: &mut dyn Clipboard,
        work: &mut Work,
    ) -> Result<(), UiError> {
        if self.order_dirty {
            self.rebuild_order();
        }
        match input {
            Input::PointerMove(p) => {
                self.pointer = Some(p);
                self.update_hover(Some(p), work)?;
                if let Some(t) = self.capture.or(self.hover) {
                    self.call(t, &Event::PointerMove { at: p }, clipboard, work);
                }
            }
            Input::PointerLeave => {
                self.pointer = None;
                self.update_hover(None, work)?;
            }
            Input::PointerDown(p, button) => {
                self.pointer = Some(p);
                self.close_tip();
                if self.capture.is_some() {
                    return Ok(());
                }
                if self.modal() {
                    match self.layer_at(p) {
                        // Hors de toute couche : toutes se ferment, et le
                        // clic n'atteint rien.
                        None => {
                            self.close_from(0, clipboard, work)?;
                            return self.update_hover(Some(p), work);
                        }
                        Some(k) => self.close_from(k.saturating_add(1), clipboard, work)?,
                    }
                    if self.order_dirty {
                        self.rebuild_order();
                    }
                }
                let target = self.hit(p, work)?;
                let Some(t) = target.filter(|&t| self.slot(t).is_some_and(|s| !s.state.disabled))
                else {
                    return Ok(());
                };
                if button == Button::Primary {
                    #[cfg(feature = "engine")]
                    self.clicks.press(p);
                    self.capture = Some(t);
                    self.set_state(t, |s| s.pressed = true);
                }
                if self.focusable(t) {
                    self.move_focus(Some(t), false, clipboard, work)?;
                } else if let Some(f) = self.focus {
                    self.set_state(f, |s| s.focus_visible = false);
                }
                self.update_hover(Some(p), work)?;
                self.bubble(t, &Event::PointerDown { at: p, button }, clipboard, work)?;
            }
            Input::PointerUp(p, button) => {
                self.pointer = Some(p);
                let Some(c) = self.capture else { return Ok(()) };
                if button != Button::Primary {
                    return Ok(());
                }
                let inside = self.hit(p, work)? == Some(c);
                self.capture = None;
                self.set_state(c, |s| s.pressed = false);
                self.call(
                    c,
                    &Event::PointerUp {
                        at: p,
                        button,
                        inside,
                    },
                    clipboard,
                    work,
                );
                self.update_hover(Some(p), work)?;
            }
            Input::Wheel { at, dx, dy } => {
                self.close_tip();
                if self.modal() && self.layer_at(at).is_none() {
                    return Ok(());
                }
                let Some(t) = self.deepest(at, work)? else {
                    return Ok(());
                };
                if !self.bubble(t, &Event::Wheel { dx, dy }, clipboard, work)? {
                    self.scroll_ancestors(t, dx, dy);
                }
                self.pointer = Some(at);
            }
            Input::KeyDown(key, mods) => {
                // Échap ferme d'abord l'infobulle, sans autre effet.
                if key == Key::Escape && self.tip().is_some() {
                    self.close_tip();
                    return Ok(());
                }
                self.close_tip();
                let target = self.focus.unwrap_or(self.root);
                let handled = self.bubble(target, &Event::Key(key, mods), clipboard, work)?;
                let plain = !mods.ctrl && !mods.alt && !mods.shift && !mods.logo;
                if !handled
                    && plain
                    && matches!(
                        key,
                        Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End
                    )
                {
                    if let Some(to) = self.roving_target(key, work)? {
                        self.move_focus(Some(to), true, clipboard, work)?;
                    }
                } else if !handled && plain && key == Key::Escape && self.modal() {
                    let k = self
                        .focus
                        .and_then(|f| self.layer_of(f))
                        .unwrap_or(self.layers.len().saturating_sub(1));
                    self.close_from(k, clipboard, work)?;
                } else if !handled && key == Key::Tab && !mods.ctrl && !mods.alt {
                    let next = self.next_focus(mods.shift, work)?;
                    if next.is_some() {
                        self.move_focus(next, true, clipboard, work)?;
                    }
                }
            }
            Input::Text(c) => {
                self.close_tip();
                if let Some(f) = self.focus {
                    self.bubble(f, &Event::Text(c), clipboard, work)?;
                }
            }
            Input::Blur => {
                // Le relâché ne sera pas vu : la capture est annulée, et le
                // widget le sait (un glisser ne survit pas à un survol).
                if let Some(c) = self.capture.take() {
                    self.set_state(c, |s| s.pressed = false);
                    self.call(c, &Event::PointerCancel, clipboard, work);
                }
                // Une fenêtre qui perd le focus ferme ses menus.
                self.close_from(0, clipboard, work)?;
                self.update_hover(None, work)?;
            }
        }
        Ok(())
    }

    /// Molette non consommée : la zone défilante ancêtre la plus proche
    /// qui peut encore avancer dans ce sens défile.
    fn scroll_ancestors(&mut self, from: u32, dx: i32, dy: i32) {
        let mut cur = Some(from);
        while let Some(i) = cur {
            let Some(s) = self.slot(i) else { break };
            cur = s.parent;
            let Some(node) = s.node else { continue };
            let Ok(style) = self.tree.style(node) else {
                continue;
            };
            let Kind::Stack(axis) = style.kind else {
                continue;
            };
            if !style.scroll {
                continue;
            }
            let d = match axis {
                Axis::Vertical => dy,
                Axis::Horizontal => match self.dir {
                    Dir::Ltr => dx,
                    Dir::Rtl => dx.saturating_neg(),
                },
            };
            if d == 0 {
                continue;
            }
            let before = self.tree.scroll(node).unwrap_or(Fixed::ZERO);
            let wanted = before.saturating_add(Fixed::from_int(d));
            let _ = self.tree.set_scroll(node, wanted);
            let after = self.tree.scroll(node).unwrap_or(Fixed::ZERO);
            // Garder la valeur bornée : un dépassement ne s'accumule pas.
            let _ = self.tree.set_scroll(node, after);
            if after != before {
                self.geometry_dirty = true;
                return;
            }
        }
    }

    /// Pointeur connu (dernière position dans la fenêtre).
    #[must_use]
    pub const fn pointer(&self) -> Option<Point> {
        self.pointer
    }

    // ---- Sémantique ---------------------------------------------------

    /// Écrit l'arbre sémantique, une ligne par widget dans l'ordre de
    /// l'arbre : `ui-tree: button "Refuser" enabled focused`, retrait de
    /// deux espaces par niveau.
    ///
    /// # Errors
    /// Celles de `w`.
    pub fn write_tree(&self, w: &mut dyn fmt::Write) -> fmt::Result {
        for &i in &self.order {
            let Some(s) = self.slot(i) else { continue };
            let Some(widget) = s.widget.as_ref() else {
                continue;
            };
            let mut depth = 0usize;
            let mut p = s.parent;
            while let Some(q) = p {
                depth = depth.saturating_add(1);
                p = self.slot(q).and_then(|s| s.parent);
            }
            w.write_str("ui-tree: ")?;
            for _ in 0..depth {
                w.write_str("  ")?;
            }
            w.write_str(widget.role().name())?;
            if let Some(name) = widget.name().and_then(|t| self.texts.get(t)) {
                w.write_str(" \"")?;
                for c in core::str::from_utf8(name).unwrap_or("").chars() {
                    // Le nom vient de l'application : ni guillemet ni
                    // contrôle ne sortent tels quels.
                    if c == '"' || c == '\\' || c.is_control() {
                        write!(w, "\\u{{{:x}}}", u32::from(c))?;
                    } else {
                        w.write_char(c)?;
                    }
                }
                w.write_str("\"")?;
            }
            w.write_str(if s.state.disabled {
                " disabled"
            } else {
                " enabled"
            })?;
            match widget.checked() {
                Some(true) => w.write_str(" checked")?,
                Some(false) => w.write_str(" unchecked")?,
                None => {}
            }
            if s.state.focused {
                w.write_str(" focused")?;
            }
            if s.state.hovered {
                w.write_str(" hovered")?;
            }
            if s.state.pressed {
                w.write_str(" pressed")?;
            }
            w.write_str("\n")?;
        }
        Ok(())
    }
}

/// Raccourci : un clic primaire (pression puis relâchement) en `p`.
///
/// # Errors
/// Voir [`Ui::dispatch`].
pub fn click(
    ui: &mut Ui<'_, '_>,
    p: Point,
    clipboard: &mut dyn Clipboard,
    work: &mut Work,
) -> Result<(), UiError> {
    ui.dispatch(Input::PointerMove(p), clipboard, work)?;
    ui.dispatch(Input::PointerDown(p, Button::Primary), clipboard, work)?;
    ui.dispatch(Input::PointerUp(p, Button::Primary), clipboard, work)
}

/// Raccourci : une touche sans modificateur.
///
/// # Errors
/// Voir [`Ui::dispatch`].
pub fn press(
    ui: &mut Ui<'_, '_>,
    key: Key,
    clipboard: &mut dyn Clipboard,
    work: &mut Work,
) -> Result<(), UiError> {
    ui.dispatch(Input::KeyDown(key, Mods::NONE), clipboard, work)
}

/// Textes et icônes d'une liste pour `jaspe-display` : le magasin de textes
/// de la fenêtre, et les caches du fil au rendu (sans eux, seule l'encre
/// est lue : calcul de l'emprise).
struct ListPainter<'u, 'f, 'a, 'r, 'i> {
    texts: &'u TextStore<'f, 'a>,
    atlas: Option<&'u Atlas<'a>>,
    icon_fn: Option<IconFn>,
    icon_draw: Option<IconDraw>,
    image_draw: Option<ImageDraw>,
    images: Option<&'i mut (dyn Images + 'i)>,
    caches: Option<(&'r mut GlyphCache, &'r mut IconCache)>,
}

impl Painter for ListPainter<'_, '_, '_, '_, '_> {
    fn text_ink(&self, t: &TextRef) -> Option<Rect> {
        self.texts
            .drawn(t.text, t.rev, t.width, t.lines, t.dir)
            .map(|(_, ink)| ink)
    }

    fn draw_text(
        &mut self,
        canvas: &mut Canvas<'_>,
        t: &TextRef,
        origin: Point,
        color: Color,
        soft: Color,
    ) {
        let Some((glyphs, _)) = self.caches.as_mut() else {
            return;
        };
        let Some((p, _)) = self.texts.drawn(t.text, t.rev, t.width, t.lines, t.dir) else {
            return;
        };
        self.texts
            .draw(t.text, p, glyphs, canvas, origin, color, soft);
    }

    fn draw_icon(
        &mut self,
        canvas: &mut Canvas<'_>,
        icon: IconId,
        size: IconSize,
        origin: Point,
        line: Option<Color>,
        palette: &AppPalette,
    ) {
        if let Some(atlas) = self.atlas
            && let Some(f) = self.icon_fn
            && let Some((_, icons)) = self.caches.as_mut()
        {
            f(atlas, icons, canvas, icon, size, origin, line, palette);
        }
        // Les icônes pré-rendues de l'appelant (logos d'applications) à
        // côté de l'atlas : chacun ne dessine que les siennes.
        if let Some(f) = self.icon_draw
            && self.caches.is_some()
        {
            f(canvas, icon, size, origin, line, palette);
        }
    }

    fn draw_image(&mut self, canvas: &mut Canvas<'_>, image: ImageId, rect: Rect) {
        if self.caches.is_none() {
            return;
        }
        if let Some(images) = self.images.as_mut() {
            images.draw(canvas, image, rect);
        } else if let Some(f) = self.image_draw {
            f(canvas, image, rect);
        }
    }
}

/// Source d'images fixes d'un rendu ([`Ui::render_with`]) : contrairement
/// au crochet [`ImageDraw`], elle porte un état — le compositeur y range
/// les aperçus de ses fenêtres.
pub trait Images {
    /// Dessine l'image `image` dans `rect` du canevas, rognage déjà posé.
    fn draw(&mut self, canvas: &mut Canvas<'_>, image: ImageId, rect: Rect);
}

/// Dessin d'une image fixe ([`Ui::set_image_draw`]) : canevas, image, zone.
pub type ImageDraw = for<'x> fn(&mut Canvas<'x>, ImageId, Rect);

/// Dessin d'une icône pré-rendue ([`Ui::set_icon_draw`]) : canevas, icône,
/// taille, coin haut gauche, forme « trait » dans cette couleur (sinon
/// multicolore), palette.
pub type IconDraw =
    for<'x, 'z> fn(&mut Canvas<'x>, IconId, IconSize, Point, Option<Color>, &'z AppPalette);

/// Dessin d'une icône (pointeur posé par [`Ui::set_atlas`]).
type IconFn = for<'x, 'y, 'z> fn(
    &Atlas<'x>,
    &mut IconCache,
    &mut Canvas<'y>,
    IconId,
    IconSize,
    Point,
    Option<Color>,
    &'z AppPalette,
);

/// Rastérise (par le cache du fil) et pose une icône de l'atlas : au
/// trait `line`, sinon aux couleurs de la palette.
#[allow(clippy::too_many_arguments)]
fn paint_icon(
    atlas: &Atlas<'_>,
    icons: &mut IconCache,
    canvas: &mut Canvas<'_>,
    icon: IconId,
    size: IconSize,
    origin: Point,
    line: Option<Color>,
    palette: &AppPalette,
) {
    let paint = line.map_or_else(|| Paint::from_palette(palette), Paint::Line);
    // Rendue à l'échelle du canevas, posée au pixel.
    let scale = canvas.scale();
    if let Ok(img) = icons.image(atlas, icon, size, u32::from(scale.factor()), &paint) {
        img.draw(canvas, scale.point(origin));
    }
}
