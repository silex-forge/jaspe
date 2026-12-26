//! Les réponses d'une question avant une action qui détruit.

// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{Env, send};
use jaspe_ui::{ActionKind, Axis, Input, Key, Mods, WidgetId};
use jaspe_widgets::Confirm;

/// Entrée ou Espace, pressée tant qu'on veut, répond « non » ; il faut Tab
/// pour atteindre l'autre réponse.
#[test]
fn the_safe_answer_has_the_keyboard() {
    let env = Env::new();
    for main in [false, true] {
        let mut ui = env.ui(Axis::Vertical);
        let root = ui.root();
        let answers = Confirm::add(&mut ui, root, "Annuler", "Supprimer", main).unwrap();
        assert_eq!(ui.focused(), Some(answers.safe));
        let mut press = |key| -> Vec<WidgetId> {
            send(&mut ui, Input::KeyDown(key, Mods::NONE));
            let done = ui.drain_actions();
            done.filter(|a| a.kind == ActionKind::Activated)
                .map(|a| a.id)
                .collect()
        };
        for key in [Key::Enter, Key::Enter, Key::Space, Key::Space] {
            assert_eq!(press(key), [answers.safe]);
        }
        assert_eq!(press(Key::Delete), []);
        assert_eq!(press(Key::Tab), []);
        assert_eq!(press(Key::Enter), [answers.danger]);
        ui.remove(answers.row).unwrap();
        assert!(ui.children(root).next().is_none());
    }
}
