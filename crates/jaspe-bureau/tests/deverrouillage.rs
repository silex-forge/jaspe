//! « Déverrouillage » : la fenêtre qui demande la phrase une fois le
//! bureau affiché, tout au clavier ; l'écran au pixel près en 1360 × 768
//! et en 2560 × 1600 à l'échelle 2, en clair et en sombre.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Bench, pnm, setup_for};
use jaspe_bureau::fake::{MemoryFiles, MemoryKeys, SAMPLE_RECOVERY};
use jaspe_bureau::{KeyState, Keys, KeysError, Outcome, Scale, Services, Session};
use jaspe_desktop::{FrameButton, Request};
use jaspe_geom::{Point, Size};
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
    // L'utilisateur laisse passer le délai entre deux essais (31 s).
    bench.time.now = bench.time.now.saturating_add(31_000);
    session.run(bench).unwrap();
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
    // Le troisième : une issue s'ouvre dans sa propre fenêtre.
    for _ in 0..3 {
        session.run(bench).unwrap();
    }
}

/// Rang du dialogue « Sécurité », interne au bureau.
const SECURITY: usize = jaspe_bureau::UNLOCK + 2;

/// Toutes les places des applications prises, le dialogue d'un changement
/// de phrase s'ouvre dans une place gardée au système ; il se ferme, et le
/// bureau ouvre la confirmation.
#[test]
#[cfg_attr(
    miri,
    ignore = "64 fenêtres, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::changing_the_phrase_checks_both_phrases_and_leaves_nothing_behind parcourt la même confirmation"
)]
fn a_changed_phrase_is_confirmed_even_with_every_window_taken() {
    use jaspe_desktop::MAX_WINDOWS;
    for others in [MAX_WINDOWS, 1] {
        let (mut session, mut bench, keys) = desk_with(
            MemoryKeys::unlocked(PHRASE, SAMPLE_RECOVERY),
            Size::new(800, 600),
            1,
            Theme::Dark,
        );
        for _ in 0..others {
            assert!(session.launch(jaspe_bureau::NOTES).unwrap().is_some());
        }
        let dialog = session.launch(SECURITY).unwrap().unwrap();
        for text in [PHRASE, "une phrase neuve", "une phrase neuve"] {
            bench.type_text(text);
            bench.tap(ENTER);
        }
        for _ in 0..4 {
            session.run(&mut bench).unwrap();
        }
        assert!(keys.borrow().phrase_is("une phrase neuve"));
        assert_eq!(session.windows(), others + 1);
        let front = session.desktop().seat().stack().focused();
        assert!(
            front.is_some() && front != Some(dialog),
            "sa propre fenêtre"
        );
        // Entrée : « Terminer ». Un dialogue resté à la saisie ne se
        // fermerait pas.
        bench.tap(ENTER);
        for _ in 0..3 {
            session.run(&mut bench).unwrap();
        }
        assert_eq!(session.windows(), others, "l'issue était là");
        // La demande est rendue : le dialogue suivant change la phrase.
        let again = session.launch(SECURITY).unwrap();
        assert!(again.is_some());
        bench.tap(ENTER);
        for _ in 0..3 {
            session.run(&mut bench).unwrap();
        }
        assert_eq!(
            session.windows(),
            others + 1,
            "un champ vide, pas une issue"
        );
    }
}

/// Silex + L pendant un changement de phrase sans échéance, la surface du
/// système devant : le volume se ferme dans ce tour ; l'issue se lit quand
/// même ensuite, et « Terminer » ne rouvre rien.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::an_outcome_survives_every_window_until_it_is_acknowledged et lock::tests parcourent le même verrou"
)]
fn the_keyboard_locks_during_a_long_operation_and_the_outcome_waits() {
    let (mut session, mut bench, keys) = desk_with(
        MemoryKeys::unlocked(PHRASE, SAMPLE_RECOVERY)
            .slow(6)
            .with_deadline(None),
        Size::new(1360, 768),
        1,
        Theme::Dark,
    );
    session.launch(SECURITY).unwrap().unwrap();
    for text in [PHRASE, "une phrase neuve", "une phrase neuve"] {
        bench.type_text(text);
        bench.tap(ENTER);
    }
    session.run(&mut bench).unwrap();
    session.run(&mut bench).unwrap();
    assert_eq!(keys.borrow().waits(), 1, "partie");
    check("verrou_changement-en-cours", &bench);
    bench.chord(&[0xE3], 0x0F);
    session.run(&mut bench).unwrap();
    assert!(!keys.borrow().is_unlocked(), "fermé pendant la demande");
    // La phrase est demandée par-dessus le dialogue qui attend.
    assert_eq!(session.windows(), 2);
    for _ in 0..8 {
        session.run(&mut bench).unwrap();
    }
    assert_eq!(session.windows(), 2, "la phrase et l'issue");
    check("verrou_issue-et-phrase", &bench);
    // Entrée : « Terminer » ; la phrase reste demandée, le volume fermé.
    bench.tap(ENTER);
    settle(&mut session, &mut bench);
    assert_eq!(session.windows(), 1);
    assert!(!keys.borrow().is_unlocked());
    keys.borrow_mut().set_delay(0);
    enter(&mut session, &mut bench, "une phrase neuve");
    assert!(keys.borrow().is_unlocked());
    assert_eq!(session.windows(), 0);
}

