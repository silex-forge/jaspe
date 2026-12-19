//! Le réseau vu par l'interface : le faux réseau (un réseau protégé, un
//! ouvert, un qu'on ne sait pas joindre), le protocole aller et retour,
//! le client sur un lien, et ce qu'il advient de la phrase secrète.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use jaspe_reseau::fake::{HOME, HOME_SECRET, OPEN, SimNetwork, UNSUPPORTED};
use jaspe_reseau::wire::{self, MAX_MESSAGE, Request};
use jaspe_reseau::{
    Address, Client, Error, Failure, Link, LinkError, Network, Phase, Prompt, Security, Visible,
    serve,
};

fn visible(net: &mut dyn Network) -> Vec<Visible> {
    let mut out = Vec::new();
    net.networks(&mut out).unwrap();
    out
}

/// Le faux réseau montre trois réseaux, du plus fort au plus faible.
#[test]
fn the_fake_shows_a_protected_an_open_and_an_unsupported_network() {
    let mut net = SimNetwork::new();
    net.scan().unwrap();
    let seen = visible(&mut net);
    let names: Vec<&str> = seen.iter().map(|v| v.ssid.as_str()).collect();
    assert_eq!(names, [HOME, OPEN, UNSUPPORTED]);
    assert_eq!(seen[0].security, Security::Wpa2Personal);
    assert_eq!(seen[1].security, Security::Open);
    assert!(!seen[2].security.is_supported());
    assert!(seen.windows(2).all(|w| w[0].signal_dbm >= w[1].signal_dbm));
    let status = net.status().unwrap();
    assert_eq!(status.phase, Phase::Disconnected);
    assert!(status.wifi);
}

/// Un réseau protégé sans phrase connue la demande ; une phrase fausse
/// est refusée et redemandée ; la bonne connecte, avec une adresse.
#[test]
fn a_protected_network_asks_refuses_a_wrong_passphrase_then_connects() {
    let mut net = SimNetwork::new();
    net.connect(HOME).unwrap();
    let s = net.status().unwrap();
    assert_eq!(s.phase, Phase::AwaitingPassphrase);
    assert_eq!(s.prompt, Some(Prompt::Missing));
    assert_eq!(s.ssid.as_deref(), Some(HOME));

    net.passphrase(HOME, b"pas-la-bonne", false).unwrap();
    let s = net.status().unwrap();
    assert_eq!(s.phase, Phase::AwaitingPassphrase);
    assert_eq!(s.prompt, Some(Prompt::Rejected));
    assert_eq!(s.failure, Some(Failure::Authentication));

    assert_eq!(
        net.passphrase(HOME, b"court", false),
        Err(Error::BadPassphrase)
    );

    net.passphrase(HOME, HOME_SECRET, true).unwrap();
    assert_eq!(net.status().unwrap().phase, Phase::Connecting);
    let s = net.status().unwrap();
    assert_eq!(s.phase, Phase::Connected);
    assert_eq!(s.address, Some(Address::new([192, 168, 1, 42], 24)));
    assert_eq!(s.address.unwrap().to_string(), "192.168.1.42/24");
    assert!(visible(&mut net)[0].known);
}

/// Un réseau retenu se rejoint sans phrase ; oublié, elle est redemandée.
#[test]
fn a_remembered_network_joins_without_asking_until_forgotten() {
    let mut net = SimNetwork::new();
    net.connect(HOME).unwrap();
    net.passphrase(HOME, HOME_SECRET, true).unwrap();
    net.disconnect().unwrap();
    assert_eq!(net.status().unwrap().phase, Phase::Disconnected);
    net.connect(HOME).unwrap();
    assert_eq!(net.status().unwrap().phase, Phase::Connecting);
    net.forget(HOME).unwrap();
    assert_eq!(net.status().unwrap().phase, Phase::Disconnected);
    assert!(!visible(&mut net)[0].known);
    net.connect(HOME).unwrap();
    assert_eq!(net.status().unwrap().phase, Phase::AwaitingPassphrase);
}

/// Un réseau ouvert se rejoint tout de suite ; un réseau inconnu ou
/// qu'on ne sait pas joindre est refusé, sans changer l'état.
#[test]
fn open_unknown_and_unsupported_networks() {
    let mut net = SimNetwork::new();
    assert_eq!(net.connect("Nulle part"), Err(Error::Unknown));
    assert_eq!(net.connect(UNSUPPORTED), Err(Error::Refused));
    assert_eq!(net.status().unwrap().phase, Phase::Disconnected);
    assert_eq!(
        net.passphrase(HOME, HOME_SECRET, false),
        Err(Error::Refused)
    );
    net.connect(OPEN).unwrap();
    net.status().unwrap();
    let s = net.status().unwrap();
    assert_eq!((s.phase, s.ssid.as_deref()), (Phase::Connected, Some(OPEN)));
}

