//! Non-régression des constats de la deuxième relecture (rendu) : tests
//! de preuve repris et retournés (ils échouaient à 0.21.1).
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::{Env, frame};
use jaspe_geom::{Fixed, Size};
use jaspe_theme::{Theme, Token, font};
use jaspe_ui::{Axis, Content, Kind, Style, Ui};
use jaspe_widgets::Label;

const LONG: &str =
    "Un libellé assez long pour passer à la ligne dans une colonne étroite de la fenêtre";

/// Trois étiquettes en rangée (deux longues, une courte).
fn row<'e>(env: &'e Env, short: &str) -> (Ui<'e, 'static>, [jaspe_ui::WidgetId; 3]) {
    let mut ui = env.ui(Axis::Horizontal);
    let root = ui.root();
    let a = Label::add(&mut ui, root, LONG, font::CORPS, Token::Texte).unwrap();
    let b = Label::add(&mut ui, root, LONG, font::CORPS, Token::Texte).unwrap();
    let c = Label::add(&mut ui, root, short, font::CORPS, Token::Texte).unwrap();
    (ui, [a, b, c])
}

/// C1 : une étiquette repliée remesurée par la mise en page sans être
/// redessinée (style sans effet visible, rectangle arrondi inchangé)
/// garde son texte : l'écran est celui d'une interface neuve.
#[test]
#[cfg_attr(
    miri,
    ignore = "étiquettes repliées : sur l'hôte ; sous Miri, la cause par measuring_a_text_keeps_the_shaping_the_render_draws (jaspe-ui)"
)]
fn c1_wrapped_label_survives_a_relayout_without_repaint() {
    let env = Env::new();
    let (mut ui, [a, ..]) = row(&env, "court");
    let t = ui.get::<Label>(a).unwrap().text();
    const H: u32 = 200;
    // Un seul jeu de caches de glyphes pour tous les rendus.
    let mut rd = env.renderer(420, H, Theme::Light);
    for w in 300..420 {
        let size = Size::new(w, H);
        frame(&mut ui, w, H);
        rd.draw(&mut ui);
        let mut st = Style::new(Kind::Leaf(Content::Measured(t.key())));
        st.max_height = Fixed::from_int(10_000 + w as i32);
        ui.set_style(a, st).unwrap();
        frame(&mut ui, w, H);
        rd.draw(&mut ui);
        assert_eq!(rd.diff_whole(&ui, size), 0, "largeur {w} : rendu entier");
        let (mut fresh, _) = row(&env, "court");
        frame(&mut fresh, w, H);
        assert_eq!(
            rd.diff_whole(&fresh, size),
            0,
            "largeur {w} : interface neuve"
        );
    }
}

/// C1 bis : le texte d'une voisine change, la largeur de l'étiquette longue
/// bouge d'une fraction de pixel, son rectangle reste le même : rien ne
/// se perd.
#[test]
#[cfg_attr(
    miri,
    ignore = "étiquettes repliées : sur l'hôte ; sous Miri, la cause par measuring_a_text_keeps_the_shaping_the_render_draws (jaspe-ui)"
)]
fn c1_sibling_text_change_keeps_the_paragraph() {
    let env = Env::new();
    let (mut ui, [_, _, c]) = row(&env, "i");
    let tc = ui.get::<Label>(c).unwrap().text();
    frame(&mut ui, 360, 200);
    let mut rd = env.renderer(360, 200, Theme::Light);
    rd.draw(&mut ui);
    let samples = [
        "i", "il", "ii", "l", "il.", "i.", "ì", "î", "!", "!!", "i!", ".", ":",
    ];
    for k in 0..60 {
        let s = samples[k % samples.len()].repeat(1 + k / samples.len() % 3);
        ui.set_text(c, tc, s.as_bytes()).unwrap();
        frame(&mut ui, 360, 200);
        rd.draw(&mut ui);
        let (mut fresh, _) = row(&env, &s);
        frame(&mut fresh, 360, 200);
        let mut rf = env.renderer(360, 200, Theme::Light);
        rf.draw_all(&fresh);
        assert_eq!(rd.diff_in(&rf, Size::new(360, 200)), 0, "voisine « {s} »");
    }
}