/// Les deux impasses du service, dites en entier dans la fenêtre : il ne
/// répond ni n'abandonne ; il refuse de verrouiller, puis d'ouvrir.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::a_silent_service_is_told_apart_from_a_stuck_one et a_service_that_refuses_both_ways_is_named parcourent les mêmes textes"
)]
fn the_dead_ends_of_the_service_are_told_in_full() {
    let desk = |keys| desk_with(keys, Size::new(1360, 768), 1, Theme::Light);
    let (mut session, mut bench, _keys) = desk(
        MemoryKeys::locked(PHRASE, SAMPLE_RECOVERY)
            .slow(u32::MAX)
            .with_deadline(Some(0)),
    );
    bench.type_text(PHRASE);
    bench.tap(ENTER);
    for _ in 0..4 {
        session.run(&mut bench).unwrap();
    }
    check("verrou_service-muet", &bench);
    let (mut session, mut bench, keys) = desk(MemoryKeys::locked(PHRASE, SAMPLE_RECOVERY));
    keys.borrow_mut().unlock(PHRASE.as_bytes()).unwrap();
    keys.borrow_mut().refuse_lock(Some(KeysError::Denied));
    bench.type_text(PHRASE);
    bench.tap(ENTER);
    settle(&mut session, &mut bench);
    check("verrou_service-refuse-tout", &bench);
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
        Some(250),
        "plus de demande : seulement le relevé de l'état des clés, 250 ms plus tard"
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
    // Le champ a repris le clavier ; le quitter le remasque.
    tab(&mut bench, 1);
    assert!(frame(&mut session, &mut bench) == dots);
}

/// Montrée, la phrase ne le reste ni au verrouillage, ni quand une autre
/// fenêtre prend le clavier ; « Masquer », à la souris, la cache.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::the_show_button_follows_the_field et les essais du champ masqué (jaspe-widgets, test secret) tracent les mêmes champs"
)]
fn a_shown_phrase_is_masked_by_the_lock_and_by_the_mouse() {
    let (mut session, mut bench, _keys) = locked();
    session.run(&mut bench).unwrap();
    bench.type_text("pierre");
    let dots = frame(&mut session, &mut bench);
    let window = session.desktop().seat().stack().focused();
    // Au clavier : Afficher, puis Silex + L sur la fenêtre déjà ouverte.
    tab(&mut bench, 1);
    bench.tap(ENTER);
    let shown = frame(&mut session, &mut bench);
    assert!(shown != dots);
    bench.chord(&[SUPER], L);
    session.run(&mut bench).unwrap();
    assert!(frame(&mut session, &mut bench) == dots, "verrouillage");
    assert_eq!(session.desktop().seat().stack().focused(), window);
    // « Afficher » pressé, Silex + L, relâché dessus : rien ne se montre.
    let button = Point::new(883, 381);
    for lock in [false, true] {
        bench.point_at(button);
        bench.button(true);
        session.run(&mut bench).unwrap();
        if lock {
            bench.chord(&[SUPER], L);
            session.run(&mut bench).unwrap();
        }
        bench.button(false);
        session.run(&mut bench).unwrap();
        // Au même endroit : le survol ne compte pas.
        bench.point_at(Point::new(680, 384));
        if lock {
            // L'appui a mis le clavier sur le bouton : retour au champ.
            bench.chord(&[0xE1], TAB);
        }
        let seen = frame(&mut session, &mut bench);
        assert!(seen == if lock { &dots } else { &shown }[..], "{lock}");
        // Remasqué pour le tour suivant.
        tab(&mut bench, 1);
        bench.chord(&[0xE1], TAB);
        assert!(frame(&mut session, &mut bench) == dots);
    }
    // Un redémarrage du même dialogue ne le remontre pas.
    bench.chord(&[SUPER], L);
    session.run(&mut bench).unwrap();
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

/// Un service lent : la fenêtre ne se fige pas. Pendant l'attente, le
/// bureau tourne (il dit « Vérification… », se réveille dans les 50 ms,
/// ne tient pas le processeur) ; la réponse venue, la fenêtre se ferme.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, polices et atlas entiers ; sur l'hôte ; sous Miri, unlock::tests::a_slow_service_leaves_the_window_alive_and_the_answer_comes_later trace la même attente"
)]
fn a_slow_service_does_not_freeze_the_desktop() {
    let keys = MemoryKeys::locked(PHRASE, SAMPLE_RECOVERY).slow(4);
    let (mut session, mut bench, keys) = desk_with(keys, Size::new(1360, 768), 1, Theme::Dark);
    session.run(&mut bench).unwrap();
    enter(&mut session, &mut bench, PHRASE);
    assert_eq!(keys.borrow().waits(), 1, "la demande est partie");
    assert_eq!(session.windows(), 1, "la réponse n'est pas encore là");
    // L'échéance demandée est proche : le bureau relève la réponse sans
    // tourner à vide (l'heure du banc est figée : on lit l'écart).
    session.run(&mut bench).unwrap();
    let now = bench.time.now;
    let deadline = bench.deadline.expect("une échéance");
    assert!(
        deadline > now && deadline <= now + 50,
        "réveil dans les 50 ms : {now} → {deadline}"
    );
    // L'écran vit : « Vérification… » et un bouton inactif, déjà montrés.
    let waiting = frame(&mut session, &mut bench);
    for _ in 0..6 {
        session.run(&mut bench).unwrap();
    }
    assert_eq!(session.windows(), 0, "la réponse venue, la fenêtre part");
    assert!(keys.borrow().is_unlocked());
    assert!(!waiting.is_empty());
}

