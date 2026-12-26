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
    let masked = SecretField::displayed(&ui, id).unwrap().to_vec();
    assert_eq!(masked, "•".repeat(12).into_bytes());
    SecretField::reveal(&mut ui, id, true);
    assert_eq!(
        SecretField::displayed(&ui, id).unwrap(),
        "pierre à feu".as_bytes()
    );
    SecretField::reveal(&mut ui, id, false);
    assert_eq!(SecretField::displayed(&ui, id).unwrap(), masked.as_slice());
    SecretField::reveal(&mut ui, id, true);
    assert_eq!(
        SecretField::take(&mut ui, id).unwrap(),
        "pierre à feu".as_bytes()
    );
    assert_eq!(SecretField::displayed(&ui, id).unwrap(), b"");
    assert!(ui.get::<SecretField>(id).unwrap().is_empty());
}

/// Montrée, la saisie est mise en forme (glyphes, lignes) et la mise en forme
/// est gardée avec le texte ; masquée ou prise, aucune n'en reste.
#[test]
fn what_the_layout_keeps_of_a_shown_phrase_is_dropped_with_it() {
    let env = Env::new();
    let (mut ui, id) = typed(&env, Alphabet::Phrase, "MOTIF-DISTINCTIF");
    SecretField::reveal(&mut ui, id, true);
    frame(&mut ui, 400, 100);
    assert!(
        SecretField::shapes_kept(&ui, id) > 0,
        "mise en forme gardée"
    );
    SecretField::reveal(&mut ui, id, false);
    assert_eq!(SecretField::shapes_kept(&ui, id), 0, "masqué : effacée");
    SecretField::reveal(&mut ui, id, true);
    frame(&mut ui, 400, 100);
    assert!(SecretField::shapes_kept(&ui, id) > 0);
    let taken = SecretField::take(&mut ui, id).unwrap();
    jaspe_widgets::wipe(&mut { taken });
    assert_eq!(SecretField::shapes_kept(&ui, id), 0, "pris : effacée");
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

const MOTIF: &str = "MOTIF-DISTINCTIF";

/// Pendant la frappe d'une saisie montrée, chaque caractère remplace la mise
/// en forme du précédent : l'ancienne est effacée en tombant (un `Drop` sur
/// la mise en forme), pas seulement celles que `scrub` trouve à la fin.
#[test]
fn every_layout_replaced_while_typing_a_shown_phrase_is_wiped() {
    let env = Env::new();
    let (mut ui, id) = typed(&env, Alphabet::Phrase, "");
    SecretField::reveal(&mut ui, id, true);
    frame(&mut ui, 400, 100);
    jaspe_wipe::witness::reset();
    let more = "pierre-de-silex";
    for c in more.chars() {
        send(&mut ui, Input::Text(c));
        frame(&mut ui, 400, 100);
    }
    // Chaque préfixe de la saisie a été mis en forme puis lâché : la liste
    // de glyphes du préfixe de k caractères pèse k fois celle d'un seul.
    // Un autre appelant de `wipe_pod` ne produit pas cette progression.
    let sizes = jaspe_wipe::witness::pod_sizes();
    let one = sizes.iter().copied().filter(|b| *b > 0).min().unwrap();
    for k in 1..more.len() {
        assert!(
            sizes.contains(&one.saturating_mul(k)),
            "préfixe de {k} caractères non effacé (tailles vues : {sizes:?})"
        );
    }
}

/// Le texte du magasin est réservé à sa taille maximale à la création : la
/// frappe, montrée ou masquée, ne le déplace jamais (une réallocation
/// laisserait une copie en clair du préfixe dans le tas libéré).
#[test]
fn the_displayed_text_never_moves_while_typing() {
    let env = Env::new();
    let (mut ui, id) = typed(&env, Alphabet::Phrase, "");
    let at = SecretField::displayed(&ui, id).unwrap().as_ptr();
    for shown in [false, true] {
        SecretField::reveal(&mut ui, id, shown);
        for c in "une phrase assez longue pour dépasser les petites capacités".chars() {
            send(&mut ui, Input::Text(c));
            assert_eq!(SecretField::displayed(&ui, id).unwrap().as_ptr(), at);
        }
        frame(&mut ui, 400, 100);
    }
}

/// Au-delà de la réserve, la saisie est refusée : le texte montré garde sa
/// place, sa longueur ne dépasse jamais ce qui a été réservé.
#[test]
fn typing_or_pasting_past_the_reserve_is_refused_not_reallocated() {
    let env = Env::new();
    let (mut ui, id) = typed(&env, Alphabet::Phrase, "");
    let at = SecretField::displayed(&ui, id).unwrap().as_ptr();
    let room = jaspe_widgets::MAX_PHRASE.saturating_mul(3);
    for shown in [false, true] {
        SecretField::reveal(&mut ui, id, shown);
        for _ in 0..jaspe_widgets::MAX_PHRASE.saturating_mul(2) {
            send(&mut ui, Input::Text('é'));
        }
        let shown_text = SecretField::displayed(&ui, id).unwrap();
        assert!(shown_text.len() <= room, "{} > {room}", shown_text.len());
        assert_eq!(shown_text.as_ptr(), at, "le texte n'a pas bougé");
    }
}

/// Un champ retiré de l'interface (bascule phrase ↔ clé de secours,
/// reconstruction) et une interface détruite (fermeture de la fenêtre) ne
/// lâchent pas la saisie montrée : le texte du magasin est effacé, en plus du
/// tampon du champ (deux effacements voient le motif).
#[test]
fn a_removed_field_and_a_dropped_ui_wipe_the_shown_phrase() {
    let env = Env::new();
    let (mut ui, id) = typed(&env, Alphabet::Phrase, MOTIF);
    SecretField::reveal(&mut ui, id, true);
    frame(&mut ui, 400, 100);
    jaspe_wipe::witness::reset();
    ui.remove(id).unwrap();
    assert!(
        jaspe_wipe::witness::count(MOTIF.as_bytes()) >= 2,
        "retiré : tampon du champ et texte du magasin"
    );
    let (mut ui, id) = typed(&env, Alphabet::Phrase, MOTIF);
    SecretField::reveal(&mut ui, id, true);
    frame(&mut ui, 400, 100);
    jaspe_wipe::witness::reset();
    drop(ui);
    assert!(
        jaspe_wipe::witness::count(MOTIF.as_bytes()) >= 2,
        "détruite : tampon du champ et texte du magasin"
    );
}

/// Montré, le champ l'est tant qu'il a le clavier : il se remasque quand le
/// clavier passe à un autre ou à personne, quand il devient inactif, quand on
/// prend sa saisie et quand toute la fenêtre est interrompue ; sans le
/// clavier, il ne se montre pas.
#[test]
fn a_shown_field_masks_itself_when_it_loses_the_keyboard() {
    let env = Env::new();
    let (mut ui, id) = typed(&env, Alphabet::Phrase, "pierre à feu");
    let root = ui.root();
    let other = SecretField::add(&mut ui, root, "Autre", "").unwrap();
    let dots = "•".repeat(12).into_bytes();
    let focus = |ui: &mut jaspe_ui::Ui<'_, '_>, to| {
        let mut work = ui.default_work();
        ui.set_focus(to, true, &mut work).unwrap();
    };
    type Stop = fn(&mut jaspe_ui::Ui<'_, '_>, jaspe_ui::WidgetId, jaspe_ui::WidgetId);
    let stops: [(&str, Stop); 5] = [
        ("un autre champ", |ui, _, other| {
            let mut work = ui.default_work();
            ui.set_focus(Some(other), true, &mut work).unwrap();
        }),
        ("personne", |ui, _, _| {
            let mut work = ui.default_work();
            ui.set_focus(None, true, &mut work).unwrap();
        }),
        ("Tab", |ui, _, _| {
            send(ui, Input::KeyDown(Key::Tab, Mods::default()));
        }),
        ("inactif", |ui, id, _| {
            ui.set_disabled(id, true).unwrap();
            frame(ui, 400, 100);
            ui.set_disabled(id, false).unwrap();
        }),
        ("fenêtre interrompue", |ui, _, _| SecretField::mask_all(ui)),
    ];
    for (what, stop) in stops {
        focus(&mut ui, Some(id));
        SecretField::reveal(&mut ui, id, true);
        frame(&mut ui, 400, 100);
        assert!(SecretField::any_revealed(&ui), "{what}");
        stop(&mut ui, id, other);
        assert!(!SecretField::any_revealed(&ui), "{what}");
        assert_eq!(SecretField::displayed(&ui, id).unwrap(), dots, "{what}");
        // Inactif, il a été redessiné : la forme gardée est celle des points.
        let redrawn = usize::from(what == "inactif");
        assert_eq!(SecretField::shapes_kept(&ui, id), redrawn, "{what}");
        focus(&mut ui, Some(id));
        assert_eq!(SecretField::displayed(&ui, id).unwrap(), dots, "{what}");
    }
    focus(&mut ui, Some(other));
    SecretField::reveal(&mut ui, id, true);
    assert!(!SecretField::any_revealed(&ui), "sans le clavier");
    focus(&mut ui, Some(id));
    SecretField::reveal(&mut ui, id, true);
    drop(SecretField::take(&mut ui, id));
    send(&mut ui, Input::Text('a'));
    assert_eq!(SecretField::displayed(&ui, id).unwrap(), "•".as_bytes());
}

/// Vidé, un champ montré se remasque : la saisie suivante est masquée.
#[test]
fn an_emptied_field_masks_itself() {
    let env = Env::new();
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    let (mut ui, id) = typed(&env, Alphabet::Phrase, "ab");
    for keys in [&[ctrl][..], &[Mods::default(), Mods::default()]] {
        SecretField::reveal(&mut ui, id, true);
        assert!(SecretField::any_revealed(&ui));
        for mods in keys {
            send(&mut ui, Input::KeyDown(Key::Backspace, *mods));
        }
        assert!(!SecretField::any_revealed(&ui));
        send(&mut ui, Input::Text('a'));
        send(&mut ui, Input::Text('b'));
        assert_eq!(SecretField::displayed(&ui, id).unwrap(), "••".as_bytes());
    }
}
