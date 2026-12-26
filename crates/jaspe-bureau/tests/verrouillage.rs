//! Le volume se verrouille : les vues de fichiers (« Fichiers », « Notes »)
//! se vident, le bureau le leur dit, et un texte non enregistré n'est ni
//! perdu ni montré.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Bench, pnm, setup_for};
use jaspe_bureau::Scale;
use jaspe_bureau::fake::MemoryFiles;
use jaspe_bureau::{FILES, Files, NOTES, Services};
use jaspe_geom::Size;
use jaspe_testkit::assert_digest;
use jaspe_theme::Theme;
use jaspe_wipe::witness;

const SMALL: Size = Size::new(800, 600);
const ENTER: u8 = 0x28;
const DELETE: u8 = 0x4C;
const CTRL: u8 = 0xE0;
const SHIFT: u8 = 0xE1;
const S: u8 = 0x16;
const A: u8 = 0x14; // « a » sur un clavier français (position de la lettre Q)
const C: u8 = 0x06;
const BACKSPACE: u8 = 0x2A;

type Shared = Rc<RefCell<MemoryFiles>>;

fn session(fs: &Shared, start: &'static [usize]) -> jaspe_bureau::Session<'static, 'static> {
    let mut setup = setup_for(SMALL, Theme::Dark);
    setup.autostart = start;
    let files: Rc<RefCell<dyn Files>> = fs.clone();
    jaspe_bureau::session_with(
        setup,
        Services {
            files: Some(files),
            ..Services::default()
        },
    )
    .unwrap()
}

fn content(fs: &Shared, path: &str) -> Option<String> {
    let mut buf = vec![0u8; 4096];
    let n = fs.borrow_mut().read(path, 0, &mut buf).ok()?;
    Some(String::from_utf8(buf[..n].to_vec()).unwrap())
}

/// Un texte non enregistré : la fenêtre n'est ni fermée ni bloquante, le
/// texte n'est plus montré (le magasin de textes l'a effacé), mais il reste
/// en mémoire : au déverrouillage il est là, et s'enregistre tel quel. Ce
/// qui est tapé pendant que le volume est verrouillé ne va pas dans le
/// document.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, jaspe-desktop et jaspe-widgets parcourent l'effacement et la liste"
)]
fn an_unsaved_text_is_hidden_and_wiped_from_the_screen_but_kept_for_the_unlock() {
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let mut session = session(&fs, &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    bench.type_text("pierre-de-silex");
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    witness::reset();

    session.volume_locked(true).unwrap();
    assert_eq!(session.windows(), 1, "la fenêtre reste");
    session.run(&mut bench).unwrap();
    assert!(
        witness::count(b"pierre-de-silex") >= 1,
        "le texte montré est effacé du magasin de textes"
    );
    // Rien de ce qui est tapé verrouillé n'entre dans le document.
    bench.type_text("intrus");
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();

    session.volume_locked(false).unwrap();
    session.run(&mut bench).unwrap();
    bench.chord(&[CTRL, SHIFT], S);
    bench.type_text("copie.txt");
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert_eq!(
        content(&fs, "copie.txt").as_deref(),
        Some("pierre-de-silex\n")
    );
}

/// Un texte ouvert et intact : lignes effacées de la mémoire de la fenêtre
/// au verrouillage, relues au déverrouillage.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, jaspe-desktop et jaspe-widgets parcourent l'effacement et la liste"
)]
fn an_opened_text_is_wiped_and_read_again_at_the_unlock() {
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let mut session = session(&fs, &[FILES]);
    let mut bench = Bench::sized(SMALL);
    bench.tap(ENTER);
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 2);
    witness::reset();

    session.volume_locked(true).unwrap();
    session.run(&mut bench).unwrap();
    assert!(
        witness::count("café".as_bytes()) >= 2,
        "les lignes de « Notes » et celles de la liste sont effacées : {}",
        witness::count("café".as_bytes())
    );
    // Verrouillé, enregistrer n'écrit rien.
    bench.chord(&[CTRL], S);
    session.run(&mut bench).unwrap();

    // Déverrouillé : le texte revient du fichier.
    session.volume_locked(false).unwrap();
    session.run(&mut bench).unwrap();
    bench.chord(&[CTRL, SHIFT], S);
    bench.type_text("copie.txt");
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert_eq!(
        content(&fs, "copie.txt").as_deref(),
        Some("pain\nsel\ncafé\n")
    );
}

