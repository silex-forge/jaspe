//! Le trait [`Widget`] et les contextes passés aux widgets.

use alloc::vec::Vec;
use core::any::Any;

use jaspe_geom::{Fixed, Point, Rect, Work};
use jaspe_icons::{Atlas, IconId};
use jaspe_layout::{Axis, Dir};
use jaspe_theme::Token;

use crate::WidgetId;
use crate::display::{DisplayList, Item};
use crate::event::{Action, ActionKind, Clipboard, Event, Reply};
use crate::source::{Paragraph, is_rtl};
use crate::text::{TextId, TextStore};

/// Actions en attente au plus : au-delà, les plus récentes sont perdues et
/// comptées.
pub const MAX_ACTIONS: usize = 256;

/// Marge verticale du rognage d'un texte qui déborde de sa boîte d'au plus
/// un pixel : seul le bord horizontal est coupé.
const OVERFLOW_ROOM: i32 = 1 << 16;

/// État d'interaction d'un widget, tenu par [`crate::Ui`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[allow(clippy::struct_excessive_bools)]
pub struct State {
    /// Le pointeur est au-dessus (et rien ne le capture ailleurs).
    pub hovered: bool,
    /// Bouton principal enfoncé sur le widget, pointeur au-dessus.
    pub pressed: bool,
    /// Le widget a le focus du clavier.
    pub focused: bool,
    /// Le focus vient du clavier : l'anneau de focus est dessiné.
    pub focus_visible: bool,
    /// Inactif : ni survol, ni pression, ni focus.
    pub disabled: bool,
}

/// Rôle sémantique (arbre d'accessibilité, lignes `ui-tree:`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// Groupe (conteneur).
    Group,
    /// Étiquette.
    Label,
    /// Bouton.
    Button,
    /// Case à cocher.
    CheckBox,
    /// Interrupteur (segment à deux états).
    Switch,
    /// Champ de saisie.
    TextField,
    /// Liste.
    List,
    /// Grille d'éléments à choisir (lanceur d'applications).
    Grid,
    /// Barre de défilement.
    ScrollBar,
    /// Barre d'outils (groupe à focus itinérant).
    ToolBar,
    /// Séparateur.
    Separator,
    /// Menu (couche flottante d'éléments).
    Menu,
    /// Élément de menu.
    MenuItem,
    /// Barre d'onglets (un arrêt de tabulation, nommée par l'onglet actif).
    Tabs,
    /// Curseur de réglage (une valeur entre deux bornes).
    Slider,
}

impl Role {
    /// Nom dans les lignes `ui-tree:`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Group => "group",
            Self::Label => "label",
            Self::Button => "button",
            Self::CheckBox => "checkbox",
            Self::Switch => "switch",
            Self::TextField => "textfield",
            Self::List => "list",
            Self::Grid => "grid",
            Self::ScrollBar => "scrollbar",
            Self::ToolBar => "toolbar",
            Self::Separator => "separator",
            Self::Menu => "menu",
            Self::MenuItem => "menuitem",
            Self::Tabs => "tabs",
            Self::Slider => "slider",
        }
    }
}

/// Défilement d'une pile défilante (`Style::scroll`), en pixels entiers,
/// au dernier [`crate::Ui::frame`] : vue et contenu le long de l'axe de la
/// pile, décalage entre 0 et [`Scroll::max_offset`] (logique : en
/// droite-à-gauche, un décalage horizontal avance vers la gauche). Le
/// contenu et le décalage sont sur 64 bits, comme ceux d'un contenu virtuel
/// qu'un widget tient lui-même ; ceux de la mise en page tiennent dans
/// ±2²³ px.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Scroll {
    /// Axe de la pile.
    pub axis: Axis,
    /// Longueur visible (boîte intérieure de la pile).
    pub view: i32,
    /// Longueur du contenu.
    pub content: i64,
    /// Décalage appliqué.
    pub offset: i64,
}

impl Scroll {
    /// Décalage le plus grand : contenu − vue, ou zéro.
    #[must_use]
    pub fn max_offset(self) -> i64 {
        self.content.saturating_sub(i64::from(self.view)).max(0)
    }
}

