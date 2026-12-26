//! L'échelle entière de l'interface : choisie par la plateforme ou déduite
//! de la hauteur de l'écran, appliquée à tout ce que le bureau dessine. Le
//! bureau garde sa géométrie en unités de l'interface ; seuls les pixels
//! qu'il rend et les zones qu'il présente sont multipliés.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Env, SCREEN, look, screen, stones};
use jaspe_desktop::{
    Client, ClientEvent, DesktopTexts, DeviceEvent, Launched, Layout, Look, MAX_SCALE, MIN_SCREEN,
    RawInput, Scale, Screen, Session, Setup, Shell, fit_scale, scale_for,
};
use jaspe_geom::{Point, Rect, Size};
use jaspe_raster::{Color, Pixels, Surface};
use jaspe_theme::{Theme, Token, app_palette};
use jaspe_ui::Dir;

fn scale(k: u8) -> Scale {
    Scale::new(k).unwrap()
}

fn scaled(theme: Theme, k: u8) -> Look {
    Look {
        scale: Some(scale(k)),
        ..look(theme, Dir::Ltr)
    }
}

fn token(l: Look, t: Token) -> u32 {
    Color::from_argb(app_palette(l.scheme, l.theme).get(t).argb()).argb()
}

#[test]
fn the_scale_follows_the_height_of_the_screen() {
    for (height, k) in [
        (0, 1),
        (600, 1),
        (768, 1),
        (1080, 1),
        (1200, 1),
        (1439, 1),
        (1440, 2),
        (1600, 2),
        (1800, 2),
        (2159, 2),
        (2160, 3),
        (2880, 3),
        (16_384, 3),
    ] {
        let wide = Size::new(height * 16 / 10, height);
        assert_eq!(scale_for(wide), scale(k), "hauteur {height}");
    }
    // Un écran haut mais étroit ne descend pas sous le plus petit bureau.
    assert_eq!(scale_for(Size::new(1279, 1800)), scale(1));
    assert_eq!(scale_for(Size::new(1280, 1800)), scale(2));
    assert_eq!(Look::default().scale, None, "déduite par défaut");
}

#[test]
fn a_requested_scale_is_kept_within_what_the_desktop_can_draw() {
    let big = Size::new(3840, 2160);
    assert_eq!(fit_scale(0, big), scale(1));
    assert_eq!(fit_scale(2, big), scale(2));
    assert_eq!(fit_scale(MAX_SCALE, big), scale(MAX_SCALE));
    assert_eq!(fit_scale(8, big), scale(MAX_SCALE));
    assert_eq!(fit_scale(255, big), scale(MAX_SCALE));
    // Jamais moins que le plus petit bureau, en largeur comme en hauteur.
    let at = |w: u32, h: u32, k: u8| fit_scale(k, Size::new(w, h));
    assert_eq!(at(MIN_SCREEN.width * 3, MIN_SCREEN.height * 3, 3), scale(3));
    assert_eq!(
        at(MIN_SCREEN.width * 3 - 1, MIN_SCREEN.height * 3, 3),
        scale(2)
    );
    assert_eq!(
        at(MIN_SCREEN.width * 3, MIN_SCREEN.height * 3 - 1, 3),
        scale(2)
    );
    assert_eq!(at(MIN_SCREEN.width * 2 - 1, 4000, 3), scale(1));
    assert_eq!(at(800, 600, 3), scale(1));
    assert_eq!(at(0, 0, 3), scale(1));
    assert_eq!(at(1920, 1200, 3), scale(3));
    assert_eq!(at(1920, 1200, 2), scale(2));
    // L'échelle choisie par la plateforme est prise telle quelle, bornée
    // à la plus grande ; l'échelle déduite passe par `fit_scale`. Sous
    // Miri, le seul bureau à l'échelle bornée : chaque bureau y coûte
    // une quinzaine de secondes, celui de 200 × 1500 le double, et les
    // deux autres ne passent par aucun autre code que `fit_scale`, vérifié
    // plus haut.
    let env = Env::new();
    if !cfg!(miri) {
        let d = env.desktop(Size::new(300, 200), scaled(Theme::Light, 3));
        assert_eq!((d.scale(), d.screen()), (scale(3), Size::new(100, 66)));
    }
    let d = env.desktop(Size::new(300, 200), scaled(Theme::Light, 8));
    assert_eq!(
        (d.scale(), d.screen()),
        (scale(MAX_SCALE), Size::new(100, 66))
    );
    if !cfg!(miri) {
        let d = env.desktop(Size::new(200, 1500), look(Theme::Light, Dir::Ltr));
        assert_eq!((d.scale(), d.screen()), (scale(1), Size::new(200, 1500)));
    }
}

