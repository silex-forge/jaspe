//! Liste défilante virtualisée (charte 6.8 et 6.9) : rangées de 32 px
//! (28 en dense), marges de 12 px ; survol `survol` ; rangée choisie sur
//! `selection`, barre `encre` de 3 px au début, texte en 600 ; focus en
//! anneau intérieur de 2 px sur la rangée du curseur. Barre de défilement
//! au bout dès que le contenu déborde.
//!
//! Virtualisée : seules les rangées visibles ont un texte, tiré d'une
//! réserve de textes réutilisés (une vue de `h` px en tient `h / 32 + 2`).
//! Un milliard de rangées coûte autant qu'une vue pleine ; le modèle
//! ([`ListModel`]) n'est lu que pour les rangées qui entrent dans la vue.
//! Le défilement est en pixels sur 64 bits (jusqu'à [`MAX_ROWS`] rangées,
//! 2⁵³ px) ; la poignée de la barre est placée sur 128 bits.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use jaspe_geom::{Fixed, Point, Rect};
use jaspe_icons::{IconId, IconSize};
use jaspe_theme::{Token, font, height};
use jaspe_ui::{
    ActionKind, Content, Dim, Dir, DisplayList, Event, EventCx, Item, Key, Kind, Mods, PaintCx,
    Reply, Role, Style, TextId, TextStore, TextStyle, Ui, UiError, Widget, WidgetId,
};

use crate::scroll::{Extent, ScrollBar, bar_rect};

/// Rangées gardées au plus dans la réserve (une vue de 8 000 px).
pub const MAX_POOL: usize = 256;
/// Rangées prises d'un modèle, au plus (2⁴⁸) : au-delà, elles ne sont ni
/// montrées ni atteignables. Le défilement est en pixels sur 64 bits.
pub const MAX_ROWS: usize = 1 << 48;
/// Octets lus au plus par rangée.
pub const MAX_ROW_BYTES: usize = 1024;
/// Marge de début et de fin d'une rangée (px), `espace.m`.
const PAD: i32 = 12;
/// Écart entre l'icône de tête et le texte.
const ICON_GAP: i32 = 8;
/// Barre de la rangée choisie (px).
const CHOSEN_BAR: i32 = 3;

/// Source des rangées.
pub trait ListModel: Send + Sync {
    /// Nombre de rangées.
    fn len(&self) -> usize;
    /// Vide ?
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Écrit le texte de la rangée `index` dans `out` (vidé avant).
    ///
    /// **Contrat** : `out` est une copie de travail que la liste met à zéro
    /// elle-même, sur sa longueur, avant chaque rangée et à la chute ; le
    /// modèle l'**allonge seulement** (un ou plusieurs ajouts, jamais de
    /// troncature ni de `clear`) : ce qu'il tronquerait resterait derrière la
    /// longueur. **Limite dite** : si une rangée dépasse la capacité atteinte
    /// jusque-là, le vecteur se réalloue et le bloc libéré garde le début de
    /// cette rangée (la liste n'en réserve pas d'avance : la réserve pesait 16
    /// octets de trop sur le binaire de démarrage). La copie ne grandit que
    /// jusqu'à la plus longue rangée vue (au plus [`MAX_ROW_BYTES`] octets,
    /// le texte étant coupé à cette borne) : la fuite se limite aux premières
    /// rangées longues.
    fn text(&self, index: usize, out: &mut Vec<u8>);
    /// Icône de tête de la rangée `index` (aucune par défaut), dessinée
    /// seulement si [`ListModel::has_icons`].
    fn icon(&self, _index: usize) -> Option<IconId> {
        None
    }
    /// Les rangées réservent-elles la place d'une icône de tête ? Alors
    /// tous les textes, rangées sans icône comprises, s'alignent après
    /// elle. Non par défaut.
    fn has_icons(&self) -> bool {
        false
    }
}

impl ListModel for Vec<String> {
    fn len(&self) -> usize {
        <[String]>::len(self)
    }

    fn text(&self, index: usize, out: &mut Vec<u8>) {
        if let Some(s) = self.get(index) {
            out.extend_from_slice(s.as_bytes());
        }
    }
}

/// Un texte de la réserve et la rangée qu'il porte.
#[derive(Clone, Copy, Debug)]
struct Slot {
    text: TextId,
    row: Option<usize>,
}

