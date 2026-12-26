//! Widgets « système seulement » (charte 13.3) : la barre de titre d'une
//! fenêtre et ce que porte le panneau (bouton d'une application, texte
//! d'état, bouton d'arrêt). Ils vivent dans
//! le compositeur, pas dans la boîte à outils des applications : une
//! application ne peut ni les obtenir ni les imiter (sa « fausse barre »
//! resterait sous la vraie).
//!
//! La barre de titre ne reçoit aucune entrée : le poste ([`crate::Seat`])
//! décide de tout et lui dit son état.

use alloc::vec::Vec;

use jaspe_geom::{Fixed, Point, Rect, Work};
use jaspe_icons::{IconId, IconSize};
use jaspe_theme::{Token, font, height};
use jaspe_ui::{
    ActionKind, Content, Dim, Dir, DisplayList, Event, EventCx, Item, Kind, PaintCx, Reply, Role,
    Style, TextId, TextStyle, Ui, UiError, Widget, WidgetId,
};
use jaspe_widgets::look;

use crate::seat::Chrome;
use crate::stack::{FrameButton, button_slot};

/// Octets gardés au plus d'un nom d'application ou d'un titre.
pub const MAX_TITLE_BYTES: usize = 256;

/// Marge du début de la barre de titre (px).
const START: i32 = 10;
/// Écart entre les éléments de la barre (px).
const GAP: i32 = 8;
/// Icône de l'application dans la barre de titre (px).
const APP_ICON: i32 = 24;
/// Hauteur du filet entre le nom et le titre (px).
const RULE: i32 = 16;
/// Place en deçà de laquelle le titre du document n'est plus montré (px).
const MIN_TITLE: i32 = 24;
/// Icône d'un bouton (px).
const GLYPH: i32 = 16;
/// Côté du bouton d'une application dans le panneau (px).
pub const PANEL_BUTTON: i32 = 40;
/// Icône d'une application dans le panneau (px).
const PANEL_ICON: i32 = 32;
/// Icône du bouton d'arrêt.
const POWER_ICON: i32 = 24;
/// Marque d'une application ouverte : largeur, hauteur ; au premier plan :
/// hauteur (px), charte 6.2.
const MARK: (i32, i32, i32) = (3, 8, 24);