/// Un disque de réglages qui ne se lit qu'une fois le volume ouvert, et qui
/// compte ses écritures.
struct LockedDisk {
    keys: Handle,
    bytes: Vec<u8>,
    writes: Rc<std::cell::Cell<u32>>,
}

impl jaspe_reglages::Backend for LockedDisk {
    fn load(&mut self) -> Result<Option<Vec<u8>>, jaspe_reglages::BackendError> {
        if self.keys.borrow().is_unlocked() {
            Ok(Some(self.bytes.clone()))
        } else {
            Err(jaspe_reglages::BackendError)
        }
    }
    fn save(&mut self, bytes: &[u8]) -> Result<(), jaspe_reglages::BackendError> {
        self.writes.set(self.writes.get() + 1);
        self.bytes = bytes.to_vec();
        Ok(())
    }
}

/// Le service des réglages démarre avant la phrase : fichier illisible, les
/// valeurs de départ. Le dialogue ouvre le volume et le service relit son
/// fichier : le thème du fichier s'applique, et le fichier n'est pas réécrit.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, polices et atlas entiers ; sur l'hôte ; sous Miri, jaspe-reglages (test service) parcourt la relecture et unlock::tests le dialogue"
)]
fn the_settings_are_read_again_when_the_volume_opens_without_being_overwritten() {
    use jaspe_reglages::silex::{DESKTOP_SCHEMA, THEME};
    use jaspe_reglages::{Client, Local, Service, Settings, Store, Value};
    let keys = Rc::new(RefCell::new(MemoryKeys::locked(PHRASE, SAMPLE_RECOVERY)));
    // Le fichier dit « clair » ; les valeurs de départ disent « sombre ».
    let saved_choice = "clair";
    let file = format!("# reglages 1\n{THEME}={saved_choice}\n").into_bytes();
    let writes = Rc::new(std::cell::Cell::new(0));
    let disk = LockedDisk {
        keys: keys.clone(),
        bytes: file.clone(),
        writes: writes.clone(),
    };
    let store = Store::new(&[&DESKTOP_SCHEMA]).unwrap();
    let service = Rc::new(RefCell::new(Service::new(store, Some(Box::new(disk)))));
    let client = Rc::new(RefCell::new(Client::new(Local::new(
        service,
        DESKTOP_SCHEMA.owner,
    ))));
    let before = client.borrow_mut().get(THEME).unwrap();
    assert_ne!(
        before,
        Value::Choice(saved_choice.into()),
        "fermé : le départ"
    );

    let mut setup = setup_for(Size::new(1360, 768), Theme::Dark);
    setup.autostart = &[];
    let settings: Rc<RefCell<dyn Settings>> = client.clone();
    let services = Services {
        keys: Some(keys.clone()),
        settings: Some(settings),
        ..Services::default()
    };
    let mut session = jaspe_bureau::session_with(setup, services).unwrap();
    let mut bench = Bench::dense(Size::new(1360, 768), Scale::new(1));
    session.run(&mut bench).unwrap();
    enter(&mut session, &mut bench, PHRASE);
    assert!(keys.borrow().is_unlocked());
    assert_eq!(
        client.borrow_mut().get(THEME).unwrap(),
        Value::Choice(saved_choice.into()),
        "le fichier est relu"
    );
    assert_eq!(writes.get(), 0, "le fichier n'est pas réécrit");
}

