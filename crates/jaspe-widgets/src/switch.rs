//! Interrupteur : un segment à deux options qui nomment les deux états
//! (« Arrêté » / « En marche »). La charte (13.3 et 14, et la note de
//! `composants.html`) remplace l'interrupteur à glissière par le segment :
//! c'est donc lui. 32 px de haut, pans de 2, contour 1 px ; option
//! choisie sur `selection`, filet `encre` de 2 px en bas, texte en 600 ;
//! filet `bordure` entre les options. Chaque option est large de son
//! libellé le plus large (400 ou 600) plus 2 × 12 px : choisir ne fait
//! rien bouger.

use alloc::vec::Vec;

use jaspe_geom::{Fixed, Rect};
use jaspe_text::Work;
use jaspe_theme::{Token, font, height, space};
use jaspe_ui::{
    ActionKind, Content, Dim, Dir, DisplayList, Event, EventCx, Item, Key, Kind, PaintCx, Reply,
    Role, Style, TextId, TextStyle, Ui, UiError, Widget, WidgetId,
};

use crate::look;

/// Interrupteur (segment à deux options : arrêt, marche).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switch {
    /// Libellés en 400 puis en 600, option « arrêt » puis « marche ».
    labels: [[TextId; 2]; 2],
    widths: [i32; 2],
    on: bool,
    hover: Option<usize>,
}

impl Switch {
    /// Ajoute un interrupteur aux libellés `off` et `on` à la fin de
    /// `parent`. Les libellés sont mesurés tout de suite (`work`).
    ///
    /// # Errors
    /// Celles de [`Ui::add`] ; [`UiError::Exhausted`] si la mesure
    /// dépasse `work`.
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        off: &str,
        on: &str,
        state: bool,
        work: &mut Work,
    ) -> Result<WidgetId, UiError> {
        let mut labels = [[None; 2]; 2];
        let mut widths = [0i32; 2];
        let side = i32::try_from(space::M).unwrap_or(12).saturating_mul(2);
        let mut fail = None;
        for (k, text) in [off, on].into_iter().enumerate() {
            for (j, ty) in [font::CORPS, font::CORPS_FORT].into_iter().enumerate() {
                match ui.add_text(text.as_bytes(), TextStyle::label(ty), 1) {
                    Ok(t) => {
                        labels[k][j] = Some(t);
                        match ui.texts_mut().measure_natural(t, work) {
                            Some((w, _)) => {
                                widths[k] = widths[k].max(w.ceil().saturating_add(side))
                            }
                            None => fail = Some(UiError::Exhausted),
                        }
                    }
                    Err(e) => fail = Some(e),
                }
            }
        }
        let ids: Vec<TextId> = labels.iter().flatten().flatten().copied().collect();
        let release = |ui: &mut Ui<'_, '_>| {
            for t in &ids {
                ui.texts_mut().remove(*t);
            }
        };
        if let Some(e) = fail {
            release(ui);
            return Err(e);
        }
        let get = |k: usize, j: usize| labels[k][j].ok_or(UiError::Exhausted);
        let labels = [[get(0, 0)?, get(0, 1)?], [get(1, 0)?, get(1, 1)?]];
        let w = Fixed::from_int(widths[0].saturating_add(widths[1]));
        let h = Fixed::from_int(i32::try_from(height::CONTROLE).unwrap_or(32));
        let style = Style {
            width: Dim::Px(w),
            height: Dim::Px(h),
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: w,
                height: h,
            }))
        };
        let sw = Self {
            labels,
            widths,
            on: state,
            hover: None,
        };
        ui.add(parent, style, sw).inspect_err(|_| release(ui))
    }

    /// En marche ?
    #[must_use]
    pub const fn is_on(&self) -> bool {
        self.on
    }

    /// Change l'état (l'appelant redessine : [`Ui::update`]).
    pub const fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    /// Rectangles des options (arrêt, marche), dans le sens de l'interface.
    fn parts(&self, r: Rect, dir: Dir) -> [Rect; 2] {
        let split = match dir {
            Dir::Ltr => r.x0().saturating_add(self.widths[0]).min(r.x1()),
            Dir::Rtl => r.x1().saturating_sub(self.widths[0]).max(r.x0()),
        };
        let left = Rect::from_ltrb(r.x0(), r.y0(), split, r.y1());
        let right = Rect::from_ltrb(split, r.y0(), r.x1(), r.y1());
        match dir {
            Dir::Ltr => [left, right],
            Dir::Rtl => [right, left],
        }
    }

    fn choose(&mut self, part: usize, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let on = part == 1;
        if on == self.on {
            return Reply::HANDLED;
        }
        self.on = on;
        cx.emit(ActionKind::Toggled(on));
        Reply::REPAINT
    }
}