/// « Fichiers » : noms et liste effacés, plus aucune action sur les
/// fichiers tant que c'est verrouillé (Suppr ne supprime rien), et la
/// racine est relue au déverrouillage.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, jaspe-desktop et jaspe-widgets parcourent l'effacement et la liste"
)]
fn the_explorer_empties_its_list_and_acts_on_nothing_while_locked() {
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let mut session = session(&fs, &[FILES]);
    let mut bench = Bench::sized(SMALL);
    session.run(&mut bench).unwrap();
    witness::reset();

    session.volume_locked(true).unwrap();
    session.run(&mut bench).unwrap();
    assert!(
        witness::count(b"lisez-moi.txt") >= 1,
        "les noms de la liste sont effacés"
    );
    // Suppr, deux fois, puis Entrée : rien ne part vers le service.
    bench.tap(DELETE);
    bench.tap(DELETE);
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert!(
        content(&fs, "lisez-moi.txt").is_some(),
        "rien n'est supprimé"
    );
    assert_eq!(session.windows(), 1, "rien ne s'ouvre");

    session.volume_locked(false).unwrap();
    session.run(&mut bench).unwrap();
    witness::reset();
    session.volume_locked(true).unwrap();
    session.run(&mut bench).unwrap();
    assert!(
        witness::count(b"lisez-moi.txt") >= 1,
        "relue puis effacée à nouveau"
    );
}

/// De bout en bout, comme dans Silex : « Verrouiller maintenant » ferme le
/// volume et demande la phrase (rang `UNLOCK`) ; la fenêtre de phrase dit au
/// bureau que le volume est fermé, « Fichiers » se vide ; la bonne phrase
/// ouvre le volume et « Fichiers » relit sa racine.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::the_dialog_flows_from_the_phrase_to_the_key_and_leaves_nothing_behind et jaspe-desktop parcourent les mêmes demandes"
)]
fn the_phrase_window_empties_the_files_views_and_the_phrase_brings_them_back() {
    use jaspe_bureau::fake::{MemoryKeys, SAMPLE_RECOVERY};
    use jaspe_bureau::{Keys, UNLOCK};
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let keys = Rc::new(RefCell::new(MemoryKeys::unlocked(
        "pierre à feu",
        SAMPLE_RECOVERY,
    )));
    let mut setup = setup_for(SMALL, Theme::Dark);
    setup.autostart = &[FILES];
    let files: Rc<RefCell<dyn Files>> = fs.clone();
    let mut session = jaspe_bureau::session_with(
        setup,
        Services {
            files: Some(files),
            keys: Some(keys.clone()),
            ..Services::default()
        },
    )
    .unwrap();
    let mut bench = Bench::sized(SMALL);
    session.run(&mut bench).unwrap();
    witness::reset();

    // Le verrouillage lui-même, puis la demande de phrase (comme Réglages).
    keys.borrow_mut().lock().unwrap();
    session.launch(UNLOCK).unwrap();
    session.run(&mut bench).unwrap();
    session.run(&mut bench).unwrap();
    assert!(
        witness::count(b"lisez-moi.txt") >= 1,
        "la fenêtre de phrase a fait vider « Fichiers »"
    );

    // La phrase juste : le volume s'ouvre, « Fichiers » relit sa racine.
    bench.type_text("pierre à feu");
    bench.tap(ENTER);
    for _ in 0..4 {
        session.run(&mut bench).unwrap();
    }
    assert!(keys.borrow_mut().state() == Ok(jaspe_bureau::KeyState::Unlocked));
    assert_eq!(session.windows(), 1, "la fenêtre de phrase s'est fermée");
    witness::reset();
    session.volume_locked(true).unwrap();
    assert!(
        witness::count(b"lisez-moi.txt") >= 1,
        "la racine avait été relue"
    );
}

