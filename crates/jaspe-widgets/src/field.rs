//! Champ de saisie d'une ligne (charte 6.5) : 32 px de haut, marges de
//! 10 px, fond `champ`, contour 1 px `bordure_forte` ; au focus, anneau de
//! 2 px et curseur de 1 px `texte` ; en erreur, contour de 2 px `danger` ;
//! inactif, fond `surface` et contour `bordure`. Indice en `texte_doux`
//! quand le champ est vide.
//!
//! Le texte de l'utilisateur prend son sens de lui-même (bidirectionnel
//! complet de `jaspe-text`) : flèches visuelles (gauche va à gauche à
//! l'écran, dans un texte mêlé aussi), curseur double aux frontières de
//! sens, sélection en plusieurs morceaux à l'écran. Effacement par grappe
//! (une lettre et ses marques partent ensemble). Le texte trop long défile
//! pour garder le curseur visible. Presse-papiers abstrait
//! ([`jaspe_ui::Clipboard`]) : Ctrl+C, Ctrl+X, Ctrl+V ; Ctrl+A sélectionne
//! tout. Taille bornée ([`MAX_FIELD_BYTES`] par défaut) ; un collage
//! garde son plus long préfixe UTF-8 valide, sans caractère de contrôle.

use alloc::vec::Vec;
use core::ops::Range;

use jaspe_geom::{Fixed, Point, Rect};
use jaspe_text::{Arrow, Caret, unicode::extends_cluster};
use jaspe_theme::{Token, font, height};
use jaspe_ui::{
    ActionKind, ClipboardError, Content, Dim, Dir, DisplayList, Event, EventCx, Item, Key, Kind,
    Mods, PaintCx, Reply, Role, Style, TextId, TextStyle, Ui, UiError, Widget, WidgetId,
};

use crate::look;

/// Taille maximale par défaut du texte d'un champ (octets).
pub const MAX_FIELD_BYTES: usize = 1024;
/// Marge intérieure (px), charte 6.5.
pub const PADDING: i32 = 10;
/// Place du curseur devant l'indice d'un champ vide.
const CARET_ROOM: i32 = 2;
/// Largeur minimale (px).
pub const MIN_WIDTH: i32 = 96;

/// Géométrie gardée du dernier dessin, recalculée seulement quand le
/// texte, le curseur ou l'ancre changent (aucune allocation en régime
/// établi).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Geometry {
    key: Option<(u32, usize, usize, bool)>,
    caret: i32,
    second: Option<i32>,
    selection: Vec<(i32, i32)>,
    width: i32,
    line: i32,
    rtl: bool,
}

/// Champ de saisie d'une ligne.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextField {
    text: TextId,
    name: TextId,
    hint: Option<TextId>,
    caret: usize,
    anchor: usize,
    max: usize,
    error: bool,
    dragging: bool,
    /// Défilement horizontal (px) et décalage de début (texte de droite à
    /// gauche plus court que la boîte), du dernier dessin.
    scroll: i32,
    base: i32,
    geometry: Geometry,
    /// Position visuelle du curseur après la dernière flèche : à une
    /// frontière de sens, un même octet a deux places à l'écran, et la
    /// flèche suivante part de celle où l'on est arrivé.
    visual: Option<Caret>,
    /// Tampon réutilisé du presse-papiers.
    paste: Vec<u8>,
    /// Le champ a reçu un collage venu du volume : ce qu'on en copie reste
    /// marqué (effacé au verrouillage). Levé quand le champ est vidé.
    from_volume: bool,
}

/// Début de la grappe qui précède `i` (une lettre et ses marques).
fn prev_cluster(s: &str, i: usize) -> usize {
    let mut j = i;
    while let Some(c) = s.get(..j).and_then(|h| h.chars().next_back()) {
        j = j.saturating_sub(c.len_utf8());
        if !extends_cluster(c) {
            break;
        }
    }
    j
}