/// Part des pixels de `big` qui valent celui de `small` dont ils seraient
/// l'agrandissement `k` fois, en millièmes.
fn enlarged(big: &Surface, small: &Surface, k: i32) -> u64 {
    let mut same = 0u64;
    for y in 0..big.height() as i32 {
        for x in 0..big.width() as i32 {
            same += u64::from(big.pixel(x, y) == small.pixel(x / k, y / k));
        }
    }
    same * 1000 / (u64::from(big.width()) * u64::from(big.height()))
}

/// À l'échelle k, la scène garde sa géométrie — mêmes fenêtres aux mêmes
/// places, en unités de l'interface — et tout ce qui est dessiné est
/// multiplié : aplats, pans, traits, panneau, barres de titre, contenu des
/// fenêtres, curseur. Seuls les bords anticrénelés des glyphes, des icônes
/// et les anneaux du fond, rendus plus fins, s'écartent de l'agrandissement
/// au plus proche voisin de la scène à l'échelle 1.
#[test]
#[cfg_attr(
    miri,
    ignore = "scène entière rendue trois fois, jusqu'à 3840 × 2160 ; sur l'hôte ; sous Miri, the_band_left_by_the_scale_is_painted_and_presented compose un bureau à l'échelle"
)]
fn a_scaled_desktop_keeps_its_geometry_and_multiplies_its_pixels() {
    let env = Env::new();
    let (mut plain, ids) = env.scene(look(Theme::Light, Dir::Ltr));
    plain.set_cursor(true);
    let mut small = screen(SCREEN);
    plain.render(&mut small).unwrap();
    for k in [2u8, 3] {
        let l = scaled(Theme::Light, k);
        let (mut d, big_ids) = env.scene(l);
        d.set_cursor(true);
        assert_eq!(d.seat().panel_rect(), plain.seat().panel_rect());
        assert_eq!(d.seat().pointer(), plain.seat().pointer());
        for (a, b) in ids.iter().zip(&big_ids) {
            let (p, s) = (plain.seat().stack(), d.seat().stack());
            assert_eq!(s.rect(*b), p.rect(*a));
            assert_eq!(s.client_rect(*b), p.client_rect(*a));
            // Le tampon de l'application a k fois plus de pixels par côté.
            let size = s.client_rect(*b).unwrap().size();
            let buffer = d.buffer(*b).unwrap();
            assert_eq!(buffer.scale(), scale(k));
            assert_eq!(buffer.logical_size(), size);
            assert_eq!(
                (buffer.width(), buffer.height()),
                (size.width * u32::from(k), size.height * u32::from(k))
            );
        }
        let mut big = screen(scale(k).size(SCREEN));
        let stats = d.render(&mut big).unwrap();
        assert_eq!(
            stats.pixels,
            u64::from(big.width()) * u64::from(big.height())
        );
        assert!(
            big.data().iter().all(|p| *p != 0xFF00_FF00),
            "tout est peint"
        );
        let part = enlarged(&big, &small, i32::from(k));
        assert!(part >= 970, "échelle {k} : {part} ‰ de pixels agrandis");
        // Le texte est rendu à l'échelle, pas agrandi : l'image n'est pas
        // l'agrandissement exact.
        assert!(part < 1000, "échelle {k} : simple agrandissement");
        // Aplats pris au milieu du panneau, d'une barre de titre et d'une
        // zone cliente : multipliés au pixel.
        let n = i32::from(k);
        let term = d.seat().stack().rect(big_ids[1]).unwrap();
        for p in [
            Point::new(4, 300),
            Point::new(term.x0() + 200, term.y0() + 4),
            Point::new(term.x1() - 8, term.y1() - 8),
        ] {
            for (dx, dy) in [(0, 0), (n - 1, n - 1)] {
                assert_eq!(
                    big.pixel(p.x * n + dx, p.y * n + dy),
                    small.pixel(p.x, p.y),
                    "{p:?}"
                );
            }
        }
    }
}

/// Écran qui note ce qu'on lui présente.
struct Recorder {
    size: Size,
    rects: Vec<Rect>,
    frames: Vec<Size>,
}