/// Liste défilante virtualisée à choix unique.
pub struct List {
    model: Box<dyn ListModel>,
    dense: bool,
    /// Les flèches bouclent d'un bout à l'autre.
    wrap: bool,
    offset: i64,
    cursor: Option<usize>,
    selected: Option<usize>,
    hover: Option<usize>,
    bar: ScrollBar,
    pool: Vec<Slot>,
    /// Texte en 600 de la rangée choisie.
    chosen: Option<Slot>,
    buf: Vec<u8>,
    /// Plus grande longueur écrite dans `buf` depuis sa dernière allocation (le
    /// début initialisé de sa capacité ; essais seulement).
    #[cfg(any(test, feature = "witness"))]
    scratch_high: usize,
    /// Capacité vue au dernier relevé (essais seulement).
    #[cfg(any(test, feature = "witness"))]
    scratch_cap: usize,
    /// La rangée choisie par le programme est à amener dans la vue au
    /// prochain dessin (sa taille n'est connue que là).
    reveal: bool,
}

/// La dernière rangée relue du modèle ne part pas au tas avec la liste.
impl Drop for List {
    fn drop(&mut self) {
        jaspe_wipe::wipe(&mut self.buf);
    }
}

impl core::fmt::Debug for List {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("List")
            .field("len", &self.model.len())
            .field("offset", &self.offset)
            .field("selected", &self.selected)
            .finish_non_exhaustive()
    }
}

