//! Protocole d'affichage de Jaspe (`docs/protocole-affichage.md`).
//!
//! Une application est un processus isolé : elle dessine dans une surface
//! qu'elle a créée en mémoire partagée, et le compositeur — qui n'en a
//! qu'une vue en lecture seule — la copie dans le tampon de sa fenêtre à
//! chaque [`Request::Commit`]. Les événements de la fenêtre lui reviennent
//! un par un, par [`Request::NextEvent`].
//!
//! Tout passe par des messages de quatre mots de 64 bits, plus au plus
//! une poignée de mémoire : ce que porte un appel synchrone de Basalte.
//! La crate ne dépend d'aucun noyau : l'application réalise [`Transport`],
//! le compositeur [`Port`], et l'essai de l'hôte les relie par un faux.
//!
//! - [`message`] : le codage des demandes, des réponses et des événements ;
//! - [`client`] : le côté de l'application ([`Remote`] fait tourner une
//!   [`App`]) ;
//! - [`server`] : le côté du compositeur ([`Window`], une par fenêtre).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod client;
pub mod message;
pub mod server;

pub use client::{App, Lost, Remote, SharedWrite, Step, Transport, WireError};
pub use message::{Config, Event, MAX_SIDE, Request, Status, VERSION, Words};
pub use server::{MAX_QUEUE, Port, SharedRead, Window};
