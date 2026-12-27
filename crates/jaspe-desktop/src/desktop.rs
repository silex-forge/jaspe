//! Le bureau dessiné : fond, fenêtres et leurs décorations, panneau,
//! lanceur et sélecteur, composés dans un tampon arrière puis présentés à
//! un écran abstrait ([`Screen`]), zone abîmée par zone abîmée.
//!
//! **Rendu sur processeur : opaque, immédiat.** Ni transparence, ni flou,
//! ni animation : une fenêtre est un polygone à pans plein sur sa strate
//! (un aplat décalé), le lanceur un aplat `systeme`, le sélecteur un
//! bandeau opaque. Les effets que le lanceur et le sélecteur déclarent
//! attendent le rendu sur carte graphique.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use jaspe_geom::{Fixed, PanRect, Point, Rect, Region, Scale, Size};
use jaspe_gpu::CURSOR_SIDE;

use jaspe_icons::{Atlas, IconCache, IconId};
use jaspe_raster::{Canvas, CanvasError, Color, Pixels, Surface};
use jaspe_theme::{AppPalette, Scheme, Theme, Token, app_palette, font, system_palette};
use jaspe_ui::display::ImageId;
use jaspe_ui::{
    ActionKind, Align, Axis, Dim, Dir, Edges, Fonts, GlobalAction, GlyphCache, Group, IconDraw,
    Images, Input, Kind, NoClipboard, Reply, Resources, Space, Style, Ui, UiError, WidgetId,
};
use jaspe_widgets::{
    AppList, Label, Launcher, LauncherTexts, LogoButton, PREVIEW, Switcher, SwitcherTexts,
    WindowList,
};

use crate::chrome::{PANEL_BUTTON, PanelApp, PanelPower, PanelText, TitleBar, clip};
use crate::input::Device;
use crate::scene::{LayerId, Tracker};
use crate::seat::Chrome;
use crate::seat::{ClientEvent, Event, MAX_EVENTS, Mode, RawInput, Seat};
use crate::stack::{MAX_WINDOWS, STRATE, TITLE_BAR, WINDOW_PAN, WindowId};

/// Octets des caches de glyphes et d'icônes du bureau.
const CACHE: usize = 1 << 20;
/// Tours au plus pour vider les conséquences d'une entrée.
const MAX_ROUNDS: usize = 8;
/// Panneau (charte 6.2) : marge en haut et en bas, écart entre boutons.
const PANEL_PAD: i32 = 8;
const PANEL_GAP: i32 = 4;
/// Hauteur du compteur « +N » des boutons cachés (une ligne de `legende`).
const PANEL_MORE: i32 = 16;
/// Anneaux du fond (cassure conchoïdale, charte 8.1) : écart du centre et
/// rayon (px), d'après `design/mockups/src/_motif.html`.
const RINGS: [(i32, i32, i32); 8] = [
    (0, 0, 90),
    (2, -4, 150),
    (6, -10, 222),
    (10, -14, 300),
    (18, -20, 392),
    (26, -28, 492),
    (36, -38, 604),
    (48, -50, 724),
];
/// Centre des anneaux depuis le coin bas côté fin de l'écran (px).
const RINGS_CENTER: (i32, i32) = (370, 190);

fn px(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

/// Erreur du bureau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopError {
    /// Refus de l'interface (budget, mise en page).
    Ui(UiError),
    /// Tampon impossible (dimensions).
    Canvas(CanvasError),
    /// [`MAX_WINDOWS`] fenêtres déjà ouvertes.
    TooManyWindows,
    /// Fenêtre inconnue ou fermée.
    UnknownWindow,
}

impl From<UiError> for DesktopError {
    fn from(e: UiError) -> Self {
        Self::Ui(e)
    }
}

impl From<CanvasError> for DesktopError {
    fn from(e: CanvasError) -> Self {
        Self::Canvas(e)
    }
}

impl core::fmt::Display for DesktopError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Ui(e) => write!(f, "interface du bureau : {e}"),
            Self::Canvas(_) => f.write_str("tampon du bureau impossible"),
            Self::TooManyWindows => f.write_str("trop de fenêtres"),
            Self::UnknownWindow => f.write_str("fenêtre inconnue"),
        }
    }
}

/// Octets que l'image d'une fenêtre doit laisser au tas : ce que les
/// applications demandent en vivant (un Terminal de 80 × 24 qui se redécoupe
/// en prend 6 Mio au plus d'ordinaire). Une image qui ne les laisse pas est
/// refusée : le tas plein arrêterait le bureau à la demande suivante, que
/// rien ne sait refuser. Ce n'est pas le pire d'un Terminal
/// (`WINDOW_BYTES` de `jaspe-bureau`) : le tas se compte pour lui.
pub const SPARE_BYTES: usize = 8 << 20;

const NO_MEMORY: DesktopError = DesktopError::Canvas(CanvasError::Memory);

/// L'image d'une fenêtre, si elle laisse [`SPARE_BYTES`] au tas.
fn window_image(size: Size, scale: Scale, fill: Color) -> Result<Surface, DesktopError> {
    let image = Surface::scaled(size, scale, fill)?;
    let mut spare: Vec<u8> = Vec::new();
    spare
        .try_reserve_exact(SPARE_BYTES)
        .map_err(|_| NO_MEMORY)?;
    Ok(image)
}

/// Les plus petits côtés de `a` et de `b`.
fn within(a: Size, b: Size) -> Size {
    Size::new(a.width.min(b.width), a.height.min(b.height))
}

/// L'image de `size`, ou la plus grande de ses moitiés qui tient. Avec
/// `least`, déjà prise, [`SPARE_BYTES`] restent au tas et rien ne passe sous
/// elle ; sans elle, l'image prend la place d'une autre, vide au pire.
fn smaller_image(
    mut size: Size,
    scale: Scale,
    fill: Color,
    mut least: Option<Surface>,
) -> Result<Surface, DesktopError> {
    let floor = least
        .as_ref()
        .map_or(Size::new(0, 0), Surface::logical_size);
    let floor = within(floor, size);
    loop {
        let image = if least.is_some() {
            window_image(size, scale, fill)
        } else {
            Surface::scaled(size, scale, fill).map_err(DesktopError::from)
        };
        if image != Err(NO_MEMORY) {
            return image;
        }
        if size != floor {
            size = Size::new(
                (size.width / 2).max(floor.width),
                (size.height / 2).max(floor.height),
            );
        } else if let Some(image) = least.take() {
            if image.logical_size() == size {
                return Ok(image);
            }
            // Plus grande qu'il ne faut : elle rend sa place, et c'est là
            // que l'image va.
        } else {
            return image;
        }
    }
}

/// Écran abstrait : il reçoit les zones recomposées du tampon arrière.
/// Le compositeur de Silex l'implémente sur le tampon de balayage, les
/// tests et l'exemple sur une [`Surface`].
pub trait Screen {
    /// Taille de l'écran, en pixels.
    fn size(&self) -> Size;
    /// Montre une image : recopie les zones `rects` de `frame` (le tampon
    /// arrière, de la taille de l'écran) au même endroit de l'écran.
    ///
    /// **Un appel par image, jamais plus**, avec toutes ses zones
    /// ([`jaspe_geom::Region::MAX_RECTS`] au plus, au moins une) et l'image
    /// finie : à la plateforme de les présenter d'un seul lot, ou, si elle
    /// ne sait pas grouper, leur englobant.
    fn present(&mut self, frame: &Pixels<'_>, rects: &[Rect]);
}

impl Screen for Surface {
    fn size(&self) -> Size {
        Size::new(self.width(), self.height())
    }

    fn present(&mut self, frame: &Pixels<'_>, rects: &[Rect]) {
        for rect in rects {
            self.canvas().blit(frame, *rect, rect.origin());
        }
    }
}

/// Apparence du bureau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// Schéma de couleur.
    pub scheme: Scheme,
    /// Thème clair ou sombre.
    pub theme: Theme,
    /// Sens de l'interface.
    pub dir: Dir,
    /// Échelle entière de l'interface, choisie par la plateforme (bornée à
    /// [`MAX_SCALE`], rien d'autre : qui choisit sait) ; `None` : déduite
    /// de la taille de l'écran ([`scale_for`]). Celle que le bureau
    /// applique se lit par [`Desktop::scale`].
    pub scale: Option<Scale>,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            scheme: Scheme::DEFAULT,
            theme: Theme::DEFAULT,
            dir: Dir::Ltr,
            scale: None,
        }
    }
}

/// Plus grande échelle du bureau : ×3 (ses icônes et ses logos sont rendus
/// jusque-là).
pub const MAX_SCALE: u8 = 3;

/// Hauteur d'écran, en pixels, par cran d'échelle : ×1 sous 1 440 px, ×2 de
/// 1 440 à 2 159, ×3 au-delà.
pub const SCALE_STEP: u32 = 720;

/// Plus petit bureau, en unités de l'interface, que laisse une échelle
/// déduite ([`scale_for`]).
pub const MIN_SCREEN: Size = Size::new(640, 400);

/// Échelle déduite de la taille de l'écran, en pixels : un cran par
/// [`SCALE_STEP`] pixels de hauteur, de 1 à [`MAX_SCALE`]. Le bureau garde
/// ainsi entre 720 et 1 439 unités de haut sur tout écran d'au moins
/// 720 px (1 080 → ×1, 1 200 → ×1, 1 600 → ×2, 1 800 → ×2, 2 160 → ×3).
/// Sans la taille physique de l'écran, c'est une estimation : la plateforme
/// qui sait mieux donne [`Look::scale`].
#[must_use]
pub fn scale_for(screen: Size) -> Scale {
    let steps = screen.height.checked_div(SCALE_STEP).unwrap_or(1);
    fit_scale(u8::try_from(steps).unwrap_or(MAX_SCALE), screen)
}

/// La plus grande échelle, au plus `factor`, qui convient à un écran de
/// `screen` pixels : entre 1 et [`MAX_SCALE`], et réduite tant qu'elle
/// laisserait moins que [`MIN_SCREEN`]. Pour la plateforme qui part d'une
/// envie (« ×3 si ça tient ») plutôt que d'une décision.
#[must_use]
pub fn fit_scale(factor: u8, screen: Size) -> Scale {
    let mut factor = factor.clamp(1, MAX_SCALE);
    while factor > 1
        && (screen.width.checked_div(u32::from(factor)).unwrap_or(0) < MIN_SCREEN.width
            || screen.height.checked_div(u32::from(factor)).unwrap_or(0) < MIN_SCREEN.height)
    {
        factor = factor.saturating_sub(1);
    }
    Scale::new(factor).unwrap_or(Scale::ONE)
}

/// Échelle d'une apparence sur un écran.
fn resolve(look: Look, screen: Size) -> Scale {
    look.scale.map_or_else(
        || scale_for(screen),
        |s| Scale::new(s.factor().min(MAX_SCALE)).unwrap_or(Scale::ONE),
    )
}

/// `size` pixels en unités de l'interface à l'échelle `scale`, arrondi vers
/// le bas.
const fn logical(size: Size, scale: Scale) -> Size {
    scale.units(size)
}

/// Textes du bureau, dans la langue de l'appelant.
#[derive(Clone, Copy, Debug)]
pub struct DesktopTexts<'s> {
    /// Nom accessible du bouton-logo.
    pub applications: &'s str,
    /// Textes du lanceur.
    pub launcher: LauncherTexts<'s>,
    /// Textes du sélecteur.
    pub switcher: SwitcherTexts<'s>,
    /// Clavier absent, en deux lignes courtes (le rail fait 56 px).
    pub no_keyboard: [&'s str; 2],
    /// Souris absente, en deux lignes courtes.
    pub no_pointer: [&'s str; 2],
    /// Une fenêtre n'a pas pu s'ouvrir ou grandir, faute de mémoire, en
    /// deux lignes courtes.
    pub no_memory: [&'s str; 2],
    /// Nom accessible du bouton d'arrêt.
    pub power: &'s str,
    /// L'indicateur de confiance, sous le bouton-logo : qui reçoit le
    /// clavier.
    pub keyboard: KeyboardTexts<'s>,
}

/// Textes de l'indicateur de confiance (le rail fait 56 px).
#[derive(Clone, Copy, Debug)]
pub struct KeyboardTexts<'s> {
    /// Le clavier est à une surface du système.
    pub system: &'s str,
    /// Le clavier est au lanceur ou au sélecteur.
    pub desktop: &'s str,
    /// Le clavier n'est à personne.
    pub nobody: &'s str,
}

impl DesktopTexts<'static> {
    /// Textes français.
    pub const FR: Self = Self {
        applications: "Applications",
        launcher: LauncherTexts::FR,
        switcher: SwitcherTexts::FR,
        no_keyboard: ["Sans", "clavier"],
        no_pointer: ["Sans", "souris"],
        no_memory: ["Mémoire", "pleine"],
        power: "Arrêter",
        keyboard: KeyboardTexts {
            system: "Système",
            desktop: "Bureau",
            nobody: "—",
        },
    };
}

