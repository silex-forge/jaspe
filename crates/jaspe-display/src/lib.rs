//! Liste d'affichage de Jaspe : la seule interface entre les widgets et le
//! rendu (architecture, 3.1). Les couleurs sont des jetons : changer de
//! schéma ne change aucune liste, seulement la palette.
//!
//! - [`Item`] : aplat, pan, contour à pans, strate, texte, icône,
//!   rognages emboîtés, effets réservés ; en pixels physiques.
//! - [`DisplayList`] : au plus [`MAX_ITEMS`] éléments, capacité gardée
//!   d'une image à l'autre (aucune allocation en régime établi).
//! - [`draw`] : formes dessinées par `jaspe-raster`, rognages tenus par
//!   [`ClipStack`] ; textes et icônes dessinés par l'appelant
//!   ([`Painter`]) : la crate ne connaît ni police, ni atlas, ni cache.
//! - [`bounds`] : pixels touchés par une liste (rognages compris), d'où les
//!   dégâts.
//!
//! Sortie de `jaspe-ui` pour le chargeur Galet (exigence J-G2,
//! `docs/design/galet.md`) : « touche Galet ». `no_std` + `alloc`, sans
//! `unsafe`, arithmétique vérifiée.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

extern crate alloc;

mod transition;

use alloc::vec::Vec;

pub use transition::{Pose, Transition};

use jaspe_geom::{Dir, Fixed, PanRect, Point, Rect, Size};
use jaspe_icons::{IconId, IconSize};
use jaspe_raster::{Canvas, Color};
use jaspe_theme::{AppPalette, Token};

/// Identifiant d'un texte dans le magasin de textes de son propriétaire
/// (case et génération) ; périmé quand le texte est rendu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextId {
    index: u32,
    generation: u32,
}

impl TextId {
    /// Identifiant de la case `index` à la génération `generation` (réservé
    /// au magasin de textes, qui vérifie la génération à chaque accès).
    #[must_use]
    pub const fn new(index: u32, generation: u32) -> Self {
        Self { index, generation }
    }

    /// Clé de mesure de la mise en page (la case).
    #[must_use]
    pub const fn key(self) -> u32 {
        self.index
    }

    /// Génération de la case.
    #[must_use]
    pub const fn generation(self) -> u32 {
        self.generation
    }
}

/// Éléments au plus par widget : au-delà, les suivants sont ignorés et
/// comptés ([`DisplayList::dropped`]).
pub const MAX_ITEMS: usize = 256;

/// Profondeur maximale des rognages emboîtés d'une liste.
pub const MAX_CLIP_DEPTH: usize = 8;

/// Image fixe que l'appelant sait dessiner (il en garde les pixels, déjà à
/// la taille voulue) : un identifiant opaque, jamais des pixels dans la
/// liste.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ImageId(pub u64);

