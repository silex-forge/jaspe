//! L'aperçu du terminal dans « Réglages » : un vrai [`Terminal`], devant un
//! texte fixe, dessiné par le même code que les fenêtres. Il montre donc
//! exactement ce qu'elles montreront.

use alloc::boxed::Box;
use alloc::rc::Rc;
use core::cell::{Cell, RefCell};

use jaspe_desktop::{Client, ClientEvent, Look};
use jaspe_geom::{Fixed, Point, Rect, Size};
use jaspe_raster::{Canvas, Color, Surface};
use jaspe_ui::display::ImageId;
use jaspe_ui::{
    Content, Dim, DisplayList, Images, Item, Kind, NoClipboard, PaintCx, Reply, Role, Style, Ui,
    UiError, Widget, WidgetId,
};

use super::{Blinker, GridSize, Options, TermSession, Terminal};

/// Ce que l'aperçu montre : trois lignes courtes, le curseur au bout de la
/// dernière.
const SAMPLE: &[u8] = "\x1b[1m$\x1b[m ls\r\n\
    \x1b[34mPhotos\x1b[m \x1b[32mjeu\x1b[m \x1b[31merreur\x1b[m\r\n\
    \x1b[1m$\x1b[m echo Été"
    .as_bytes();
/// Plus grande largeur (unités).
const WIDTH: i32 = 420;
/// Hauteur (unités) : les trois lignes, à la plus grande taille.
const HEIGHT: i32 = 128;

/// Le programme de l'aperçu : il écrit [`SAMPLE`], une fois.
struct Sample(bool);

impl TermSession for Sample {
    fn read(&mut self, out: &mut [u8]) -> usize {
        match out.get_mut(..SAMPLE.len()) {
            Some(to) if !core::mem::replace(&mut self.0, true) => {
                to.copy_from_slice(SAMPLE);
                SAMPLE.len()
            }
            _ => 0,
        }
    }
    fn write(&mut self, _: &[u8]) {}
    fn resize(&mut self, _: GridSize) {}
    fn ended(&self) -> bool {
        false
    }
    fn shows_volume(&self) -> bool {
        false
    }
}

/// La place de l'aperçu dans la page ; son image change de numéro à
/// chaque changement, pour être redessinée.
struct Frame(u64);

impl Widget for Frame {
    fn role(&self) -> Role {
        Role::Group
    }
    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        out.push(Item::Image {
            rect: cx.rect(),
            image: ImageId(self.0),
        });
    }
}

/// L'aperçu.
pub(crate) struct Preview {
    terminal: Terminal,
    frame: WidgetId,
    surface: Option<Surface>,
    look: Look,
}

impl Preview {
    /// Ajoute l'aperçu à la fin de `parent`. `None` si la police embarquée
    /// est illisible.
    ///
    /// # Errors
    /// Celles de [`Ui::add`].
    pub(crate) fn add(
        ui: &mut Ui<'static, 'static>,
        parent: WidgetId,
        options: Rc<Cell<Options>>,
        blinker: Blinker,
    ) -> Result<Option<Self>, UiError> {
        let Some(mut terminal) =
            Terminal::new(Box::new(Sample(false)), Rc::new(RefCell::new(NoClipboard)))
        else {
            return Ok(None);
        };
        terminal = terminal.with_options(options, blinker);
        terminal.focused = true;
        let height = Fixed::from_int(HEIGHT);
        let mut style = Style::new(Kind::Leaf(Content::Fixed {
            width: Fixed::ZERO,
            height,
        }));
        style.width = Dim::Fill(1);
        style.max_width = Fixed::from_int(WIDTH);
        style.height = Dim::Px(height);
        let frame = ui.add(parent, style, Frame(0))?;
        Ok(Some(Self {
            terminal,
            frame,
            surface: None,
            look: Look::default(),
        }))
    }

    /// Fait redessiner l'aperçu si les réglages ou le clignotement l'ont
    /// changé ; `true` si l'interface a changé.
    pub(crate) fn follow(&mut self, ui: &mut Ui<'static, 'static>) -> bool {
        self.terminal.stale()
            && ui
                .update::<Frame, _>(self.frame, |f, _| {
                    f.0 = f.0.wrapping_add(1);
                    (Reply::REPAINT, ())
                })
                .is_ok()
    }

    /// L'aperçu, prêt à être dessiné sous `look`.
    pub(crate) fn under(&mut self, look: Look) -> &mut dyn Images {
        self.look = look;
        self
    }
}

impl Images for Preview {
    fn draw(&mut self, canvas: &mut Canvas<'_>, _: ImageId, rect: Rect) {
        let (size, scale): (Size, _) = (rect.size(), canvas.scale());
        let same = |s: &Surface| s.logical_size() == size && s.scale() == scale;
        if !self.surface.as_ref().is_some_and(same) {
            self.surface = Surface::scaled(size, scale, Color::rgb(0, 0, 0)).ok();
            if let Some(s) = &mut self.surface {
                self.terminal
                    .event(ClientEvent::Resized(size), s, self.look);
            }
        } else if let Some(s) = &mut self.surface {
            self.terminal.poll(s, self.look);
        }
        if let Some(s) = &self.surface {
            canvas.blit(
                &s.pixels(),
                s.bounds(),
                scale.point(Point::new(rect.x0(), rect.y0())),
            );
        }
    }
}