/// Fenêtre à ouvrir.
#[derive(Clone, Copy, Debug)]
pub struct WindowSpec<'s> {
    /// Nom vérifié de l'application (du manifeste, jamais de l'application).
    pub app: &'s str,
    /// Titre du document (vide : le nom seul).
    pub title: &'s str,
    /// Icône de l'application (atlas ou crochet d'icônes pré-rendues).
    pub icon: Option<IconId>,
    /// Taille voulue de la zone cliente.
    pub size: Size,
    /// Plus petite zone cliente acceptée.
    pub min: Size,
}

/// Ce que le bureau demande à qui l'héberge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopEvent {
    /// À livrer à l'application de la fenêtre.
    Client {
        /// Fenêtre destinataire.
        window: WindowId,
        /// Ce qu'elle reçoit.
        event: ClientEvent,
    },
    /// Lancer l'application de rang `0` dans la liste du lanceur.
    Launch(usize),
    /// Le bouton d'arrêt du panneau a été actionné : à qui héberge le
    /// bureau d'arrêter la machine (ou de demander confirmation).
    PowerOff,
    /// L'aide de l'application de cette fenêtre est demandée.
    Help(WindowId),
    /// Le verrouillage est demandé (Silex + L).
    Lock,
}

/// Bilan d'un rendu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderStats {
    /// Zones recomposées.
    pub rects: usize,
    /// Pixels recomposés et présentés.
    pub pixels: u64,
}

/// Liste des fenêtres figée à l'ouverture du sélecteur.
#[derive(Debug, Default)]
struct Snapshot {
    /// Application, titre, icône ; un aperçu est montré.
    rows: Vec<(String, String, Option<IconId>, bool)>,
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        // Noms et titres des fenêtres (des contenus du volume) : mis à zéro.
        for (name, title, ..) in &mut self.rows {
            jaspe_wipe::wipe(&mut core::mem::take(name).into_bytes());
            jaspe_wipe::wipe(&mut core::mem::take(title).into_bytes());
        }
    }
}

impl WindowList for Snapshot {
    fn len(&self) -> usize {
        self.rows.len()
    }
    fn name(&self, index: usize) -> &str {
        self.rows.get(index).map_or("", |r| r.0.as_str())
    }
    fn title(&self, index: usize) -> &str {
        self.rows.get(index).map_or("", |r| r.1.as_str())
    }
    fn icon(&self, index: usize) -> Option<IconId> {
        self.rows.get(index).and_then(|r| r.2)
    }
    fn preview(&self, index: usize) -> Option<ImageId> {
        // L'aperçu de rang `index` dans [`Desktop::previews`].
        let seen = self.rows.get(index).is_some_and(|r| r.3);
        seen.then(|| ImageId(u64::try_from(index).unwrap_or(u64::MAX)))
    }
}

/// Les aperçus du sélecteur, comme source d'images de son rendu.
struct Previews<'p>(&'p [Option<Surface>]);

impl Images for Previews<'_> {
    fn draw(&mut self, canvas: &mut Canvas<'_>, image: ImageId, rect: Rect) {
        let at = usize::try_from(image.0).ok();
        if let Some(Some(p)) = at.and_then(|i| self.0.get(i)) {
            // L'aperçu est déjà en pixels de l'écran.
            canvas.blit(&p.pixels(), p.bounds(), canvas.scale().point(rect.origin()));
        }
    }
}

/// Ce qu'une surface permet : sortir vers le moteur de rendu, ou non. Rien
/// n'est supposé : une application le dit ([`crate::Client::exposure`]), et
/// une fenêtre dont personne n'a rien dit est protégée.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Exposure {
    /// Un secret y est, ou pourrait y être : tant qu'elle existe, elle ou une
    /// image d'elle, le bureau entier reste au processeur.
    #[default]
    Protected,
    /// Ses pixels peuvent être copiés chez le moteur de rendu.
    Shareable,
}

/// Hauteur de l'indicateur de confiance.
const TRUST_HEIGHT: i32 = 32;

/// Points lus au plus par côté pour un point d'aperçu.
const SAMPLES: u64 = 4;

/// Moyenne de ce que couvre dans `buffer` le point réduit `x` (son rang, la
/// taille d'origine, la taille réduite) et `y`.
fn average(buffer: &Surface, x: (u64, u64, u64), y: (u64, u64, u64)) -> Color {
    let spots = |(at, from, to): (u64, u64, u64)| {
        let to = to.max(1);
        let count = from.div_ceil(to).clamp(1, SAMPLES);
        (0..count).map(move |k| {
            // Le milieu de la k-ième part.
            let part = at.saturating_mul(count).saturating_add(k).saturating_mul(2);
            let whole = to.saturating_mul(count).saturating_mul(2).max(1);
            let spot = part.saturating_add(1).saturating_mul(from);
            i32::try_from(spot.checked_div(whole).unwrap_or(0)).unwrap_or(i32::MAX)
        })
    };
    let (mut sum, mut count) = ([0_u32; 3], 0_u32);
    for sy in spots(y) {
        for sx in spots(x) {
            let Some(p) = buffer.pixel(sx, sy) else {
                continue;
            };
            let [_, rgb @ ..] = p.to_be_bytes();
            for (sum, c) in sum.iter_mut().zip(rgb) {
                *sum = sum.saturating_add(u32::from(c));
            }
            count = count.saturating_add(1);
        }
    }
    let [r, g, b] = sum.map(|c| {
        let mean = c.saturating_add(count / 2).checked_div(count).unwrap_or(0);
        u8::try_from(mean).unwrap_or(u8::MAX)
    });
    Color::rgb(r, g, b)
}

/// Aperçu d'une fenêtre : l'image de sa zone cliente réduite pour tenir
/// dans la case du sélecteur, centrée sur un fond `fill`. Une image fixe,
/// prise une fois, en pixels (la case multipliée par l'échelle du tampon).
/// Chaque point est la moyenne de [`SAMPLES`] × [`SAMPLES`] points de la
/// fenêtre au plus : un texte réduit reste un gris, pas des miettes.
fn preview(buffer: &Surface, fill: Color) -> Option<Surface> {
    let scale = buffer.scale();
    let case = Size::new(PREVIEW.0.unsigned_abs(), PREVIEW.1.unsigned_abs());
    let mut out = Surface::scaled(case, scale, fill).ok()?;
    let (pw, ph) = (out.width(), out.height());
    let (sw, sh) = (u64::from(buffer.width()), u64::from(buffer.height()));
    if sw == 0 || sh == 0 {
        return Some(out);
    }
    // La plus grande réduction qui tient, jamais un agrandissement.
    let wide = sw.saturating_mul(u64::from(ph)) >= sh.saturating_mul(u64::from(pw));
    let (tw, th) = if wide {
        let tw = u64::from(pw).min(sw);
        (
            tw,
            tw.saturating_mul(sh).checked_div(sw).unwrap_or(0).max(1),
        )
    } else {
        let th = u64::from(ph).min(sh);
        (
            th.saturating_mul(sw).checked_div(sh).unwrap_or(0).max(1),
            th,
        )
    };
    let (ox, oy) = (
        u64::from(pw).saturating_sub(tw) / 2,
        u64::from(ph).saturating_sub(th) / 2,
    );
    let coord = |v: u64| i32::try_from(v).unwrap_or(i32::MAX);
    let mut canvas = out.canvas();
    canvas.set_scale(Scale::ONE);
    for y in 0..th {
        for x in 0..tw {
            let at = Point::new(coord(ox.saturating_add(x)), coord(oy.saturating_add(y)));
            let color = average(buffer, (x, sw, tw), (y, sh, th));
            canvas.fill_rect(Rect::from_origin_size(at, Size::new(1, 1)), color);
        }
    }
    Some(out)
}

/// Ce que le bureau garde d'une fenêtre.
struct Frame<'f, 'a> {
    id: WindowId,
    /// Interface de la barre de titre (largeur de la fenêtre × 36 px).
    ui: Ui<'f, 'a>,
    bar: WidgetId,
    app: String,
    title: String,
    icon: Option<IconId>,
    /// Pixels de l'application, coin haut gauche de la zone cliente.
    buffer: Surface,
    /// L'image la plus petite qu'elle puisse avoir à la nouvelle échelle,
    /// prise avant de changer ([`Desktop::prepare`]).
    least: Option<Surface>,
    /// Son bouton dans le panneau.
    button: WidgetId,
    /// Dit par son application ; protégée tant que rien n'est dit.
    exposure: Exposure,
}

/// Le bureau.
pub struct Desktop<'f, 'a> {
    fonts: Fonts<'f, 'a>,
    atlas: Atlas<'a>,
    icon_draw: Option<IconDraw>,
    look: Look,
    /// Échelle appliquée, et taille de l'écran en pixels.
    scale: Scale,
    device: Size,
    palette: AppPalette,
    seat: Seat,
    frames: Vec<Option<Frame<'f, 'a>>>,
    panel: Ui<'f, 'a>,
    logo: WidgetId,
    /// L'indicateur de confiance : qui reçoit le clavier. Aucune
    /// application n'atteint le panneau : elle ne peut ni le couvrir, ni y
    /// dessiner.
    panel_trust: WidgetId,
    /// Ses textes : l'intitulé, le système, le bureau, personne.
    trust_texts: [String; 3],
    /// Boîte des boutons des fenêtres, sous l'indicateur.
    panel_apps: WidgetId,
    /// Compteur « +N » des boutons qui ne tiennent pas dans le panneau.
    panel_more: WidgetId,
    /// Boutons cachés faute de place.
    panel_hidden: usize,
    /// Bas du panneau : états, horloge, bouton d'arrêt.
    panel_foot: WidgetId,
    /// « Sans clavier », « sans souris » (cachés quand ils sont là).
    panel_no_keyboard: WidgetId,
    panel_no_pointer: WidgetId,
    /// « Mémoire pleine » (caché d'ordinaire).
    panel_no_memory: WidgetId,
    /// Une fenêtre vient d'être refusée ou retenue faute de mémoire
    /// ([`Desktop::take_short`]).
    short: bool,
    /// Une échelle vient d'être refusée ([`Desktop::take_refused_scale`]).
    refused: bool,
    /// Heures et minutes, sur deux lignes (cachées sans heure connue).
    panel_clock: WidgetId,
    power: WidgetId,
    clock: Option<(u8, u8)>,
    keyboard_present: bool,
    pointer_present: bool,
    launcher: Ui<'f, 'a>,
    launcher_id: WidgetId,
    switcher: Ui<'f, 'a>,
    switcher_id: WidgetId,
    /// Fenêtres du sélecteur ouvert, dans l'ordre montré.
    switching: Vec<WindowId>,
    /// Le sélecteur vient de se fermer : ses textes sont à mettre à zéro dès
    /// que le choix qu'il porte a été pris (fin du tour, pas avant).
    switcher_stale: bool,
    /// Leurs aperçus, pris à l'ouverture du sélecteur.
    /// `None` : fenêtre protégée, sans aperçu.
    previews: Vec<Option<Surface>>,
    /// L'un d'eux a été pris d'une fenêtre protégée : il le reste, quoi que
    /// devienne cette fenêtre.
    tainted: bool,
    /// Rien ne sort : verrouillé, ou personne n'a dit le contraire.
    shut: bool,
    /// Surface montrée par-dessus le bureau au dernier passage.
    shown: Mode,
    /// Dernière surface ouverte : elle reçoit encore ce que le poste lui
    /// adresse en la fermant (le pointeur qui la quitte).
    overlay: Mode,
    back: Surface,
    damage: Region,
    /// Le curseur du pointeur est dessiné.
    cursor_shown: bool,
    /// Où il a été dessiné au dernier rendu.
    cursor_at: Option<Point>,
    glyphs: GlyphCache,
    icons: IconCache,
    events: Vec<DesktopEvent>,
    lost: u32,
    /// Ce que la description en couches a déjà dit (rendu accéléré).
    pub(crate) scene: Tracker,
}

impl core::fmt::Debug for Desktop<'_, '_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Desktop")
            .field("screen", &self.seat.screen())
            .field("windows", &self.seat.stack().len())
            .field("mode", &self.seat.mode())
            .finish_non_exhaustive()
    }
}

/// Interface vide en pile verticale, sans marge.
fn new_ui<'f, 'a>(
    fonts: Fonts<'f, 'a>,
    atlas: &Atlas<'a>,
    dir: Dir,
    root: Style,
) -> Result<Ui<'f, 'a>, UiError> {
    let mut ui = Ui::new(fonts, root)?;
    ui.set_atlas(atlas.clone());
    ui.set_direction(dir);
    Ok(ui)
}

fn column() -> Style {
    Style::new(Kind::Stack(Axis::Vertical))
}

fn dispatch(ui: &mut Ui<'_, '_>, input: Input) -> Result<(), UiError> {
    let mut work = ui.default_work();
    ui.dispatch(input, &mut NoClipboard, &mut work)
}

fn frame_ui(ui: &mut Ui<'_, '_>, size: Size) -> Result<(), UiError> {
    let mut work = ui.default_work();
    ui.frame(size, &mut work).map(|_| ())
}

