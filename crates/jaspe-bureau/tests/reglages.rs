//! L'application « Réglages » : barre latérale, recherche, panneaux ; ce
//! qu'elle écrit au magasin, le bureau l'applique tout de suite.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Bench, pnm, setup_for};
use jaspe_bureau::{DeviceEvent, HARDWARE, Keeping, SETTINGS, Services, Settings, TERMINAL};
use jaspe_geom::Size;
use jaspe_reglages::silex::{
    CLOCK, DESKTOP, LEVEL, POINTER_SPEED, SCALE, SCHEMAS, SCHEME, SETTINGS_APP, TERMINAL_BLINK,
    TERMINAL_COLORS, TERMINAL_CURSOR, TERMINAL_SIZE, THEME,
};
use jaspe_reglages::{Access, Client, Local, Service, Store, Value};
use jaspe_testkit::assert_digest;
use jaspe_theme::{Scheme, Theme};

const SCREEN: Size = Size::new(1280, 720);
const TAB: u8 = 0x2B;
const ENTER: u8 = 0x28;
const SPACE: u8 = 0x2C;
const DOWN: u8 = 0x51;
const RIGHT: u8 = 0x4F;
const FIRST: u8 = 0x4A;
const H: u8 = 0x0B;
const SILEX: u8 = 0xE3;
const ESCAPE: u8 = 0x29;
const CTRL: u8 = 0xE0;
const F: u8 = 0x09;

/// Un `reglagesd` dans le processus de l'essai, et le client du bureau.
fn service(keeping: Option<Keeping>) -> (Rc<RefCell<Service>>, Rc<RefCell<dyn Settings>>) {
    let mut store = Store::new(&SCHEMAS).unwrap();
    store.grant(SETTINGS_APP, DESKTOP, Access::Write).unwrap();
    let backend: Option<Box<dyn jaspe_reglages::Backend>> = match keeping {
        Some(Keeping::Disk) => Some(Box::new(Disk)),
        _ => None,
    };
    let service = Rc::new(RefCell::new(Service::new(store, backend)));
    let client: Rc<RefCell<dyn Settings>> = Rc::new(RefCell::new(Client::new(Local::new(
        Rc::clone(&service),
        DESKTOP,
    ))));
    (service, client)
}

/// Un disque qui garde tout.
struct Disk;

impl jaspe_reglages::Backend for Disk {
    fn load(&mut self) -> Result<Option<Vec<u8>>, jaspe_reglages::BackendError> {
        Ok(None)
    }
    fn save(&mut self, _: &[u8]) -> Result<(), jaspe_reglages::BackendError> {
        Ok(())
    }
}

fn settings_session(theme: Theme, services: Services) -> jaspe_bureau::Session<'static, 'static> {
    let mut setup = setup_for(SCREEN, theme);
    setup.autostart = &[SETTINGS];
    let session = jaspe_bureau::session_with(setup, services).unwrap();
    assert_eq!(session.windows(), 1);
    session
}

fn about() -> Vec<(String, String)> {
    vec![
        (String::from("Silex"), String::from("0.29.0")),
        (String::from("Basalte"), String::from("0.11.0")),
    ]
}

/// La fenêtre, dans les deux thèmes : catégories à gauche, Apparence à
/// droite ; le magasin du disque ne fait rien dire de plus.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1280 × 720, comparé à des images ; sur l'hôte ; sous Miri, les essais de jaspe-reglages et de prefs.rs parcourent le magasin et son suivi"
)]
fn the_window_shows_its_categories_and_the_appearance_panel() {
    for (theme, suffix) in [(Theme::Dark, "sombre"), (Theme::Light, "clair")] {
        let (store, settings) = service(Some(Keeping::Disk));
        let id = match theme {
            Theme::Dark => "sombre",
            Theme::Light => "clair",
        };
        store.borrow_mut().handle(
            DESKTOP,
            &set(THEME, Value::Choice(id.into())),
            &mut Vec::new(),
        );
        let mut session = settings_session(
            theme,
            Services {
                settings: Some(settings),
                about: about(),
                ..Services::default()
            },
        );
        let mut bench = Bench::sized(SCREEN);
        session.run(&mut bench).unwrap();
        assert_eq!(session.desktop().look().theme, theme);
        assert_digest(
            &format!("reglages_apparence_{suffix}"),
            &pnm(&bench.display),
        );
    }
}