impl List {
    /// Ajoute une liste pleine largeur et pleine hauteur à la fin de
    /// `parent`.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        model: Box<dyn ListModel>,
        dense: bool,
    ) -> Result<WidgetId, UiError> {
        let row = Fixed::from_int(Self::row_height_of(dense));
        let style = Style {
            width: Dim::Fill(1),
            height: Dim::Fill(1),
            min_height: row,
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: row,
                height: row,
            }))
        };
        ui.add(
            parent,
            style,
            Self {
                model,
                dense,
                wrap: false,
                offset: 0,
                cursor: None,
                selected: None,
                hover: None,
                bar: ScrollBar::default(),
                pool: Vec::new(),
                chosen: None,
                buf: Vec::new(),
                #[cfg(any(test, feature = "witness"))]
                scratch_high: 0,
                #[cfg(any(test, feature = "witness"))]
                scratch_cap: 0,
                reveal: false,
            },
        )
    }

    const fn row_height_of(dense: bool) -> i32 {
        #[allow(clippy::cast_possible_wrap, reason = "jetons de quelques pixels")]
        if dense {
            height::LIGNE_DENSE as i32
        } else {
            height::LIGNE as i32
        }
    }

    fn row_height(&self) -> i32 {
        Self::row_height_of(self.dense)
    }

    /// Les flèches haut et bas bouclent-elles (de la dernière rangée à la
    /// première et inversement) ? Non par défaut.
    #[must_use]
    pub const fn wraps(&self) -> bool {
        self.wrap
    }

    /// Fait boucler les flèches haut et bas (menu de démarrage) ; Début,
    /// Fin et les pages restent bornés.
    pub const fn set_wrap(&mut self, wrap: bool) {
        self.wrap = wrap;
    }

    /// Rangée choisie.
    #[must_use]
    pub const fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Décalage du défilement (px, sur 64 bits).
    #[must_use]
    pub const fn offset(&self) -> i64 {
        self.offset
    }

    /// Rangées qui ont un texte dans la réserve.
    #[must_use]
    pub fn pooled(&self) -> usize {
        self.pool.len()
    }

    /// Remplace le modèle (choix et défilement remis à zéro) ; l'appelant
    /// redessine ([`Ui::update`]). Les rangées déjà montrées sont effacées du
    /// magasin de textes (octets et mises en forme) : aucune ne survit au
    /// changement de modèle, qu'elle vienne d'un volume ou non.
    pub fn set_model(&mut self, texts: &mut TextStore<'_, '_>, model: Box<dyn ListModel>) {
        self.model = model;
        self.offset = 0;
        self.cursor = None;
        self.selected = None;
        self.hover = None;
        self.reveal = false;
        for s in self.pool.iter_mut().chain(self.chosen.as_mut()) {
            s.row = None;
            texts.scrub(s.text);
        }
        // La copie de travail garde la dernière rangée relue du modèle.
        jaspe_wipe::wipe(&mut self.buf);
    }

    /// Essais : la copie de travail porte-t-elle `needle`, dans sa longueur ou
    /// derrière (jusqu'à la plus grande longueur écrite, seule partie de la
    /// capacité qui soit initialisée) ?
    #[cfg(any(test, feature = "witness"))]
    #[must_use]
    pub fn scratch_residue(&self, needle: &[u8]) -> bool {
        jaspe_wipe::stale_contains(&self.buf, self.scratch_high, needle)
            || self.buf.windows(needle.len().max(1)).any(|w| w == needle)
    }

    /// Choisit la rangée `index` (sans action émise) ; hors de la vue, elle
    /// y est amenée au dessin suivant, comme au clavier. L'appelant
    /// redessine.
    pub fn select(&mut self, index: Option<usize>) {
        self.selected = index.filter(|&i| i < self.len());
        self.cursor = self.selected;
        self.reveal = self.selected.is_some();
    }

    /// Décalage qui montre la rangée `index` dans la vue `r`, au plus près
    /// du décalage courant.
    fn showing(&self, index: usize, r: Rect) -> i64 {
        let rh = i64::from(self.row_height());
        let top = i64::try_from(index).unwrap_or(i64::MAX).saturating_mul(rh);
        let view = i64::from(i32::try_from(r.height()).unwrap_or(0));
        if top < self.offset {
            top
        } else if top.saturating_add(rh) > self.offset.saturating_add(view) {
            top.saturating_add(rh).saturating_sub(view)
        } else {
            self.offset
        }
    }

    /// Rangées prises du modèle : au plus [`MAX_ROWS`].
    fn len(&self) -> usize {
        self.model.len().min(MAX_ROWS)
    }

    fn extent(&self, r: Rect) -> Extent {
        // Au plus 2⁴⁸ rangées de 32 px : 2⁵³ px, loin de `i64::MAX`.
        let content = i64::try_from(self.len())
            .unwrap_or(i64::MAX)
            .saturating_mul(i64::from(self.row_height()));
        let view = i32::try_from(r.height()).unwrap_or(0);
        Extent {
            view,
            content,
            offset: self
                .offset
                .clamp(0, content.saturating_sub(i64::from(view)).max(0)),
        }
    }

    /// Zone des rangées et barre (si le contenu déborde).
    fn areas(&self, r: Rect, dir: Dir) -> (Rect, Option<Rect>) {
        let e = self.extent(r);
        if !e.overflows() {
            return (r, None);
        }
        let bar = bar_rect(r, dir);
        let rows = match dir {
            Dir::Ltr => Rect::from_ltrb(r.x0(), r.y0(), bar.x0(), r.y1()),
            Dir::Rtl => Rect::from_ltrb(bar.x1(), r.y0(), r.x1(), r.y1()),
        };
        (rows, Some(bar))
    }

    fn row_at(&self, rows: Rect, at: Point) -> Option<usize> {
        if !rows.contains(at) {
            return None;
        }
        let y = i64::from(at.y.saturating_sub(rows.y0())).saturating_add(self.offset);
        let i = usize::try_from(y.checked_div(i64::from(self.row_height())).unwrap_or(0)).ok()?;
        (i < self.len()).then_some(i)
    }

    fn scroll_to(&mut self, offset: i64, r: Rect) -> Reply {
        let e = self.extent(r);
        let to = offset.clamp(0, e.max_offset());
        if to == self.offset {
            return Reply::IGNORED;
        }
        self.offset = to;
        Reply::REPAINT
    }

    /// Choisit `index`, le rend visible et émet `Selected`.
    fn choose(&mut self, index: usize, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let r = cx.rect();
        self.cursor = Some(index);
        if self.selected != Some(index) {
            self.selected = Some(index);
            cx.emit(ActionKind::Selected(index));
        }
        self.reveal = false;
        self.offset = self.showing(index, r);
        let _ = self.scroll_to(self.offset, r);
        Reply::REPAINT
    }

    fn key(&mut self, key: Key, mods: Mods, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let len = self.len();
        if len == 0 {
            return Reply::IGNORED;
        }
        let last = len.saturating_sub(1);
        let page = usize::try_from(
            i32::try_from(cx.rect().height())
                .unwrap_or(0)
                .checked_div(self.row_height())
                .unwrap_or(0),
        )
        .unwrap_or(1)
        .saturating_sub(1)
        .max(1);
        let at = self.cursor;
        let to = match key {
            Key::Up => at.map_or(last, |i| match i.checked_sub(1) {
                Some(j) => j,
                None if self.wrap => last,
                None => 0,
            }),
            Key::Down => at.map_or(0, |i| {
                if i >= last {
                    if self.wrap { 0 } else { last }
                } else {
                    i.saturating_add(1)
                }
            }),
            Key::Home => 0,
            Key::End => last,
            Key::PageUp => at.map_or(0, |i| i.saturating_sub(page)),
            Key::PageDown => at.map_or(0, |i| i.saturating_add(page).min(last)),
            Key::Enter | Key::Space if self.selected.is_some() && crate::look::plain(mods) => {
                cx.emit(ActionKind::Activated);
                return Reply::HANDLED;
            }
            _ => return Reply::IGNORED,
        };
        self.choose(to, cx)
    }

    /// Texte de la rangée `row` dans `slot`, relu du modèle s'il portait
    /// une autre rangée.
    fn fill(
        model: &dyn ListModel,
        buf: &mut Vec<u8>,
        cx: &mut PaintCx<'_, '_, '_>,
        slot: &mut Slot,
        row: usize,
    ) {
        if slot.row == Some(row) {
            return;
        }
        // La rangée précédente (un nom du volume) est mise à zéro avant que la
        // suivante soit écrite : rien ne reste derrière la longueur.
        jaspe_wipe::wipe(buf);
        model.text(row, buf);
        // Coupé à la borne sur une frontière de caractère (au plus trois
        // octets de suite reculés) ; les séquences invalides restent, la
        // mise en forme les montre en U+FFFD (relecture 2, M2 : un octet
        // invalide en tête vidait la rangée, en un temps quadratique).
        let mut end = buf.len().min(MAX_ROW_BYTES);
        for _ in 0..3 {
            match buf.get(end) {
                Some(&b) if end > 0 && b & 0xC0 == 0x80 => end = end.saturating_sub(1),
                _ => break,
            }
        }
        cx.texts().set(slot.text, buf.get(..end).unwrap_or(&[]));
        slot.row = Some(row);
    }

    /// Réserve d'au moins `need` textes (bornée).
    fn grow_pool(&mut self, cx: &mut PaintCx<'_, '_, '_>, need: usize) {
        let need = need.min(MAX_POOL);
        if self.pool.len() < need {
            for s in &mut self.pool {
                s.row = None;
            }
            while self.pool.len() < need {
                let Some(text) = cx.texts().add(b"", TextStyle::user(font::CORPS), 1) else {
                    break;
                };
                self.pool.push(Slot { text, row: None });
            }
        }
        if self.chosen.is_none()
            && let Some(text) = cx.texts().add(b"", TextStyle::user(font::CORPS_FORT), 1)
        {
            self.chosen = Some(Slot { text, row: None });
        }
    }
}

