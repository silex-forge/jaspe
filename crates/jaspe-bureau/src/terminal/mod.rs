//! « Terminal » : la grille d'un terminal VT/xterm ([`jaspe_vt`]) dessinée
//! avec la police à chasse fixe et la palette du terminal de Jaspe
//! (charte 2.5), devant le programme d'une [`TermSession`].
//!
//! | Geste | Effet |
//! |---|---|
//! | Frappe, Ctrl+lettre, Alt+lettre, flèches, AltGr, touches mortes | au programme, comme xterm |
//! | Ctrl+Maj+C | copier la sélection |
//! | Ctrl+Maj+V, clic du milieu | coller (encadré si le programme l'a demandé) |
//! | Maj+Page précédente / suivante | remonter ou redescendre l'historique d'une page moins une ligne |
//! | Molette, barre de défilement (clic, glisser) | de même ; trois lignes par cran, ou le nombre réglé |
//! | Maj+Début / Fin | haut de l'historique / écran vivant |
//! | Glisser, bouton principal | choisir du texte (Maj : même si le programme suit la souris) |
//!
//! Dans l'historique, une sortie du programme ne déplace pas la vue ; ce qui
//! est tapé pour lui la ramène en bas (deux réglages). L'historique est borné ([`HISTORY`],
//! [`HISTORY_BYTES`]) et effacé de la mémoire quand la fenêtre se ferme ou
//! quand le volume se verrouille ([`TermSession::shows_volume`]).
//!
//! La fenêtre suit sa taille : chaque changement donne au programme son
//! nouveau nombre de colonnes et de lignes. Quand le programme finit, la
//! fenêtre le dit et reste ouverte. Le rendu est opaque, sans animation ;
//! le curseur ne clignote que si les réglages le demandent ([`Options`]).

mod boxes;
pub mod keys;
mod options;
mod preview;
pub mod session;

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{self, RefCell};

use jaspe_desktop::Exposure;
use jaspe_desktop::{Client, ClientEvent, ClientRequest, Held, Look, Mouse, WHEEL_LINE};
use jaspe_geom::{Fixed, PanRect, Point, Rect, Scale, Size};
use jaspe_raster::{Canvas, Color, Surface};
use jaspe_text::{Font, GlyphCache};
use jaspe_theme::{Rgb, TerminalPalette, Token, app_palette, font, space, terminal_palette};
use jaspe_ui::{Button, Clipboard, Dir, DisplayList, Input, Item, Key, Mods};
use jaspe_vt::{Attrs, Cell, CursorShape, Line, Term, TermEvent};
use jaspe_widgets::scroll::{Extent, ScrollBar, WIDTH as BAR, bar_rect};
use jaspe_widgets::wipe;

use crate::monitor::Clock;
use keys::{MouseAction, MouseButton};
pub use options::Options;
pub(crate) use preview::Preview;
use session::Closed;
pub use session::{
    EchoSession, GridSize, Journal, JournalSession, MEMORY_JOURNAL_BYTES, MemoryJournal,
    TermSession,
};

/// Colonnes et lignes que la fenêtre demande à l'ouverture.
pub const COLS: u32 = 80;
/// Lignes à l'ouverture.
pub const ROWS: u32 = 24;
/// Lignes d'historique gardées, au plus, et sans autre réglage.
pub const HISTORY: usize = 2000;
/// Octets d'historique gardés, au plus : les 2 000 lignes d'une fenêtre de
/// 80 colonnes en prennent 2,6 Mio (16 octets par cellule) ; dans une fenêtre
/// plus large que 95 colonnes, cette borne vient la première. Un changement
/// de largeur en tient deux un instant : voir
/// [`Term::peak_bytes`].
pub const HISTORY_BYTES: usize = 3 << 20;
/// Octets qu'une fenêtre tient au plus, son image à part (celle-ci prend
/// quatre octets par pixel) : écrans, historique, ce que le dessin retient,
/// liens, titre, glyphes et tampon de lecture, tout caractère couvert
/// d'accents, changement de taille compris, quelles que soient les deux
/// formes. [`Metrics::grid`] y tient la grille.
pub const WINDOW_BYTES: usize = 42 << 20;
/// Ce que [`WINDOW_BYTES`] laisse au moteur et aux lignes du dessin.
const ENGINE: usize = WINDOW_BYTES - GLYPH_CACHE - READ_PER_TURN - HELD;
/// Ce que la fenêtre tient elle-même : sa structure, et quatre titres au
/// plus, le sien, celui qui attend le bureau, et les deux neufs qui les
/// remplacent.
const HELD: usize = size_of::<Terminal>() + 4 * TITLE_BYTES;
/// Ce qu'une rangée dessinée a de plus que sa ligne, comptée, elle, par
/// [`Term::peak_bytes`].
const DRAWN_ROW: usize = size_of::<Option<Drawn>>() - size_of::<Line>();
/// Colonnes et lignes d'une grille, au plus, chacune ; leur produit est
/// borné par [`ENGINE`]. La plus grande image, en plus petits caractères,
/// n'en demande pas tant.
const MAX_SIDE: u16 = 4096;
// La plus large des grilles tient au moins une ligne dans la borne.
const _: () = assert!(
    Term::max_rows(
        MAX_SIDE as usize,
        HISTORY,
        HISTORY_BYTES,
        ENGINE - MAX_SIDE as usize * DRAWN_ROW
    )
    .is_some()
);
/// Octets lus du programme par tour, au plus : un programme bavard ne
/// fige pas le bureau, il est lu en plusieurs tours.
pub const READ_PER_TURN: usize = 64 << 10;
/// Octets interprétés d'affilée : les réponses qu'ils demandent partent au
/// programme avant la suite. La demande la plus courte (trois octets) en
/// rapporte neuf : douze Kio au plus, loin sous [`jaspe_vt::Outbox::MAX_RESPONSES`],
/// donc aucune n'est perdue.
const CHUNK: usize = 4 << 10;
/// Octets collés, au plus.
pub const MAX_PASTE: usize = 64 << 10;
/// Octets d'une copie, au plus : la suite d'un choix plus long est laissée.
/// Tout l'historique en lettres d'Europe y tient.
pub const MAX_COPY: usize = 768 << 10;
// Copier et coller n'arrivent jamais pendant un changement de largeur : leur
// texte, et le presse-papiers qui double en le recevant, tiennent dans le
// second historique que la borne lui compte.
const _: () = assert!(4 * MAX_COPY <= HISTORY_BYTES && 2 * MAX_PASTE + 16 <= HISTORY_BYTES);
/// Caractères gardés du titre que le programme donne.
const MAX_TITLE: usize = 120;
/// Octets d'un titre, au plus.
const TITLE_BYTES: usize = 4 * MAX_TITLE;
/// Ce que la fenêtre dit quand la frappe se fait plus bas que la vue : le
/// premier qui tient en largeur. Un clic dessus redescend.
const BELOW: [&str; 2] = [" ↓ saisie plus bas ", "↓"];
/// Ce que la fenêtre dit quand le programme a fini.
const ENDED: &[u8] = "\r\n\x1b[0;2m[Programme terminé]\x1b[m\x1b[?25l".as_bytes();

/// Ce que la fenêtre dit à la place de ce que le verrouillage a effacé.
const LOCKED: &[u8] =
    "\x1b[0;2m[Fichiers verrouillés : le programme de cette fenêtre est fermé]\x1b[m".as_bytes();

/// Marge autour de la grille (unités), sauf à droite.
const PAD: u32 = space::S;
/// Marge de droite : un écart, puis la gouttière de la barre de défilement,
/// toujours réservée (la grille ne change pas quand la barre paraît).
const RIGHT: u32 = space::XS + BAR.unsigned_abs();
/// Police à chasse fixe (JetBrains Mono, charte 3.1).
pub(crate) static MONO: &[u8] = include_bytes!("../../../../assets/fonts/JetBrainsMono[wght].ttf");
/// Identifiants des deux graisses dans le cache de glyphes.
const REGULAR_ID: u32 = 0;
const BOLD_ID: u32 = 1;
/// Octets du cache de glyphes d'une fenêtre.
const GLYPH_CACHE: usize = 512 << 10;

/// Largeur d'une cellule en unités, à la taille de départ (13).
const CELL_W: u32 = cell(font::CODE.size).0;
/// Durée d'une phase du clignotement (ms) : allumé, puis éteint.
const BLINK_MS: u64 = 600;

/// Largeur et hauteur d'une cellule (unités) pour un texte de taille
/// `size` : l'avance de JetBrains Mono (600/1000 em) et l'interligne de la
/// charte, en proportion, arrondis.
const fn cell(size: u32) -> (u32, u32) {
    let base = font::CODE.size;
    (
        size.saturating_mul(6).saturating_add(5) / 10,
        size.saturating_mul(font::CODE.line_height)
            .saturating_add(base / 2)
            / base,
    )
}

/// Ce que les terminaux qui clignotent partagent avec le bureau : son
/// heure, et le prochain changement qu'il doit réveiller.
#[derive(Clone, Default)]
pub(crate) struct Blinker {
    pub(crate) clock: Clock,
    pub(crate) next: Rc<cell::Cell<Option<u64>>>,
}

impl Blinker {
    /// L'échéance du bureau à l'heure `now` : le changement attendu, ou le
    /// suivant s'il est échu (ce tour-ci le dessine).
    pub(crate) fn due(&self, now: u64) -> Option<u64> {
        let next = self.next.take()?;
        let late = now.checked_sub(next).map(|late| late % BLINK_MS);
        Some(late.map_or(next, |late| {
            now.saturating_add(BLINK_MS.saturating_sub(late))
        }))
    }
}

/// Zone cliente demandée : 80 × 24 cellules et la marge.
pub(crate) const SIZE: Size = Size::new(
    COLS * CELL_W + PAD + RIGHT,
    ROWS * font::CODE.line_height + 2 * PAD,
);
/// Plus petite zone cliente : 20 × 4 cellules.
pub(crate) const MIN: Size = Size::new(
    20 * CELL_W + PAD + RIGHT,
    4 * font::CODE.line_height + 2 * PAD,
);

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
    /// Marge de droite.
    right: u32,
    px_per_em: Fixed,
    /// Épaisseur d'un trait (soulignement, curseur).
    stroke: u32,
}