fn set(key: &str, value: Value) -> Vec<u8> {
    let mut bytes = Vec::new();
    jaspe_reglages::wire::Request::Set(key, value)
        .encode(&mut bytes)
        .unwrap();
    bytes
}

/// Au clavier seul : Entrée sur la catégorie mène au premier réglage, le
/// thème ; Espace le bascule, et le bureau entier passe au clair sans
/// redémarrer. Tab mène au schéma de couleurs : la flèche change l'accent.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, prefs.rs et tests/preferences.rs de jaspe-desktop parcourent le même chemin"
)]
fn theme_and_accent_change_from_the_keyboard_and_apply_at_once() {
    let (store, settings) = service(None);
    let mut session = settings_session(
        Theme::Dark,
        Services {
            settings: Some(Rc::clone(&settings)),
            ..Services::default()
        },
    );
    let mut bench = Bench::sized(SCREEN);
    session.run(&mut bench).unwrap();
    let dark = bench.display.data().to_vec();
    bench.tap(ENTER);
    bench.tap(SPACE);
    session.run(&mut bench).unwrap();
    assert_eq!(session.desktop().look().theme, Theme::Light);
    assert_eq!(
        settings.borrow_mut().get(THEME),
        Ok(Value::Choice("clair".into()))
    );
    assert_ne!(bench.display.data(), dark.as_slice());
    assert_digest("reglages_clair_au_clavier", &pnm(&bench.display));
    bench.tap(TAB);
    bench.tap(DOWN);
    session.run(&mut bench).unwrap();
    assert_eq!(session.desktop().look().scheme, Scheme::Ardoise);
    assert_eq!(
        store.borrow().store().get(DESKTOP, SCHEME),
        Ok(Value::Choice("ardoise".into()))
    );
}

/// La recherche trouve un réglage par un mot qui n'est pas son libellé ;
/// Entrée y mène, Espace le change : l'heure quitte le panneau. Échap
/// efface la recherche.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, les essais de jaspe-reglages parcourent la recherche"
)]
fn search_finds_a_setting_by_a_keyword_and_leads_to_it() {
    let (_store, settings) = service(None);
    let mut session = settings_session(
        Theme::Dark,
        Services {
            settings: Some(Rc::clone(&settings)),
            ..Services::default()
        },
    );
    let mut bench = Bench::sized(SCREEN);
    bench.time.day = Some(9 * 3600);
    session.run(&mut bench).unwrap();
    assert_eq!(session.clock(), Some((9, 0)));
    bench.chord(&[CTRL], F);
    bench.type_text("montre");
    session.run(&mut bench).unwrap();
    assert_digest("reglages_recherche_sombre", &pnm(&bench.display));
    bench.tap(ENTER);
    bench.tap(SPACE);
    session.run(&mut bench).unwrap();
    assert_eq!(settings.borrow_mut().get(CLOCK), Ok(Value::Bool(false)));
    assert_eq!(session.clock(), None, "l'heure a quitté le panneau");
    bench.chord(&[CTRL], F);
    bench.tap(ESCAPE);
    session.run(&mut bench).unwrap();
}

/// Sans `reglagesd`, l'application le dit : un magasin en mémoire, perdu
/// à l'arrêt. « À propos » sait la version de Jaspe et ouvre « Matériel ».
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1280 × 720, comparé à des images ; sur l'hôte"
)]
fn without_a_service_it_says_so_and_about_opens_the_hardware() {
    let mut session = settings_session(Theme::Dark, Services::default());
    let mut bench = Bench::sized(SCREEN);
    session.run(&mut bench).unwrap();
    assert_digest("reglages_en_memoire_sombre", &pnm(&bench.display));
    // Fin de la liste des catégories : « À propos », puis Entrée, et
    // Espace sur « Ouvrir Matériel ».
    bench.tap(0x4D);
    bench.tap(ENTER);
    bench.tap(SPACE);
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 2, "Matériel s'est ouvert");
    // Réglages est à instance unique.
    let w = session.launch(SETTINGS).unwrap();
    assert!(w.is_some());
    assert_eq!(session.windows(), 2);
    let _ = HARDWARE;
}