fn px(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

/// `s` coupé à `max` octets sur un caractère.
pub(crate) fn clip(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    s.get(..end).unwrap_or("")
}

/// Texte d'une ligne, mesuré tout de suite.
fn line(ui: &mut Ui<'_, '_>, s: &str, ty: font::Type, work: &mut Work) -> Result<TextId, UiError> {
    let t = ui.add_text(clip(s, MAX_TITLE_BYTES).as_bytes(), TextStyle::label(ty), 1)?;
    if ui.texts_mut().measure_natural(t, work).is_none() {
        ui.texts_mut().remove(t);
        return Err(UiError::Exhausted);
    }
    Ok(t)
}

/// Barre de titre d'une fenêtre (charte 6.1) : icône de 24 px et nom
/// vérifié de l'application en `corps_fort`, un filet, le titre du document
/// en `texte_doux`, puis réduire, agrandir et fermer. Le fond `systeme`,
/// le contour et l'arête de la fenêtre active sont peints par le
/// compositeur, qui connaît la forme à pans de la fenêtre.
#[derive(Debug)]
pub struct TitleBar {
    name: TextId,
    title: TextId,
    /// Le « ? » du bouton d'aide.
    question: TextId,
    has_title: bool,
    icon: Option<IconId>,
    chrome: Chrome,
}

impl TitleBar {
    /// Ajoute la barre de titre à la fin de `parent` : pleine largeur,
    /// 36 px de haut.
    ///
    /// # Errors
    /// Celles de [`Ui::add`] et de [`Ui::add_text`] ;
    /// [`UiError::Exhausted`] si la mesure dépasse `work`.
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        name: &str,
        title: &str,
        icon: Option<IconId>,
        work: &mut Work,
    ) -> Result<WidgetId, UiError> {
        let name = line(ui, name, font::CORPS_FORT, work)?;
        let text = match line(ui, title, font::CORPS, work) {
            Ok(t) => t,
            Err(e) => {
                ui.texts_mut().remove(name);
                return Err(e);
            }
        };
        let question = match line(ui, "?", font::CORPS_FORT, work) {
            Ok(t) => t,
            Err(e) => {
                ui.texts_mut().remove(name);
                ui.texts_mut().remove(text);
                return Err(e);
            }
        };
        let h = Fixed::from_int(px(height::BARRE_TITRE));
        let style = Style {
            width: Dim::Fill(1),
            height: Dim::Px(h),
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: Fixed::ZERO,
                height: h,
            }))
        };
        let bar = Self {
            name,
            title: text,
            question,
            has_title: !title.is_empty(),
            icon,
            chrome: Chrome::default(),
        };
        ui.add(parent, style, bar).inspect_err(|_| {
            for t in [name, text, question] {
                ui.texts_mut().remove(t);
            }
        })
    }

    /// Remplace le titre du document de la barre `id`.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`] si `id` n'est pas une barre de titre ;
    /// [`UiError::Exhausted`] si la mesure dépasse `work`.
    pub fn set_title(
        ui: &mut Ui<'_, '_>,
        id: WidgetId,
        title: &str,
        work: &mut Work,
    ) -> Result<(), UiError> {
        let text = ui.get::<Self>(id).ok_or(UiError::UnknownWidget)?.title;
        ui.set_text(id, text, clip(title, MAX_TITLE_BYTES).as_bytes())?;
        let measured = ui.texts_mut().measure_natural(text, work).is_some();
        ui.update::<Self, _>(id, |bar, _| {
            bar.has_title = !title.is_empty();
            (jaspe_ui::Reply::REPAINT, ())
        })?;
        if measured {
            Ok(())
        } else {
            Err(UiError::Exhausted)
        }
    }

    /// État que la barre montre.
    #[must_use]
    pub const fn chrome(&self) -> Chrome {
        self.chrome
    }

    /// Change l'état montré (l'appelant redessine : [`Ui::update`]).
    pub const fn set_chrome(&mut self, chrome: Chrome) {
        self.chrome = chrome;
    }

    /// Le fond du bouton `button`, s'il réagit : son rectangle et l'encre
    /// de ce qu'il porte.
    fn plate(
        &self,
        cx: &PaintCx<'_, '_, '_>,
        out: &mut DisplayList,
        button: FrameButton,
    ) -> (Rect, Token) {
        let r = button_slot(cx.rect(), cx.dir(), button);
        let c = self.chrome;
        let lit = c.hover == Some(button) || c.pressed == Some(button);
        let close = button == FrameButton::Close;
        if lit {
            let color = match (close, c.pressed == Some(button)) {
                (true, _) => Token::Danger,
                (false, true) => Token::Bordure,
                (false, false) => Token::Survol,
            };
            out.push(Item::Rect { rect: r, color });
            if close && c.pressed == Some(button) {
                out.push(Item::PanRing {
                    rect: r,
                    pan: 0,
                    width: look::FOCUS,
                    color: Token::SurDanger,
                });
            }
        }
        let ink = if lit && close {
            Token::SurDanger
        } else if c.active {
            Token::Texte
        } else {
            Token::TexteDoux
        };
        (r, ink)
    }

    /// Le « ? » : un caractère, l'atlas n'a pas d'icône d'aide.
    fn help(&self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let (r, ink) = self.plate(cx, out, FrameButton::Help);
        let w = cx.texts().natural(self.question).map_or(0, |n| n.0.ceil());
        let x0 = r.x0().saturating_add(px(r.width()).saturating_sub(w) / 2);
        let at = Rect::from_ltrb(x0, r.y0(), x0.saturating_add(w), r.y1());
        look::line_text(cx, out, self.question, at, false, ink);
    }

    fn button(
        &self,
        cx: &PaintCx<'_, '_, '_>,
        out: &mut DisplayList,
        button: FrameButton,
        name: &str,
    ) {
        let (r, ink) = self.plate(cx, out, button);
        if let Some(icon) = cx.icon(name) {
            out.push(Item::Icon {
                origin: Point::new(
                    r.x0()
                        .saturating_add(px(r.width()).saturating_sub(GLYPH) / 2),
                    r.y0()
                        .saturating_add(px(r.height()).saturating_sub(GLYPH) / 2),
                ),
                icon,
                size: IconSize::S16,
                line: Some(ink),
            });
        }
    }
}

