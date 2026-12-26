//! Une application d'un autre processus comme cliente du bureau.
//!
//! [`RemoteClient`] tient le côté compositeur du protocole d'affichage
//! (`jaspe-wire`, `docs/protocole-affichage.md`) : il met en file pour
//! l'application ce que le bureau livre à sa fenêtre, et recopie dans le
//! tampon de la fenêtre les zones qu'elle a validées. La plateforme ne
//! fournit que le [`Port`] : de quoi recevoir un appel avec sa mémoire
//! partagée en lecture seule, y répondre, et réveiller l'application.

use jaspe_geom::Rect;
use jaspe_raster::Surface;
use jaspe_wire::{Config, Event, Port, Window};

use crate::desktop::{Exposure, Look};
use crate::seat::ClientEvent;
use crate::session::{Client, ClientRequest};

/// Cliente du bureau pour une application jointe par un [`Port`].
///
/// - La fenêtre est configurée au premier événement (toujours
///   [`ClientEvent::Resized`]) et à chaque changement de taille, d'échelle,
///   de thème, de schéma ou de sens : l'application refait sa surface.
/// - Tant qu'elle n'a rien validé, la fenêtre montre le fond que le
///   bureau y a mis.
/// - **Fermeture.** La demande est transmise ; la fenêtre reste jusqu'à ce
///   que l'application s'en aille ([`jaspe_wire::Request::Bye`]). Une
///   application qui ne répond pas ne retient pas sa fenêtre : la seconde
///   demande la ferme.
pub struct RemoteClient<P: Port> {
    /// Le port, tant que la fenêtre n'est pas configurée.
    port: Option<P>,
    window: Option<Window<P>>,
    config: Option<Config>,
    /// Demandes de fermeture restées sans réponse.
    asked: u8,
    /// La fermeture a été demandée au bureau.
    leaving: bool,
}

impl<P: Port> core::fmt::Debug for RemoteClient<P> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("RemoteClient")
            .field("config", &self.config)
            .field("asked", &self.asked)
            .finish_non_exhaustive()
    }
}

impl<P: Port> RemoteClient<P> {
    /// Cliente d'une application jointe par `port`.
    pub const fn new(port: P) -> Self {
        Self {
            port: Some(port),
            window: None,
            config: None,
            asked: 0,
            leaving: false,
        }
    }

    /// Entrées perdues faute de place dans la file de l'application.
    pub fn lost(&self) -> u32 {
        self.window.as_ref().map_or(0, Window::lost)
    }

    /// Tient la fenêtre à la configuration du tampon et de l'allure.
    fn sync(&mut self, buffer: &Surface, look: Look) -> Option<&mut Window<P>> {
        let config = Config {
            size: buffer.logical_size(),
            scale: buffer.scale(),
            scheme: look.scheme,
            theme: look.theme,
            dir: look.dir,
        };
        if self.window.is_none() {
            self.window = self.port.take().map(|port| Window::new(port, config));
        } else if self.config != Some(config)
            && let Some(window) = &mut self.window
        {
            window.configure(config);
        }
        self.config = Some(config);
        self.window.as_mut()
    }
}

impl<P: Port> Client for RemoteClient<P> {
    /// Un autre processus ne sait pas encore le dire : protégée.
    fn exposure(&self) -> Exposure {
        Exposure::Protected
    }

    fn event(&mut self, event: ClientEvent, buffer: &mut Surface, look: Look) -> Rect {
        if event == ClientEvent::CloseRequested {
            self.asked = self.asked.saturating_add(1);
        }
        let Some(window) = self.sync(buffer, look) else {
            return Rect::EMPTY;
        };
        match event {
            // La configuration suit le tampon : rien de plus à dire.
            ClientEvent::Resized(_) => {}
            ClientEvent::Input(input) => window.push(Event::Input(input)),
            ClientEvent::Focused => window.push(Event::Focused),
            ClientEvent::CloseRequested => window.push(Event::CloseRequested),
        }
        window.serve(buffer)
    }

    fn poll(&mut self, buffer: &mut Surface, look: Look) -> Rect {
        self.sync(buffer, look)
            .map_or(Rect::EMPTY, |window| window.serve(buffer))
    }

    fn request(&mut self) -> Option<ClientRequest> {
        let gone = self.window.as_ref().is_some_and(Window::closed);
        (gone && !core::mem::replace(&mut self.leaving, gone)).then_some(ClientRequest::Close)
    }

    fn may_close(&mut self) -> bool {
        // Partie, ou priée deux fois de partir sans avoir répondu : la
        // fenêtre peut se fermer.
        self.window.as_ref().is_none_or(Window::closed) || self.asked >= 2
    }
}
