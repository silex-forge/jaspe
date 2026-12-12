//! Raccourcis globaux : la touche Silex seule, Alt-Tab, et la règle « un
//! raccourci global n'est jamais livré à l'application ».

use jaspe_testkit::Rng;
use jaspe_ui::{GlobalAction, GlobalKeys, RawKey, Verdict};

const DOWN: bool = true;
const UP: bool = false;

fn swallowed(action: Option<GlobalAction>) -> Verdict {
    Verdict {
        action,
        deliver: false,
    }
}

const PASS: Verdict = Verdict {
    action: None,
    deliver: true,
};

#[test]
fn the_silex_key_alone_toggles_the_launcher_on_release() {
    let mut g = GlobalKeys::new();
    // L'appui ne fait rien (il peut encore devenir un accord).
    assert_eq!(g.key(RawKey::Silex, DOWN), swallowed(None));
    assert!(g.silex_held());
    assert_eq!(
        g.key(RawKey::Silex, UP),
        swallowed(Some(GlobalAction::ToggleLauncher))
    );
    assert!(!g.silex_held());
    // Une seconde frappe demande la même chose : le compositeur ferme.
    g.key(RawKey::Silex, DOWN);
    assert_eq!(
        g.key(RawKey::Silex, UP).action,
        Some(GlobalAction::ToggleLauncher)
    );
    // La répétition automatique de la touche ne change rien.
    g.key(RawKey::Silex, DOWN);
    g.key(RawKey::Silex, DOWN);
    g.key(RawKey::Silex, DOWN);
    assert_eq!(
        g.key(RawKey::Silex, UP).action,
        Some(GlobalAction::ToggleLauncher)
    );
    // Un relâchement sans appui (clavier branché touche enfoncée) : rien.
    assert_eq!(g.key(RawKey::Silex, UP), swallowed(None));
}

#[test]
fn the_silex_key_in_a_chord_does_not_toggle() {
    for other in [
        RawKey::Other,
        RawKey::Tab,
        RawKey::Escape,
        RawKey::Shift,
        RawKey::Alt,
    ] {
        let mut g = GlobalKeys::new();
        g.key(RawKey::Silex, DOWN);
        // Silex+touche est réservé au système : jamais livré.
        assert_eq!(g.key(other, DOWN), swallowed(None), "{other:?}");
        assert_eq!(g.key(other, UP), swallowed(None), "{other:?}");
        assert_eq!(g.key(RawKey::Silex, UP), swallowed(None), "{other:?}");
        // L'accord relâché, la touche seule retrouve son sens.
        g.key(RawKey::Silex, DOWN);
        assert_eq!(
            g.key(RawKey::Silex, UP).action,
            Some(GlobalAction::ToggleLauncher)
        );
    }
    // Silex+Alt+Tab n'est pas un Alt-Tab : le sélecteur ne s'ouvre pas.
    let mut g = GlobalKeys::new();
    g.key(RawKey::Silex, DOWN);
    g.key(RawKey::Alt, DOWN);
    assert_eq!(g.key(RawKey::Tab, DOWN), swallowed(None));
    assert!(!g.switching());
    assert_eq!(g.key(RawKey::Tab, UP), swallowed(None));
    // La répétition automatique de Silex après un accord ne la rend pas
    // « seule » à nouveau.
    let mut g = GlobalKeys::new();
    g.key(RawKey::Silex, DOWN);
    g.key(RawKey::Other, DOWN);
    g.key(RawKey::Other, UP);
    g.key(RawKey::Silex, DOWN);
    assert_eq!(g.key(RawKey::Silex, UP), swallowed(None));
    // Silex+clic (déplacer une fenêtre) n'ouvre pas le lanceur.
    let mut g = GlobalKeys::new();
    g.key(RawKey::Silex, DOWN);
    g.pointer();
    assert_eq!(g.key(RawKey::Silex, UP), swallowed(None));
    // Une touche déjà tenue quand Silex arrive : pas « seule » non plus.
    let mut g = GlobalKeys::new();
    assert_eq!(g.key(RawKey::Alt, DOWN), PASS);
    g.key(RawKey::Silex, DOWN);
    assert_eq!(g.key(RawKey::Silex, UP), swallowed(None));
}

#[test]
fn alt_tab_opens_moves_and_commits_on_release() {
    let mut g = GlobalKeys::new();
    // Alt seul est une touche comme une autre pour l'application.
    assert_eq!(g.key(RawKey::Alt, DOWN), PASS);
    assert!(!g.switching());
    assert_eq!(
        g.key(RawKey::Tab, DOWN),
        swallowed(Some(GlobalAction::SwitcherOpen { backward: false }))
    );
    assert!(g.switching());
    assert_eq!(g.key(RawKey::Tab, UP), swallowed(None));
    assert_eq!(
        g.key(RawKey::Tab, DOWN),
        swallowed(Some(GlobalAction::SwitcherNext))
    );
    g.key(RawKey::Tab, UP);
    // Maj+Tab recule ; Maj n'est pas livrée tant que le sélecteur est là.
    assert_eq!(g.key(RawKey::Shift, DOWN), swallowed(None));
    assert_eq!(
        g.key(RawKey::Tab, DOWN),
        swallowed(Some(GlobalAction::SwitcherPrevious))
    );
    g.key(RawKey::Tab, UP);
    assert_eq!(g.key(RawKey::Shift, UP), swallowed(None));
    // Toute autre touche est avalée pendant le choix.
    assert_eq!(g.key(RawKey::Other, DOWN), swallowed(None));
    assert_eq!(g.key(RawKey::Other, UP), swallowed(None));
    // Relâcher Alt valide.
    assert_eq!(
        g.key(RawKey::Alt, UP),
        swallowed(Some(GlobalAction::SwitcherCommit))
    );
    assert!(!g.switching());
    // Après : tout repasse.
    assert_eq!(g.key(RawKey::Tab, DOWN), PASS);
    assert_eq!(g.key(RawKey::Tab, UP), PASS);
    assert_eq!(g.key(RawKey::Other, DOWN), PASS);
}