impl<'f, 'a> Desktop<'f, 'a> {
    /// Bureau d'un écran de `screen` pixels : panneau côté début, lanceur
    /// sur les applications `apps`, aucun fenêtre. L'échelle est celle de
    /// `look`, ou déduite de l'écran ([`Look::scale`]) ; tout le reste du
    /// bureau — fenêtres, pointeur, dégâts — se compte en unités de
    /// l'interface, `screen` divisé par l'échelle.
    ///
    /// # Errors
    /// [`DesktopError::Canvas`] si l'écran dépasse ce qu'un canevas porte ;
    /// [`DesktopError::Ui`] si une interface du bureau est refusée.
    pub fn new(
        fonts: Fonts<'f, 'a>,
        atlas: Atlas<'a>,
        screen: Size,
        look: Look,
        apps: Box<dyn AppList>,
        texts: &DesktopTexts<'_>,
    ) -> Result<Self, DesktopError> {
        let palette = app_palette(look.scheme, look.theme);
        let scale = resolve(look, screen);
        let device = screen;
        let screen = logical(device, scale);
        let back = Surface::new(
            device.width,
            device.height,
            Color::from_argb(palette.get(Token::Bureau).argb()),
        )?
        .with_scale(scale);
        // Glyphes et icônes sont rendus à l'échelle : leur cache grandit
        // comme leur surface.
        let cache = CACHE.saturating_mul(usize::from(scale.factor()).pow(2));
        // Panneau : rail de 56 px, marges de 8 px, écart de 4 px.
        let mut panel = new_ui(
            fonts,
            &atlas,
            look.dir,
            Style {
                padding: Edges {
                    top: Space::S,
                    bottom: Space::S,
                    ..Edges::default()
                },
                gap: Space::Xs,
                align: Align::Center,
                ..column()
            },
        )?;
        panel.set_background(Token::Systeme);
        let root = panel.root();
        let logo = LogoButton::add(&mut panel, root, IconId::of("jaspe"), texts.applications)?;
        let k = texts.keyboard;
        let mut work = panel.default_work();
        let panel_trust = PanelText::add(
            &mut panel,
            root,
            &[k.nobody],
            font::LEGENDE,
            Token::Texte,
            &mut work,
        )?;
        // Un aplat assez haut pour se voir d'un coup d'œil, en négatif.
        let mut style = panel.style(panel_trust)?;
        style.height = Dim::Px(Fixed::from_int(TRUST_HEIGHT));
        panel.set_style(panel_trust, style)?;
        let panel_apps = panel.add(
            root,
            Style {
                width: Dim::Fill(1),
                gap: Space::Xs,
                align: Align::Center,
                ..column()
            },
            Group::default(),
        )?;
        let panel_more = Label::add(&mut panel, root, "+0", font::LEGENDE, Token::TexteDoux)?;
        panel.set_hidden(panel_more, true)?;
        // Un vide qui pousse le bas du panneau au bord de l'écran.
        panel.add(
            root,
            Style {
                height: Dim::Fill(1),
                ..column()
            },
            Group::default(),
        )?;
        let panel_foot = panel.add(
            root,
            Style {
                width: Dim::Fill(1),
                gap: Space::Xs,
                ..column()
            },
            Group::default(),
        )?;
        let mut work = panel.default_work();
        let state = |panel: &mut Ui<'f, 'a>, lines: &[&str], work: &mut _| {
            let id = PanelText::add(
                panel,
                panel_foot,
                lines,
                font::LEGENDE,
                Token::TexteDoux,
                work,
            )?;
            panel.set_hidden(id, true)?;
            Ok::<_, UiError>(id)
        };
        let panel_no_keyboard = state(&mut panel, &texts.no_keyboard, &mut work)?;
        let panel_no_pointer = state(&mut panel, &texts.no_pointer, &mut work)?;
        let panel_no_memory = state(&mut panel, &texts.no_memory, &mut work)?;
        let panel_clock = PanelText::add(
            &mut panel,
            panel_foot,
            &["00", "00"],
            font::CORPS_FORT,
            Token::Texte,
            &mut work,
        )?;
        panel.set_hidden(panel_clock, true)?;
        let power = PanelPower::add(&mut panel, panel_foot, texts.power, &mut work)?;
        let mut launcher = new_ui(fonts, &atlas, look.dir, column())?;
        launcher.set_background(Token::Systeme);
        let root = launcher.root();
        let launcher_id = Launcher::add(&mut launcher, root, apps, &texts.launcher)?;
        let mut switcher = new_ui(fonts, &atlas, look.dir, column())?;
        // Le sélecteur se pose sur le bureau déjà composé.
        switcher.set_opaque(false);
        let root = switcher.root();
        let switcher_id = Switcher::add(
            &mut switcher,
            root,
            Box::new(Snapshot::default()),
            &texts.switcher,
        )?;
        let mut desktop = Self {
            fonts,
            atlas,
            icon_draw: None,
            look,
            scale,
            device,
            palette,
            seat: Seat::new(screen, look.dir),
            frames: Vec::new(),
            panel,
            logo,
            panel_trust,
            trust_texts: [k.system, k.desktop, k.nobody].map(String::from),
            panel_apps,
            panel_more,
            panel_hidden: 0,
            panel_foot,
            panel_no_keyboard,
            panel_no_memory,
            short: false,
            refused: false,
            panel_no_pointer,
            panel_clock,
            power,
            clock: None,
            keyboard_present: true,
            pointer_present: true,
            launcher,
            launcher_id,
            switcher,
            switcher_id,
            switching: Vec::new(),
            switcher_stale: false,
            previews: Vec::new(),
            tainted: false,
            shut: true,
            shown: Mode::Normal,
            overlay: Mode::Normal,
            back,
            damage: Region::new(),
            cursor_shown: false,
            cursor_at: None,
            scene: Tracker::default(),
            glyphs: GlyphCache::new(cache),
            icons: IconCache::new(cache),
            events: Vec::new(),
            lost: 0,
        };
        desktop.damage_all();
        desktop.layout()?;
        Ok(desktop)
    }

    /// Dessin des icônes pré-rendues (logos des pierres et des
    /// applications installées), pour toutes les surfaces du bureau.
    pub fn set_icon_draw(&mut self, draw: IconDraw) {
        self.icon_draw = Some(draw);
        self.panel.set_icon_draw(draw);
        self.launcher.set_icon_draw(draw);
        self.switcher.set_icon_draw(draw);
        for f in self.frames.iter_mut().flatten() {
            f.ui.set_icon_draw(draw);
        }
        self.damage_all();
    }

    /// Montre ou cache le curseur du pointeur (caché par défaut : un
    /// écran tactile ou un essai n'en veut pas). Il est dessiné en dernier,
    /// par-dessus tout, la pointe au point visé.
    pub const fn set_cursor(&mut self, shown: bool) {
        self.cursor_shown = shown;
    }

    /// La pointe du curseur, en pixels de l'écran ; `None` sans pointeur
    /// (absent, ou pas encore placé). C'est la place d'un curseur
    /// matériel : quand une carte graphique le tient, le bureau ne le
    /// dessine plus ([`Desktop::set_cursor`] à faux).
    #[must_use]
    pub fn pointer(&self) -> Option<Point> {
        self.seat
            .pointer()
            .filter(|_| self.pointer_present)
            .map(|p| self.scale.point(p))
    }

    /// L'image du curseur pour un curseur matériel : [`CURSOR_SIDE`] ×
    /// [`CURSOR_SIDE`] pixels `0xAARRGGBB`, rangée par rangée,
    /// transparents hors de la flèche, point actif (la pointe) en
    /// `(0, 0)`. C'est la flèche que le bureau dessine, aux mêmes couleurs
    /// et à la même échelle ; ce qui dépasse l'image (échelle de 4 et
    /// plus) est rogné.
    #[must_use]
    pub fn cursor_image(&self) -> Vec<u32> {
        let side = CURSOR_SIDE as usize;
        let mut image = alloc::vec![0; side.saturating_mul(side)];
        let palette = self.palette;
        let (ink, fill) = (
            palette.get(Token::Texte).argb(),
            palette.get(Token::Surface).argb(),
        );
        let k = usize::from(self.scale.factor());
        for (line, row) in image.chunks_exact_mut(side).enumerate() {
            let Some(cells) = line.checked_div(k).and_then(|y| CURSOR.get(y)) else {
                break;
            };
            for (column, pixel) in row.iter_mut().enumerate() {
                *pixel = match column.checked_div(k).and_then(|x| cells.as_bytes().get(x)) {
                    Some(b'X') => ink,
                    Some(b'.') => fill,
                    _ => 0,
                };
            }
        }
        image
    }

    /// Heure montrée par le panneau (heures, minutes).
    #[must_use]
    pub const fn clock(&self) -> Option<(u8, u8)> {
        self.clock
    }

    /// Met l'horloge du panneau à l'heure : heures et minutes sur deux
    /// lignes. `None`, ou une heure impossible : pas d'horloge. Seul le
    /// panneau est redessiné, et seulement si l'heure montrée change.
    ///
    /// # Errors
    /// [`DesktopError::Ui`].
    pub fn set_clock(&mut self, clock: Option<(u8, u8)>) -> Result<(), DesktopError> {
        let clock = clock.filter(|(h, m)| *h < 24 && *m < 60);
        if clock == self.clock {
            return Ok(());
        }
        self.clock = clock;
        if let Some((h, m)) = clock {
            let mut work = self.panel.default_work();
            PanelText::set(
                &mut self.panel,
                self.panel_clock,
                &[&alloc::format!("{h:02}"), &alloc::format!("{m:02}")],
                &mut work,
            )?;
        }
        self.panel.set_hidden(self.panel_clock, clock.is_none())?;
        self.layout()
    }

    /// Le périphérique est-il là ? (Tous le sont tant que rien n'a dit le
    /// contraire.)
    #[must_use]
    pub const fn present(&self, device: Device) -> bool {
        match device {
            Device::Keyboard => self.keyboard_present,
            Device::Pointer => self.pointer_present,
        }
    }

    /// La fenêtre qui a le clavier y reçoit un secret (ou plus).
    pub(crate) fn guard_secret(&mut self, typing: bool) {
        self.seat.guard_secret(typing);
    }

    /// Un périphérique d'entrée manque ou revient : le panneau le dit
    /// (« sans clavier », « sans souris ») ; sans souris, le curseur n'est
    /// pas dessiné.
    ///
    /// # Errors
    /// [`DesktopError::Ui`].
    pub fn set_present(&mut self, device: Device, present: bool) -> Result<(), DesktopError> {
        let (flag, label) = match device {
            Device::Keyboard => (&mut self.keyboard_present, self.panel_no_keyboard),
            Device::Pointer => (&mut self.pointer_present, self.panel_no_pointer),
        };
        if *flag == present {
            return Ok(());
        }
        *flag = present;
        self.panel.set_hidden(label, present)?;
        self.layout()
    }

    /// Montre ou cache « mémoire pleine » dans le panneau.
    ///
    /// # Errors
    /// [`DesktopError::Ui`].
    pub(crate) fn show_short(&mut self, shown: bool) -> Result<(), DesktopError> {
        self.panel.set_hidden(self.panel_no_memory, !shown)?;
        self.layout()
    }

    /// Une fenêtre a-t-elle été refusée, ou gardée à sa taille, faute de
    /// mémoire depuis la dernière lecture ?
    pub(crate) const fn take_short(&mut self) -> bool {
        core::mem::replace(&mut self.short, false)
    }

    /// Une échelle a-t-elle été refusée faute de mémoire depuis la dernière
    /// lecture ?
    pub(crate) const fn take_refused_scale(&mut self) -> bool {
        core::mem::replace(&mut self.refused, false)
    }

    /// Le poste : pile des fenêtres, mode, raccourcis (lecture).
    #[must_use]
    pub const fn seat(&self) -> &Seat {
        &self.seat
    }

    /// Apparence.
    #[must_use]
    pub const fn look(&self) -> Look {
        self.look
    }

    /// La touche Silex seule ouvre-t-elle le lanceur
    /// ([`Seat::set_launcher_key`]) ?
    pub const fn set_launcher_key(&mut self, on: bool) {
        self.seat.set_launcher_key(on);
    }

    /// Change l'apparence : tout est redessiné.
    ///
    /// # Errors
    /// [`DesktopError::Ui`] si une interface refuse la nouvelle mise en
    /// page.
    pub fn set_look(&mut self, look: Look) -> Result<(), DesktopError> {
        if resolve(look, self.device) != self.scale {
            self.look = look;
            return self.resize(self.device);
        }
        self.palette = app_palette(look.scheme, look.theme);
        if look.dir != self.look.dir {
            self.seat.set_screen(self.seat.screen(), look.dir);
            self.panel.set_direction(look.dir);
            self.launcher.set_direction(look.dir);
            self.switcher.set_direction(look.dir);
            for f in self.frames.iter_mut().flatten() {
                f.ui.set_direction(look.dir);
            }
        }
        self.look = look;
        self.paint_margin();
        self.damage_all();
        self.pump()
    }

