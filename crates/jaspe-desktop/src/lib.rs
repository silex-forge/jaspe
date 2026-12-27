//! Compositeur du bureau de Jaspe, en bibliothèque testable sur l'hôte.
//!
//! - [`Stack`] : la pile des fenêtres — rectangles, ordre d'empilement,
//!   ordre d'usage récent, focus, cascade, déplacement et
//!   redimensionnement bornés, zones d'une fenêtre sous un point, région
//!   abîmée.
//! - [`Seat`] : le poste — il reçoit les entrées brutes du clavier et du
//!   pointeur ([`RawInput`]), manœuvre la pile (clic qui passe devant,
//!   barre de titre, bords, boutons) et décide de ce que reçoivent les
//!   applications, le panneau et la surface ouverte par-dessus le bureau
//!   ([`Event`]). Les raccourcis globaux (touche Silex, Alt-Tab) passent
//!   par l'automate [`jaspe_ui::GlobalKeys`] : ce qu'il avale n'est jamais
//!   livré à une application.
//!
//! Rien ici ne dépend d'un écran, d'un pilote ni d'une horloge : le
//! compositeur de Silex nourrit le poste et dessine ce qu'il décide.
//!
//! `no_std` + `alloc`, sans `unsafe`, arithmétique vérifiée.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

extern crate alloc;

mod accel;
mod chrome;
mod desktop;
mod exit;
mod held;
mod input;
mod remote;
mod scene;
mod seat;
mod session;
mod stack;

pub use chrome::{MAX_TITLE_BYTES, PANEL_BUTTON, PanelApp, PanelPower, PanelText, TitleBar};
pub use desktop::{
    Desktop, DesktopError, DesktopEvent, DesktopTexts, Exposure, KeyboardTexts, Look, MAX_SCALE,
    MIN_SCREEN, RenderStats, SCALE_STEP, SPARE_BYTES, Screen, WindowSpec, fit_scale, scale_for,
};
pub use input::{
    Device, DeviceEvent, Devices, Inputs, Layout, Mouse, REPEAT_DELAY_MS, REPEAT_INTERVAL_MS,
    WHEEL_LINE, WHEEL_NOTCH,
};
pub use jaspe_geom::Scale;
pub use jaspe_gpu::{CURSOR_SIDE, engine};
pub use remote::RemoteClient;
pub use scene::{Layer, LayerId};
pub use seat::{
    Chrome, ClientEvent, Event, KEY_STEP, KeyEvent, MAX_EVENTS, Mode, PANEL, RawInput, Seat,
};
pub use session::{
    Client, ClientRequest, EngineFault, EngineNews, EngineState, HEARTBEAT_MS, Held, Launched,
    MAX_CARD, Platform, Preference, Request, Session, Setup, Shell, Time,
};
pub use stack::{
    CASCADE, CORNER, FRAME_BUTTON, FrameButton, GRIP, Grip, KEEP, MAX_SIDE, MAX_WINDOWS, MIN_SIZE,
    STRATE, SYSTEM_WINDOWS, Stack, TITLE_BAR, WINDOW_PAN, WindowId, Zone,
};