impl Widget for Switch {
    fn role(&self) -> Role {
        Role::Switch
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let parts = self.parts(cx.rect(), cx.dir());
        let part_at = |p| parts.iter().position(|r| r.contains(p));
        match *event {
            Event::PointerMove { at } => {
                let h = part_at(at);
                if h == self.hover {
                    Reply::IGNORED
                } else {
                    self.hover = h;
                    Reply::REPAINT
                }
            }
            Event::PointerUp {
                inside: true, at, ..
            } => match part_at(at) {
                Some(k) => self.choose(k, cx),
                None => Reply::HANDLED,
            },
            Event::Key(Key::Space | Key::Enter, m) if crate::look::plain(m) => {
                self.choose(usize::from(!self.on), cx)
            }
            // Flèches : l'option à l'écran de ce côté.
            Event::Key(k @ (Key::Left | Key::Right), _) => {
                let rtl = cx.dir() == Dir::Rtl;
                let toward_end = (k == Key::Right) != rtl;
                self.choose(usize::from(toward_end), cx)
            }
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let s = cx.state();
        let parts = self.parts(r, cx.dir());
        let chosen = usize::from(self.on);
        out.push(Item::Pan {
            rect: r,
            pan: look::CONTROL_PAN,
            color: Token::Champ,
        });
        let inner = r.inset(i32::from(look::BORDER));
        for (k, part) in parts.iter().enumerate() {
            let area = part.intersect(&inner);
            if k == chosen && !s.disabled {
                out.push(Item::Rect {
                    rect: area,
                    color: Token::Selection,
                });
                let bar =
                    Rect::from_ltrb(area.x0(), area.y1().saturating_sub(2), area.x1(), area.y1());
                out.push(Item::Rect {
                    rect: bar,
                    color: Token::Encre,
                });
            } else if s.hovered && self.hover == Some(k) && !s.disabled {
                out.push(Item::Rect {
                    rect: area,
                    color: Token::Survol,
                });
            }
        }
        // Filet entre les options : au début de la seconde.
        let second = parts[1];
        let x = match cx.dir() {
            Dir::Ltr => second.x0(),
            Dir::Rtl => second.x1().saturating_sub(1),
        };
        out.push(Item::Rect {
            rect: Rect::from_ltrb(x, inner.y0(), x.saturating_add(1), inner.y1()),
            color: Token::Bordure,
        });
        out.push(Item::PanRing {
            rect: r,
            pan: look::CONTROL_PAN,
            width: look::BORDER,
            color: if s.disabled {
                Token::Bordure
            } else {
                Token::BordureForte
            },
        });
        if s.focus_visible {
            out.push(Item::PanRing {
                rect: parts[chosen].intersect(&inner),
                pan: 0,
                width: look::FOCUS,
                color: Token::Focus,
            });
        }
        for (k, part) in parts.iter().enumerate() {
            let strong = k == chosen && !s.disabled;
            let ink = if s.disabled {
                Token::TexteInactif
            } else {
                Token::Texte
            };
            look::line_text(
                cx,
                out,
                self.labels[k][usize::from(strong)],
                *part,
                true,
                ink,
            );
        }
    }

    fn name(&self) -> Option<TextId> {
        Some(self.labels[usize::from(self.on)][0])
    }

    fn checked(&self) -> Option<bool> {
        Some(self.on)
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.extend(self.labels.iter().flatten());
    }
}