    /// L'échelle demandée au prochain [`Desktop::resize`], qui l'applique
    /// avec la taille : les fenêtres ne sont ajustées qu'une fois.
    pub(crate) const fn ask_scale(&mut self, scale: Scale) {
        self.look.scale = Some(scale);
    }

    /// L'écran change de taille (`screen`, en pixels) ou l'apparence
    /// d'échelle : tout est redessiné, les fenêtres sont ramenées dans
    /// l'écran, rétrécies s'il le faut.
    /// Si l'échelle change, chaque tampon de fenêtre est remplacé à sa
    /// prochaine lecture ([`Desktop::buffer`]) : les applications
    /// redessinent tout. Une échelle plus grande dont les plus petites images
    /// ne tiennent pas en mémoire est refusée : l'ancienne reste, et le
    /// panneau dit « mémoire pleine ».
    ///
    /// # Errors
    /// [`DesktopError::Canvas`] si la taille dépasse ce qu'un canevas
    /// porte.
    pub fn resize(&mut self, screen: Size) -> Result<(), DesktopError> {
        self.palette = app_palette(self.look.scheme, self.look.theme);
        let bureau = self.color(Token::Bureau);
        if (self.back.width(), self.back.height()) != (screen.width, screen.height) {
            // L'ancienne image rend sa place d'abord : deux écrans 4K ne
            // tiennent pas toujours à la fois.
            self.back.wipe();
            self.back = Surface::new(0, 0, bureau)?;
            self.back = Surface::new(screen.width, screen.height, bureau)?;
        }
        let mut scale = resolve(self.look, screen);
        if scale.factor() > self.scale.factor() && !self.prepare(scale)? {
            // Jamais plus grande que l'ancienne : ses images tiennent.
            scale = fit_scale(self.scale.factor(), screen);
            self.look.scale = Some(scale);
            self.short = true;
            self.refused = true;
        }
        self.back.set_scale(scale);
        self.scale = scale;
        self.device = screen;
        let dir = self.look.dir;
        self.panel.set_direction(dir);
        self.launcher.set_direction(dir);
        self.switcher.set_direction(dir);
        for f in self.frames.iter_mut().flatten() {
            f.ui.set_direction(dir);
        }
        self.seat.set_screen(logical(screen, scale), dir);
        self.paint_margin();
        self.damage_all();
        self.pump()
    }

    /// Prend d'avance, à l'échelle `scale`, la plus petite image de chaque
    /// fenêtre — entière pour une surface du système, qui ne rétrécit pas.
    /// `false`, et rien n'est gardé, si elles ne laissent pas
    /// [`SPARE_BYTES`] au tas.
    fn prepare(&mut self, scale: Scale) -> Result<bool, DesktopError> {
        let fill = self.color(Token::Surface);
        for f in self.frames.iter_mut().flatten() {
            let least = self
                .seat
                .stack()
                .least_client(f.id)
                .unwrap_or(Size::new(0, 0));
            match window_image(least, scale, fill) {
                Err(e) if e == NO_MEMORY => {
                    for f in self.frames.iter_mut().flatten() {
                        f.least = None;
                    }
                    return Ok(false);
                }
                image => f.least = Some(image?),
            }
        }
        Ok(true)
    }

    /// Échelle appliquée par le bureau.
    #[must_use]
    pub const fn scale(&self) -> Scale {
        self.scale
    }

    /// Taille de l'écran en pixels, celle du dernier [`Desktop::resize`].
    #[must_use]
    pub const fn device(&self) -> Size {
        self.device
    }

    /// Taille du bureau en unités de l'interface : l'écran divisé par
    /// l'échelle.
    #[must_use]
    pub fn screen(&self) -> Size {
        self.seat.screen()
    }

    /// Remplit de `bureau` la bande que l'échelle laisse hors du bureau, à
    /// droite et en bas (moins d'une unité) : aucune forme ne l'atteint.
    fn paint_margin(&mut self) {
        let fill = self.color(Token::Bureau);
        let used = self.scale.size(self.seat.screen());
        let (w, h) = (px(self.device.width), px(self.device.height));
        let mut canvas = self.back.canvas();
        canvas.set_scale(Scale::ONE);
        canvas.fill_rect(Rect::from_ltrb(px(used.width), 0, w, h), fill);
        canvas.fill_rect(Rect::from_ltrb(0, px(used.height), w, h), fill);
    }

    /// `d`, zone du bureau, en pixels de l'écran ; la zone qui touche le
    /// bord droit ou le bas du bureau emporte la bande qui reste.
    pub(crate) fn device_rect(&self, d: Rect) -> Rect {
        let screen = self.seat.screen();
        let r = self.scale.rect(&d);
        let x1 = if d.x1() >= px(screen.width) {
            px(self.device.width)
        } else {
            r.x1()
        };
        let y1 = if d.y1() >= px(screen.height) {
            px(self.device.height)
        } else {
            r.y1()
        };
        Rect::from_ltrb(r.x0(), r.y0(), x1, y1)
    }

    /// Remplace la liste des applications du lanceur.
    ///
    /// # Errors
    /// [`DesktopError::Ui`].
    pub fn set_apps(&mut self, apps: Box<dyn AppList>) -> Result<(), DesktopError> {
        self.launcher
            .update::<Launcher, _>(self.launcher_id, |l, _| {
                l.set_model(apps);
                (Reply::RELAYOUT, ())
            })?;
        self.layout()
    }

    fn color(&self, token: Token) -> Color {
        Color::from_argb(self.palette.get(token).argb())
    }

    fn frame(&self, id: WindowId) -> Option<&Frame<'f, 'a>> {
        self.frames
            .get(id.slot())
            .and_then(Option::as_ref)
            .filter(|f| f.id == id)
    }

    fn frame_mut(&mut self, id: WindowId) -> Option<&mut Frame<'f, 'a>> {
        self.frames
            .get_mut(id.slot())
            .and_then(Option::as_mut)
            .filter(|f| f.id == id)
    }

    /// Ouvre une fenêtre : elle passe devant et reçoit le clavier. Sa zone
    /// cliente est remplie de `surface` jusqu'à ce que l'application y
    /// dessine ([`Desktop::buffer`]).
    ///
    /// # Errors
    /// [`DesktopError::TooManyWindows`] ; [`DesktopError::Ui`] et
    /// [`DesktopError::Canvas`] si sa décoration ou son tampon sont
    /// refusés (rien n'est alors ouvert).
    pub fn open_window(&mut self, spec: &WindowSpec<'_>) -> Result<WindowId, DesktopError> {
        self.open_window_as(spec, false)
    }

    /// [`Desktop::open_window`] d'une **surface du système** : au centre,
    /// cadre de 2 px en `cadre_systeme`, sans réduire ni agrandir ni
    /// redimensionner. Seul le compositeur la demande (par le
    /// [`crate::Shell`], jamais par une application).
    ///
    /// # Errors
    /// Celles de [`Desktop::open_window`].
    pub fn open_system_window(&mut self, spec: &WindowSpec<'_>) -> Result<WindowId, DesktopError> {
        self.open_window_as(spec, true)
    }

    fn open_window_as(
        &mut self,
        spec: &WindowSpec<'_>,
        system: bool,
    ) -> Result<WindowId, DesktopError> {
        let outer = |s: Size| {
            Size::new(
                s.width.saturating_add(2),
                s.height
                    .saturating_add(u32::try_from(TITLE_BAR).unwrap_or(0))
                    .saturating_add(1),
            )
        };
        let opened = if system {
            self.seat.open_fixed(outer(spec.size), outer(spec.min))
        } else {
            self.seat.open(outer(spec.size), outer(spec.min))
        };
        let id = opened.ok_or(DesktopError::TooManyWindows)?;
        match self.build(id, spec) {
            Ok(frame) => {
                let slot = id.slot();
                if self.frames.len() <= slot {
                    self.frames.resize_with(slot.saturating_add(1), || None);
                }
                if let Some(place) = self.frames.get_mut(slot) {
                    *place = Some(frame);
                }
                self.pump()?;
                Ok(id)
            }
            Err(e) => {
                self.short |= e == NO_MEMORY;
                self.seat.close(id);
                // Ce que la fenêtre mort-née a fait dire au poste est jeté.
                self.seat.drain().for_each(drop);
                Err(e)
            }
        }
    }

    fn build(
        &mut self,
        id: WindowId,
        spec: &WindowSpec<'_>,
    ) -> Result<Frame<'f, 'a>, DesktopError> {
        let client = self
            .seat
            .stack()
            .client_rect(id)
            .ok_or(DesktopError::UnknownWindow)?
            .size();
        let buffer = window_image(client, self.scale, self.color(Token::Surface))?;
        let mut ui = new_ui(self.fonts, &self.atlas, self.look.dir, column())?;
        // La barre se pose sur le fond à pans que le compositeur a peint.
        ui.set_opaque(false);
        if let Some(draw) = self.icon_draw {
            ui.set_icon_draw(draw);
        }
        let root = ui.root();
        let mut work = ui.default_work();
        let bar = TitleBar::add(&mut ui, root, spec.app, spec.title, spec.icon, &mut work)?;
        let mut work = self.panel.default_work();
        let button = PanelApp::add(
            &mut self.panel,
            self.panel_apps,
            spec.app,
            spec.icon,
            &mut work,
        )?;
        Ok(Frame {
            id,
            ui,
            bar,
            app: String::from(clip(spec.app, crate::chrome::MAX_TITLE_BYTES)),
            title: String::from(clip(spec.title, crate::chrome::MAX_TITLE_BYTES)),
            icon: spec.icon,
            buffer,
            least: None,
            button,
            exposure: Exposure::default(),
        })
    }

    /// Ferme une fenêtre.
    ///
    /// # Errors
    /// [`DesktopError::UnknownWindow`] ; [`DesktopError::Ui`].
    pub fn close_window(&mut self, id: WindowId) -> Result<(), DesktopError> {
        let button = self
            .frame(id)
            .map(|f| f.button)
            .ok_or(DesktopError::UnknownWindow)?;
        self.seat.close(id);
        self.panel.remove(button)?;
        if let Some(place) = self.frames.get_mut(id.slot()) {
            // Le tampon a pu porter un secret montré : effacé avant d'être lâché.
            if let Some(frame) = place.as_mut() {
                frame.buffer.wipe();
            }
            *place = None;
        }
        if self.shown == Mode::Switcher {
            // Son aperçu et son titre partent avec elle.
            self.rebuild_switcher()?;
        }
        self.pump()
    }

    /// Passe une fenêtre devant et lui donne le clavier.
    ///
    /// # Errors
    /// [`DesktopError::UnknownWindow`] ; [`DesktopError::Ui`].
    pub fn focus_window(&mut self, id: WindowId) -> Result<(), DesktopError> {
        if !self.seat.focus(id) {
            return Err(DesktopError::UnknownWindow);
        }
        self.pump()
    }

    /// Ferme le lanceur ou le sélecteur ouvert, sans rien choisir.
    ///
    /// # Errors
    /// [`DesktopError::Ui`].
    pub fn close_overlay(&mut self) -> Result<(), DesktopError> {
        self.seat.set_mode(Mode::Normal);
        self.pump()
    }

    /// Abandonne ce qu'un bouton enfoncé du pointeur a commencé, où que ce
    /// soit ; la fenêtre au clavier le perd et le reprend.
    ///
    /// # Errors
    /// [`DesktopError::Ui`] si une interface du bureau épuise son budget.
    pub(crate) fn interrupt(&mut self) -> Result<(), DesktopError> {
        self.seat.interrupt();
        self.pump()
    }

    /// Donne ou retire à la fenêtre le bouton « ? » de sa barre de titre ;
    /// une surface du système n'en porte jamais.
    ///
    /// # Errors
    /// [`DesktopError::UnknownWindow`] ; [`DesktopError::Ui`].
    pub fn set_help(&mut self, id: WindowId, help: bool) -> Result<(), DesktopError> {
        if !self.seat.stack().contains(id) {
            return Err(DesktopError::UnknownWindow);
        }
        self.seat.set_help(id, help);
        self.pump()
    }

    /// Remplace le titre du document d'une fenêtre.
    ///
    /// # Errors
    /// [`DesktopError::UnknownWindow`] ; [`DesktopError::Ui`].
    pub fn set_title(&mut self, id: WindowId, title: &str) -> Result<(), DesktopError> {
        let f = self.frame_mut(id).ok_or(DesktopError::UnknownWindow)?;
        let old = core::mem::replace(
            &mut f.title,
            String::from(clip(title, crate::chrome::MAX_TITLE_BYTES)),
        );
        jaspe_wipe::wipe(&mut old.into_bytes());
        let mut work = f.ui.default_work();
        TitleBar::set_title(&mut f.ui, f.bar, title, &mut work)?;
        self.layout()
    }