/// Chaque demande fait l'aller-retour en octets, dans un message.
#[test]
fn requests_round_trip_and_fit_a_message() {
    let long = "x".repeat(wire::MAX_SSID);
    let secret = [b'k'; jaspe_reseau::MAX_PASSPHRASE];
    let all = [
        Request::Status,
        Request::Networks { from: 7 },
        Request::Scan,
        Request::Connect(&long),
        Request::Passphrase {
            ssid: &long,
            secret: &secret,
            remember: true,
        },
        Request::Disconnect,
        Request::Forget(HOME),
    ];
    for request in all {
        let mut bytes = Vec::new();
        request.encode(&mut bytes).unwrap();
        assert!(bytes.len() <= MAX_MESSAGE);
        assert_eq!(Request::decode(&bytes), Some(request));
    }
    let too_long = "x".repeat(wire::MAX_SSID + 1);
    assert!(Request::Connect(&too_long).encode(&mut Vec::new()).is_err());
}

/// La forme de débogage d'une demande ne montre jamais la phrase.
#[test]
fn a_request_never_shows_its_passphrase() {
    let shown = format!(
        "{:?}",
        Request::Passphrase {
            ssid: HOME,
            secret: HOME_SECRET,
            remember: false,
        }
    );
    let secret = core::str::from_utf8(HOME_SECRET).unwrap();
    assert!(!shown.contains(secret), "{shown}");
    assert!(shown.contains(HOME));
}

/// Le service de l'autre côté d'un lien : `serve` sur le faux réseau.
struct Loopback {
    net: SimNetwork,
    /// Toutes les demandes vues, pour vérifier ce qui reste en mémoire.
    calls: usize,
    cut: bool,
}

impl Link for Loopback {
    fn call(&mut self, request: &[u8], reply: &mut Vec<u8>) -> Result<(), LinkError> {
        if self.cut {
            return Err(LinkError);
        }
        self.calls += 1;
        serve(&mut self.net, request, reply);
        Ok(())
    }
}

/// Par le client et le protocole, tout se passe comme en direct ; plus de
/// réseaux qu'un message n'en tient arrivent en plusieurs réponses.
#[test]
fn the_client_over_the_wire_behaves_like_the_service() {
    let mut net = SimNetwork::new();
    for i in 0..20 {
        net.add(
            &format!("Réseau numéro {i:02} de l'immeuble"),
            -90,
            Security::Wpa2Personal,
        );
    }
    let mut client = Client::new(Loopback {
        net,
        calls: 0,
        cut: false,
    });
    let seen = visible(&mut client);
    assert_eq!(seen.len(), 23);
    assert_eq!(seen[0].ssid, HOME);
    client.connect(HOME).unwrap();
    client.passphrase(HOME, b"pas-la-bonne", false).unwrap();
    assert_eq!(client.status().unwrap().prompt, Some(Prompt::Rejected));
    client.passphrase(HOME, HOME_SECRET, false).unwrap();
    client.status().unwrap();
    let s = client.status().unwrap();
    assert_eq!(s.phase, Phase::Connected);
    assert_eq!(s.address, Some(Address::new([192, 168, 1, 42], 24)));
    assert_eq!(client.forget("Nulle part"), Err(Error::Unknown));
    client.disconnect().unwrap();
    assert_eq!(client.status().unwrap().phase, Phase::Disconnected);
    assert!(client.link().calls > 10);
    client.link_mut().cut = true;
    assert_eq!(client.status(), Err(Error::Unavailable));
}

/// Après l'envoi, le client ne garde pas la phrase dans son tampon.
#[test]
fn the_client_wipes_the_passphrase_after_sending_it() {
    let mut client = Client::new(Loopback {
        net: SimNetwork::new(),
        calls: 0,
        cut: false,
    });
    client.connect(HOME).unwrap();
    client.passphrase(HOME, HOME_SECRET, false).unwrap();
    let kept = client.buffer();
    assert!(
        !kept.windows(HOME_SECRET.len()).any(|w| w == HOME_SECRET),
        "phrase restée dans le tampon du client"
    );
}

/// Des octets quelconques reçoivent une réponse « mal formée », jamais
/// une panique ; un service en reçoit autant qu'on veut.
#[test]
fn hostile_requests_are_answered_without_panic() {
    let mut net = SimNetwork::new();
    let mut reply = Vec::new();
    let mut seed = 0x9E37_79B9_u32;
    let rounds = if cfg!(miri) { 60 } else { 5000 };
    for _ in 0..rounds {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let len = usize::try_from(seed % 300).unwrap();
        let bytes: Vec<u8> = (0..u32::try_from(len).unwrap())
            .map(|i| seed.rotate_left(i).to_le_bytes()[0])
            .collect();
        serve(&mut net, &bytes, &mut reply);
        assert!(!reply.is_empty() && reply.len() <= MAX_MESSAGE);
    }
    serve(&mut net, &[], &mut reply);
    assert_eq!(reply, [wire::MALFORMED]);
}