/// Le dialogue « Sécurité » (changer la phrase) au pixel près : vide, puis
/// la phrase changée ; il s'ouvre à la hauteur de son contenu.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur 1360 × 768 et 2560 × 1600 ; sur l'hôte ; sous Miri, unlock::tests::changing_the_phrase_checks_both_phrases_and_leaves_nothing_behind trace les mêmes écrans, sans les comparer à des images"
)]
fn the_security_dialog_matches_its_digests_in_both_sizes_and_both_themes() {
    for (screen, scale, label) in [
        (Size::new(1360, 768), 1u8, "1360x768"),
        (Size::new(2560, 1600), 2, "2560x1600"),
    ] {
        for (theme, suffix) in [(Theme::Light, "clair"), (Theme::Dark, "sombre")] {
            let name = |what: &str| format!("securite_{label}_{what}_{suffix}");
            let (mut session, mut bench, keys) = desk_with(
                MemoryKeys::unlocked(PHRASE, SAMPLE_RECOVERY),
                screen,
                scale,
                theme,
            );
            session.run(&mut bench).unwrap();
            session.launch(9).unwrap();
            session.run(&mut bench).unwrap();
            check(&name("changer"), &bench);
            bench.type_text(PHRASE);
            tab(&mut bench, 2);
            bench.type_text("une phrase neuve");
            tab(&mut bench, 1);
            bench.type_text("une phrase neuve");
            bench.tap(ENTER);
            settle(&mut session, &mut bench);
            assert!(keys.borrow().phrase_is("une phrase neuve"));
            // La confirmation s'est ouverte ; la fenêtre de saisie se ferme
            // au tour suivant, et il ne reste qu'une fenêtre « Sécurité ».
            settle(&mut session, &mut bench);
            assert_eq!(session.windows(), 1, "la saisie s'est fermée");
            check(&name("changee"), &bench);
        }
    }
}

/// Silex + L sur un volume sans protection : aucune fenêtre ne se ferme, et
/// celle qui s'ouvre dit que rien n'a été verrouillé ; le service n'a rien
/// reçu.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur 1360 × 768 ; sur l'hôte ; sous Miri, unlock::tests::the_unprotected_screen_says_so_at_every_level trace le même écran"
)]
fn locking_an_unprotected_volume_opens_a_window_that_says_so() {
    let size = Size::new(1360, 768);
    let (mut session, mut bench, keys) = desk_with(MemoryKeys::clear(), size, 1, Theme::Light);
    session.run(&mut bench).unwrap();
    bench.tap(ESCAPE);
    settle(&mut session, &mut bench);
    session.launch(jaspe_bureau::NOTES).unwrap();
    settle(&mut session, &mut bench);
    let before = session.windows();
    for _ in 0..2 {
        bench.chord(&[0xE3], 0x0F); // Silex + L
        settle(&mut session, &mut bench);
        assert_eq!(session.windows(), before + 1, "une seule fenêtre de plus");
    }
    assert!(keys.borrow_mut().state() == Ok(KeyState::Clear));
    if let Ok(path) = std::env::var("JASPE_CAPTURE") {
        std::fs::write(path, pnm(&bench.display).to_binary()).unwrap();
    }
}

