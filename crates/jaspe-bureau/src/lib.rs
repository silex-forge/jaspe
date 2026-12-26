//! Le bureau de Silex, prêt à tourner comme processus.
//!
//! Cette crate assemble ce qu'il faut pour qu'un bureau s'affiche et
//! réponde : la session de `jaspe-desktop`, la police de l'interface,
//! l'atlas d'icônes, les logos pré-rendus et les premières applications
//! (dans le même processus tant que le protocole d'affichage n'existe
//! pas). Elle est `no_std` + `alloc`, sans `unsafe` et sans dépendance
//! tierce ; elle se construit pour `x86_64-unknown-none`.
//!
//! Un processus de Silex n'a plus qu'à fournir un [`Platform`] — la file
//! d'événements de ses pilotes d'entrée, son écran, son attente — puis à
//! appeler [`run`] :
//!
//! ```ignore
//! let mut pilotes = MesPilotes::new(/* capacités du manifeste */);
//! let taille = pilotes.screen().size();
//! jaspe_bureau::run(&mut pilotes, Setup {
//!     screen: taille,
//!     look: Look::default(),
//!     layout: Layout::Fr,
//!     autostart: &[jaspe_bureau::ABOUT],
//! })
//! ```
//!
//! L'interface exacte attendue des pilotes est décrite dans
//! `docs/interface-bureau.md`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

extern crate alloc;

mod apps;
mod explorer;
pub mod fake;
mod files;
mod guide;
mod help;
mod inventory;
mod keys;
mod lock;
mod monitor;
mod notes;
mod ops;
mod power;
mod prefs;
mod settings;
pub mod terminal;
mod unlock;
mod vault;

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use jaspe_geom::{Point, Rect, Size};
use jaspe_icons::{Atlas, IconId, IconSize, draw_planes};
use jaspe_raster::{Canvas, Color};
use jaspe_text::Font;
use jaspe_theme::AppPalette;
use jaspe_ui::Fonts;

pub use jaspe_desktop::{
    DesktopError, DesktopTexts, Device, DeviceEvent, Held, Layout, Look, MAX_SCALE, Platform,
    Preference, Request, Scale, Screen, Session, Setup, Time, fit_scale, scale_for,
};
pub use jaspe_reglages::{Keeping, Settings};
pub use jaspe_reseau::Network;

/// Rang de « Notes » dans le lanceur, pour [`Setup::autostart`] et
/// [`Session::launch`].
pub const NOTES: usize = apps::NOTES;
/// Rang de « À propos de Silex » dans le lanceur.
pub const ABOUT: usize = apps::ABOUT;
/// Rang de « Fichiers » dans le lanceur.
pub const FILES: usize = apps::FILES;
/// Rang de « Matériel » dans le lanceur.
pub const HARDWARE: usize = apps::HARDWARE;
/// Rang de « Réglages » dans le lanceur.
pub const SETTINGS: usize = apps::SETTINGS;
/// Rang de « Terminal » dans le lanceur.
pub const TERMINAL: usize = apps::TERMINAL;
/// Rang de « Moniteur » dans le lanceur.
pub const MONITOR: usize = apps::MONITOR;
/// Rang du dialogue de déverrouillage (hors du lanceur).
pub const UNLOCK: usize = apps::UNLOCK;

pub use apps::{OpenJournal, OpenMetrics, Services, SpawnProgram};
pub use files::{
    FileKind, Files, FilesError, MAX_ENTRIES, MAX_PATH, MAX_PREVIEW, Meta, join, split, valid_name,
    valid_path,
};
pub use inventory::{Inventory, MAX_LINES, MAX_TEXT, Section};
pub use keys::{KeyState, Keys, KeysCall, KeysError, KeysReply, Outcome, Started};
pub use monitor::{
    MAX_CORES, MAX_PROCESSES, MetricsSource, ProcessSample, Sample, SimulatedMetrics,
};

/// Police de l'interface (Atkinson Hyperlegible Next, graisses 400 et 600).
pub(crate) static FONT: &[u8] =
    include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");

/// Logo pré-rendu d'une pierre : poids par plan et couleur de chaque plan.
struct Logo {
    name: &'static str,
    side: u32,
    planes: &'static [u8],
    colors: &'static [u32],
}

include!(concat!(env!("OUT_DIR"), "/logos.rs"));

