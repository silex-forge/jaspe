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

/// Largeur fixe à une fraction de pixel près (24.8).
fn fixed(raw: i32) -> Style {
    Style::new(Kind::Leaf(Content::Fixed {
        width: Fixed::from_raw(raw),
        height: Fixed::from_int(20),
    }))
}

/// C1 : une étiquette repliée remesurée par la mise en page sans être
/// redessinée garde son texte : l'écran est celui d'une interface neuve.
/// La voisine change de largeur d'une fraction de pixel : l'étiquette est
/// remesurée à une largeur que son dessin n'a jamais eue, et son cadre,
/// arrondi au pixel, ne bouge pas. (Avec une seule place de mise en
/// forme, la mesure y prenait celle du dessin.)
#[test]
#[cfg_attr(
    miri,
    ignore = "étiquettes repliées : sur l'hôte ; sous Miri, la cause par measuring_a_text_keeps_the_shaping_the_render_draws (jaspe-ui)"
)]
fn c1_wrapped_label_survives_a_relayout_without_repaint() {
    let env = Env::new();
    let (mut ui, [a, _, c]) = row(&env, "court");
    const H: u32 = 200;
    // Un seul jeu de caches de glyphes pour tous les rendus.
    let mut rd = env.renderer(420, H, Theme::Light);
    // Images où l'étiquette a été remesurée sans changer de frame_rect.
    let mut unmoved = 0;
    for w in (300..420).step_by(5) {
        let size = Size::new(w, H);
        for k in 0..4 {
            let raw = 40 * 256 + (w as i32 * 3 + k * 37) % 256;
            ui.set_style(c, fixed(raw)).unwrap();
            let before = ui.rect(a);
            let stats = frame(&mut ui, w, H);
            rd.draw(&mut ui);
            unmoved += usize::from(k > 0 && stats.laid_out && ui.rect(a) == before);
            assert_eq!(rd.diff_whole(&ui, size), 0, "largeur {w} : rendu entier");
            let (mut fresh, [.., fc]) = row(&env, "court");
            fresh.set_style(fc, fixed(raw)).unwrap();
            frame(&mut fresh, w, H);
            assert_eq!(
                rd.diff_whole(&fresh, size),
                0,
                "largeur {w}, voisine à {raw}/256 px : interface neuve"
            );
        }
    }
    assert!(unmoved >= 48, "le cas visé arrive : {unmoved} fois");
}

/// C1 bis : le texte d'une voisine change, la largeur laissée à
/// l'étiquette longue bouge d'une fraction de pixel, son cadre reste le
/// même : rien ne se perd.
#[test]
#[cfg_attr(
    miri,
    ignore = "étiquettes repliées : sur l'hôte ; sous Miri, la cause par measuring_a_text_keeps_the_shaping_the_render_draws (jaspe-ui)"
)]
fn c1_sibling_text_change_keeps_the_paragraph() {
    let env = Env::new();
    let (mut ui, [a, _, c]) = row(&env, "i");
    let tc = ui.get::<Label>(c).unwrap().text();
    frame(&mut ui, 360, 200);
    let mut rd = env.renderer(360, 200, Theme::Light);
    rd.draw(&mut ui);
    let samples = [
        "i", "il", "ii", "l", "il.", "i.", "ì", "î", "!", "!!", "i!", ".", ":",
    ];
    let mut unmoved = 0;
    for k in 0..60 {
        let s = samples[k % samples.len()].repeat(1 + k / samples.len() % 3);
        let before = ui.rect(a);
        ui.set_text(c, tc, s.as_bytes()).unwrap();
        let stats = frame(&mut ui, 360, 200);
        rd.draw(&mut ui);
        unmoved += usize::from(stats.laid_out && ui.rect(a) == before);
        // L'écran suivi garde les pixels d'un texte perdu tant que rien
        // ne les abîme : le rendu entier, lui, le dit.
        assert_eq!(
            rd.diff_whole(&ui, Size::new(360, 200)),
            0,
            "voisine « {s} » : rendu entier"
        );
        let (mut fresh, _) = row(&env, &s);
        frame(&mut fresh, 360, 200);
        let mut rf = env.renderer(360, 200, Theme::Light);
        rf.draw_all(&fresh);
        assert_eq!(rd.diff_in(&rf, Size::new(360, 200)), 0, "voisine « {s} »");
    }
    println!("C1 bis : étiquette remesurée sans changer de cadre {unmoved} fois sur 60");
    assert!(unmoved >= 1, "le cas visé arrive");
}

/// I2 : l'encre d'un texte hors de sa boîte de lignes (marques empilées)
/// est couverte par les dégâts : aucun pixel périmé quand il change. Et
/// le cas visé arrive : l'emprise du texte déborde de son cadre, et des
/// pixels peints hors du cadre changent avec lui (une emprise ramenée à
/// la boîte de lignes les rognerait au lieu de les laisser périmés).
#[test]
fn i2_ink_outside_the_line_box_is_damaged() {
    let env = Env::new();
    let cases = [
        (format!("Za{}", "\u{0302}".repeat(6)), "Za"),
        (format!("Ae{}", "\u{0301}".repeat(5)), "Ae"),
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
        let (frame_rect, bounds) = (ui.rect(a).unwrap(), ui.bounds(a).unwrap());
        assert!(
            bounds.y0() < frame_rect.y0() || bounds.y1() > frame_rect.y1(),
            "{stacked:?} : emprise {bounds:?} dans le cadre {frame_rect:?}"
        );
        // Sous Miri, l'emprise suffit (un écran de plus y coûte une minute).
        let pixels = !cfg!(miri);
        let mut before = env.renderer(200, 120, Theme::Light);
        if pixels {
            before.draw_all(&ui);
        }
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
        // Pixels hors du cadre que le changement de texte a touchés.
        let mut outside = 0;
        let rows = if pixels { 0..120 } else { 0..0 };
        for y in rows.filter(|y| *y < frame_rect.y0() || *y >= frame_rect.y1()) {
            for x in 0..200 {
                outside += usize::from(before.screen.pixel(x, y) != fresh.screen.pixel(x, y));
            }
        }
        assert!(
            !pixels || outside > 0,
            "{stacked:?} : aucune encre hors du cadre"
        );
    }
}

/// Preuve P14 de la relecture 2, versée : rendu en bandes de hauteurs
/// irrégulières (1, 7, 13, 33, 61 px, chaque bande sur sa surface et ses
/// caches neufs) ≡ rendu entier, au pixel, avec du texte replié, un bouton,
/// un champ mixte et une liste. Sous Miri, la même fenêtre réduite à ses
/// 40 premiers pixels (deux lignes du texte replié) en deux bandes de 27
/// et 13 px : chaque bande rastérise à nouveau ses glyphes, c'est le coût
/// dominant (203 s avec des bandes de 13 et 33 px, jusqu'à 290 s sous
/// charge avec 60 px en bandes de 33 et 27).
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
    // Sous Miri, la liste est sous les pixels rendus : vingt lignes.
    let n = if cfg!(miri) { 20 } else { 500 };
    let rows: Vec<String> = (0..n).map(|i| format!("Fichier {i}")).collect();
    List::add(&mut ui, root, Box::new(rows), false).unwrap();
    let (w, h) = if cfg!(miri) {
        (300u32, 40u32)
    } else {
        (300, 400)
    };
    let cuts: &[u32] = if cfg!(miri) {
        &[27]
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
