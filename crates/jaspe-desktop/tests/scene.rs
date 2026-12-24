//! L'écran décrit en couches (demandes d'Opale OJ-1, OJ-3 et OJ-7), pour le
//! rendu accéléré : le chemin processeur n'en dépend pas.

mod common;

use common::{Env, SCREEN, click, drag_window, hold_alt_tab, look, release_alt, screen, tap_silex};
use jaspe_desktop::{Desktop, Layer, LayerId, RawInput, STRATE, TITLE_BAR, WindowId, WindowSpec};
use jaspe_geom::{Point, Rect, Size};
use jaspe_theme::Theme;
use jaspe_ui::Dir;

fn spec(app: &'static str) -> WindowSpec<'static> {
    WindowSpec {
        app,
        title: "Sans titre",
        icon: None,
        size: Size::new(400, 300),
        min: Size::new(240, 120),
    }
}

fn ids(layers: &[Layer]) -> Vec<LayerId> {
    layers.iter().map(|l| l.id).collect()
}

fn of(layers: &[Layer], id: LayerId) -> &Layer {
    layers.iter().find(|l| l.id == id).expect("couche")
}

/// La fenêtre de la couche, strate comprise, à l'échelle `k`.
fn footprint(d: &Desktop<'_, '_>, id: WindowId, k: i32) -> Rect {
    let r = d.seat().stack().rect(id).unwrap();
    Rect::from_ltrb(r.x0() * k, r.y0() * k, r.x1() * k, (r.y1() + STRATE) * k)
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier, de 90 s à plus de 10 min ; sur l'hôte ; sous Miri, a_small_desktop_composes_the_switcher (tests/desktop.rs) décrit les mêmes couches et tests/seat.rs l'ordre et le refus"
)]
fn the_screen_is_described_back_to_front() {
    let env = Env::new();
    let mut d = env.desktop(SCREEN, look(Theme::Dark, Dir::Ltr));
    let a = d.open_window(&spec("Ardoise")).unwrap();
    let b = d.open_window(&spec("Terminal")).unwrap();
    let layers = d.layers().unwrap();
    assert_eq!(
        ids(&layers),
        [
            LayerId::Wallpaper,
            LayerId::Window(a),
            LayerId::Window(b),
            LayerId::Panel
        ]
    );
    assert_eq!(
        of(&layers, LayerId::Wallpaper).rect,
        Rect::from_ltrb(0, 0, 1280, 720)
    );
    assert_eq!(of(&layers, LayerId::Window(a)).rect, footprint(&d, a, 1));
    // Le panneau, qui porte l'indicateur de confiance, est au système.
    assert!(
        layers
            .iter()
            .all(|l| l.opacity == 255 && l.system == (l.id == LayerId::Panel))
    );
    // Passée devant : mêmes identifiants, autre ordre.
    d.focus_window(a).unwrap();
    let layers = d.layers().unwrap();
    assert_eq!(ids(&layers)[1..3], [LayerId::Window(b), LayerId::Window(a)]);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier, de 90 s à plus de 10 min ; sur l'hôte ; sous Miri, a_small_desktop_composes_the_switcher (tests/desktop.rs) décrit les mêmes couches et tests/seat.rs l'ordre et le refus"
)]
fn overlays_replace_or_cover_the_windows() {
    let env = Env::new();
    let mut d = env.desktop(SCREEN, look(Theme::Dark, Dir::Ltr));
    let a = d.open_window(&spec("Ardoise")).unwrap();
    hold_alt_tab(&mut d);
    let layers = d.layers().unwrap();
    assert_eq!(
        ids(&layers),
        [
            LayerId::Wallpaper,
            LayerId::Window(a),
            LayerId::Panel,
            LayerId::Switcher
        ]
    );
    release_alt(&mut d);
    tap_silex(&mut d);
    let layers = d.layers().unwrap();
    assert_eq!(ids(&layers), [LayerId::Launcher, LayerId::Panel]);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier, de 90 s à plus de 10 min ; sur l'hôte ; sous Miri, a_small_desktop_composes_the_switcher (tests/desktop.rs) décrit les mêmes couches et tests/seat.rs l'ordre et le refus"
)]
fn a_system_surface_is_marked_and_stays_above_the_applications() {
    let env = Env::new();
    let mut d = env.desktop(SCREEN, look(Theme::Dark, Dir::Ltr));
    let a = d.open_window(&spec("Ardoise")).unwrap();
    let s = d.open_system_window(&spec("Silex")).unwrap();
    // Une application ouvre puis réclame le devant : elle reste dessous, et
    // le clavier reste à la surface du système.
    let b = d.open_window(&spec("Terminal")).unwrap();
    d.focus_window(a).unwrap();
    assert_eq!(d.seat().stack().focused(), Some(s));
    let layers = d.layers().unwrap();
    assert_eq!(
        ids(&layers),
        [
            LayerId::Wallpaper,
            LayerId::Window(b),
            LayerId::Window(a),
            LayerId::Window(s),
            LayerId::Panel
        ]
    );
    let marked: Vec<LayerId> = layers.iter().filter(|l| l.system).map(|l| l.id).collect();
    assert_eq!(marked, [LayerId::Window(s), LayerId::Panel]);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier, de 90 s à plus de 10 min ; sur l'hôte ; sous Miri, a_small_desktop_composes_the_switcher (tests/desktop.rs) décrit les mêmes couches et tests/seat.rs l'ordre et le refus"
)]
fn each_layer_says_what_changed_inside_it() {
    let env = Env::new();
    let mut d = env.desktop(SCREEN, look(Theme::Dark, Dir::Ltr));
    let a = d.open_window(&spec("Ardoise")).unwrap();
    let b = d.open_window(&spec("Terminal")).unwrap();
    let whole = |l: &Layer| vec![Rect::from_origin_size(Point::ORIGIN, l.rect.size())];
    // La première description : tout est neuf.
    for l in d.layers().unwrap() {
        assert_eq!(l.damage, whole(&l), "{:?}", l.id);
    }
    assert!(d.layers().unwrap().iter().all(|l| l.damage.is_empty()));
    // L'application redessine un coin : sa couche seule, dans son repère.
    d.damage_client(a, Rect::from_ltrb(10, 20, 30, 40));
    // La zone cliente dans la fenêtre : sous la barre, à l'intérieur du
    // contour.
    let (window, client) = {
        let stack = d.seat().stack();
        (stack.rect(a).unwrap(), stack.client_rect(a).unwrap())
    };
    let (dx, dy) = (client.x0() - window.x0(), client.y0() - window.y0());
    assert_eq!(dy, TITLE_BAR);
    let layers = d.layers().unwrap();
    assert_eq!(
        of(&layers, LayerId::Window(a)).damage,
        [Rect::from_ltrb(10, 20, 30, 40).translate(dx, dy)]
    );
    assert!(
        layers
            .iter()
            .all(|l| l.id == LayerId::Window(a) || l.damage.is_empty())
    );
    // Passer devant change les deux fenêtres qui changent d'état, rien d'autre.
    d.focus_window(a).unwrap();
    let layers = d.layers().unwrap();
    for id in [a, b] {
        let l = of(&layers, LayerId::Window(id));
        assert_eq!(l.damage, whole(l));
    }
    assert!(of(&layers, LayerId::Wallpaper).damage.is_empty());
    // Après un rendu processeur, la description repart de tout ; après une
    // description, le rendu processeur repeint tout l'écran.
    let mut out = screen(SCREEN);
    d.render(&mut out).unwrap();
    assert!(d.layers().unwrap().iter().all(|l| l.damage == whole(l)));
    let stats = d.render(&mut out).unwrap();
    assert_eq!(stats.pixels, 1280 * 720);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier, de 90 s à plus de 10 min ; sur l'hôte ; sous Miri, a_small_desktop_composes_the_switcher (tests/desktop.rs) décrit les mêmes couches et tests/seat.rs l'ordre et le refus"
)]
fn the_drawn_cursor_is_the_topmost_layer() {
    let env = Env::new();
    let mut d = env.desktop(SCREEN, look(Theme::Dark, Dir::Ltr));
    d.open_system_window(&spec("Silex")).unwrap();
    d.set_cursor(true);
    d.handle(RawInput::PointerMove(Point::new(400, 200)))
        .unwrap();
    let layers = d.layers().unwrap();
    let top = layers.last().unwrap();
    assert_eq!((top.id, top.system), (LayerId::Cursor, true));
    assert_eq!(top.rect, Rect::from_ltrb(400, 200, 412, 219));
    // Au coin de l'écran, il déborde : son rectangle reste entier.
    d.handle(RawInput::PointerMove(Point::new(1279, 719)))
        .unwrap();
    let layers = d.layers().unwrap();
    assert_eq!(
        layers.last().unwrap().rect,
        Rect::from_ltrb(1279, 719, 1291, 738)
    );
}