impl Widget for TitleBar {
    fn role(&self) -> Role {
        Role::Group
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let rtl = cx.dir() == Dir::Rtl;
        // Filet sous la barre, dans le contour de la fenêtre.
        out.push(Item::Rect {
            rect: Rect::from_ltrb(
                r.x0().saturating_add(1),
                r.y1().saturating_sub(1),
                r.x1().saturating_sub(1),
                r.y1(),
            ),
            color: Token::Bordure,
        });
        if self.chrome.help {
            self.help(cx, out);
        }
        if !self.chrome.fixed {
            self.button(cx, out, FrameButton::Minimize, "minus");
            // Agrandie, le même bouton rend sa taille : deux carrés.
            let size = if self.chrome.maximized {
                "copy"
            } else {
                "full-screen"
            };
            self.button(cx, out, FrameButton::Maximize, size);
        }
        self.button(cx, out, FrameButton::Close, "close-small");
        // La place du texte : de la marge du début au premier bouton.
        let first = button_slot(
            r,
            cx.dir(),
            if self.chrome.fixed {
                FrameButton::Close
            } else if self.chrome.help {
                FrameButton::Help
            } else {
                FrameButton::Minimize
            },
        );
        // `at(d, w)` : tranche large de `w` à `d` px du début de la barre.
        let at = |d: i32, w: i32| -> (i32, i32) {
            if rtl {
                let x1 = r.x1().saturating_sub(d);
                (x1.saturating_sub(w), x1)
            } else {
                let x0 = r.x0().saturating_add(d);
                (x0, x0.saturating_add(w))
            }
        };
        let room = if rtl {
            r.x1().saturating_sub(first.x1())
        } else {
            first.x0().saturating_sub(r.x0())
        }
        .saturating_sub(GAP);
        let mut d = START;
        if let Some(icon) = self.icon {
            let (x0, _) = at(d, APP_ICON);
            out.push(Item::Icon {
                origin: Point::new(
                    x0,
                    r.y0()
                        .saturating_add(px(r.height()).saturating_sub(APP_ICON) / 2),
                ),
                icon,
                size: IconSize::S24,
                line: None,
            });
            d = d.saturating_add(APP_ICON).saturating_add(GAP);
        }
        let ink = if self.chrome.active {
            Token::Texte
        } else {
            Token::TexteDoux
        };
        let natural = |cx: &mut PaintCx<'_, '_, '_>, t: TextId| {
            cx.texts().natural(t).map_or(0, |(w, _)| w.ceil())
        };
        // Le nom : entier s'il tient, jamais sous 96 px tant qu'il reste de
        // la place (le titre cède d'abord).
        let name_w = natural(cx, self.name).min(room.saturating_sub(d)).max(0);
        if name_w > 0 {
            let (x0, x1) = at(d, name_w);
            look::line_text(
                cx,
                out,
                self.name,
                Rect::from_ltrb(x0, r.y0(), x1, r.y1()),
                false,
                ink,
            );
        }
        d = d.saturating_add(name_w).saturating_add(GAP);
        let left = room.saturating_sub(d).saturating_sub(GAP).saturating_sub(1);
        if self.has_title && left >= MIN_TITLE {
            let (x0, x1) = at(d, 1);
            let y = r
                .y0()
                .saturating_add(px(r.height()).saturating_sub(RULE) / 2);
            out.push(Item::Rect {
                rect: Rect::from_ltrb(x0, y, x1, y.saturating_add(RULE)),
                color: Token::Bordure,
            });
            let title_w = natural(cx, self.title).min(left);
            let (x0, x1) = at(d.saturating_add(1).saturating_add(GAP), title_w);
            look::line_text(
                cx,
                out,
                self.title,
                Rect::from_ltrb(x0, r.y0(), x1, r.y1()),
                false,
                Token::TexteDoux,
            );
        }
    }

    fn name(&self) -> Option<TextId> {
        Some(self.name)
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.push(self.name);
        out.push(self.title);
        out.push(self.question);
    }
}

