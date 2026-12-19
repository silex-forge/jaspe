//! Le champ masqué : ce qui est tapé ne paraît nulle part dans l'arbre
//! sémantique ; `take` le rend et vide le champ.

// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{Env, frame, send};
use jaspe_ui::{Axis, Input, Key, Mods};
use jaspe_widgets::{MAX_SECRET, SecretField};

#[test]
fn what_is_typed_shows_only_as_dots_and_take_empties_the_field() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let id = SecretField::add(&mut ui, root, "Phrase secrète", "De 8 à 63 caractères").unwrap();
    let mut work = ui.default_work();
    ui.set_focus(Some(id), true, &mut work).unwrap();
    for c in "pierre-de-silex é".chars() {
        send(&mut ui, Input::Text(c));
    }
    // « é » n'est pas pris : ASCII imprimable seulement.
    assert_eq!(ui.get::<SecretField>(id).unwrap().len(), 16);
    let mut tree = String::new();
    frame(&mut ui, 400, 100);
    ui.write_tree(&mut tree).unwrap();
    assert!(!tree.contains("pierre"), "{tree}");
    assert!(!format!("{:?}", ui.get::<SecretField>(id).unwrap()).contains("pierre"));
    send(&mut ui, Input::KeyDown(Key::Backspace, Mods::default()));
    assert_eq!(SecretField::take(&mut ui, id).unwrap(), b"pierre-de-silex");
    assert!(ui.get::<SecretField>(id).unwrap().is_empty());
    for _ in 0..MAX_SECRET + 10 {
        send(&mut ui, Input::Text('a'));
    }
    assert_eq!(ui.get::<SecretField>(id).unwrap().len(), MAX_SECRET);
}
