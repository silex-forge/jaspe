//! Zone de défilement verticale (charte 6.9), avec sa barre au bout de la
//! ligne (à droite, à gauche en droite-à-gauche).
//!
//! Deux sources de contenu :
//! - **enfants** ([`ScrollArea::add`]) : une pile verticale défilante de
//!   [`jaspe_ui`] ; les enfants sont ajoutés à la zone comme à tout
//!   conteneur, le cœur les place, les rogne et fait défiler la molette ;
//!   la zone lit l'étendue et le décalage par `PaintCx::scroll` et les
//!   change par `EventCx::scroll_to`. Une gouttière de 12 px est toujours
//!   réservée au bout (elle ne dépend pas du débordement : apparaître ne
//!   remet rien en page, et un contenu qui se replie ne peut pas osciller).
//!   Contenu jusqu'à 2²³ px (8 388 607), borne de la mise en page.
//! - **virtuel** ([`ScrollArea::add_virtual`]) : un [`VirtualContent`]
//!   dessine lui-même la tranche visible d'un contenu de hauteur 64 bits
//!   (un milliard de lignes et plus) ; la zone tient le décalage, sur
//!   64 bits, sans aucun calcul flottant : pas de dérive.
//!
//! Molette, flèches haut et bas (40 px), Page préc. et Page suiv. (7/8 de
//! la vue, comme un clic dans la gouttière), Début et Fin ; glisser de la
//! poignée, clic dans la piste. Les flèches, Début et Fin ne servent que
//! si la zone a elle-même le focus ; Page préc. et Page suiv. remontent
//! aussi d'un enfant focalisé qui ne les prend pas.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::any::Any;

use jaspe_geom::Rect;
use jaspe_theme::Token;
use jaspe_ui::{
    Axis, Dim, Dir, DisplayList, Edges, Event, EventCx, Item, Key, Kind, Mods, PaintCx, Reply,
    Role, Space, Style, TextId, Ui, UiError, Widget, WidgetId,
};

use crate::scroll::{Extent, ScrollBar, bar_rect};

/// Pas d'une flèche (px).
pub const STEP: i32 = 40;

/// Contenu virtuel d'une [`ScrollArea`] : il ne dessine que ce qui entre
/// dans la vue.
pub trait VirtualContent: Any + Send + Sync {
    /// Hauteur du contenu (px, négative lue comme zéro).
    fn height(&self) -> i64;

    /// Dessine la tranche `[offset, offset + view.height())` du contenu
    /// dans `view` (physique, déjà rognée par la zone).
    fn paint(
        &mut self,
        cx: &mut PaintCx<'_, '_, '_>,
        out: &mut DisplayList,
        view: Rect,
        offset: i64,
    );

    /// Textes possédés (rendus avec la zone).
    fn texts(&self, _out: &mut Vec<TextId>) {}
}

/// Zone de défilement verticale.
pub struct ScrollArea {
    /// Contenu virtuel ; aucun : les enfants.
    content: Option<Box<dyn VirtualContent>>,
    /// Décalage du contenu virtuel.
    offset: i64,
    bar: ScrollBar,
    /// Tout le contenu tenait au dernier dessin : rien à défiler au clavier.
    fits: bool,
}

impl core::fmt::Debug for ScrollArea {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ScrollArea")
            .field("virtual", &self.content.is_some())
            .field("offset", &self.offset)
            .finish_non_exhaustive()
    }
}

/// Une page : 7/8 de la vue, au moins un pixel.
fn page(view: i32) -> i64 {
    i64::from(view.saturating_sub(view / 8).max(1))
}

impl ScrollArea {
    /// Ajoute une zone pleine largeur et pleine hauteur à la fin de
    /// `parent` ; ses enfants s'y ajoutent par [`Ui::add`].
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add(ui: &mut Ui<'_, '_>, parent: WidgetId) -> Result<WidgetId, UiError> {
        let style = Style {
            width: Dim::Fill(1),
            height: Dim::Fill(1),
            scroll: true,
            // La gouttière de la barre, `hauteur.barre_defilement` = `espace.m`.
            padding: Edges {
                end: Space::M,
                ..Edges::all(Space::Zero)
            },
            ..Style::new(Kind::Stack(Axis::Vertical))
        };
        ui.add(
            parent,
            style,
            Self {
                content: None,
                offset: 0,
                bar: ScrollBar::default(),
                fits: false,
            },
        )
    }

