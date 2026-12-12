//! Relecture 3 : chaque preuve reprise comme test (rouge avant la
//! correction, vert après). Le rendu est comparé à celui d'une interface
//! neuve construite dans le même état.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::{Env, frame};
use jaspe_geom::{Point, Rect, Region, Size, Work};
use jaspe_icons::IconCache;
use jaspe_raster::{Color, Surface};
use jaspe_text::GlyphCache;
use jaspe_theme::{Scheme, Theme, Token, app_palette, font};
use jaspe_ui::{Axis, Group, Justify, Kind, Resources, Space, Style, Ui, UiError, WidgetId};
use jaspe_widgets::{Button, ButtonKind, Label};

const LONG: &str =
    "Un libellé assez long pour passer à la ligne dans une colonne étroite de la fenêtre";

/// Rendu entier sur un écran neuf ; rend aussi les textes absents du rendu.
fn whole(ui: &Ui<'_, '_>, w: u32, h: u32) -> (Surface, u32) {
    let mut screen = Surface::new(w, h, Color::from_argb(0xFF00_FF00)).unwrap();
    let mut glyphs = GlyphCache::new(1 << 20);
    let mut icons = IconCache::new(1 << 20);
    let mut region = Region::new();
    region.add(Rect::from_ltrb(0, 0, w as i32, h as i32));
    let mut res = Resources {
        palette: app_palette(Scheme::DEFAULT, Theme::Light),
        glyphs: &mut glyphs,
        icons: &mut icons,
    };
    let missing = ui.render(&mut screen.canvas(), Point::ORIGIN, &region, &mut res);
    (screen, missing)
}

/// Pixels qui diffèrent entre deux écrans de même taille.
fn diff(a: &Surface, b: &Surface) -> usize {
    a.data()
        .iter()
        .zip(b.data())
        .filter(|(x, y)| x != y)
        .count()
}

/// Une petite fenêtre ordinaire : deux étiquettes repliées et une rangée
/// de boutons.
fn window(env: &Env) -> (Ui<'_, 'static>, Vec<WidgetId>) {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let mut ids = Vec::new();
    ids.push(Label::add(&mut ui, root, LONG, font::CORPS, Token::Texte).unwrap());
    let mut row = Style::new(Kind::Stack(Axis::Horizontal));
    row.gap = Space::S;
    row.justify = Justify::End;
    let r = ui.add(root, row, Group::default()).unwrap();
    ids.push(r);
    for name in ["Annuler", "Enregistrer", "Fermer"] {
        ids.push(Button::add(&mut ui, r, name, ButtonKind::Normal, false).unwrap());
    }
    ids.push(Label::add(&mut ui, root, LONG, font::CORPS, Token::TexteDoux).unwrap());
    (ui, ids)
}

/// N1 : une image à court de budget à une autre taille de fenêtre, puis
/// retour à la taille d'avant. À **tous** les budgets qui s'épuisent, les
/// rectangles et les pixels sont ceux d'une interface neuve (avant la
/// correction : 21 budgets sur 1 255 laissaient jusqu'à 16 063 pixels
/// faux, l'étiquette gardant le rectangle de l'autre taille).
#[test]
#[cfg_attr(
    miri,
    ignore = "1 255 fenêtres mises en page et dessinées : trop lent sous Miri ; sous Miri, exhausted_at_another_size_then_back_leaves_no_stale_frame et incremental_equals_full_under_random_mutations (jaspe-layout), où est la correction"
)]
fn n1_exhausted_frame_at_another_size_then_back_equals_a_fresh_ui() {
    const A: (u32, u32) = (360, 220);
    const B: (u32, u32) = (250, 300);
    let env = Env::new();
    let (mut fresh, fresh_ids) = window(&env);
    frame(&mut fresh, A.0, A.1);
    let (want, _) = whole(&fresh, A.0, A.1);
    let want_rects: Vec<_> = fresh_ids.iter().map(|&i| fresh.rect(i)).collect();
    let mut exhausted = 0u32;
    for budget in 1..200_000u64 {
        let (mut ui, ids) = window(&env);
        frame(&mut ui, A.0, A.1);
        let mut small = Work::new(budget);
        match ui.frame(Size::new(B.0, B.1), &mut small) {
            Err(UiError::Exhausted) => exhausted += 1,
            Ok(_) => break,
            Err(e) => panic!("{e:?}"),
        }
        // Retour à la taille d'avant, budget entier.
        frame(&mut ui, A.0, A.1);
        let rects: Vec<_> = ids.iter().map(|&i| ui.rect(i)).collect();
        assert_eq!(rects, want_rects, "budget {budget} : rectangles");
        let (got, missing) = whole(&ui, A.0, A.1);
        assert_eq!(missing, 0, "budget {budget}");
        assert_eq!(diff(&got, &want), 0, "budget {budget} : pixels");
    }
    assert!(exhausted >= 3, "{exhausted} budgets épuisés seulement");
}
