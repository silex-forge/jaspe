//! Les graphes de Jaspe, des briques réutilisables dessinées sur le
//! processeur :
//!
//! - [`Ring`] : tampon circulaire borné pour l'historique d'une mesure ;
//! - [`nice_axis`], [`Axis`] et les formats français ([`bytes`], [`rate`],
//!   [`count`], [`percent`], [`span`]) : graduations rondes et valeurs
//!   lisibles ;
//! - [`TextPainter`] : le texte des graduations et des légendes, en police
//!   de l'interface et en chasse fixe ;
//! - [`Colors`] : les couleurs du thème, de l'accent et des séries ;
//! - les briques de [`draw`] : [`line`], [`area`], [`stacked_area`],
//!   [`bars`], [`gauge`] et [`gauge_segments`], [`meter`], [`sparkline`],
//!   [`series`] (courbe, dessous qui s'estompe, point final), les axes
//!   ([`y_axis`], [`x_axis`], et [`frame`] qui les règle ensemble),
//!   [`legend`], [`card`], [`pill`], [`arrow`] et [`trend`].
//!
//! Le tracé est anticrénelé par couverture exacte (`jaspe-raster`) et
//! entièrement opaque : aucune transparence, aucune animation (les effets
//! sont réservés au futur rendu par carte graphique). Les valeurs sont des
//! entiers de 64 bits ; une valeur démesurée est bornée à l'axe, jamais une
//! panique.

#![no_std]
#![forbid(unsafe_code)]
#![allow(
    clippy::too_many_arguments,
    reason = "les briques de dessin prennent le canevas, la zone, les valeurs et les couleurs : les grouper dans un type de plus ne ferait que déplacer les paramètres"
)]

extern crate alloc;

mod axes;
mod colors;
mod gauge;
mod parts;
mod plot;
mod ring;
mod scale;
mod series;
mod text;

pub use axes::{Axes, TICK_PX, frame, x_axis, y_axis, y_gutter};
pub use colors::{Colors, DATA, hue, mix};
pub use gauge::{gauge, gauge_segments};
pub use parts::{Trend, arrow, card, legend, legend_height, meter, meter_segments, pill, trend};
pub use plot::Plot;
pub use ring::Ring;
pub use scale::{Axis, Quantity, bytes, count, nice_axis, percent, rate, span};
pub use series::{
    Fill, Series, area, bars, cumulate, curve_hits, line, line_area, marker_room, series,
    sparkline, stacked_area,
};
pub use text::{Align, Face, TextPainter};
