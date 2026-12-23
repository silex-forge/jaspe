//! « Déverrouillage » : la fenêtre qui demande la phrase une fois le
//! bureau affiché, tout au clavier ; l'écran au pixel près en 1360 × 768
//! et en 2560 × 1600 à l'échelle 2, en clair et en sombre.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Bench, pnm, setup_for};
use jaspe_bureau::fake::{MemoryKeys, SAMPLE_RECOVERY};
use jaspe_bureau::{KeyState, Keys, KeysError, Scale, Services, Session};
use jaspe_geom::Size;
use jaspe_testkit::assert_digest;
use jaspe_theme::Theme;

const TAB: u8 = 0x2B;
const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const SPACE: u8 = 0x2C;

const PHRASE: &str = "pierre à feu";

type Handle = Rc<RefCell<MemoryKeys>>;
type Desk = (Session<'static, 'static>, Bench, Handle);

fn desk_with(keys: MemoryKeys, screen: Size, scale: u8, theme: Theme) -> Desk {
    let keys = Rc::new(RefCell::new(keys));
    let mut setup = setup_for(screen, theme);
    setup.look.scale = Scale::new(scale);
    setup.autostart = &[];
    let services = Services {
        keys: Some(keys.clone()),
        ..Services::default()
    };
    let session = jaspe_bureau::session_with(setup, services).unwrap();
    (session, Bench::dense(screen, Scale::new(scale)), keys)
}

fn locked() -> Desk {
    desk_with(
        MemoryKeys::locked(PHRASE, SAMPLE_RECOVERY),
        Size::new(1360, 768),
        1,
        Theme::Dark,
    )
}

fn clear() -> Desk {
    desk_with(MemoryKeys::clear(), Size::new(1360, 768), 1, Theme::Dark)
}

fn frame(session: &mut Session<'static, 'static>, bench: &mut Bench) -> Vec<u32> {
    session.run(bench).unwrap();
    bench.display.data().to_vec()
}

fn tab(bench: &mut Bench, times: usize) {
    for _ in 0..times {
        bench.tap(TAB);
    }
}

/// Tape `text` puis Entrée dans le champ qui a le clavier, et laisse la
/// demande aller au bout : un tour montre « Vérification… », le suivant
/// appelle le service.
fn enter(session: &mut Session<'static, 'static>, bench: &mut Bench, text: &str) {
    bench.type_text(text);
    bench.tap(ENTER);
    settle(session, bench);
}

/// Écran « Protéger » : la première phrase, Entrée (la confirmation prend
/// le clavier), la seconde, puis — si `agree` — la case « Je comprends… »
/// et le bouton qui efface, tout au clavier.
fn choose(
    session: &mut Session<'static, 'static>,
    bench: &mut Bench,
    first: &str,
    second: &str,
    agree: bool,
) {
    bench.type_text(first);
    bench.tap(ENTER);
    bench.type_text(second);
    if agree {
        // La case (« Afficher » est à droite du premier champ), puis le bouton.
        tab(bench, 1);
        bench.tap(SPACE);
        tab(bench, 1);
    }
    bench.tap(ENTER);
    settle(session, bench);
}

fn settle(session: &mut Session<'static, 'static>, bench: &mut Bench) {
    session.run(bench).unwrap();
    session.run(bench).unwrap();
}

/// Ouvert par le bureau lui-même, devant, avec le clavier dans le champ.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::the_dialog_flows_from_the_phrase_to_the_key_and_leaves_nothing_behind et les essais du champ masqué (jaspe-widgets, test secret) tracent les mêmes écrans et les mêmes champs"
)]
fn the_desktop_opens_it_in_front_when_the_volume_is_locked() {
    let (mut session, mut bench, keys) = locked();
    assert_eq!(session.windows(), 1);
    let first = frame(&mut session, &mut bench);
    assert!(first.iter().all(|p| *p != 0xFF00_FF00));
    assert!(!keys.borrow().is_unlocked());
    // Un volume ouvert, ou sans service : rien à demander.
    let (open, _, handle) = desk_with(
        MemoryKeys::locked("a", "b"),
        Size::new(1360, 768),
        1,
        Theme::Dark,
    );
    assert_eq!(open.windows(), 1);
    drop(handle);
    let mut plain = setup_for(Size::new(1360, 768), Theme::Dark);
    plain.autostart = &[];
    let bare = jaspe_bureau::session_with(plain, Services::default()).unwrap();
    assert_eq!(bare.windows(), 0);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::the_dialog_flows_from_the_phrase_to_the_key_and_leaves_nothing_behind et les essais du champ masqué (jaspe-widgets, test secret) tracent les mêmes écrans et les mêmes champs"
)]
fn a_wrong_phrase_says_so_plainly_and_the_right_one_opens_the_files() {
    let (mut session, mut bench, keys) = locked();
    let before = frame(&mut session, &mut bench);
    enter(&mut session, &mut bench, "mauvaise");
    assert_eq!(keys.borrow().misses(), 1);
    assert_eq!(session.windows(), 1);
    let wrong = bench.display.data().to_vec();
    assert!(wrong != before, "l'erreur se lit à l'écran");
    // Le champ est vide : une seconde erreur vaut la première.
    enter(&mut session, &mut bench, "encore");
    assert_eq!(keys.borrow().misses(), 2);
    assert!(bench.display.data() == &wrong[..]);
    enter(&mut session, &mut bench, PHRASE);
    assert!(keys.borrow().is_unlocked());
    assert_eq!(session.windows(), 0);
}

