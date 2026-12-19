//! Le curseur matériel : l'image que le bureau donne à une carte
//! graphique est, posée à la place qu'il dit, exactement la flèche qu'il
//! dessine lui-même.

mod common;

use common::{Env, look, screen};
use jaspe_desktop::{CURSOR_SIDE, Look, RawInput};
use jaspe_geom::{Point, Scale, Size};
use jaspe_theme::Theme;
use jaspe_ui::Dir;

const SMALL: Size = Size::new(800, 600);

fn scaled(theme: Theme, k: u8) -> Look {
    Look {
        scale: Some(Scale::new(k).unwrap()),
        ..look(theme, Dir::Ltr)
    }
}

/// Bureau rendu avec son curseur, et le même sans curseur sur lequel on
/// pose l'image du curseur matériel à sa place : identiques au pixel.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend deux bureaux entiers par échelle : plus d'une heure sous Miri ; sur l'hôte ; sous Miri, no_pointer_no_hardware_cursor parcourt Desktop::pointer et jaspe-gpu (tests/output.rs) la forme et la place du curseur matériel"
)]
fn the_hardware_cursor_is_the_drawn_arrow() {
    let env = Env::new();
    for (theme, k) in [(Theme::Light, 1), (Theme::Dark, 2)] {
        let l = scaled(theme, k);
        let size = Size::new(SMALL.width * u32::from(k), SMALL.height * u32::from(k));
        let tip = Point::new(300, 200);

        let mut drawn = env.desktop(size, l);
        drawn.set_cursor(true);
        drawn.handle(RawInput::PointerMove(tip)).unwrap();
        let mut with = screen(size);
        drawn.render(&mut with).unwrap();

        let mut bare = env.desktop(size, l);
        bare.handle(RawInput::PointerMove(tip)).unwrap();
        let mut without = screen(size);
        bare.render(&mut without).unwrap();
        assert_ne!(with.data(), without.data(), "le curseur se voit");

        let at = bare.pointer().expect("pointeur placé");
        let factor = i32::from(k);
        assert_eq!(at, Point::new(tip.x * factor, tip.y * factor));
        let image = bare.cursor_image();
        let side = CURSOR_SIDE as usize;
        assert_eq!(image.len(), side * side);
        assert_eq!(image[0] >> 24, 0xFF, "la pointe est le point actif");
        let width = size.width as usize;
        let mut composed = without.data().to_vec();
        for (i, pixel) in image.iter().enumerate() {
            if pixel >> 24 == 0 {
                continue;
            }
            let x = usize::try_from(at.x).unwrap() + i % side;
            let y = usize::try_from(at.y).unwrap() + i / side;
            composed[y * width + x] = *pixel;
        }
        assert!(composed == with.data(), "échelle {k} : flèche différente");
    }
}

/// Sans pointeur, aucune place pour le curseur matériel.
#[test]
fn no_pointer_no_hardware_cursor() {
    let env = Env::new();
    let mut d = env.desktop(SMALL, look(Theme::Light, Dir::Ltr));
    d.handle(RawInput::PointerMove(Point::new(10, 10))).unwrap();
    assert_eq!(d.pointer(), Some(Point::new(10, 10)));
    d.set_present(jaspe_desktop::Device::Pointer, false)
        .unwrap();
    assert_eq!(d.pointer(), None);
}