/// Élément d'une liste d'affichage, en pixels physiques de la fenêtre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// Aplat.
    Rect {
        /// Zone.
        rect: Rect,
        /// Couleur.
        color: Token,
    },
    /// Polygone à pans plein (charte 4.2).
    Pan {
        /// Boîte.
        rect: Rect,
        /// Pan (px).
        pan: u8,
        /// Couleur.
        color: Token,
    },
    /// Contour à pans, intérieur à la boîte.
    PanRing {
        /// Boîte.
        rect: Rect,
        /// Pan (px).
        pan: u8,
        /// Épaisseur (px).
        width: u8,
        /// Couleur.
        color: Token,
    },
    /// Strate (ombre unique, charte 4.4) sous la surface `rect`, décalée de
    /// `offset` vers le bas.
    Strate {
        /// Surface.
        rect: Rect,
        /// Pan (px).
        pan: u8,
        /// Décalage (px).
        offset: u8,
    },
    /// Paragraphe mis en forme, coin haut gauche en `origin`.
    Text {
        /// Coin haut gauche de la boîte du texte.
        origin: Point,
        /// Texte.
        text: TextId,
        /// Révision du texte au dessin (un texte modifié change la liste).
        rev: u32,
        /// Largeur offerte (retour à la ligne, élision).
        width: Option<Fixed>,
        /// Lignes au plus (0 : sans limite) ; la dernière est élidée.
        lines: u8,
        /// Sens de l'interface à la mise en forme (il change le paragraphe
        /// d'un libellé : la liste doit changer avec lui).
        dir: Dir,
        /// Couleur.
        color: Token,
    },
    /// Icône de l'atlas, coin haut gauche en `origin`.
    Icon {
        /// Coin haut gauche.
        origin: Point,
        /// Icône.
        icon: IconId,
        /// Taille.
        size: IconSize,
        /// Forme « trait » dans cette couleur ; `None` : multicolore (couleurs
        /// d'icône de la palette).
        line: Option<Token>,
    },
    /// Image fixe de l'appelant (aperçu d'une fenêtre dans le sélecteur),
    /// posée dans `rect` par [`Painter::draw_image`] et rognée à `rect`.
    Image {
        /// Zone.
        rect: Rect,
        /// Image.
        image: ImageId,
    },
    /// Rognage jusqu'au [`Item::PopClip`] correspondant.
    PushClip(Rect),
    /// Effets de la surface `rect` (réservés pour une version future,
    /// `docs/design/effets.md`) : opacité, élévation, matériau d'arrière-plan
    /// **déclaré** (le flou est calculé par le compositeur seul, jamais par
    /// l'application). Posé par le `Ui` de `jaspe-ui` en tête de la liste d'une
    /// racine de couche dont les effets ne sont pas ceux par défaut. Le rendu
    /// actuel ne dessine rien de plus (repli opaque) : mêmes pixels.
    Effect {
        /// Surface.
        rect: Rect,
        /// Opacité de groupe (255 : opaque).
        opacity: u8,
        /// Élévation (0 : à plat ; l'ombre douce et l'écart en découlent).
        elevation: u8,
        /// Matériau d'arrière-plan déclaré.
        material: Option<Material>,
    },
    /// Fin du dernier rognage.
    PopClip,
}

/// Matériau d'arrière-plan d'une surface, jeton du système (jamais une
/// valeur libre) : le compositeur le réalise, ou le remplace par son jeton
/// opaque (« Réduire la transparence », budget dépassé, couche système).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Material {
    /// Verre givré : flou de ce qui est dessous et teinte de la surface.
    Frost,
}

/// Liste d'affichage bornée ; sa capacité est gardée d'une image à
/// l'autre (aucune allocation en régime établi).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DisplayList {
    items: Vec<Item>,
    dropped: u32,
    grew: u32,
}

impl DisplayList {
    /// Liste vide.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            items: Vec::new(),
            dropped: 0,
            grew: 0,
        }
    }

    /// Ajoute un élément (ignoré et compté au-delà de [`MAX_ITEMS`]).
    pub fn push(&mut self, item: Item) {
        if self.items.len() >= MAX_ITEMS {
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        if self.items.len() == self.items.capacity() {
            self.grew = self.grew.saturating_add(1);
        }
        self.items.push(item);
    }

    /// Éléments.
    #[must_use]
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Éléments ignorés faute de place.
    #[must_use]
    pub const fn dropped(&self) -> u32 {
        self.dropped
    }

    /// Éléments que le tampon tient sans s'agrandir.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.items.capacity()
    }

    /// Agrandissements du tampon depuis la création (compteur
    /// d'allocations).
    #[must_use]
    pub const fn grew(&self) -> u32 {
        self.grew
    }

    /// Vide la liste (la capacité reste).
    pub fn clear(&mut self) {
        self.items.clear();
        self.dropped = 0;
    }

    /// Recopie `other` (la capacité de chaque liste reste à elle : aucun
    /// tampon ne circule d'un widget à l'autre).
    pub fn assign(&mut self, other: &Self) {
        if self.items.capacity() < other.items.len() {
            self.grew = self.grew.saturating_add(1);
        }
        self.items.clear();
        self.items.extend_from_slice(&other.items);
        self.dropped = other.dropped;
    }

    /// Même dessin (éléments identiques, dans le même ordre) ?
    #[must_use]
    pub fn same_items(&self, other: &Self) -> bool {
        self.items == other.items
    }
}

/// Pile des rognages d'une liste, partagée par le calcul de l'emprise et
/// le rendu : au-delà de [`MAX_CLIP_DEPTH`] rognages emboîtés, rien n'est
/// dessiné jusqu'au retour à cette profondeur (chaque [`Item::PopClip`]
/// répond toujours à son [`Item::PushClip`]).
#[derive(Clone, Copy, Debug)]
pub struct ClipStack {
    saved: [Rect; MAX_CLIP_DEPTH],
    /// Profondeur réelle (au-delà de la pile comprise).
    depth: usize,
    current: Rect,
}