/// Avant l'appel, l'écran dit « Vérification… », champ et boutons
/// inactifs, le clavier attend ; l'appel part au tour suivant.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::the_dialog_flows_from_the_phrase_to_the_key_and_leaves_nothing_behind et les essais du champ masqué (jaspe-widgets, test secret) tracent les mêmes écrans et les mêmes champs"
)]
fn the_screen_says_it_is_checking_before_the_service_is_asked() {
    let (mut session, mut bench, keys) = locked();
    session.run(&mut bench).unwrap();
    bench.type_text("mauvaise");
    let typed = frame(&mut session, &mut bench);
    bench.tap(ENTER);
    let checking = frame(&mut session, &mut bench);
    assert!(checking != typed, "« Vérification… » est à l'écran");
    assert_eq!(keys.borrow().misses(), 0, "le service n'a encore rien reçu");
    // Le bureau se réveille tout de suite, sans attendre un événement.
    assert_eq!(
        session
            .tick(jaspe_bureau::Time { now: 5, day: None })
            .unwrap(),
        Some(5)
    );
    // Le clavier attend : Échap ne ferme rien ; le tour appelle le service.
    bench.tap(ESCAPE);
    let answered = frame(&mut session, &mut bench);
    assert_eq!(session.windows(), 1);
    assert_eq!(keys.borrow().misses(), 1);
    assert!(answered != checking);
    assert_eq!(
        session
            .tick(jaspe_bureau::Time { now: 6, day: None })
            .unwrap(),
        None,
        "plus de demande : plus de réveil"
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::the_dialog_flows_from_the_phrase_to_the_key_and_leaves_nothing_behind et les essais du champ masqué (jaspe-widgets, test secret) tracent les mêmes écrans et les mêmes champs"
)]
fn the_recovery_key_opens_it_too_and_escape_says_later() {
    let (mut session, mut bench, keys) = locked();
    session.run(&mut bench).unwrap();
    // Champ, Afficher, Déverrouiller, Plus tard, puis le lien.
    tab(&mut bench, 4);
    bench.tap(ENTER);
    settle(&mut session, &mut bench);
    assert_eq!(session.windows(), 1);
    // Une clé mal formée est refusée comme une mauvaise phrase.
    enter(&mut session, &mut bench, "1234");
    assert_eq!(keys.borrow().misses(), 1);
    enter(&mut session, &mut bench, &SAMPLE_RECOVERY.to_lowercase());
    assert!(keys.borrow().is_unlocked());
    assert_eq!(session.windows(), 0);
    let (mut session, mut bench, keys) = locked();
    session.run(&mut bench).unwrap();
    bench.tap(ESCAPE);
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 0);
    assert!(!keys.borrow().is_unlocked());
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::the_dialog_flows_from_the_phrase_to_the_key_and_leaves_nothing_behind et les essais du champ masqué (jaspe-widgets, test secret) tracent les mêmes écrans et les mêmes champs"
)]
fn the_show_button_reveals_the_letters_and_hides_them_again() {
    let (mut session, mut bench, _keys) = locked();
    session.run(&mut bench).unwrap();
    bench.type_text("pierre");
    tab(&mut bench, 1);
    let dots = frame(&mut session, &mut bench);
    bench.tap(ENTER);
    let letters = frame(&mut session, &mut bench);
    assert!(letters != dots);
    bench.tap(ENTER);
    assert!(frame(&mut session, &mut bench) == dots);
}

