//! « Terminal » : la grille d'un terminal VT/xterm ([`jaspe_vt`]) dessinée
//! avec la police à chasse fixe et la palette du terminal de Jaspe
//! (charte 2.5), devant le programme d'une [`TermSession`].
//!
//! | Geste | Effet |
//! |---|---|
//! | Frappe, Ctrl+lettre, Alt+lettre, flèches, AltGr, touches mortes | au programme, comme xterm |
//! | Ctrl+Maj+C | copier la sélection |
//! | Ctrl+Maj+V, clic du milieu | coller (encadré si le programme l'a demandé) |
//! | Maj+Page précédente / suivante, molette | remonter ou redescendre l'historique |
//! | Maj+Début / Fin | haut de l'historique / écran vivant |
//! | Glisser, bouton principal | choisir du texte (Maj : même si le programme suit la souris) |
//!
//! La fenêtre suit sa taille : chaque changement donne au programme son
//! nouveau nombre de colonnes et de lignes. Quand le programme finit, la
//! fenêtre le dit et reste ouverte. Le rendu est opaque, sans animation :
//! le curseur ne clignote pas (pas d'effet sans carte graphique).

mod boxes;
pub mod keys;
pub mod session;

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use jaspe_desktop::{Client, ClientEvent, ClientRequest, Look};
use jaspe_geom::{Fixed, Point, Rect, Scale, Size};
use jaspe_raster::{Canvas, Color, Surface};
use jaspe_text::{Font, GlyphCache};
use jaspe_theme::{Rgb, TerminalPalette, Token, app_palette, font, space, terminal_palette};
use jaspe_ui::{Button, Clipboard, Input, Key, Mods};
use jaspe_vt::{Attrs, Cell, CursorShape, Line, Term, TermEvent};

use keys::{MouseAction, MouseButton};
pub use session::{
    EchoSession, GridSize, Journal, JournalSession, MEMORY_JOURNAL_BYTES, MemoryJournal,
    TermSession,
};

/// Colonnes et lignes que la fenêtre demande à l'ouverture.
pub const COLS: u32 = 80;
/// Lignes à l'ouverture.
pub const ROWS: u32 = 24;
/// Lignes d'historique gardées.
pub const HISTORY: usize = 2000;
/// Octets lus du programme par tour, au plus : un programme bavard ne
/// fige pas le bureau, il est lu en plusieurs tours.
pub const READ_PER_TURN: usize = 64 << 10;
/// Octets collés, au plus.
pub const MAX_PASTE: usize = 64 << 10;
/// Caractères gardés du titre que le programme donne.
const MAX_TITLE: usize = 120;
/// Ce que la fenêtre dit quand le programme a fini.
const ENDED: &[u8] = "\r\n\x1b[0;2m[Programme terminé]\x1b[m\x1b[?25l".as_bytes();

/// Marge autour de la grille (unités).
const PAD: u32 = space::S;
/// Police à chasse fixe (JetBrains Mono, charte 3.1).
pub(crate) static MONO: &[u8] = include_bytes!("../../../../assets/fonts/JetBrainsMono[wght].ttf");
/// Identifiants des deux graisses dans le cache de glyphes.
const REGULAR_ID: u32 = 0;
const BOLD_ID: u32 = 1;
/// Octets du cache de glyphes d'une fenêtre.
const GLYPH_CACHE: usize = 512 << 10;

/// Largeur d'une cellule en unités (avance de JetBrains Mono, 600/1000 em,
/// à 13 px, arrondie).
const CELL_W: u32 = 8;

/// Zone cliente demandée : 80 × 24 cellules et la marge.
pub(crate) const SIZE: Size = Size::new(
    COLS * CELL_W + 2 * PAD,
    ROWS * font::CODE.line_height + 2 * PAD,
);
/// Plus petite zone cliente : 20 × 4 cellules.
pub(crate) const MIN: Size = Size::new(20 * CELL_W + 2 * PAD, 4 * font::CODE.line_height + 2 * PAD);