/// Affichage, au clavier : Début mène à « Réseau », la flèche à
/// Réglages seul, sur un écran de `screen` pixels.
fn on_screen(
    screen: Size,
) -> (
    Bench,
    jaspe_bureau::Session<'static, 'static>,
    Rc<RefCell<dyn Settings>>,
) {
    let (_store, settings) = service(None);
    let mut setup = setup_for(screen, Theme::Dark);
    setup.autostart = &[SETTINGS];
    let services = Services {
        settings: Some(Rc::clone(&settings)),
        ..Services::default()
    };
    let mut session = jaspe_bureau::session_with(setup, services).unwrap();
    let mut bench = Bench::sized(screen);
    session.run(&mut bench).unwrap();
    (bench, session, settings)
}

/// Chaque fenêtre est tout entière dans la zone des fenêtres.
fn all_inside(session: &jaspe_bureau::Session<'_, '_>) {
    let stack = session.desktop().seat().stack();
    for id in stack.order() {
        let r = stack.rect(*id).unwrap();
        assert!(stack.area().contains_rect(&r), "{r:?}");
    }
}

/// « Affichage », Entrée à l'échelle ; deux crans plus bas, 200 % : le
/// bureau entier passe à l'échelle 2 sans redémarrer. Entrée la garde ;
/// 300 %, sans réponse, repart au bout de dix secondes.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1920 × 1200 ; sur l'hôte ; sous Miri, tests/preferences.rs de jaspe-desktop applique l'échelle"
)]
fn the_scale_changes_from_the_display_panel() {
    let (mut bench, mut session, settings) = on_screen(Size::new(1920, 1200));
    let factor = |s: &jaspe_bureau::Session<'_, '_>| s.desktop().scale().factor();
    assert_eq!(factor(&session), 1);
    for key in [FIRST, DOWN, DOWN, ENTER, DOWN, DOWN] {
        bench.tap(key);
    }
    session.run(&mut bench).unwrap();
    let stored = || settings.borrow_mut().get(SCALE).unwrap();
    assert_eq!(factor(&session), 2);
    assert_eq!(
        stored(),
        Value::Choice("auto".into()),
        "à l'essai seulement"
    );
    all_inside(&session);
    let soon = bench.deadline.expect("le bureau se réveille de lui-même");
    assert!(soon <= bench.time.now + 1000, "{soon}");
    assert_digest("reglages_echelle_a_l_essai", &pnm(&bench.display));
    bench.tap(ENTER);
    bench.time.now += 60_000;
    session.run(&mut bench).unwrap();
    assert_eq!(factor(&session), 2, "gardée");
    assert_eq!(stored(), Value::Choice("2".into()));
    // 300 %, sans réponse.
    bench.tap(DOWN);
    session.run(&mut bench).unwrap();
    assert_eq!(factor(&session), 3);
    all_inside(&session);
    for _ in 0..11 {
        bench.time.now += 1000;
        session.run(&mut bench).unwrap();
    }
    session.run(&mut bench).unwrap();
    assert_eq!(factor(&session), 2, "la dernière gardée");
    assert_eq!(stored(), Value::Choice("2".into()));
    all_inside(&session);
}

/// Sur un petit écran, une échelle qui sortirait la fenêtre de l'écran est
/// refusée et le dit ; écrite ailleurs, elle est ramenée. À chaque choix,
/// la fenêtre reste entière.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur des écrans jusqu'à 1024 × 768 ; sur l'hôte ; sous Miri, tests/stack.rs de jaspe-desktop parcourt le calcul"
)]
fn no_scale_pushes_the_window_out_of_a_small_screen() {
    for screen in [Size::new(800, 600), Size::new(1024, 768)] {
        let (mut bench, mut session, settings) = on_screen(screen);
        for key in [FIRST, DOWN, DOWN, ENTER, DOWN, DOWN] {
            bench.tap(key);
        }
        session.run(&mut bench).unwrap();
        // 100 % est à l'essai, pas encore gardé ; 200 % est refusé.
        assert_eq!(
            settings.borrow_mut().get(SCALE),
            Ok(Value::Choice("auto".into())),
            "200 % refusé"
        );
        let (w, h) = (screen.width, screen.height);
        assert_digest(
            &format!("reglages_echelle_refusee_{w}x{h}"),
            &pnm(&bench.display),
        );
        for id in ["2", "3", "1", "auto"] {
            let value = Value::Choice(id.into());
            settings.borrow_mut().set(SCALE, &value).unwrap();
            session.run(&mut bench).unwrap();
            assert_eq!(session.desktop().scale().factor(), 1);
            all_inside(&session);
        }
    }
}

