//! Outils communs des tests de widgets : polices et atlas de la charte,
//! interface prête, rendu suivi, planches.
#![allow(
    dead_code,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use jaspe_geom::{Point, Rect, Region, Size};
use jaspe_icons::{Atlas, IconCache};
use jaspe_raster::{Color, Surface};
use jaspe_testkit::{Pnm, PnmKind};
use jaspe_text::{Font, GlyphCache};
use jaspe_theme::{Scheme, Theme, app_palette};
use jaspe_ui::{
    Align, Axis, Button, Edges, Fonts, Input, Key, Kind, MemoryClipboard, Mods, Resources, Space,
    Style, Ui, WidgetId,
};

const ATKINSON: &[u8] =
    include_bytes!("../../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");

/// Polices (400, 600) et atlas de la charte.
pub struct Env {
    regular: Vec<Font<'static>>,
    strong: Vec<Font<'static>>,
    atlas: Atlas<'static>,
}

impl Env {
    pub fn new() -> Self {
        let f = Font::parse(ATKINSON).unwrap();
        Self {
            regular: vec![f.with_weight(400)],
            strong: vec![f.with_weight(600)],
            atlas: Atlas::parse(jaspe_iconpark::ATLAS).unwrap(),
        }
    }

    /// Interface vide : racine en pile `axis`, marge et écart de 8 px,
    /// alignée au début.
    pub fn ui(&self, axis: Axis) -> Ui<'_, 'static> {
        let mut root = Style::new(Kind::Stack(axis));
        root.padding = Edges::all(Space::S);
        root.gap = Space::S;
        root.align = Align::Start;
        let mut ui = Ui::new(
            Fonts {
                regular: &self.regular,
                strong: &self.strong,
            },
            root,
        )
        .unwrap();
        ui.set_atlas(self.atlas.clone());
        ui
    }

    pub fn renderer(&self, w: u32, h: u32, theme: Theme) -> Renderer {
        Renderer {
            screen: Surface::new(w, h, Color::from_argb(0xFF00_FF00)).unwrap(),
            theme,
            glyphs: GlyphCache::new(1 << 20),
            icons: IconCache::new(1 << 20),
        }
    }

    /// Rend un widget seul dans l'état obtenu par `script` : l'image de son
    /// rectangle élargi de 4 px (largeur, hauteur, pixels).
    pub fn snap(
        &self,
        theme: Theme,
        build: &dyn Fn(&mut Ui<'_, 'static>, WidgetId) -> WidgetId,
        script: &[Script],
    ) -> Shot {
        let mut ui = self.ui(Axis::Horizontal);
        let root = ui.root();
        let id = build(&mut ui, root);
        let (w, h) = (480, 48);
        frame(&mut ui, w, h);
        let r = ui.rect(id).unwrap();
        for s in script {
            match s {
                Script::Hover => send(&mut ui, Input::PointerMove(center(r))),
                Script::HoverEnd => send(
                    &mut ui,
                    Input::PointerMove(Point::new(r.x0() + 6, r.y0() + 16)),
                ),
                Script::Down => {
                    send(&mut ui, Input::PointerMove(center(r)));
                    send(&mut ui, Input::PointerDown(center(r), Button::Primary));
                }
                Script::Tab => send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE)),
                Script::Disable => ui.set_disabled(id, true).unwrap(),
                Script::SelectAll => {
                    send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
                    send(&mut ui, Input::KeyDown(Key::Char('a'), Mods::CTRL));
                }
                Script::Error => ui
                    .update::<jaspe_widgets::TextField, _>(id, |t, _| {
                        t.set_error(true);
                        (jaspe_ui::Reply::REPAINT, ())
                    })
                    .unwrap(),
            }
        }
        frame(&mut ui, w, h);
        let mut rd = self.renderer(w, h, theme);
        rd.draw_all(&ui);
        Shot::crop(&rd, r)
    }
}

/// Image d'un widget.
pub struct Shot {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

impl Shot {
    /// Le rectangle `r` élargi de 4 px, pris sur l'écran de `rd`.
    pub fn crop(rd: &Renderer, r: Rect) -> Self {
        let crop = r.inset(-4);
        let mut px = Vec::new();
        for y in crop.y0()..crop.y1() {
            for x in crop.x0()..crop.x1() {
                px.push(rd.screen.pixel(x, y).unwrap_or(0));
            }
        }
        Self {
            w: crop.width() as usize,
            h: crop.height() as usize,
            px,
        }
    }
}

/// Geste qui met un widget dans un état.
#[derive(Clone, Copy, Debug)]
pub enum Script {
    /// Pointeur au centre.
    Hover,
    /// Pointeur près du début physique.
    HoverEnd,
    /// Bouton enfoncé au centre.
    Down,
    /// Tabulation (focus au clavier).
    Tab,
    /// Inactif.
    Disable,
    /// Focus au clavier puis Ctrl+A.
    SelectAll,
    /// Champ en erreur.
    Error,
}

/// Une case de planche : construction et geste.
pub type Cell<'a> = (
    Box<dyn Fn(&mut Ui<'_, 'static>, WidgetId) -> WidgetId + 'a>,
    Vec<Script>,
);