fn int(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

fn color(c: Rgb) -> Color {
    Color::rgb(c.r(), c.g(), c.b())
}

/// Mélange à parts égales (texte atténué).
fn half(a: Color, b: Color) -> Color {
    let mid =
        |x: u8, y: u8| u8::try_from((u16::from(x).saturating_add(u16::from(y))) / 2).unwrap_or(x);
    Color::rgb(mid(a.r(), b.r()), mid(a.g(), b.g()), mid(a.b(), b.b()))
}

/// Couleur d'une cellule : défaut, seize couleurs du thème, cube 6 × 6 × 6
/// et gris des 256 couleurs, ou couleur vraie.
fn resolve(c: jaspe_vt::Color, default: Rgb, palette: &TerminalPalette) -> Color {
    match c {
        jaspe_vt::Color::Default => color(default),
        jaspe_vt::Color::Rgb(r, g, b) => Color::rgb(r, g, b),
        jaspe_vt::Color::Indexed(i) => match i {
            0..=15 => palette
                .ansi
                .get(usize::from(i))
                .map_or(color(default), |c| color(*c)),
            16..=231 => {
                const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
                let n = i.saturating_sub(16);
                let level = |k: u8| LEVELS.get(usize::from(k % 6)).copied().unwrap_or(0);
                Color::rgb(level(n / 36), level(n / 6), level(n))
            }
            _ => {
                let v = i.saturating_sub(232).saturating_mul(10).saturating_add(8);
                Color::rgb(v, v, v)
            }
        },
    }
}

/// Mesures de la grille à une échelle, en pixels de l'écran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Metrics {
    scale: Scale,
    cell_w: u32,
    cell_h: u32,
    /// Ligne de base depuis le haut d'une cellule.
    baseline: i32,
    pad: u32,
    px_per_em: Fixed,
    /// Épaisseur d'un trait (soulignement, curseur).
    stroke: u32,
}

impl Metrics {
    fn new(font: &Font<'_>, scale: Scale) -> Self {
        let s = u32::from(scale.factor());
        let size = font::CODE.size.saturating_mul(s);
        let cell_h = font::CODE.line_height.saturating_mul(s);
        let upem = i64::from(font.units_per_em().max(1));
        let px = |units: i32| -> i32 {
            let v = i64::from(units).saturating_mul(i64::from(size));
            i32::try_from(v.div_euclid(upem)).unwrap_or(0)
        };
        let v = font.vmetrics();
        let (ascent, descent) = (px(v.ascender), px(v.descender.saturating_neg()));
        let room = int(cell_h).saturating_sub(ascent.saturating_add(descent));
        Self {
            scale,
            cell_w: CELL_W.saturating_mul(s),
            cell_h,
            baseline: (room / 2).saturating_add(ascent),
            pad: PAD.saturating_mul(s),
            px_per_em: Fixed::from_int(int(size)),
            stroke: s,
        }
    }

    /// Colonnes et lignes qui tiennent dans `size` pixels.
    fn grid(&self, size: Size) -> GridSize {
        let fit = |len: u32, cell: u32| {
            let n = len
                .saturating_sub(self.pad.saturating_mul(2))
                .checked_div(cell)
                .unwrap_or(0);
            u16::try_from(n.max(1)).unwrap_or(u16::MAX)
        };
        GridSize {
            cols: fit(size.width, self.cell_w),
            rows: fit(size.height, self.cell_h),
        }
    }

    /// Coin haut gauche de la cellule (`col`, `row`).
    fn origin(&self, col: usize, row: usize) -> Point {
        let at = |n: usize, cell: u32, pad: u32| {
            let n = u32::try_from(n).unwrap_or(u32::MAX);
            int(pad.saturating_add(n.saturating_mul(cell)))
        };
        Point::new(
            at(col, self.cell_w, self.pad),
            at(row, self.cell_h, self.pad),
        )
    }

    /// Cellule sous le point `p` (pixels), ramenée dans la grille.
    fn cell_at(&self, p: Point, grid: GridSize) -> (usize, usize) {
        let along = |v: i32, cell: u32, last: u16| {
            let v = u32::try_from(v.saturating_sub(int(self.pad))).unwrap_or(0);
            usize::from(
                u16::try_from(v.checked_div(cell).unwrap_or(0))
                    .unwrap_or(u16::MAX)
                    .min(last.saturating_sub(1)),
            )
        };
        (
            along(p.x, self.cell_w, grid.cols),
            along(p.y, self.cell_h, grid.rows),
        )
    }
}

/// Position dans le texte : ligne comptée depuis le haut de l'historique,
/// colonne.
type Spot = (usize, usize);

/// Ce qu'une rangée montrait la dernière fois qu'elle a été dessinée.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Drawn {
    line: Line,
    /// Colonne du curseur s'il est sur cette rangée, et sa forme.
    cursor: Option<(usize, CursorShape, bool)>,
    /// Colonnes choisies, bornes comprises.
    selected: Option<(usize, usize)>,
}