/// La page « Clavier et souris », sur un écran courant et sur le plus petit.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet, comparé à des images ; sur l'hôte ; sous Miri, prefs.rs et tests/input.rs de jaspe-desktop parcourent chaque réglage"
)]
fn the_mouse_page_shows_its_settings() {
    for screen in [SCREEN, Size::new(800, 600)] {
        let (mut bench, mut session, _settings) = on_screen(screen);
        bench.tap(FIRST);
        for _ in 0..5 {
            bench.tap(DOWN);
        }
        bench.tap(ENTER);
        bench.tap(TAB);
        session.run(&mut bench).unwrap();
        let (w, h) = (screen.width, screen.height);
        assert_digest(&format!("reglages_souris_{w}x{h}"), &pnm(&bench.display));
    }
}

/// Au clavier seul : la vitesse change pendant le réglage, le pointeur la
/// suit au déplacement suivant ; Ctrl+F, « rétablir », Entrée, Entrée rend
/// la souris d'origine.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, prefs.rs et tests/input.rs de jaspe-desktop parcourent chaque réglage"
)]
fn the_mouse_is_set_and_restored_from_the_keyboard() {
    let (mut bench, mut session, settings) = on_screen(SCREEN);
    let moved = |bench: &mut Bench, session: &mut jaspe_bureau::Session<'_, '_>, dx| {
        let from = session.pointer().x;
        let event = jaspe_bureau::DeviceEvent::Motion { dx, dy: 0 };
        bench.events.push_back(event);
        session.run(bench).unwrap();
        session.pointer().x - from
    };
    assert_eq!(moved(&mut bench, &mut session, 20), 20);
    bench.chord(&[CTRL], F);
    bench.type_text("vitesse du pointeur");
    bench.tap(ENTER);
    bench.tap(0x4D);
    session.run(&mut bench).unwrap();
    assert_eq!(
        settings.borrow_mut().get(POINTER_SPEED),
        Ok(Value::Int(300))
    );
    assert_eq!(moved(&mut bench, &mut session, -20), -60);
    bench.chord(&[CTRL], F);
    bench.chord(&[CTRL], 0x14);
    bench.type_text("rétablir");
    bench.tap(ENTER);
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert_eq!(
        settings.borrow_mut().get(POINTER_SPEED),
        Ok(Value::Int(100))
    );
    assert_eq!(moved(&mut bench, &mut session, 20), 20);
}

/// Réseau, au clavier seul, sur le faux réseau : Entrée sur « Maison »
/// demande la phrase dans un champ masqué ; une phrase fausse est refusée
/// et redemandée ; la bonne connecte, l'adresse s'affiche ; Se
/// déconnecter, puis Oublier.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1280 × 720, comparé à des images ; sur l'hôte ; sous Miri, jaspe-reseau parcourt le faux réseau et le protocole"
)]
fn wifi_asks_a_passphrase_refuses_a_wrong_one_and_connects() {
    use jaspe_reseau::fake::{HOME, HOME_SECRET, SimNetwork};
    use jaspe_reseau::{Network, Phase};

    let net = Rc::new(RefCell::new(SimNetwork::new()));
    let shared: Rc<RefCell<dyn Network>> = net.clone();
    let mut session = settings_session(
        Theme::Dark,
        Services {
            network: Some(shared),
            ..Services::default()
        },
    );
    let mut bench = Bench::sized(SCREEN);
    session.run(&mut bench).unwrap();
    // Réseau, premier de la barre ; Entrée : la liste ; Entrée : Maison.
    bench.tap(FIRST);
    bench.tap(DOWN);
    bench.tap(ENTER);
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert_eq!(
        net.borrow_mut().status().unwrap().phase,
        Phase::AwaitingPassphrase
    );
    bench.type_text("pas-la-bonne");
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    session.run(&mut bench).unwrap();
    let s = net.borrow_mut().status().unwrap();
    assert_eq!(s.prompt, Some(jaspe_reseau::Prompt::Rejected));
    assert_digest("reglages_reseau_phrase_refusee", &pnm(&bench.display));
    // Silex + H au milieu de la phrase n'ouvre pas l'aide, qui prendrait la
    // suite : la phrase arrive entière.
    let (start, end) = core::str::from_utf8(HOME_SECRET).unwrap().split_at(3);
    bench.type_text(start);
    bench.chord(&[SILEX], H);
    bench.type_text(end);
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 1);
    let s = net.borrow_mut().status().unwrap();
    assert_eq!((s.phase, s.ssid.as_deref()), (Phase::Connected, Some(HOME)));
    assert_digest("reglages_reseau_connecte", &pnm(&bench.display));
    let mut seen = Vec::new();
    net.borrow_mut().networks(&mut seen).unwrap();
    assert!(seen[0].known, "« Retenir ce réseau » est coché par défaut");
}

