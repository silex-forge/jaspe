//! Mise en page de Jaspe.
//!
//! Un [`Tree`] tient des nœuds dans une arène bornée ([`MAX_NODES`] nœuds
//! vivants, profondeur [`MAX_DEPTH`]) ; chaque nœud a un [`Style`] : piles
//! horizontales et verticales, grille à colonnes égales, superposition, ou
//! feuille de taille fixe ou mesurée ([`Measure`], par exemple du texte
//! multi-ligne par [`text::TextMeasure`]). Tailles intrinsèques, fixes ou
//! qui prennent la place libre, bornées par un minimum et un maximum ;
//! marges et écarts tirés des jetons d'espacement ([`Space`]) ;
//! alignements le long et en travers des piles ; défilement.
//!
//! **Sens de lecture** : l'API ne parle que de début et de fin. Les cadres
//! sont calculés en coordonnées logiques (abscisse comptée depuis le début)
//! relatives au parent ; [`Tree::absolute`] les rend physiques, en miroir
//! exact en droite-à-gauche ([`Tree::set_direction`]). Changer de sens ne
//! recalcule rien.
//!
//! **Modèle** : les largeurs descendent, les hauteurs remontent. Chaque
//! nœud reçoit de son parent une seule largeur par calcul ; trois passes
//! (largeur intrinsèque de bas en haut, hauteur pour cette largeur, puis
//! placement de haut en bas) visitent chacune un nœud au plus une fois, ce
//! qui rend le travail linéaire (à `k log k` près pour la répartition des
//! `k` enfants d'une pile). Le long d'une pile, un enfant part de sa taille
//! intrinsèque ; s'il reste de la place, les enfants [`Dim::Fill`] la
//! prennent selon leur poids ; s'il en manque, les enfants qui ne sont pas
//! de taille fixe rétrécissent en proportion de leur taille, sans passer
//! sous leur minimum (le contenu déborde alors, voir [`Tree::overflows`]).
//! Un enfant qui défile le long de la pile et la remplit cède le premier :
//! ce qu'il ne montre plus se défile, un titre écrasé ne se lit plus.
//!
//! **Calcul incrémental** : chaque nœud garde sa largeur intrinsèque, sa
//! dernière hauteur (pour sa dernière largeur) et la taille de son dernier
//! placement. Une modification salit le nœud et ses ancêtres
//! ([`Tree::set_style`], [`Tree::mark_dirty`], [`Tree::push_child`]…) ;
//! [`Tree::compute`] ne recalcule que les nœuds salis et ceux dont la taille
//! change : un voisin qui ne fait que glisser n'est pas recalculé, puisque
//! son cadre est relatif à son parent. [`Stats`] compte le travail fait.
//!
//! **Bornes** : le travail d'un calcul est compté dans un
//! [`Work`] (le même budget paie la mesure du texte) ; au-delà,
//! [`LayoutError::Exhausted`], sans rien garder de partiel. Tout
//! est en virgule fixe 24.8 ([`Fixed`]), arithmétique saturée ou vérifiée
//! (`clippy::arithmetic_side_effects` refusé dans la crate) ; aucune entrée
//! ne fait paniquer. Pas d'état global : un arbre par fenêtre, `Send` et
//! `Sync`, sans verrou.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

extern crate alloc;

mod solve;
#[cfg(feature = "text")]
pub mod text;

use alloc::vec::Vec;

use jaspe_geom::Rect;
pub use jaspe_geom::{Dir, Fixed, Work};
use jaspe_theme::space;

use solve::{Item, distribute};

/// Nombre maximal de nœuds vivants d'un arbre.
pub const MAX_NODES: usize = 65_536;

/// Profondeur maximale d'un arbre (la racine compte pour un).
pub const MAX_DEPTH: usize = 64;

/// Pas permis à un calcul quelle que soit la taille de l'arbre
/// ([`Tree::default_work`]).
pub const WORK_BASE: u64 = 1 << 16;

/// Pas permis par nœud vivant ([`Tree::default_work`]) : trois passes, la
/// répartition d'une pile et la marge de ses enfants.
pub const WORK_PER_NODE: u64 = 256;

/// Axe d'une pile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    /// Du début à la fin de la ligne.
    Horizontal,
    /// De haut en bas.
    Vertical,
}

/// Contenu d'une feuille.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Content {
    /// Taille fixe.
    Fixed {
        /// Largeur.
        width: Fixed,
        /// Hauteur.
        height: Fixed,
    },
    /// Taille donnée par [`Measure::measure`] sous cette clé.
    Measured(u32),
}

/// Genre d'un nœud.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Pile d'enfants le long d'un axe.
    Stack(Axis),
    /// Grille de colonnes égales, remplie rangée par rangée du début à la
    /// fin.
    Grid {
        /// Nombre de colonnes (zéro vaut un).
        columns: u16,
    },
    /// Enfants superposés dans la même boîte.
    Overlay,
    /// Feuille, sans enfant.
    Leaf(Content),
}

/// Taille le long d'un axe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Dim {
    /// Taille du contenu.
    #[default]
    Auto,
    /// Taille fixe (pixels, 24.8).
    Px(Fixed),
    /// Le long d'une pile : taille du contenu plus une part de la place
    /// libre, selon ce poids (zéro vaut un). En travers d'une pile, dans
    /// une cellule ou une superposition : toute la place offerte.
    Fill(u16),
}

/// Espacement de la charte (§ 4.1, jetons `espace.*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Space {
    /// Aucun.
    #[default]
    Zero,
    /// `xs` (4 px).
    Xs,
    /// `s` (8 px).
    S,
    /// `m` (12 px).
    M,
    /// `l` (16 px).
    L,
    /// `xl` (24 px).
    Xl,
    /// `xxl` (32 px).
    Xxl,
    /// `xxxl` (48 px).
    Xxxl,
}

impl Space {
    /// Valeur en pixels (à 1×), tirée de `jaspe_theme::space`.
    #[must_use]
    pub fn px(self) -> Fixed {
        let v = match self {
            Self::Zero => 0,
            Self::Xs => space::XS,
            Self::S => space::S,
            Self::M => space::M,
            Self::L => space::L,
            Self::Xl => space::XL,
            Self::Xxl => space::XXL,
            Self::Xxxl => space::XXXL,
        };
        Fixed::from_int(i32::try_from(v).unwrap_or(0))
    }
}

/// Marges intérieures, par côté logique.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Edges {
    /// Côté début.
    pub start: Space,
    /// Côté fin.
    pub end: Space,
    /// Haut.
    pub top: Space,
    /// Bas.
    pub bottom: Space,
}

impl Edges {
    /// La même marge des quatre côtés.
    #[must_use]
    pub const fn all(s: Space) -> Self {
        Self {
            start: s,
            end: s,
            top: s,
            bottom: s,
        }
    }
}

/// Alignement en travers d'une pile, dans une cellule ou une
/// superposition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    /// Côté début (ou haut).
    Start,
    /// Centré.
    Center,
    /// Côté fin (ou bas).
    End,
    /// Étiré sur toute la place (sauf taille fixe).
    #[default]
    Stretch,
}

/// Répartition le long d'une pile de la place restée libre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Justify {
    /// Enfants groupés au début.
    #[default]
    Start,
    /// Groupés au centre.
    Center,
    /// Groupés à la fin.
    End,
    /// Place libre partagée entre les enfants.
    SpaceBetween,
}