/// Assemble des rangées d'images sur le fond `surface`, 8 px d'écart.
pub fn snap_row(rows: &[Vec<Shot>], theme: Theme) -> Pnm {
    let bg = app_palette(Scheme::DEFAULT, theme).surface.argb();
    let w = rows
        .iter()
        .map(|r| r.iter().map(|s| s.w + 8).sum::<usize>() + 8)
        .max()
        .unwrap_or(8);
    let h = rows
        .iter()
        .map(|r| r.iter().map(|s| s.h).max().unwrap_or(0) + 8)
        .sum::<usize>()
        + 8;
    let mut px = vec![bg; w * h];
    let mut y = 8;
    for row in rows {
        let mut x = 8;
        for s in row {
            for j in 0..s.h {
                px[(y + j) * w + x..(y + j) * w + x + s.w]
                    .copy_from_slice(&s.px[j * s.w..(j + 1) * s.w]);
            }
            x += s.w + 8;
        }
        y += row.iter().map(|s| s.h).max().unwrap_or(0) + 8;
    }
    let mut out = Pnm::new(PnmKind::Rgb, w, h);
    for (i, p) in px.iter().enumerate() {
        out.data[i * 3..i * 3 + 3].copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    out
}

/// Écran suivi : chaque passage ne redessine que les dégâts.
pub struct Renderer {
    pub screen: Surface,
    theme: Theme,
    glyphs: GlyphCache,
    icons: IconCache,
}

impl Renderer {
    /// Écran neuf de même taille et de même thème.
    pub fn new_like(other: &Self) -> Self {
        Self {
            screen: Surface::new(
                other.screen.width(),
                other.screen.height(),
                Color::from_argb(0xFF00_FF00),
            )
            .unwrap(),
            theme: other.theme,
            glyphs: GlyphCache::new(1 << 20),
            icons: IconCache::new(1 << 20),
        }
    }

    /// Dessine les dégâts en attente.
    pub fn draw(&mut self, ui: &mut Ui<'_, '_>) {
        let d = ui.take_damage();
        let mut res = Resources {
            palette: app_palette(Scheme::DEFAULT, self.theme),
            glyphs: &mut self.glyphs,
            icons: &mut self.icons,
        };
        let missing = ui.render(&mut self.screen.canvas(), Point::ORIGIN, &d, &mut res);
        assert_eq!(missing, 0, "textes introuvables au rendu");
        assert_eq!(ui.missing_texts(), 0, "textes sans mise en forme dessinée");
    }

    /// Dessine tout.
    pub fn draw_all(&mut self, ui: &Ui<'_, '_>) {
        let mut region = Region::new();
        region.add(Rect::from_ltrb(
            0,
            0,
            self.screen.width() as i32,
            self.screen.height() as i32,
        ));
        let mut res = Resources {
            palette: app_palette(Scheme::DEFAULT, self.theme),
            glyphs: &mut self.glyphs,
            icons: &mut self.icons,
        };
        let missing = ui.render(&mut self.screen.canvas(), Point::ORIGIN, &region, &mut res);
        assert_eq!(missing, 0, "textes introuvables au rendu");
        assert_eq!(ui.missing_texts(), 0, "textes sans mise en forme dessinée");
    }

    /// Pixels de la fenêtre `size` qui diffèrent de l'écran d'un autre
    /// rendu (celui d'une interface neuve construite dans le même état).
    pub fn diff_in(&self, other: &Self, size: Size) -> usize {
        let mut n = 0;
        for y in 0..size.height as i32 {
            for x in 0..size.width as i32 {
                if self.screen.pixel(x, y) != other.screen.pixel(x, y) {
                    n += 1;
                }
            }
        }
        n
    }

    /// Pixels de la fenêtre `size` où l'écran suivi diffère d'un rendu
    /// entier de `ui` sur un écran neuf, avec les mêmes caches de glyphes
    /// et d'icônes (sous Miri, rastériser à nouveau coûte cher).
    pub fn diff_whole(&mut self, ui: &Ui<'_, '_>, size: Size) -> usize {
        let blank = Surface::new(
            self.screen.width(),
            self.screen.height(),
            Color::from_argb(0xFF00_FF00),
        )
        .unwrap();
        let kept = core::mem::replace(&mut self.screen, blank);
        self.draw_all(ui);
        let whole = core::mem::replace(&mut self.screen, kept);
        let mut n = 0;
        for y in 0..size.height as i32 {
            for x in 0..size.width as i32 {
                if self.screen.pixel(x, y) != whole.pixel(x, y) {
                    n += 1;
                }
            }
        }
        n
    }

    /// L'écran suivi est-il identique à un rendu entier neuf ?
    pub fn equals_full(&self, ui: &Ui<'_, '_>) -> bool {
        let mut fresh = Renderer {
            screen: Surface::new(
                self.screen.width(),
                self.screen.height(),
                Color::from_argb(0),
            )
            .unwrap(),
            theme: self.theme,
            glyphs: GlyphCache::new(1 << 20),
            icons: IconCache::new(1 << 20),
        };
        fresh.draw_all(ui);
        fresh.screen.data() == self.screen.data()
    }
}

pub fn center(r: Rect) -> Point {
    Point::new(
        r.x0() + r.width() as i32 / 2,
        r.y0() + r.height() as i32 / 2,
    )
}

pub fn frame(ui: &mut Ui<'_, '_>, w: u32, h: u32) -> jaspe_ui::FrameStats {
    let mut work = ui.default_work();
    ui.frame(Size::new(w, h), &mut work).unwrap()
}

pub fn send(ui: &mut Ui<'_, '_>, input: Input) {
    let mut work = ui.default_work();
    ui.dispatch(input, &mut MemoryClipboard::default(), &mut work)
        .unwrap();
}