/// La phrase demandée, la fenêtre est protégée : le sélecteur n'en montre que
/// l'icône ; revenue à la liste des réseaux, il la montre de nouveau.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1280 × 720, comparé à des images ; sur l'hôte ; sous Miri, a_protected_window_has_no_preview (jaspe-desktop) prend et dessine les mêmes aperçus"
)]
fn a_window_that_asks_a_passphrase_has_no_preview() {
    let net: Rc<RefCell<dyn jaspe_reseau::Network>> =
        Rc::new(RefCell::new(jaspe_reseau::fake::SimNetwork::new()));
    let mut session = settings_session(
        Theme::Dark,
        Services {
            network: Some(net),
            ..Services::default()
        },
    );
    let mut bench = Bench::sized(SCREEN);
    session.run(&mut bench).unwrap();
    for key in [FIRST, DOWN, ENTER, ENTER] {
        bench.tap(key);
    }
    session.run(&mut bench).unwrap();
    bench.type_text("pierre");
    let switcher = |bench: &mut Bench, session: &mut jaspe_bureau::Session<'_, '_>| {
        let alt = |pressed| DeviceEvent::Key {
            usage: 0xE2,
            pressed,
        };
        bench.events.push_back(alt(true));
        bench.tap(0x2B);
        session.run(bench).unwrap();
        let shown = pnm(&bench.display);
        bench.events.push_back(alt(false));
        session.run(bench).unwrap();
        shown
    };
    let asked = switcher(&mut bench, &mut session);
    assert_digest("reglages_reseau_phrase_selecteur", &asked);
    bench.tap(ESCAPE);
    session.run(&mut bench).unwrap();
    let after = switcher(&mut bench, &mut session);
    assert_digest("reglages_reseau_selecteur", &after);
}

/// Sans service réseau, le panneau le dit.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1280 × 720, comparé à des images ; sur l'hôte"
)]
fn without_a_network_service_the_panel_says_so() {
    let mut session = settings_session(Theme::Light, Services::default());
    let mut bench = Bench::sized(SCREEN);
    session.run(&mut bench).unwrap();
    bench.tap(FIRST);
    bench.tap(DOWN);
    session.run(&mut bench).unwrap();
    assert_digest("reglages_reseau_absent_clair", &pnm(&bench.display));
}

/// La page « Terminal » et son aperçu, sur un écran courant et sur le plus
/// petit ; au clavier seul, la taille du texte change pendant le réglage.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet, comparé à des images ; sur l'hôte ; sous Miri, terminal/options.rs et les essais de terminal/mod.rs parcourent chaque réglage"
)]
fn the_terminal_page_shows_a_live_preview() {
    for screen in [SCREEN, Size::new(800, 600)] {
        let (mut bench, mut session, settings) = on_screen(screen);
        bench.chord(&[CTRL], F);
        bench.type_text("texte du terminal");
        bench.tap(ENTER);
        session.run(&mut bench).unwrap();
        let before = bench.display.data().to_vec();
        for _ in 0..5 {
            bench.tap(RIGHT);
        }
        session.run(&mut bench).unwrap();
        assert_eq!(settings.borrow_mut().get(TERMINAL_SIZE), Ok(Value::Int(18)));
        assert_ne!(bench.display.data(), before);
        let (w, h) = (screen.width, screen.height);
        assert_digest(&format!("reglages_terminal_{w}x{h}"), &pnm(&bench.display));
    }
}