/// Style d'un nœud.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Style {
    /// Genre.
    pub kind: Kind,
    /// Largeur.
    pub width: Dim,
    /// Hauteur.
    pub height: Dim,
    /// Largeur minimale (l'emporte sur le maximum).
    pub min_width: Fixed,
    /// Largeur maximale.
    pub max_width: Fixed,
    /// Hauteur minimale (l'emporte sur le maximum).
    pub min_height: Fixed,
    /// Hauteur maximale.
    pub max_height: Fixed,
    /// Marges intérieures.
    pub padding: Edges,
    /// Écart entre enfants (piles et grilles, dans les deux sens).
    pub gap: Space,
    /// Alignement des enfants (en travers d'une pile, dans une cellule ou
    /// une superposition).
    pub align: Align,
    /// Alignement propre de ce nœud, qui remplace celui du parent.
    pub align_self: Option<Align>,
    /// Répartition le long d'une pile.
    pub justify: Justify,
    /// Pile défilante : ses enfants gardent leur taille intrinsèque le long
    /// de l'axe et peuvent dépasser ; le décalage est [`Tree::set_scroll`].
    pub scroll: bool,
    /// Replié : le nœud ne prend ni place ni écart, son cadre est vide et
    /// son sous-arbre n'est pas mis en page ([`Tree::shown`]).
    pub collapsed: bool,
    /// Délestage dans une pile horizontale non défilante trop étroite.
    pub shed: Shed,
}

/// Délestage d'un enfant de pile horizontale ([`Style::shed`]) : quand les
/// enfants ne tiennent pas dans la largeur, les enfants [`Shed::Drop`]
/// sont repliés du dernier vers le premier jusqu'à ce que le reste tienne,
/// et les enfants [`Shed::Marker`] (le bouton d'un menu de débordement)
/// n'apparaissent que si au moins un enfant est délesté.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Shed {
    /// Toujours là.
    #[default]
    Keep,
    /// Replié quand la place manque.
    Drop,
    /// Présent seulement quand un enfant est délesté.
    Marker,
}

impl Style {
    /// Style par défaut d'un genre : taille du contenu, aucune borne,
    /// aucune marge, enfants étirés en travers et groupés au début.
    #[must_use]
    pub const fn new(kind: Kind) -> Self {
        Self {
            kind,
            width: Dim::Auto,
            height: Dim::Auto,
            min_width: Fixed::ZERO,
            max_width: Fixed::MAX,
            min_height: Fixed::ZERO,
            max_height: Fixed::MAX,
            padding: Edges::all(Space::Zero),
            gap: Space::Zero,
            align: Align::Stretch,
            align_self: None,
            justify: Justify::Start,
            scroll: false,
            collapsed: false,
            shed: Shed::Keep,
        }
    }

    const fn is_leaf(&self) -> bool {
        matches!(self.kind, Kind::Leaf(_))
    }
}

/// Cadre (pixels, 24.8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Frame {
    /// Abscisse du bord gauche (physique) ou du début (logique).
    pub x: Fixed,
    /// Ordonnée du haut.
    pub y: Fixed,
    /// Largeur.
    pub width: Fixed,
    /// Hauteur.
    pub height: Fixed,
}

/// Identifiant d'un nœud ; périmé dès que le nœud est retiré.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId {
    index: u32,
    generation: u32,
}

/// Erreurs de structure et de calcul.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutError {
    /// [`MAX_NODES`] nœuds vivants.
    TooManyNodes,
    /// L'arbre dépasserait [`MAX_DEPTH`].
    TooDeep,
    /// Identifiant inconnu ou périmé.
    UnknownNode,
    /// Le nœud a déjà un parent (ou n'est pas une racine).
    HasParent,
    /// Le nœud deviendrait son propre ancêtre.
    Cycle,
    /// Une feuille ne prend pas d'enfant (et un nœud qui en a ne devient pas
    /// feuille).
    NotAContainer,
    /// Budget de travail du calcul dépassé : les nœuds non finis restent
    /// sales, le calcul suivant les reprend.
    Exhausted,
}

impl core::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::TooManyNodes => "trop de nœuds",
            Self::TooDeep => "arbre trop profond",
            Self::UnknownNode => "nœud inconnu",
            Self::HasParent => "le nœud a déjà un parent",
            Self::Cycle => "le nœud deviendrait son propre ancêtre",
            Self::NotAContainer => "une feuille ne prend pas d'enfant",
            Self::Exhausted => "budget de mise en page dépassé",
        })
    }
}

/// Mesure des feuilles [`Content::Measured`] : taille du contenu sous la
/// clé `key` quand la largeur offerte est `max_width` (`None` : sans
/// limite, la largeur intrinsèque), en payant son travail dans `work`.
/// Doit être déterministe : un contenu qui change se signale par
/// [`Tree::mark_dirty`].
pub trait Measure {
    /// (largeur, hauteur).
    fn measure(&mut self, key: u32, max_width: Option<Fixed>, work: &mut Work) -> (Fixed, Fixed);
}

/// Travail d'un [`Tree::compute`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Largeurs intrinsèques calculées (hors cache).
    pub intrinsic: u32,
    /// Hauteurs calculées (hors cache).
    pub heights: u32,
    /// Nœuds placés (hors nœuds propres de même taille).
    pub arranged: u32,
    /// Appels à [`Measure::measure`].
    pub measured: u32,
}

#[derive(Clone, Debug)]
struct Node {
    generation: u32,
    live: bool,
    style: Style,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    /// Lui ou un descendant a changé depuis le dernier calcul réussi :
    /// caches effacés, à replacer. Un nœud sale a ses ancêtres sales.
    dirty: bool,
    /// Largeur intrinsèque.
    intrinsic: Option<Fixed>,
    /// Dernière hauteur calculée : (largeur, hauteur).
    height: Option<(Fixed, Fixed)>,
    /// Taille du dernier placement.
    laid: Option<(Fixed, Fixed)>,
    /// Cadre logique relatif au parent.
    frame: Frame,
    /// Boîte intérieure (marges ôtées), relative au nœud.
    inner: Frame,
    /// Étendue du contenu depuis l'origine de la boîte intérieure.
    content: (Fixed, Fixed),
    /// Un enfant dépasse la boîte intérieure (hors défilement).
    overflow: bool,
    /// Décalage de défilement demandé.
    scroll: Fixed,
    /// Montré au dernier placement de son parent (ni replié, ni délesté,
    /// ni marque sans délestage).
    shown: bool,
}

/// Arbre de mise en page.
#[derive(Clone, Debug, Default)]
pub struct Tree {
    nodes: Vec<Node>,
    free: Vec<u32>,
    live: usize,
    dir: Dir,
    /// Plafond propre de nœuds vivants (aucun : [`MAX_NODES`]).
    max_nodes: Option<usize>,
}

// ---------------------------------------------------------------- calculs

const fn add(a: Fixed, b: Fixed) -> Fixed {
    a.saturating_add(b)
}

const fn sub(a: Fixed, b: Fixed) -> Fixed {
    a.saturating_sub(b)
}

fn pos(v: Fixed) -> Fixed {
    v.max(Fixed::ZERO)
}

/// Unités brutes → [`Fixed`], saturé.
fn fixed(v: i64) -> Fixed {
    Fixed::from_raw(i32::try_from(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0))
}

fn raw(v: Fixed) -> i64 {
    i64::from(v.raw())
}

/// Borne `v` par `[min, max]`, le minimum l'emportant, et positif.
fn clamp(v: Fixed, min: Fixed, max: Fixed) -> Fixed {
    pos(v.min(max).max(min))
}