/// Un enregistrement sans réponse, puis le verrouillage : la fenêtre dit
/// qu'il n'est pas confirmé, jamais « non enregistré ».
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, comparé à une image ; sur l'hôte ; sous Miri, notes::tests::a_save_without_an_answer_is_said_unconfirmed parcourt les mêmes phrases"
)]
fn an_unconfirmed_save_is_not_called_unsaved_once_locked() {
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let mut session = session(&fs, &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    bench.type_text("pain");
    bench.tap(ENTER);
    fs.borrow_mut().set_unanswered(true);
    bench.chord(&[CTRL], S);
    bench.type_text("a.txt");
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    session.volume_locked(true).unwrap();
    session.run(&mut bench).unwrap();
    if let Ok(path) = std::env::var("JASPE_CAPTURE") {
        std::fs::write(path, pnm(&bench.display).to_binary()).unwrap();
    }
    assert_digest(
        "verrouille_notes_non_confirme_800x600_sombre",
        &pnm(&bench.display),
    );
}

/// Les fenêtres verrouillées, dessinées sur l'écran du portable et sur un
/// écran 2560 × 1600 à l'échelle 2, en clair et en sombre : « Fichiers » et
/// « Notes » (texte non enregistré gardé) ne montrent que leur bandeau.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet en 1360 × 768 et 2560 × 1600, comparé à des images ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (jaspe-desktop) parcourt la même composition"
)]
fn the_locked_windows_are_drawn_on_both_screens() {
    for (screen, scale, label) in [
        (Size::new(1360, 768), 1u8, "1360x768"),
        (Size::new(2560, 1600), 2u8, "2560x1600"),
    ] {
        for (theme, suffix) in [(Theme::Dark, "sombre"), (Theme::Light, "clair")] {
            for (start, name) in [(FILES, "fichiers"), (NOTES, "notes")] {
                let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
                let mut setup = setup_for(screen, theme);
                setup.look.scale = Scale::new(scale);
                setup.autostart = if start == FILES { &[FILES] } else { &[NOTES] };
                let files: Rc<RefCell<dyn Files>> = fs.clone();
                let mut session = jaspe_bureau::session_with(
                    setup,
                    Services {
                        files: Some(files),
                        ..Services::default()
                    },
                )
                .unwrap();
                let mut bench = Bench::dense(screen, Scale::new(scale));
                if start == NOTES {
                    bench.type_text("pierre-de-silex");
                    bench.tap(ENTER);
                }
                session.run(&mut bench).unwrap();
                session.volume_locked(true).unwrap();
                session.run(&mut bench).unwrap();
                assert!(bench.display.data().iter().all(|p| *p != 0xFF00_FF00));
                assert_digest(
                    &format!("verrouille_{name}_{label}_{suffix}"),
                    &pnm(&bench.display),
                );
            }
        }
    }
}

/// Un verrouillage vu de l'état des clés seul (aucune fenêtre de phrase,
/// aucune demande d'une application) vide les vues : le bureau relit l'état
/// des clés à son rythme et le dit aux applications.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, jaspe-desktop parcourt l'avis du bureau"
)]
fn a_lock_seen_in_the_key_state_empties_the_views_without_any_window() {
    use jaspe_bureau::Keys;
    use jaspe_bureau::fake::{MemoryKeys, SAMPLE_RECOVERY};
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let keys = Rc::new(RefCell::new(MemoryKeys::unlocked(
        "pierre à feu",
        SAMPLE_RECOVERY,
    )));
    let mut setup = setup_for(SMALL, Theme::Dark);
    setup.autostart = &[FILES];
    let files: Rc<RefCell<dyn Files>> = fs.clone();
    let mut session = jaspe_bureau::session_with(
        setup,
        Services {
            files: Some(files),
            keys: Some(keys.clone()),
            ..Services::default()
        },
    )
    .unwrap();
    let mut bench = Bench::sized(SMALL);
    bench.time.now = 1_000;
    session.run(&mut bench).unwrap();
    witness::reset();
    // Le verrouillage vient d'ailleurs (un autre processus, la ligne de
    // commande) : aucune fenêtre n'est ouverte ni demandée.
    keys.borrow_mut().lock().unwrap();
    bench.time.now = 2_000;
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 1, "aucune fenêtre de phrase");
    assert!(
        witness::count(b"lisez-moi.txt") >= 1,
        "la liste de « Fichiers » est vidée sur le seul état des clés"
    );
}

