//! Le magasin de réglages de Silex, sans noyau.
//!
//! Sur le modèle de GSettings et dconf, en plus simple :
//!
//! - chaque clé est décrite par un [`Schema`] : type et bornes ([`Kind`]),
//!   valeur de départ ([`Initial`]), libellé traduisible ([`Label`]) et
//!   mots qui la font trouver ;
//! - le [`Store`] lit, écrit et valide ; une application ne lit et
//!   n'écrit que les clés de son schéma et celles qu'on lui accorde
//!   ([`Store::grant`]) ; ses abonnés apprennent chaque clé changée ;
//! - [`file`] écrit et relit le fichier, ligne par ligne, avec des bornes ;
//! - [`Service`] est la logique du service `reglagesd` : il répond au
//!   protocole de [`wire`] sous l'identité que le transport lui donne, et
//!   garde les réglages sur un disque ([`Backend`]) ou en mémoire
//!   seulement, ce qu'il dit ([`Keeping`]) ;
//! - [`Client`] en est le côté appelant, derrière le trait [`Settings`] ;
//! - [`silex`] porte les clés du bureau.
//!
//! `no_std` + `alloc`, sans `unsafe`, sans dépendance.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

extern crate alloc;

mod client;
pub mod file;
mod schema;
mod service;
pub mod silex;
mod store;
pub mod wire;

pub use client::{Client, Link, LinkError, Local, Settings};
pub use schema::{
    Choice, Initial, Invalid, KeyDef, Kind, Label, MAX_KEY, MAX_TEXT, Schema, SchemaError, Value,
    covers,
};
pub use service::{Backend, BackendError, Keeping, Service};
pub use store::{
    Access, Error, MAX_APP, MAX_GRANTS, MAX_SUBSCRIPTIONS, Store, contains_folded, fold, matches,
};