/// `gap × (n − 1)`, saturé.
fn gaps(gap: Fixed, n: usize) -> Fixed {
    let between = i64::try_from(n.saturating_sub(1)).unwrap_or(i64::MAX);
    fixed(raw(gap).saturating_mul(between))
}

/// Écart effectif entre `n` éléments dans `room` : l'écart des jetons,
/// réduit s'il ne tient pas seul dans la place.
fn gap_in(gap: Fixed, n: usize, room: Fixed) -> Fixed {
    let between = i64::try_from(n.saturating_sub(1)).unwrap_or(i64::MAX);
    if between > 0 && raw(gap).saturating_mul(between) > raw(pos(room)) {
        fixed(raw(pos(room)).div_euclid(between))
    } else {
        gap
    }
}

/// Décalage d'alignement de `size` dans `room`.
fn align_offset(a: Align, room: Fixed, size: Fixed) -> Fixed {
    let free = pos(sub(room, size));
    match a {
        Align::Start | Align::Stretch => Fixed::ZERO,
        Align::Center => fixed(raw(free).div_euclid(2)),
        Align::End => free,
    }
}

/// Arrondi au pixel entier le plus proche.
fn round(v: Fixed) -> i32 {
    v.raw().saturating_add(128).div_euclid(256)
}

/// Marges effectives d'une boîte de taille `w` × `h` : les marges qui ne
/// tiennent pas sont rognées (début puis fin, haut puis bas).
fn inner_box(style: &Style, w: Fixed, h: Fixed) -> Frame {
    let p = style.padding;
    let start = p.start.px().min(w);
    let end = p.end.px().min(sub(w, start));
    let top = p.top.px().min(h);
    let bottom = p.bottom.px().min(sub(h, top));
    Frame {
        x: start,
        y: top,
        width: pos(sub(sub(w, start), end)),
        height: pos(sub(sub(h, top), bottom)),
    }
}

fn pad_h(style: &Style) -> Fixed {
    add(style.padding.start.px(), style.padding.end.px())
}

fn pad_v(style: &Style) -> Fixed {
    add(style.padding.top.px(), style.padding.bottom.px())
}

/// Un calcul : mesure, budget et compteurs.
struct Pass<'p> {
    m: &'p mut dyn Measure,
    work: &'p mut Work,
    stats: Stats,
}

impl Pass<'_> {
    fn spend(&mut self, n: usize) -> Result<(), LayoutError> {
        if self.work.spend(n) {
            Ok(())
        } else {
            Err(LayoutError::Exhausted)
        }
    }

    fn measure(&mut self, key: u32, max: Option<Fixed>) -> Result<(Fixed, Fixed), LayoutError> {
        self.stats.measured = self.stats.measured.saturating_add(1);
        let (w, h) = self.m.measure(key, max, self.work);
        if self.work.is_exhausted() {
            return Err(LayoutError::Exhausted);
        }
        Ok((pos(w), pos(h)))
    }
}

/// Ce qu'un parent sait d'un enfant pour le placer.
#[derive(Clone, Copy)]
struct Child {
    id: NodeId,
    style: Style,
    intrinsic: Fixed,
}

impl Child {
    /// Alignement effectif sous un parent aligné `parent`.
    fn align(&self, parent: Align) -> Align {
        self.style.align_self.unwrap_or(parent)
    }

    /// Largeur en travers (pile verticale, cellule, superposition) dans
    /// `room`, sous l'alignement `parent`.
    fn cross_width(&self, parent: Align, room: Fixed) -> Fixed {
        let s = &self.style;
        let w = match s.width {
            Dim::Px(v) => v,
            Dim::Fill(_) => room,
            Dim::Auto if self.align(parent) == Align::Stretch => room,
            Dim::Auto => self.intrinsic.min(room),
        };
        clamp(w, s.min_width, s.max_width)
    }
}

/// Tailles le long d'une pile de `kids` dont les tailles intrinsèques sont
/// `bases` (déjà bornées), dans `avail` (`None` : pile défilante, rien ne
/// grandit ni ne rétrécit).
fn main_sizes(kids: &[Child], bases: &[Fixed], axis: Axis, avail: Option<Fixed>) -> Vec<Fixed> {
    let fixed_dim = |c: &Child| match axis {
        Axis::Horizontal => c.style.width,
        Axis::Vertical => c.style.height,
    };
    let bounds = |c: &Child| match axis {
        Axis::Horizontal => (c.style.min_width, c.style.max_width),
        Axis::Vertical => (c.style.min_height, c.style.max_height),
    };
    let Some(avail) = avail else {
        return bases.to_vec();
    };
    let used = bases.iter().fold(0i64, |a, &b| a.saturating_add(raw(b)));
    let grow = used <= raw(avail);
    let yields = |c: &Child| {
        c.style.scroll && c.style.kind == Kind::Stack(axis) && matches!(fixed_dim(c), Dim::Fill(_))
    };
    // Les zones défilantes suffisent à céder ce qui manque.
    let firm = kids
        .iter()
        .zip(bases)
        .filter(|(c, _)| !yields(c))
        .fold(0i64, |a, (_, &b)| a.saturating_add(raw(b)));
    let spare = !grow && firm <= raw(avail);
    let items: Vec<Item> = kids
        .iter()
        .zip(bases)
        .map(|(c, &b)| {
            let (min, max) = bounds(c);
            let (min, max) = (raw(pos(min)), raw(pos(max)).max(raw(pos(min))));
            let b = raw(b);
            match (fixed_dim(c), grow) {
                (Dim::Px(_), _) => Item {
                    base: b,
                    slope: 0,
                    min: b,
                    max: b,
                },
                // Croissance : seuls les enfants `Fill` prennent la place,
                // selon leur poids, à partir de leur taille intrinsèque.
                (Dim::Fill(w), true) => Item {
                    base: b,
                    slope: i64::from(w.max(1)),
                    min: b,
                    max,
                },
                (Dim::Auto, true) => Item {
                    base: b,
                    slope: 0,
                    min: b,
                    max: b,
                },
                (_, false) if spare && !yields(c) => Item {
                    base: b,
                    slope: 0,
                    min: b,
                    max: b,
                },
                // Rétrécissement : en proportion de la taille intrinsèque,
                // sans passer sous le minimum.
                (_, false) => Item {
                    base: b,
                    slope: b,
                    min: min.min(b),
                    max: b,
                },
            }
        })
        .collect();
    distribute(&items, raw(avail))
        .into_iter()
        .map(fixed)
        .collect()
}

impl Tree {
    /// Arbre vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Arbre vide d'au plus `max` nœuds vivants, borné par
    /// [`MAX_NODES`] : le quota d'une application confinée.
    #[must_use]
    pub fn with_max_nodes(max: usize) -> Self {
        Self {
            max_nodes: Some(max.min(MAX_NODES)),
            ..Self::default()
        }
    }

    /// Plafond de nœuds vivants.
    #[must_use]
    pub fn max_nodes(&self) -> usize {
        self.max_nodes.unwrap_or(MAX_NODES)
    }