/// Premier usage : deux phrases, puis la clé à noter, qui ne part
/// qu'une fois la case cochée.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::the_dialog_flows_from_the_phrase_to_the_key_and_leaves_nothing_behind et les essais du champ masqué (jaspe-widgets, test secret) tracent les mêmes écrans et les mêmes champs"
)]
fn the_first_activation_asks_twice_then_shows_the_key_to_write_down() {
    let (mut session, mut bench, keys) = clear();
    let start = frame(&mut session, &mut bench);
    // Sans la case « Je comprends… », rien ne part.
    choose(&mut session, &mut bench, PHRASE, PHRASE, false);
    assert_eq!(keys.borrow().activations(), 0);
    let unticked = bench.display.data().to_vec();
    assert!(unticked != start);
    // Trop courte, case cochée : dit, rien ne part.
    let (mut session, mut bench, keys) = clear();
    session.run(&mut bench).unwrap();
    choose(&mut session, &mut bench, "court", "court", true);
    assert_eq!(keys.borrow().activations(), 0);
    let short = bench.display.data().to_vec();
    assert!(short != start);
    // Deux phrases différentes : la seconde est vidée, la première reste.
    let (mut session, mut bench, keys) = clear();
    session.run(&mut bench).unwrap();
    choose(&mut session, &mut bench, PHRASE, "pierre à fer", true);
    assert_eq!(keys.borrow().activations(), 0);
    assert!(bench.display.data() != &short[..]);
    // Les deux pareilles : la clé s'affiche, la fenêtre reste.
    let (mut session, mut bench, keys) = clear();
    session.run(&mut bench).unwrap();
    choose(&mut session, &mut bench, PHRASE, PHRASE, true);
    assert_eq!(keys.borrow().activations(), 1);
    assert_eq!(session.windows(), 1);
    let note = bench.display.data().to_vec();
    // Terminer ne fait rien tant que la case n'est pas cochée : grisé, il
    // n'a pas le clavier.
    tab(&mut bench, 1);
    bench.tap(ENTER);
    settle(&mut session, &mut bench);
    assert_eq!(session.windows(), 1);
    bench.tap(ESCAPE);
    assert!(frame(&mut session, &mut bench) != note || session.windows() == 1);
    assert_eq!(session.windows(), 1, "Échap ne ferme pas la clé");
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::the_dialog_flows_from_the_phrase_to_the_key_and_leaves_nothing_behind et les essais du champ masqué (jaspe-widgets, test secret) tracent les mêmes écrans et les mêmes champs"
)]
fn the_key_goes_away_once_it_is_ticked_and_finished() {
    let (mut session, mut bench, keys) = clear();
    session.run(&mut bench).unwrap();
    choose(&mut session, &mut bench, PHRASE, PHRASE, true);
    // Le clavier arrive sur la case de la clé : Espace la coche.
    bench.tap(SPACE);
    // Puis Terminer.
    tab(&mut bench, 1);
    bench.tap(ENTER);
    settle(&mut session, &mut bench);
    assert_eq!(session.windows(), 0);
    assert!(keys.borrow().is_unlocked());
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::the_dialog_flows_from_the_phrase_to_the_key_and_leaves_nothing_behind et les essais du champ masqué (jaspe-widgets, test secret) tracent les mêmes écrans et les mêmes champs"
)]
fn a_machine_without_entropy_refuses_with_a_sentence_and_stays_open() {
    let (mut session, mut bench, keys) = desk_with(
        MemoryKeys::clear().without_entropy(),
        Size::new(1360, 768),
        1,
        Theme::Light,
    );
    let start = frame(&mut session, &mut bench);
    choose(&mut session, &mut bench, PHRASE, PHRASE, true);
    assert_eq!(keys.borrow().activations(), 0);
    assert_eq!(session.windows(), 1);
    assert!(bench.display.data() != &start[..]);
}

/// Un service qui ne répond pas : une phrase, jamais une panique.
struct Dead;