/// Un terminal dans une fenêtre.
pub struct Terminal {
    term: Term,
    session: Box<dyn TermSession>,
    regular: Font<'static>,
    bold: Font<'static>,
    glyphs: GlyphCache,
    metrics: Option<Metrics>,
    grid: GridSize,
    drawn: Vec<Option<Drawn>>,
    /// Décalage de la vue dessiné la dernière fois (barre de défilement).
    drawn_offset: Option<usize>,
    look: Option<Look>,
    clipboard: Rc<RefCell<dyn Clipboard>>,
    focused: bool,
    /// Ancre et bout de la sélection.
    selection: Option<(Spot, Spot)>,
    selecting: bool,
    /// Bouton tenu, rapporté au programme qui suit la souris.
    held: Option<MouseButton>,
    /// Molette accumulée (pixels), une ligne par interligne.
    wheel: i32,
    ended: bool,
    title: String,
    asks: Vec<ClientRequest>,
    scratch: Vec<u8>,
}

impl Terminal {
    /// Terminal devant `session`, qui copie et colle par `clipboard`.
    /// `None` si la police embarquée est illisible (binaire abîmé).
    pub fn new(
        session: Box<dyn TermSession>,
        clipboard: Rc<RefCell<dyn Clipboard>>,
    ) -> Option<Self> {
        let font = Font::parse(MONO).ok()?;
        Some(Self {
            term: Term::new(
                usize::try_from(COLS).unwrap_or(80),
                usize::try_from(ROWS).unwrap_or(24),
                HISTORY,
            ),
            session,
            regular: font.with_weight(400),
            bold: font.with_weight(600),
            glyphs: GlyphCache::new(GLYPH_CACHE),
            metrics: None,
            grid: GridSize::default(),
            drawn: Vec::new(),
            drawn_offset: None,
            look: None,
            clipboard,
            focused: false,
            selection: None,
            selecting: false,
            held: None,
            wheel: 0,
            ended: false,
            title: String::new(),
            asks: Vec::new(),
            scratch: Vec::new(),
        })
    }

    /// Le terminal (essais).
    pub fn term(&self) -> &Term {
        &self.term
    }

    /// Colonnes et lignes de la grille.
    pub fn grid(&self) -> GridSize {
        self.grid
    }

    /// Lit ce que le programme a écrit et l'interprète ; `true` si l'écran
    /// a pu changer.
    fn pump(&mut self) -> bool {
        self.scratch.clear();
        self.session.read(&mut self.scratch, READ_PER_TURN);
        let mut changed = !self.scratch.is_empty();
        if changed {
            self.term.input(&self.scratch);
            // Le texte choisi a pu bouger : la sélection tombe.
            self.selection = None;
            self.selecting = false;
        }
        let answer = self.term.drain_responses();
        if !answer.is_empty() && !self.ended {
            self.session.write(&answer);
        }
        for event in self.term.drain_events() {
            if let TermEvent::Title(title) = event {
                let clean: String = title
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(MAX_TITLE)
                    .collect();
                if clean != self.title {
                    self.title.clone_from(&clean);
                    self.asks.push(ClientRequest::Title(clean));
                }
            }
        }
        if !self.ended && self.session.ended() {
            self.ended = true;
            self.term.input(ENDED);
            changed = true;
        }
        changed
    }

    /// Donne `bytes` au programme et ramène la vue à l'écran vivant.
    fn send(&mut self, bytes: &[u8]) {
        if bytes.is_empty() || self.ended {
            return;
        }
        self.session.write(bytes);
        self.term.scroll_display_to_bottom();
        self.selection = None;
    }

    fn resize(&mut self, size: Size, scale: Scale) {
        let metrics = Metrics::new(&self.regular, scale);
        self.metrics = Some(metrics);
        let grid = metrics.grid(scale.size(size));
        if grid != self.grid {
            self.grid = grid;
            self.term
                .resize(usize::from(grid.cols), usize::from(grid.rows));
            if !self.ended {
                self.session.resize(grid);
            }
        }
        self.selection = None;
        self.drawn.clear();
    }

    /// Ligne `at` du texte (historique puis écran).
    fn text_line(&self, at: usize) -> Option<&Line> {
        let history = self.term.scrollback();
        if self.term.modes().alt_screen {
            return self.term.grid().lines().get(at);
        }
        match at.checked_sub(history.len()) {
            Some(row) => self.term.grid().lines().get(row),
            None => history.get(history.len().saturating_sub(1).saturating_sub(at)),
        }
    }

    /// Ligne du texte de la rangée `row` de la vue.
    fn spot_row(&self, row: usize) -> usize {
        if self.term.modes().alt_screen {
            return row;
        }
        self.term
            .scrollback()
            .len()
            .saturating_sub(self.term.display_offset())
            .saturating_add(row)
    }