    /// Tampon de la zone cliente de la fenêtre, à sa taille courante : un
    /// tampon d'une autre taille est remplacé (rempli de `surface`).
    /// L'application y dessine puis déclare ce qu'elle a changé
    /// ([`Desktop::damage_client`]). Prêté, il est protégé ([`Exposure`])
    /// jusqu'à ce que l'application dise de nouveau ce qu'il montre.
    ///
    /// Si l'image à la taille courante ne tient pas en mémoire en laissant
    /// [`SPARE_BYTES`], la fenêtre garde sa taille d'avant (si l'échelle a
    /// changé, la plus grande de ses moitiés qui tient, jamais sous sa taille
    /// minimale ; une surface du système reste entière) : son cadre prend
    /// celle de l'image, elle en est prévenue, et le panneau dit « mémoire
    /// pleine ». Rétrécir n'est jamais refusé.
    ///
    /// # Errors
    /// [`DesktopError::UnknownWindow`] ; [`DesktopError::Canvas`] pour une
    /// taille que nul tampon ne porte ; jamais faute de mémoire.
    pub fn buffer(&mut self, id: WindowId) -> Result<&mut Surface, DesktopError> {
        let size = self
            .seat
            .stack()
            .client_rect(id)
            .ok_or(DesktopError::UnknownWindow)?
            .size();
        let fill = self.color(Token::Surface);
        let scale = self.scale;
        let f = self.frame_mut(id).ok_or(DesktopError::UnknownWindow)?;
        f.exposure = Exposure::Protected;
        if f.buffer.logical_size() != size || f.buffer.scale() != scale {
            let before = (f.buffer.logical_size(), f.buffer.scale());
            let least = f.least.take();
            let mut fresh = window_image(size, scale, fill);
            // L'ancien tampon a pu porter un secret montré : effacé avant d'être lâché.
            f.buffer.wipe();
            if fresh == Err(NO_MEMORY) {
                // Il rend sa place, et l'image est redemandée.
                f.buffer = Surface::new(0, 0, fill)?;
                fresh = window_image(size, scale, fill);
            }
            if fresh == Err(NO_MEMORY) {
                // Jamais plus grande que la taille demandée : le cadre peut
                // toujours prendre la sienne.
                let kept = if before.1 == scale {
                    within(before.0, size)
                } else {
                    size
                };
                let image = smaller_image(kept, scale, fill, least)?;
                let kept = image.logical_size();
                f.buffer = image;
                if kept != size {
                    self.short = true;
                    self.seat.shrink(id, kept);
                    self.pump()?;
                }
            } else {
                f.buffer = fresh?;
            }
        }
        let f = self.frame_mut(id).ok_or(DesktopError::UnknownWindow)?;
        Ok(&mut f.buffer)
    }

    /// Dit si quelque chose peut sortir vers le moteur de rendu ; rien,
    /// tant que ce n'est pas dit.
    pub(crate) const fn set_shut(&mut self, shut: bool) {
        self.shut = shut;
    }

    /// Ce que l'application de `id` dit de sa fenêtre, après avoir dessiné
    /// ([`Desktop::buffer`] la protège de nouveau). Protégée, elle n'a pas
    /// d'aperçu dans le sélecteur.
    pub fn set_exposure(&mut self, id: WindowId, exposure: Exposure) {
        let frame = self.frames.get_mut(id.slot()).and_then(Option::as_mut);
        if let Some(f) = frame.filter(|f| f.id == id) {
            f.exposure = exposure;
        }
    }

    /// Ce que permet une couche. Chacune est nommée : une sorte nouvelle ne
    /// se compile pas sans choix.
    pub(crate) fn exposure_of(&self, id: LayerId) -> Exposure {
        match id {
            LayerId::Window(w) => self.frame(w).map_or(Exposure::Protected, |f| f.exposure),
            // Le bureau entier composé, aperçus compris.
            LayerId::Switcher if !self.may_show_previews() => Exposure::Protected,
            LayerId::Switcher | LayerId::Wallpaper | LayerId::Launcher | LayerId::Panel => {
                Exposure::Shareable
            }
            LayerId::Cursor => Exposure::Protected,
        }
    }

    /// **Le seul prédicat du partage** : le moteur peut-il lire les pixels de
    /// cette couche dans une mémoire où le bureau les peint ? Une fenêtre
    /// d'application, déclarée partageable à cet instant, et rien d'autre à
    /// l'écran qui s'y oppose. Il dit aussi quelles surfaces naissent protégées
    /// chez le moteur, et se redemande à chaque peinture.
    #[must_use]
    pub fn may_share(&self, id: LayerId) -> bool {
        matches!(id, LayerId::Window(_))
            && self.may_leave()
            && self.exposure_of(id) == Exposure::Shareable
    }

    /// Les aperçus peuvent-ils sortir ? Jugé à la sortie, sur chaque fenêtre
    /// source : partie, ou protégée depuis, son aperçu est protégé. Et un
    /// aperçu pris pendant qu'elle l'était le reste, quoi qu'elle devienne :
    /// ses pixels sont ceux d'alors.
    fn may_show_previews(&self) -> bool {
        let shared = |w: &WindowId| self.exposure_of(LayerId::Window(*w)) == Exposure::Shareable;
        !self.tainted && (self.previews.is_empty() || self.switching.iter().all(shared))
    }

    pub(crate) const fn is_shut(&self) -> bool {
        self.shut
    }

    /// Le bureau peut-il confier sa scène, à cet instant ? Non dès qu'une
    /// surface protégée existe, montrée, réduite ou en aperçu : le panneau et
    /// le sélecteur en parlent.
    pub(crate) fn may_leave(&self) -> bool {
        !self.shut
            && self.may_show_previews()
            && !self.shows_system()
            && (self.frames.iter().flatten()).all(|f| f.exposure == Exposure::Shareable)
    }

    /// L'application a redessiné `rect` (en unités de l'interface, dans sa
    /// zone cliente).
    pub fn damage_client(&mut self, id: WindowId, rect: Rect) {
        let stack = self.seat.stack();
        let (Some(client), Some(window)) = (stack.client_rect(id), stack.rect(id)) else {
            return;
        };
        let on_screen = rect.translate(client.x0(), client.y0()).intersect(&client);
        if !stack.is_minimized(id) {
            self.damage.add(on_screen);
        }
        // Réduite, sa couche change quand même : elle peut être restaurée
        // avant la prochaine description.
        self.scene.changed(
            LayerId::Window(id),
            on_screen.translate(window.x0().saturating_neg(), window.y0().saturating_neg()),
        );
    }

    /// Tout l'écran est à recomposer.
    pub fn damage_all(&mut self) {
        self.damage
            .add(Rect::from_origin_size(Point::ORIGIN, self.seat.screen()));
    }

