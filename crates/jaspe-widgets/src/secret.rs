//! Champ masqué d'une ligne, pour une phrase secrète : ce qui est tapé
//! n'entre jamais dans la table des textes de l'interface (ni arbre
//! sémantique, ni presse-papiers, ni journal) ; l'écran n'en montre
//! qu'un point par caractère. Seuls les caractères ASCII imprimables sont
//! pris (ceux d'une phrase WPA), [`MAX_SECRET`] au plus.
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

/// Ce qui remplace chaque caractère à l'écran.
const DOT: &str = "•";

/// Champ masqué.
pub struct SecretField {
    name: TextId,
    hint: Option<TextId>,
    /// Les points montrés, un par caractère.
    dots: TextId,
    secret: Vec<u8>,
}

impl fmt::Debug for SecretField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Jamais le secret, pas même sa longueur.
        f.debug_struct("SecretField").finish_non_exhaustive()
    }
}

/// Met à zéro puis vide.
fn wipe(bytes: &mut Vec<u8>) {
    for b in bytes.iter_mut() {
        // `black_box` empêche le compilateur d'ôter l'écriture comme
        // inutile.
        *b = core::hint::black_box(0);
    }
    bytes.clear();
}

impl Drop for SecretField {
    fn drop(&mut self) {
        wipe(&mut self.secret);
    }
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
        let dots = ui.add_text(b"", TextStyle::user(font::CORPS), 1)?;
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
            secret: Vec::with_capacity(MAX_SECRET),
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
            let mut out = Vec::with_capacity(MAX_SECRET);
            out.extend_from_slice(&field.secret);
            wipe(&mut field.secret);
            texts.set(field.dots, b"");
            (Reply::RELAYOUT, out)
        })
        .ok()
    }

    /// Les points qui montrent le secret.
    fn show(&self, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let n = self.secret.len();
        if let Some(bytes) = cx.text_bytes(self.dots) {
            bytes.clear();
            for _ in 0..n {
                bytes.extend_from_slice(DOT.as_bytes());
            }
        }
        cx.text_changed(self.dots);
        cx.emit(ActionKind::Changed);
        Reply::REPAINT
    }

    fn key(&mut self, cx: &mut EventCx<'_, '_, '_>, key: Key, ctrl: bool) -> Reply {
        match key {
            Key::Backspace if ctrl => {
                wipe(&mut self.secret);
                self.show(cx)
            }
            Key::Backspace => {
                if let Some(last) = self.secret.last_mut() {
                    *last = 0;
                }
                self.secret.pop();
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
            Event::Text(c) if (' '..='~').contains(&c) => {
                if self.secret.len() >= MAX_SECRET {
                    return Reply::HANDLED;
                }
                // Caractère ASCII : un octet.
                self.secret.push(u8::try_from(u32::from(c)).unwrap_or(b' '));
                self.show(cx)
            }
            Event::Text(_) => Reply::HANDLED,
            Event::FocusIn | Event::FocusOut => Reply::REPAINT,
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