    /// Bornes ordonnées de la sélection.
    fn selected(&self) -> Option<(Spot, Spot)> {
        let (a, b) = self.selection?;
        Some(if a <= b { (a, b) } else { (b, a) })
    }

    /// Texte choisi : fins de ligne gardées sauf aux retours automatiques,
    /// espaces de fin retirés.
    pub fn selection_text(&self) -> Option<String> {
        let ((l0, c0), (l1, c1)) = self.selected()?;
        let mut out = String::new();
        for at in l0..=l1 {
            let Some(line) = self.text_line(at) else {
                break;
            };
            let from = if at == l0 { c0 } else { 0 };
            let to = if at == l1 {
                c1
            } else {
                line.len().saturating_sub(1)
            };
            let mut piece = String::new();
            for col in from..=to.min(line.len().saturating_sub(1)) {
                let cell = line.get(col);
                if cell.is_wide_continuation() {
                    continue;
                }
                piece.push(cell.c);
                if let Some(zw) = line.zerowidth(col) {
                    piece.push_str(zw);
                }
            }
            if at != l1 && line.wrapped {
                out.push_str(&piece);
            } else {
                out.push_str(piece.trim_end());
                if at != l1 {
                    out.push('\n');
                }
            }
        }
        Some(out)
    }

    fn copy(&mut self) {
        if let Some(text) = self.selection_text()
            && let Ok(mut clipboard) = self.clipboard.try_borrow_mut()
        {
            clipboard.write(text.as_bytes());
        }
    }

    fn paste(&mut self) {
        let mut text = Vec::new();
        let read = match self.clipboard.try_borrow_mut() {
            Ok(mut clipboard) => clipboard.read(&mut text, MAX_PASTE).is_ok(),
            Err(_) => false,
        };
        if !read {
            return;
        }
        let mut bytes = Vec::new();
        keys::paste(&mut bytes, &text, self.term.modes().bracketed_paste);
        self.send(&bytes);
    }

    /// Fait défiler la vue de `lines` (positif : vers l'historique).
    fn scroll(&mut self, lines: i32) {
        self.term
            .scroll_display(isize::try_from(lines).unwrap_or(0));
    }

    fn key(&mut self, key: Key, mods: Mods) {
        let page = i32::from(self.grid.rows.saturating_sub(1).max(1));
        match key {
            Key::Char(c) if mods.ctrl && mods.shift && c.eq_ignore_ascii_case(&'c') => self.copy(),
            Key::Char(c) if mods.ctrl && mods.shift && c.eq_ignore_ascii_case(&'v') => self.paste(),
            Key::PageUp if mods.shift => self.scroll(page),
            Key::PageDown if mods.shift => self.scroll(page.saturating_neg()),
            Key::Home if mods.shift => self.scroll(i32::MAX),
            Key::End if mods.shift => self.term.scroll_display_to_bottom(),
            _ => {
                let mut bytes = Vec::new();
                keys::key(&mut bytes, key, mods, self.term.modes().app_cursor_keys);
                self.send(&bytes);
            }
        }
    }

    /// Le programme veut-il la souris ? Maj la garde au terminal.
    fn reports_mouse(&self, mods: Mods) -> bool {
        self.term.modes().mouse != jaspe_vt::MouseMode::None && !mods.shift
    }

    fn report(&mut self, action: MouseAction, button: MouseButton, at: Point) {
        let Some(m) = self.metrics else {
            return;
        };
        let (col, row) = m.cell_at(m.scale.point(at), self.grid);
        let mut bytes = Vec::new();
        let modes = *self.term.modes();
        keys::mouse(
            &mut bytes,
            modes.mouse,
            modes.mouse_sgr,
            action,
            button,
            Mods::NONE,
            (col, row),
        );
        self.send(&bytes);
    }

    fn spot(&self, at: Point) -> Option<Spot> {
        let m = self.metrics?;
        let (col, row) = m.cell_at(m.scale.point(at), self.grid);
        Some((self.spot_row(row), col))
    }