    /// Vide la file de ce que le bureau demande.
    pub fn drain(&mut self) -> impl Iterator<Item = DesktopEvent> + '_ {
        self.events.drain(..)
    }

    /// Demandes perdues faute de place dans la file.
    #[must_use]
    pub const fn lost_events(&self) -> u32 {
        self.lost.saturating_add(self.seat.lost_events())
    }

    fn push(&mut self, event: DesktopEvent) {
        if self.events.len() >= MAX_EVENTS {
            self.lost = self.lost.saturating_add(1);
        } else {
            self.events.push(event);
        }
    }

    /// Reçoit une entrée brute.
    ///
    /// # Errors
    /// [`DesktopError::Ui`] si une interface du bureau épuise son budget.
    pub fn handle(&mut self, input: RawInput) -> Result<(), DesktopError> {
        self.seat.handle(input);
        self.pump()
    }

    /// Applique ce que le poste a décidé, puis ce que les surfaces du
    /// bureau en ont fait, jusqu'à ce que plus rien ne bouge.
    pub(crate) fn pump(&mut self) -> Result<(), DesktopError> {
        for _ in 0..MAX_ROUNDS {
            self.sync_mode()?;
            let events: Vec<Event> = self.seat.drain().collect();
            let quiet = events.is_empty();
            for e in events {
                match e {
                    Event::Client { window, event } => {
                        self.push(DesktopEvent::Client { window, event });
                    }
                    Event::Panel(input) => dispatch(&mut self.panel, input)?,
                    Event::Overlay(input) => match self.overlay {
                        Mode::Launcher => dispatch(&mut self.launcher, input)?,
                        Mode::Switcher => dispatch(&mut self.switcher, input)?,
                        Mode::Normal => {}
                    },
                    Event::Global(action) => self.global(action)?,
                    Event::PowerOff => self.push(DesktopEvent::PowerOff),
                    Event::Lock => self.push(DesktopEvent::Lock),
                    Event::Help(window) => self.push(DesktopEvent::Help(window)),
                }
            }
            let acted = self.actions();
            if quiet && !acted {
                break;
            }
        }
        self.sync_mode()?;
        if self.switcher_stale && self.shown != Mode::Switcher {
            self.forget_switcher_texts()?;
        }
        self.sync_frames()?;
        self.sync_trust()?;
        self.layout()
    }

    /// L'indicateur de confiance dit qui reçoit le clavier : le nom vérifié
    /// de l'application ou, en négatif, le système.
    fn sync_trust(&mut self) -> Result<(), DesktopError> {
        let [system, desktop, nobody] = &self.trust_texts;
        let guarded = self.seat.guarded();
        let who = if guarded {
            system
        } else if self.seat.mode() != Mode::Normal {
            desktop
        } else {
            self.seat
                .stack()
                .focused()
                .and_then(|w| self.frame(w))
                .map_or(nobody, |f| &f.app)
        };
        let who = who.clone();
        let mut work = self.panel.default_work();
        PanelText::set(&mut self.panel, self.panel_trust, &[&who], &mut work)?;
        PanelText::set_inverted(&mut self.panel, self.panel_trust, guarded)?;
        Ok(())
    }

    /// Un raccourci global a été reconnu (le mode du poste a déjà changé).
    fn global(&mut self, action: GlobalAction) -> Result<(), DesktopError> {
        let step = |s: &mut Switcher, back: bool| {
            if back {
                s.previous();
            } else {
                s.next();
            }
        };
        match action {
            GlobalAction::ToggleLauncher | GlobalAction::SwitcherCancel => {}
            GlobalAction::SwitcherOpen { backward } => {
                self.sync_mode()?;
                if backward {
                    // Du curseur d'ouverture (la deuxième) à la dernière.
                    self.switcher
                        .update::<Switcher, _>(self.switcher_id, |s, _| {
                            step(s, true);
                            step(s, true);
                            (Reply::REPAINT, ())
                        })?;
                }
            }
            GlobalAction::SwitcherNext | GlobalAction::SwitcherPrevious => {
                let back = action == GlobalAction::SwitcherPrevious;
                self.switcher
                    .update::<Switcher, _>(self.switcher_id, |s, _| {
                        step(s, back);
                        (Reply::REPAINT, ())
                    })?;
            }
            GlobalAction::SwitcherCommit => {
                let chosen = self
                    .switcher
                    .get::<Switcher>(self.switcher_id)
                    .and_then(Switcher::chosen)
                    .and_then(|i| self.switching.get(i).copied());
                if let Some(w) = chosen {
                    self.seat.focus(w);
                }
            }
        }
        Ok(())
    }

    /// Ce que le panneau, le lanceur et le sélecteur ont signalé. Rend
    /// `true` si quelque chose a été fait.
    fn actions(&mut self) -> bool {
        let mut acted = false;
        let panel: Vec<_> = self.panel.drain_actions().collect();
        for a in panel {
            if a.kind != ActionKind::Activated {
                continue;
            }
            acted = true;
            if a.id == self.power {
                self.push(DesktopEvent::PowerOff);
            } else if a.id == self.logo {
                self.seat.set_mode(if self.seat.mode() == Mode::Launcher {
                    Mode::Normal
                } else {
                    Mode::Launcher
                });
            } else if let Some(w) = self
                .frames
                .iter()
                .flatten()
                .find(|f| f.button == a.id)
                .map(|f| f.id)
            {
                self.seat.set_mode(Mode::Normal);
                self.seat.focus(w);
            }
        }
        let launcher: Vec<_> = self.launcher.drain_actions().collect();
        for a in launcher {
            match a.kind {
                ActionKind::Selected(index) => {
                    self.push(DesktopEvent::Launch(index));
                    self.seat.set_mode(Mode::Normal);
                }
                ActionKind::Dismissed => {
                    self.seat.set_mode(Mode::Normal);
                }
                _ => continue,
            }
            acted = true;
        }
        let switcher: Vec<_> = self.switcher.drain_actions().collect();
        for a in switcher {
            match a.kind {
                ActionKind::Selected(index) => {
                    self.seat.set_mode(Mode::Normal);
                    if let Some(w) = self.switching.get(index).copied() {
                        self.seat.focus(w);
                    }
                }
                ActionKind::Dismissed => {
                    self.seat.set_mode(Mode::Normal);
                }
                _ => continue,
            }
            acted = true;
        }
        acted
    }

    /// La surface ouverte par-dessus le bureau a changé : elle est
    /// préparée (recherche vidée, liste des fenêtres figée, focus), le
    /// bouton-logo le montre, tout l'écran est à recomposer.
    fn sync_mode(&mut self) -> Result<(), DesktopError> {
        let mode = self.seat.mode();
        if mode == self.shown {
            return Ok(());
        }
        self.shown = mode;
        // Rouverts, ils ne montrent plus la même chose.
        self.scene.renew(LayerId::Launcher);
        self.scene.renew(LayerId::Switcher);
        if mode != Mode::Normal {
            self.overlay = mode;
        }
        // Un sélecteur qui se ferme (ou se rouvre) ne garde pas ses aperçus :
        // ils portaient le contenu des fenêtres.
        if mode != Mode::Switcher {
            self.wipe_previews();
            // Le choix du sélecteur (Alt relâché) est pris après ce
            // changement de mode : ses textes sont mis à zéro en fin de tour.
            self.switcher_stale = true;
        }
        self.damage_all();
        match mode {
            Mode::Normal => {}
            Mode::Launcher => {
                self.launcher
                    .update::<Launcher, _>(self.launcher_id, |l, _| {
                        l.set_query("");
                        (Reply::RELAYOUT, ())
                    })?;
                frame_ui(&mut self.launcher, self.seat.stack().area().size())?;
                let mut work = self.launcher.default_work();
                self.launcher
                    .set_focus(Some(self.launcher_id), true, &mut work)?;
            }
            Mode::Switcher => self.build_switcher()?,
        }
        let open = mode == Mode::Launcher;
        self.panel.update::<LogoButton, _>(self.logo, |b, _| {
            b.set_open(open);
            (Reply::REPAINT, ())
        })?;
        Ok(())
    }

    /// Refait le sélecteur ouvert, sur la même fenêtre si elle est encore là.
    fn rebuild_switcher(&mut self) -> Result<(), DesktopError> {
        let chosen = self
            .switcher
            .get::<Switcher>(self.switcher_id)
            .and_then(Switcher::chosen)
            .and_then(|at| self.switching.get(at))
            .copied();
        self.build_switcher()?;
        let at = self.switching.iter().position(|w| Some(*w) == chosen);
        if let Some(at) = at {
            self.switcher
                .update::<Switcher, _>(self.switcher_id, |s, _| {
                    s.choose(at);
                    (Reply::RELAYOUT, ())
                })?;
        }
        self.damage_all();
        Ok(())
    }

    /// Fige la liste des fenêtres du sélecteur et prend leurs aperçus.
    fn build_switcher(&mut self) -> Result<(), DesktopError> {
        self.wipe_previews();
        self.switcher_stale = false;
        self.switching = self
            .seat
            .stack()
            .recent()
            .iter()
            .copied()
            .take(MAX_WINDOWS)
            .collect();
        let fill = self.color(Token::Champ);
        // Une fenêtre protégée n'a que son icône : aucun de ses pixels n'est
        // copié. Une fenêtre dont l'aperçu est refusé sort du sélecteur : les
        // rangs de la liste et des aperçus restent les mêmes.
        let shown: Vec<(WindowId, Option<Surface>)> = self
            .switching
            .iter()
            .filter_map(|w| {
                let f = self.frame(*w)?;
                Some(match f.exposure {
                    Exposure::Protected => (*w, None),
                    Exposure::Shareable => (*w, Some(preview(&f.buffer, fill)?)),
                })
            })
            .collect();
        self.switching = shown.iter().map(|s| s.0).collect();
        // Lu à l'instant de la copie : tout prêt du tampon a remis la fenêtre
        // à « protégée » jusqu'à la déclaration qui suit.
        self.tainted = (self.switching.iter())
            .any(|w| self.exposure_of(LayerId::Window(*w)) != Exposure::Shareable);
        let rows = self
            .switching
            .iter()
            .filter_map(|w| self.frame(*w))
            .map(|f| {
                let seen = f.exposure == Exposure::Shareable;
                (f.app.clone(), f.title.clone(), f.icon, seen)
            })
            .collect();
        self.previews = shown.into_iter().map(|s| s.1).collect();
        self.switcher
            .update::<Switcher, _>(self.switcher_id, |s, _| {
                s.set_model(Box::new(Snapshot { rows }));
                (Reply::RELAYOUT, ())
            })?;
        frame_ui(&mut self.switcher, self.seat.screen())?;
        let mut work = self.switcher.default_work();
        self.switcher
            .set_focus(Some(self.switcher_id), true, &mut work)?;
        Ok(())
    }

    /// Met à zéro les aperçus du sélecteur (pixels du contenu des fenêtres)
    /// et les lâche.
    fn wipe_previews(&mut self) {
        for p in self.previews.iter_mut().flatten() {
            p.wipe();
        }
        self.previews.clear();
        self.tainted = false;
    }

    /// Le volume vient de se verrouiller : la fenêtre `id` reprend son nom
    /// d'application pour titre (le titre d'un document est un contenu du
    /// volume), et les aperçus du sélecteur, s'il est ouvert, sont refaits
    /// depuis les tampons déjà effacés.
    ///
    /// # Errors
    /// [`DesktopError::UnknownWindow`] ; celles de [`Desktop::set_title`].
    pub fn forget_window_title(&mut self, id: WindowId) -> Result<(), DesktopError> {
        self.set_title(id, "")
    }

    /// Les aperçus du sélecteur sont effacés, et refaits s'il est ouvert ;
    /// tout l'écran est à recomposer.
    ///
    /// # Errors
    /// Celles du sélecteur.
    pub fn forget_previews(&mut self) -> Result<(), DesktopError> {
        if self.shown == Mode::Switcher {
            self.build_switcher()?;
        } else {
            self.wipe_previews();
            self.forget_switcher_texts()?;
        }
        self.damage_all();
        Ok(())
    }

    /// Le sélecteur fermé ne garde pas les noms ni les titres de sa dernière
    /// ouverture.
    fn forget_switcher_texts(&mut self) -> Result<(), DesktopError> {
        self.switcher_stale = false;
        self.switcher
            .update::<Switcher, _>(self.switcher_id, |s, texts| {
                s.forget(texts);
                (Reply::REPAINT, ())
            })?;
        Ok(())
    }

    /// Titre de la fenêtre `id`.
    #[must_use]
    pub fn title(&self, id: WindowId) -> Option<&str> {
        self.frame(id).map(|f| f.title.as_str())
    }

    /// Les barres de titre et les boutons du panneau suivent l'état que le
    /// poste donne à chaque fenêtre.
    fn sync_frames(&mut self) -> Result<(), DesktopError> {
        for slot in 0..self.frames.len() {
            let Some(f) = self.frames.get_mut(slot).and_then(Option::as_mut) else {
                continue;
            };
            let Some(chrome) = self.seat.chrome(f.id) else {
                continue;
            };
            if f.ui.get::<TitleBar>(f.bar).map(TitleBar::chrome) != Some(chrome) {
                f.ui.update::<TitleBar, _>(f.bar, |b, _| {
                    b.set_chrome(chrome);
                    (Reply::REPAINT, ())
                })?;
            }
            if self.panel.get::<PanelApp>(f.button).map(PanelApp::front) != Some(chrome.active) {
                self.panel.update::<PanelApp, _>(f.button, |b, _| {
                    b.set_front(chrome.active);
                    (Reply::REPAINT, ())
                })?;
            }
        }
        Ok(())
    }

    /// Boutons de fenêtres cachés parce que le panneau est trop court pour
    /// tous : le panneau les compte (« +N »), le sélecteur les atteint.
    #[must_use]
    pub const fn panel_hidden(&self) -> usize {
        self.panel_hidden
    }

    /// Le panneau ne déborde pas : il montre les boutons des fenêtres qui
    /// tiennent dans sa hauteur, dans l'ordre d'ouverture, et compte les
    /// autres.
    fn fit_panel(&mut self) -> Result<(), DesktopError> {
        let buttons: Vec<WidgetId> = self.panel.children(self.panel_apps).collect();
        let step = PANEL_BUTTON.saturating_add(PANEL_GAP);
        // Le bas du panneau garde sa hauteur : elle se lit après une mise
        // en page (ses lignes cachées n'y comptent pas).
        frame_ui(&mut self.panel, self.seat.panel_rect().size())?;
        let foot = self
            .panel
            .rect(self.panel_foot)
            .map_or(0, |r| px(r.height()))
            .saturating_add(PANEL_GAP);
        let trust = self
            .panel
            .rect(self.panel_trust)
            .map_or(0, |r| px(r.height()))
            .saturating_add(PANEL_GAP);
        // Sous le bouton-logo et l'indicateur, entre les marges, au-dessus
        // du bas.
        let room = px(self.seat.panel_rect().height())
            .saturating_sub(PANEL_PAD.saturating_mul(2))
            .saturating_sub(step)
            .saturating_sub(trust)
            .saturating_sub(foot);
        let count = i32::try_from(buttons.len()).unwrap_or(i32::MAX);
        let all = count.saturating_mul(step).saturating_sub(PANEL_GAP);
        let shown = if all <= room {
            buttons.len()
        } else {
            // Chaque bouton montré, son écart, puis le compteur.
            let fit = room
                .saturating_sub(PANEL_MORE)
                .max(0)
                .checked_div(step)
                .unwrap_or(0);
            usize::try_from(fit).unwrap_or(0).min(buttons.len())
        };
        for (i, b) in buttons.iter().enumerate() {
            self.panel.set_hidden(*b, i >= shown)?;
        }
        let hidden = buttons.len().saturating_sub(shown);
        if hidden != self.panel_hidden {
            self.panel_hidden = hidden;
            if let Some(text) = self.panel.get::<Label>(self.panel_more).map(Label::text) {
                self.panel.set_text(
                    self.panel_more,
                    text,
                    alloc::format!("+{hidden}").as_bytes(),
                )?;
            }
            self.panel.set_hidden(self.panel_more, hidden == 0)?;
        }
        Ok(())
    }

    /// Met en page ce qui est montré : les entrées suivantes sont routées
    /// sur cette géométrie.
    fn layout(&mut self) -> Result<(), DesktopError> {
        self.fit_panel()?;
        frame_ui(&mut self.panel, self.seat.panel_rect().size())?;
        match self.shown {
            Mode::Normal => {}
            Mode::Launcher => frame_ui(&mut self.launcher, self.seat.stack().area().size())?,
            Mode::Switcher => frame_ui(&mut self.switcher, self.seat.screen())?,
        }
        for slot in 0..self.frames.len() {
            let Some(f) = self.frames.get_mut(slot).and_then(Option::as_mut) else {
                continue;
            };
            if let Some(r) = self.seat.stack().rect(f.id) {
                let bar = Size::new(r.width(), u32::try_from(TITLE_BAR).unwrap_or(0));
                frame_ui(&mut f.ui, bar)?;
            }
        }
        Ok(())
    }

    /// Recompose les zones abîmées dans le tampon arrière, puis les présente
    /// à `screen` en un seul appel. Sans rien d'abîmé, rien n'est écrit.
    ///
    /// # Errors
    /// [`DesktopError::Ui`] si une interface du bureau épuise son budget.
    pub fn render(&mut self, screen: &mut dyn Screen) -> Result<RenderStats, DesktopError> {
        self.pump()?;
        let whole = Rect::from_origin_size(Point::ORIGIN, self.seat.screen());
        let mut damage = self.gather_damage();
        self.scene.rendered();
        damage.clip(&whole);
        let mut stats = RenderStats::default();
        let mut shown = [Rect::EMPTY; Region::MAX_RECTS];
        for (d, shown) in damage.rects().iter().zip(&mut shown) {
            self.compose(*d);
            *shown = self.device_rect(*d);
            stats.rects = stats.rects.saturating_add(1);
            stats.pixels = stats.pixels.saturating_add(shown.area());
        }
        let shown = shown.get(..stats.rects).unwrap_or_default();
        if !shown.is_empty() {
            screen.present(&self.back.pixels(), shown);
        }
        Ok(stats)
    }

    /// La surface ouverte par-dessus le bureau, telle que composée.
    pub(crate) const fn shown_mode(&self) -> Mode {
        self.shown
    }

    /// La place du curseur dessiné, s'il l'est.
    pub(crate) fn cursor_footprint(&self) -> Option<Rect> {
        self.cursor_at.map(cursor_rect)
    }

    /// Ce qui a changé à l'écran depuis le dernier appel, et dans chaque
    /// couche ; le curseur y est suivi.
    pub(crate) fn gather_damage(&mut self) -> Region {
        // Ce que chaque interface a redessiné, à sa place sur l'écran.
        let mut damage = core::mem::take(&mut self.damage);
        let tracker = &mut self.scene;
        let mut gather = |ui: &mut Ui<'_, '_>, at: Option<Point>, layer: LayerId| {
            for r in ui.take_damage().rects() {
                tracker.changed(layer, *r);
                if let Some(at) = at {
                    damage.add(r.translate(at.x, at.y));
                }
            }
        };
        gather(
            &mut self.panel,
            Some(self.seat.panel_rect().origin()),
            LayerId::Panel,
        );
        match self.shown {
            Mode::Normal => {}
            Mode::Launcher => gather(
                &mut self.launcher,
                Some(self.seat.stack().area().origin()),
                LayerId::Launcher,
            ),
            Mode::Switcher => gather(&mut self.switcher, Some(Point::ORIGIN), LayerId::Switcher),
        }
        for f in self.frames.iter_mut().flatten() {
            let stack = self.seat.stack();
            // Réduite, elle ne change rien à l'écran, mais sa couche change :
            // elle peut revenir avant la prochaine description.
            let at = stack.rect(f.id).filter(|_| !stack.is_minimized(f.id));
            gather(&mut f.ui, at.map(|r| r.origin()), LayerId::Window(f.id));
        }
        for r in self.seat.take_damage().rects() {
            damage.add(*r);
        }
        // Le curseur a bougé, paru ou disparu : son ancienne place et la
        // nouvelle sont à recomposer.
        let cursor = self
            .seat
            .pointer()
            .filter(|_| self.cursor_shown && self.pointer_present);
        if cursor != self.cursor_at {
            for p in [self.cursor_at, cursor].into_iter().flatten() {
                damage.add(cursor_rect(p));
            }
            self.cursor_at = cursor;
        }
        damage
    }

    /// Range ce qui a changé par couche ; le processeur, lui, garde tout ce
    /// qu'il a à repeindre.
    pub(crate) fn sort_damage(&mut self) {
        self.damage = self.gather_damage();
    }

    /// Le brouillon a servi : la zone `d` du tampon arrière est recomposée.
    fn mend(&mut self, d: Rect) {
        let screen = Rect::from_origin_size(Point::ORIGIN, self.seat.screen());
        self.compose(d.intersect(&screen));
    }

    /// Peint la zone `zone` (pixels, repère de la couche) de la couche `id`
    /// **seule**, et en donne les rangées à `out`, bout à bout, quelques-unes à
    /// la fois : opaques, ou transparentes (0) hors de la forme d'une fenêtre.
    /// `out` rend faux pour arrêter. Ce que le processeur a à repeindre ne
    /// change pas.
    ///
    /// `false`, et ce qui a été donné ne vaut rien : la couche n'est plus là,
    /// n'a plus la taille `size`, la zone sort d'elle, la mémoire manque, ou
    /// `out` a arrêté.
    pub(crate) fn paint_layer(
        &mut self,
        id: LayerId,
        size: Size,
        zone: Rect,
        out: &mut dyn FnMut(&[u32]) -> bool,
    ) -> bool {
        let layer = self.layer_rect(id);
        let whole = Rect::from_origin_size(Point::ORIGIN, size);
        if layer.is_none_or(|r| r.size() != size) || zone.is_empty() || !whole.contains_rect(&zone)
        {
            return false;
        }
        let Some(band) = Band::new(zone.width()) else {
            return false;
        };
        self.note_painted(id);
        if let LayerId::Window(window) = id {
            return self.paint_alone(window, zone, band, out);
        }
        // Une couche à la taille de l'écran, ou qui y tient : peinte à sa
        // place dans le tampon arrière, recomposé ensuite.
        let origin = layer.map_or(Point::ORIGIN, |r| r.origin());
        let at = zone.translate(origin.x, origin.y);
        let draft = self.scale.cover(&at);
        self.paint_flat(id, draft);
        let pixels = self.back.pixels();
        let good = band.give(&at, out, |y, line| {
            add_row(line, &pixels, at, y, &(at.x0()..at.x1()))
        });
        self.mend(draft);
        good
    }

    /// [`Desktop::paint_layer`] d'une fenêtre : ce que l'application a peint va
    /// de son tampon à `out`, sans passer par le tampon arrière. Le reste
    /// (barre de titre, contour, coins) se peint dans des brouillons à sa
    /// taille.
    fn paint_alone(
        &mut self,
        id: WindowId,
        zone: Rect,
        band: Band,
        out: &mut dyn FnMut(&[u32]) -> bool,
    ) -> bool {
        let stack = self.seat.stack();
        let (Some(rect), Some(client), Some(f)) =
            (stack.rect(id), stack.client_rect(id), self.frame(id))
        else {
            return false;
        };
        let (dx, dy) = (rect.x0().saturating_neg(), rect.y0().saturating_neg());
        let place = Placed {
            rect: rect.translate(dx, dy),
            client: client.translate(dx, dy),
            chrome: self.seat.chrome(id),
        };
        let own = own_pixels(f, place, self.scale).intersect(&zone);
        let [top, left, right, bottom] = zone.without(&own);
        // De gauche à droite : une rangée se fait bout à bout. Sans brouillon :
        // l'application.
        let mut pieces = [top, left, own, right, bottom].map(|part| (part, None));
        for (rank, (part, draft)) in pieces.iter_mut().enumerate() {
            if rank == 2 || part.is_empty() {
                continue;
            }
            *draft = self.draft(id, place, *part);
            if draft.is_none() {
                return false;
            }
        }
        let Some(f) = self.frame(id) else {
            return false;
        };
        let shape = self.scale.pan_rect(&PanRect::new(place.rect, WINDOW_PAN));
        let strate = shape.translate(0, self.scale.point(Point::new(0, STRATE)).y);
        let corner = self.scale.point(place.client.origin());
        band.give(&zone, out, |y, line| {
            // Hors de la fenêtre et de sa strate, rien : ce que l'application
            // a écrit n'en décide pas.
            let solid = match (shape.row_span(y), strate.row_span(y)) {
                (Some(a), Some(b)) => a.x0.min(b.x0)..a.x1.max(b.x1),
                (Some(a), None) | (None, Some(a)) => a.x0..a.x1,
                (None, None) => 0..0,
            };
            let mut crossed = pieces.iter().filter(|(p, _)| (p.y0()..p.y1()).contains(&y));
            crossed.all(|(part, draft)| {
                let (from, at) = match draft {
                    Some(Draft { image, at }) => (image.pixels(), *at),
                    None => (f.buffer.pixels(), corner),
                };
                let (dx, dy) = (at.x.saturating_neg(), at.y.saturating_neg());
                let solid = solid.start.saturating_add(dx)..solid.end.saturating_add(dx);
                let there = part.translate(dx, dy);
                add_row(line, &from, there, y.saturating_add(dy), &solid)
            })
        })
    }

    /// Peint le morceau `part` (pixels) de la fenêtre `id`, posée en `place`,
    /// dans une image à sa taille. Rien : la mémoire manque.
    fn draft(&mut self, id: WindowId, place: Placed, part: Rect) -> Option<Draft> {
        let scale = self.scale;
        let units = scale.cover(&part);
        let (dx, dy) = (units.x0().saturating_neg(), units.y0().saturating_neg());
        let clear = Color::from_argb(0);
        let mut draft = Draft {
            image: Surface::scaled(units.size(), scale, clear).ok()?,
            at: scale.point(units.origin()),
        };
        let place = Placed {
            rect: place.rect.translate(dx, dy),
            client: place.client.translate(dx, dy),
            ..place
        };
        let f = self.frames.get(id.slot())?.as_ref()?;
        let mut res = Resources {
            palette: self.palette,
            glyphs: &mut self.glyphs,
            icons: &mut self.icons,
        };
        let all = Rect::from_origin_size(Point::ORIGIN, units.size());
        let mut canvas = draft.image.canvas();
        paint_window(&mut canvas, &mut res, f, place, self.look, all);
        Some(draft)
    }

    /// Peint `d` d'une couche pleine à sa place dans le brouillon.
    fn paint_flat(&mut self, id: LayerId, d: Rect) {
        if id == LayerId::Switcher {
            // Un bandeau posé sur le bureau, panneau compris : la couche est
            // le bureau entier, tel que le processeur le compose.
            self.compose(d);
            self.paint_margin();
            return;
        }
        let screen = self.seat.screen();
        let mut canvas = self.back.canvas();
        let mut res = Resources {
            palette: self.palette,
            glyphs: &mut self.glyphs,
            icons: &mut self.icons,
        };
        canvas.set_clip(PanRect::plain(d));
        match id {
            LayerId::Wallpaper => {
                wallpaper(&mut canvas, screen, self.look.dir, d, &self.palette);
            }
            LayerId::Launcher => {
                let area = self.seat.stack().area();
                render_ui(&self.launcher, &mut canvas, area, d, &mut res, None);
            }
            LayerId::Panel => {
                let rect = self.seat.panel_rect();
                paint_panel(&self.panel, &mut canvas, rect, self.look.dir, d, &mut res);
            }
            LayerId::Switcher | LayerId::Window(_) | LayerId::Cursor => {}
        }
        // Le brouillon a pu porter autre chose dans la bande hors échelle.
        self.paint_margin();
    }

    /// Recompose la zone `d` du tampon arrière, du fond vers le dessus.
    fn compose(&mut self, d: Rect) {
        let palette = self.palette;
        let color = |t: Token| Color::from_argb(palette.get(t).argb());
        let screen = self.seat.screen();
        let stack = self.seat.stack();
        let area = stack.area();
        let panel_rect = self.seat.panel_rect();
        let mut canvas = self.back.canvas();
        let mut res = Resources {
            palette,
            glyphs: &mut self.glyphs,
            icons: &mut self.icons,
        };
        canvas.set_clip(PanRect::plain(d));
        if self.shown == Mode::Launcher {
            // Le lanceur couvre toute la zone des fenêtres, opaque.
            render_ui(&self.launcher, &mut canvas, area, d, &mut res, None);
        } else {
            // Le panneau, opaque, cache le reste.
            let below = Below {
                seat: &self.seat,
                frames: &self.frames,
                look: self.look,
            };
            for part in d.without(&panel_rect) {
                below.paint(&mut canvas, &mut res, stack.order(), part);
            }
        }
        canvas.set_clip(PanRect::plain(d));
        paint_panel(
            &self.panel,
            &mut canvas,
            panel_rect,
            self.look.dir,
            d,
            &mut res,
        );
        if self.shown == Mode::Switcher {
            let whole = Rect::from_origin_size(Point::ORIGIN, screen);
            let mut previews = Previews(&self.previews);
            render_ui(
                &self.switcher,
                &mut canvas,
                whole,
                d,
                &mut res,
                Some(&mut previews),
            );
        }
        if let Some(at) = self.cursor_at
            && cursor_rect(at).intersects(&d)
        {
            canvas.set_clip(PanRect::plain(d));
            let (ink, fill) = (color(Token::Texte), color(Token::Surface));
            for (row, y) in CURSOR.iter().zip(at.y..) {
                for (cell, x) in row.bytes().zip(at.x..) {
                    let paint = match cell {
                        b'X' => ink,
                        b'.' => fill,
                        _ => continue,
                    };
                    canvas.fill_rect(
                        Rect::from_ltrb(x, y, x.saturating_add(1), y.saturating_add(1)),
                        paint,
                    );
                }
            }
        }
        canvas.reset_clip();
    }
}