/// Fin de la grappe qui commence à `i`.
fn next_cluster(s: &str, i: usize) -> usize {
    let mut chars = s.get(i..).unwrap_or("").chars();
    let mut j = i;
    if let Some(c) = chars.next() {
        j = j.saturating_add(c.len_utf8());
    }
    for c in chars {
        if !extends_cluster(c) {
            break;
        }
        j = j.saturating_add(c.len_utf8());
    }
    j
}

impl TextField {
    /// Ajoute un champ à la fin de `parent` : `name` le nomme (arbre
    /// sémantique ; le libellé visible est un [`crate::Label`] au-dessus,
    /// charte 6.5), `hint` s'affiche quand il est vide, `value` est le texte
    /// de départ (coupé à [`MAX_FIELD_BYTES`]).
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        name: &str,
        hint: &str,
        value: &str,
    ) -> Result<WidgetId, UiError> {
        let mut value = value;
        while value.len() > MAX_FIELD_BYTES {
            let end = value.floor_char_boundary(MAX_FIELD_BYTES);
            value = value.get(..end).unwrap_or("");
        }
        let text = ui.add_text(value.as_bytes(), TextStyle::user(font::CORPS), 1)?;
        let release = |ui: &mut Ui<'_, '_>, ids: &[TextId]| {
            for t in ids {
                ui.texts_mut().remove(*t);
            }
        };
        let name = match ui.add_text(name.as_bytes(), TextStyle::label(font::CORPS), 1) {
            Ok(t) => t,
            Err(e) => {
                release(ui, &[text]);
                return Err(e);
            }
        };
        let hint = if hint.is_empty() {
            None
        } else {
            match ui.add_text(hint.as_bytes(), TextStyle::label(font::CORPS), 1) {
                Ok(t) => Some(t),
                Err(e) => {
                    release(ui, &[text, name]);
                    return Err(e);
                }
            }
        };
        let h = Fixed::from_int(i32::try_from(height::CONTROLE).unwrap_or(32));
        let w = Fixed::from_int(MIN_WIDTH);
        let style = Style {
            width: Dim::Fill(1),
            height: Dim::Px(h),
            min_width: w,
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: w,
                height: h,
            }))
        };
        let len = value.len();
        let field = Self {
            text,
            name,
            hint,
            caret: len,
            anchor: len,
            max: MAX_FIELD_BYTES,
            error: false,
            dragging: false,
            scroll: 0,
            base: 0,
            geometry: Geometry::default(),
            visual: None,
            paste: Vec::new(),
            from_volume: false,
        };
        ui.add(parent, style, field).inspect_err(|_| {
            release(ui, &[text, name]);
            if let Some(t) = hint {
                release(ui, &[t]);
            }
        })
    }

    /// Texte saisi.
    #[must_use]
    pub const fn text(&self) -> TextId {
        self.text
    }

    /// Position du curseur (octet).
    #[must_use]
    pub const fn caret(&self) -> usize {
        self.caret
    }

    /// Sélection (octets, dans l'ordre logique ; vide sans sélection).
    #[must_use]
    pub fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    /// Octets gardés par le tampon de collage entre deux collages : au
    /// plus la borne du champ, quelle que soit la taille du presse-papiers.
    #[must_use]
    pub const fn retained(&self) -> usize {
        self.paste.capacity()
    }

    /// Le champ a-t-il reçu un collage venu du volume (presse-papiers marqué) ?
    /// Levé quand il est vidé. Une application qui montre peu du volume s'en
    /// sert pour vider ce champ au verrouillage.
    #[must_use]
    pub const fn from_volume(&self) -> bool {
        self.from_volume
    }

    /// Essais : le tampon de collage garde-t-il `needle` derrière sa longueur ?
    /// (Toute sa capacité est initialisée après un collage.)
    #[cfg(any(test, feature = "witness"))]
    #[must_use]
    pub fn paste_residue(&self, needle: &[u8]) -> bool {
        jaspe_wipe::stale_contains(&self.paste, self.paste.capacity(), needle)
    }

    /// Marque le champ en erreur (contour `danger` de 2 px) ; l'appelant
    /// redessine ([`Ui::update`]).
    pub const fn set_error(&mut self, error: bool) {
        self.error = error;
    }

    /// Borne la taille du texte (au plus 64 Kio, la borne du magasin).
    pub fn set_max(&mut self, max: usize) {
        self.max = max.min(jaspe_ui::MAX_TEXT_BYTES);
    }

    fn string(cx: &mut EventCx<'_, '_, '_>, t: TextId) -> Vec<u8> {
        cx.texts().get(t).map(<[u8]>::to_vec).unwrap_or_default()
    }

    /// Remplace la sélection par `insert` (déjà validé), dans la borne.
    fn replace(&mut self, cx: &mut EventCx<'_, '_, '_>, insert: &str) -> Reply {
        let sel = self.selection();
        let max = self.max;
        let Some(bytes) = cx.text_bytes(self.text) else {
            return Reply::IGNORED;
        };
        let (start, end) = (sel.start.min(bytes.len()), sel.end.min(bytes.len()));
        let room = max.saturating_sub(bytes.len().saturating_sub(end.saturating_sub(start)));
        let mut cut = insert.len().min(room);
        while !insert.is_char_boundary(cut) {
            cut = cut.saturating_sub(1);
        }
        let insert = insert.get(..cut).unwrap_or("");
        if start == end && insert.is_empty() {
            return Reply::HANDLED;
        }
        // Une saisie qui grandit passe dans un bloc neuf et l'ancien est mis à
        // zéro ; ce qu'un retour arrière laisse derrière la longueur aussi.
        if insert.len() > end.saturating_sub(start) {
            jaspe_wipe::reserve(
                bytes,
                insert.len().saturating_sub(end.saturating_sub(start)),
            );
        }
        bytes.splice(start..end, insert.bytes());
        jaspe_wipe::zero_spare(bytes);
        if bytes.is_empty() {
            self.from_volume = false;
        }
        cx.text_changed(self.text);
        self.caret = start.saturating_add(insert.len());
        self.anchor = self.caret;
        cx.emit(ActionKind::Changed);
        Reply::REPAINT
    }

    fn delete(&mut self, cx: &mut EventCx<'_, '_, '_>, forward: bool) -> Reply {
        if self.caret == self.anchor {
            let mut s = Self::string(cx, self.text);
            let text = core::str::from_utf8(&s).unwrap_or("");
            self.anchor = if forward {
                next_cluster(text, self.caret)
            } else {
                prev_cluster(text, self.caret)
            };
            // La copie de travail du texte n'y reste pas.
            jaspe_wipe::wipe(&mut s);
            if self.anchor == self.caret {
                return Reply::HANDLED;
            }
        }
        self.replace(cx, "")
    }

    fn copy(&self, cx: &mut EventCx<'_, '_, '_>) {
        let sel = self.selection();
        if sel.is_empty() {
            return;
        }
        let mut s = Self::string(cx, self.text);
        if let Some(part) = s.get(sel) {
            if self.from_volume {
                cx.clipboard().write_from_volume(part);
            } else {
                cx.clipboard().write(part);
            }
        }
        jaspe_wipe::wipe(&mut s);
    }

    fn paste(&mut self, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let mut buf = core::mem::take(&mut self.paste);
        self.from_volume |= cx.clipboard().holds_volume();
        // Jamais plus que la borne du champ : le contenu vient d'une autre
        // application. Trop long, il est coupé comme une saisie.
        let max = self.max;
        if cx.clipboard().read(&mut buf, max) == Err(ClipboardError::Refused) {
            buf.clear();
        }
        let valid = match core::str::from_utf8(&buf) {
            Ok(_) => buf.len(),
            Err(e) => e.valid_up_to(),
        };
        buf.truncate(valid);
        flatten(&mut buf);
        let reply = match core::str::from_utf8(&buf) {
            Ok(s) if !s.is_empty() => self.replace(cx, s),
            _ => Reply::HANDLED,
        };
        // Une implémentation qui passerait outre la borne ne fait pas
        // grossir le champ pour autant : le tampon gardé ne dépasse pas la
        // borne (mémoire rendue) ; `replace` coupe le texte à la place
        // qui reste.
        // Octets compris derrière la longueur : `truncate` et `flatten` ont
        // raccourci le tampon, la fin du texte collé n'y reste pas.
        jaspe_wipe::wipe_all(&mut buf);
        buf.shrink_to(max);
        self.paste = buf;
        reply
    }

    /// Déplacement visuel d'une flèche ; `extend` garde l'ancre.
    fn arrow(&mut self, cx: &mut EventCx<'_, '_, '_>, arrow: Arrow, extend: bool) -> Reply {
        let (caret, anchor) = (self.caret, self.anchor);
        let text = self.text;
        let visual = self.visual.take().filter(|v| v.index == caret);
        let Some(p) = cx.paragraph(text, None, 1) else {
            return Reply::IGNORED;
        };
        if !extend && caret != anchor {
            // Une sélection se replie sur son bord de ce côté de l'écran.
            let (a, b) = (p.caret(caret).x, p.caret(anchor).x);
            let left = if a <= b { caret } else { anchor };
            let right = if a <= b { anchor } else { caret };
            self.caret = if arrow == Arrow::Left { left } else { right };
        } else {
            let from = visual.unwrap_or_else(|| p.carets(caret).0);
            let to = p.move_visual(from, arrow);
            self.caret = to.index;
            self.visual = Some(to);
        }
        if !extend {
            self.anchor = self.caret;
        }
        Reply::REPAINT
    }

    /// Octet sous l'abscisse d'écran `x`.
    fn index_at(&self, cx: &mut EventCx<'_, '_, '_>, x: i32) -> Option<usize> {
        let inner = cx.rect().x0().saturating_add(PADDING);
        let local = x
            .saturating_sub(inner)
            .saturating_sub(self.base)
            .saturating_add(self.scroll);
        let p = cx.paragraph(self.text, None, 1)?;
        Some(p.hit(Fixed::from_int(local), Fixed::ZERO))
    }

    fn key(&mut self, cx: &mut EventCx<'_, '_, '_>, key: Key, mods: Mods) -> Reply {
        let len = cx.texts().get(self.text).map_or(0, <[u8]>::len);
        match key {
            Key::Left => self.arrow(cx, Arrow::Left, mods.shift),
            Key::Right => self.arrow(cx, Arrow::Right, mods.shift),
            Key::Home | Key::End => {
                self.caret = if key == Key::Home { 0 } else { len };
                if !mods.shift {
                    self.anchor = self.caret;
                }
                Reply::REPAINT
            }
            Key::Backspace => self.delete(cx, false),
            Key::Delete => self.delete(cx, true),
            Key::Enter => {
                cx.emit(ActionKind::Submitted);
                Reply::HANDLED
            }
            Key::Char(c) if mods.ctrl => match c.to_ascii_lowercase() {
                'a' => {
                    self.anchor = 0;
                    self.caret = len;
                    Reply::REPAINT
                }
                'c' => {
                    self.copy(cx);
                    Reply::HANDLED
                }
                'x' => {
                    self.copy(cx);
                    if self.caret == self.anchor {
                        Reply::HANDLED
                    } else {
                        self.replace(cx, "")
                    }
                }
                'v' => self.paste(cx),
                _ => Reply::IGNORED,
            },
            _ => Reply::IGNORED,
        }
    }

    /// Recalcule la géométrie si le texte, le curseur ou l'ancre ont
    /// changé, puis le défilement qui garde le curseur visible.
    fn layout(&mut self, cx: &mut PaintCx<'_, '_, '_>, inner: i32) {
        let Some(rev) = cx.texts().rev(self.text) else {
            return;
        };
        let key = Some((rev, self.caret, self.anchor, cx.dir() == Dir::Rtl));
        if self.geometry.key != key {
            let sel = self.selection();
            let ui_rtl = cx.dir() == Dir::Rtl;
            let filled = cx.texts().get(self.text).is_some_and(|b| !b.is_empty());
            let Some(p) = cx.paragraph(self.text, None, 1) else {
                return;
            };
            let g = &mut self.geometry;
            let (main, second) = p.carets(self.caret);
            g.caret = main.x.floor();
            g.second = second.map(|c| c.x.floor()).filter(|&x| x != g.caret);
            g.selection.clear();
            if !sel.is_empty() {
                g.selection
                    .extend(p.selection(sel).iter().map(|h| (h.x0.floor(), h.x1.ceil())));
            }
            g.width = p.width().ceil();
            g.line = p.height().ceil();
            g.rtl = match p.lines().first() {
                Some(l) if filled => l.level % 2 == 1,
                _ => ui_rtl,
            };
            g.key = key;
        }
        let g = &self.geometry;
        let caret_room = inner.saturating_sub(1).max(0);
        self.base = if g.rtl {
            inner.saturating_sub(g.width).max(0)
        } else {
            0
        };
        let max_scroll = g.width.saturating_sub(caret_room).max(0);
        let mut scroll = self.scroll.clamp(0, max_scroll);
        let x = self.base.saturating_add(g.caret);
        if x.saturating_sub(scroll) > caret_room {
            scroll = x.saturating_sub(caret_room);
        }
        if x < scroll {
            scroll = x;
        }
        self.scroll = scroll.clamp(0, max_scroll);
    }
}