    fn pointer(&mut self, input: Input) {
        let mods = Mods::NONE;
        match input {
            Input::PointerDown(at, Button::Primary) => {
                if self.reports_mouse(mods) {
                    self.held = Some(MouseButton::Left);
                    self.report(MouseAction::Press, MouseButton::Left, at);
                } else if let Some(spot) = self.spot(at) {
                    self.selection = Some((spot, spot));
                    self.selecting = true;
                }
            }
            Input::PointerDown(at, Button::Middle) => {
                if self.reports_mouse(mods) {
                    self.held = Some(MouseButton::Middle);
                    self.report(MouseAction::Press, MouseButton::Middle, at);
                } else {
                    self.paste();
                }
            }
            Input::PointerDown(at, Button::Secondary) if self.reports_mouse(mods) => {
                self.held = Some(MouseButton::Right);
                self.report(MouseAction::Press, MouseButton::Right, at);
            }
            Input::PointerMove(at) => {
                if self.selecting {
                    if let (Some(spot), Some((anchor, _))) = (self.spot(at), self.selection) {
                        self.selection = Some((anchor, spot));
                    }
                } else if self.reports_mouse(mods) {
                    let held = self.held;
                    self.report(
                        MouseAction::Move(held),
                        held.unwrap_or(MouseButton::Left),
                        at,
                    );
                }
            }
            Input::PointerUp(at, _) => {
                if self.selecting {
                    self.selecting = false;
                    // Un clic sans glisser ne choisit rien.
                    if self.selection.is_some_and(|(a, b)| a == b) {
                        self.selection = None;
                    }
                } else if let Some(button) = self.held.take() {
                    self.report(MouseAction::Release, button, at);
                }
            }
            Input::Wheel { at, dy, .. } => self.wheel(at, dy),
            _ => {}
        }
    }

    /// Molette : au programme qui suit la souris ; dans l'écran alternatif
    /// (vim, less), en flèches ; sinon, dans l'historique.
    fn wheel(&mut self, at: Point, dy: i32) {
        let step = int(font::CODE.line_height);
        self.wheel = self.wheel.saturating_add(dy);
        let lines = self.wheel.checked_div(step).unwrap_or(0);
        self.wheel = self.wheel.checked_rem(step).unwrap_or(0);
        if lines == 0 {
            return;
        }
        let up = lines < 0;
        for _ in 0..lines.unsigned_abs().min(64) {
            if self.reports_mouse(Mods::NONE) {
                let button = if up {
                    MouseButton::WheelUp
                } else {
                    MouseButton::WheelDown
                };
                self.report(MouseAction::Press, button, at);
            } else if self.term.modes().alt_screen {
                let mut bytes = Vec::new();
                let key = if up { Key::Up } else { Key::Down };
                keys::key(
                    &mut bytes,
                    key,
                    Mods::NONE,
                    self.term.modes().app_cursor_keys,
                );
                self.send(&bytes);
            } else {
                self.scroll(if up { 1 } else { -1 });
            }
        }
    }

    /// Dessine ce qui a changé (tout si `whole`) ; rend la zone dessinée,
    /// en unités.
    fn draw(&mut self, buffer: &mut Surface, look: Look, whole: bool) -> Rect {
        let Some(m) = self.metrics else {
            return Rect::EMPTY;
        };
        let whole = whole || self.look != Some(look);
        self.look = Some(look);
        let palette = terminal_palette(look.theme);
        let accent = color(app_palette(look.scheme, look.theme).get(Token::Accent));
        let selection = color(app_palette(look.scheme, look.theme).get(Token::Selection));
        let background = color(palette.background);
        let mut canvas = buffer.canvas();
        canvas.set_scale(Scale::ONE);
        let mut damage = Rect::EMPTY;
        if whole {
            canvas.fill_rect(canvas.bounds(), background);
            damage = canvas.bounds();
            self.drawn.clear();
            self.drawn_offset = None;
        }
        let snap = self.term.snapshot();
        let rows = snap.lines.len();
        self.drawn.resize(rows, None);
        let selected = self.selected();
        let first = self.spot_row(0);
        for (row, line) in snap.lines.iter().enumerate() {
            let cursor = snap
                .cursor
                .filter(|c| c.row == row)
                .map(|c| (c.col, snap.cursor_shape, self.focused));
            let at = first.saturating_add(row);
            let selected = selected.and_then(|((l0, c0), (l1, c1))| {
                (l0..=l1).contains(&at).then(|| {
                    let from = if at == l0 { c0 } else { 0 };
                    let to = if at == l1 {
                        c1
                    } else {
                        line.len().saturating_sub(1)
                    };
                    (from, to)
                })
            });
            let now = Drawn {
                line: line.clone(),
                cursor,
                selected,
            };
            if self
                .drawn
                .get(row)
                .is_some_and(|d| d.as_ref() == Some(&now))
            {
                continue;
            }
            let rect = self.draw_row(&mut canvas, &m, row, &now, &palette, accent, selection);
            damage = damage.union(&rect);
            if let Some(slot) = self.drawn.get_mut(row) {
                *slot = Some(now);
            }
        }
        if self.drawn_offset != Some(snap.display_offset) {
            self.drawn_offset = Some(snap.display_offset);
            let rect = self.draw_scrollbar(
                &mut canvas,
                &m,
                snap.display_offset,
                snap.scrollback_len,
                background,
                &look,
            );
            damage = damage.union(&rect);
        }
        units(&damage, m.scale)
    }