/// Une clé neuve à l'écran, toutes les places des applications prises :
/// redemander « Sécurité » ramène devant la fenêtre qui la montre, et elle
/// dit quoi faire ; aucune autre ne s'ouvre, la clé ne change pas.
#[test]
#[cfg_attr(
    miri,
    ignore = "65 fenêtres sur 1360 × 768 ; sur l'hôte ; sous Miri, unlock::tests::a_new_key_waiting_to_be_noted_is_never_replaced parcourt le même refus"
)]
fn a_new_key_brings_its_window_back_instead_of_another() {
    use jaspe_desktop::MAX_WINDOWS;
    let (mut session, mut bench, keys) = clear();
    session.run(&mut bench).unwrap();
    choose(&mut session, &mut bench, PHRASE, PHRASE, true);
    settle(&mut session, &mut bench);
    let shown = session.desktop().seat().stack().focused().unwrap();
    let key = keys.borrow().recovery_text().to_vec();
    assert!(!key.is_empty());
    for _ in 0..MAX_WINDOWS {
        assert!(session.launch(jaspe_bureau::NOTES).unwrap().is_some());
    }
    assert!(session.launch(jaspe_bureau::NOTES).unwrap().is_none());
    assert_eq!(session.launch(SECURITY).unwrap(), Some(shown));
    settle(&mut session, &mut bench);
    assert_eq!(session.desktop().seat().stack().focused(), Some(shown));
    assert_eq!(session.windows(), MAX_WINDOWS + 1);
    assert!(*keys.borrow().recovery_text() == key[..]);
    if let Ok(path) = std::env::var("JASPE_CAPTURE") {
        std::fs::write(path, pnm(&bench.display).to_binary()).unwrap();
    }
}

const FIRST_KEY: &str =
    "0A1B-2C3D-4E5F-6071-8293-A4B5-C6D7-E8F9-0123-4567-89AB-CDEF-FEDC-BA98-7654-3210";
const SECOND_KEY: &str =
    "7777-1111-EEEE-4444-0000-8888-2222-9999-AAAA-3333-CCCC-5555-BBBB-6666-DDDD-FFFF";

/// Un service des clés dont la clé neuve est celle qu'on lui donne : ce qui
/// change d'une clé à l'autre, à l'écran, vient de la clé.
struct Keyed {
    inner: MemoryKeys,
    fresh: &'static str,
}

impl Keys for Keyed {
    fn state(&mut self) -> Result<KeyState, KeysError> {
        self.inner.state()
    }
    fn unlock(&mut self, phrase: &[u8]) -> Result<(), KeysError> {
        self.inner.unlock(phrase)
    }
    fn unlock_with_recovery(&mut self, key: &[u8]) -> Result<(), KeysError> {
        self.inner.unlock_with_recovery(key)
    }
    fn activate(&mut self, phrase: &[u8]) -> Result<Vec<u8>, KeysError> {
        self.inner.activate(phrase)?;
        Ok(self.fresh.as_bytes().to_vec())
    }
    fn new_recovery(&mut self, phrase: &[u8]) -> Result<(Vec<u8>, Outcome), KeysError> {
        let (_, outcome) = self.inner.new_recovery(phrase)?;
        Ok((self.fresh.as_bytes().to_vec(), outcome))
    }
    fn lock(&mut self) -> Result<(), KeysError> {
        self.inner.lock()
    }
}

fn click(bench: &mut Bench, x: i32, y: i32) {
    bench.point_at(jaspe_geom::Point::new(x, y));
    bench.button(true);
    bench.button(false);
}

const SUPER: u8 = 0xE3;
const ALT: u8 = 0xE2;
const L: u8 = 0x0F;
const H: u8 = 0x0B;

/// Ce que l'écran a montré d'une clé neuve jusqu'à « Terminer », avec un
/// verrouillage au milieu.
struct Story {
    /// La clé affichée, puis revenue après la phrase.
    shown: [Vec<u32>; 2],
    /// Chaque image du bureau verrouillé.
    locked: Vec<Vec<u32>>,
    /// L'image d'après « Terminer ».
    done: Vec<u32>,
}

/// Quatre tours, le temps passant : ce que le bureau rouvre de lui-même a
/// son délai.
fn turn(session: &mut Session<'static, 'static>, bench: &mut Bench) -> Vec<u32> {
    for _ in 0..4 {
        bench.time.now = bench.time.now.saturating_add(300);
        session.run(bench).unwrap();
    }
    bench.display.data().to_vec()
}

/// Un bureau dont la prochaine clé sera `fresh`. `protected` : volume déjà
/// protégé, et ouvert ; sinon, en clair.
fn desk_for(
    fresh: &'static str,
    protected: bool,
    screen: Size,
    scale: u8,
    theme: Theme,
) -> (Session<'static, 'static>, Bench) {
    let inner = if protected {
        MemoryKeys::unlocked(PHRASE, SAMPLE_RECOVERY)
    } else {
        MemoryKeys::clear()
    };
    let mut setup = setup_for(screen, theme);
    setup.look.scale = Scale::new(scale);
    setup.autostart = &[];
    let services = Services {
        keys: Some(Rc::new(RefCell::new(Keyed { inner, fresh }))),
        files: Some(Rc::new(RefCell::new(MemoryFiles::sample()))),
        ..Services::default()
    };
    let session = jaspe_bureau::session_with(setup, services).unwrap();
    (session, Bench::dense(screen, Scale::new(scale)))
}

