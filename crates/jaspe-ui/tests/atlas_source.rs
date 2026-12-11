//! Source « atlas » du magasin de textes (`--no-default-features --features
//! atlas`, lancé à part par `check.sh`) : face choisie pour chaque style,
//! repli sur la graisse puis sur la première face, sens, budget, compteurs
//! du moteur à zéro.
#![cfg(not(feature = "engine"))]

use jaspe_atlas::{Atlas, BOOT, Layout};
use jaspe_geom::{Fixed, Work};
use jaspe_theme::font::{self, Type};
use jaspe_ui::{Axis, Dir, Fonts, Kind, Style, TextStore, TextStyle, Ui};

fn face(store: &mut TextStore<'_, 'static>, kind: Type, auto: bool) -> usize {
    let style = if auto {
        TextStyle::user(kind)
    } else {
        TextStyle::label(kind)
    };
    let id = store.add(b"Bonjour", style, 0).unwrap();
    let mut work = Work::new(1 << 16);
    store
        .paragraph(id, None, 0, &mut work)
        .unwrap()
        .unwrap()
        .face()
}

fn index(size: u16, weight: u16) -> usize {
    BOOT.face(size, weight).unwrap()
}

#[test]
fn each_style_takes_its_face_or_the_nearest_of_its_weight() {
    let mut s = TextStore::new(Fonts { atlas: &BOOT });
    assert_eq!(face(&mut s, font::CORPS, false), index(14, 400));
    assert_eq!(face(&mut s, font::CORPS_FORT, false), index(14, 600));
    assert_eq!(face(&mut s, font::TITRE, false), index(16, 600));
    // Tailles absentes de l'atlas : première face de la même graisse.
    assert_eq!(face(&mut s, font::LEGENDE, false), index(14, 400));
    assert_eq!(face(&mut s, font::ENTETE, false), index(14, 600));
    // Sans face de la graisse : la première.
    let thin = Atlas {
        faces: &BOOT.faces[..1],
        ..BOOT
    };
    let mut s = TextStore::new(Fonts { atlas: &thin });
    assert_eq!(face(&mut s, font::TITRE, false), 0);
}

#[test]
fn the_store_lays_out_like_the_atlas_and_counts_no_engine_work() {
    let mut s = TextStore::new(Fonts { atlas: &BOOT });
    let text = "Démarrer Silex maintenant".as_bytes();
    let id = s.add(text, TextStyle::label(font::CORPS), 2).unwrap();
    let w = Fixed::from_int(90);
    let mut work = Work::new(1 << 16);
    let p = s.paragraph(id, Some(w), 2, &mut work).unwrap().unwrap();
    let layout = Layout {
        max_width: Some(w),
        max_lines: Some(2),
        rtl: false,
        line_height: Fixed::from_int(20),
    };
    let direct = jaspe_atlas::Paragraph::new(
        &BOOT,
        index(14, 400),
        text,
        &layout,
        &mut Work::new(1 << 16),
    )
    .unwrap();
    assert_eq!(p, &direct);
    assert_eq!(
        (
            s.ink_outlines(),
            s.ink_lookups(),
            s.shaping_resets(),
            s.rewrapped()
        ),
        (0, 0, 0, 0)
    );
    // Une ligne au plus : la suite est élidée.
    let one = s.paragraph(id, Some(w), 1, &mut work).unwrap().unwrap();
    assert_eq!(one.lines().len(), 1);
    let mut tiny = Work::new(2);
    let id2 = s.add(text, TextStyle::label(font::CORPS), 0).unwrap();
    assert!(s.paragraph(id2, None, 0, &mut tiny).unwrap().is_err());
}

#[test]
fn labels_follow_the_interface_direction_and_user_text_stays_left_to_right() {
    let mut ui = Ui::new(
        Fonts { atlas: &BOOT },
        Style::new(Kind::Stack(Axis::Vertical)),
    )
    .unwrap();
    ui.set_direction(Dir::Rtl);
    let label = ui
        .texts_mut()
        .add(b"Silex", TextStyle::label(font::CORPS), 0)
        .unwrap();
    let user = ui
        .texts_mut()
        .add(b"Silex", TextStyle::user(font::CORPS), 0)
        .unwrap();
    let mut work = Work::new(1 << 16);
    let t = ui.texts_mut();
    assert!(
        t.paragraph(label, None, 0, &mut work)
            .unwrap()
            .unwrap()
            .rtl()
    );
    assert!(
        !t.paragraph(user, None, 0, &mut work)
            .unwrap()
            .unwrap()
            .rtl()
    );
}