    /// Barre de défilement, dans la marge de droite, tant que la vue est
    /// dans l'historique.
    fn draw_scrollbar(
        &self,
        canvas: &mut Canvas<'_>,
        m: &Metrics,
        offset: usize,
        history: usize,
        background: Color,
        look: &Look,
    ) -> Rect {
        let width = canvas.width();
        let height = canvas.height();
        let lane = Rect::from_ltrb(int(width.saturating_sub(m.pad)), 0, int(width), int(height));
        canvas.fill_rect(lane, background);
        if offset == 0 || history == 0 {
            return lane;
        }
        let rows = usize::from(self.grid.rows);
        let total = history.saturating_add(rows).max(1);
        let span = |n: usize| -> i32 {
            let v = (n as u64)
                .saturating_mul(u64::from(height))
                .checked_div(total as u64)
                .unwrap_or(0);
            i32::try_from(v).unwrap_or(i32::MAX)
        };
        let top = span(history.saturating_sub(offset));
        let bottom = span(history.saturating_sub(offset).saturating_add(rows))
            .max(top.saturating_add(int(m.pad)));
        let thumb = Rect::from_ltrb(
            int(width
                .saturating_sub(m.pad / 2)
                .saturating_sub(m.stroke.saturating_mul(2))),
            top,
            int(width.saturating_sub(m.pad / 2)),
            bottom,
        );
        let bar = color(app_palette(look.scheme, look.theme).get(Token::BordureForte));
        canvas.fill_rect(thumb, bar);
        lane
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row(
        &mut self,
        canvas: &mut Canvas<'_>,
        m: &Metrics,
        row: usize,
        drawn: &Drawn,
        palette: &TerminalPalette,
        accent: Color,
        selection: Color,
    ) -> Rect {
        let line = &drawn.line;
        let cols = line.len();
        let origin = m.origin(0, row);
        let height = int(m.cell_h);
        let row_rect = Rect::from_origin_size(
            origin,
            Size::new(
                m.cell_w.saturating_mul(u32::try_from(cols).unwrap_or(0)),
                m.cell_h,
            ),
        );
        canvas.fill_rect(row_rect, color(palette.background));
        for col in 0..cols {
            let cell = *line.get(col);
            if cell.is_wide_continuation() {
                continue;
            }
            let span = if cell.is_wide() { 2 } else { 1 };
            let at = m.origin(col, row);
            let width = m.cell_w.saturating_mul(span);
            let rect = Rect::from_origin_size(at, Size::new(width, m.cell_h));
            let attrs = cell.style.attrs;
            let mut fg = resolve(cell.style.fg, palette.foreground, palette);
            let mut bg = resolve(cell.style.bg, palette.background, palette);
            if attrs.contains(Attrs::INVERSE) {
                core::mem::swap(&mut fg, &mut bg);
            }
            if attrs.contains(Attrs::DIM) {
                fg = half(fg, bg);
            }
            if drawn.selected.is_some_and(|(a, b)| (a..=b).contains(&col)) {
                bg = selection;
                fg = color(palette.foreground);
            }
            let cursor = drawn.cursor.filter(|c| c.0 == col);
            if let Some((_, CursorShape::Block, true)) = cursor {
                bg = accent;
                fg = color(palette.background);
            }
            if bg != color(palette.background) {
                canvas.fill_rect(rect, bg);
            }
            if !attrs.contains(Attrs::HIDDEN) {
                let baseline = Point::new(at.x, at.y.saturating_add(m.baseline));
                let bold = attrs.contains(Attrs::BOLD);
                match boxes::pieces(cell.c, rect, int(m.stroke)) {
                    Some(pieces) => {
                        for (piece, coverage) in pieces {
                            let tint = match coverage {
                                255 => fg,
                                128 => half(fg, bg),
                                a if a > 128 => half(fg, half(fg, bg)),
                                _ => half(bg, half(fg, bg)),
                            };
                            canvas.fill_rect(piece, tint);
                        }
                    }
                    None => self.glyph(canvas, m, cell, baseline, width, fg, bold),
                }
                if let Some(marks) = line.zerowidth(col) {
                    for c in marks.chars() {
                        self.glyph(
                            canvas,
                            m,
                            Cell::new(c, cell.style),
                            baseline,
                            width,
                            fg,
                            bold,
                        );
                    }
                }
                let stroke = int(m.stroke);
                if attrs.contains(Attrs::UNDERLINE) {
                    let y = baseline.y.saturating_add(stroke.saturating_mul(2));
                    canvas.fill_rect(
                        Rect::from_ltrb(rect.x0(), y, rect.x1(), y.saturating_add(stroke)),
                        fg,
                    );
                }
                if attrs.contains(Attrs::STRIKETHROUGH) {
                    let y = at.y.saturating_add(height / 2);
                    canvas.fill_rect(
                        Rect::from_ltrb(rect.x0(), y, rect.x1(), y.saturating_add(stroke)),
                        fg,
                    );
                }
            }
            if let Some((_, shape, focused)) = cursor {
                let s = int(m.stroke.saturating_mul(2));
                match (shape, focused) {
                    (CursorShape::Block, true) => {}
                    (CursorShape::Underline, _) => canvas.fill_rect(
                        Rect::from_ltrb(
                            rect.x0(),
                            rect.y1().saturating_sub(s),
                            rect.x1(),
                            rect.y1(),
                        ),
                        accent,
                    ),
                    (CursorShape::Beam, _) => canvas.fill_rect(
                        Rect::from_ltrb(
                            rect.x0(),
                            rect.y0(),
                            rect.x0().saturating_add(s),
                            rect.y1(),
                        ),
                        accent,
                    ),
                    // Fenêtre sans le clavier : le pavé n'est qu'un cadre.
                    (CursorShape::Block, false) => outline(canvas, rect, int(m.stroke), accent),
                }
            }
        }
        row_rect
    }

    /// Pose le glyphe de `cell` sur sa ligne de base ; un caractère que la
    /// police n'a pas devient une boîte vide.
    #[allow(clippy::too_many_arguments)]
    fn glyph(
        &mut self,
        canvas: &mut Canvas<'_>,
        m: &Metrics,
        cell: Cell,
        baseline: Point,
        width: u32,
        fg: Color,
        bold: bool,
    ) {
        if cell.c == ' ' {
            return;
        }
        let (id, font) = if bold {
            (BOLD_ID, &self.bold)
        } else {
            (REGULAR_ID, &self.regular)
        };
        match font.glyph_index(cell.c) {
            Some(g) => {
                if let Ok(Some(img)) = self.glyphs.glyph(id, font, g, m.px_per_em, 0) {
                    img.draw(canvas, baseline, fg);
                }
            }
            None if !cell.c.is_whitespace() => {
                let s = int(m.stroke);
                let top = baseline.y.saturating_sub(int(m.cell_h) / 2);
                let rect = Rect::from_ltrb(
                    baseline.x.saturating_add(s),
                    top,
                    baseline.x.saturating_add(int(width)).saturating_sub(s),
                    baseline.y,
                );
                outline(canvas, rect, s, fg);
            }
            None => {}
        }
    }
}

/// Cadre d'épaisseur `s` sur le bord intérieur de `r`.
fn outline(canvas: &mut Canvas<'_>, r: Rect, s: i32, c: Color) {
    canvas.fill_rect(
        Rect::from_ltrb(r.x0(), r.y0(), r.x1(), r.y0().saturating_add(s)),
        c,
    );
    canvas.fill_rect(
        Rect::from_ltrb(r.x0(), r.y1().saturating_sub(s), r.x1(), r.y1()),
        c,
    );
    canvas.fill_rect(
        Rect::from_ltrb(r.x0(), r.y0(), r.x0().saturating_add(s), r.y1()),
        c,
    );
    canvas.fill_rect(
        Rect::from_ltrb(r.x1().saturating_sub(s), r.y0(), r.x1(), r.y1()),
        c,
    );
}

/// Zone en pixels ramenée en unités (arrondie vers l'extérieur).
fn units(r: &Rect, scale: Scale) -> Rect {
    if r.is_empty() {
        return Rect::EMPTY;
    }
    let s = i32::from(scale.factor()).max(1);
    let ceil = |v: i32| v.saturating_add(s.saturating_sub(1)).div_euclid(s);
    Rect::from_ltrb(
        r.x0().div_euclid(s),
        r.y0().div_euclid(s),
        ceil(r.x1()),
        ceil(r.y1()),
    )
}

impl Client for Terminal {
    fn event(&mut self, event: ClientEvent, buffer: &mut Surface, look: Look) -> Rect {
        let mut whole = false;
        match event {
            ClientEvent::Resized(size) => {
                self.resize(size, buffer.scale());
                whole = true;
            }
            ClientEvent::Focused => self.focused = true,
            ClientEvent::CloseRequested => {}
            ClientEvent::Input(Input::Blur) => {
                self.focused = false;
                self.selecting = false;
                self.held = None;
            }
            ClientEvent::Input(Input::KeyDown(key, mods)) => self.key(key, mods),
            ClientEvent::Input(Input::Text(c)) => {
                let mut bytes = Vec::new();
                keys::text(&mut bytes, c);
                self.send(&bytes);
            }
            ClientEvent::Input(input) => self.pointer(input),
        }
        self.pump();
        self.draw(buffer, look, whole)
    }

