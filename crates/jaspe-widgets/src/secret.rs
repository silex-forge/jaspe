//! Champ masqué d'une ligne, pour une phrase secrète : ce qui est tapé
//! n'entre jamais dans la table des textes de l'interface (ni arbre
//! sémantique, ni presse-papiers, ni journal) ; l'écran n'en montre
//! qu'un point par caractère. Seuls les caractères ASCII imprimables sont
//! pris (ceux d'une phrase WPA), [`MAX_SECRET`] au plus ; une autre
//! [`Alphabet`] ouvre la phrase de déverrouillage (tout caractère
//! imprimable, accents compris) et la clé de secours (chiffres
//! hexadécimaux, tirets, espaces).
//!
//! [`SecretField::reveal`] montre les caractères à la place des points, à
//! la demande de l'utilisateur ; chaque réécriture du texte met d'abord à
//! zéro les octets qu'il portait. **Montré, un champ l'est tant qu'il a le
//! clavier, pas au-delà** : sans lui il ne se montre pas, il se remasque dès
//! qu'il le perd, quand on le vide ou prend ce qu'il porte, et par
//! [`SecretField::mask_all`] quand toute la fenêtre est interrompue
//! (verrouillage, fermeture, clavier parti ailleurs). Un champ neuf est
//! masqué.
//!
//! Retour arrière efface le dernier caractère, Ctrl+Retour arrière tout ;
//! Entrée émet [`ActionKind::Submitted`]. Ni copie, ni coupe, ni collage.
//! [`SecretField::take`] rend le secret et l'efface du champ ; le tampon
//! est mis à zéro avant d'être rendu à l'allocateur.

use alloc::vec::Vec;
use core::fmt;

use jaspe_geom::{Fixed, Point, Rect};
use jaspe_theme::{Token, font, height};
use jaspe_ui::{
    ActionKind, Content, Dim, DisplayList, Event, EventCx, Item, Key, Kind, PaintCx, Reply, Role,
    Style, TextId, TextStyle, Ui, UiError, Widget, WidgetId,
};

use crate::field::{MIN_WIDTH, PADDING};
use crate::look;

/// Octets gardés au plus (une phrase WPA en a 63, une clé brute 64).
pub const MAX_SECRET: usize = 64;
/// Octets d'une phrase de déverrouillage, au plus.
pub const MAX_PHRASE: usize = 128;
/// Octets d'une clé de secours tapée (64 chiffres et 15 tirets), au plus.
pub const MAX_RECOVERY: usize = 79;

/// Ce qu'un champ accepte de taper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alphabet {
    /// ASCII imprimable, [`MAX_SECRET`] octets (une phrase WPA).
    Ascii,
    /// Tout caractère qui n'est pas de contrôle, [`MAX_PHRASE`] octets.
    Phrase,
    /// Chiffres hexadécimaux, `-` et espace, [`MAX_RECOVERY`] octets.
    Recovery,
}

impl Alphabet {
    fn accepts(self, c: char) -> bool {
        match self {
            Self::Ascii => matches!(c, ' '..='~'),
            Self::Phrase => !c.is_control(),
            Self::Recovery => c.is_ascii_hexdigit() || c == '-' || c == ' ',
        }
    }

    const fn max(self) -> usize {
        match self {
            Self::Ascii => MAX_SECRET,
            Self::Phrase => MAX_PHRASE,
            Self::Recovery => MAX_RECOVERY,
        }
    }
}

/// Ce qui remplace chaque caractère à l'écran.
const DOT: &str = "•";

/// Champ masqué.
pub struct SecretField {
    name: TextId,
    hint: Option<TextId>,
    /// Les points montrés, un par caractère.
    dots: TextId,
    secret: Buffer,
    alphabet: Alphabet,
    revealed: bool,
}

impl fmt::Debug for SecretField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Jamais le secret, pas même sa longueur.
        f.debug_struct("SecretField").finish_non_exhaustive()
    }
}

/// Les effacements de secrets de Jaspe passent tous par `jaspe-wipe` : une
/// seule fonction écrit en volatile, que le compilateur ne retire pas.
pub use jaspe_wipe::{wipe, zero};

/// Efface un texte de la table de l'interface : ses octets sont remplacés
/// par des zéros sur place avant qu'il soit vidé.
pub fn scrub(texts: &mut jaspe_ui::TextStore<'_, '_>, id: TextId) {
    texts.scrub(id);
}

/// Le tampon de la saisie : inline, de taille fixe et bornée
/// ([`MAX_PHRASE`] octets au plus), jamais réalloué — donc jamais copié —
/// tant qu'on tape ; mis à zéro en entier quand on le vide et quand il
/// tombe.
struct Buffer {
    bytes: [u8; MAX_PHRASE],
    len: usize,
}