    /// Ajoute une zone pleine largeur et pleine hauteur sur le contenu
    /// virtuel `content`.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub fn add_virtual(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        content: Box<dyn VirtualContent>,
    ) -> Result<WidgetId, UiError> {
        let style = Style {
            width: Dim::Fill(1),
            height: Dim::Fill(1),
            ..Style::new(Kind::Leaf(jaspe_ui::Content::Fixed {
                width: jaspe_geom::Fixed::ZERO,
                height: jaspe_geom::Fixed::ZERO,
            }))
        };
        ui.add(
            parent,
            style,
            Self {
                content: Some(content),
                offset: 0,
                bar: ScrollBar::default(),
                fits: false,
            },
        )
    }

    /// Décalage du contenu virtuel (px, 64 bits) au dernier dessin ; zéro
    /// pour une zone d'enfants ([`Ui::scroll`] le donne).
    #[must_use]
    pub const fn offset(&self) -> i64 {
        self.offset
    }

    /// Contenu virtuel, s'il est de type `T`.
    #[must_use]
    pub fn content<T: VirtualContent>(&self) -> Option<&T> {
        let c: &dyn Any = self.content.as_deref()?;
        c.downcast_ref()
    }

    /// Contenu virtuel en écriture, s'il est de type `T` ; l'appelant
    /// redessine ([`Ui::update`]).
    pub fn content_mut<T: VirtualContent>(&mut self) -> Option<&mut T> {
        let c: &mut dyn Any = self.content.as_deref_mut()?;
        c.downcast_mut()
    }

    /// Fait défiler la zone `id` jusqu'à `offset` (borné au contenu).
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`] si `id` n'est pas une [`ScrollArea`].
    pub fn scroll_to(ui: &mut Ui<'_, '_>, id: WidgetId, offset: i64) -> Result<(), UiError> {
        let virt = ui.update::<Self, _>(id, |a, _| {
            if a.content.is_some() {
                a.offset = offset;
                (Reply::REPAINT, true)
            } else {
                (Reply::IGNORED, false)
            }
        })?;
        if virt {
            Ok(())
        } else {
            ui.set_scroll(id, offset)
        }
    }

    /// Étendue dans `r` : celle du contenu virtuel, ou celle que le cœur
    /// donne pour les enfants.
    fn extent(&self, r: Rect, scroll: Option<jaspe_ui::Scroll>) -> Extent {
        let view = i32::try_from(r.height()).unwrap_or(0);
        match (&self.content, scroll) {
            (Some(c), _) => {
                let e = Extent {
                    view,
                    content: c.height(),
                    offset: 0,
                };
                Extent {
                    offset: self.offset.clamp(0, e.max_offset()),
                    ..e
                }
            }
            (None, Some(s)) => Extent {
                view: s.view,
                content: s.content,
                offset: s.offset,
            },
            (None, None) => Extent {
                view,
                content: 0,
                offset: 0,
            },
        }
    }

    /// Barre, si le contenu déborde (dans la gouttière des enfants, ou
    /// prise sur la vue du contenu virtuel).
    fn bar(r: Rect, dir: Dir, e: Extent) -> Option<Rect> {
        e.overflows().then(|| bar_rect(r, dir))
    }

    /// Va au décalage `to` (borné).
    fn go(&mut self, to: i64, e: Extent, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let to = to.clamp(0, e.max_offset());
        if to == e.offset {
            return Reply::IGNORED;
        }
        if self.content.is_some() {
            self.offset = to;
            Reply::REPAINT
        } else {
            // Le cœur redessine la zone quand le décalage change.
            cx.scroll_to(to);
            Reply::HANDLED
        }
    }

    fn key(&mut self, key: Key, mods: Mods, e: Extent, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        if !crate::look::plain(mods) {
            return Reply::IGNORED;
        }
        let own = cx.state().focused;
        let to = match key {
            Key::PageUp => e.offset.saturating_sub(page(e.view)),
            Key::PageDown => e.offset.saturating_add(page(e.view)),
            Key::Up if own => e.offset.saturating_sub(i64::from(STEP)),
            Key::Down if own => e.offset.saturating_add(i64::from(STEP)),
            Key::Home if own => 0,
            Key::End if own => e.max_offset(),
            _ => return Reply::IGNORED,
        };
        self.go(to, e, cx)
    }
}

impl Widget for ScrollArea {
    fn role(&self) -> Role {
        Role::Group
    }

    fn focusable(&self) -> bool {
        // Un contenu virtuel peut grandir sans prévenir : il garde le clavier.
        self.content.is_some() || !self.fits
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let r = cx.rect();
        let e = self.extent(r, cx.scroll());
        let bar = Self::bar(r, cx.dir(), e);
        match *event {
            Event::PointerMove { at } => {
                if let Some(b) = bar
                    && let Some(to) = self.bar.drag(b, e, at)
                {
                    return self.go(to, e, cx);
                }
                if bar.is_some_and(|b| self.bar.hover(b, e, Some(at))) {
                    Reply::REPAINT
                } else {
                    Reply::IGNORED
                }
            }
            Event::PointerDown {
                at,
                button: jaspe_ui::Button::Primary,
            } => {
                let Some(b) = bar.filter(|b| b.contains(at)) else {
                    return Reply::IGNORED;
                };
                // Saisie : la pression redessine déjà la zone (état pressé).
                if let Some(to) = self.bar.press(b, e, at) {
                    let _ = self.go(to, e, cx);
                }
                Reply::HANDLED
            }
            Event::PointerUp { .. } | Event::PointerCancel if self.bar.grabbed() => {
                self.bar.release();
                Reply::REPAINT
            }
            // Au bout, la molette passe à la zone englobante.
            Event::Wheel { dy, .. } if dy != 0 => {
                self.go(e.offset.saturating_add(i64::from(dy)), e, cx)
            }
            Event::Key(key, mods) => self.key(key, mods, e, cx),
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let s = cx.state();
        let dir = cx.dir();
        let e = self.extent(r, cx.scroll());
        self.fits = !e.overflows();
        let bar = Self::bar(r, dir, e);
        if !s.hovered && !self.bar.grabbed() {
            // Le pointeur est parti sans mouvement dans la zone.
            self.bar.hover(r, e, None);
        }
        if let Some(c) = self.content.as_mut() {
            self.offset = e.offset;
            let view = match (bar, dir) {
                (None, _) => r,
                (Some(b), Dir::Ltr) => Rect::from_ltrb(r.x0(), r.y0(), b.x0(), r.y1()),
                (Some(b), Dir::Rtl) => Rect::from_ltrb(b.x1(), r.y0(), r.x1(), r.y1()),
            };
            out.push(Item::PushClip(view));
            c.paint(cx, out, view, e.offset);
            out.push(Item::PopClip);
        }
        if let Some(b) = bar {
            self.bar.paint(out, b, e, dir);
        }
        if s.focus_visible {
            crate::look::focus_ring(out, r, Token::Focus);
        }
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        if let Some(c) = &self.content {
            c.texts(out);
        }
    }
}