/// Une clé neuve, par Réglages › Sécurité.
fn renew(session: &mut Session<'static, 'static>, bench: &mut Bench) {
    session.launch(jaspe_bureau::SETTINGS).unwrap().unwrap();
    turn(session, bench);
    click(bench, 158, 410);
    turn(session, bench);
    click(bench, 450, 288);
    turn(session, bench);
    bench.type_text(PHRASE);
    bench.tap(ENTER);
}

/// Un bureau qui montre la clé neuve `fresh`, pas encore notée.
/// `rotation` : par Réglages › Sécurité ; sinon, première protection.
fn fresh_key(fresh: &'static str, rotation: bool) -> (Session<'static, 'static>, Bench) {
    let (mut session, mut bench) = desk_for(fresh, rotation, Size::new(1360, 768), 1, Theme::Dark);
    turn(&mut session, &mut bench);
    if rotation {
        renew(&mut session, &mut bench);
    } else {
        choose(&mut session, &mut bench, PHRASE, PHRASE, true);
    }
    (session, bench)
}

/// `crowd` : fenêtres de Notes ouvertes pendant que la clé est affichée ; la
/// confirmation d'arrêt s'ouvre alors aussi.
fn story(fresh: &'static str, rotation: bool, crowd: usize) -> Story {
    let (mut session, mut bench) = fresh_key(fresh, rotation);
    let first = turn(&mut session, &mut bench);
    if crowd > 0 {
        for _ in 0..crowd {
            session.launch(jaspe_bureau::NOTES).unwrap();
        }
        session.launch(jaspe_bureau::UNLOCK + 1).unwrap().unwrap();
        turn(&mut session, &mut bench);
    }
    let held = session.windows();
    // Verrouillé : chaque image compte, celle du tour même comprise, puis
    // tout ce qu'un passant peut toucher.
    let mut locked = Vec::new();
    bench.chord(&[SUPER], L);
    session.run(&mut bench).unwrap();
    locked.push(bench.display.data().to_vec());
    assert_eq!(session.windows(), held, "la clé part, la phrase vient");
    for (hold, key) in [
        (None, ESCAPE),
        (Some(ALT), TAB),
        (None, ENTER),
        (Some(SUPER), H),
        (None, ESCAPE),
        (None, SUPER),
        (None, ESCAPE),
        (None, SPACE),
        (None, ESCAPE),
        (Some(SUPER), L),
    ] {
        match hold {
            Some(held) => bench.chord(&[held], key),
            None => bench.tap(key),
        }
        locked.push(turn(&mut session, &mut bench));
    }
    // La croix du dialogue de phrase, puis de nouveau la phrase.
    let front = session.desktop().seat().stack().focused().unwrap();
    let cross = session
        .desktop()
        .seat()
        .stack()
        .button_rect(front, FrameButton::Close);
    let cross = cross.unwrap();
    click(&mut bench, cross.x0() + 8, cross.y0() + 8);
    locked.push(turn(&mut session, &mut bench));
    bench.chord(&[SUPER], L);
    locked.push(turn(&mut session, &mut bench));
    // La phrase : la clé revient d'elle-même.
    enter(&mut session, &mut bench, PHRASE);
    let again = turn(&mut session, &mut bench);
    if let Ok(path) = std::env::var("JASPE_CAPTURE") {
        std::fs::write(path, pnm(&bench.display).to_binary()).unwrap();
    }
    // Notée, « Terminer » : elle ne revient plus, même après un verrou.
    bench.tap(SPACE);
    tab(&mut bench, 1);
    bench.tap(ENTER);
    turn(&mut session, &mut bench);
    bench.chord(&[SUPER], L);
    turn(&mut session, &mut bench);
    enter(&mut session, &mut bench, PHRASE);
    let done = turn(&mut session, &mut bench);
    Story {
        shown: [first, again],
        locked,
        done,
    }
}

