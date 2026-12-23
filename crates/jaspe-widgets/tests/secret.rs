//! Le champ masqué : ce qui est tapé ne paraît nulle part dans l'arbre
//! sémantique ; `take` le rend et vide le champ.

// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{Env, frame, send};
use jaspe_ui::{Axis, Input, Key, Mods};
use jaspe_widgets::{Alphabet, MAX_PHRASE, MAX_RECOVERY, MAX_SECRET, SecretField, zero};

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

fn typed<'e>(
    env: &'e Env,
    alphabet: Alphabet,
    text: &str,
) -> (jaspe_ui::Ui<'e, 'static>, jaspe_ui::WidgetId) {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let id = SecretField::with(&mut ui, root, "Phrase", "", alphabet).unwrap();
    let mut work = ui.default_work();
    ui.set_focus(Some(id), true, &mut work).unwrap();
    for c in text.chars() {
        send(&mut ui, Input::Text(c));
    }
    (ui, id)
}

#[test]
fn a_phrase_takes_accents_and_backspace_removes_a_whole_letter() {
    let env = Env::new();
    let (mut ui, id) = typed(&env, Alphabet::Phrase, "été à l'ombre\u{7}");
    // Le caractère de contrôle est refusé ; les accents passent.
    assert_eq!(ui.get::<SecretField>(id).unwrap().chars(), 13);
    for _ in 0..13 {
        send(&mut ui, Input::KeyDown(Key::Backspace, Mods::default()));
    }
    assert!(ui.get::<SecretField>(id).unwrap().is_empty());
    let (mut ui, id) = typed(&env, Alphabet::Phrase, "é");
    assert_eq!(ui.get::<SecretField>(id).unwrap().len(), 2);
    send(&mut ui, Input::KeyDown(Key::Backspace, Mods::default()));
    assert!(ui.get::<SecretField>(id).unwrap().is_empty());
    let (mut ui, id) = typed(&env, Alphabet::Phrase, "é");
    assert_eq!(SecretField::take(&mut ui, id).unwrap(), "é".as_bytes());
}

#[test]
fn a_phrase_stops_at_its_size_without_cutting_a_letter() {
    let env = Env::new();
    let (ui, id) = typed(&env, Alphabet::Phrase, &"é".repeat(MAX_PHRASE));
    // 64 lettres de deux octets : la 65e n'entre pas.
    assert_eq!(ui.get::<SecretField>(id).unwrap().len(), MAX_PHRASE);
    let (ui, id) = typed(
        &env,
        Alphabet::Phrase,
        &format!("{}é", "a".repeat(MAX_PHRASE - 1)),
    );
    assert_eq!(ui.get::<SecretField>(id).unwrap().len(), MAX_PHRASE - 1);
}

#[test]
fn a_recovery_key_takes_hexadecimal_dashes_and_spaces_only() {
    let env = Env::new();
    let (ui, id) = typed(&env, Alphabet::Recovery, "0aF9-zz G 12é");
    assert_eq!(ui.get::<SecretField>(id).unwrap().len(), 4 + 1 + 1 + 1 + 2);
    let (ui, id) = typed(&env, Alphabet::Recovery, &"a".repeat(MAX_RECOVERY + 9));
    assert_eq!(ui.get::<SecretField>(id).unwrap().len(), MAX_RECOVERY);
}

#[test]
fn zero_overwrites_every_byte() {
    let mut bytes = *b"phrase";
    zero(&mut bytes);
    assert_eq!(bytes, [0; 6]);
}

/// Masqué, le magasin de textes ne tient que des puces ; montré, la
/// saisie ; de nouveau masqué ou pris, plus rien d'elle.
#[test]
fn the_text_store_holds_the_phrase_only_while_it_is_shown() {
    let env = Env::new();
    let (mut ui, id) = typed(&env, Alphabet::Phrase, "pierre à feu");
    let masked = SecretField::displayed(&ui, id).unwrap();
    assert_eq!(masked, "•".repeat(12).into_bytes());
    SecretField::reveal(&mut ui, id, true);
    assert_eq!(
        SecretField::displayed(&ui, id).unwrap(),
        "pierre à feu".as_bytes()
    );
    SecretField::reveal(&mut ui, id, false);
    assert_eq!(SecretField::displayed(&ui, id).unwrap(), masked);
    SecretField::reveal(&mut ui, id, true);
    assert_eq!(
        SecretField::take(&mut ui, id).unwrap(),
        "pierre à feu".as_bytes()
    );
    assert_eq!(SecretField::displayed(&ui, id).unwrap(), b"");
    assert!(ui.get::<SecretField>(id).unwrap().is_empty());
}

/// Jamais de copie depuis un champ masqué : ni Ctrl+C, ni Ctrl+X, ni
/// Ctrl+A puis copier ne déposent quoi que ce soit au presse-papiers
/// partagé du bureau, et le champ garde ce qu'il a.
#[test]
fn copy_and_cut_never_leave_a_masked_field() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let id = SecretField::add(&mut ui, root, "Phrase secrète", "").unwrap();
    let mut work = ui.default_work();
    ui.set_focus(Some(id), true, &mut work).unwrap();
    for c in "pierre-de-silex".chars() {
        send(&mut ui, Input::Text(c));
    }
    let mut clipboard = jaspe_ui::MemoryClipboard::default();
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    for key in ['a', 'c', 'x'] {
        let mut work = ui.default_work();
        ui.dispatch(
            Input::KeyDown(Key::Char(key), ctrl),
            &mut clipboard,
            &mut work,
        )
        .unwrap();
    }
    assert!(clipboard.text.is_empty(), "rien ne sort d'un champ masqué");
    assert_eq!(
        ui.get::<SecretField>(id).unwrap().len(),
        15,
        "rien n'est coupé"
    );
}