impl Widget for TextField {
    fn role(&self) -> Role {
        Role::TextField
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        match *event {
            Event::PointerDown {
                at,
                button: jaspe_ui::Button::Primary,
            } => {
                if let Some(i) = self.index_at(cx, at.x) {
                    self.caret = i;
                    self.anchor = i;
                }
                self.dragging = true;
                Reply::REPAINT
            }
            Event::PointerMove { at } if self.dragging => match self.index_at(cx, at.x) {
                Some(i) if i != self.caret => {
                    self.caret = i;
                    Reply::REPAINT
                }
                _ => Reply::HANDLED,
            },
            Event::PointerUp { .. } | Event::PointerCancel => {
                self.dragging = false;
                Reply::HANDLED
            }
            Event::Key(key, mods) => self.key(cx, key, mods),
            // Frappe : les contrôles sont ignorés (Entrée, Tab ont leur
            // touche) ; les séparateurs de ligne et de paragraphe deviennent
            // une espace.
            Event::Text(c) if !c.is_control() => {
                let c = if breaks_line(c) { ' ' } else { c };
                let mut buf = [0u8; 4];
                let s: &str = c.encode_utf8(&mut buf);
                self.replace(cx, s)
            }
            Event::FocusIn | Event::FocusOut => {
                self.dragging = false;
                Reply::REPAINT
            }
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let s = cx.state();
        let (fill, border) = if s.disabled {
            (Token::Surface, Token::Bordure)
        } else {
            (Token::Champ, look::edge(s.hovered))
        };
        look::control(out, r, fill, border, look::BORDER);
        if self.error && !s.disabled {
            out.push(Item::PanRing {
                rect: r,
                pan: look::CONTROL_PAN,
                width: look::FOCUS,
                color: Token::Danger,
            });
        }
        let inner = Rect::from_ltrb(
            r.x0().saturating_add(PADDING),
            r.y0().saturating_add(i32::from(look::BORDER)),
            r.x1().saturating_sub(PADDING),
            r.y1().saturating_sub(i32::from(look::BORDER)),
        );
        let iw = i32::try_from(inner.width()).unwrap_or(0);
        self.layout(cx, iw);
        let g = &self.geometry;
        let h = i32::try_from(r.height()).unwrap_or(0);
        let top = r.y0().saturating_add(h.saturating_sub(g.line) / 2);
        let x0 = inner
            .x0()
            .saturating_add(self.base)
            .saturating_sub(self.scroll);
        out.push(Item::PushClip(inner));
        let empty = g.width == 0 && cx.texts().get(self.text).is_none_or(<[u8]>::is_empty);
        if s.focused {
            for &(a, b) in &g.selection {
                out.push(Item::Rect {
                    rect: Rect::from_ltrb(
                        x0.saturating_add(a),
                        top,
                        x0.saturating_add(b),
                        top.saturating_add(g.line),
                    ),
                    color: Token::Selection,
                });
            }
        }
        let ink = if s.disabled {
            Token::TexteInactif
        } else {
            Token::Texte
        };
        if empty {
            if let Some(hint) = self.hint {
                // L'indice suit le sens de l'interface, et laisse sa place
                // au curseur.
                let width = Some(Fixed::from_int(iw.saturating_sub(CARET_ROOM).max(0)));
                let x = match cx.dir() {
                    Dir::Ltr => inner.x0().saturating_add(CARET_ROOM),
                    Dir::Rtl => inner.x0(),
                };
                cx.text(out, hint, Point::new(x, top), width, 1, Token::TexteDoux);
            }
        } else {
            cx.text(out, self.text, Point::new(x0, top), None, 1, ink);
        }
        let g = &self.geometry;
        if s.focused && !s.disabled && self.caret == self.anchor {
            for x in core::iter::once(g.caret).chain(g.second) {
                let x = x0.saturating_add(x).min(inner.x1().saturating_sub(1));
                out.push(Item::Rect {
                    rect: Rect::from_ltrb(x, top, x.saturating_add(1), top.saturating_add(g.line)),
                    color: Token::Texte,
                });
            }
        }
        out.push(Item::PopClip);
        if s.focused && !s.disabled && !self.error {
            look::focus_ring(out, r, Token::Focus);
        }
    }

    fn name(&self) -> Option<TextId> {
        Some(self.name)
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.push(self.text);
        out.push(self.name);
        out.extend(self.hint);
    }
}

/// Caractère qu'un champ d'une ligne ne garde pas : contrôles C0 et C1
/// (dont les fins de ligne et les séparateurs de paragraphe de la classe B
/// d'UAX 9 : U+001C à U+001E, U+0085), U+2028 et U+2029. Gardé, il
/// ouvrirait une ligne que le champ ne montre pas (relecture 2, M1).
fn breaks_line(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// Remplace sur place chaque caractère de [`breaks_line`] par une espace
/// (UTF-8 valide en entrée) : linéaire, sans allocation.
fn flatten(buf: &mut Vec<u8>) {
    let (mut r, mut w) = (0, 0);
    while let Some(&lead) = buf.get(r) {
        let len = match lead {
            0..0x80 => 1,
            0xE0..0xF0 => 3,
            0xF0.. => 4,
            _ => 2,
        };
        let c = buf
            .get(r..r.saturating_add(len))
            .and_then(|b| core::str::from_utf8(b).ok())
            .and_then(|s| s.chars().next());
        match c {
            Some(c) if breaks_line(c) => {
                if let Some(b) = buf.get_mut(w) {
                    *b = b' ';
                }
                w = w.saturating_add(1);
            }
            _ => {
                for k in 0..len {
                    let byte = buf.get(r.saturating_add(k)).copied();
                    if let (Some(byte), Some(b)) = (byte, buf.get_mut(w.saturating_add(k))) {
                        *b = byte;
                    }
                }
                w = w.saturating_add(len);
            }
        }
        r = r.saturating_add(len);
    }
    buf.truncate(w);
}

#[cfg(test)]
mod tests {
    use super::{next_cluster, prev_cluster};

    #[test]
    fn clusters_keep_marks_with_their_letter() {
        let s = "ae\u{301}\u{302}z";
        assert_eq!(prev_cluster(s, s.len()), s.len() - 1);
        assert_eq!(prev_cluster(s, s.len() - 1), 1);
        assert_eq!(next_cluster(s, 1), s.len() - 1);
        assert_eq!(next_cluster(s, 0), 1);
        assert_eq!(prev_cluster(s, 0), 0);
        assert_eq!(next_cluster(s, s.len()), s.len());
    }
}