impl ClipStack {
    /// Pile vide, rognage `base`.
    #[must_use]
    pub const fn new(base: Rect) -> Self {
        Self {
            saved: [Rect::EMPTY; MAX_CLIP_DEPTH],
            depth: 0,
            current: base,
        }
    }

    /// Rognage courant (vide au-delà de la profondeur maximale).
    #[must_use]
    pub const fn current(&self) -> Rect {
        if self.depth > MAX_CLIP_DEPTH {
            Rect::EMPTY
        } else {
            self.current
        }
    }

    /// Rogne en plus à `r`.
    pub fn push(&mut self, r: Rect) {
        if let Some(slot) = self.saved.get_mut(self.depth) {
            *slot = self.current;
            self.current = self.current.intersect(&r);
        }
        self.depth = self.depth.saturating_add(1);
    }

    /// Revient au rognage d'avant le dernier [`ClipStack::push`].
    pub fn pop(&mut self) {
        if self.depth == 0 {
            return;
        }
        self.depth = self.depth.saturating_sub(1);
        if let Some(&r) = self.saved.get(self.depth) {
            self.current = r;
        }
    }
}

/// Boîte touchée par un élément autre qu'un texte, sans rognage (vide pour
/// un texte, un rognage ou un effet : l'emprise d'un texte est son encre,
/// que seul son propriétaire connaît).
#[must_use]
pub fn shape_bounds(item: &Item) -> Rect {
    match *item {
        Item::Rect { rect, .. } | Item::Pan { rect, .. } | Item::PanRing { rect, .. } => rect,
        Item::Strate { rect, offset, .. } => Rect::from_ltrb(
            rect.x0(),
            rect.y0(),
            rect.x1(),
            rect.y1().saturating_add(i32::from(offset)),
        ),
        Item::Icon { origin, size, .. } => {
            Rect::from_origin_size(origin, Size::new(size.px(), size.px()))
        }
        Item::Image { rect, .. } => rect,
        Item::Text { .. } | Item::PushClip(_) | Item::PopClip | Item::Effect { .. } => Rect::EMPTY,
    }
}

/// Texte d'une liste, tel que l'élément [`Item::Text`] le décrit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextRef {
    /// Texte.
    pub text: TextId,
    /// Révision au dessin.
    pub rev: u32,
    /// Largeur offerte.
    pub width: Option<Fixed>,
    /// Lignes au plus (0 : sans limite).
    pub lines: u8,
    /// Sens de l'interface à la mise en forme.
    pub dir: Dir,
}

impl TextRef {
    /// Texte de `item`, si c'en est un, et son coin haut gauche.
    #[must_use]
    pub const fn of(item: &Item) -> Option<(Self, Point)> {
        match *item {
            Item::Text {
                origin,
                text,
                rev,
                width,
                lines,
                dir,
                ..
            } => Some((
                Self {
                    text,
                    rev,
                    width,
                    lines,
                    dir,
                },
                origin,
            )),
            _ => None,
        }
    }
}

/// Ce que la liste ne sait pas dessiner seule : textes et icônes.
pub trait Painter {
    /// Encre du texte (relative au coin haut gauche de sa boîte) ; `None`
    /// si le texte est introuvable (compté par [`draw`] et [`bounds`]).
    fn text_ink(&self, text: &TextRef) -> Option<Rect>;

    /// Dessine le texte, coin haut gauche en `origin` du canevas, dans la
    /// couleur `color` (`soft` : glyphes manquants) ; le rognage du
    /// canevas est déjà posé à son encre.
    fn draw_text(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &TextRef,
        origin: Point,
        color: Color,
        soft: Color,
    );

    /// Dessine une icône, coin haut gauche en `origin` du canevas (`line` :
    /// forme « trait » dans cette couleur, sinon multicolore).
    fn draw_icon(
        &mut self,
        canvas: &mut Canvas<'_>,
        icon: IconId,
        size: IconSize,
        origin: Point,
        line: Option<Color>,
        palette: &AppPalette,
    );