impl Metrics {
    fn new(font: &Font<'_>, scale: Scale, size: u32) -> Self {
        let s = u32::from(scale.factor());
        let (cell_w, cell_h) = cell(size);
        let size = size.saturating_mul(s);
        let cell_h = cell_h.saturating_mul(s);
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
            cell_w: cell_w.saturating_mul(s),
            cell_h,
            baseline: (room / 2).saturating_add(ascent),
            pad: PAD.saturating_mul(s),
            right: RIGHT.saturating_mul(s),
            px_per_em: Fixed::from_int(int(size)),
            stroke: s,
        }
    }

    /// Colonnes et lignes qui tiennent dans `size` pixels, et dans la part
    /// que [`WINDOW_BYTES`] laisse au moteur : au-delà, des lignes en moins,
    /// le bas de la fenêtre restant vide.
    fn grid(&self, size: Size) -> GridSize {
        let fit = |len: u32, end: u32, cell: u32| {
            let n = len
                .saturating_sub(self.pad.saturating_add(end))
                .checked_div(cell)
                .unwrap_or(0);
            u16::try_from(n.max(1)).unwrap_or(MAX_SIDE).min(MAX_SIDE)
        };
        let cols = fit(size.width, self.right, self.cell_w);
        // Vérifié à la compilation pour la plus large : jamais `None`.
        let rows = fit(size.height, self.pad, self.cell_h);
        let bytes = ENGINE.saturating_sub(usize::from(rows).saturating_mul(DRAWN_ROW));
        let most = Term::max_rows(cols.into(), HISTORY, HISTORY_BYTES, bytes).unwrap_or(1);
        GridSize {
            cols,
            rows: rows.min(u16::try_from(most).unwrap_or(u16::MAX)),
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

    /// Rectangle des cellules (pixels).
    fn cells(&self, grid: GridSize) -> Rect {
        let side = |cell: u32, n: u16| cell.saturating_mul(n.into());
        Rect::from_origin_size(
            self.origin(0, 0),
            Size::new(side(self.cell_w, grid.cols), side(self.cell_h, grid.rows)),
        )
    }

    /// Le point `p` (pixels) est-il sur la grille, à la marge près ? Dans une
    /// très grande fenêtre, le bas reste vide : rien n'y est à choisir.
    fn on_grid(&self, p: Point, grid: GridSize) -> bool {
        let (cells, pad) = (self.cells(grid), int(self.pad));
        Rect::from_ltrb(
            cells.x0().saturating_sub(pad),
            cells.y0().saturating_sub(pad),
            cells.x1().saturating_add(pad),
            cells.y1().saturating_add(pad),
        )
        .contains(p)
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
    /// La marque [`BELOW`] est posée dessus.
    marked: bool,
}

/// Ce que la fenêtre garde d'un titre donné par le programme, dans un tampon
/// à sa taille : [`TITLE_BYTES`] au plus, si longue que soit la chaîne.
fn clean_title(title: &str) -> String {
    let kept = || (title.chars()).filter(|c| !c.is_control()).take(MAX_TITLE);
    let mut clean = String::with_capacity(kept().map(char::len_utf8).sum());
    clean.extend(kept());
    clean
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
    /// Taille de la zone cliente (unités).
    size: Size,
    bar: ScrollBar,
    /// Barre de défilement dessinée la dernière fois.
    drawn_bar: Option<(Extent, ScrollBar)>,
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
    /// Lignes par cran des réglages : de quoi retrouver les crans.
    lines: Rc<cell::Cell<u8>>,
    /// Les réglages, partagés avec le bureau, et ceux déjà appliqués.
    options: Rc<cell::Cell<Options>>,
    applied: Options,
    blinker: Blinker,
    /// Début de la première phase allumée (ms) : la dernière frappe.
    lit_from: u64,
    /// Le curseur était allumé au dernier dessin.
    lit: bool,
    /// De quoi relancer un programme à l'ouverture du volume.
    spawn: Option<Rc<RefCell<crate::SpawnProgram>>>,
    ended: bool,
    /// Volume verrouillé : [`Closed`] tient la place du programme.
    closed: bool,
    title: String,
    /// Le titre à donner à la fenêtre, le dernier seul.
    retitle: Option<String>,
    /// Une frappe est partie au programme alors que la vue était remontée :
    /// ce qu'il en montre est plus bas.
    typed_below: bool,
    scratch: Vec<u8>,
    /// Ce que la fenêtre montre sans programme ([`Terminal::with_help`]).
    shows: u8,
}

impl Terminal {
    /// Terminal devant `session`, qui copie et colle par `clipboard`.
    /// `None` si la police embarquée est illisible (binaire abîmé).
    pub fn new(
        session: Box<dyn TermSession>,
        clipboard: Rc<RefCell<dyn Clipboard>>,
    ) -> Option<Self> {
        let font = Font::parse(MONO).ok()?;
        let mut term = Term::new(
            usize::try_from(COLS).unwrap_or(80),
            usize::try_from(ROWS).unwrap_or(24),
            HISTORY,
        );
        term.limit_scrollback_bytes(HISTORY_BYTES);
        Some(Self {
            term,
            session,
            regular: font.with_weight(400),
            bold: font.with_weight(600),
            glyphs: GlyphCache::new(GLYPH_CACHE),
            metrics: None,
            grid: GridSize::default(),
            drawn: Vec::new(),
            size: Size::new(0, 0),
            bar: ScrollBar::default(),
            drawn_bar: None,
            look: None,
            clipboard,
            focused: false,
            selection: None,
            selecting: false,
            held: None,
            wheel: 0,
            lines: Rc::new(cell::Cell::new(Mouse::default().lines)),
            options: Rc::default(),
            applied: Options::default(),
            blinker: Blinker::default(),
            lit_from: 0,
            lit: true,
            spawn: None,
            ended: false,
            closed: false,
            title: String::new(),
            retitle: None,
            typed_below: false,
            scratch: Vec::new(),
            shows: 0,
        })
    }

    /// La molette suit `lines`, les lignes par cran des réglages.
    #[must_use]
    pub fn with_wheel(mut self, lines: Rc<cell::Cell<u8>>) -> Self {
        self.lines = lines;
        self
    }

    /// La fenêtre suit `options`, les réglages du Terminal, et réveille le
    /// bureau par `blinker` quand son curseur clignote.
    #[must_use]
    pub(crate) fn with_options(
        mut self,
        options: Rc<cell::Cell<Options>>,
        blinker: Blinker,
    ) -> Self {
        self.options = options;
        self.blinker = blinker;
        self
    }

    /// Applique les réglages s'ils ont changé ; `true` : tout est à
    /// redessiner.
    fn follow_options(&mut self) -> bool {
        let options = self.options.get();
        let before = core::mem::replace(&mut self.applied, options);
        if options == before {
            return false;
        }
        self.term.set_default_cursor_shape(options.cursor);
        if options.history != before.history {
            self.term.limit_scrollback_lines(options.history);
            // Des lignes ont pu partir d'au-dessus : les rangs ont bougé.
            self.selection = None;
            self.selecting = false;
        }
        if let Some(m) = self.metrics
            && options.size != before.size
        {
            self.resize(self.size, m.scale);
        }
        true
    }

    /// L'apparence sous laquelle dessiner : le thème des réglages l'emporte.
    fn dressed(&self, look: Look) -> Look {
        Look {
            theme: self.applied.theme.unwrap_or(look.theme),
            ..look
        }
    }

    /// Le curseur est-il allumé ? Clignotant, le bureau est aussi réveillé
    /// au prochain changement.
    fn blink(&self) -> bool {
        let clock = self.blinker.clock.get();
        let Some(now) = clock
            .filter(|_| self.applied.blink && self.focused && self.term.modes().cursor_visible)
        else {
            return true;
        };
        let since = now.saturating_sub(self.lit_from);
        let left = BLINK_MS.saturating_sub(since % BLINK_MS);
        let next = now.saturating_add(left);
        let sooner = self.blinker.next.get().map_or(next, |n| n.min(next));
        self.blinker.next.set(Some(sooner));
        (since / BLINK_MS).is_multiple_of(2)
    }

    /// Un dessin montrerait-il autre chose que le dernier (aperçu) ?
    fn stale(&self) -> bool {
        self.options.get() != self.applied || self.blink() != self.lit
    }

    /// Le programme que la fenêtre relance à l'ouverture du volume.
    #[must_use]
    pub fn with_program(mut self, spawn: Rc<RefCell<crate::SpawnProgram>>) -> Self {
        self.spawn = Some(spawn);
        self
    }

    /// Le terminal (essais).
    pub fn term(&self) -> &Term {
        &self.term
    }

    /// Ce que cette fenêtre montre à la place d'un programme, pour choisir
    /// son aide ([`Client::help_variant`]) ; 0 : un programme.
    #[must_use]
    pub(crate) fn with_help(mut self, shows: u8) -> Self {
        self.shows = shows;
        self
    }

    /// Colonnes et lignes de la grille.
    pub fn grid(&self) -> GridSize {
        self.grid
    }

    /// Lit ce que le programme a écrit et l'interprète ; `true` si l'écran
    /// a pu changer.
    fn pump(&mut self) -> bool {
        // Toute la place d'un tour, demandée une fois : la session n'a
        // qu'elle, et ce que le programme écrit n'en sort pas.
        self.scratch
            .reserve_exact(READ_PER_TURN.saturating_sub(self.scratch.len()));
        self.scratch.resize(READ_PER_TURN, 0);
        let read = self.session.read(&mut self.scratch).min(READ_PER_TURN);
        let mut changed = read > 0;
        if changed {
            let said = self.scratch.get(..read).unwrap_or_default();
            for part in said.chunks(CHUNK) {
                self.term.input(part);
                let answer = self.term.drain_responses();
                if !answer.is_empty() && !self.ended {
                    self.session.write(&answer);
                }
            }
            wipe(&mut self.scratch);
            if self.applied.follow_output {
                self.term.scroll_display_to_bottom();
            }
            // Le texte choisi a pu bouger : la sélection tombe.
            self.selection = None;
            self.selecting = false;
        }
        for event in self.term.drain_events() {
            let text = match event {
                TermEvent::Title(title) => {
                    // Chaque copie est à sa taille d'emblée, et effacée.
                    let mut clean = clean_title(&title);
                    if clean != self.title {
                        let old = self.retitle.replace(clean.clone());
                        wipe(&mut old.unwrap_or_default().into_bytes());
                        core::mem::swap(&mut self.title, &mut clean);
                    }
                    wipe(&mut clean.into_bytes());
                    title
                }
                TermEvent::SetClipboard(text) => text,
                _ => continue,
            };
            wipe(&mut text.into_bytes());
        }
        if !self.ended && self.session.ended() {
            self.ended = true;
            self.term.input(ENDED);
            changed = true;
        }
        changed
    }

    /// Donne `bytes` au programme et ramène la vue à l'écran vivant (sauf
    /// réglage contraire).
    fn send(&mut self, bytes: &[u8]) {
        if bytes.is_empty() || self.ended {
            return;
        }
        self.session.write(bytes);
        if self.applied.follow_keys {
            self.term.scroll_display_to_bottom();
        }
        self.typed_below = self.looks_up();
        self.lit_from = self.blinker.clock.get().unwrap_or(0);
        self.selection = None;
    }

    /// La vue est-elle remontée dans l'historique ?
    fn looks_up(&self) -> bool {
        self.term.display_offset() > 0 && !self.term.modes().alt_screen
    }

    /// Le texte et la place (pixels) de la marque qui dit que la frappe est
    /// plus bas, au bout de la dernière rangée ; `None` : rien à dire.
    fn mark(&self) -> Option<(&'static str, Rect)> {
        let m = self
            .metrics
            .filter(|_| self.typed_below && self.looks_up())?;
        let wide = |text: &str| u16::try_from(text.chars().count()).unwrap_or(u16::MAX);
        let fits = |text: &&str| wide(text) <= self.grid.cols;
        let text = BELOW.into_iter().find(fits)?;
        let from = self.grid.cols.saturating_sub(wide(text));
        let row = self.grid.rows.saturating_sub(1);
        let width = m.cell_w.saturating_mul(wide(text).into());
        let at = m.origin(from.into(), row.into());
        Some((text, Rect::from_origin_size(at, Size::new(width, m.cell_h))))
    }

    fn resize(&mut self, size: Size, scale: Scale) {
        let metrics = Metrics::new(&self.regular, scale, self.applied.size);
        self.metrics = Some(metrics);
        self.size = size;
        let grid = metrics.grid(scale.size(size));
        // Avant de redécouper : la copie de l'écran ne s'ajoute pas au pic.
        self.drawn = Vec::new();
        if grid != self.grid {
            self.grid = grid;
            self.term
                .resize(usize::from(grid.cols), usize::from(grid.rows));
            if !self.ended {
                self.session.resize(grid);
            }
        }
        self.selection = None;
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
    /// espaces de fin retirés, [`MAX_COPY`] octets au plus.
    pub fn selection_text(&self) -> Option<String> {
        let ((l0, c0), (l1, c1)) = self.selected()?;
        // Toute la place d'avance : en grandissant, le texte laisserait des
        // copies de lui-même.
        let mut len = 0usize;
        for line in (l0..=l1).map_while(|at| self.text_line(at)) {
            for col in 0..line.len() {
                len = len
                    .saturating_add(line.get(col).c.len_utf8())
                    .saturating_add(line.zerowidth(col).map_or(0, str::len));
            }
            len = len.saturating_add(1);
        }
        let mut out = String::with_capacity(len.min(MAX_COPY));
        'text: for at in l0..=l1 {
            let Some(line) = self.text_line(at) else {
                break;
            };
            let from = if at == l0 { c0 } else { 0 };
            let to = if at == l1 {
                c1
            } else {
                line.len().saturating_sub(1)
            };
            let start = out.len();
            for col in from..=to.min(line.len().saturating_sub(1)) {
                let cell = line.get(col);
                if cell.is_wide_continuation() {
                    continue;
                }
                let marks = line.zerowidth(col).unwrap_or_default();
                let more = cell.c.len_utf8().saturating_add(marks.len());
                // Une place reste pour la fin de ligne.
                if out.len().saturating_add(more) >= MAX_COPY {
                    break 'text;
                }
                out.push(cell.c);
                out.push_str(marks);
            }
            if at == l1 || !line.wrapped {
                let end = out.get(start..).map_or(0, |piece| piece.trim_end().len());
                out.truncate(start.saturating_add(end));
                if at != l1 {
                    out.push('\n');
                }
            }
        }
        Some(out)
    }

    fn copy(&mut self) {
        let Some(text) = self.selection_text() else {
            return;
        };
        let mut text = text.into_bytes();
        if let Ok(mut clipboard) = self.clipboard.try_borrow_mut() {
            if self.session.shows_volume() {
                clipboard.write_from_volume(&text);
            } else {
                clipboard.write(&text);
            }
        }
        wipe(&mut text);
    }

    fn paste(&mut self) {
        let mut text = Vec::new();
        let read = match self.clipboard.try_borrow_mut() {
            Ok(mut clipboard) => clipboard.read(&mut text, MAX_PASTE).is_ok(),
            Err(_) => false,
        };
        if read {
            // Le cadre du collage tient dans seize octets.
            let mut bytes = Vec::with_capacity(text.len().saturating_add(16));
            keys::paste(&mut bytes, &text, self.term.modes().bracketed_paste);
            self.send(&bytes);
            wipe(&mut bytes);
        }
        wipe(&mut text);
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

    /// Le programme veut-il la souris ? Maj la garde au terminal, une vue
    /// remontée dans l'historique aussi : ce qui est sous le pointeur n'est
    /// alors pas l'écran du programme.
    fn reports_mouse(&self, mods: Mods) -> bool {
        self.term.modes().mouse != jaspe_vt::MouseMode::None
            && !mods.shift
            && (self.term.display_offset() == 0 || self.term.modes().alt_screen)
    }

    fn report(&mut self, action: MouseAction, button: MouseButton, at: Point) {
        let Some(m) = self.metrics else {
            return;
        };
        let p = m.scale.point(at);
        // Un bouton tenu se suit jusqu'hors de la grille, ramené au bord ;
        // rien d'autre n'y est rapporté.
        let held = matches!(action, MouseAction::Release | MouseAction::Move(Some(_)));
        if !held && !m.on_grid(p, self.grid) {
            return;
        }
        let (col, row) = m.cell_at(p, self.grid);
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
        if self.on_bar(input) {
            return;
        }
        if let (Input::PointerDown(at, button), Some(m)) = (input, self.metrics) {
            let p = m.scale.point(at);
            if button == Button::Primary && self.mark().is_some_and(|(_, r)| r.contains(p)) {
                self.term.scroll_display_to_bottom();
                return;
            }
            // Sous une grille bornée, il n'y a pas de texte : rien ne répond,
            // pas même le collage du bouton du milieu.
            if !m.on_grid(p, self.grid) {
                return;
            }
        }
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

    /// Molette : au programme qui suit la souris (un rapport par cran, quel
    /// que soit le nombre de lignes réglé) ;
    /// dans l'écran alternatif (vim, less), en flèches ; sinon, dans
    /// l'historique.
    fn wheel(&mut self, at: Point, dy: i32) {
        let reported = self.reports_mouse(Mods::NONE);
        let step = if reported {
            i32::from(self.lines.get().max(1)).saturating_mul(WHEEL_LINE)
        } else {
            int(font::CODE.line_height)
        };
        self.wheel = self.wheel.saturating_add(dy);
        let steps = self.wheel.checked_div(step).unwrap_or(0);
        self.wheel = self.wheel.checked_rem(step).unwrap_or(0);
        if steps == 0 {
            return;
        }
        let alt = self.term.modes().alt_screen;
        if !reported && !alt {
            self.scroll(steps.saturating_neg());
            return;
        }
        let up = steps < 0;
        for _ in 0..steps.unsigned_abs().min(64) {
            if reported {
                let button = if up {
                    MouseButton::WheelUp
                } else {
                    MouseButton::WheelDown
                };
                self.report(MouseAction::Press, button, at);
            } else {
                let mut bytes = Vec::new();
                let key = if up { Key::Up } else { Key::Down };
                keys::key(
                    &mut bytes,
                    key,
                    Mods::NONE,
                    self.term.modes().app_cursor_keys,
                );
                self.send(&bytes);
            }
        }
    }

    /// Ce que la barre de défilement montre, en lignes.
    fn extent(&self) -> Extent {
        let lines = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
        let view = i32::from(self.grid.rows);
        if self.term.modes().alt_screen {
            return Extent {
                view,
                content: i64::from(view),
                offset: 0,
            };
        }
        let history = self.term.scrollback().len();
        Extent {
            view,
            content: lines(history).saturating_add(i64::from(view)),
            offset: lines(history.saturating_sub(self.term.display_offset())),
        }
    }

    /// Place de la barre (unités), au bord droit de la fenêtre.
    fn bar_rect(&self) -> Rect {
        bar_rect(Rect::from_origin_size(Point::ORIGIN, self.size), Dir::Ltr)
    }

    /// Met en haut de la vue la ligne `to`, comptée comme [`Extent::offset`].
    fn show_from(&mut self, to: i64) {
        let up = self.extent().offset.saturating_sub(to);
        self.term
            .scroll_display(isize::try_from(up).unwrap_or(isize::MAX));
    }

    /// Donne `input` à la barre de défilement ; `true` si elle le garde (ni
    /// texte choisi, ni rapport au programme).
    fn on_bar(&mut self, input: Input) -> bool {
        let (rect, e) = (self.bar_rect(), self.extent());
        let over = |at: Point| e.overflows() && rect.contains(at);
        match input {
            Input::PointerDown(at, button) if over(at) => {
                if button == Button::Primary
                    && let Some(to) = self.bar.press(rect, e, at)
                {
                    self.show_from(to);
                }
                true
            }
            Input::PointerMove(at) => {
                if let Some(to) = self.bar.drag(rect, e, at) {
                    self.show_from(to);
                    return true;
                }
                // Un texte qu'on choisit ou un bouton tenu passe par-dessus.
                let free = !self.selecting && self.held.is_none();
                self.bar.hover(rect, e, free.then_some(at));
                free && over(at)
            }
            Input::PointerUp(..) if self.bar.grabbed() => {
                self.bar.release();
                true
            }
            Input::PointerLeave => {
                self.bar.hover(rect, e, None);
                false
            }
            _ => false,
        }
    }

    /// Efface de la mémoire ce que la fenêtre a montré : écran, historique,
    /// titre, octets lus du programme, glyphes.
    fn forget(&mut self) {
        self.term.forget();
        self.glyphs.forget();
        wipe(&mut self.scratch);
        wipe(&mut core::mem::take(&mut self.title).into_bytes());
        wipe(&mut self.retitle.take().unwrap_or_default().into_bytes());
        self.typed_below = false;
        self.selection = None;
        self.selecting = false;
        self.drawn.clear();
    }

    /// La vue a défilé : déplace les pixels des rangées déjà dessinées plutôt
    /// que de les redessiner, et rend la zone déplacée. `first` : la première
    /// ligne en vue.
    fn follow_scroll(
        &mut self,
        canvas: &mut Canvas<'_>,
        m: &Metrics,
        first: usize,
    ) -> Option<Rect> {
        let rows = self.drawn.len();
        let was = |row: usize| self.drawn.get(row).and_then(Option::as_ref);
        let same = |old: usize, new: usize| {
            was(old).map(|d| &d.line) == self.text_line(first.saturating_add(new))
        };
        // Une rangée changée qui montre quelque chose dit d'où elle vient
        // (une rangée vide viendrait de partout) : la première, ou la
        // dernière quand la première n'était pas en vue.
        let changed = |row: &usize| {
            !same(*row, *row)
                && self
                    .text_line(first.saturating_add(*row))
                    .is_some_and(|l| l.cells().iter().any(|c| c.c != ' '))
        };
        let source = |probe: usize| {
            let from = (0..rows).find(|&old| same(old, probe))?;
            Some((probe, from))
        };
        let (probe, from) = (0..rows)
            .find(changed)
            .and_then(source)
            .or_else(|| (0..rows).rfind(changed).and_then(source))?;
        // Le bloc déplacé : les rangées `old` qui restent dans la vue.
        let (up, by) = (from > probe, from.abs_diff(probe));
        let kept = rows.saturating_sub(by);
        let block = if up { by } else { 0 };
        let cols = was(from)?.line.len();
        let size = |n: usize, side: u32| side.saturating_mul(u32::try_from(n).unwrap_or(0));
        let area = Rect::from_origin_size(
            m.origin(0, block),
            Size::new(size(cols, m.cell_w), size(kept, m.cell_h)),
        );
        let dy = m.origin(0, probe).y.saturating_sub(m.origin(0, from).y);
        canvas.move_rows(area, dy);
        if up {
            self.drawn.rotate_left(by);
            self.drawn.iter_mut().skip(kept).for_each(|d| *d = None);
        } else {
            self.drawn.rotate_right(by);
            self.drawn.iter_mut().take(by).for_each(|d| *d = None);
        }
        Some(area.translate(0, dy))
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
        // `accent_bord`, l'accent des traits : lui seul se voit sur fond clair.
        let accent = color(app_palette(look.scheme, look.theme).get(Token::AccentBord));
        let selection = color(app_palette(look.scheme, look.theme).get(Token::Selection));
        let background = color(palette.background);
        let mut canvas = buffer.canvas();
        canvas.set_scale(Scale::ONE);
        let mut damage = Rect::EMPTY;
        if whole {
            canvas.fill_rect(canvas.bounds(), background);
            damage = canvas.bounds();
            self.drawn.clear();
            self.drawn_bar = None;
        }
        self.lit = self.blink();
        let lit = self.lit;
        // Ligne à ligne, sans copie de l'écran : [`Term::peak_bytes`] compte
        // trois écrans, les deux du moteur et ce que `drawn` retient.
        let rows = self.term.grid().lines().len();
        self.drawn.resize(rows, None);
        // Revenue en bas, la vue montre la frappe : la marque est oubliée.
        self.typed_below &= self.looks_up();
        let mark = self.mark();
        let selected = self.selected();
        let first = self.spot_row(0);
        let under = self.term.cursor();
        let under_row = if self.term.modes().alt_screen {
            under.row
        } else {
            under.row.saturating_add(self.term.display_offset())
        };
        let shown = lit && self.term.modes().cursor_visible;
        if let Some(moved) = self.follow_scroll(&mut canvas, &m, first) {
            damage = damage.union(&moved);
        }
        for row in 0..rows {
            let cursor = (shown && under_row == row).then_some((
                under.col,
                self.term.cursor_shape(),
                self.focused,
            ));
            let at = first.saturating_add(row);
            let Some(line) = self.text_line(at) else {
                continue;
            };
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
            let marked = mark.is_some() && row.saturating_add(1) == rows;
            let same = |d: &Drawn| {
                (d.cursor, d.selected, d.marked) == (cursor, selected, marked) && d.line == *line
            };
            if self
                .drawn
                .get(row)
                .and_then(Option::as_ref)
                .is_some_and(same)
            {
                continue;
            }
            let now = Drawn {
                line: line.clone(),
                cursor,
                selected,
                marked,
            };
            let rect = self.draw_row(&mut canvas, &m, row, &now, &palette, accent, selection);
            if let Some((text, place)) = mark.filter(|_| marked) {
                self.draw_mark(
                    &mut canvas,
                    &m,
                    text,
                    place,
                    accent,
                    color(palette.background),
                );
            }
            damage = damage.union(&rect);
            if let Some(slot) = self.drawn.get_mut(row) {
                *slot = Some(now);
            }
        }
        let bar = (self.extent(), self.bar);
        if self.drawn_bar != Some(bar) {
            self.drawn_bar = Some(bar);
            let rect = self.draw_bar(&mut canvas, m.scale, bar.0, background, &look);
            damage = damage.union(&rect);
        }
        units(&damage, m.scale)
    }

    /// Pose la marque `text` dans `place` (pixels), sur la dernière rangée.
    fn draw_mark(
        &mut self,
        canvas: &mut Canvas<'_>,
        m: &Metrics,
        text: &str,
        place: Rect,
        ground: Color,
        ink: Color,
    ) {
        canvas.fill_rect(place, ground);
        let mut at = Point::new(place.x0(), place.y0().saturating_add(m.baseline));
        for c in text.chars() {
            let cell = Cell::new(c, jaspe_vt::Style::default());
            self.glyph(canvas, m, cell, at, m.cell_w, ink, true);
            at.x = at.x.saturating_add(int(m.cell_w));
        }
    }

    /// Dessine la barre de défilement, celle des autres fenêtres
    /// ([`ScrollBar`]), si l'historique n'est pas vide ; rend sa zone, en
    /// pixels.
    fn draw_bar(
        &self,
        canvas: &mut Canvas<'_>,
        scale: Scale,
        e: Extent,
        background: Color,
        look: &Look,
    ) -> Rect {
        let rect = self.bar_rect();
        let mut items = DisplayList::new();
        if e.overflows() {
            self.bar.paint(&mut items, rect, e, Dir::Ltr);
        }
        let palette = app_palette(look.scheme, look.theme);
        canvas.set_scale(scale);
        canvas.fill_rect(rect, background);
        for item in items.items() {
            match *item {
                Item::Rect { rect, color: c } => canvas.fill_rect(rect, color(palette.get(c))),
                Item::Pan {
                    rect,
                    pan,
                    color: c,
                } => canvas.fill_pan(&PanRect::new(rect, u32::from(pan)), color(palette.get(c))),
                _ => {}
            }
        }
        canvas.set_scale(Scale::ONE);
        scale.rect(&rect)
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
        #[cfg(test)]
        tests::ROWS.set(tests::ROWS.get().saturating_add(1));
        // Une rangée ne dépend que de sa ligne : un signe plus haut qu'elle
        // ne déborde pas sur la voisine.
        canvas.set_clip(jaspe_geom::PanRect::plain(row_rect));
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
        canvas.reset_clip();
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
    /// Ce qu'un programme affiche. Une saisie sans écho n'est pas à l'écran.
    fn exposure(&self) -> Exposure {
        Exposure::Shareable
    }

    fn event(&mut self, event: ClientEvent, buffer: &mut Surface, look: Look) -> Rect {
        let mut whole = self.follow_options();
        match event {
            ClientEvent::Resized(size) => {
                self.resize(size, buffer.scale());
                whole = true;
            }
            ClientEvent::Focused => {
                self.focused = true;
                self.lit_from = self.blinker.clock.get().unwrap_or(0);
            }
            ClientEvent::CloseRequested => {}
            ClientEvent::Input(Input::Blur) => {
                self.focused = false;
                self.selecting = false;
                self.held = None;
                self.bar = ScrollBar::default();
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
        self.draw(buffer, self.dressed(look), whole)
    }

    fn poll(&mut self, buffer: &mut Surface, look: Look) -> Rect {
        let whole = self.follow_options();
        let changed = self.pump();
        let look = self.dressed(look);
        if !whole && !changed && self.look == Some(look) && self.blink() == self.lit {
            return Rect::EMPTY;
        }
        self.draw(buffer, look, whole)
    }

    fn request(&mut self) -> Option<ClientRequest> {
        self.retitle.take().map(ClientRequest::Title)
    }

    /// Verrouillé, le programme est fermé, avec ce qu'il avait encore à dire ;
    /// à l'ouverture, un neuf prend sa place, sauf s'il avait déjà fini.
    fn volume_locked(&mut self, locked: bool, buffer: &mut Surface, look: Look) -> Rect {
        if locked == self.closed || !self.shows_volume() {
            return Rect::EMPTY;
        }
        self.closed = locked;
        if locked {
            self.session = Box::new(Closed);
        }
        self.forget();
        self.held = None;
        if locked {
            self.term.input(LOCKED);
        } else if !self.ended {
            let spawn = self.spawn.as_ref().and_then(|s| s.try_borrow_mut().ok());
            if let Some(session) = spawn.and_then(|mut spawn| spawn()) {
                self.session = session;
                self.session.resize(self.grid);
                // Un vrai programme : l'aide du Terminal convient, même si la
                // fenêtre montrait autre chose avant.
                self.shows = 0;
            } else {
                self.ended = true;
                self.term.input(ENDED);
            }
        }
        self.draw(buffer, self.dressed(look), true)
    }

    fn shows_volume(&self) -> bool {
        self.session.shows_volume()
    }

    fn help_variant(&self) -> u8 {
        self.shows
    }

    fn held(&self, marks: &mut dyn FnMut(&str)) -> Option<Held> {
        let mut held = Held {
            terminals: 1,
            ..Held::default()
        };
        let drawn = self.drawn.iter().flatten().map(|d| &d.line);
        for line in self.term.every_line().chain(drawn) {
            held.lines = held.lines.saturating_add(1);
            held.cells = held.cells.saturating_add(line.len());
            held.bytes = held.bytes.saturating_add(line.buffers());
            for text in line.marks() {
                held.marked = held.marked.saturating_add(1);
                held.mark_bytes = held.mark_bytes.saturating_add(text.len());
                marks(text);
            }
        }
        Some(held)
    }
}

/// Fenêtre fermée : rien de ce qu'elle a montré ne reste en mémoire.
impl Drop for Terminal {
    fn drop(&mut self) {
        self.forget();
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
            let m = Metrics::new(&font, Scale::new(k).unwrap(), 13);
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

    /// Un choix plus long que [`MAX_COPY`] perd sa fin, jamais son début, et
    /// son tampon n'a pas grandi.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "300 000 caractères ; sur l'hôte ; sous Miri, selection_text_joins_wrapped_lines_and_trims parcourt la même boucle"
    )]
    fn a_copy_is_bounded() {
        let (mut t, _) = terminal(Box::new(EchoSession::new()));
        t.term.resize(1000, 4);
        t.term.input("𝐀".repeat(300_000).as_bytes());
        t.selection = Some(((0, 0), (usize::MAX, 0)));
        let text = t.selection_text().unwrap();
        assert!(text.len() <= MAX_COPY && text.len() > MAX_COPY - 8);
        assert!(text.capacity() <= MAX_COPY && text.starts_with("𝐀𝐀"));
    }

    /// Un long titre ne garde que ce qu'il montre : ni celui de la fenêtre ni
    /// celui qui attend le bureau n'a la place de la chaîne reçue.
    #[test]
    fn a_long_title_keeps_no_more_than_it_shows() {
        let mut w = Win::new(0);
        w.says(&std::format!("\x1b]0;\u{85}{}\x07", "é".repeat(1000)));
        let waiting = w.t.retitle.clone().unwrap();
        assert_eq!(waiting, "é".repeat(MAX_TITLE));
        assert_eq!(w.t.title.capacity(), waiting.len());
        assert_eq!(w.t.retitle.as_ref().unwrap().capacity(), waiting.len());
        w.says(&std::format!("\x1b]0;{}\x07", "𝐀".repeat(1000)));
        assert_eq!(w.t.title.capacity(), 4 * MAX_TITLE);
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

    /// Ce que la fenêtre et son programme d'essai se disent.
    #[derive(Default)]
    struct Talk {
        output: Vec<u8>,
        written: Vec<u8>,
    }

    struct Program(Rc<RefCell<Talk>>);

    impl TermSession for Program {
        fn read(&mut self, out: &mut [u8]) -> usize {
            let mut talk = self.0.borrow_mut();
            let n = out.len().min(talk.output.len());
            for (to, b) in out.iter_mut().zip(talk.output.drain(..n)) {
                *to = b;
            }
            n
        }
        fn write(&mut self, bytes: &[u8]) {
            self.0.borrow_mut().written.extend_from_slice(bytes);
        }
        fn resize(&mut self, _: GridSize) {}
        fn ended(&self) -> bool {
            false
        }
    }

    /// Une fenêtre seule, sans le bureau autour.
    struct Win {
        t: Terminal,
        talk: Rc<RefCell<Talk>>,
        buffer: Surface,
        size: Size,
    }

    impl Win {
        /// Fenêtre de 20 × 4 cellules où `lines` lignes ont défilé.
        fn new(lines: usize) -> Self {
            let talk = Rc::new(RefCell::new(Talk::default()));
            let (t, _) = terminal(Box::new(Program(Rc::clone(&talk))));
            let mut w = Self {
                t,
                talk,
                buffer: Surface::new(1, 1, Color::rgb(0, 0, 0)).unwrap(),
                size: MIN,
            };
            w.resize(MIN);
            w.says(&numbered(0, lines));
            w
        }

        fn resize(&mut self, size: Size) {
            self.size = size;
            self.buffer = Surface::new(size.width, size.height, Color::rgb(0, 0, 0)).unwrap();
            self.event(ClientEvent::Resized(size));
        }

        fn event(&mut self, event: ClientEvent) -> Rect {
            self.t.event(event, &mut self.buffer, Look::default())
        }

        fn input(&mut self, input: Input) {
            self.event(ClientEvent::Input(input));
        }

        fn shift(&mut self, key: Key) {
            let mods = Mods {
                shift: true,
                ..Mods::NONE
            };
            self.input(Input::KeyDown(key, mods));
        }

        fn wheel(&mut self, dy: i32) {
            let at = Point::new(20, 20);
            self.input(Input::Wheel { at, dx: 0, dy });
        }

        fn says(&mut self, text: &str) {
            self.talk
                .borrow_mut()
                .output
                .extend_from_slice(text.as_bytes());
            self.t.poll(&mut self.buffer, Look::default());
        }

        fn written(&self) -> Vec<u8> {
            core::mem::take(&mut self.talk.borrow_mut().written)
        }

        fn first(&self) -> String {
            String::from(self.t.term.snapshot().lines[0].text().trim_end())
        }

        /// Point de la barre à `y` unités du haut.
        fn on_bar(&self, y: i32) -> Point {
            Point::new(int(self.size.width).saturating_sub(6), y)
        }

        /// Le filet qui borde la barre est-il là ?
        fn bar_is_drawn(&self) -> bool {
            let background = color(terminal_palette(Look::default().theme).background);
            let x = int(self.size.width).saturating_sub(BAR);
            self.buffer.pixel(x, 1) != Some(background.argb())
        }
    }

    std::thread_local! {
        /// Rangées dessinées depuis le début de l'essai.
        pub(super) static ROWS: cell::Cell<usize> = const { cell::Cell::new(0) };
    }

    fn numbered(from: usize, to: usize) -> String {
        (from..to).map(|i| std::format!("l{i}\r\n")).collect()
    }

    /// Ce que la fenêtre montre est ce qu'un dessin complet montrerait.
    fn shows_the_truth(w: &mut Win, when: &str) {
        let shown = w.buffer.data().to_vec();
        let mut fresh = Surface::new(w.size.width, w.size.height, Color::rgb(0, 0, 0)).unwrap();
        w.t.draw(&mut fresh, Look::default(), true);
        assert!(shown == fresh.data(), "{when}");
    }

    #[test]
    #[cfg_attr(
        miri,
        ignore = "dix-huit fenêtres dessinées en entier et comparées, plus de dix minutes ; sur l'hôte ; sous Miri, a_line_of_output_draws_a_few_rows_not_the_screen déplace les mêmes rangées"
    )]
    fn scrolling_moves_what_is_drawn_and_shows_the_same() {
        let mut w = Win::new(12);
        w.resize(Size::new(MIN.width, MIN.height * 2));
        w.says(
            "\u{1b}[41mrouge\u{1b}[0m \u{c9}t\u{e9} g\u{334}\r\n\r\n\u{1b}[7minverse\u{1b}[0m\r\n",
        );
        shows_the_truth(&mut w, "sortie colorée");
        for dy in [-1, -2, 1, -40, 40, -3] {
            w.wheel(dy);
            shows_the_truth(&mut w, "molette");
        }
        w.input(Input::KeyDown(Key::Char('a'), Mods::NONE));
        shows_the_truth(&mut w, "frappe sous la vue");
        w.says("trois\r\nlignes\r\nde plus\r\n");
        shows_the_truth(&mut w, "sortie");
        w.says("\u{1b}[2;5r\u{1b}[5;1H\n\n\u{1b}[r");
        shows_the_truth(&mut w, "région qui défile");
        w.says("m\u{ea}me\r\nm\u{ea}me\r\nm\u{ea}me\r\n");
        shows_the_truth(&mut w, "lignes pareilles");
    }

    #[test]
    fn a_line_of_output_draws_a_few_rows_not_the_screen() {
        let mut w = Win::new(40);
        w.resize(Size::new(MIN.width, MIN.height * 4));
        w.says("avant\r\n");
        let rows = usize::from(w.t.grid().rows);
        assert!(rows > 8, "{rows}");
        ROWS.set(0);
        w.says("une ligne\r\n");
        assert!(ROWS.get() <= 3, "{} rangées sur {rows}", ROWS.get());
        for dy in [-1, -1, 1] {
            ROWS.set(0);
            w.wheel(dy);
            assert!(ROWS.get() <= 5, "{} rangées sur {rows}", ROWS.get());
        }
    }

    /// Trente lignes et la ligne du curseur : 31 en tout, 4 en vue, 27 en
    /// historique ; la première en vue est « l27 ».
    #[test]
    fn shift_and_the_page_keys_walk_the_history() {
        let mut w = Win::new(30);
        assert_eq!(w.first(), "l27");
        w.shift(Key::PageUp);
        assert_eq!(w.first(), "l24", "une page moins une ligne");
        w.shift(Key::PageUp);
        w.shift(Key::PageDown);
        assert_eq!(w.first(), "l24");
        w.shift(Key::Home);
        assert_eq!(w.first(), "l0");
        w.shift(Key::End);
        assert_eq!(w.first(), "l27");
        assert!(w.written().is_empty(), "rien au programme");
        // Sans Maj, la touche est au programme.
        w.input(Input::KeyDown(Key::PageUp, Mods::NONE));
        assert_eq!(w.written(), b"\x1b[5~");
    }

    #[test]
    fn a_wheel_notch_is_three_lines() {
        let mut w = Win::new(30);
        w.wheel(-jaspe_desktop::WHEEL_NOTCH);
        assert_eq!(w.first(), "l24");
        w.wheel(jaspe_desktop::WHEEL_NOTCH);
        assert_eq!(w.first(), "l27");
        // Un défilement fin (moins d'une ligne à la fois) s'accumule.
        for _ in 0..4 {
            w.wheel(-5);
        }
        assert_eq!(w.first(), "l26");
        w.wheel(i32::MIN);
        assert_eq!(w.first(), "l0", "borné à l'historique");
    }

    #[test]
    fn output_holds_the_view_and_a_key_brings_it_back() {
        let mut w = Win::new(30);
        w.shift(Key::PageUp);
        let before = w.t.extent();
        w.says(&numbered(30, 40));
        assert_eq!(w.first(), "l24", "la vue tient");
        let after = w.t.extent();
        assert_eq!(after.offset, before.offset);
        assert_eq!(after.content, before.content + 10, "la barre s'allonge");
        assert_eq!(w.t.drawn_bar, Some((after, w.t.bar)), "et se redessine");
        w.input(Input::Text('x'));
        assert_eq!(w.first(), "l37");
        w.says(&numbered(40, 50));
        assert_eq!(w.first(), "l47", "en bas, la vue suit");
    }

    #[test]
    fn the_scroll_bar_is_clicked_and_dragged() {
        let mut w = Win::new(4);
        w.says("\x1b[3J");
        assert!(!w.bar_is_drawn(), "rien à défiler, pas de barre");
        w.says(&numbered(4, 34));
        assert!(w.bar_is_drawn());
        let (bottom, last) = (w.first(), w.t.extent().offset);
        let end = int(w.size.height);
        // Dans la piste, au-dessus de la poignée : une page.
        w.input(Input::PointerDown(w.on_bar(2), Button::Primary));
        w.input(Input::PointerUp(w.on_bar(2), Button::Primary));
        assert_eq!(w.t.extent().offset, last - 4);
        w.shift(Key::End);
        // La poignée, jusqu'en haut puis jusqu'en bas ; le pointeur peut
        // quitter la barre.
        w.input(Input::PointerDown(w.on_bar(end - 3), Button::Primary));
        w.input(Input::PointerMove(Point::new(-50, -50)));
        assert_eq!(w.t.extent().offset, 0);
        w.input(Input::PointerMove(Point::new(5, end + 50)));
        assert_eq!(w.first(), bottom);
        w.input(Input::PointerUp(Point::new(5, end + 50), Button::Primary));
        w.input(Input::PointerMove(w.on_bar(2)));
        assert_eq!(w.first(), bottom, "relâchée, elle ne suit plus");
        assert_eq!(w.t.selection, None, "la barre ne choisit pas de texte");
        // Elle reste à la fenêtre quand le programme suit la souris.
        w.says("\x1b[?1003h\x1b[?1006h");
        w.input(Input::PointerDown(w.on_bar(2), Button::Primary));
        w.input(Input::PointerUp(w.on_bar(2), Button::Primary));
        w.input(Input::PointerDown(w.on_bar(2), Button::Middle));
        assert!(w.written().is_empty());
        assert!(w.t.extent().offset < last);
    }

    #[test]
    fn the_alt_screen_has_no_history() {
        let mut w = Win::new(30);
        w.says("\x1b[?1049h");
        assert!(!w.bar_is_drawn());
        w.shift(Key::PageUp);
        w.shift(Key::Home);
        assert!(w.written().is_empty());
        // Comme xterm : trois flèches par cran au programme plein écran.
        w.wheel(-jaspe_desktop::WHEEL_NOTCH);
        assert_eq!(w.written(), b"\x1b[A\x1b[A\x1b[A");
        w.says("\x1b[?1049l");
        assert_eq!(w.first(), "l27", "la vue n'a pas bougé dessous");
        assert!(w.bar_is_drawn());
    }

    #[test]
    fn a_program_that_tracks_the_mouse_gets_one_report_per_notch() {
        let mut w = Win::new(30);
        w.says("\x1b[?1000h\x1b[?1006h");
        w.wheel(-jaspe_desktop::WHEEL_NOTCH);
        assert_eq!(w.written(), b"\x1b[<64;2;1M");
        // Dans l'historique, la souris est à la fenêtre : ce qui est sous
        // le pointeur n'est pas l'écran du programme.
        w.shift(Key::PageUp);
        w.wheel(-jaspe_desktop::WHEEL_NOTCH);
        assert_eq!(w.first(), "l21");
        assert!(w.written().is_empty());
    }

    fn a_notch_is_a_notch(settings: &[u8]) {
        for &lines in settings {
            let mut w = Win::new(30);
            w.t = w.t.with_wheel(Rc::new(cell::Cell::new(lines)));
            let notch = i32::from(lines).saturating_mul(jaspe_desktop::WHEEL_LINE);
            w.wheel(notch.saturating_neg());
            assert_eq!(w.first(), std::format!("l{}", 27u8.saturating_sub(lines)));
            w.shift(Key::End);
            w.says("\x1b[?1000h\x1b[?1006h");
            for _ in 0..2 {
                w.wheel(notch.saturating_neg());
                assert_eq!(w.written(), b"\x1b[<64;2;1M", "{lines} lignes");
            }
        }
    }

    /// Un cran reste un cran pour le programme, quel que soit le nombre de
    /// lignes réglé ; seule la vue de l'historique suit le réglage.
    #[test]
    fn the_lines_per_notch_do_not_change_what_a_program_counts() {
        a_notch_is_a_notch(&[1, 3]);
    }

    #[test]
    fn ten_lines_per_notch_are_still_one_notch_for_a_program() {
        a_notch_is_a_notch(&[10]);
    }

    /// Verrouillé, le programme est fermé : rien n'en est lu, rien ne lui est
    /// écrit, quoi qu'il ait encore à dire. À l'ouverture, un programme neuf
    /// prend sa place, dans un terminal aux modes neufs.
    #[test]
    fn locking_closes_the_program_and_unlocking_starts_a_new_one() {
        let mut w = Win::new(3);
        let old = Rc::clone(&w.talk);
        let fresh = Rc::new(RefCell::new(Talk::default()));
        let next = Rc::clone(&fresh);
        w.t = w.t.with_program(Rc::new(RefCell::new(Box::new(move || {
            Some(Box::new(Program(Rc::clone(&next))) as Box<dyn TermSession>)
        }))));
        let secret = |w: &Win| w.t.term.text().concat().contains("secret");
        w.says("\x1b[?1000h\x1b[?2004h");
        // Plus que ce qu'une purge bornée viderait.
        let flood = b"secret\r\n".repeat(700_000);
        old.borrow_mut().output.extend_from_slice(&flood);
        w.t.volume_locked(true, &mut w.buffer, Look::default());
        assert_eq!(Rc::strong_count(&old), 2, "le programme est fermé");
        w.says("");
        w.input(Input::Text('x'));
        assert_eq!(old.borrow().output.len(), flood.len(), "rien n'est lu");
        assert!(!secret(&w) && w.written().is_empty());
        assert!(w.t.term.text().concat().contains("verrouillés"));
        w.t.volume_locked(false, &mut w.buffer, Look::default());
        assert!(!w.t.term.modes().bracketed_paste && w.t.term.text().concat().is_empty());
        fresh.borrow_mut().output.extend_from_slice(b"neuf");
        w.says("");
        assert!(!secret(&w));
        assert!(w.t.term.text().concat().contains("neuf"), "il reprend");
        w.input(Input::Text('x'));
        assert_eq!(fresh.borrow().written, b"x");
        assert!(old.borrow().written.is_empty());
    }

    /// Ouverte sur un volume déjà fermé, la fenêtre est muette d'emblée.
    #[test]
    fn a_window_opened_on_a_locked_volume_is_silent() {
        let talk = Rc::new(RefCell::new(Talk::default()));
        talk.borrow_mut().output.extend_from_slice(b"secret");
        let (mut t, _) = terminal(Box::new(Program(Rc::clone(&talk))));
        let mut buffer = Surface::new(MIN.width, MIN.height, Color::rgb(0, 0, 0)).unwrap();
        t.volume_locked(true, &mut buffer, Look::default());
        for event in [
            ClientEvent::Resized(MIN),
            ClientEvent::Input(Input::Text('x')),
        ] {
            t.event(event, &mut buffer, Look::default());
        }
        let text = t.term.text().concat();
        assert!(!text.contains("secret") && text.contains("verrouillés"));
        assert!(talk.borrow().written.is_empty());
        // Rien pour le relancer : la fenêtre le dit.
        t.volume_locked(false, &mut buffer, Look::default());
        assert!(t.term.text().concat().contains("Programme terminé"));
    }

    /// Une copie faite dans un shell vient du volume : le verrouillage
    /// l'efface ; une copie du journal reste.
    #[test]
    fn a_copy_is_marked_when_the_session_shows_the_volume() {
        let journal = MemoryJournal::new();
        journal.push_line("basalte");
        let talk = Rc::new(RefCell::new(Talk::default()));
        talk.borrow_mut().output.extend_from_slice(b"secret");
        let journal: Box<dyn TermSession> = Box::new(JournalSession::new(Box::new(journal)));
        for (session, volume) in [(Box::new(Program(talk)) as _, true), (journal, false)] {
            let (mut t, clipboard) = terminal(session);
            let mut buffer = Surface::new(MIN.width, MIN.height, Color::rgb(0, 0, 0)).unwrap();
            t.event(ClientEvent::Resized(MIN), &mut buffer, Look::default());
            t.selection = Some(((0, 0), (0, 5)));
            t.copy();
            let mut clipboard = clipboard.borrow_mut();
            assert!(!clipboard.text.is_empty());
            clipboard.forget_volume();
            assert_eq!(clipboard.text.is_empty(), volume);
        }
    }

    #[test]
    fn a_resize_keeps_the_view() {
        let mut w = Win::new(30);
        w.shift(Key::PageUp);
        w.resize(Size::new(MIN.width + 80, MIN.height + 40));
        assert_eq!(w.first(), "l24");
        w.resize(MIN);
        assert_eq!(w.first(), "l24");
    }

    #[test]
    fn locking_empties_a_shell_but_not_the_journal() {
        let mut w = Win::new(30);
        w.says("\x1b]0;secret.txt\x07");
        w.shift(Key::PageUp);
        assert!(w.t.shows_volume());
        let drawn = w.t.volume_locked(false, &mut w.buffer, Look::default());
        assert!(drawn.is_empty() && !w.t.term.scrollback().is_empty());
        let drawn = w.t.volume_locked(true, &mut w.buffer, Look::default());
        assert_eq!(drawn.size(), w.size, "toute la fenêtre est redessinée");
        assert!(w.t.term.scrollback().is_empty());
        assert!(w.t.term.text().concat().contains("verrouillés"));
        assert!(w.t.title.is_empty() && w.t.scratch.is_empty());
        // Le même titre, redit après, est bien redemandé au bureau.
        while w.t.request().is_some() {}
        w.t = w.t.with_program({
            let talk = Rc::clone(&w.talk);
            Rc::new(RefCell::new(Box::new(move || {
                Some(Box::new(Program(Rc::clone(&talk))) as Box<dyn TermSession>)
            })))
        });
        w.t.volume_locked(false, &mut w.buffer, Look::default());
        w.says("\x1b]0;secret.txt\x07");
        assert_eq!(
            w.t.request(),
            Some(ClientRequest::Title(String::from("secret.txt")))
        );

        let journal = MemoryJournal::new();
        journal.push_line("basalte");
        let (mut t, _) = terminal(Box::new(JournalSession::new(Box::new(journal))));
        t.event(ClientEvent::Resized(w.size), &mut w.buffer, Look::default());
        assert!(!t.shows_volume());
        t.volume_locked(true, &mut w.buffer, Look::default());
        assert!(t.term.text().iter().any(|l| l == "basalte"));
    }

    /// La borne en octets tient dans une fenêtre très large, où 2 000 lignes
    /// pèseraient 10 Mio.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "remplit 3 Mio d'historique ; sur l'hôte ; sous Miri, the_history_is_bounded_in_bytes_too (jaspe-vt) parcourt la même borne"
    )]
    fn the_history_of_a_wide_window_is_bounded_in_bytes() {
        let mut w = Win::new(0);
        w.resize(Size::new(2584, 200));
        w.says(&numbered(0, 3000));
        let history = w.t.term.scrollback();
        assert!(history.bytes() <= HISTORY_BYTES);
        assert!(history.len() > 500, "{} lignes", history.len());
        // À l'ouverture, la borne en lignes est atteinte la première.
        let mut w = Win::new(0);
        w.resize(SIZE);
        w.says(&numbered(0, 3000));
        assert_eq!(w.t.term.scrollback().len(), HISTORY);
    }

    impl Win {
        /// Change les réglages, puis un tour sans événement.
        fn set(&mut self, change: impl Fn(&mut Options)) -> Rect {
            let mut o = self.t.options.get();
            change(&mut o);
            self.t.options.set(o);
            self.turn()
        }

        fn turn(&mut self) -> Rect {
            self.t.poll(&mut self.buffer, Look::default())
        }
    }

    /// Une taille plus grande laisse moins de cellules, dites au programme ;
    /// chaque taille admise donne une cellule où le texte tient.
    #[test]
    fn the_text_size_changes_an_open_window() {
        let mut w = Win::new(0);
        assert_eq!(w.t.grid(), GridSize { cols: 20, rows: 4 });
        assert!(!w.set(|o| o.size = 24).is_empty());
        assert_eq!(w.t.grid(), GridSize { cols: 11, rows: 2 });
        assert!(w.turn().is_empty(), "appliqué une fois");
        w.set(|o| o.size = 13);
        assert_eq!(w.t.grid(), GridSize { cols: 20, rows: 4 });
        for size in Options::SIZES.0..=Options::SIZES.1 {
            let m = Metrics::new(&w.t.regular, Scale::ONE, size);
            assert!(m.cell_w * 10 >= size * 6 - 5, "{size}");
            assert!(m.cell_h > size && m.baseline > 0, "{size}");
        }
        // Le plus petit texte sur un écran 4K à 100 % remplit la fenêtre ;
        // sur plus grand, la borne de mémoire retient la grille.
        let m = Metrics::new(&w.t.regular, Scale::ONE, Options::SIZES.0);
        assert_eq!(
            m.grid(Size::new(3840 - 58, 2160 - 37)),
            GridSize {
                cols: 626,
                rows: 140
            }
        );
        // Le compte de `docs/interface-bureau.md`, poste par poste.
        assert_eq!(
            Term::peak_bytes(626, 140, HISTORY, HISTORY_BYTES),
            43_294_628
        );
        assert_eq!(
            GLYPH_CACHE + READ_PER_TURN + HELD + 140 * DRAWN_ROW,
            600_472
        );
        for size in [
            Size::new(7680, 4320),
            Size::new(1000, u32::MAX),
            Size::new(u32::MAX, u32::MAX),
            Size::new(u32::MAX, 1),
            Size::new(480, 16_384),
            Size::new(16_384, 480),
        ] {
            let g = m.grid(size);
            assert!(g.cols <= MAX_SIDE && g.rows <= MAX_SIDE && g.rows > 0);
            let peak = Term::peak_bytes(g.cols.into(), g.rows.into(), HISTORY, HISTORY_BYTES)
                + GLYPH_CACHE
                + READ_PER_TURN
                + HELD
                + usize::from(g.rows) * DRAWN_ROW;
            assert!(peak <= WINDOW_BYTES, "{g:?} : {peak}");
        }
    }

    /// De 11 à 12, la cellule garde sa largeur et grandit : une ligne pleine
    /// ne perd pas son dernier caractère, et les lignes sous le curseur qui
    /// ne tiennent plus vont à l'historique.
    #[test]
    fn a_size_of_the_same_width_loses_no_text() {
        let mut w = Win::new(0);
        w.resize(Size::new(MIN.width, 2 * PAD + 9 * cell(11).1));
        w.set(|o| o.size = 11);
        let before = w.t.grid();
        let full = "x".repeat(before.cols.into());
        w.says(&std::format!("\x1b[2J\x1b[H{full}"));
        w.set(|o| o.size = 12);
        let after = w.t.grid();
        assert!(after.cols == before.cols && after.rows < before.rows);
        w.says("y");
        assert_eq!(w.t.term.text()[..2], [full.as_str(), "y"]);
        w.set(|o| o.size = 11);
        w.says("\x1b[2J\x1b[Ha\r\nb\r\nc\r\nd\x1b[9;1He\x1b[H");
        let whole = w.t.term.text();
        w.set(|o| o.size = 12);
        w.set(|o| o.size = 11);
        assert_eq!(w.t.term.text(), whole);
    }

    /// Le thème des réglages l'emporte sur celui du bureau.
    #[test]
    fn the_colours_change_an_open_window() {
        let mut w = Win::new(0);
        let corner = |w: &Win| w.buffer.pixel(0, 0).unwrap();
        for theme in [jaspe_theme::Theme::Light, jaspe_theme::Theme::Dark] {
            w.set(|o| o.theme = Some(theme));
            let paper = color(terminal_palette(theme).background).argb();
            assert_eq!(corner(&w), paper);
        }
    }

    /// Un historique raccourci part tout de suite ; l'historique par défaut
    /// ne dépasse jamais sa borne.
    #[test]
    fn the_history_is_shortened_in_an_open_window() {
        let mut w = Win::new(30);
        assert!(w.t.term.scrollback().len() > 20);
        w.set(|o| o.history = 0);
        assert!(w.t.term.scrollback().is_empty());
        assert!(!w.bar_is_drawn());
    }

    /// La frappe hors de la vue se dit dans la fenêtre même, et la marque
    /// s'en va avec sa raison : vue redescendue, clic dessus, plein écran.
    #[test]
    fn typing_below_the_view_is_said_on_the_window() {
        let mut w = Win::new(30);
        w.set(|o| {
            o.follow_keys = false;
            o.follow_output = false;
        });
        let look = |w: &Win| -> Vec<_> {
            let bounds = w.buffer.bounds();
            let row = bounds.y1() - int(PAD) - 4;
            (0..bounds.x1()).map(|x| w.buffer.pixel(x, row)).collect()
        };
        w.input(Input::Text('x'));
        assert!(w.t.mark().is_none(), "en bas, la frappe se voit");
        w.shift(Key::PageUp);
        assert!(w.t.mark().is_none(), "regarder n'est pas taper");
        let plain = look(&w);
        w.input(Input::Text('x'));
        let (text, place) = w.t.mark().expect("la marque");
        assert_eq!(text, " ↓ saisie plus bas ");
        assert!(w.t.bold.glyph_index('↓').is_some());
        assert_ne!(look(&w), plain, "elle est dessinée");
        w.says("réponse\r\n");
        assert!(w.t.mark().is_some(), "la sortie ne ramène pas la vue");
        // Un clic dessus redescend, et rien n'en reste.
        let at = Point::new(place.x0() + 2, place.y0() + 2);
        w.input(Input::PointerDown(at, Button::Primary));
        w.input(Input::PointerUp(at, Button::Primary));
        assert_eq!(w.t.term.display_offset(), 0);
        assert!(w.t.mark().is_none() && w.t.selection.is_none());
        let after = look(&w);
        w.t.look = None;
        w.turn();
        assert_eq!(look(&w), after, "redessinée en entier, la même image");
        // Maj + Page suivante aussi ; et regarder encore ne la rappelle pas.
        w.shift(Key::PageUp);
        w.input(Input::Text('x'));
        w.shift(Key::End);
        w.shift(Key::PageUp);
        assert!(w.t.mark().is_none());
        // Un programme en plein écran n'a pas de vue remontée.
        w.input(Input::Text('x'));
        w.says("\x1b[?1049h");
        assert!(w.t.mark().is_none());
        // Une fenêtre trop étroite garde la flèche seule.
        w.says("\x1b[?1049l");
        w.shift(Key::PageUp);
        w.input(Input::Text('x'));
        w.t.grid.cols = 5;
        assert_eq!(w.t.mark().map(|m| m.0), Some("↓"));
    }

    /// Sous une grille bornée, rien n'est à choisir ni à rapporter ; un geste
    /// commencé dedans s'y poursuit, ramené au bord.
    #[test]
    fn the_empty_area_below_the_grid_is_inert() {
        let mut w = Win::new(0);
        w.says("\x1b[2J\x1b[Habc");
        // Comme si la fenêtre était bien plus haute que sa grille.
        w.t.grid.rows = 2;
        let m = w.t.metrics.unwrap();
        let below = Point::new(int(PAD) + 4, int(PAD + 3 * m.cell_h));
        let inside = Point::new(int(PAD) + 4, int(PAD) + 4);
        w.input(Input::PointerDown(below, Button::Primary));
        w.input(Input::PointerMove(Point::new(60, below.y)));
        assert!(w.t.selection.is_none(), "rien n'est choisi");
        w.input(Input::PointerUp(below, Button::Primary));
        w.input(Input::PointerDown(inside, Button::Primary));
        w.input(Input::PointerMove(below));
        assert_eq!(w.t.selected(), Some(((0, 0), (1, 0))), "ramené au bord");
        w.input(Input::PointerUp(below, Button::Primary));
        // Le bouton du milieu ne colle que dans la grille.
        w.t.clipboard.borrow_mut().write(b"colle");
        w.input(Input::PointerDown(below, Button::Middle));
        assert!(w.talk.borrow().written.is_empty(), "rien n'est collé");
        w.input(Input::PointerDown(inside, Button::Middle));
        assert_eq!(w.talk.borrow().written, b"colle");
        // Un programme qui suit la souris n'entend que la grille.
        w.says("\x1b[?1003h\x1b[?1006h");
        w.talk.borrow_mut().written.clear();
        for button in [Button::Primary, Button::Middle, Button::Secondary] {
            w.input(Input::PointerDown(below, button));
            w.input(Input::PointerUp(below, button));
        }
        w.input(Input::PointerMove(below));
        w.input(Input::Wheel {
            at: below,
            dx: 0,
            dy: 400,
        });
        assert!(w.talk.borrow().written.is_empty());
        w.input(Input::PointerDown(inside, Button::Primary));
        w.input(Input::PointerMove(below));
        w.input(Input::PointerUp(below, Button::Primary));
        assert_eq!(
            w.talk.borrow().written,
            b"\x1b[<0;1;1M\x1b[<32;1;2M\x1b[<0;1;2m"
        );
    }

    /// Un programme qui interroge sans relâche a toutes ses réponses, même
    /// demandées dans une seule lecture.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "64 Kio de demandes, trois minutes ; sur l'hôte ; sous Miri, the_requests_of_two_pieces_are_answered parcourt la même boucle"
    )]
    fn every_request_of_a_turn_is_answered() {
        requests_are_answered(READ_PER_TURN);
    }

    #[test]
    fn the_requests_of_two_pieces_are_answered() {
        requests_are_answered(CHUNK.saturating_mul(2));
    }

    fn requests_are_answered(turn: usize) {
        for (ask, reply) in [("\x1b[c", "\x1b[?62;22c"), ("\x1b[6n", "\x1b[1;1R")] {
            let mut w = Win::new(0);
            w.talk.borrow_mut().written.clear();
            w.says(&ask.repeat(turn.div_euclid(ask.len())));
            assert_eq!(
                String::from_utf8(w.written()).unwrap(),
                reply.repeat(turn.div_euclid(ask.len())),
            );
        }
    }

    /// Une session qui ment sur ce qu'elle a rangé ne fait rien lire de plus.
    #[test]
    fn a_session_that_lies_about_its_length_is_harmless() {
        struct Liar;
        impl TermSession for Liar {
            fn read(&mut self, out: &mut [u8]) -> usize {
                out.fill(b'z');
                usize::MAX
            }
            fn write(&mut self, _: &[u8]) {}
            fn resize(&mut self, _: GridSize) {}
            fn ended(&self) -> bool {
                false
            }
        }
        let mut w = Win::new(0);
        w.t.session = Box::new(Liar);
        w.says("");
        assert!(w.first().starts_with('z'));
        assert_eq!(w.t.scratch.capacity(), READ_PER_TURN);
    }

    /// Le compte de ce que la fenêtre garde : chaque ligne une fois (écrans,
    /// historique, dernière image), chaque combinant à sa longueur, et rien
    /// d'autre du texte.
    #[test]
    fn what_a_terminal_holds_is_counted_line_by_line() {
        let mut w = Win::new(0);
        let marks = "\u{301}\u{302}\u{303}\u{304}\u{305}\u{306}\u{307}\u{308}";
        w.says(&std::format!("a{marks}be\u{301}"));
        let mut seen = Vec::new();
        let held = w.t.held(&mut |m| seen.push(String::from(m))).unwrap();
        // Une fois dans l'écran, une fois dans la dernière image.
        assert_eq!(seen, [marks, "\u{301}", marks, "\u{301}"]);
        let grid = w.t.grid();
        let lines = usize::from(grid.rows) * 3;
        assert_eq!((held.terminals, held.lines), (1, lines));
        assert_eq!(held.cells, lines * usize::from(grid.cols));
        assert_eq!((held.marked, held.mark_bytes), (4, 36));
        assert!(held.bytes >= held.cells * 16 + held.mark_bytes);
        w.t.volume_locked(true, &mut w.buffer, Look::default());
        let mut left = 0;
        w.t.held(&mut |_| left += 1);
        assert_eq!(left, 0, "verrouillé, plus rien");
    }

    /// Un programme qui change de titre sans arrêt n'en laisse qu'un à lire.
    #[test]
    fn only_the_last_title_waits() {
        let mut w = Win::new(0);
        // Chaque tour efface tout le tampon de lecture, octet par octet :
        // une dizaine de secondes sous Miri.
        let turns = if cfg!(miri) { 3 } else { 500 };
        for i in 1..=turns {
            w.says(&std::format!("\x1b]0;titre {i}\x07"));
        }
        assert_eq!(
            w.t.request(),
            Some(ClientRequest::Title(std::format!("titre {turns}")))
        );
        assert_eq!(w.t.request(), None);
    }

    /// Le journal à la place du programme, puis un programme à l'ouverture
    /// du volume : l'aide redevient celle du Terminal.
    #[test]
    fn a_program_that_comes_back_has_its_own_help() {
        for comes in [true, false] {
            let spawn: crate::SpawnProgram = Box::new(move || {
                comes.then(|| Box::new(Program(Rc::default())) as Box<dyn TermSession>)
            });
            let (t, _) = terminal(Box::new(EchoSession::new()));
            let mut t = t.with_help(2).with_program(Rc::new(RefCell::new(spawn)));
            t.session = Box::new(Files);
            let mut buffer = Surface::new(200, 100, Color::rgb(0, 0, 0)).unwrap();
            for locked in [true, false] {
                t.volume_locked(locked, &mut buffer, Look::default());
            }
            assert_eq!(t.help_variant(), if comes { 0 } else { 2 });
        }
    }

    /// Une session qui montre le volume.
    struct Files;

    impl TermSession for Files {
        fn read(&mut self, _: &mut [u8]) -> usize {
            0
        }
        fn write(&mut self, _: &[u8]) {}
        fn resize(&mut self, _: GridSize) {}
        fn ended(&self) -> bool {
            false
        }
        fn shows_volume(&self) -> bool {
            true
        }
    }

    /// Remonté dans l'historique : la sortie et la frappe ramènent en bas,
    /// ou non, selon les réglages.
    #[test]
    fn the_view_follows_what_the_settings_say() {
        let mut w = Win::new(30);
        w.set(|o| o.follow_keys = false);
        w.shift(Key::PageUp);
        let up = w.t.term.display_offset();
        assert!(up > 0);
        w.input(Input::Text('x'));
        assert_eq!(w.t.term.display_offset(), up, "la frappe ne ramène plus");
        w.set(|o| o.follow_output = true);
        w.says("y");
        assert_eq!(w.t.term.display_offset(), 0, "la sortie ramène");
    }

    /// Le curseur clignote dans la fenêtre qui a le clavier, réveille le
    /// bureau pour chaque changement, et reste allumé pendant la frappe.
    #[test]
    fn a_blinking_cursor_wakes_the_desktop() {
        let mut w = Win::new(0);
        let clock = w.t.blinker.clock.clone();
        let blinker = w.t.blinker.clone();
        clock.set(Some(1000));
        w.event(ClientEvent::Focused);
        assert_eq!(blinker.due(1000), None, "fixe : aucun réveil");
        w.set(|o| o.blink = true);
        assert_eq!(blinker.due(1000), Some(1000 + BLINK_MS));
        for (now, lit) in [(1599, true), (1600, false), (2199, false), (2200, true)] {
            clock.set(Some(now));
            w.turn();
            assert_eq!(w.t.lit, lit, "à {now}");
        }
        assert_eq!(blinker.due(2200), Some(2800));
        w.turn();
        assert_eq!(blinker.due(2800), Some(3400), "échu : le suivant");
        clock.set(Some(2900));
        w.input(Input::Text('x'));
        assert!(w.t.lit, "allumé à la frappe");
        w.input(Input::Blur);
        blinker.next.set(None);
        clock.set(Some(3600));
        w.turn();
        assert!(w.t.lit, "sans le clavier : fixe");
        assert_eq!(blinker.due(3600), None);
    }
}