/// Groupe à focus itinérant ([`Widget::roving`]) : ses membres (les
/// widgets focalisables dont il est le plus proche ancêtre itinérant) sont
/// un seul arrêt de tabulation, le dernier membre focalisé, ou le premier
/// s'il n'est plus focalisable ; les flèches de `axis` (en miroir en
/// droite-à-gauche), Début et Fin passent d'un membre à l'autre quand le
/// membre focalisé ne les consomme pas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Roving {
    /// Axe des flèches.
    pub axis: Axis,
    /// Après le dernier membre, revenir au premier (et inversement).
    pub wrap: bool,
}

/// Un widget : il réagit aux événements que [`crate::Ui`] lui route et
/// produit sa liste d'affichage. `Send + Sync` : le rendu en bandes lit
/// l'interface depuis plusieurs fils.
pub trait Widget: Any + Send + Sync {
    /// Rôle sémantique.
    fn role(&self) -> Role;

    /// Peut-il recevoir le focus du clavier ?
    fn focusable(&self) -> bool {
        false
    }

    /// Reçoit-il le pointeur (survol, pression) ? Par défaut : s'il est
    /// focalisable.
    fn interactive(&self) -> bool {
        self.focusable()
    }

    /// Groupe à focus itinérant ? Par défaut : non.
    fn roving(&self) -> Option<Roving> {
        None
    }

    /// Réagit à un événement.
    fn event(&mut self, _event: &Event, _cx: &mut EventCx<'_, '_, '_>) -> Reply {
        Reply::IGNORED
    }

    /// Produit la liste d'affichage dans `out` (vidée d'avance). `&mut` :
    /// un widget peut y tenir à jour ce qui dépend de sa taille (lignes
    /// visibles d'une liste virtualisée).
    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList);

    /// Nom accessible (texte du libellé).
    fn name(&self) -> Option<TextId> {
        None
    }

    /// Texte de l'infobulle du widget (le plus souvent son nom, pour un
    /// bouton qui n'a qu'une icône) ; `None` : pas d'infobulle. Le profil
    /// de démarrage (sans `engine`) n'a pas d'infobulles : sa table de
    /// widgets ne grossit pas.
    #[cfg(feature = "engine")]
    fn tip(&self) -> Option<TextId> {
        None
    }

    /// État coché, pour une case ou un interrupteur.
    fn checked(&self) -> Option<bool> {
        None
    }

    /// Textes possédés, rendus avec le widget.
    fn texts(&self, _out: &mut Vec<TextId>) {}
}

/// File d'actions bornée.
#[derive(Debug, Default)]
pub(crate) struct Actions {
    pub(crate) queue: Vec<Action>,
    pub(crate) lost: u32,
}

impl Actions {
    pub(crate) fn push(&mut self, action: Action) {
        if self.queue.len() >= MAX_ACTIONS {
            self.lost = self.lost.saturating_add(1);
        } else {
            self.queue.push(action);
        }
    }
}

/// Demandes d'un widget pendant un événement.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Requests {
    pub(crate) focus: bool,
    pub(crate) reveal: Option<Rect>,
    /// Fermer la couche du widget (`false`) ou toutes (`true`).
    pub(crate) close: Option<bool>,
    /// Nouveau décalage de la pile défilante du widget.
    pub(crate) scroll: Option<i64>,
}

/// Contexte d'un événement.
pub struct EventCx<'c, 'f, 'a> {
    pub(crate) id: WidgetId,
    pub(crate) rect: Rect,
    pub(crate) state: State,
    pub(crate) dir: Dir,
    pub(crate) texts: &'c mut TextStore<'f, 'a>,
    pub(crate) actions: &'c mut Actions,
    pub(crate) clipboard: &'c mut dyn Clipboard,
    pub(crate) work: &'c mut Work,
    pub(crate) requests: Requests,
    pub(crate) scroll: Option<Scroll>,
    #[cfg(feature = "engine")]
    pub(crate) repeated: bool,
}