/// Rien n'arrive (ni entrée, ni horloge visible) : le bureau demande lui-même
/// son prochain réveil, au plus 250 ms plus tard, et un verrouillage venu
/// d'ailleurs est vu à ce réveil.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, jaspe-desktop parcourt l'avis du bureau"
)]
fn an_external_lock_is_seen_at_the_desktops_own_wake_up() {
    use jaspe_bureau::Keys;
    use jaspe_bureau::fake::{MemoryKeys, SAMPLE_RECOVERY};
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let keys = Rc::new(RefCell::new(MemoryKeys::unlocked(
        "pierre à feu",
        SAMPLE_RECOVERY,
    )));
    let mut setup = setup_for(SMALL, Theme::Dark);
    setup.autostart = &[FILES];
    let files: Rc<RefCell<dyn Files>> = fs.clone();
    let mut session = jaspe_bureau::session_with(
        setup,
        Services {
            files: Some(files),
            keys: Some(keys.clone()),
            ..Services::default()
        },
    )
    .unwrap();
    let mut bench = Bench::sized(SMALL);
    bench.time.now = 1_000;
    session.run(&mut bench).unwrap();
    let wake = bench
        .deadline
        .expect("un service des clés demande un réveil");
    assert!(wake <= 1_250, "au plus 250 ms plus tard, pas {wake}");
    // Un événement (un mouvement de souris) arrive avant l'échéance : il ne
    // repousse pas le relevé, l'échéance reste « dernier relevé + 250 ms ».
    let again = session
        .tick(jaspe_bureau::Time {
            now: 1_249,
            day: None,
        })
        .unwrap()
        .expect("toujours un réveil demandé");
    assert!(
        again <= 1_250,
        "l'événement ne repousse pas le relevé : {again}"
    );
    witness::reset();
    keys.borrow_mut().lock().unwrap();
    bench.time.now = wake;
    session.run(&mut bench).unwrap();
    assert!(
        witness::count(b"lisez-moi.txt") >= 1,
        "vu au réveil demandé, sans entrée ni appel de l'assemblage"
    );
}

/// Le service des clés ne répond plus (mort) : le bureau ne peut plus dire que
/// le volume est ouvert, il le traite comme verrouillé et vide les vues.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, jaspe-desktop parcourt l'avis du bureau"
)]
fn a_dead_key_service_is_treated_as_locked() {
    use jaspe_bureau::fake::{MemoryKeys, SAMPLE_RECOVERY};
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let keys = Rc::new(RefCell::new(MemoryKeys::unlocked(
        "pierre à feu",
        SAMPLE_RECOVERY,
    )));
    let mut setup = setup_for(SMALL, Theme::Dark);
    setup.autostart = &[FILES];
    let files: Rc<RefCell<dyn Files>> = fs.clone();
    let mut session = jaspe_bureau::session_with(
        setup,
        Services {
            files: Some(files),
            keys: Some(keys.clone()),
            ..Services::default()
        },
    )
    .unwrap();
    let mut bench = Bench::sized(SMALL);
    bench.time.now = 1_000;
    session.run(&mut bench).unwrap();
    witness::reset();
    keys.borrow_mut().set_dead(true);
    bench.time.now = 2_000;
    session.run(&mut bench).unwrap();
    assert!(
        witness::count(b"lisez-moi.txt") >= 1,
        "un service des clés mort ne laisse pas les vues du volume affichées"
    );
}