/// Une invite du système et le sélecteur ne se montrent jamais ensemble :
/// aucun pixel d'application (les aperçus) au-dessus de l'invite, dans la
/// description en couches comme dans l'image du processeur.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier, de 90 s à plus de 10 min ; sur l'hôte ; sous Miri, a_small_desktop_composes_the_switcher (tests/desktop.rs) décrit les mêmes couches et tests/seat.rs l'ordre et le refus"
)]
fn no_overlay_is_ever_composed_over_a_system_surface() {
    let env = Env::new();
    let mut d = env.desktop(SCREEN, look(Theme::Dark, Dir::Ltr));
    let a = d.open_window(&spec("Ardoise")).unwrap();
    // Un sélecteur ouvert avant l'invite se ferme avec elle.
    hold_alt_tab(&mut d);
    let s = d.open_system_window(&spec("Silex")).unwrap();
    let expected = [
        LayerId::Wallpaper,
        LayerId::Window(a),
        LayerId::Window(s),
        LayerId::Panel,
    ];
    assert_eq!(ids(&d.layers().unwrap()), expected);
    release_alt(&mut d);
    let image = |d: &mut Desktop<'_, '_>| {
        let mut out = screen(SCREEN);
        d.damage_all();
        d.render(&mut out).unwrap();
        out
    };
    let before = image(&mut d);
    hold_alt_tab(&mut d);
    assert_eq!(ids(&d.layers().unwrap()), expected);
    assert!(image(&mut d).data() == before.data(), "Alt-Tab se voit");
    release_alt(&mut d);
    tap_silex(&mut d);
    assert_eq!(ids(&d.layers().unwrap()), expected);
    assert!(image(&mut d).data() == before.data(), "le lanceur se voit");
    // Le bouton-logo du panneau suit la même règle.
    click(&mut d, Point::new(28, 28));
    assert_eq!(ids(&d.layers().unwrap()), expected);
}

