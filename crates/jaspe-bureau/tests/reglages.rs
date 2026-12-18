//! L'application « Réglages » : barre latérale, recherche, panneaux ; ce
//! qu'elle écrit au magasin, le bureau l'applique tout de suite.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Bench, pnm, setup_for};
use jaspe_bureau::{HARDWARE, Keeping, SETTINGS, Services, Settings};
use jaspe_geom::Size;
use jaspe_reglages::silex::{CLOCK, DESKTOP, SCHEMAS, SCHEME, SETTINGS_APP, THEME};
use jaspe_reglages::{Access, Client, Local, Service, Store, Value};
use jaspe_testkit::assert_digest;
use jaspe_theme::{Scheme, Theme};

const SCREEN: Size = Size::new(1280, 720);
const TAB: u8 = 0x2B;
const ENTER: u8 = 0x28;
const SPACE: u8 = 0x2C;
const DOWN: u8 = 0x51;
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