/// Deux clés, la même histoire : tout ce qui diffère à l'écran vient de la
/// clé. Elle s'affiche, revient après la phrase, et **aucun pixel** du bureau
/// verrouillé n'en dépend, ni après « Terminer ».
fn no_locked_pixel_tells_the_key(rotation: bool, crowd: usize) {
    let a = story(FIRST_KEY, rotation, crowd);
    let b = story(SECOND_KEY, rotation, crowd);
    for (i, (a, b)) in a.shown.iter().zip(&b.shown).enumerate() {
        assert!(a != b, "la clé est affichée ({i})");
    }
    assert_eq!(a.locked.len(), b.locked.len());
    for (i, (a, b)) in a.locked.iter().zip(&b.locked).enumerate() {
        assert!(a == b, "image verrouillée {i} : elle dépend de la clé");
    }
    assert!(a.done == b.done, "« Terminer » l'a effacée");
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur 1360 × 768 ; sur l'hôte ; sous Miri, unlock::tests::a_locked_desktop_takes_the_key_away parcourt la même règle"
)]
fn a_locked_screen_never_shows_a_renewed_key() {
    no_locked_pixel_tells_the_key(true, 0);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur 1360 × 768 ; sur l'hôte ; sous Miri, unlock::tests::a_locked_desktop_takes_the_key_away parcourt la même règle"
)]
fn a_locked_screen_never_shows_the_first_key() {
    no_locked_pixel_tells_the_key(false, 0);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "66 fenêtres sur 1360 × 768 ; sur l'hôte ; sous Miri, unlock::tests::a_locked_desktop_takes_the_key_away parcourt la même règle"
)]
fn a_locked_screen_never_shows_the_first_key_with_every_window_taken() {
    no_locked_pixel_tells_the_key(false, jaspe_desktop::MAX_WINDOWS);
}

const SHIFT: u8 = 0xE1;
// Le clavier des essais est français : « q » y est la touche « a » en US.
const Q: u8 = 0x04;

/// Demande l'arrêt ; rend l'image et la hauteur de la fenêtre qui s'ouvre.
fn ask_to_power_off(session: &mut Session<'static, 'static>, bench: &mut Bench) -> (Vec<u32>, u32) {
    bench.chord(&[SUPER, SHIFT], Q);
    let image = turn(session, bench);
    let stack = session.desktop().seat().stack();
    let front = stack.focused().unwrap();
    (image, stack.client_rect(front).unwrap().height())
}

/// L'avis au pixel près, bureau verrouillé après une première protection.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur 1360 × 768 et 2560 × 1600 ; sur l'hôte ; sous Miri, power::tests::a_key_not_written_down_changes_the_question bâtit le même avis, sans le comparer à une image"
)]
fn the_warning_matches_its_digests_in_both_sizes_and_both_themes() {
    for (screen, scale, label) in [
        (Size::new(1360, 768), 1u8, "1360x768"),
        (Size::new(2560, 1600), 2, "2560x1600"),
    ] {
        for (theme, suffix) in [(Theme::Light, "clair"), (Theme::Dark, "sombre")] {
            let (mut session, mut bench) = desk_for(FIRST_KEY, false, screen, scale, theme);
            turn(&mut session, &mut bench);
            choose(&mut session, &mut bench, PHRASE, PHRASE, true);
            turn(&mut session, &mut bench);
            bench.chord(&[SUPER], L);
            turn(&mut session, &mut bench);
            ask_to_power_off(&mut session, &mut bench);
            check(&format!("arret_{label}_cle_{suffix}"), &bench);
        }
    }
}

/// Une clé neuve n'est pas notée : l'arrêt prévient, « Revenir » a le
/// clavier, et seul « Éteindre quand même » éteint. Rend l'image de l'avis.
fn powering_off_warns(fresh: &'static str, rotation: bool, locked: bool) -> Vec<u32> {
    let (mut session, mut bench) = fresh_key(fresh, rotation);
    turn(&mut session, &mut bench);
    if locked {
        bench.chord(&[SUPER], L);
        turn(&mut session, &mut bench);
    }
    let before = session.windows();
    let (image, height) = ask_to_power_off(&mut session, &mut bench);
    assert!(
        height > 160,
        "l'avis, pas la simple confirmation ({height})"
    );
    for back in [ENTER, ESCAPE] {
        bench.tap(back);
        turn(&mut session, &mut bench);
        assert!(bench.requests.is_empty(), "« Revenir » n'éteint rien");
        assert_eq!(session.windows(), before, "l'avis est parti, seul");
        ask_to_power_off(&mut session, &mut bench);
    }
    tab(&mut bench, 1);
    bench.tap(ENTER);
    turn(&mut session, &mut bench);
    assert_eq!(bench.requests, [Request::PowerOff], "quand même");
    image
}