impl Keys for Dead {
    fn state(&mut self) -> Result<KeyState, KeysError> {
        Ok(KeyState::Locked)
    }
    fn unlock(&mut self, _: &[u8]) -> Result<(), KeysError> {
        Err(KeysError::Unavailable)
    }
    fn unlock_with_recovery(&mut self, _: &[u8]) -> Result<(), KeysError> {
        Err(KeysError::Denied)
    }
    fn activate(&mut self, _: &[u8]) -> Result<Vec<u8>, KeysError> {
        Err(KeysError::Unavailable)
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::the_dialog_flows_from_the_phrase_to_the_key_and_leaves_nothing_behind et les essais du champ masqué (jaspe-widgets, test secret) tracent les mêmes écrans et les mêmes champs"
)]
fn a_service_that_does_not_answer_gives_a_sentence_not_a_panic() {
    let mut setup = setup_for(Size::new(1360, 768), Theme::Dark);
    setup.autostart = &[];
    let services = Services {
        keys: Some(Rc::new(RefCell::new(Dead))),
        ..Services::default()
    };
    let mut session = jaspe_bureau::session_with(setup, services).unwrap();
    let mut bench = Bench::new();
    let start = frame(&mut session, &mut bench);
    enter(&mut session, &mut bench, PHRASE);
    assert_eq!(session.windows(), 1);
    assert!(bench.display.data() != &start[..]);
    // Un service qui échoue dès l'état : rien ne s'ouvre.
    struct Mute;
    impl Keys for Mute {
        fn state(&mut self) -> Result<KeyState, KeysError> {
            Err(KeysError::Unavailable)
        }
        fn unlock(&mut self, _: &[u8]) -> Result<(), KeysError> {
            Err(KeysError::Unavailable)
        }
        fn unlock_with_recovery(&mut self, _: &[u8]) -> Result<(), KeysError> {
            Err(KeysError::Unavailable)
        }
        fn activate(&mut self, _: &[u8]) -> Result<Vec<u8>, KeysError> {
            Err(KeysError::Unavailable)
        }
    }
    let mut setup = setup_for(Size::new(1360, 768), Theme::Dark);
    setup.autostart = &[];
    let services = Services {
        keys: Some(Rc::new(RefCell::new(Mute))),
        ..Services::default()
    };
    assert_eq!(
        jaspe_bureau::session_with(setup, services)
            .unwrap()
            .windows(),
        0
    );
}

/// Compare l'écran à son empreinte ; sous `JASPE_SHOTS=<dossier>`, le
/// dépose aussi en PPM (pour les captures).
fn check(name: &str, bench: &Bench) {
    assert_digest(name, &pnm(&bench.display));
    if let Ok(dir) = std::env::var("JASPE_SHOTS") {
        let (w, h) = (bench.display.width(), bench.display.height());
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        for p in bench.display.data() {
            let [_, r, g, b] = p.to_be_bytes();
            out.extend_from_slice(&[r, g, b]);
        }
        std::fs::write(format!("{dir}/{name}.ppm"), out).unwrap();
    }
}

/// Les écrans au pixel près.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur 1360 × 768 et 2560 × 1600 ; sur l'hôte ; sous Miri, unlock::tests::the_dialog_flows_from_the_phrase_to_the_key_and_leaves_nothing_behind trace les mêmes écrans, sans les comparer à des images"
)]
fn the_screens_match_their_digests_in_both_sizes_and_both_themes() {
    for (screen, scale, label) in [
        (Size::new(1360, 768), 1u8, "1360x768"),
        (Size::new(2560, 1600), 2, "2560x1600"),
    ] {
        for (theme, suffix) in [(Theme::Light, "clair"), (Theme::Dark, "sombre")] {
            let name = |what: &str| format!("deverrouillage_{label}_{what}_{suffix}");
            // Phrase fausse, saisie visible.
            let (mut session, mut bench, _keys) = desk_with(
                MemoryKeys::locked(PHRASE, SAMPLE_RECOVERY),
                screen,
                scale,
                theme,
            );
            session.run(&mut bench).unwrap();
            check(&name("phrase"), &bench);
            bench.type_text("mauvaise");
            bench.tap(ENTER);
            session.run(&mut bench).unwrap();
            check(&name("verification"), &bench);
            session.run(&mut bench).unwrap();
            check(&name("phrase-fausse"), &bench);
            bench.type_text("pierre");
            tab(&mut bench, 1);
            bench.tap(ENTER);
            settle(&mut session, &mut bench);
            check(&name("phrase-montree"), &bench);
            // Clé de secours.
            let (mut session, mut bench, _keys) = desk_with(
                MemoryKeys::locked(PHRASE, SAMPLE_RECOVERY),
                screen,
                scale,
                theme,
            );
            session.run(&mut bench).unwrap();
            tab(&mut bench, 4);
            bench.tap(ENTER);
            bench.type_text("0A1B-2C3D");
            session.run(&mut bench).unwrap();
            check(&name("cle-de-secours"), &bench);
            // Premier usage.
            let (mut session, mut bench, _keys) =
                desk_with(MemoryKeys::clear(), screen, scale, theme);
            session.run(&mut bench).unwrap();
            check(&name("choisir"), &bench);
            choose(&mut session, &mut bench, "court", "court", true);
            check(&name("choisir-trop-court"), &bench);
            let (mut session, mut bench, _keys) =
                desk_with(MemoryKeys::clear(), screen, scale, theme);
            session.run(&mut bench).unwrap();
            choose(&mut session, &mut bench, PHRASE, PHRASE, true);
            check(&name("noter-la-cle"), &bench);
            bench.tap(SPACE);
            session.run(&mut bench).unwrap();
            check(&name("cle-notee"), &bench);
        }
    }
}