/// Bouton d'une application ouverte dans le panneau (charte 6.2) : son
/// icône de 32 px (ou l'initiale de son nom), et côté début la marque
/// d'une application ouverte — 3 × 8 px en `texte_doux`, 3 × 24 px en
/// `encre` pour celle au premier plan.
#[derive(Debug)]
pub struct PanelApp {
    name: TextId,
    initial: TextId,
    icon: Option<IconId>,
    front: bool,
}

impl PanelApp {
    /// Ajoute le bouton de l'application `name` à la fin de `parent` :
    /// toute la largeur du panneau, 40 px de haut.
    ///
    /// # Errors
    /// Celles de [`Ui::add`] et de [`Ui::add_text`] ;
    /// [`UiError::Exhausted`] si la mesure dépasse `work`.
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        name: &str,
        icon: Option<IconId>,
        work: &mut Work,
    ) -> Result<WidgetId, UiError> {
        let label = line(ui, name, font::CORPS, work)?;
        let first = name.chars().next().map_or(0, char::len_utf8);
        let initial = match line(ui, name.get(..first).unwrap_or(""), font::TITRE, work) {
            Ok(t) => t,
            Err(e) => {
                ui.texts_mut().remove(label);
                return Err(e);
            }
        };
        let h = Fixed::from_int(PANEL_BUTTON);
        let style = Style {
            width: Dim::Fill(1),
            height: Dim::Px(h),
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: Fixed::ZERO,
                height: h,
            }))
        };
        let app = Self {
            name: label,
            initial,
            icon,
            front: false,
        };
        ui.add(parent, style, app).inspect_err(|_| {
            ui.texts_mut().remove(label);
            ui.texts_mut().remove(initial);
        })
    }

    /// Sa fenêtre a le clavier ?
    #[must_use]
    pub const fn front(&self) -> bool {
        self.front
    }

    /// Dit au bouton si sa fenêtre a le clavier (l'appelant redessine :
    /// [`Ui::update`]).
    pub const fn set_front(&mut self, front: bool) {
        self.front = front;
    }

    /// Le carré de 40 px du bouton, centré dans la largeur du panneau.
    #[must_use]
    pub fn well(rect: Rect) -> Rect {
        let x = rect
            .x0()
            .saturating_add(px(rect.width()).saturating_sub(PANEL_BUTTON) / 2);
        Rect::from_ltrb(x, rect.y0(), x.saturating_add(PANEL_BUTTON), rect.y1())
    }
}

impl Widget for PanelApp {
    fn role(&self) -> Role {
        Role::Button
    }

    fn interactive(&self) -> bool {
        true
    }