    /// Dessine l'image fixe `image` dans `rect` du canevas (rognage déjà
    /// posé) ; rien par défaut.
    fn draw_image(&mut self, _canvas: &mut Canvas<'_>, _image: ImageId, _rect: Rect) {}
}

/// Pixels touchés par `items` (rognages compris, dans `clip`) et nombre de
/// textes introuvables (0 attendu).
#[must_use]
pub fn bounds(items: &[Item], clip: Rect, painter: &dyn Painter) -> (Rect, u32) {
    let mut clips = ClipStack::new(clip);
    let mut out = Rect::EMPTY;
    let mut missing = 0u32;
    for item in items {
        match *item {
            Item::PushClip(r) => clips.push(r),
            Item::PopClip => clips.pop(),
            _ => {
                let b = match TextRef::of(item) {
                    Some((t, origin)) => {
                        if let Some(ink) = painter.text_ink(&t) {
                            ink.translate(origin.x, origin.y)
                        } else {
                            missing = missing.saturating_add(1);
                            Rect::EMPTY
                        }
                    }
                    None => shape_bounds(item),
                };
                out = out.union(&b.intersect(&clips.current()));
            }
        }
    }
    (out, missing)
}

/// Dessine `items` dans `canvas`, rognés à `base` (coordonnées de la
/// liste) ; le point `(x, y)` de la liste est le pixel `(x + dx, y + dy)` du
/// canevas. Chaque texte est rogné à son encre. Rend le nombre de textes
/// introuvables (0 attendu). Le rognage du canevas est laissé à celui de la
/// pile vide (`base`).
pub fn draw(
    canvas: &mut Canvas<'_>,
    items: &[Item],
    base: Rect,
    (dx, dy): (i32, i32),
    palette: &AppPalette,
    painter: &mut dyn Painter,
) -> u32 {
    let color = |t: Token| Color::from_argb(palette.get(t).argb());
    let mut clips = ClipStack::new(base);
    let mut missing = 0u32;
    let set =
        |canvas: &mut Canvas<'_>, c: Rect| canvas.set_clip(PanRect::plain(c.translate(dx, dy)));
    set(canvas, clips.current());
    for item in items {
        match *item {
            Item::PushClip(r) => {
                clips.push(r);
                set(canvas, clips.current());
                continue;
            }
            Item::PopClip => {
                clips.pop();
                set(canvas, clips.current());
                continue;
            }
            _ => {}
        }
        if clips.current().is_empty() {
            continue;
        }
        match *item {
            Item::Rect { rect, color: c } => canvas.fill_rect(rect.translate(dx, dy), color(c)),
            Item::Pan {
                rect,
                pan,
                color: c,
            } => canvas.fill_pan(
                &PanRect::new(rect.translate(dx, dy), u32::from(pan)),
                color(c),
            ),
            Item::PanRing {
                rect,
                pan,
                width,
                color: c,
            } => canvas.stroke_pan(
                &PanRect::new(rect.translate(dx, dy), u32::from(pan)),
                u32::from(width),
                color(c),
            ),
            Item::Strate { rect, pan, offset } => canvas.fill_strate(
                &PanRect::new(rect.translate(dx, dy), u32::from(pan)),
                u32::from(offset),
                color(Token::Strate),
            ),
            Item::Text { color: c, .. } => {
                let Some((t, origin)) = TextRef::of(item) else {
                    continue;
                };
                let Some(ink) = painter.text_ink(&t) else {
                    missing = missing.saturating_add(1);
                    continue;
                };
                let area = clips
                    .current()
                    .intersect(&ink.translate(origin.x, origin.y));
                if area.is_empty() {
                    continue;
                }
                set(canvas, area);
                painter.draw_text(
                    canvas,
                    &t,
                    origin.offset(dx, dy),
                    color(c),
                    color(Token::TexteDoux),
                );
                set(canvas, clips.current());
            }
            Item::Icon {
                origin,
                icon,
                size,
                line,
            } => painter.draw_icon(
                canvas,
                icon,
                size,
                origin.offset(dx, dy),
                line.map(color),
                palette,
            ),
            Item::Image { rect, image } => {
                let area = clips.current().intersect(&rect);
                if !area.is_empty() {
                    set(canvas, area);
                    painter.draw_image(canvas, image, rect.translate(dx, dy));
                    set(canvas, clips.current());
                }
            }
            // Repli opaque : les effets réservés ne dessinent rien.
            Item::PushClip(_) | Item::PopClip | Item::Effect { .. } => {}
        }
    }
    missing
}