impl<'f, 'a> EventCx<'_, 'f, 'a> {
    /// Widget qui reçoit l'événement.
    #[must_use]
    pub const fn id(&self) -> WidgetId {
        self.id
    }

    /// Rectangle physique du widget.
    #[must_use]
    pub const fn rect(&self) -> Rect {
        self.rect
    }

    /// État d'interaction.
    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// Sens de l'interface.
    #[must_use]
    pub const fn dir(&self) -> Dir {
        self.dir
    }

    /// L'appui en cours suit-il le précédent d'assez près, dans le temps et
    /// sur l'écran, pour un double-clic ([`crate::Ui::set_click_time`]) ?
    /// Toujours, sans délai réglé.
    #[cfg(feature = "engine")]
    #[must_use]
    pub const fn repeated(&self) -> bool {
        self.repeated
    }

    /// Le profil de démarrage n'a pas de délai de double-clic.
    #[cfg(not(feature = "engine"))]
    #[must_use]
    pub const fn repeated(&self) -> bool {
        true
    }

    /// Signale une action à l'application.
    pub fn emit(&mut self, kind: ActionKind) {
        self.actions.push(Action { id: self.id, kind });
    }

    /// Demande le focus du clavier (après l'événement).
    pub fn request_focus(&mut self) {
        self.requests.focus = true;
    }

    /// Demande que `rect` (physique) soit rendu visible dans les zones
    /// défilantes ancêtres.
    pub fn reveal(&mut self, rect: Rect) {
        self.requests.reveal = Some(rect);
    }

    /// Demande la fermeture de la couche flottante du widget et de celles
    /// qui sont au-dessus (après l'entrée) ; sans effet hors d'une couche.
    pub fn close_layer(&mut self) {
        if self.requests.close.is_none() {
            self.requests.close = Some(false);
        }
    }

    /// Demande la fermeture de toutes les couches flottantes (après
    /// l'entrée) : un élément de menu choisi.
    pub fn close_all_layers(&mut self) {
        self.requests.close = Some(true);
    }

    /// Défilement du widget, s'il est une pile défilante : vue et contenu
    /// du dernier passage, décalage courant (les demandes des entrées
    /// précédentes, même sans passage entre elles, y sont).
    #[must_use]
    pub const fn scroll(&self) -> Option<Scroll> {
        self.scroll
    }

    /// Demande le décalage `offset` (borné au contenu) pour la pile
    /// défilante du widget, appliqué après l'événement ; sans effet sur un
    /// autre widget. La dernière demande l'emporte.
    pub fn scroll_to(&mut self, offset: i64) {
        self.requests.scroll = Some(offset);
    }

    /// Magasin des textes.
    pub fn texts(&mut self) -> &mut TextStore<'f, 'a> {
        self.texts
    }

    /// Presse-papiers.
    pub fn clipboard(&mut self) -> &mut dyn Clipboard {
        self.clipboard
    }

    /// Paragraphe d'un texte (mis en forme dans le budget de l'événement).
    pub fn paragraph(
        &mut self,
        text: TextId,
        width: Option<Fixed>,
        lines: u8,
    ) -> Option<&Paragraph> {
        self.texts.paragraph(text, width, lines, self.work)?.ok()
    }

    /// Accès en écriture au texte ; [`EventCx::text_changed`] doit suivre.
    pub fn text_bytes(&mut self, text: TextId) -> Option<&mut Vec<u8>> {
        self.texts.bytes_mut(text)
    }

    /// Signale la modification d'un texte faite par
    /// [`EventCx::text_bytes`].
    pub fn text_changed(&mut self, text: TextId) {
        self.texts.touch(text);
    }

    /// Efface un texte secret et ses mises en forme : [`TextStore::scrub`].
    pub fn scrub_text(&mut self, text: TextId) {
        self.texts.scrub(text);
    }
}

/// Contexte du dessin d'un widget.
pub struct PaintCx<'c, 'f, 'a> {
    pub(crate) id: WidgetId,
    pub(crate) rect: Rect,
    pub(crate) state: State,
    pub(crate) dir: Dir,
    pub(crate) texts: &'c mut TextStore<'f, 'a>,
    pub(crate) atlas: Option<&'c Atlas<'a>>,
    pub(crate) work: &'c mut Work,
    pub(crate) scroll: Option<Scroll>,
}