    fn poll(&mut self, buffer: &mut Surface, look: Look) -> Rect {
        let changed = self.pump();
        if !changed && self.look == Some(look) {
            return Rect::EMPTY;
        }
        self.draw(buffer, look, false)
    }

    fn request(&mut self) -> Option<ClientRequest> {
        (!self.asks.is_empty()).then(|| self.asks.remove(0))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use jaspe_ui::MemoryClipboard;

    fn terminal(session: Box<dyn TermSession>) -> (Terminal, Rc<RefCell<MemoryClipboard>>) {
        let clipboard = Rc::new(RefCell::new(MemoryClipboard::default()));
        let t = Terminal::new(session, clipboard.clone()).unwrap();
        (t, clipboard)
    }

    #[test]
    fn metrics_follow_the_scale() {
        let font = Font::parse(MONO).unwrap();
        for k in 1..=3u8 {
            let m = Metrics::new(&font, Scale::new(k).unwrap());
            let s = u32::from(k);
            assert_eq!((m.cell_w, m.cell_h, m.pad), (8 * s, 20 * s, 8 * s));
            assert!(m.baseline > 0 && m.baseline < int(m.cell_h));
            // 80 × 24 cellules dans la taille demandée, à toute échelle.
            assert_eq!(
                m.grid(Scale::new(k).unwrap().size(SIZE)),
                GridSize { cols: 80, rows: 24 }
            );
        }
    }

    #[test]
    fn colors_of_the_256_palette() {
        let p = terminal_palette(jaspe_theme::Theme::Dark);
        let d = p.foreground;
        assert_eq!(
            resolve(jaspe_vt::Color::Indexed(1), d, &p),
            color(p.ansi[1])
        );
        assert_eq!(
            resolve(jaspe_vt::Color::Indexed(16), d, &p),
            Color::rgb(0, 0, 0)
        );
        assert_eq!(
            resolve(jaspe_vt::Color::Indexed(196), d, &p),
            Color::rgb(255, 0, 0)
        );
        assert_eq!(
            resolve(jaspe_vt::Color::Indexed(21), d, &p),
            Color::rgb(0, 0, 255)
        );
        assert_eq!(
            resolve(jaspe_vt::Color::Indexed(231), d, &p),
            Color::rgb(255, 255, 255)
        );
        assert_eq!(
            resolve(jaspe_vt::Color::Indexed(232), d, &p),
            Color::rgb(8, 8, 8)
        );
        assert_eq!(
            resolve(jaspe_vt::Color::Indexed(255), d, &p),
            Color::rgb(238, 238, 238)
        );
        assert_eq!(
            resolve(jaspe_vt::Color::Rgb(1, 2, 3), d, &p),
            Color::rgb(1, 2, 3)
        );
        assert_eq!(resolve(jaspe_vt::Color::Default, d, &p), color(d));
    }

    #[test]
    fn selection_text_joins_wrapped_lines_and_trims() {
        let (mut t, _) = terminal(Box::new(EchoSession::new()));
        t.term.resize(10, 4);
        t.grid = GridSize { cols: 10, rows: 4 };
        t.term.input(b"\x1b[H\x1b[2Jabcdefghijkl\r\nfin   \r\n");
        t.selection = Some(((0, 2), (2, 1)));
        assert_eq!(t.selection_text().unwrap(), "cdefghijkl\nfi");
        t.selection = Some(((1, 3), (0, 8)));
        assert_eq!(
            t.selection_text().unwrap(),
            "ijkl",
            "bornes dans l'autre sens, retour automatique joint"
        );
    }

    #[test]
    fn units_round_outward() {
        let r = Rect::from_ltrb(3, 5, 9, 10);
        assert_eq!(
            units(&r, Scale::new(2).unwrap()),
            Rect::from_ltrb(1, 2, 5, 5)
        );
        assert_eq!(units(&Rect::EMPTY, Scale::ONE), Rect::EMPTY);
    }
}