impl Screen for Recorder {
    fn size(&self) -> Size {
        self.size
    }
    fn present(&mut self, frame: &Pixels<'_>, rects: &[Rect]) {
        self.frames.push(Size::new(frame.width(), frame.height()));
        self.rects.extend_from_slice(rects);
    }
}

/// Les zones présentées sont en pixels de l'écran : celles de l'échelle 1,
/// multipliées ; l'image présentée a toujours la taille de l'écran.
#[test]
fn damage_is_presented_in_pixels_of_the_screen() {
    let env = Env::new();
    // Sous Miri, un seul déplacement du pointeur : chaque rendu y coûte
    // des dizaines de secondes, et le second ne parcourt rien de plus.
    let both = [Point::new(30, 20), Point::new(31, 42)];
    let moves: &[Point] = if cfg!(miri) { &both[..1] } else { &both };
    // Sous Miri, un écran réduit : la CI y a dépassé son plafond de 300 s
    // en 120 × 80 (trois rendus entiers, dont un à l'échelle 2). Le rapport
    // entre les zones des deux échelles ne dépend pas de la taille.
    let units = if cfg!(miri) {
        Size::new(64, 48)
    } else {
        Size::new(120, 80)
    };
    let run = |k: u8| -> Vec<Rect> {
        let device = scale(k).size(units);
        let mut d = env.desktop(device, scaled(Theme::Dark, k));
        d.set_cursor(true);
        let mut out = Recorder {
            size: device,
            rects: Vec::new(),
            frames: Vec::new(),
        };
        d.render(&mut out).unwrap();
        assert_eq!(out.rects, [Rect::from_origin_size(Point::ORIGIN, device)]);
        out.rects.clear();
        for &p in moves {
            d.handle(RawInput::PointerMove(p)).unwrap();
            d.render(&mut out).unwrap();
        }
        assert!(out.frames.iter().all(|f| *f == device), "image de l'écran");
        out.rects
    };
    let plain = run(1);
    assert!(!plain.is_empty());
    // Sous Miri, une seule échelle : l'interprète est lent.
    let scales: &[u8] = if cfg!(miri) { &[2] } else { &[2, 3] };
    for &k in scales {
        let want: Vec<Rect> = plain.iter().map(|r| scale(k).rect(r)).collect();
        assert_eq!(run(k), want, "échelle {k}");
    }
}

/// Un écran qui n'est pas un multiple de l'échelle : la bande qui reste, à
/// droite et en bas, est peinte en `bureau` et présentée avec ce qui la
/// touche — jamais laissée telle que le micrologiciel l'a rendue.
#[test]
fn the_band_left_by_the_scale_is_painted_and_presented() {
    let env = Env::new();
    // Sous Miri, un écran de 81 × 41 unités au lieu de 121 × 81 : deux
    // rendus entiers à l'échelle 2 y coûtaient 199 s dans la CI. Les deux
    // tailles laissent la même bande d'un pixel à droite et en bas, et le
    // pointeur y reste à droite du panneau.
    let (units, clear, corner) = if cfg!(miri) {
        (Size::new(81, 41), Point::new(60, 10), Point::new(80, 40))
    } else {
        (Size::new(121, 81), Point::new(70, 20), Point::new(120, 80))
    };
    let device = Size::new(units.width * 2 + 1, units.height * 2 + 1);
    let w = i32::try_from(device.width).unwrap();
    let h = i32::try_from(device.height).unwrap();
    let l = scaled(Theme::Dark, 2);
    let mut d = env.desktop(device, l);
    assert_eq!((d.scale(), d.screen()), (scale(2), units));
    let mut out = screen(device);
    let stats = d.render(&mut out).unwrap();
    assert_eq!(
        stats.pixels,
        u64::from(device.width) * u64::from(device.height)
    );
    assert!(
        out.data().iter().all(|p| *p != 0xFF00_FF00),
        "tout est peint"
    );
    let band = [
        Point::new(w - 1, 10),
        Point::new(10, h - 1),
        Point::new(w - 1, h - 1),
    ];
    for p in band {
        assert_eq!(out.pixel(p.x, p.y), Some(token(l, Token::Bureau)), "{p:?}");
    }
    // Le thème change : la bande aussi.
    let light = scaled(Theme::Light, 2);
    d.set_look(light).unwrap();
    d.render(&mut out).unwrap();
    for p in band {
        assert_eq!(
            out.pixel(p.x, p.y),
            Some(token(light, Token::Bureau)),
            "{p:?}"
        );
    }
    // Une zone qui ne touche ni le bord droit ni le bas n'emporte rien.
    let mut rec = Recorder {
        size: device,
        rects: Vec::new(),
        frames: Vec::new(),
    };
    d.set_cursor(true);
    d.handle(RawInput::PointerMove(clear)).unwrap();
    d.render(&mut rec).unwrap();
    // Le curseur : 12 × 19 unités, soit 24 × 38 pixels à l'échelle 2.
    let (x, y) = (clear.x * 2, clear.y * 2);
    assert_eq!(rec.rects, [Rect::from_ltrb(x, y, x + 24, y + 38)]);
    d.handle(RawInput::PointerMove(corner)).unwrap();
    d.render(&mut rec).unwrap();
    assert_eq!(
        rec.rects.last(),
        Some(&Rect::from_ltrb(w - 3, h - 3, w, h)),
        "le curseur au coin : jusqu'au bord de l'écran"
    );
}

