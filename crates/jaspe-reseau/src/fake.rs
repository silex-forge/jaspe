//! Un faux réseau pour les essais et l'hôte : un réseau protégé
//! ([`HOME`], WPA2, phrase [`HOME_SECRET`]), un réseau ouvert ([`OPEN`])
//! et un réseau qu'on ne sait pas joindre ([`UNSUPPORTED`], WPA3). Une
//! connexion passe par [`Phase::Connecting`] le temps d'une lecture de
//! l'état, puis [`Phase::Connected`] avec l'adresse 192.168.1.42/24.
//! Une phrase fausse est refusée et redemandée.

use alloc::string::String;
use alloc::vec::Vec;

use crate::{
    Address, Error, Failure, MAX_VISIBLE, Network, Phase, Prompt, Security, Status, Visible,
    passphrase_is_valid, wipe,
};

/// Le réseau protégé.
pub const HOME: &str = "Maison";
/// Sa phrase secrète.
pub const HOME_SECRET: &[u8] = b"pierre-de-silex";
/// Le réseau ouvert.
pub const OPEN: &str = "Café du coin";
/// Le réseau en WPA3, pas encore pris en charge.
pub const UNSUPPORTED: &str = "Voisins";

/// L'adresse donnée une fois connecté.
const ADDRESS: Address = Address::new([192, 168, 1, 42], 24);

struct Entry {
    visible: Visible,
    /// La phrase attendue (réseaux protégés).
    secret: Vec<u8>,
    /// La phrase gardée.
    kept: Vec<u8>,
}

/// Le faux réseau.
pub struct SimNetwork {
    entries: Vec<Entry>,
    phase: Phase,
    target: Option<usize>,
    prompt: Option<Prompt>,
    failure: Option<Failure>,
    /// Balayages demandés.
    pub scans: u32,
}

impl Default for SimNetwork {
    fn default() -> Self {
        Self::new()
    }
}

impl SimNetwork {
    /// Les trois réseaux, déconnecté.
    #[must_use]
    pub fn new() -> Self {
        let mut net = Self {
            entries: Vec::new(),
            phase: Phase::Disconnected,
            target: None,
            prompt: None,
            failure: None,
            scans: 0,
        };
        net.add(HOME, -48, Security::Wpa2Personal);
        if let Some(e) = net.entries.last_mut() {
            e.secret.extend_from_slice(HOME_SECRET);
        }
        net.add(OPEN, -67, Security::Open);
        net.add(UNSUPPORTED, -81, Security::Wpa3Personal);
        net
    }

    /// Ajoute un réseau visible, rangé par force du signal (un réseau
    /// protégé ajouté ainsi n'accepte aucune phrase).
    pub fn add(&mut self, ssid: &str, signal_dbm: i8, security: Security) {
        let at = self
            .entries
            .iter()
            .position(|e| e.visible.signal_dbm < signal_dbm)
            .unwrap_or(self.entries.len());
        if let Some(t) = self.target.as_mut()
            && *t >= at
        {
            *t = t.saturating_add(1);
        }
        self.entries.insert(
            at,
            Entry {
                visible: Visible {
                    ssid: String::from(ssid),
                    signal_dbm,
                    security,
                    known: false,
                },
                secret: Vec::new(),
                kept: Vec::new(),
            },
        );
    }

    fn find(&self, ssid: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.visible.ssid == ssid)
    }
}

impl Drop for SimNetwork {
    fn drop(&mut self) {
        for e in &mut self.entries {
            wipe(&mut e.secret);
            wipe(&mut e.kept);
        }
    }
}

impl Network for SimNetwork {
    fn status(&mut self) -> Result<Status, Error> {
        let status = Status {
            phase: self.phase,
            wifi: true,
            ssid: self
                .target
                .and_then(|t| self.entries.get(t))
                .map(|e| e.visible.ssid.clone()),
            address: (self.phase == Phase::Connected).then_some(ADDRESS),
            prompt: self.prompt,
            failure: self.failure,
        };
        // Une connexion en cours aboutit à la lecture suivante.
        if self.phase == Phase::Connecting {
            self.phase = Phase::Connected;
        }
        Ok(status)
    }

    fn networks(&mut self, out: &mut Vec<Visible>) -> Result<(), Error> {
        out.extend(
            self.entries
                .iter()
                .take(MAX_VISIBLE)
                .map(|e| e.visible.clone()),
        );
        Ok(())
    }

    fn scan(&mut self) -> Result<(), Error> {
        self.scans = self.scans.saturating_add(1);
        Ok(())
    }

    fn connect(&mut self, ssid: &str) -> Result<(), Error> {
        let i = self.find(ssid).ok_or(Error::Unknown)?;
        let e = self.entries.get(i).ok_or(Error::Unknown)?;
        if !e.visible.security.is_supported() {
            return Err(Error::Refused);
        }
        let needs = e.visible.security.needs_passphrase() && e.kept.is_empty();
        self.target = Some(i);
        self.failure = None;
        if needs {
            self.phase = Phase::AwaitingPassphrase;
            self.prompt = Some(Prompt::Missing);
        } else {
            self.phase = Phase::Connecting;
            self.prompt = None;
        }
        Ok(())
    }

    fn passphrase(&mut self, ssid: &str, secret: &[u8], remember: bool) -> Result<(), Error> {
        let awaited = self.phase == Phase::AwaitingPassphrase && self.target == self.find(ssid);
        if !awaited {
            return Err(Error::Refused);
        }
        if !passphrase_is_valid(secret) {
            return Err(Error::BadPassphrase);
        }
        let Some(e) = self.target.and_then(|t| self.entries.get_mut(t)) else {
            return Err(Error::Refused);
        };
        if !e.secret.is_empty() && e.secret == secret {
            if remember {
                wipe(&mut e.kept);
                e.kept.extend_from_slice(secret);
                e.visible.known = true;
            }
            self.phase = Phase::Connecting;
            self.prompt = None;
            self.failure = None;
        } else {
            // Refusée par le point d'accès : redemandée.
            self.prompt = Some(Prompt::Rejected);
            self.failure = Some(Failure::Authentication);
        }
        Ok(())
    }

    fn disconnect(&mut self) -> Result<(), Error> {
        self.phase = Phase::Disconnected;
        self.target = None;
        self.prompt = None;
        Ok(())
    }

    fn forget(&mut self, ssid: &str) -> Result<(), Error> {
        let i = self.find(ssid).ok_or(Error::Unknown)?;
        if let Some(e) = self.entries.get_mut(i) {
            wipe(&mut e.kept);
            e.visible.known = false;
        }
        if self.target == Some(i) {
            self.disconnect()?;
        }
        Ok(())
    }
}