/// Un réglage écrit s'applique à une fenêtre déjà ouverte, sans qu'on y
/// touche ; un curseur qui clignote réveille le bureau.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, prefs.rs et les essais de terminal/mod.rs parcourent chaque réglage"
)]
fn an_open_terminal_follows_the_settings() {
    let (_store, settings) = service(None);
    let mut setup = setup_for(SCREEN, Theme::Dark);
    setup.autostart = &[TERMINAL];
    let services = Services {
        settings: Some(Rc::clone(&settings)),
        ..Services::default()
    };
    let mut session = jaspe_bureau::session_with(setup, services).unwrap();
    let mut bench = Bench::sized(SCREEN);
    session.run(&mut bench).unwrap();
    session.run(&mut bench).unwrap();
    assert_eq!(bench.deadline, None, "curseur fixe : aucun réveil");
    let before = bench.display.data().to_vec();
    for (key, value) in [
        (TERMINAL_SIZE, Value::Int(20)),
        (TERMINAL_COLORS, Value::Choice("clair".into())),
        (TERMINAL_CURSOR, Value::Choice("barre".into())),
        (TERMINAL_BLINK, Value::Bool(true)),
    ] {
        settings.borrow_mut().set(key, &value).unwrap();
    }
    session.run(&mut bench).unwrap();
    assert_digest("terminal_regle_clair_sur_sombre", &pnm(&bench.display));
    let lit = bench.display.data().to_vec();
    assert_ne!(lit, before);
    // Quelques tours : allumé et éteint, chacun à l'heure dite.
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..4 {
        session.run(&mut bench).unwrap();
        let due = bench.deadline.expect("le bureau se réveille de lui-même");
        assert!((1..=600).contains(&(due - bench.time.now)), "{due}");
        bench.time.now = due;
        session.run(&mut bench).unwrap();
        seen.insert(bench.display.data() == lit);
    }
    assert_eq!(seen.len(), 2, "le curseur s'éteint et se rallume");
}

/// Novice au départ. Au clavier seul, dans « Général », chaque niveau change
/// la page aussitôt et le clavier reste sur la liste ; l'aide ouverte par
/// Silex + H, à côté, suit le même niveau.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1280 × 720, comparé à des images ; sur l'hôte ; sous Miri, prefs.rs, guide.rs et help.rs parcourent chaque niveau et chaque texte"
)]
fn the_level_changes_the_pages_and_the_open_help() {
    let (mut bench, mut session, settings) = on_screen(SCREEN);
    bench.tap(FIRST);
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    let level = || settings.borrow_mut().get(LEVEL).unwrap();
    assert_eq!(level(), Value::Choice("novice".into()));
    assert_digest("reglages_general_novice", &pnm(&bench.display));
    for id in ["intermediaire", "expert"] {
        bench.tap(DOWN);
        session.run(&mut bench).unwrap();
        // Le tour suivant applique ce que le magasin vient de garder.
        session.run(&mut bench).unwrap();
        assert_eq!(level(), Value::Choice(id.into()));
        assert_digest(&format!("reglages_general_{id}"), &pnm(&bench.display));
    }
    // L'aide de Réglages, une seule fois.
    for _ in 0..2 {
        session.launch(SETTINGS).unwrap();
        bench.chord(&[SILEX], H);
        session.run(&mut bench).unwrap();
        assert_eq!(session.windows(), 2);
    }
    for id in ["expert", "intermediaire", "novice"] {
        let value = Value::Choice(id.into());
        settings.borrow_mut().set(LEVEL, &value).unwrap();
        session.run(&mut bench).unwrap();
        assert_digest(&format!("aide_reglages_{id}"), &pnm(&bench.display));
    }
    bench.tap(ESCAPE);
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 1, "Échap ferme l'aide seule");
}