type Log = Rc<RefCell<Vec<(ClientEvent, Scale, Size, Size)>>>;

/// Application témoin : note chaque événement avec l'échelle et les tailles
/// (unités, pixels) du tampon reçu.
struct Probe(Log);

impl Client for Probe {
    fn exposure(&self) -> jaspe_desktop::Exposure {
        jaspe_desktop::Exposure::Shareable
    }
    fn event(&mut self, event: ClientEvent, buffer: &mut Surface, _look: Look) -> Rect {
        self.0.borrow_mut().push((
            event,
            buffer.scale(),
            buffer.logical_size(),
            Size::new(buffer.width(), buffer.height()),
        ));
        let all = Rect::from_origin_size(Point::ORIGIN, buffer.logical_size());
        buffer.canvas().fill_rect(all, Color::rgb(1, 2, 3));
        all
    }
}

struct Probes(Log);

impl Shell for Probes {
    fn launch(&mut self, _app: usize) -> Option<Launched> {
        Some(Launched {
            app: String::from("Témoin"),
            title: String::new(),
            icon: None,
            size: Size::new(300, 200),
            min: Size::new(120, 80),
            client: Box::new(Probe(Rc::clone(&self.0))),
        })
    }
}

/// La session entière en unités de l'interface : pointeur, taille donnée
/// aux applications ; leur tampon porte l'échelle. Quand elle change,
/// chaque application reçoit un tampon neuf et le redessine.
#[test]
#[cfg_attr(
    miri,
    ignore = "session sur un écran de 2560 × 1440, polices et atlas entiers ; sur l'hôte ; sous Miri, the_band_left_by_the_scale_is_painted_and_presented compose un bureau à l'échelle et damage_is_presented_in_pixels_of_the_screen suit ses zones"
)]
fn a_session_speaks_interface_units_and_hands_scaled_buffers() {
    let env = Env::new();
    let log: Log = Rc::default();
    let auto = look(Theme::Dark, Dir::Ltr);
    let mut s = Session::new(
        env.fonts(),
        env.atlas.clone(),
        Setup {
            screen: Size::new(2560, 1440),
            look: auto,
            layout: Layout::Us,
            autostart: &[0],
        },
        Box::new(stones()),
        Box::new(Probes(Rc::clone(&log))),
        &DesktopTexts::FR,
    )
    .unwrap();
    assert_eq!(s.desktop().scale(), scale(2));
    assert_eq!(s.pointer(), Point::new(640, 360), "milieu, en unités");
    s.feed(DeviceEvent::Motion { dx: 10, dy: -20 }).unwrap();
    assert_eq!(s.pointer(), Point::new(650, 340));
    s.feed(DeviceEvent::Position {
        x: 100,
        y: 100,
        max_x: 100,
        max_y: 100,
    })
    .unwrap();
    assert_eq!(s.pointer(), Point::new(1279, 719), "borné au bureau");
    let unit = Size::new(300, 200);
    let resized = |k: u8| {
        (
            ClientEvent::Resized(unit),
            scale(k),
            unit,
            scale(k).size(unit),
        )
    };
    assert_eq!(log.borrow().first(), Some(&resized(2)));
    let mut out = screen(Size::new(2560, 1440));
    s.render(&mut out).unwrap();
    let client = s
        .desktop()
        .seat()
        .stack()
        .client_rect(*s.desktop().seat().stack().order().last().unwrap());
    let client = client.unwrap();
    let inside = Point::new(client.x0() * 2 + 41, client.y1() * 2 - 41);
    assert_eq!(
        out.pixel(inside.x, inside.y),
        Some(Color::rgb(1, 2, 3).argb())
    );
    // La plateforme impose l'échelle 1 : tampon neuf, tout est redessiné.
    log.borrow_mut().clear();
    s.set_look(Look {
        scale: Some(scale(1)),
        ..auto
    })
    .unwrap();
    assert_eq!(s.desktop().scale(), scale(1));
    assert_eq!(s.desktop().screen(), Size::new(2560, 1440));
    assert_eq!(log.borrow().as_slice(), [resized(1)]);
    s.render(&mut out).unwrap();
    assert!(out.data().iter().all(|p| *p != 0xFF00_FF00));
    let inside = Point::new(client.x0() + 20, client.y1() - 20);
    assert_eq!(
        out.pixel(inside.x, inside.y),
        Some(Color::rgb(1, 2, 3).argb())
    );
    // L'écran change : l'échelle déduite suit, les applications aussi.
    log.borrow_mut().clear();
    s.set_look(auto).unwrap();
    assert_eq!(log.borrow().as_slice(), [resized(2)]);
    log.borrow_mut().clear();
    s.resize(Size::new(1280, 720)).unwrap();
    assert_eq!(
        (s.desktop().scale(), s.desktop().screen()),
        (scale(1), Size::new(1280, 720))
    );
    assert_eq!(log.borrow().as_slice(), [resized(1)]);
    assert!(Rect::from_origin_size(Point::ORIGIN, Size::new(1280, 720)).contains(s.pointer()));
    // Même échelle : aucun tampon refait.
    log.borrow_mut().clear();
    s.resize(Size::new(1366, 768)).unwrap();
    assert_eq!(log.borrow().as_slice(), []);
}