/// Verrouillé, ce qui a été copié d'une application qui montre le volume
/// (une ligne de « Notes ») est effacé du presse-papiers partagé ; ce qui a
/// été copié d'une autre application (la recherche de « Réglages ») reste.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, jaspe-ui parcourt le presse-papiers marqué"
)]
fn the_clipboard_filled_from_the_volume_is_wiped_at_the_lock() {
    for (start, from_volume) in [(NOTES, true), (jaspe_bureau::SETTINGS, false)] {
        let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
        let mut setup = setup_for(SMALL, Theme::Dark);
        setup.autostart = if start == NOTES {
            &[NOTES]
        } else {
            &[jaspe_bureau::SETTINGS]
        };
        let files: Rc<RefCell<dyn Files>> = fs.clone();
        let mut session = jaspe_bureau::session_with(
            setup,
            Services {
                files: Some(files),
                ..Services::default()
            },
        )
        .unwrap();
        let mut bench = Bench::sized(SMALL);
        if start != NOTES {
            // La recherche de « Réglages » (Ctrl+F) : un champ où l'on tape.
            bench.chord(&[CTRL], 0x09);
        }
        bench.type_text("copie-unique");
        bench.chord(&[CTRL], A);
        bench.chord(&[CTRL], C);
        bench.tap(BACKSPACE);
        session.run(&mut bench).unwrap();
        witness::reset();
        session.volume_locked(true).unwrap();
        let wiped = witness::count(b"copie-unique");
        if from_volume {
            assert!(wiped >= 1, "le presse-papiers est effacé");
        } else {
            assert_eq!(wiped, 0, "une copie d'ailleurs reste : {wiped}");
        }
    }
}

/// Le sélecteur d'Alt-Tab ouvert pendant que le volume se verrouille : ses
/// aperçus et ses titres sont refaits depuis les tampons effacés dans le même
/// tour ; au pixel près, sur les deux écrans, en clair et en sombre. L'image
/// ne montre ni nom de fichier, ni ligne de document, ni titre « (modifié) ».
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet en 1360 × 768 et 2560 × 1600, comparé à des images ; sur l'hôte ; sous Miri, jaspe-desktop parcourt le sélecteur verrouillé"
)]
fn the_switcher_open_at_the_lock_shows_nothing_of_the_volume() {
    use jaspe_desktop::DeviceEvent;
    const ALT: u8 = 0xE2;
    const TAB: u8 = 0x2B;
    for (screen, scale, label) in [
        (Size::new(1360, 768), 1u8, "1360x768"),
        (Size::new(2560, 1600), 2u8, "2560x1600"),
    ] {
        for (theme, suffix) in [(Theme::Dark, "sombre"), (Theme::Light, "clair")] {
            let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
            let mut setup = setup_for(screen, theme);
            setup.look.scale = Scale::new(scale);
            setup.autostart = &[FILES, NOTES];
            let files: Rc<RefCell<dyn Files>> = fs.clone();
            let mut session = jaspe_bureau::session_with(
                setup,
                Services {
                    files: Some(files),
                    ..Services::default()
                },
            )
            .unwrap();
            let mut bench = Bench::dense(screen, Scale::new(scale));
            // Un texte modifié dans « Notes » (devant), « Fichiers » derrière.
            bench.type_text("pierre-de-silex");
            bench.tap(ENTER);
            session.run(&mut bench).unwrap();
            // Alt tenu, Tab : le sélecteur s'ouvre avec ses aperçus.
            bench.events.push_back(DeviceEvent::Key {
                usage: ALT,
                pressed: true,
            });
            bench.tap(TAB);
            session.run(&mut bench).unwrap();
            let open = pnm(&bench.display);
            witness::reset();
            session.volume_locked(true).unwrap();
            session.run(&mut bench).unwrap();
            assert!(bench.display.data().iter().all(|p| *p != 0xFF00_FF00));
            let locked = pnm(&bench.display);
            assert_ne!(open.data, locked.data, "le sélecteur est refait");
            assert!(
                witness::count(b"lisez-moi.txt") >= 1,
                "les noms de la liste sont effacés"
            );
            assert_digest(&format!("verrouille_alttab_{label}_{suffix}"), &locked);
        }
    }
}
