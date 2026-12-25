//! Curseur de réglage : une piste, une poignée, des valeurs entières à pas
//! fixe. 32 px de haut (cible de la charte 4.5), piste de 4 px, partie
//! choisie en `encre`, poignée à pans de 16 (charte 6.14). Chaque valeur traversée
//! est signalée aussitôt ([`ActionKind::Valued`]), même bouton tenu :
//! l'application peut l'appliquer pendant le réglage.
//!
//! | Entrée | Effet |
//! |---|---|
//! | Presser la piste, glisser | la valeur sous le pointeur |
//! | Flèches | un pas ; gauche et droite suivent l'écran |
//! | Page précédente, suivante | un dixième de l'étendue en plus, en moins |
//! | Origine, Fin | la plus petite, la plus grande |

use alloc::vec::Vec;

use jaspe_geom::{Fixed, Rect};
use jaspe_theme::{Token, height};
use jaspe_ui::{
    ActionKind, Content, Dim, Dir, DisplayList, Event, EventCx, Item, Key, Kind, PaintCx, Reply,
    Role, Style, TextId, TextStyle, Ui, UiError, Widget, WidgetId,
};

use crate::look;

/// Largeur du curseur, en unités.
pub const SLIDER_WIDTH: i32 = 200;
/// Largeur de la poignée.
const THUMB: i32 = 16;

/// Curseur de réglage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slider {
    /// Nom accessible, jamais dessiné.
    name: TextId,
    min: i64,
    step: i64,
    /// Rang de la dernière valeur.
    last: i64,
    /// Rang de la valeur choisie.
    rank: i64,
    dragged: bool,
}

impl Slider {
    /// Ajoute un curseur nommé `name` à la fin de `parent` : les valeurs de
    /// `range` par pas de `step` (1 au moins), `value` ramenée à la plus
    /// proche en dessous.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        name: &str,
        range: (i64, i64),
        step: i64,
        value: i64,
    ) -> Result<WidgetId, UiError> {
        let name = ui.add_text(
            name.as_bytes(),
            TextStyle::label(jaspe_theme::font::CORPS),
            1,
        )?;
        let step = step.max(1);
        let ranks = |v: i64| v.saturating_sub(range.0).checked_div(step).unwrap_or(0);
        let last = ranks(range.1).max(0);
        let (w, h) = (
            Fixed::from_int(SLIDER_WIDTH),
            Fixed::from_int(i32::try_from(height::CONTROLE).unwrap_or(32)),
        );
        let style = Style {
            width: Dim::Px(w),
            height: Dim::Px(h),
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: w,
                height: h,
            }))
        };
        let slider = Self {
            name,
            min: range.0,
            step,
            last,
            rank: ranks(value).clamp(0, last),
            dragged: false,
        };
        ui.add(parent, style, slider).inspect_err(|_| {
            ui.texts_mut().remove(name);
        })
    }

    /// Valeur choisie.
    #[must_use]
    pub const fn value(&self) -> i64 {
        self.min.saturating_add(self.rank.saturating_mul(self.step))
    }

    /// Course de la poignée, en pixels.
    fn travel(r: Rect) -> i64 {
        i64::from(r.width()).saturating_sub(i64::from(THUMB)).max(1)
    }

    /// Rectangle de la poignée.
    fn thumb(&self, r: Rect, dir: Dir) -> Rect {
        let along = self
            .rank
            .saturating_mul(Self::travel(r))
            .checked_div(self.last)
            .and_then(|x| i32::try_from(x).ok())
            .unwrap_or(0);
        let x = match dir {
            Dir::Ltr => r.x0().saturating_add(along),
            Dir::Rtl => r.x1().saturating_sub(THUMB).saturating_sub(along),
        };
        let room = i32::try_from(r.height()).unwrap_or(0).saturating_sub(THUMB);
        let y = r.y0().saturating_add(room.max(0) / 2);
        Rect::from_ltrb(x, y, x.saturating_add(THUMB), y.saturating_add(THUMB))
    }

    /// Rang sous l'abscisse `x`, au plus proche.
    fn rank_at(&self, x: i32, r: Rect, dir: Dir) -> i64 {
        let from = match dir {
            Dir::Ltr => i64::from(x).saturating_sub(i64::from(r.x0())),
            Dir::Rtl => i64::from(r.x1()).saturating_sub(i64::from(x)),
        }
        .saturating_sub(i64::from(THUMB / 2));
        let travel = Self::travel(r);
        from.clamp(0, travel)
            .saturating_mul(self.last)
            .saturating_add(travel / 2)
            .checked_div(travel)
            .unwrap_or(0)
    }

    fn choose(&mut self, rank: i64, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let rank = rank.clamp(0, self.last);
        if rank == self.rank {
            return Reply::HANDLED;
        }
        self.rank = rank;
        cx.emit(ActionKind::Valued(self.value()));
        Reply::REPAINT
    }
}

impl Widget for Slider {
    fn role(&self) -> Role {
        Role::Slider
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let (r, dir) = (cx.rect(), cx.dir());
        match *event {
            Event::PointerDown {
                at,
                button: jaspe_ui::Button::Primary,
            } => {
                self.dragged = true;
                self.choose(self.rank_at(at.x, r, dir), cx)
            }
            Event::PointerMove { at } if self.dragged => {
                self.choose(self.rank_at(at.x, r, dir), cx)
            }
            Event::PointerUp { .. } | Event::PointerCancel if self.dragged => {
                self.dragged = false;
                Reply::HANDLED
            }
            Event::Key(key, m) if look::plain(m) => {
                let rtl = dir == Dir::Rtl;
                let to = match key {
                    Key::Up => self.rank.saturating_add(1),
                    Key::Down => self.rank.saturating_sub(1),
                    Key::Right | Key::Left if (key == Key::Right) != rtl => {
                        self.rank.saturating_add(1)
                    }
                    Key::Right | Key::Left => self.rank.saturating_sub(1),
                    // Comme Haut et Bas : la page d'au-dessus vaut plus.
                    Key::PageUp => self.rank.saturating_add((self.last / 10).max(1)),
                    Key::PageDown => self.rank.saturating_sub((self.last / 10).max(1)),
                    Key::Home => 0,
                    Key::End => self.last,
                    _ => return Reply::IGNORED,
                };
                self.choose(to, cx)
            }
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let (r, s, dir) = (cx.rect(), cx.state(), cx.dir());
        let thumb = self.thumb(r, dir);
        let half = i32::try_from(r.height() / 2).unwrap_or(0);
        let top = r.y0().saturating_add(half).saturating_sub(2);
        let track = Rect::from_ltrb(r.x0(), top, r.x1(), top.saturating_add(4));
        out.push(Item::Rect {
            rect: track,
            color: Token::BordureForte,
        });
        if !s.disabled {
            let done = match dir {
                Dir::Ltr => Rect::from_ltrb(r.x0(), track.y0(), thumb.x0(), track.y1()),
                Dir::Rtl => Rect::from_ltrb(thumb.x1(), track.y0(), r.x1(), track.y1()),
            };
            out.push(Item::Rect {
                rect: done,
                color: Token::Encre,
            });
        }
        let fill = if s.hovered && !s.disabled {
            Token::Survol
        } else {
            Token::Champ
        };
        look::control(out, thumb, fill, Token::BordureForte, look::BORDER);
        if s.focus_visible {
            look::focus_ring(out, thumb, Token::Focus);
        }
    }

    fn name(&self) -> Option<TextId> {
        Some(self.name)
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.push(self.name);
    }
}