impl<'f, 'a> PaintCx<'_, 'f, 'a> {
    /// Défilement du widget, s'il est une pile défilante.
    #[must_use]
    pub const fn scroll(&self) -> Option<Scroll> {
        self.scroll
    }

    /// Icône `name` de l'atlas de l'interface ([`crate::Ui::set_atlas`]).
    #[must_use]
    pub fn icon(&self, name: &str) -> Option<IconId> {
        self.atlas?.id(name)
    }

    /// Widget dessiné.
    #[must_use]
    pub const fn id(&self) -> WidgetId {
        self.id
    }

    /// Rectangle physique du widget.
    #[must_use]
    pub const fn rect(&self) -> Rect {
        self.rect
    }

    /// État d'interaction.
    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// Sens de l'interface.
    #[must_use]
    pub const fn dir(&self) -> Dir {
        self.dir
    }

    /// Magasin des textes.
    pub fn texts(&mut self) -> &mut TextStore<'f, 'a> {
        self.texts
    }

    /// Paragraphe d'un texte, mis en forme si sa clé a changé.
    pub fn paragraph(
        &mut self,
        text: TextId,
        width: Option<Fixed>,
        lines: u8,
    ) -> Option<&Paragraph> {
        self.texts.paragraph(text, width, lines, self.work)?.ok()
    }

    /// Ajoute le texte `text` à `out`, coin haut gauche de sa boîte en
    /// `origin`, dans `width` sur au plus `lines` lignes, aligné au début
    /// de son sens ; rend sa taille (largeur, hauteur) en pixels entiers,
    /// ou `None` si le texte est inconnu ou le budget épuisé (rien n'est
    /// ajouté). Un texte dont la largeur sans limite tient dans `width`
    /// réutilise la mise en forme de la mise en page (aucune nouvelle) et
    /// est poussé au bout de la boîte s'il se lit de droite à gauche. À
    /// moins d'un pixel près (le cadre est arrondi au pixel), un texte un
    /// peu plus large que `width` n'est pas replié mais rogné à la boîte :
    /// il ne déborde jamais sur un voisin.
    pub fn text(
        &mut self,
        out: &mut DisplayList,
        text: TextId,
        origin: Point,
        width: Option<Fixed>,
        lines: u8,
        color: Token,
    ) -> Option<(i32, i32)> {
        let rev = self.texts.rev(text)?;
        let natural = self.texts.natural(text).map(|(w, _)| w);
        let fits = match (width, natural) {
            // Moins d'un pixel d'écart : l'arrondi du cadre au pixel.
            (Some(w), Some(nw)) => nw <= w.saturating_add(Fixed::ONE),
            _ => false,
        };
        let key = if fits { None } else { width };
        let (p, _) = self
            .texts
            .paint_paragraph(self.id, text, key, lines, self.work)?
            .ok()?;
        let size = (p.width().ceil(), p.height().ceil());
        let rtl = is_rtl(p);
        let at = match width {
            Some(w) if fits && rtl => origin.offset(w.saturating_sub(p.width()).floor(), 0),
            _ => origin,
        };
        // Débordement d'au plus un pixel : rogné à la boîte.
        let overflow = match (width, natural) {
            (Some(w), Some(nw)) if fits && nw > w => Some(w),
            _ => None,
        };
        if let Some(w) = overflow {
            let x1 = origin.x.saturating_add(w.floor());
            out.push(Item::PushClip(Rect::from_ltrb(
                origin.x,
                origin.y.saturating_sub(OVERFLOW_ROOM),
                x1,
                origin
                    .y
                    .saturating_add(size.1)
                    .saturating_add(OVERFLOW_ROOM),
            )));
        }
        out.push(Item::Text {
            origin: at,
            text,
            rev,
            width: key,
            lines,
            dir: self.dir,
            color,
        });
        if overflow.is_some() {
            out.push(Item::PopClip);
        }
        Some(size)
    }
}