/// Aire, en unités, à partir de laquelle ce qu'une fenêtre cache n'est pas
/// peint : en dessous, découper coûte plus que peindre.
const HIDDEN_AREA: u64 = 4096;

/// Ce qui est sous le panneau : les fenêtres et le fond.
struct Below<'a, 'f, 't> {
    seat: &'a Seat,
    frames: &'a [Option<Frame<'f, 't>>],
    look: Look,
}

impl Below<'_, '_, '_> {
    /// Peint dans `d` le fond et les fenêtres `order`, du fond vers le dessus,
    /// sans peindre ce qu'une fenêtre plus haute cache. Le travail est borné
    /// par la surface : chaque découpe en retire [`HIDDEN_AREA`] au moins.
    fn paint(&self, canvas: &mut Canvas<'_>, res: &mut Resources<'_>, order: &[WindowId], d: Rect) {
        if d.is_empty() {
            return;
        }
        let Some((&id, rest)) = order.split_last() else {
            wallpaper(canvas, self.seat.screen(), self.look.dir, d, &res.palette);
            return;
        };
        let stack = self.seat.stack();
        let shown = stack
            .rect(id)
            .filter(|r| !stack.is_minimized(id) && window_foot(*r).intersects(&d));
        let (Some(rect), Some(client), Some(f)) = (
            shown,
            stack.client_rect(id),
            self.frames
                .get(id.slot())
                .and_then(Option::as_ref)
                .filter(|f| f.id == id),
        ) else {
            self.paint(canvas, res, rest, d);
            return;
        };
        // Entre ses pans, une fenêtre est opaque sur toute sa largeur.
        let pan = i32::try_from(WINDOW_PAN).unwrap_or(0);
        let core = Rect::from_ltrb(
            rect.x0(),
            rect.y0().saturating_add(pan),
            rect.x1(),
            rect.y1().saturating_sub(pan),
        );
        if core.intersect(&d).area() < HIDDEN_AREA {
            self.paint(canvas, res, rest, d);
        } else {
            for part in d.without(&core) {
                self.paint(canvas, res, rest, part);
            }
        }
        let place = Placed {
            rect,
            client,
            chrome: self.seat.chrome(id),
        };
        paint_window(canvas, res, f, place, self.look, d);
    }
}