impl Widget for List {
    fn role(&self) -> Role {
        Role::List
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let r = cx.rect();
        let (rows, bar) = self.areas(r, cx.dir());
        let e = self.extent(r);
        match *event {
            Event::PointerMove { at } => {
                if let Some(b) = bar
                    && let Some(to) = self.bar.drag(b, e, at)
                {
                    return match self.scroll_to(to, r) {
                        Reply::IGNORED => Reply::HANDLED,
                        reply => reply,
                    };
                }
                let hover = self.row_at(rows, at);
                let bar_changed = bar.is_some_and(|b| self.bar.hover(b, e, Some(at)));
                if hover != self.hover || bar_changed {
                    self.hover = hover;
                    Reply::REPAINT
                } else {
                    Reply::IGNORED
                }
            }
            Event::PointerDown {
                at,
                button: jaspe_ui::Button::Primary,
            } => {
                if let Some(b) = bar.filter(|b| b.contains(at)) {
                    let to = self.bar.press(b, e, at);
                    if let Some(to) = to {
                        let _ = self.scroll_to(to, r);
                    }
                    return Reply::REPAINT;
                }
                match self.row_at(rows, at) {
                    // Second clic sur la rangée déjà choisie : comme
                    // Entrée, s'il vient dans le délai de double-clic
                    // (sans limite tant qu'aucun n'est réglé).
                    Some(i) if self.selected == Some(i) => {
                        if cx.repeated() {
                            cx.emit(ActionKind::Activated);
                        }
                        Reply::HANDLED
                    }
                    Some(i) => self.choose(i, cx),
                    None => Reply::HANDLED,
                }
            }
            Event::PointerUp { .. } | Event::PointerCancel if self.bar.grabbed() => {
                self.bar.release();
                Reply::REPAINT
            }
            Event::Wheel { dy, .. } if dy != 0 => {
                self.scroll_to(self.offset.saturating_add(i64::from(dy)), r)
            }
            Event::Key(key, mods) => self.key(key, mods, cx),
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let s = cx.state();
        let dir = cx.dir();
        if core::mem::take(&mut self.reveal)
            && let Some(index) = self.selected
        {
            self.offset = self.showing(index, r);
        }
        let e = self.extent(r);
        self.offset = e.offset;
        let (rows, bar) = self.areas(r, dir);
        out.push(Item::Rect {
            rect: r,
            color: Token::Champ,
        });
        let rh = self.row_height().max(1);
        let view = i32::try_from(r.height()).unwrap_or(0);
        let visible = usize::try_from(view.checked_div(rh).unwrap_or(0))
            .unwrap_or(0)
            .saturating_add(2);
        self.grow_pool(cx, visible);
        let first =
            usize::try_from(self.offset.checked_div(i64::from(rh)).unwrap_or(0)).unwrap_or(0);
        let n = self.pool.len();
        out.push(Item::PushClip(rows));
        let w = i32::try_from(rows.width()).unwrap_or(0);
        // Colonne d'icônes : 24 px (16 en forme dense) et son écart.
        let icon_size = if self.dense {
            IconSize::S16
        } else {
            IconSize::S24
        };
        let side = i32::try_from(icon_size.px()).unwrap_or(0);
        let column = if self.model.has_icons() {
            side.saturating_add(ICON_GAP)
        } else {
            0
        };
        let text_w = Fixed::from_int(
            w.saturating_sub(PAD.saturating_mul(2))
                .saturating_sub(column)
                .max(0),
        );
        let line = i32::try_from(font::CORPS.line_height).unwrap_or(20);
        for k in 0..n {
            let Some(row) = first.checked_add(k).filter(|&i| i < self.len()) else {
                break;
            };
            let top = i64::try_from(row)
                .unwrap_or(i64::MAX)
                .saturating_mul(i64::from(rh))
                .saturating_sub(self.offset)
                .saturating_add(i64::from(rows.y0()));
            let Ok(y) = i32::try_from(top) else { break };
            if y >= rows.y1() {
                break;
            }
            let rect = Rect::from_ltrb(rows.x0(), y, rows.x1(), y.saturating_add(rh));
            let chosen = self.selected == Some(row);
            if chosen {
                out.push(Item::Rect {
                    rect,
                    color: Token::Selection,
                });
                let bar_x = match dir {
                    Dir::Ltr => rect.x0(),
                    Dir::Rtl => rect.x1().saturating_sub(CHOSEN_BAR),
                };
                out.push(Item::Rect {
                    rect: Rect::from_ltrb(
                        bar_x,
                        rect.y0(),
                        bar_x.saturating_add(CHOSEN_BAR),
                        rect.y1(),
                    ),
                    color: Token::Encre,
                });
            } else if s.hovered && !s.disabled && self.hover == Some(row) {
                out.push(Item::Rect {
                    rect,
                    color: Token::Survol,
                });
            }
            let slot = if chosen {
                self.chosen.as_mut()
            } else {
                self.pool.get_mut(row.checked_rem(n).unwrap_or(0))
            };
            if let Some(slot) = slot {
                Self::fill(self.model.as_ref(), &mut self.buf, cx, slot, row);
                #[cfg(any(test, feature = "witness"))]
                if self.scratch_cap == self.buf.capacity() {
                    self.scratch_high = self.scratch_high.max(self.buf.len());
                } else {
                    self.scratch_cap = self.buf.capacity();
                    self.scratch_high = self.buf.len();
                }
                let text = slot.text;
                let ink = if s.disabled {
                    Token::TexteInactif
                } else {
                    Token::Texte
                };
                let (text_x, icon_x) = match dir {
                    Dir::Ltr => (
                        rect.x0().saturating_add(PAD).saturating_add(column),
                        rect.x0().saturating_add(PAD),
                    ),
                    Dir::Rtl => (
                        rect.x0().saturating_add(PAD),
                        rect.x1().saturating_sub(PAD).saturating_sub(side),
                    ),
                };
                if column > 0
                    && let Some(icon) = self.model.icon(row)
                {
                    out.push(Item::Icon {
                        origin: Point::new(icon_x, y.saturating_add(rh.saturating_sub(side) / 2)),
                        icon,
                        size: icon_size,
                        // À 16 px (liste dense) seule la forme au
                        // trait existe (charte 5.2) : à l'encre du
                        // texte. À 24 px l'icône garde ses couleurs,
                        // sauf désactivée.
                        line: (s.disabled || self.dense).then_some(ink),
                    });
                }
                let origin = Point::new(text_x, y.saturating_add(rh.saturating_sub(line) / 2));
                let _ = cx.text(out, text, origin, Some(text_w), 1, ink);
            }
            if s.focus_visible && self.cursor == Some(row) {
                out.push(Item::PanRing {
                    rect,
                    pan: 0,
                    width: crate::look::FOCUS,
                    color: Token::Focus,
                });
            }
        }
        out.push(Item::PopClip);
        if let Some(b) = bar {
            self.bar.paint(out, b, e, dir);
        }
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.extend(self.pool.iter().chain(self.chosen.as_ref()).map(|s| s.text));
    }
}