fn the_warning_tells_no_key(rotation: bool) {
    powering_off_warns(FIRST_KEY, rotation, false);
    let a = powering_off_warns(FIRST_KEY, rotation, true);
    let b = powering_off_warns(SECOND_KEY, rotation, true);
    assert!(a == b, "verrouillé, l'avis dépend de la clé");
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur 1360 × 768 ; sur l'hôte ; sous Miri, power::tests::a_key_not_written_down_changes_the_question parcourt la même règle"
)]
fn powering_off_warns_about_a_renewed_key() {
    the_warning_tells_no_key(true);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur 1360 × 768 ; sur l'hôte ; sous Miri, power::tests::a_key_not_written_down_changes_the_question parcourt la même règle"
)]
fn powering_off_warns_about_a_first_key() {
    the_warning_tells_no_key(false);
}

/// Un travail non enregistré retient encore l'arrêt : la clé n'est pas
/// perdue, sa fenêtre refuse toujours de se fermer, et l'arrêt redemandé
/// prévient de nouveau. Notée, la question redevient la simple.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur 1360 × 768 ; sur l'hôte ; sous Miri, power::tests::a_key_not_written_down_changes_the_question parcourt la même règle"
)]
fn a_refused_power_off_keeps_the_key_and_warns_again() {
    let (mut session, mut bench) = desk_for(FIRST_KEY, true, Size::new(1360, 768), 1, Theme::Dark);
    turn(&mut session, &mut bench);
    session.launch(jaspe_bureau::SETTINGS).unwrap().unwrap();
    // Avant la clé : une surface du système garde le clavier.
    session.launch(jaspe_bureau::NOTES).unwrap().unwrap();
    bench.type_text("pas fini");
    bench.tap(ENTER);
    turn(&mut session, &mut bench);
    renew(&mut session, &mut bench);
    turn(&mut session, &mut bench);
    let shown = session.desktop().seat().stack().focused().unwrap();
    ask_to_power_off(&mut session, &mut bench);
    tab(&mut bench, 1);
    bench.tap(ENTER);
    turn(&mut session, &mut bench);
    assert!(bench.requests.is_empty(), "Notes retient l'arrêt");
    // La clé est toujours là, et sa fenêtre ne se ferme pas d'un clic.
    let cross = session
        .desktop()
        .seat()
        .stack()
        .button_rect(shown, FrameButton::Close);
    let cross = cross.unwrap();
    click(&mut bench, cross.x0() + 8, cross.y0() + 8);
    turn(&mut session, &mut bench);
    assert_eq!(session.windows(), 3, "Réglages, Notes et la clé");
    assert!(ask_to_power_off(&mut session, &mut bench).1 > 160);
    bench.tap(ESCAPE);
    turn(&mut session, &mut bench);
    // Notée : la question ordinaire.
    bench.tap(SPACE);
    tab(&mut bench, 1);
    bench.tap(ENTER);
    turn(&mut session, &mut bench);
    assert_eq!(session.windows(), 2, "notée");
    assert_eq!(ask_to_power_off(&mut session, &mut bench).1, 160);
}

/// Verrou et clé de secours : l'écran reçoit chaque image d'un seul lot, et
/// entière (`Bench::present` compare tout l'écran à l'image, `Bench::wait`
/// compte les lots), dès la première après le verrouillage.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768 ; sur l'hôte ; sous Miri, jaspe-desktop parcourt la même composition"
)]
fn the_lock_and_the_key_reach_the_screen_in_one_whole_batch() {
    let (mut session, mut bench) = fresh_key(FIRST_KEY, true);
    let step = |session: &mut Session<'static, 'static>, bench: &mut Bench, what: &str| {
        let (before, image) = (bench.presents, bench.display.data().to_vec());
        bench.time.now += 300;
        session.run(bench).unwrap();
        assert_eq!(bench.presents, before + 1, "{what}");
        assert!(bench.display.data() != image, "{what} : rien n'a changé");
    };
    step(&mut session, &mut bench, "la clé");
    turn(&mut session, &mut bench);
    bench.chord(&[SUPER], L);
    step(&mut session, &mut bench, "la première image du verrou");
    turn(&mut session, &mut bench);
    enter(&mut session, &mut bench, PHRASE);
    turn(&mut session, &mut bench);
    bench.chord(&[SUPER], L);
    step(&mut session, &mut bench, "le verrou, encore");
}