    fn checked(&self) -> Option<bool> {
        Some(self.front)
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        match *event {
            Event::PointerUp { inside: true, .. } => {
                cx.emit(ActionKind::Activated);
                Reply::HANDLED
            }
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let well = Self::well(r);
        if cx.state().hovered {
            out.push(Item::Rect {
                rect: well,
                color: Token::Survol,
            });
        }
        let (w, h) = if self.front {
            (MARK.0, MARK.2)
        } else {
            (MARK.0, MARK.1)
        };
        let y = r.y0().saturating_add(px(r.height()).saturating_sub(h) / 2);
        let x = match cx.dir() {
            Dir::Ltr => r.x0(),
            Dir::Rtl => r.x1().saturating_sub(w),
        };
        out.push(Item::Rect {
            rect: Rect::from_ltrb(x, y, x.saturating_add(w), y.saturating_add(h)),
            color: if self.front {
                Token::Encre
            } else {
                Token::TexteDoux
            },
        });
        match self.icon {
            Some(icon) => {
                let pad = PANEL_BUTTON.saturating_sub(PANEL_ICON) / 2;
                out.push(Item::Icon {
                    origin: Point::new(
                        well.x0().saturating_add(pad),
                        well.y0().saturating_add(pad),
                    ),
                    icon,
                    size: IconSize::S32,
                    line: None,
                });
            }
            None => {
                let (tw, th) = cx
                    .texts()
                    .natural(self.initial)
                    .map_or((0, 0), |(w, h)| (w.ceil(), h.ceil()));
                let at = Point::new(
                    well.x0()
                        .saturating_add(PANEL_BUTTON.saturating_sub(tw) / 2),
                    well.y0()
                        .saturating_add(PANEL_BUTTON.saturating_sub(th) / 2),
                );
                cx.text(
                    out,
                    self.initial,
                    at,
                    Some(Fixed::from_int(tw.max(0))),
                    1,
                    Token::TexteDoux,
                );
            }
        }
    }

    fn name(&self) -> Option<TextId> {
        Some(self.name)
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.push(self.name);
        out.push(self.initial);
    }
}

/// Texte du panneau (charte 6.2) : une ou deux lignes courtes, chacune
/// centrée dans la largeur du rail — l'heure, l'état d'un périphérique.
#[derive(Debug)]
pub struct PanelText {
    lines: Vec<TextId>,
    line_height: i32,
    color: Token,
    /// En négatif : le texte dans la couleur du fond, sur un aplat plein.
    inverted: bool,
}

impl PanelText {
    /// Met le bloc en négatif, ou le remet à l'endroit.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`].
    pub fn set_inverted(ui: &mut Ui<'_, '_>, id: WidgetId, on: bool) -> Result<(), UiError> {
        if ui.get::<Self>(id).map(|t| t.inverted) == Some(on) {
            return Ok(());
        }
        ui.update::<Self, _>(id, |t, _| {
            t.inverted = on;
            (Reply::REPAINT, ())
        })
    }

    /// Ajoute les lignes `lines`, de marche `ty` et de couleur `color`, à
    /// la fin de `parent` : toute la largeur du panneau, une hauteur de
    /// ligne par ligne.
    ///
    /// # Errors
    /// Celles de [`Ui::add`] et de [`Ui::add_text`] ;
    /// [`UiError::Exhausted`] si la mesure dépasse `work`.
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        lines: &[&str],
        ty: font::Type,
        color: Token,
        work: &mut Work,
    ) -> Result<WidgetId, UiError> {
        let forget = |ui: &mut Ui<'_, '_>, ids: &[TextId]| {
            for t in ids {
                ui.texts_mut().remove(*t);
            }
        };
        let mut ids = Vec::new();
        for l in lines {
            match line(ui, l, ty, work) {
                Ok(t) => ids.push(t),
                Err(e) => {
                    forget(ui, &ids);
                    return Err(e);
                }
            }
        }
        let line_height = px(ty.line_height);
        let count = i32::try_from(ids.len()).unwrap_or(i32::MAX);
        let h = Fixed::from_int(line_height.saturating_mul(count));
        let style = Style {
            width: Dim::Fill(1),
            height: Dim::Px(h),
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: Fixed::ZERO,
                height: h,
            }))
        };
        let kept = ids.clone();
        ui.add(
            parent,
            style,
            Self {
                lines: ids,
                line_height,
                color,
                inverted: false,
            },
        )
        .inspect_err(|_| forget(ui, &kept))
    }

    /// Remplace les lignes (autant qu'à la création ; une ligne de trop
    /// est ignorée). Rend `true` si l'une a changé : le texte est alors
    /// redessiné.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`] ; [`UiError::Exhausted`] si la mesure
    /// dépasse `work`.
    pub fn set(
        ui: &mut Ui<'_, '_>,
        id: WidgetId,
        lines: &[&str],
        work: &mut Work,
    ) -> Result<bool, UiError> {
        let ids = ui
            .get::<Self>(id)
            .map(|t| t.lines.clone())
            .ok_or(UiError::UnknownWidget)?;
        let mut changed = false;
        for (t, l) in ids.iter().zip(lines) {
            if ui.set_text(id, *t, clip(l, MAX_TITLE_BYTES).as_bytes())? {
                changed = true;
                if ui.texts_mut().measure_natural(*t, work).is_none() {
                    return Err(UiError::Exhausted);
                }
            }
        }
        if changed {
            ui.repaint(id)?;
        }
        Ok(changed)
    }
}