/// Quand l'échelle change, le tampon d'une fenêtre, encore à l'ancienne,
/// n'est pas montré de travers : la fenêtre attend, vide, que son
/// application l'ait redessinée.
#[test]
fn a_buffer_of_another_scale_waits_for_its_application() {
    let env = Env::new();
    // Juste assez d'écran pour que la fenêtre tienne en entier à côté du
    // panneau aux deux échelles : chaque pixel coûte sous Miri.
    let device = Size::new(240, 128);
    let mut d = env.desktop(device, scaled(Theme::Light, 1));
    // Sous Miri, sans logos des pierres : les rendre depuis leur SVG, à
    // chaque échelle, y coûtait plus que le reste ; l'essai ne compte que
    // les pixels de la fenêtre.
    if cfg!(miri) {
        d.set_icon_draw(|_, _, _, _, _, _| {});
    }
    let w = d
        .open_window(&jaspe_desktop::WindowSpec {
            app: "N",
            title: "",
            icon: None,
            size: Size::new(40, 20),
            min: Size::new(40, 20),
        })
        .unwrap();
    let red = Color::from_argb(0xFFFF_0000);
    let fill = |d: &mut jaspe_desktop::Desktop<'_, '_>| {
        let part = Rect::from_ltrb(0, 0, 40, 20);
        d.buffer(w).unwrap().canvas().fill_rect(part, red);
        d.damage_client(w, part);
        // Seul le dégât est rendu : la fenêtre, pas tout l'écran.
        let mut out = screen(device);
        d.render(&mut out).unwrap();
        out
    };
    let reds = |s: &Surface| s.data().iter().filter(|p| **p == red.argb()).count();
    // La fenêtre entière, montée à l'échelle 1. Sous Miri, le tampon est
    // rempli sans être rendu : ce premier rendu de tout l'écran y coûtait
    // une minute, et le tampon à l'ancienne échelle est le même.
    let before = 40 * 20;
    if cfg!(miri) {
        let part = Rect::from_ltrb(0, 0, 40, 20);
        d.buffer(w).unwrap().canvas().fill_rect(part, red);
        d.damage_client(w, part);
    } else {
        assert_eq!(reds(&fill(&mut d)), before);
    }
    d.set_look(scaled(Theme::Light, 2)).unwrap();
    let mut out = screen(device);
    d.damage_all();
    d.render(&mut out).unwrap();
    assert_eq!(reds(&out), 0, "l'ancien tampon n'est pas montré");
    // Redessinée à la nouvelle échelle : quatre pixels pour un.
    assert_eq!(reds(&fill(&mut d)), 4 * before);
}