/// Peint le panneau, et son filet côté fin.
fn paint_panel(
    panel: &Ui<'_, '_>,
    canvas: &mut Canvas<'_>,
    rect: Rect,
    dir: Dir,
    d: Rect,
    res: &mut Resources<'_>,
) {
    render_ui(panel, canvas, rect, d, res, None);
    let x = match dir {
        Dir::Ltr => rect.x1().saturating_sub(1),
        Dir::Rtl => rect.x0(),
    };
    canvas.set_clip(PanRect::plain(d));
    canvas.fill_rect(
        Rect::from_ltrb(x, rect.y0(), x.saturating_add(1), rect.y1()),
        Color::from_argb(res.palette.get(Token::Bordure).argb()),
    );
}

/// Où une fenêtre est peinte, et son état.
#[derive(Clone, Copy)]
struct Placed {
    rect: Rect,
    client: Rect,
    chrome: Option<Chrome>,
}

/// Ce qu'une fenêtre couvre, strate comprise.
const fn window_foot(rect: Rect) -> Rect {
    Rect::from_ltrb(
        rect.x0(),
        rect.y0(),
        rect.x1(),
        rect.y1().saturating_add(STRATE),
    )
}

/// Ce qui, d'une fenêtre posée en `place` au coin de son repère, n'est que les
/// pixels de son application (pixels, même repère) : ni barre, ni contour ou
/// cadre (2 unités au plus), ni coins coupés. Rien si son tampon attend d'être
/// refait à l'échelle `scale`.
fn own_pixels(f: &Frame<'_, '_>, place: Placed, scale: Scale) -> Rect {
    if f.buffer.scale() != scale {
        return Rect::EMPTY;
    }
    let Placed { rect, client, .. } = place;
    let pan = i32::try_from(WINDOW_PAN).unwrap_or(0);
    let plain = Rect::from_ltrb(
        rect.x0().saturating_add(2),
        rect.y0().saturating_add(TITLE_BAR),
        rect.x1().saturating_sub(2),
        rect.y1().saturating_sub(pan),
    );
    let have = Rect::from_origin_size(client.origin(), f.buffer.logical_size());
    scale.rect(&have.intersect(&client).intersect(&plain))
}

/// Un morceau de fenêtre peint à part, et la place de son coin. Effacé quand
/// il est lâché, d'où que l'on sorte.
struct Draft {
    image: Surface,
    at: Point,
}

impl Drop for Draft {
    fn drop(&mut self) {
        self.image.wipe();
    }
}

/// Pixels donnés d'un coup au moteur, à une rangée près : ce qui tient en
/// cache, et peu d'appels au noyau pour qui les écrit dans sa mémoire.
const BAND: usize = 16 << 10;

/// Les rangées en route vers le moteur. Une fenêtre ordinaire, mais ses pixels
/// ne restent pas dans le tas : effacée quand elle est lâchée.
struct Band {
    line: Vec<u32>,
    /// Pixels qu'elle a portés, au plus.
    most: usize,
}

impl Band {
    /// De quoi porter des rangées de `width` pixels. Rien : la mémoire manque.
    fn new(width: u32) -> Option<Self> {
        let mut line = Vec::new();
        let room = BAND.checked_add(usize::try_from(width).ok()?)?;
        line.try_reserve_exact(room).ok()?;
        Some(Self { line, most: 0 })
    }

    /// Donne à `out` les rangées de `zone`, que `row` ajoute une à une. Faux :
    /// `row` n'a pas pu, ou `out` arrête.
    fn give(
        mut self,
        zone: &Rect,
        out: &mut dyn FnMut(&[u32]) -> bool,
        mut row: impl FnMut(i32, &mut Vec<u32>) -> bool,
    ) -> bool {
        for y in zone.y0()..zone.y1() {
            let good = row(y, &mut self.line);
            self.most = self.most.max(self.line.len());
            if !good {
                return false;
            }
            if self.line.len() >= BAND || y.saturating_add(1) == zone.y1() {
                if !out(&self.line) {
                    return false;
                }
                self.line.clear();
            }
        }
        true
    }
}

impl Drop for Band {
    fn drop(&mut self) {
        // Jamais au-delà de sa capacité : rien n'est demandé ici.
        self.line.resize(self.most, 0);
        jaspe_wipe::zero_words(&mut self.line);
    }
}

/// Ajoute à `line` la rangée `y` de la zone `part` de `from`, opaque dans
/// `solid` et transparente (0) ailleurs. Faux, et rien n'est ajouté : elle
/// n'est pas toute dans `from`.
fn add_row(line: &mut Vec<u32>, from: &Pixels<'_>, part: Rect, y: i32, solid: &Range<i32>) -> bool {
    const OPAQUE: u32 = 0xFF00_0000;
    let index = |v: i32| usize::try_from(v).ok();
    let held = u32::try_from(y).ok().and_then(|y| from.pixel_row(y));
    let held = held.and_then(|r| r.get(index(part.x0())?..index(part.x1())?));
    let Some(held) = held else {
        return false;
    };
    if solid.start <= part.x0() && part.x1() <= solid.end {
        line.extend(held.iter().map(|p| p | OPAQUE));
    } else {
        let placed = held.iter().zip(part.x0()..);
        line.extend(placed.map(|(p, x)| if solid.contains(&x) { p | OPAQUE } else { 0 }));
    }
    true
}

/// Peint la fenêtre `f` à sa place, dans `d` : strate, forme, barre de
/// titre, pixels de l'application, contour.
fn paint_window(
    canvas: &mut Canvas<'_>,
    res: &mut Resources<'_>,
    f: &Frame<'_, '_>,
    place: Placed,
    look: Look,
    d: Rect,
) {
    let Placed {
        rect,
        client,
        chrome,
    } = place;
    let palette = res.palette;
    let color = |t: Token| Color::from_argb(palette.get(t).argb());
    let scale = canvas.scale();
    let shape = PanRect::new(rect, WINDOW_PAN);
    canvas.set_clip(PanRect::plain(d));
    canvas.fill_strate(
        &shape,
        u32::try_from(STRATE).unwrap_or(0),
        color(Token::Strate),
    );
    // Barre de titre : la forme de la fenêtre, sur 36 px.
    let bar = Rect::from_ltrb(
        rect.x0(),
        rect.y0(),
        rect.x1(),
        rect.y0().saturating_add(TITLE_BAR),
    );
    // Pixels de l'application. Un tampon d'une autre échelle (elle vient de
    // changer) attend que l'application l'ait refait.
    let have = if f.buffer.scale() == scale {
        Rect::from_origin_size(client.origin(), f.buffer.logical_size())
            .intersect(&client)
            .intersect(&d)
    } else {
        Rect::EMPTY
    };
    // Chaque pixel une fois : la barre, puis ce que l'application ne couvre pas.
    let [_, _, _, body] = d.without(&bar);
    let bar_d = bar.intersect(&d);
    if !bar_d.is_empty() {
        canvas.set_clip(PanRect::plain(bar_d));
        canvas.fill_pan(&shape, color(Token::Systeme));
    }
    let body = if bar_d.is_empty() { d } else { body };
    for part in body.without(&have) {
        if part.intersects(&rect) {
            canvas.set_clip(PanRect::plain(part));
            canvas.fill_pan(&shape, color(Token::Surface));
        }
    }
    // Rognés aux pans de la fenêtre.
    if !have.is_empty() {
        canvas.set_clip(shape);
        let part = have.translate(client.x0().saturating_neg(), client.y0().saturating_neg());
        canvas.blit(
            &f.buffer.pixels(),
            scale.rect(&part),
            scale.point(have.origin()),
        );
    }
    render_ui(&f.ui, canvas, bar, d, res, None);
    canvas.set_clip(PanRect::plain(d));
    if chrome.is_some_and(|c| c.fixed) {
        // Surface du système : cadre de 2 px, signé par le compositeur
        // (charte, principe 3).
        let frame = system_palette(look.scheme, look.theme).cadre_systeme;
        canvas.stroke_pan(&shape, 2, Color::from_argb(frame.argb()));
    } else {
        canvas.stroke_pan(&shape, 1, color(Token::BordureForte));
    }
    // Arête de la fenêtre active : 2 px `encre` en haut.
    if chrome.is_some_and(|c| c.active && !c.fixed) {
        let edge = Rect::from_ltrb(rect.x0(), rect.y0(), rect.x1(), rect.y0().saturating_add(2))
            .intersect(&d);
        if !edge.is_empty() {
            canvas.set_clip(PanRect::plain(edge));
            canvas.fill_pan(&shape, color(Token::Encre));
        }
    }
}

/// Le curseur : une flèche pleine `surface` cernée de `texte`, pour se
/// lire sur tous les fonds des deux thèmes. `X` : le cerne ; `.` : le
/// plein. La pointe est le coin haut gauche.
const CURSOR: [&str; 19] = [
    "X",
    "XX",
    "X.X",
    "X..X",
    "X...X",
    "X....X",
    "X.....X",
    "X......X",
    "X.......X",
    "X........X",
    "X.........X",
    "X......XXXXX",
    "X...X..X",
    "X..XX..X",
    "X.X  X..X",
    "XX   X..X",
    "X     X..X",
    "      X..X",
    "       XX",
];

/// Ce que couvre le curseur dont la pointe est en `at`.
fn cursor_rect(at: Point) -> Rect {
    Rect::from_ltrb(at.x, at.y, at.x.saturating_add(12), at.y.saturating_add(19))
}

/// Dessine dans `canvas` la part de l'interface `ui`, posée en `place` sur
/// l'écran, qui tombe dans `d` ; ses images fixes viennent de `images`.
fn render_ui(
    ui: &Ui<'_, '_>,
    canvas: &mut Canvas<'_>,
    place: Rect,
    d: Rect,
    res: &mut Resources<'_>,
    images: Option<&mut dyn Images>,
) {
    let part = place.intersect(&d);
    if part.is_empty() {
        return;
    }
    let (dx, dy) = (place.x0().saturating_neg(), place.y0().saturating_neg());
    let mut region = Region::new();
    region.add(part.translate(dx, dy));
    // Un texte introuvable serait un défaut du bureau lui-même : les tests
    // comparent le rendu suivi au rendu entier.
    let origin = Point::new(dx, dy);
    let _ = match images {
        Some(images) => ui.render_with(canvas, origin, &region, res, images),
        None => ui.render(canvas, origin, &region, res),
    };
}

/// Fond du bureau dans `d` : aplat `bureau` et anneaux d'une cassure
/// conchoïdale en `motif`, traits de 2 unités sans anticrénelage, centrés
/// près du coin bas côté fin. À l'échelle, les anneaux sont tracés au
/// pixel, rayons et traits multipliés : des cercles plus fins, pas des
/// cercles agrandis.
fn wallpaper(canvas: &mut Canvas<'_>, screen: Size, dir: Dir, d: Rect, palette: &AppPalette) {
    let color = |t: Token| Color::from_argb(palette.get(t).argb());
    canvas.set_clip(PanRect::plain(d));
    canvas.fill_rect(d, color(Token::Bureau));
    let ink = color(Token::Motif);
    let scale = canvas.scale();
    let k = i32::from(scale.factor());
    // En pixels à partir d'ici ; le rognage posé reste.
    canvas.set_scale(Scale::ONE);
    let d = scale.rect(&d);
    let (w, h) = (
        px(scale.length(screen.width)),
        px(scale.length(screen.height)),
    );
    for (ox, oy, radius) in RINGS {
        let from_end = RINGS_CENTER.0.saturating_sub(ox).saturating_mul(k);
        let cx = match dir {
            Dir::Ltr => w.saturating_sub(from_end),
            Dir::Rtl => from_end,
        };
        let cy = h
            .saturating_sub(RINGS_CENTER.1.saturating_mul(k))
            .saturating_add(oy.saturating_mul(k));
        let (outer, inner) = (
            radius.saturating_add(1).saturating_mul(k),
            radius.saturating_sub(1).saturating_mul(k),
        );
        let rows = d.y0().max(cy.saturating_sub(outer))..d.y1().min(cy.saturating_add(outer));
        for y in rows {
            let dy = i64::from(y.saturating_sub(cy));
            // Demi-corde du disque de rayon `r` à cette rangée.
            let half = |r: i32| -> Option<i32> {
                let left = i64::from(r)
                    .saturating_mul(i64::from(r))
                    .saturating_sub(dy.saturating_mul(dy));
                u64::try_from(left)
                    .ok()
                    .and_then(|v| i32::try_from(v.isqrt()).ok())
            };
            let Some(a) = half(outer) else { continue };
            let row = |x0: i32, x1: i32| Rect::from_ltrb(x0, y, x1, y.saturating_add(1));
            match half(inner) {
                // La rangée traverse le trou : deux arcs.
                Some(b) => {
                    canvas.fill_rect(row(cx.saturating_sub(a), cx.saturating_sub(b)), ink);
                    canvas.fill_rect(row(cx.saturating_add(b), cx.saturating_add(a)), ink);
                }
                None => canvas.fill_rect(row(cx.saturating_sub(a), cx.saturating_add(a)), ink),
            }
        }
    }
    canvas.set_scale(scale);
}

#[cfg(test)]
#[path = "paint_tests.rs"]
mod paint_tests;