/// I2 : l'encre d'un texte hors de sa boîte de lignes (marques empilées)
/// est couverte par les dégâts : aucun pixel périmé quand il change.
#[test]
fn i2_ink_outside_the_line_box_is_damaged() {
    let env = Env::new();
    let cases = [
        (format!("Za{}", "\u{0302}".repeat(6)), "Za"),
        (format!("qy{}", "\u{0323}".repeat(6)), "qy"),
        ("fjord".to_owned(), "o"),
    ];
    // Sous Miri, le premier cas (marques au-dessus).
    let n = if cfg!(miri) { 1 } else { cases.len() };
    for (stacked, after) in cases.into_iter().take(n) {
        let mut ui = env.ui(Axis::Vertical);
        let root = ui.root();
        Label::add(&mut ui, root, "titre", font::CORPS, Token::Texte).unwrap();
        let a = Label::add(&mut ui, root, &stacked, font::CORPS, Token::Texte).unwrap();
        Label::add(&mut ui, root, "dessous", font::CORPS, Token::Texte).unwrap();
        let t = ui.get::<Label>(a).unwrap().text();
        frame(&mut ui, 200, 120);
        let mut rd = env.renderer(200, 120, Theme::Light);
        rd.draw(&mut ui);
        ui.set_text(a, t, after.as_bytes()).unwrap();
        frame(&mut ui, 200, 120);
        rd.draw(&mut ui);
        let mut fresh = env.renderer(200, 120, Theme::Light);
        fresh.draw_all(&ui);
        assert_eq!(
            rd.diff_in(&fresh, Size::new(200, 120)),
            0,
            "{stacked:?} : pixels périmés"
        );
    }
}

/// Preuve P14 de la relecture 2, versée : rendu en bandes de hauteurs
/// irrégulières (1, 7, 13, 33, 61 px, chaque bande sur sa surface et ses
/// caches neufs) ≡ rendu entier, au pixel, avec du texte replié, un bouton,
/// un champ mixte et une liste. Sous Miri, la même fenêtre réduite à ses
/// 60 premiers pixels (texte replié et bouton) en deux bandes de 33 et
/// 27 px : chaque bande rastérise à nouveau ses glyphes, c'est le coût
/// dominant (203 s avec des bandes de 13 et 33 px).
#[test]
fn bands_of_irregular_heights_equal_the_whole_render() {
    use jaspe_geom::{Point, Rect, Region};
    use jaspe_icons::IconCache;
    use jaspe_raster::{Color, Surface};
    use jaspe_text::GlyphCache;
    use jaspe_theme::{Scheme, app_palette};
    use jaspe_widgets::{Button, ButtonKind, List, TextField};
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    Label::add(&mut ui, root, LONG, font::CORPS, Token::Texte).unwrap();
    Button::add(&mut ui, root, "Enregistrer", ButtonKind::Primary, false).unwrap();
    TextField::add(
        &mut ui,
        root,
        "Nom",
        "Indice",
        "Factures \u{5e9}\u{5dc}\u{5d5}\u{5dd} 2026",
    )
    .unwrap();
    let rows: Vec<String> = (0..500).map(|i| format!("Fichier {i}")).collect();
    List::add(&mut ui, root, Box::new(rows), false).unwrap();
    let (w, h) = if cfg!(miri) {
        (300u32, 60u32)
    } else {
        (300, 400)
    };
    let cuts: &[u32] = if cfg!(miri) {
        &[33]
    } else {
        &[1, 7, 13, 33, 61]
    };
    frame(&mut ui, w, h);
    let mut whole = env.renderer(w, h, Theme::Dark);
    whole.draw_all(&ui);
    for &cut in cuts {
        let mut y = 0u32;
        let mut diff = 0usize;
        while y < h {
            let bh = cut.min(h - y);
            let mut s = Surface::new(w, bh, Color::from_argb(0xFF12_3456)).unwrap();
            let mut g = GlyphCache::new(1 << 20);
            let mut ic = IconCache::new(1 << 20);
            let mut res = jaspe_ui::Resources {
                palette: app_palette(Scheme::DEFAULT, Theme::Dark),
                glyphs: &mut g,
                icons: &mut ic,
            };
            let mut region = Region::new();
            region.add(Rect::from_ltrb(0, 0, w as i32, h as i32));
            assert_eq!(
                ui.render(&mut s.canvas(), Point::new(0, y as i32), &region, &mut res),
                0
            );
            for j in 0..bh {
                for x in 0..w {
                    let yy = (y + j) as i32;
                    if s.pixel(x as i32, j as i32) != whole.screen.pixel(x as i32, yy) {
                        diff += 1;
                    }
                }
            }
            y += bh;
        }
        assert_eq!(diff, 0, "bandes de {cut} px");
    }
}