    /// Nombre de nœuds vivants.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.live
    }

    /// Aucun nœud vivant ?
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// Budget par défaut d'un calcul : [`WORK_BASE`] + [`WORK_PER_NODE`] ×
    /// nœuds vivants (la mesure du texte s'y ajoute : voir
    /// [`text::TextMeasure::work`]).
    #[must_use]
    pub fn default_work(&self) -> u64 {
        let n = u64::try_from(self.live).unwrap_or(u64::MAX);
        WORK_BASE.saturating_add(WORK_PER_NODE.saturating_mul(n))
    }

    fn slot(&self, id: NodeId) -> Result<usize, LayoutError> {
        let k = usize::try_from(id.index).map_err(|_| LayoutError::UnknownNode)?;
        match self.nodes.get(k) {
            Some(n) if n.live && n.generation == id.generation => Ok(k),
            _ => Err(LayoutError::UnknownNode),
        }
    }

    fn at(&self, id: NodeId) -> Option<&Node> {
        self.slot(id).ok().and_then(|k| self.nodes.get(k))
    }

    fn at_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        let k = self.slot(id).ok()?;
        self.nodes.get_mut(k)
    }

    /// Ajoute un nœud détaché (racine tant qu'il n'a pas de parent).
    ///
    /// # Errors
    /// [`LayoutError::TooManyNodes`] au-delà de [`Tree::max_nodes`].
    pub fn add(&mut self, style: Style) -> Result<NodeId, LayoutError> {
        if self.live >= self.max_nodes() {
            return Err(LayoutError::TooManyNodes);
        }
        let fresh = |generation| Node {
            generation,
            live: true,
            style,
            parent: None,
            children: Vec::new(),
            dirty: true,
            intrinsic: None,
            height: None,
            laid: None,
            frame: Frame::default(),
            inner: Frame::default(),
            content: (Fixed::ZERO, Fixed::ZERO),
            overflow: false,
            scroll: Fixed::ZERO,
            shown: true,
        };
        let id = if let Some(k) = self.free.pop() {
            let slot = self
                .nodes
                .get_mut(usize::try_from(k).map_err(|_| LayoutError::TooManyNodes)?)
                .ok_or(LayoutError::TooManyNodes)?;
            let generation = slot.generation.wrapping_add(1);
            *slot = fresh(generation);
            NodeId {
                index: k,
                generation,
            }
        } else {
            let index = u32::try_from(self.nodes.len()).map_err(|_| LayoutError::TooManyNodes)?;
            self.nodes.push(fresh(0));
            NodeId {
                index,
                generation: 0,
            }
        };
        self.live = self.live.saturating_add(1);
        Ok(id)
    }

    /// Parent du nœud.
    ///
    /// # Errors
    /// [`LayoutError::UnknownNode`].
    pub fn parent(&self, id: NodeId) -> Result<Option<NodeId>, LayoutError> {
        self.at(id)
            .map(|n| n.parent)
            .ok_or(LayoutError::UnknownNode)
    }

    /// Enfants du nœud, du début à la fin.
    ///
    /// # Errors
    /// [`LayoutError::UnknownNode`].
    pub fn children(&self, id: NodeId) -> Result<&[NodeId], LayoutError> {
        self.at(id)
            .map(|n| n.children.as_slice())
            .ok_or(LayoutError::UnknownNode)
    }

    /// Style du nœud.
    ///
    /// # Errors
    /// [`LayoutError::UnknownNode`].
    pub fn style(&self, id: NodeId) -> Result<Style, LayoutError> {
        self.at(id).map(|n| n.style).ok_or(LayoutError::UnknownNode)
    }

    /// Profondeur du nœud (la racine vaut un), arrêtée au-delà de
    /// [`MAX_DEPTH`].
    fn depth(&self, id: NodeId) -> usize {
        let mut d = 1usize;
        let mut cur = self.at(id).and_then(|n| n.parent);
        while let Some(p) = cur {
            d = d.saturating_add(1);
            if d > MAX_DEPTH {
                break;
            }
            cur = self.at(p).and_then(|n| n.parent);
        }
        d
    }

    /// Hauteur du sous-arbre (une feuille vaut un), arrêtée au-delà de
    /// `limit`.
    fn height_of(&self, id: NodeId, limit: usize) -> usize {
        let mut best = 0usize;
        let mut stack = alloc::vec![(id, 1usize)];
        while let Some((n, d)) = stack.pop() {
            best = best.max(d);
            if d > limit {
                break;
            }
            if let Some(node) = self.at(n) {
                stack.extend(node.children.iter().map(|&c| (c, d.saturating_add(1))));
            }
        }
        best
    }

    /// Ajoute `child` (détaché) à la fin des enfants de `parent`.
    ///
    /// # Errors
    /// [`LayoutError::UnknownNode`], [`LayoutError::NotAContainer`] si
    /// `parent` est une feuille, [`LayoutError::HasParent`],
    /// [`LayoutError::Cycle`], [`LayoutError::TooDeep`].
    pub fn push_child(&mut self, parent: NodeId, child: NodeId) -> Result<(), LayoutError> {
        let p = self.at(parent).ok_or(LayoutError::UnknownNode)?;
        let c = self.at(child).ok_or(LayoutError::UnknownNode)?;
        if p.style.is_leaf() {
            return Err(LayoutError::NotAContainer);
        }
        if c.parent.is_some() {
            return Err(LayoutError::HasParent);
        }
        // `child` est une racine : il n'est l'ancêtre de `parent` que si
        // `parent` est dans son sous-arbre, c'est-à-dire si leur racine est
        // la même. La remontée est bornée par la profondeur.
        let mut cur = Some(parent);
        let mut steps = 0usize;
        while let Some(a) = cur {
            if a == child {
                return Err(LayoutError::Cycle);
            }
            steps = steps.saturating_add(1);
            if steps > MAX_DEPTH {
                break;
            }
            cur = self.at(a).and_then(|n| n.parent);
        }
        let room = MAX_DEPTH.saturating_sub(self.depth(parent));
        if self.height_of(child, room) > room {
            return Err(LayoutError::TooDeep);
        }
        if let Some(c) = self.at_mut(child) {
            c.parent = Some(parent);
        }
        if let Some(p) = self.at_mut(parent) {
            p.children.push(child);
        }
        self.invalidate(parent);
        Ok(())
    }

    /// Retire le nœud et tout son sous-arbre ; leurs identifiants sont
    /// périmés.
    ///
    /// # Errors
    /// [`LayoutError::UnknownNode`].
    pub fn remove(&mut self, id: NodeId) -> Result<(), LayoutError> {
        let parent = self.at(id).ok_or(LayoutError::UnknownNode)?.parent;
        if let Some(p) = parent {
            if let Some(pn) = self.at_mut(p) {
                pn.children.retain(|&c| c != id);
            }
            self.invalidate(p);
        }
        let mut stack = alloc::vec![id];
        while let Some(n) = stack.pop() {
            let Ok(k) = self.slot(n) else { continue };
            if let Some(node) = self.nodes.get_mut(k) {
                stack.append(&mut node.children);
                node.live = false;
                node.parent = None;
                self.live = self.live.saturating_sub(1);
                self.free.push(n.index);
            }
        }
        Ok(())
    }

    /// Remplace le style du nœud et le salit (s'il change).
    ///
    /// # Errors
    /// [`LayoutError::UnknownNode`] ; [`LayoutError::NotAContainer`] si un
    /// nœud qui a des enfants deviendrait une feuille.
    pub fn set_style(&mut self, id: NodeId, style: Style) -> Result<(), LayoutError> {
        let n = self.at_mut(id).ok_or(LayoutError::UnknownNode)?;
        if style.is_leaf() && !n.children.is_empty() {
            return Err(LayoutError::NotAContainer);
        }
        if n.style != style {
            n.style = style;
            self.invalidate(id);
        }
        Ok(())
    }

    /// Signale que le contenu mesuré du nœud a changé.
    ///
    /// # Errors
    /// [`LayoutError::UnknownNode`].
    pub fn mark_dirty(&mut self, id: NodeId) -> Result<(), LayoutError> {
        self.slot(id)?;
        self.invalidate(id);
        Ok(())
    }

    /// Décalage de défilement demandé, le long de l'axe de la pile ; borné
    /// à `[0, contenu − vue]` quand il sert ([`Tree::absolute`]). Ne
    /// recalcule rien.
    ///
    /// # Errors
    /// [`LayoutError::UnknownNode`].
    pub fn set_scroll(&mut self, id: NodeId, offset: Fixed) -> Result<(), LayoutError> {
        self.at_mut(id).ok_or(LayoutError::UnknownNode)?.scroll = offset;
        Ok(())
    }

    /// Décalage de défilement appliqué (borné), le long de l'axe de la
    /// pile ; zéro hors d'une pile défilante.
    #[must_use]
    pub fn scroll(&self, id: NodeId) -> Option<Fixed> {
        let n = self.at(id)?;
        let Kind::Stack(axis) = n.style.kind else {
            return Some(Fixed::ZERO);
        };
        if !n.style.scroll {
            return Some(Fixed::ZERO);
        }
        let (content, view) = match axis {
            Axis::Horizontal => (n.content.0, n.inner.width),
            Axis::Vertical => (n.content.1, n.inner.height),
        };
        Some(n.scroll.min(pos(sub(content, view))).max(Fixed::ZERO))
    }

    /// Sens de lecture des cadres physiques ([`Tree::absolute`]). Ne
    /// recalcule rien.
    pub fn set_direction(&mut self, dir: Dir) {
        self.dir = dir;
    }

    /// Sens de lecture courant.
    #[must_use]
    pub const fn direction(&self) -> Dir {
        self.dir
    }

    /// Salit le nœud et ses ancêtres : leurs caches sont effacés.
    ///
    /// Invariant : un nœud sans cache a tous ses ancêtres sales et sans
    /// cache (un cache n'est rempli qu'après ceux des enfants dont il
    /// dépend). La remontée s'arrête donc au premier ancêtre déjà sale
    /// **et** sans cache. S'arrêter au premier ancêtre sale ne suffirait
    /// pas : un calcul épuisé laisse des caches remplis sur des nœuds
    /// restés sales, et l'ancêtre au-dessus garderait une largeur calculée
    /// sur l'ancien contenu.
    fn invalidate(&mut self, id: NodeId) {
        let mut cur = Some(id);
        let mut first = true;
        while let Some(n) = cur {
            let Some(node) = self.at_mut(n) else { break };
            let settled = node.dirty && node.intrinsic.is_none() && node.height.is_none();
            node.dirty = true;
            node.intrinsic = None;
            node.height = None;
            if settled && !first {
                break;
            }
            first = false;
            cur = node.parent;
        }
    }

    /// Met en page l'arbre de `root` dans `width` × `height`, dans le
    /// budget [`Tree::default_work`].
    ///
    /// # Errors
    /// Voir [`Tree::compute_with`].
    pub fn compute(
        &mut self,
        root: NodeId,
        width: Fixed,
        height: Fixed,
        m: &mut dyn Measure,
    ) -> Result<Stats, LayoutError> {
        let mut work = Work::new(self.default_work());
        self.compute_with(root, width, height, m, &mut work)
    }

    /// Met en page l'arbre de `root` dans `width` × `height`, en payant
    /// chaque pas dans `work` (la mesure du texte aussi).
    ///
    /// # Errors
    /// [`LayoutError::UnknownNode`] ; [`LayoutError::HasParent`] si `root`
    /// n'est pas une racine ; [`LayoutError::Exhausted`] si le budget est
    /// dépassé. Un calcul épuisé ne laisse aucun état partiel en cache :
    /// une valeur n'entre dans un cache qu'une fois calculée entièrement,
    /// un nœud n'est propre qu'une fois tout son sous-arbre placé, et un
    /// nœud dont le placement a commencé oublie la taille à laquelle il
    /// était placé. Les cadres, eux, peuvent être ceux d'un calcul
    /// interrompu jusqu'au prochain calcul réussi, qui reprend tout nœud
    /// sale ou non placé et donne exactement le calcul complet.
    pub fn compute_with(
        &mut self,
        root: NodeId,
        width: Fixed,
        height: Fixed,
        m: &mut dyn Measure,
        work: &mut Work,
    ) -> Result<Stats, LayoutError> {
        if self
            .at(root)
            .ok_or(LayoutError::UnknownNode)?
            .parent
            .is_some()
        {
            return Err(LayoutError::HasParent);
        }
        let (w, h) = (pos(width), pos(height));
        if let Some(n) = self.at_mut(root) {
            n.frame = Frame {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
                width: w,
                height: h,
            };
        }
        let mut pass = Pass {
            m,
            work,
            stats: Stats::default(),
        };
        self.arrange(root, w, h, &mut pass)?;
        Ok(pass.stats)
    }

    /// Met en page l'arbre de `root` à sa taille naturelle, bornée par
    /// `max_width` × `max_height` (une surface flottante : menu, bulle) :
    /// largeur intrinsèque, puis hauteur pour cette largeur.
    ///
    /// # Errors
    /// Voir [`Tree::compute_with`].
    pub fn compute_fit(
        &mut self,
        root: NodeId,
        max_width: Fixed,
        max_height: Fixed,
        m: &mut dyn Measure,
        work: &mut Work,
    ) -> Result<Stats, LayoutError> {
        if self
            .at(root)
            .ok_or(LayoutError::UnknownNode)?
            .parent
            .is_some()
        {
            return Err(LayoutError::HasParent);
        }
        let mut pass = Pass {
            m,
            work,
            stats: Stats::default(),
        };
        let w = self.intrinsic(root, &mut pass)?.min(pos(max_width));
        let h = self.height_for(root, w, &mut pass)?.min(pos(max_height));
        let stats = pass.stats;
        let mut s = self.compute_with(root, w, h, pass.m, pass.work)?;
        s.intrinsic = s.intrinsic.saturating_add(stats.intrinsic);
        s.heights = s.heights.saturating_add(stats.heights);
        s.measured = s.measured.saturating_add(stats.measured);
        Ok(s)
    }

    fn children_of(&self, id: NodeId, p: &mut Pass<'_>) -> Result<Vec<Child>, LayoutError> {
        let ids = self.at(id).map(|n| n.children.clone()).unwrap_or_default();
        p.spend(ids.len())?;
        Ok(ids
            .into_iter()
            .filter_map(|c| {
                let n = self.at(c)?;
                Some(Child {
                    id: c,
                    style: n.style,
                    intrinsic: n.intrinsic.unwrap_or(Fixed::ZERO),
                })
            })
            .collect())
    }

    /// Enfants montrés d'un conteneur de largeur intérieure `iw` : sans
    /// les repliés ; dans une pile horizontale non défilante, délestage
    /// ([`Shed`]) des derniers enfants [`Shed::Drop`] tant que le reste ne
    /// tient pas, marques montrées si un enfant est délesté. Chaque enfant
    /// note s'il est montré ([`Tree::shown`]).
    fn visible_children(
        &mut self,
        id: NodeId,
        s: &Style,
        iw: Fixed,
        p: &mut Pass<'_>,
    ) -> Result<Vec<Child>, LayoutError> {
        let mut kids = self.children_of(id, p)?;
        kids.retain(|c| !c.style.collapsed);
        let sheds = matches!(s.kind, Kind::Stack(Axis::Horizontal))
            && !s.scroll
            && kids.iter().any(|c| c.style.shed != Shed::Keep);
        let gap = s.gap.px();
        // Place demandée : somme des largeurs gardées et leurs écarts.
        let mut keep: Vec<bool> = kids.iter().map(|c| c.style.shed != Shed::Marker).collect();
        let mut sum = kids
            .iter()
            .zip(&keep)
            .filter(|(_, k)| **k)
            .fold(Fixed::ZERO, |a, (c, _)| add(a, c.intrinsic));
        let mut count = keep.iter().filter(|k| **k).count();
        if sheds && add(sum, gaps(gap, count)) > iw {
            keep.iter_mut().for_each(|k| *k = true);
            sum = kids.iter().fold(Fixed::ZERO, |a, c| add(a, c.intrinsic));
            count = kids.len();
            // Du dernier vers le premier, un pas par enfant.
            for (c, k) in kids.iter().zip(keep.iter_mut()).rev() {
                if add(sum, gaps(gap, count)) <= iw {
                    break;
                }
                if c.style.shed == Shed::Drop {
                    *k = false;
                    sum = sub(sum, c.intrinsic);
                    count = count.saturating_sub(1);
                }
            }
        }
        // Les enfants (repliés compris) dans l'ordre : `kids` en est une
        // sous-suite.
        let all = self.at(id).map(|n| n.children.clone()).unwrap_or_default();
        let mut j = 0usize;
        for c in all {
            let on = match kids.get(j) {
                Some(k) if k.id == c => {
                    let on = keep.get(j).copied().unwrap_or(false);
                    j = j.saturating_add(1);
                    on
                }
                _ => false,
            };
            if let Some(n) = self.at_mut(c) {
                n.shown = on;
            }
        }
        Ok(kids
            .into_iter()
            .zip(keep)
            .filter_map(|(c, k)| k.then_some(c))
            .collect())
    }

    /// Largeur intrinsèque (boîte entière) : la place que prend le contenu
    /// sans limite. Calculée une fois par nœud sale.
    fn intrinsic(&mut self, id: NodeId, p: &mut Pass<'_>) -> Result<Fixed, LayoutError> {
        let Some(node) = self.at(id) else {
            return Ok(Fixed::ZERO);
        };
        if let Some(w) = node.intrinsic {
            return Ok(w);
        }
        p.spend(1)?;
        p.stats.intrinsic = p.stats.intrinsic.saturating_add(1);
        let s = node.style;
        // Ni les repliés ni les marques de débordement : la taille
        // naturelle est celle où rien n'est délesté.
        let kids: Vec<NodeId> = node
            .children
            .iter()
            .copied()
            .filter(|&c| {
                self.at(c)
                    .is_some_and(|n| !n.style.collapsed && n.style.shed != Shed::Marker)
            })
            .collect();
        p.spend(node.children.len())?;
        let mut widths = Vec::with_capacity(kids.len());
        for &c in &kids {
            widths.push(self.intrinsic(c, p)?);
        }
        let max = widths.iter().copied().fold(Fixed::ZERO, Fixed::max);
        let gap = s.gap.px();
        let content = match s.kind {
            Kind::Leaf(Content::Fixed { width, .. }) => pos(width),
            Kind::Leaf(Content::Measured(key)) => p.measure(key, None)?.0,
            Kind::Stack(Axis::Horizontal) => add(
                widths.iter().fold(Fixed::ZERO, |a, &b| add(a, b)),
                gaps(gap, kids.len()),
            ),
            Kind::Stack(Axis::Vertical) | Kind::Overlay => max,
            Kind::Grid { columns } => {
                let used = usize::from(columns.max(1)).min(kids.len());
                let n = i64::try_from(used).unwrap_or(0);
                add(fixed(raw(max).saturating_mul(n)), gaps(gap, used))
            }
        };
        let w = match s.width {
            Dim::Px(v) => v,
            Dim::Auto | Dim::Fill(_) => add(content, pad_h(&s)),
        };
        let w = clamp(w, s.min_width, s.max_width);
        if let Some(n) = self.at_mut(id) {
            n.intrinsic = Some(w);
        }
        Ok(w)
    }

    /// Largeurs des enfants d'un conteneur de largeur intérieure `iw`.
    fn child_widths(
        style: &Style,
        kids: &[Child],
        iw: Fixed,
        p: &mut Pass<'_>,
    ) -> Result<Vec<Fixed>, LayoutError> {
        let gap = style.gap.px();
        Ok(match style.kind {
            Kind::Stack(Axis::Horizontal) => {
                p.spend(solve::cost(kids.len()))?;
                let bases: Vec<Fixed> = kids.iter().map(|c| c.intrinsic).collect();
                let gap = gap_in(gap, kids.len(), iw);
                let avail = (!style.scroll).then(|| pos(sub(iw, gaps(gap, kids.len()))));
                main_sizes(kids, &bases, Axis::Horizontal, avail)
            }
            Kind::Stack(Axis::Vertical) | Kind::Overlay => kids
                .iter()
                .map(|c| c.cross_width(style.align, iw))
                .collect(),
            Kind::Grid { columns } => {
                let cols = Self::columns(columns, gap, iw);
                kids.iter()
                    .zip(cols.iter().cycle())
                    .map(|(c, &cw)| c.cross_width(style.align, cw))
                    .collect()
            }
            Kind::Leaf(_) => Vec::new(),
        })
    }

    /// Largeurs des colonnes d'une grille dans `iw` : égales, les unités
    /// restantes aux premières.
    fn columns(columns: u16, gap: Fixed, iw: Fixed) -> Vec<Fixed> {
        let cols = usize::from(columns.max(1));
        let gap = gap_in(gap, cols, iw);
        let room = raw(pos(sub(iw, gaps(gap, cols))));
        let n = i64::try_from(cols).unwrap_or(1).max(1);
        let (each, rest) = (room.div_euclid(n), room.rem_euclid(n));
        (0..n)
            .map(|k| fixed(each.saturating_add(i64::from(k < rest))))
            .collect()
    }

    /// Hauteur (boîte entière) du nœud pour la largeur `w`. Calculée une
    /// fois par largeur : chaque nœud n'en reçoit qu'une par calcul.
    fn height_for(&mut self, id: NodeId, w: Fixed, p: &mut Pass<'_>) -> Result<Fixed, LayoutError> {
        let Some(node) = self.at(id) else {
            return Ok(Fixed::ZERO);
        };
        if let Some((cw, ch)) = node.height
            && cw == w
        {
            return Ok(ch);
        }
        p.spend(1)?;
        p.stats.heights = p.stats.heights.saturating_add(1);
        let s = node.style;
        let h = match s.height {
            Dim::Px(v) => v,
            Dim::Auto | Dim::Fill(_) => {
                let iw = pos(sub(w, pad_h(&s)));
                add(self.content_height(id, &s, iw, p)?, pad_v(&s))
            }
        };
        let h = clamp(h, s.min_height, s.max_height);
        if let Some(n) = self.at_mut(id) {
            n.height = Some((w, h));
        }
        Ok(h)
    }

    /// Hauteur intrinsèque d'un enfant de largeur `cw` (taille fixe ou
    /// hauteur du contenu).
    fn natural_height(
        &mut self,
        c: &Child,
        cw: Fixed,
        p: &mut Pass<'_>,
    ) -> Result<Fixed, LayoutError> {
        self.height_for(c.id, cw, p)
    }

    /// Hauteur du contenu (marges ôtées) dans la largeur intérieure `iw`.
    fn content_height(
        &mut self,
        id: NodeId,
        s: &Style,
        iw: Fixed,
        p: &mut Pass<'_>,
    ) -> Result<Fixed, LayoutError> {
        if let Kind::Leaf(content) = s.kind {
            return Ok(match content {
                Content::Fixed { height, .. } => pos(height),
                Content::Measured(key) => p.measure(key, Some(iw))?.1,
            });
        }
        for c in self.at(id).map(|n| n.children.clone()).unwrap_or_default() {
            self.intrinsic(c, p)?;
        }
        let kids = self.visible_children(id, s, iw, p)?;
        let widths = Self::child_widths(s, &kids, iw, p)?;
        let gap = s.gap.px();
        let mut heights = Vec::with_capacity(kids.len());
        for (c, &cw) in kids.iter().zip(&widths) {
            heights.push(self.natural_height(c, cw, p)?);
        }
        let max = heights.iter().copied().fold(Fixed::ZERO, Fixed::max);
        Ok(match s.kind {
            Kind::Stack(Axis::Vertical) => add(
                heights.iter().fold(Fixed::ZERO, |a, &b| add(a, b)),
                gaps(gap, kids.len()),
            ),
            Kind::Stack(Axis::Horizontal) | Kind::Overlay => max,
            Kind::Grid { columns } => {
                let cols = usize::from(columns.max(1));
                let rows = heights.chunks(cols);
                let n = rows.len();
                add(
                    rows.fold(Fixed::ZERO, |a, r| {
                        add(a, r.iter().copied().fold(Fixed::ZERO, Fixed::max))
                    }),
                    gaps(gap, n),
                )
            }
            Kind::Leaf(_) => Fixed::ZERO,
        })
    }

    /// Place le nœud, de taille `w` × `h`, et ses descendants. Un nœud
    /// propre déjà placé à cette taille est laissé tel quel, sous-arbre
    /// compris.
    fn arrange(
        &mut self,
        id: NodeId,
        w: Fixed,
        h: Fixed,
        p: &mut Pass<'_>,
    ) -> Result<(), LayoutError> {
        let Some(node) = self.at(id) else {
            return Ok(());
        };
        if !node.dirty && node.laid == Some((w, h)) {
            return Ok(());
        }
        p.spend(1)?;
        p.stats.arranged = p.stats.arranged.saturating_add(1);
        let s = node.style;
        let children = node.children.clone();
        // Tout ou rien : dès ici les cadres des enfants vont être réécrits.
        // Si le budget s'épuise en route, le nœud ne doit plus passer pour
        // « déjà placé » à son ancienne taille (il y garderait les cadres
        // de celle-ci) : sa taille placée n'est reposée qu'à la fin.
        if let Some(n) = self.at_mut(id) {
            n.laid = None;
        }
        let inner = inner_box(&s, w, h);
        for c in children {
            self.intrinsic(c, p)?;
        }
        let kids = self.visible_children(id, &s, inner.width, p)?;
        let widths = Self::child_widths(&s, &kids, inner.width, p)?;
        let mut heights = Vec::with_capacity(kids.len());
        for (c, &cw) in kids.iter().zip(&widths) {
            heights.push(self.natural_height(c, cw, p)?);
        }
        let frames = self.place(&s, inner, &kids, &widths, &heights, p)?;
        let mut content = (Fixed::ZERO, Fixed::ZERO);
        let mut overflow = false;
        for (c, f) in kids.iter().zip(&frames) {
            let right = sub(add(f.x, f.width), inner.x);
            let bottom = sub(add(f.y, f.height), inner.y);
            content = (content.0.max(right), content.1.max(bottom));
            overflow |=
                f.x < inner.x || f.y < inner.y || right > inner.width || bottom > inner.height;
            if let Some(n) = self.at_mut(c.id) {
                n.frame = *f;
            }
            self.arrange(c.id, f.width, f.height, p)?;
        }
        // Les enfants cachés ont un cadre vide au début de la boîte.
        for c in self.at(id).map(|n| n.children.clone()).unwrap_or_default() {
            if let Some(n) = self.at_mut(c)
                && !n.shown
            {
                n.frame = Frame {
                    x: inner.x,
                    y: inner.y,
                    width: Fixed::ZERO,
                    height: Fixed::ZERO,
                };
            }
        }
        if let Some(n) = self.at_mut(id) {
            n.inner = inner;
            n.content = content;
            n.overflow = overflow && !s.scroll;
            n.laid = Some((w, h));
            n.dirty = false;
        }
        Ok(())
    }

    /// Cadres des enfants dans la boîte intérieure `inner`.
    fn place(
        &mut self,
        s: &Style,
        inner: Frame,
        kids: &[Child],
        widths: &[Fixed],
        heights: &[Fixed],
        p: &mut Pass<'_>,
    ) -> Result<Vec<Frame>, LayoutError> {
        let gap = s.gap.px();
        let cross_height = |c: &Child, room: Fixed, natural: Fixed| {
            let st = &c.style;
            let v = match st.height {
                Dim::Px(v) => v,
                Dim::Fill(_) => room,
                Dim::Auto if c.align(s.align) == Align::Stretch => room,
                Dim::Auto => natural.min(room),
            };
            clamp(v, st.min_height, st.max_height)
        };
        let mut out = Vec::with_capacity(kids.len());
        match s.kind {
            Kind::Stack(axis) => {
                let room = match axis {
                    Axis::Horizontal => inner.width,
                    Axis::Vertical => inner.height,
                };
                let gap = gap_in(gap, kids.len(), room);
                let sizes = match axis {
                    Axis::Horizontal => widths.to_vec(),
                    Axis::Vertical => {
                        p.spend(solve::cost(kids.len()))?;
                        let avail =
                            (!s.scroll).then(|| pos(sub(inner.height, gaps(gap, kids.len()))));
                        main_sizes(kids, heights, Axis::Vertical, avail)
                    }
                };
                let used = add(
                    sizes.iter().fold(Fixed::ZERO, |a, &b| add(a, b)),
                    gaps(gap, kids.len()),
                );
                let free = if s.scroll {
                    Fixed::ZERO
                } else {
                    pos(sub(room, used))
                };
                let (mut at, between) = match s.justify {
                    Justify::Start => (Fixed::ZERO, gap),
                    Justify::Center => (fixed(raw(free).div_euclid(2)), gap),
                    Justify::End => (free, gap),
                    Justify::SpaceBetween if kids.len() > 1 => {
                        let n = i64::try_from(kids.len().saturating_sub(1))
                            .unwrap_or(1)
                            .max(1);
                        (Fixed::ZERO, add(gap, fixed(raw(free).div_euclid(n))))
                    }
                    Justify::SpaceBetween => (Fixed::ZERO, gap),
                };
                // Reste de la division de `SpaceBetween`, rendu au dernier
                // écart pour finir exactement à la fin.
                let last_extra = if s.justify == Justify::SpaceBetween && kids.len() > 1 {
                    let n = i64::try_from(kids.len().saturating_sub(1))
                        .unwrap_or(1)
                        .max(1);
                    fixed(raw(free).rem_euclid(n))
                } else {
                    Fixed::ZERO
                };
                for (k, ((c, &size), (&cw, &nh))) in kids
                    .iter()
                    .zip(&sizes)
                    .zip(widths.iter().zip(heights))
                    .enumerate()
                {
                    if k > 0 {
                        at = add(at, between);
                        if k.saturating_add(1) == kids.len() {
                            at = add(at, last_extra);
                        }
                    }
                    let f = match axis {
                        Axis::Horizontal => {
                            let ch = cross_height(c, inner.height, nh);
                            Frame {
                                x: add(inner.x, at),
                                y: add(inner.y, align_offset(c.align(s.align), inner.height, ch)),
                                width: size,
                                height: ch,
                            }
                        }
                        Axis::Vertical => Frame {
                            x: add(inner.x, align_offset(c.align(s.align), inner.width, cw)),
                            y: add(inner.y, at),
                            width: cw,
                            height: size,
                        },
                    };
                    at = add(at, size);
                    out.push(f);
                }
            }
            Kind::Overlay => {
                for ((c, &cw), &nh) in kids.iter().zip(widths).zip(heights) {
                    let ch = cross_height(c, inner.height, nh);
                    out.push(Frame {
                        x: add(inner.x, align_offset(c.align(s.align), inner.width, cw)),
                        y: add(inner.y, align_offset(c.align(s.align), inner.height, ch)),
                        width: cw,
                        height: ch,
                    });
                }
            }
            Kind::Grid { columns } => {
                let cols = Self::columns(columns, gap, inner.width);
                let n = cols.len().max(1);
                let col_gap = gap_in(gap, n, inner.width);
                let mut y = Fixed::ZERO;
                for (r, row) in kids.chunks(n).enumerate() {
                    if r > 0 {
                        y = add(y, gap);
                    }
                    let first = r.saturating_mul(n);
                    let rh = heights
                        .get(first..first.saturating_add(row.len()))
                        .unwrap_or_default()
                        .iter()
                        .copied()
                        .fold(Fixed::ZERO, Fixed::max);
                    let mut x = Fixed::ZERO;
                    for (k, c) in row.iter().enumerate() {
                        let i = first.saturating_add(k);
                        let col = cols.get(k).copied().unwrap_or(Fixed::ZERO);
                        let cw = widths.get(i).copied().unwrap_or(Fixed::ZERO);
                        let nh = heights.get(i).copied().unwrap_or(Fixed::ZERO);
                        let ch = cross_height(c, rh, nh);
                        out.push(Frame {
                            x: add(inner.x, add(x, align_offset(c.align(s.align), col, cw))),
                            y: add(inner.y, add(y, align_offset(c.align(s.align), rh, ch))),
                            width: cw,
                            height: ch,
                        });
                        x = add(add(x, col), col_gap);
                    }
                    y = add(y, rh);
                }
            }
            Kind::Leaf(_) => {}
        }
        Ok(out)
    }

    /// Cadre logique du nœud au dernier calcul, relatif à son parent
    /// (abscisse depuis le début du parent).
    #[must_use]
    pub fn frame(&self, id: NodeId) -> Option<Frame> {
        self.at(id).map(|n| n.frame)
    }

    /// Le nœud est-il montré au dernier calcul ? Non s'il est replié
    /// ([`Style::collapsed`]), délesté, ou marque de débordement sans
    /// délestage ([`Shed`]) ; un ancêtre caché cache aussi ses descendants,
    /// ce que cette valeur ne dit pas. Une racine est toujours montrée.
    #[must_use]
    pub fn shown(&self, id: NodeId) -> Option<bool> {
        self.at(id).map(|n| n.parent.is_none() || n.shown)
    }

    /// Un enfant du nœud dépasse-t-il sa boîte intérieure (contenu trop
    /// grand, minimums plus grands que la place) ? Jamais pour une pile
    /// défilante.
    #[must_use]
    pub fn overflows(&self, id: NodeId) -> Option<bool> {
        self.at(id).map(|n| n.overflow)
    }

    /// Taille du contenu d'un conteneur au dernier calcul (largeur,
    /// hauteur), depuis sa boîte intérieure.
    #[must_use]
    pub fn content_size(&self, id: NodeId) -> Option<(Fixed, Fixed)> {
        self.at(id).map(|n| n.content)
    }

    /// Cadre physique du nœud (coin haut gauche de la racine à l'origine),
    /// en miroir en droite-à-gauche, décalages de défilement appliqués.
    #[must_use]
    pub fn absolute(&self, id: NodeId) -> Option<Frame> {
        // Chaîne des ancêtres sur la pile (aucune allocation) : au plus
        // MAX_DEPTH + 1 nœuds.
        let mut chain = [id; MAX_DEPTH + 1];
        let mut len = 0usize;
        let mut cur = Some(id);
        while let Some(n) = cur {
            *chain.get_mut(len)? = n;
            len = len.saturating_add(1);
            cur = self.at(n)?.parent;
        }
        let mut out = Frame::default();
        for (k, &n) in chain.get(..len)?.iter().rev().enumerate() {
            out = if k == 0 {
                Frame {
                    x: Fixed::ZERO,
                    y: Fixed::ZERO,
                    ..self.at(n)?.frame
                }
            } else {
                self.place_child(out, n)?
            };
        }
        Some(out)
    }

    /// Cadre physique d'un nœud qui a un parent, connaissant le cadre
    /// physique de ce parent ([`Tree::absolute`] du parent) : un parcours
    /// de haut en bas place tout l'arbre en un pas par nœud, sans
    /// allocation. `None` pour une racine ou un identifiant périmé.
    #[must_use]
    pub fn place_child(&self, parent_abs: Frame, id: NodeId) -> Option<Frame> {
        let f = self.at(id)?.frame;
        let pid = self.at(id)?.parent?;
        let pn = self.at(pid)?;
        let off = self.scroll(pid).unwrap_or(Fixed::ZERO);
        let (dx, dy) = match pn.style.kind {
            Kind::Stack(Axis::Horizontal) => (off, Fixed::ZERO),
            Kind::Stack(Axis::Vertical) => (Fixed::ZERO, off),
            _ => (Fixed::ZERO, Fixed::ZERO),
        };
        let lx = sub(f.x, dx);
        let x = match self.dir {
            Dir::Ltr => lx,
            Dir::Rtl => sub(pn.frame.width, add(lx, f.width)),
        };
        Some(Frame {
            x: add(parent_abs.x, x),
            y: add(parent_abs.y, sub(f.y, dy)),
            width: f.width,
            height: f.height,
        })
    }

    /// Rectangle physique arrondi au pixel (chaque bord arrondi à part :
    /// deux voisins restent jointifs).
    #[must_use]
    pub fn rect(&self, id: NodeId) -> Option<Rect> {
        let f = self.absolute(id)?;
        Some(Rect::from_ltrb(
            round(f.x),
            round(f.y),
            round(add(f.x, f.width)),
            round(add(f.y, f.height)),
        ))
    }

    /// Zone visible d'un conteneur (sa boîte intérieure), physique.
    #[must_use]
    pub fn viewport(&self, id: NodeId) -> Option<Frame> {
        self.viewport_at(self.absolute(id)?, id)
    }

    /// [`Tree::viewport`] connaissant le cadre physique `abs` du nœud
    /// (sans remonter l'arbre).
    #[must_use]
    pub fn viewport_at(&self, abs: Frame, id: NodeId) -> Option<Frame> {
        let a = abs;
        let i = self.at(id)?.inner;
        let x = match self.dir {
            Dir::Ltr => i.x,
            Dir::Rtl => sub(a.width, add(i.x, i.width)),
        };
        Some(Frame {
            x: add(a.x, x),
            y: add(a.y, i.y),
            width: i.width,
            height: i.height,
        })
    }
}