#[test]
fn alt_shift_tab_opens_backward() {
    let mut g = GlobalKeys::new();
    assert_eq!(g.key(RawKey::Shift, DOWN), PASS);
    assert_eq!(g.key(RawKey::Alt, DOWN), PASS);
    assert_eq!(
        g.key(RawKey::Tab, DOWN).action,
        Some(GlobalAction::SwitcherOpen { backward: true })
    );
}

#[test]
fn escape_cancels_and_the_late_alt_release_commits_nothing() {
    let mut g = GlobalKeys::new();
    g.key(RawKey::Alt, DOWN);
    g.key(RawKey::Tab, DOWN);
    assert_eq!(
        g.key(RawKey::Escape, DOWN),
        swallowed(Some(GlobalAction::SwitcherCancel))
    );
    assert!(!g.switching());
    // Le Tab encore enfoncé se relâche sans arriver à l'application.
    assert_eq!(g.key(RawKey::Tab, UP), swallowed(None));
    // Alt relâché ensuite : rien à valider.
    assert_eq!(g.key(RawKey::Alt, UP), PASS);
    // Échap hors sélecteur est une touche ordinaire.
    assert_eq!(g.key(RawKey::Escape, DOWN), PASS);
}

#[test]
fn tab_without_alt_and_ordinary_keys_pass_through() {
    let mut g = GlobalKeys::new();
    for k in [RawKey::Tab, RawKey::Other, RawKey::Escape, RawKey::Shift] {
        assert_eq!(g.key(k, DOWN), PASS, "{k:?}");
        assert_eq!(g.key(k, UP), PASS, "{k:?}");
    }
    assert!(!g.switching());
}

#[test]
fn losing_the_keyboard_releases_everything() {
    let mut g = GlobalKeys::new();
    g.key(RawKey::Alt, DOWN);
    g.key(RawKey::Tab, DOWN);
    assert_eq!(g.reset(), Some(GlobalAction::SwitcherCancel));
    assert_eq!(g, GlobalKeys::new());
    assert_eq!(g.reset(), None);
    // Silex tenue puis clavier perdu : le relâchement tardif n'ouvre rien.
    g.key(RawKey::Silex, DOWN);
    g.reset();
    assert_eq!(g.key(RawKey::Silex, UP), swallowed(None));
}

/// Propriété : quelle que soit la suite de touches, une action n'est
/// jamais livrée, la touche Silex ne l'est jamais, et rien ne l'est tant
/// que le sélecteur est ouvert ou que Silex est tenue.
#[test]
fn a_global_shortcut_is_never_delivered() {
    let keys = [
        RawKey::Silex,
        RawKey::Alt,
        RawKey::Shift,
        RawKey::Tab,
        RawKey::Escape,
        RawKey::Other,
    ];
    let mut rng = Rng::from_env(0x51_1e8);
    let mut g = GlobalKeys::new();
    let (mut toggles, mut commits) = (0u32, 0u32);
    for step in 0..if cfg!(miri) { 2_000 } else { 200_000 } {
        if rng.below(50) == 0 {
            g.pointer();
        }
        if rng.below(400) == 0 {
            g.reset();
        }
        let key = keys[usize::try_from(rng.below(6)).unwrap()];
        let pressed = rng.below(2) == 0;
        let before = g;
        let v = g.key(key, pressed);
        if v.action.is_some() {
            assert!(!v.deliver, "pas {step} : {key:?} {pressed} {before:?}");
        }
        if key == RawKey::Silex {
            assert!(!v.deliver, "pas {step}");
        }
        if before.switching() || (before.silex_held() && key != RawKey::Silex) {
            assert!(!v.deliver, "pas {step} : {key:?} {pressed} {before:?}");
        }
        match v.action {
            Some(GlobalAction::ToggleLauncher) => {
                assert!(key == RawKey::Silex && !pressed && !before.switching());
                toggles += 1;
            }
            Some(GlobalAction::SwitcherCommit) => {
                assert!(key == RawKey::Alt && !pressed && before.switching());
                commits += 1;
            }
            Some(GlobalAction::SwitcherOpen { .. }) => {
                assert!(!before.switching() && g.switching());
            }
            Some(GlobalAction::SwitcherNext | GlobalAction::SwitcherPrevious) => {
                assert!(before.switching() && g.switching());
            }
            Some(GlobalAction::SwitcherCancel) => assert!(before.switching() && !g.switching()),
            None => {}
        }
    }
    assert!(toggles > 0 && commits > 0, "la suite a exercé les deux");
}