/// Une couche qui déborde de l'écran garde son rectangle entier : ce qui a
/// changé hors de l'écran est dit, et se verra quand elle reviendra.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier, de 90 s à plus de 10 min ; sur l'hôte ; sous Miri, a_small_desktop_composes_the_switcher (tests/desktop.rs) décrit les mêmes couches et tests/seat.rs l'ordre et le refus"
)]
fn a_layer_keeps_its_whole_rectangle_off_the_screen() {
    let env = Env::new();
    // 1281 × 801 à l'échelle 2 : une bande d'un pixel reste hors du bureau.
    let odd = Size::new(1281, 801);
    let mut l = look(Theme::Dark, Dir::Ltr);
    l.scale = Some(jaspe_desktop::Scale::new(2).unwrap());
    for (size, look, k) in [(SCREEN, look(Theme::Dark, Dir::Ltr), 1), (odd, l, 2)] {
        let mut d = env.desktop(size, look);
        let a = d.open_window(&spec("Ardoise")).unwrap();
        let home = d.seat().stack().rect(a).unwrap().origin();
        let right = d.screen().width.cast_signed();
        d.layers().unwrap();
        drag_window(&mut d, a, Point::new(right - 200, home.y + 40));
        d.layers().unwrap();
        let layers = d.layers().unwrap();
        assert_eq!(of(&layers, LayerId::Window(a)).rect, footprint(&d, a, k));
        // L'application redessine toute sa zone, en partie hors de l'écran.
        d.damage_client(a, Rect::from_ltrb(0, 0, 398, 100));
        let layers = d.layers().unwrap();
        let damage = &of(&layers, LayerId::Window(a)).damage;
        assert_eq!(damage.iter().map(|r| r.x1()).max(), Some(399 * k));
        drag_window(&mut d, a, home);
        let layers = d.layers().unwrap();
        let back = of(&layers, LayerId::Window(a));
        assert_eq!(back.rect, footprint(&d, a, k));
        assert!(back.damage.is_empty(), "déplacée, pas changée");
    }
}