/// Dessin des icônes pré-rendues : le logo d'une pierre à 24, 32 ou 64
/// unités, rendu d'avance à chaque échelle du bureau (`build.rs`) et posé
/// au pixel ; rien pour une autre icône (l'atlas s'en charge).
fn draw_logo(
    canvas: &mut Canvas<'_>,
    icon: IconId,
    size: IconSize,
    origin: Point,
    _line: Option<Color>,
    _palette: &AppPalette,
) {
    let scale = canvas.scale();
    let side = scale.length(size.px());
    // Hors du rognage, un logo n'est pas teint pour rien.
    let at = scale.point(origin);
    let area = Rect::from_origin_size(at, Size::new(side, side));
    if !area.intersects(&canvas.clip().rect) {
        return;
    }
    if let Some(logo) = LOGOS
        .iter()
        .find(|l| IconId::of(l.name) == icon && l.side == side)
    {
        let colors: Vec<Color> = logo.colors.iter().map(|c| Color::from_argb(*c)).collect();
        draw_planes(canvas, at, logo.side, logo.planes, &colors);
    }
}

/// Erreur du bureau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BureauError {
    /// La police embarquée est illisible (binaire abîmé).
    Font,
    /// L'atlas d'icônes embarqué est illisible (binaire abîmé).
    Icons,
    /// Refus du bureau.
    Desktop(DesktopError),
}

impl From<DesktopError> for BureauError {
    fn from(e: DesktopError) -> Self {
        Self::Desktop(e)
    }
}

impl core::fmt::Display for BureauError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Font => f.write_str("police embarquée illisible"),
            Self::Icons => f.write_str("atlas d'icônes embarqué illisible"),
            Self::Desktop(e) => write!(f, "{e}"),
        }
    }
}

/// Ce que le bureau garde pour toute sa vie : polices et atlas.
#[derive(Clone)]
pub(crate) struct Assets {
    pub fonts: Fonts<'static, 'static>,
    pub atlas: Atlas<'static>,
}

/// La session du bureau, prête : lanceur sur les premières applications,
/// logo de Jaspe sur le panneau, pointeur au milieu de l'écran.
///
/// Les polices vivent autant que le processus : chaque appel en garde un
/// jeu (quelques centaines d'octets) pour toujours. Un bureau n'en fait
/// qu'un.
///
/// # Errors
/// [`BureauError::Font`] et [`BureauError::Icons`] si le binaire est
/// abîmé ; [`BureauError::Desktop`] si l'écran dépasse ce qu'un canevas
/// porte.
pub fn session(setup: Setup) -> Result<Session<'static, 'static>, BureauError> {
    session_with(setup, Services::default())
}

/// [`session`], avec les services de la plateforme derrière les
/// applications : le système de fichiers de « Fichiers », l'inventaire de
/// « Matériel », le magasin de réglages que le bureau suit et que
/// « Réglages » écrit.
///
/// # Errors
/// Celles de [`session`].
pub fn session_with(
    setup: Setup,
    services: Services,
) -> Result<Session<'static, 'static>, BureauError> {
    let has_keys = services.keys.is_some();
    let font = Font::parse(FONT).map_err(|_| BureauError::Font)?;
    let regular: &'static [Font<'static>] = Box::leak(vec![font.with_weight(400)].into());
    let strong: &'static [Font<'static>] = Box::leak(vec![font.with_weight(600)].into());
    let assets = Assets {
        fonts: Fonts { regular, strong },
        atlas: Atlas::parse(jaspe_iconpark::ATLAS).map_err(|_| BureauError::Icons)?,
    };
    let mut session = Session::new(
        assets.fonts,
        assets.atlas.clone(),
        setup,
        Box::new(apps::Catalog::new(&assets.atlas)),
        Box::new(apps::BuiltIn::new(assets, services, &setup)),
        &DesktopTexts::FR,
    )?;
    session.desktop_mut().set_icon_draw(draw_logo);
    // Le bureau est là : le dialogue s'ouvre devant, si le volume attend
    // une phrase. Ce qui dépend du dossier personnel attend, lui, sans
    // erreur fatale.
    if has_keys {
        session.launch(UNLOCK)?;
    }
    Ok(session)
}

/// Le bureau : ne rend la main que si les pilotes s'arrêtent
/// ([`Platform::wait`] rend `false`) ou sur une erreur.
///
/// # Errors
/// Celles de [`session`] ; [`BureauError::Desktop`] si une interface du
/// bureau épuise son budget.
pub fn run(platform: &mut dyn Platform, setup: Setup) -> Result<(), BureauError> {
    run_with(platform, setup, Services::default())
}

/// [`run`], avec les services de la plateforme ([`session_with`]).
///
/// # Errors
/// Celles de [`run`].
pub fn run_with(
    platform: &mut dyn Platform,
    setup: Setup,
    services: Services,
) -> Result<(), BureauError> {
    let mut session = session_with(setup, services)?;
    session.run(platform)?;
    Ok(())
}
