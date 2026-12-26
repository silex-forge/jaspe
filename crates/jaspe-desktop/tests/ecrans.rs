//! Petits écrans : le bureau tient en 800 × 600 quand il est chargé.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod common;

use common::{Env, STONES, click, hold_alt_tab, look, pnm, release_alt, screen, tap_silex};
use jaspe_desktop::{Desktop, Exposure, Mode, WindowSpec};
use jaspe_geom::{Point, Size};
use jaspe_icons::IconId;
use jaspe_raster::{Color, Surface};
use jaspe_testkit::assert_digest;
use jaspe_theme::{Theme, Token, app_palette};
use jaspe_ui::Dir;

const SMALL: Size = Size::new(800, 600);

fn full(d: &mut Desktop<'_, '_>) -> Surface {
    let mut s = screen(d.seat().screen());
    d.damage_all();
    d.render(&mut s).unwrap();
    s
}

/// Un bureau chargé : `n` fenêtres qui demandent plus que l'écran.
fn loaded<'e>(env: &'e Env, theme: Theme, n: usize) -> Desktop<'e, 'static> {
    let mut d = env.desktop(SMALL, look(theme, Dir::Ltr));
    for (name, _, icon) in STONES.iter().cycle().take(n) {
        let id = d
            .open_window(&WindowSpec {
                app: name,
                title: "Un document au nom bien trop long pour sa barre de titre",
                icon: Some(IconId::of(icon)),
                size: Size::new(1000, 800),
                min: Size::new(900, 700),
            })
            .unwrap();
        d.set_exposure(id, Exposure::Shareable);
        // Ni la taille voulue ni la plus petite acceptée ne font sortir la
        // fenêtre de la zone des fenêtres.
        let area = d.seat().stack().area();
        let rect = d.seat().stack().rect(id).unwrap();
        assert!(area.contains_rect(&rect), "{rect:?} hors de {area:?}");
    }
    d
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 800 × 600 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn a_loaded_desktop_fits_a_small_screen() {
    let env = Env::new();
    for (theme, suffix) in [(Theme::Light, "clair"), (Theme::Dark, "sombre")] {
        let mut d = loaded(&env, theme, 14);
        assert_digest(&format!("petit_charge_{suffix}"), &pnm(&full(&mut d)));
        hold_alt_tab(&mut d);
        assert_eq!(d.seat().mode(), Mode::Switcher);
        assert_digest(&format!("petit_selecteur_{suffix}"), &pnm(&full(&mut d)));
        release_alt(&mut d);
        tap_silex(&mut d);
        assert_eq!(d.seat().mode(), Mode::Launcher);
        assert_digest(&format!("petit_lanceur_{suffix}"), &pnm(&full(&mut d)));
    }
}

/// Le panneau ne déborde jamais : les boutons des fenêtres qui ne tiennent
/// pas dans sa hauteur sont cachés et comptés (« +N »).
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 800 × 600 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (tests/desktop.rs) parcourt la même composition"
)]
fn the_panel_never_overflows() {
    let env = Env::new();
    let l = look(Theme::Light, Dir::Ltr);
    let panel = Color::from_argb(app_palette(l.scheme, l.theme).get(Token::Systeme).argb()).argb();
    let mut d = loaded(&env, Theme::Light, 14);
    let hidden = d.panel_hidden();
    assert!(hidden > 0 && hidden < 14, "{hidden}");
    let image = full(&mut d);
    // Sous le compteur, le panneau est nu jusqu'au bord de l'écran : aucun
    // bouton coupé.
    for y in 590..600 {
        for x in 0..55 {
            assert_eq!(image.pixel(x, y), Some(panel), "({x}, {y})");
        }
    }
    // Le dernier bouton montré est entier et répond.
    let shown = 14 - hidden;
    let order: Vec<_> = d.seat().stack().order().to_vec();
    let last = Point::new(28, 8 + 44 * shown as i32 + 36 + 20);
    click(&mut d, last);
    assert_eq!(d.seat().stack().focused(), Some(order[shown - 1]));
    // Dès que tout tient, plus rien n'est caché.
    for id in &order[..hidden + 1] {
        d.close_window(*id).unwrap();
    }
    assert_eq!(d.panel_hidden(), 0);
    // Un panneau trop court pour un seul bouton ne panique pas.
    let mut tiny = env.desktop(Size::new(320, 60), l);
    for (name, _, _) in STONES.iter().take(3) {
        tiny.open_window(&WindowSpec {
            app: name,
            title: "",
            icon: None,
            size: Size::new(100, 100),
            min: Size::new(100, 100),
        })
        .unwrap();
    }
    assert_eq!(tiny.panel_hidden(), 3);
    full(&mut tiny);
}