impl Widget for PanelText {
    fn role(&self) -> Role {
        Role::Label
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let color = if self.inverted {
            out.push(Item::Rect {
                rect: r,
                color: self.color,
            });
            Token::Systeme
        } else {
            self.color
        };
        // Un bloc plus haut que ses lignes les garde au milieu.
        let count = i32::try_from(self.lines.len()).unwrap_or(i32::MAX);
        let free = px(r.height()).saturating_sub(self.line_height.saturating_mul(count));
        let mut y = r.y0().saturating_add(free.max(0) / 2);
        for t in &self.lines {
            // Une ligne plus large que le panneau s'abrège.
            let tw = cx.texts().natural(*t).map_or(0, |(w, _)| w.ceil());
            let tw = tw.min(px(r.width()));
            let x = r.x0().saturating_add(px(r.width()).saturating_sub(tw) / 2);
            cx.text(
                out,
                *t,
                Point::new(x, y),
                Some(Fixed::from_int(tw.max(0))),
                1,
                color,
            );
            y = y.saturating_add(self.line_height);
        }
    }

    fn name(&self) -> Option<TextId> {
        self.lines.first().copied()
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.extend(self.lines.iter().copied());
    }
}

/// Bouton d'arrêt du panneau (charte 6.2) : l'icône « power » au trait de
/// 24 px dans un carré de 40 px. Il ne fait qu'émettre
/// [`ActionKind::Activated`] : le bureau en fait une demande à qui
/// l'héberge.
#[derive(Debug)]
pub struct PanelPower {
    name: TextId,
}

impl PanelPower {
    /// Ajoute le bouton, de nom accessible `name`, à la fin de `parent`.
    ///
    /// # Errors
    /// Celles de [`Ui::add`] et de [`Ui::add_text`].
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        name: &str,
        work: &mut Work,
    ) -> Result<WidgetId, UiError> {
        let name = line(ui, name, font::CORPS, work)?;
        let h = Fixed::from_int(PANEL_BUTTON);
        let style = Style {
            width: Dim::Fill(1),
            height: Dim::Px(h),
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: Fixed::ZERO,
                height: h,
            }))
        };
        ui.add(parent, style, Self { name })
            .inspect_err(|_| ui.texts_mut().remove(name))
    }
}

impl Widget for PanelPower {
    fn role(&self) -> Role {
        Role::Button
    }

    fn interactive(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        match *event {
            Event::PointerUp { inside: true, .. } => {
                cx.emit(ActionKind::Activated);
                Reply::HANDLED
            }
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let well = PanelApp::well(cx.rect());
        let state = cx.state();
        if state.hovered || state.pressed {
            out.push(Item::Rect {
                rect: well,
                color: if state.pressed {
                    Token::Bordure
                } else {
                    Token::Survol
                },
            });
        }
        if let Some(icon) = cx.icon("power") {
            let pad = PANEL_BUTTON.saturating_sub(POWER_ICON) / 2;
            out.push(Item::Icon {
                origin: Point::new(well.x0().saturating_add(pad), well.y0().saturating_add(pad)),
                icon,
                size: IconSize::S24,
                line: Some(Token::Texte),
            });
        }
    }

    fn name(&self) -> Option<TextId> {
        Some(self.name)
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.push(self.name);
    }
}