impl Buffer {
    const fn new() -> Self {
        Self {
            bytes: [0; MAX_PHRASE],
            len: 0,
        }
    }

    fn as_slice(&self) -> &[u8] {
        self.bytes.get(..self.len).unwrap_or(&[])
    }

    const fn len(&self) -> usize {
        self.len
    }

    const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Ajoute `more` ; `false` (rien n'est ajouté) au-delà de `max`.
    fn push(&mut self, more: &[u8], max: usize) -> bool {
        let end = self.len.saturating_add(more.len());
        if end > max.min(MAX_PHRASE) {
            return false;
        }
        if let Some(room) = self.bytes.get_mut(self.len..end) {
            room.copy_from_slice(more);
        }
        self.len = end;
        true
    }

    /// Retire le dernier caractère entier.
    fn pop_char(&mut self) {
        while self.len > 0 {
            self.len = self.len.saturating_sub(1);
            let first = self.bytes.get(self.len).is_none_or(|b| (*b & 0xC0) != 0x80);
            if let Some(b) = self.bytes.get_mut(self.len) {
                zero(core::slice::from_mut(b));
            }
            if first {
                break;
            }
        }
    }

    fn clear(&mut self) {
        zero(&mut self.bytes);
        self.len = 0;
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Caractères d'un texte UTF-8 : les octets qui n'en sont pas la suite.
fn chars_in(bytes: &[u8]) -> usize {
    bytes.iter().filter(|b| (**b & 0xC0) != 0x80).count()
}

impl SecretField {
    /// Ajoute un champ vide à la fin de `parent`, nommé `name` (arbre
    /// sémantique), avec l'indice `hint` quand il est vide.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        name: &str,
        hint: &str,
    ) -> Result<WidgetId, UiError> {
        Self::with(ui, parent, name, hint, Alphabet::Ascii)
    }

    /// Un champ qui accepte l'[`Alphabet`] donnée.
    ///
    /// # Errors
    /// [`UiError`] si l'interface est pleine.
    pub fn with(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        name: &str,
        hint: &str,
        alphabet: Alphabet,
    ) -> Result<WidgetId, UiError> {
        let dots = ui.add_text(b"", TextStyle::user(font::CORPS), 1)?;
        // Réservé d'un coup, jamais réalloué : trois octets par puce au plus,
        // la saisie elle-même au plus `max` octets.
        ui.texts_mut()
            .reserve(dots, alphabet.max().saturating_mul(DOT.len()));
        let name = match ui.add_text(name.as_bytes(), TextStyle::label(font::CORPS), 1) {
            Ok(t) => t,
            Err(e) => {
                ui.texts_mut().remove(dots);
                return Err(e);
            }
        };
        let hint = if hint.is_empty() {
            None
        } else {
            match ui.add_text(hint.as_bytes(), TextStyle::label(font::CORPS), 1) {
                Ok(t) => Some(t),
                Err(e) => {
                    ui.texts_mut().remove(dots);
                    ui.texts_mut().remove(name);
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
        let field = Self {
            name,
            hint,
            dots,
            secret: Buffer::new(),
            alphabet,
            revealed: false,
        };
        ui.add(parent, style, field).inspect_err(|_| {
            ui.texts_mut().remove(dots);
            ui.texts_mut().remove(name);
            if let Some(t) = hint {
                ui.texts_mut().remove(t);
            }
        })
    }

    /// Nombre de caractères tapés.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.secret.len()
    }

    /// Rien de tapé ?
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.secret.is_empty()
    }

    /// Rend le secret du champ `id` et vide le champ. `None` si `id`
    /// n'est pas un champ masqué.
    pub fn take(ui: &mut Ui<'_, '_>, id: WidgetId) -> Option<Vec<u8>> {
        ui.update::<Self, _>(id, |field, texts| {
            let mut out = Vec::with_capacity(field.alphabet.max());
            out.extend_from_slice(field.secret.as_slice());
            field.secret.clear();
            field.revealed = false;
            scrub(texts, field.dots);
            (Reply::RELAYOUT, out)
        })
        .ok()
    }

    /// Montre (ou recache) les caractères tapés. Un champ sans le clavier
    /// reste masqué.
    pub fn reveal(ui: &mut Ui<'_, '_>, id: WidgetId, shown: bool) {
        let shown = shown && ui.focused() == Some(id);
        let _ = ui.update::<Self, _>(id, |field, texts| {
            field.revealed = shown;
            scrub(texts, field.dots);
            let mut text = Vec::with_capacity(field.secret.len().saturating_mul(3).max(1));
            field.render(&mut text);
            texts.set(field.dots, &text);
            wipe(&mut text);
            (Reply::RELAYOUT, ())
        });
    }

    /// Les caractères sont-ils montrés ?
    #[must_use]
    pub const fn is_revealed(&self) -> bool {
        self.revealed
    }

    /// Les champs masqués de l'interface, si profonds soient-ils.
    #[must_use]
    pub fn all(ui: &Ui<'_, '_>) -> Vec<WidgetId> {
        let mut found = Vec::new();
        let mut left = alloc::vec![ui.root()];
        while let Some(id) = left.pop() {
            if ui.get::<Self>(id).is_some() {
                found.push(id);
            }
            left.extend(ui.children(id));
        }
        found
    }

    /// Un champ de l'interface est-il montré ? Seul celui qui a le clavier
    /// peut l'être ; un champ devenu inactif ne l'a déjà plus, même si
    /// l'interface ne le lui dit qu'à l'image suivante.
    #[must_use]
    pub fn any_revealed(ui: &Ui<'_, '_>) -> bool {
        ui.focused()
            .and_then(|id| ui.get::<Self>(id))
            .is_some_and(Self::is_revealed)
    }

    /// Remasque tout champ montré de l'interface.
    pub fn mask_all(ui: &mut Ui<'_, '_>) {
        for id in Self::all(ui) {
            if ui.get::<Self>(id).is_some_and(Self::is_revealed) {
                Self::reveal(ui, id, false);
            }
        }
    }

    /// Le texte que le champ donne au rendu : des puces tant qu'il est
    /// masqué, la saisie elle-même une fois montrée. Rien d'autre du
    /// secret n'entre dans le magasin de textes. Un emprunt du magasin :
    /// aucune copie qui échapperait à l'effacement.
    #[must_use]
    pub fn displayed<'u>(ui: &'u Ui<'_, '_>, id: WidgetId) -> Option<&'u [u8]> {
        let dots = ui.get::<Self>(id)?.dots;
        ui.texts().get(dots)
    }

    /// Mises en forme que le magasin de textes garde de ce que le champ
    /// montre (zéro une fois le champ masqué ou pris : elles portent l'ordre
    /// des glyphes d'une saisie montrée).
    #[must_use]
    pub fn shapes_kept(ui: &Ui<'_, '_>, id: WidgetId) -> usize {
        ui.get::<Self>(id)
            .map_or(0, |f| ui.texts().kept_shapes(f.dots))
    }

    /// Deux champs portent-ils la même saisie ? Rien n'est copié ni pris.
    #[must_use]
    pub fn same(ui: &Ui<'_, '_>, a: WidgetId, b: WidgetId) -> bool {
        match (ui.get::<Self>(a), ui.get::<Self>(b)) {
            (Some(a), Some(b)) => a.secret.as_slice() == b.secret.as_slice(),
            _ => false,
        }
    }

    /// Les caractères tapés (pas les octets).
    #[must_use]
    pub fn chars(&self) -> usize {
        chars_in(self.secret.as_slice())
    }

    /// Le texte à l'écran : points, ou les caractères eux-mêmes.
    fn render(&self, out: &mut Vec<u8>) {
        if self.revealed {
            out.extend_from_slice(self.secret.as_slice());
        } else {
            for _ in 0..chars_in(self.secret.as_slice()) {
                out.extend_from_slice(DOT.as_bytes());
            }
        }
    }

    /// Les points qui montrent le secret, après une frappe.
    fn show(&mut self, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        // Vidé, il se remasque : ce qui suit est une autre saisie.
        if self.secret.is_empty() && core::mem::take(&mut self.revealed) {
            cx.scrub_text(self.dots);
        }
        self.rewrite(cx);
        cx.emit(ActionKind::Changed);
        Reply::REPAINT
    }

    /// Récrit ce que l'écran montre.
    fn rewrite(&self, cx: &mut EventCx<'_, '_, '_>) {
        let mut text = Vec::with_capacity(self.secret.len().saturating_mul(3).max(1));
        self.render(&mut text);
        if let Some(bytes) = cx.text_bytes(self.dots) {
            zero(bytes);
            bytes.clear();
            bytes.extend_from_slice(&text);
        }
        wipe(&mut text);
        cx.text_changed(self.dots);
    }

    fn key(&mut self, cx: &mut EventCx<'_, '_, '_>, key: Key, ctrl: bool) -> Reply {
        match key {
            Key::Backspace if ctrl => {
                self.secret.clear();
                self.show(cx)
            }
            Key::Backspace => {
                self.secret.pop_char();
                self.show(cx)
            }
            Key::Enter => {
                cx.emit(ActionKind::Submitted);
                Reply::HANDLED
            }
            _ => Reply::IGNORED,
        }
    }
}

impl Widget for SecretField {
    fn role(&self) -> Role {
        Role::TextField
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        match *event {
            Event::Key(key, mods) if !mods.alt && !mods.logo => self.key(cx, key, mods.ctrl),
            Event::Text(c) if self.alphabet.accepts(c) => {
                let mut utf8 = [0u8; 4];
                let bytes = c.encode_utf8(&mut utf8).as_bytes();
                // Au-delà de la taille : refusé, sans rien déplacer.
                let taken = self.secret.push(bytes, self.alphabet.max());
                zero(&mut utf8);
                if taken { self.show(cx) } else { Reply::HANDLED }
            }
            Event::Text(_) => Reply::HANDLED,
            Event::FocusIn => Reply::REPAINT,
            Event::FocusOut => {
                if core::mem::take(&mut self.revealed) {
                    // L'ordre des glyphes montrés part avec eux.
                    cx.scrub_text(self.dots);
                    self.rewrite(cx);
                }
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
            (Token::Champ, Token::BordureForte)
        };
        look::control(out, r, fill, border, look::BORDER);
        if s.focus_visible || s.focused {
            out.push(Item::PanRing {
                rect: r,
                pan: look::CONTROL_PAN,
                width: look::FOCUS,
                color: Token::Focus,
            });
        }
        let inner = Rect::from_ltrb(
            r.x0().saturating_add(PADDING),
            r.y0().saturating_add(i32::from(look::BORDER)),
            r.x1().saturating_sub(PADDING),
            r.y1().saturating_sub(i32::from(look::BORDER)),
        );
        let iw = i32::try_from(inner.width()).unwrap_or(0);
        let line = cx
            .paragraph(self.dots, None, 1)
            .map_or(0, |p| p.height().ceil());
        let width = cx
            .paragraph(self.dots, None, 1)
            .map_or(0, |p| p.width().ceil());
        let h = i32::try_from(r.height()).unwrap_or(0);
        let line = if line == 0 { 20 } else { line };
        let top = r.y0().saturating_add(h.saturating_sub(line) / 2);
        // Le bout des points reste visible : ce qui dépasse sort à gauche.
        let x0 = inner
            .x0()
            .saturating_sub(width.saturating_sub(iw.saturating_sub(1)).max(0));
        out.push(Item::PushClip(inner));
        let ink = if s.disabled {
            Token::TexteInactif
        } else {
            Token::Texte
        };
        if self.secret.is_empty() {
            if let Some(hint) = self.hint {
                cx.text(
                    out,
                    hint,
                    Point::new(inner.x0(), top),
                    Some(Fixed::from_int(iw)),
                    1,
                    Token::TexteDoux,
                );
            }
        } else {
            cx.text(out, self.dots, Point::new(x0, top), None, 1, ink);
        }
        if s.focused && !s.disabled {
            let x = x0.saturating_add(width).min(inner.x1().saturating_sub(1));
            out.push(Item::Rect {
                rect: Rect::from_ltrb(x, top, x.saturating_add(1), top.saturating_add(line)),
                color: Token::Texte,
            });
        }
        out.push(Item::PopClip);
    }

    fn name(&self) -> Option<TextId> {
        Some(self.name)
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.push(self.name);
        out.push(self.dots);
        if let Some(t) = self.hint {
            out.push(t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buffer_is_fixed_bounded_and_never_moves() {
        let mut b = Buffer::new();
        let at = b.bytes.as_ptr();
        // Rempli à ras, un octet de plus est refusé, rien ne bouge.
        assert!(b.push(&[b'a'; MAX_PHRASE], MAX_PHRASE));
        assert!(!b.push(b"b", MAX_PHRASE));
        assert_eq!(b.len(), MAX_PHRASE);
        assert_eq!(b.bytes.as_ptr(), at, "aucune réallocation, aucune copie");
        // La borne d'un alphabet plus étroit tient aussi.
        b.clear();
        assert!(b.push(&[b'a'; MAX_SECRET], MAX_SECRET));
        assert!(!b.push(b"b", MAX_SECRET));
    }

    #[test]
    fn clearing_and_dropping_zero_the_whole_buffer() {
        let mut b = Buffer::new();
        assert!(b.push("pierre à feu".as_bytes(), MAX_PHRASE));
        assert!(b.bytes.starts_with(b"pierre"));
        b.pop_char();
        assert!(
            b.bytes.iter().skip(b.len()).all(|x| *x == 0),
            "le retiré est écrasé"
        );
        b.clear();
        assert!(b.bytes.iter().all(|x| *x == 0), "tout le tampon est à zéro");
        assert!(b.is_empty());
    }

    #[test]
    fn a_letter_is_removed_whole() {
        let mut b = Buffer::new();
        assert!(b.push("aé€".as_bytes(), MAX_PHRASE));
        b.pop_char();
        assert_eq!(b.as_slice(), "aé".as_bytes());
        b.pop_char();
        b.pop_char();
        assert!(b.is_empty());
        b.pop_char();
        assert!(b.is_empty());
    }
}
