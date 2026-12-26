//! Le bureau dessiné : décorations selon la charte, panneau, lanceur et
//! sélecteur, zones abîmées présentées à un écran abstrait.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod common;

use common::{
    Env, SCREEN, click, drag_window, hold_alt_tab, key, look, pnm, release_alt, screen, tap_silex,
};
use jaspe_desktop::{
    ClientEvent, Desktop, DesktopError, DesktopEvent, Exposure, FrameButton, LayerId, Look,
    MAX_WINDOWS, Mode, RawInput, Screen, WindowId, WindowSpec,
};
use jaspe_geom::{Point, Rect, Size};
use jaspe_raster::{Color, Pixels, Surface};
use jaspe_testkit::{Rng, assert_digest};
use jaspe_theme::{Theme, Token, app_palette};
use jaspe_ui::{Button as Mouse, Dir, Input, Key, Mods, RawKey};

fn light() -> Look {
    look(Theme::Light, Dir::Ltr)
}

fn token(l: Look, t: Token) -> u32 {
    Color::from_argb(app_palette(l.scheme, l.theme).get(t).argb()).argb()
}

fn spec(app: &'static str, w: u32, h: u32) -> WindowSpec<'static> {
    WindowSpec {
        app,
        title: "Sans titre",
        icon: None,
        size: Size::new(w, h),
        min: Size::new(240, 120),
    }
}

fn events(d: &mut Desktop<'_, '_>) -> Vec<DesktopEvent> {
    d.drain().collect()
}

/// Rendu entier du bureau dans son état courant, sur un écran neuf.
fn full(d: &mut Desktop<'_, '_>) -> Surface {
    let mut s = screen(d.seat().screen());
    d.damage_all();
    d.render(&mut s).unwrap();
    s
}

/// Écran qui compte ce qu'on lui présente.
struct Counting {
    surface: Surface,
    /// Un élément par appel.
    presented: Vec<Vec<Rect>>,
}

impl Screen for Counting {
    fn size(&self) -> Size {
        self.surface.size()
    }
    fn present(&mut self, frame: &Pixels<'_>, rects: &[Rect]) {
        self.presented.push(rects.to_vec());
        self.surface.present(frame, rects);
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rend un écran de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer parcourt les mêmes chemins"
)]
fn the_first_render_presents_everything_then_nothing() {
    let env = Env::new();
    let mut d = env.desktop(SCREEN, light());
    let mut s = Counting {
        surface: screen(SCREEN),
        presented: Vec::new(),
    };
    let first = d.render(&mut s).unwrap();
    assert_eq!(
        first.pixels,
        u64::from(SCREEN.width) * u64::from(SCREEN.height)
    );
    assert!(s.surface.data().iter().all(|p| *p != 0xFF00_FF00));
    // Une image, un appel.
    assert_eq!(s.presented, [[Rect::from_ltrb(0, 0, 1280, 720)]]);
    // Le panneau côté début, le fond du bureau ailleurs.
    let l = light();
    assert_eq!(s.surface.pixel(4, 700), Some(token(l, Token::Systeme)));
    assert_eq!(s.surface.pixel(55, 400), Some(token(l, Token::Bordure)));
    assert_eq!(s.surface.pixel(60, 4), Some(token(l, Token::Bureau)));
    s.presented.clear();
    let again = d.render(&mut s).unwrap();
    assert_eq!((again.rects, again.pixels), (0, 0));
    assert!(s.presented.is_empty(), "rien d'abîmé : rien n'est présenté");
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rend trois écrans de 1280 × 720 et les relit pixel par pixel ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer parcourt les mêmes chemins"
)]
fn a_window_is_decorated_as_the_charter_says() {
    let env = Env::new();
    let l = light();
    let mut d = env.desktop(SCREEN, l);
    let back = d.open_window(&spec("Notes", 400, 300)).unwrap();
    let w = d.open_window(&spec("Ardoise", 400, 300)).unwrap();
    drag_window(&mut d, back, Point::new(700, 80));
    drag_window(&mut d, w, Point::new(200, 100));
    const MARK: u32 = 0xFFAB_CDEF;
    for id in [back, w] {
        let b = d.buffer(id).unwrap();
        let all = b.bounds();
        b.canvas().fill_rect(all, Color::from_argb(MARK));
        d.damage_client(id, all);
    }
    let s = full(&mut d);
    let at = |x: i32, y: i32| s.pixel(x, y).unwrap();
    let r = d.seat().stack().rect(w).unwrap();
    let c = d.seat().stack().client_rect(w).unwrap();
    assert_eq!(r, Rect::from_ltrb(200, 100, 602, 437));
    assert_eq!(c, Rect::from_ltrb(201, 136, 601, 436));
    // Arête de la fenêtre active : 2 px `encre` en haut.
    assert_eq!(at(400, 100), token(l, Token::Encre));
    assert_eq!(at(400, 101), token(l, Token::Encre));
    // Barre de titre `systeme`, filet `bordure` dessous.
    assert_eq!(at(590, 104), token(l, Token::Systeme));
    assert_eq!(at(400, 135), token(l, Token::Bordure));
    // Contour de 1 px, coins à pans de 6 px : le coin est au bureau.
    assert_eq!(at(200, 300), token(l, Token::BordureForte));
    assert_eq!(at(601, 300), token(l, Token::BordureForte));
    assert_eq!(at(400, 436), token(l, Token::BordureForte));
    assert_eq!(at(201, 101), token(l, Token::Bureau));
    assert_eq!(at(601, 436), token(l, Token::Bureau));
    // Strate : l'aplat décalé de 4 px sous la fenêtre, sans dégradé.
    for y in 437..441 {
        assert_eq!(at(400, y), token(l, Token::Strate), "strate en y = {y}");
    }
    assert_eq!(at(400, 441), token(l, Token::Bureau));
    // Les pixels de l'application, dans sa zone seulement.
    assert_eq!(at(201, 136), MARK);
    assert_eq!(at(600, 300), MARK);
    assert_eq!(at(400, 429), MARK);
    for y in 0..SCREEN.height as i32 {
        for x in 0..SCREEN.width as i32 {
            if at(x, y) == MARK {
                let p = Point::new(x, y);
                assert!(
                    c.contains(p) || d.seat().stack().client_rect(back).unwrap().contains(p),
                    "pixel d'application hors de sa zone en ({x}, {y})"
                );
            }
        }
    }
    // La fenêtre de derrière n'a pas d'arête ; son titre est en retrait.
    let rb = d.seat().stack().rect(back).unwrap();
    assert_eq!(at(rb.x0() + 200, rb.y0() + 1), token(l, Token::Systeme));
    assert_eq!(at(rb.x0() + 200, rb.y0()), token(l, Token::BordureForte));
    // Fermer survolé : fond `danger`.
    let close = d.seat().stack().button_rect(w, FrameButton::Close).unwrap();
    d.handle(RawInput::PointerMove(Point::new(
        close.x0() + 2,
        close.y0() + 2,
    )))
    .unwrap();
    let mut hover = s;
    let stats = d.render(&mut hover).unwrap();
    assert_eq!(
        hover.pixel(close.x0() + 2, close.y0() + 2),
        Some(token(l, Token::Danger))
    );
    assert!(
        stats.pixels <= 402 * 36,
        "le survol n'abîme que la barre de titre : {stats:?}"
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "met en forme les onze tuiles du lanceur et rend un écran entier ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer parcourt les mêmes chemins du poste et du rendu"
)]
fn the_silex_key_and_the_logo_button_open_the_launcher() {
    let env = Env::new();
    let l = light();
    let mut d = env.desktop(SCREEN, l);
    let w = d.open_window(&spec("Notes", 400, 300)).unwrap();
    let _ = events(&mut d);
    tap_silex(&mut d);
    assert_eq!(d.seat().mode(), Mode::Launcher);
    let s = full(&mut d);
    // Plein écran et opaque : ni le fond du bureau ni la fenêtre ne se
    // voient plus, tout est l'aplat `systeme` du lanceur.
    let r = d.seat().stack().rect(w).unwrap();
    for p in [
        Point::new(60, 4),
        Point::new(1270, 710),
        Point::new(700, 650),
        Point::new(r.x0() + 3, r.y0() + 50),
        Point::new(r.x1() - 1, r.y0() + 200),
    ] {
        assert_eq!(s.pixel(p.x, p.y), Some(token(l, Token::Systeme)), "{p:?}");
    }
    // La frappe cherche, Entrée lance la première réponse, le lanceur se
    // ferme ; l'application n'a rien vu de tout cela.
    for c in "ardo".chars() {
        d.handle(key(RawKey::Other, Some(Key::Char(c)), true, Mods::NONE))
            .unwrap();
        d.handle(RawInput::Text(c)).unwrap();
        d.handle(key(RawKey::Other, Some(Key::Char(c)), false, Mods::NONE))
            .unwrap();
    }
    d.handle(key(RawKey::Other, Some(Key::Enter), true, Mods::NONE))
        .unwrap();
    assert_eq!(d.seat().mode(), Mode::Normal);
    let got = events(&mut d);
    assert!(got.contains(&DesktopEvent::Launch(6)), "{got:?}");
    assert!(
        got.iter().all(|e| !matches!(
            e,
            DesktopEvent::Client {
                event: ClientEvent::Input(Input::KeyDown { .. } | Input::Text(_)),
                ..
            }
        )),
        "{got:?}"
    );
    assert_eq!(d.seat().stack().focused(), Some(w));
    // Le bouton-logo ouvre et ferme le même lanceur.
    click(&mut d, Point::new(28, 28));
    assert_eq!(d.seat().mode(), Mode::Launcher);
    click(&mut d, Point::new(28, 28));
    assert_eq!(d.seat().mode(), Mode::Normal);
    // Échap le ferme sans rien lancer.
    tap_silex(&mut d);
    let _ = events(&mut d);
    d.handle(key(RawKey::Escape, Some(Key::Escape), true, Mods::NONE))
        .unwrap();
    assert_eq!(d.seat().mode(), Mode::Normal);
    assert!(
        events(&mut d)
            .iter()
            .all(|e| !matches!(e, DesktopEvent::Launch(_)))
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "trois fenêtres et leurs aperçus sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer ouvre et valide le même sélecteur"
)]
fn alt_tab_goes_back_to_the_previous_window() {
    let env = Env::new();
    let mut d = env.desktop(SCREEN, light());
    let a = d.open_window(&spec("Ardoise", 400, 300)).unwrap();
    let b = d.open_window(&spec("Terminal", 400, 300)).unwrap();
    let c = d.open_window(&spec("Notes", 400, 300)).unwrap();
    assert_eq!(d.seat().stack().recent(), [c, b, a]);
    let _ = events(&mut d);
    hold_alt_tab(&mut d);
    assert_eq!(d.seat().mode(), Mode::Switcher);
    release_alt(&mut d);
    assert_eq!(d.seat().mode(), Mode::Normal);
    assert_eq!(d.seat().stack().focused(), Some(b));
    assert_eq!(d.seat().stack().recent(), [b, c, a]);
    // Deux Tab : la troisième par usage récent.
    hold_alt_tab(&mut d);
    let alt = Mods {
        alt: true,
        ..Mods::NONE
    };
    d.handle(key(RawKey::Tab, Some(Key::Tab), true, alt))
        .unwrap();
    d.handle(key(RawKey::Tab, Some(Key::Tab), false, alt))
        .unwrap();
    release_alt(&mut d);
    assert_eq!(d.seat().stack().focused(), Some(a));
    // Aucune touche du sélecteur n'est arrivée à une application.
    let got = events(&mut d);
    assert!(
        got.iter().all(|e| !matches!(
            e,
            DesktopEvent::Client {
                event: ClientEvent::Input(Input::KeyDown { .. } | Input::Text(_)),
                ..
            }
        )),
        "{got:?}"
    );
    // Échap annule : le clavier reste où il était.
    hold_alt_tab(&mut d);
    d.handle(key(RawKey::Escape, Some(Key::Escape), true, alt))
        .unwrap();
    release_alt(&mut d);
    assert_eq!(d.seat().stack().focused(), Some(a));
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rend trois écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer parcourt les mêmes chemins"
)]
fn a_panel_button_brings_its_window_to_the_front() {
    let env = Env::new();
    let l = light();
    let mut d = env.desktop(SCREEN, l);
    let a = d.open_window(&spec("Ardoise", 400, 300)).unwrap();
    let b = d.open_window(&spec("Terminal", 400, 300)).unwrap();
    assert_eq!(d.seat().stack().focused(), Some(b));
    let s = full(&mut d);
    // Panneau : logo (8..48), indicateur de confiance (52..84), puis un
    // bouton de 40 px par fenêtre, écart de 4 px. La marque : 3 × 8 px `texte_doux`, 3 × 24 px `encre` pour
    // l'application au premier plan.
    let first = Rect::from_ltrb(0, 88, 56, 128);
    let second = Rect::from_ltrb(0, 132, 56, 172);
    let mark = |s: &Surface, r: Rect, t: Token| {
        (r.y0()..r.y1())
            .filter(|y| s.pixel(1, *y) == Some(token(l, t)))
            .count()
    };
    assert_eq!(mark(&s, first, Token::TexteDoux), 8);
    assert_eq!(mark(&s, second, Token::Encre), 24);
    click(&mut d, Point::new(28, 108));
    assert_eq!(d.seat().stack().focused(), Some(a));
    let s = full(&mut d);
    assert_eq!(mark(&s, first, Token::Encre), 24);
    assert_eq!(mark(&s, second, Token::TexteDoux), 8);
    // Une fenêtre fermée quitte le panneau.
    d.close_window(a).unwrap();
    let s = full(&mut d);
    assert_eq!(mark(&s, first, Token::Encre), 24);
    assert_eq!(mark(&s, second, Token::Encre), 0);
    assert_eq!(mark(&s, second, Token::TexteDoux), 0);
    assert_eq!(d.close_window(a), Err(DesktopError::UnknownWindow));
}

#[test]
#[cfg_attr(
    miri,
    ignore = "soixante-quatre fenêtres et leurs tampons ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer ouvre et ferme une fenêtre par les mêmes chemins"
)]
fn too_many_windows_are_refused_cleanly() {
    let env = Env::new();
    let mut d = env.desktop(SCREEN, light());
    let ids: Vec<WindowId> = (0..MAX_WINDOWS)
        .map(|_| d.open_window(&spec("Notes", 300, 200)).unwrap())
        .collect();
    assert_eq!(
        d.open_window(&spec("Notes", 300, 200)).err(),
        Some(DesktopError::TooManyWindows)
    );
    d.close_window(ids[3]).unwrap();
    d.open_window(&spec("Notes", 300, 200)).unwrap();
    let mut s = screen(SCREEN);
    d.render(&mut s).unwrap();
}

/// Une entrée au hasard : pointeur, boutons, molette, touches (dont la
/// touche Silex et Alt-Tab), texte.
fn random_input(rng: &mut Rng, pointer: &mut Point, alt: &mut bool) -> RawInput {
    let mods = |alt: bool| Mods { alt, ..Mods::NONE };
    match rng.below(20) {
        0..=7 => {
            *pointer = Point::new(rng.range_i32(-20, 1300), rng.range_i32(-20, 740));
            RawInput::PointerMove(*pointer)
        }
        8..=10 => RawInput::PointerDown(*pointer, Mouse::Primary),
        11..=13 => RawInput::PointerUp(*pointer, Mouse::Primary),
        14 => RawInput::Wheel {
            at: *pointer,
            dx: 0,
            dy: rng.range_i32(-120, 120),
        },
        15 => key(RawKey::Silex, None, rng.coin(), mods(*alt)),
        16 => {
            *alt = rng.coin();
            key(RawKey::Alt, None, *alt, Mods::NONE)
        }
        17 => key(RawKey::Tab, Some(Key::Tab), rng.coin(), mods(*alt)),
        18 => key(RawKey::Escape, Some(Key::Escape), rng.coin(), mods(*alt)),
        _ => {
            let c = char::from(b'a' + rng.below(26) as u8);
            if rng.coin() {
                RawInput::Text(c)
            } else {
                key(RawKey::Other, Some(Key::Char(c)), rng.coin(), mods(*alt))
            }
        }
    }
}

/// L'écran suivi zone abîmée par zone abîmée est, à chaque pas, l'image
/// qu'une recomposition entière donnerait : aucune zone n'est oubliée,
/// quoi qu'il arrive (fenêtres déplacées, redimensionnées, réduites,
/// fermées, lanceur, sélecteur, application qui redessine).
#[test]
#[cfg_attr(
    miri,
    ignore = "des centaines d'écrans entiers ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer compare l'écran suivi au rendu entier sur un petit écran"
)]
fn incremental_renders_equal_full_renders_under_random_input() {
    let env = Env::new();
    let rounds = 600;
    for (seed, dir) in [(1, Dir::Ltr), (2, Dir::Rtl)] {
        let mut rng = Rng::from_env(seed);
        let l = look(Theme::Dark, dir);
        let size = Size::new(960, 600);
        let mut d = env.desktop(size, l);
        let mut windows: Vec<WindowId> = Vec::new();
        let mut followed = screen(size);
        let (mut pointer, mut alt) = (Point::new(480, 300), false);
        for step in 0..rounds {
            match rng.below(40) {
                0 | 1 if windows.len() < 6 => {
                    let s = spec(
                        ["Ardoise", "Terminal", "Notes"][rng.below(3) as usize],
                        rng.range_i32(200, 500) as u32,
                        rng.range_i32(100, 400) as u32,
                    );
                    windows.push(d.open_window(&s).unwrap());
                }
                2 if !windows.is_empty() => {
                    let w = windows.swap_remove(rng.below(windows.len() as u64) as usize);
                    d.close_window(w).unwrap();
                }
                3..=6 if !windows.is_empty() => {
                    // L'application redessine un morceau de sa zone.
                    let w = windows[rng.below(windows.len() as u64) as usize];
                    let b = d.buffer(w).unwrap();
                    let r = Rect::from_ltrb(
                        rng.range_i32(-10, 300),
                        rng.range_i32(-10, 200),
                        rng.range_i32(0, 600),
                        rng.range_i32(0, 500),
                    );
                    b.canvas()
                        .fill_rect(r, Color::from_argb(0xFF00_0000 | rng.next_u32()));
                    d.damage_client(w, r);
                }
                7 if !windows.is_empty() => {
                    let w = windows[rng.below(windows.len() as u64) as usize];
                    d.set_title(
                        w,
                        ["", "Budget", "Un titre de document vraiment long"][rng.below(3) as usize],
                    )
                    .unwrap();
                }
                _ => d
                    .handle(random_input(&mut rng, &mut pointer, &mut alt))
                    .unwrap(),
            }
            // Une fenêtre fermée par son bouton : l'hôte la ferme.
            let asked: Vec<WindowId> = d
                .drain()
                .filter_map(|e| match e {
                    DesktopEvent::Client {
                        window,
                        event: ClientEvent::CloseRequested,
                    } => Some(window),
                    _ => None,
                })
                .collect();
            for w in asked {
                if let Some(i) = windows.iter().position(|x| *x == w) {
                    windows.swap_remove(i);
                    d.close_window(w).unwrap();
                }
            }
            d.render(&mut followed).unwrap();
            if step % 7 == 0 || step + 1 == rounds {
                let whole = full(&mut d);
                assert!(
                    whole.data() == followed.data(),
                    "graine {seed}, pas {step} : l'écran suivi diffère du rendu entier"
                );
            }
        }
        assert_eq!(d.lost_events(), 0);
    }
}

/// La scène de l'exemple `bureau` : le panneau et deux fenêtres, puis le
/// lanceur ouvert, puis le sélecteur Alt-Tab, en clair et en sombre.
#[test]
#[cfg_attr(
    miri,
    ignore = "planches : rastérise les logos des pierres et rend sept écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer parcourt les mêmes chemins"
)]
fn desktop_scenes_match_their_digest() {
    let env = Env::new();
    for (theme, suffix) in [(Theme::Light, "clair"), (Theme::Dark, "sombre")] {
        let (mut d, _) = env.scene(look(theme, Dir::Ltr));
        let mut s = screen(SCREEN);
        d.render(&mut s).unwrap();
        assert_digest(&format!("bureau_{suffix}"), &pnm(&s));
        hold_alt_tab(&mut d);
        d.render(&mut s).unwrap();
        assert_digest(&format!("bureau_selecteur_{suffix}"), &pnm(&s));
        d.handle(key(RawKey::Escape, Some(Key::Escape), true, Mods::NONE))
            .unwrap();
        release_alt(&mut d);
        tap_silex(&mut d);
        d.render(&mut s).unwrap();
        assert_digest(&format!("bureau_lanceur_{suffix}"), &pnm(&s));
    }
    let (mut d, _) = env.scene(look(Theme::Light, Dir::Rtl));
    let mut s = screen(SCREEN);
    d.render(&mut s).unwrap();
    assert_digest("bureau_rtl_clair", &pnm(&s));
}

/// Le sélecteur montre-t-il la couleur d'une fenêtre réduite (lui seul le
/// pourrait) dont l'application dit `said` ?
fn the_switcher_shows(said: Option<Exposure>) -> bool {
    const MARK: u32 = 0xFF12_AB34;
    let env = Env::new();
    let mut d = env.desktop(Size::new(160, 100), light());
    let a = d.open_window(&spec("Clé", 40, 24)).unwrap();
    let buffer = d.buffer(a).unwrap();
    let all = buffer.bounds();
    buffer.canvas().fill_rect(all, Color::from_argb(MARK));
    d.damage_client(a, all);
    if let Some(said) = said {
        d.set_exposure(a, said);
    }
    let stack = d.seat().stack();
    let button = stack.button_rect(a, FrameButton::Minimize).unwrap();
    click(&mut d, Point::new(button.x0() + 5, button.y0() + 5));
    assert!(d.seat().stack().is_minimized(a));
    hold_alt_tab(&mut d);
    assert_eq!(d.seat().mode(), Mode::Switcher);
    full(&mut d).data().contains(&MARK)
}

/// Une fenêtre protégée n'a pas d'aperçu : aucun de ses pixels n'est dans le
/// sélecteur. Un cas par essai, chacun assez court pour tenir sous Miri.
#[test]
fn a_protected_window_has_no_preview() {
    assert!(!the_switcher_shows(Some(Exposure::Protected)));
}

/// Une fenêtre dont personne n'a rien dit est protégée.
#[test]
fn an_undeclared_window_has_no_preview() {
    assert!(!the_switcher_shows(None));
}

/// Témoin : la même fenêtre, déclarée montrable, se voit.
#[test]
fn a_shareable_window_has_a_preview() {
    assert!(the_switcher_shows(Some(Exposure::Shareable)));
}

/// Un aperçu réduit fait la moyenne de ce qu'il couvre : des raies d'un
/// pixel y font un gris, pas un des deux tons au hasard.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend cinq écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer prend et dessine les mêmes aperçus"
)]
fn a_reduced_preview_averages_what_it_covers() {
    let env = Env::new();
    let mut d = env.desktop(SCREEN, light());
    let a = d.open_window(&spec("Ardoise", 640, 400)).unwrap();
    let buffer = d.buffer(a).unwrap();
    let all = buffer.bounds();
    let mut canvas = buffer.canvas();
    canvas.fill_rect(all, Color::rgb(0, 0, 0));
    for x in (0..640).step_by(2) {
        canvas.fill_rect(Rect::from_ltrb(x, 0, x + 1, 400), Color::rgb(200, 100, 50));
    }
    d.damage_client(a, all);
    d.set_exposure(a, Exposure::Shareable);
    let _b = d.open_window(&spec("Terminal", 320, 200)).unwrap();
    hold_alt_tab(&mut d);
    let s = full(&mut d);
    let mean = |p: &u32| *p == 0xFF64_3219;
    assert_eq!(s.data().iter().filter(|p| mean(p)).count(), 158 * 98);
}

/// L'aperçu d'une fenêtre dans le sélecteur est une image fixe, prise à
/// l'ouverture : ce que l'application redessine ensuite n'y paraît pas.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend cinq écrans de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer prend et dessine les mêmes aperçus"
)]
fn switcher_previews_are_still_images_taken_at_opening() {
    const BEFORE: u32 = 0xFF12_AB34;
    const AFTER: u32 = 0xFF98_10FE;
    let env = Env::new();
    let mut d = env.desktop(SCREEN, light());
    let a = d.open_window(&spec("Ardoise", 320, 200)).unwrap();
    let _b = d.open_window(&spec("Terminal", 320, 200)).unwrap();
    let paint = |d: &mut Desktop<'_, '_>, argb: u32| {
        let buffer = d.buffer(a).unwrap();
        let all = buffer.bounds();
        buffer.canvas().fill_rect(all, Color::from_argb(argb));
        d.damage_client(a, all);
        d.set_exposure(a, Exposure::Shareable);
    };
    paint(&mut d, BEFORE);
    let mut s = screen(SCREEN);
    d.render(&mut s).unwrap();
    hold_alt_tab(&mut d);
    paint(&mut d, AFTER);
    d.render(&mut s).unwrap();
    // Le bandeau est au milieu de l'écran : l'aperçu y garde l'image
    // d'avant sur toute la case.
    let band = Rect::from_ltrb(340, 200, 940, 520);
    let count = |s: &Surface, argb: u32| {
        (band.y0()..band.y1())
            .flat_map(|y| (band.x0()..band.x1()).map(move |x| (x, y)))
            .filter(|(x, y)| s.pixel(*x, *y) == Some(argb))
            .count()
    };
    // 160 × 100 px, moins le filet de 1 px que la case pose autour ; pas
    // de pastille d'icône ici.
    assert_eq!(count(&s, BEFORE), 158 * 98);
    assert_eq!(count(&s, AFTER), 0);
    assert!(full(&mut d).data() == s.data());
    // Annulé (les fenêtres gardent leur ordre) puis rouvert, le sélecteur
    // montre l'image du moment.
    d.handle(key(RawKey::Escape, Some(Key::Escape), true, Mods::NONE))
        .unwrap();
    release_alt(&mut d);
    hold_alt_tab(&mut d);
    d.render(&mut s).unwrap();
    assert_eq!(count(&s, AFTER), 158 * 98);
    assert_eq!(count(&s, BEFORE), 0);
}

/// Bureau minuscule (ces deux essais tournent aussi sous Miri, d'où leurs
/// seules comparaisons et leur lanceur vide), avec une fenêtre ouverte et
/// rendue.
fn small_desktop(env: &Env) -> (Desktop<'_, 'static>, Surface, WindowId) {
    let size = Size::new(120, 80);
    let mut d = Desktop::new(
        env.fonts(),
        env.atlas.clone(),
        size,
        light(),
        Box::new(common::Apps(Vec::new())),
        &jaspe_desktop::DesktopTexts::FR,
    )
    .unwrap();
    let mut followed = screen(size);
    d.render(&mut followed).unwrap();
    let w = d
        .open_window(&WindowSpec {
            app: "N",
            title: "",
            icon: None,
            size: Size::new(60, 30),
            min: Size::new(40, 20),
        })
        .unwrap();
    d.render(&mut followed).unwrap();
    (d, followed, w)
}

/// Tout le chemin d'une fenêtre : redessinée par son application, survolée,
/// fermée — l'écran suivi zone abîmée par zone abîmée reste l'image d'une
/// recomposition entière. Le sélecteur a son propre essai, juste après :
/// les deux chemins dans un seul essai dépassaient le plafond de Miri sous
/// charge (253 s pour 300).
#[test]
fn a_small_desktop_composes_every_layer() {
    let env = Env::new();
    let (mut d, mut followed, w) = small_desktop(&env);
    let b = d.buffer(w).unwrap();
    let part = Rect::from_ltrb(4, 4, 30, 20);
    b.canvas().fill_rect(part, Color::from_argb(0xFF33_6699));
    d.damage_client(w, part);
    d.render(&mut followed).unwrap();
    let close = d.seat().stack().button_rect(w, FrameButton::Close).unwrap();
    d.handle(RawInput::PointerMove(Point::new(
        close.x0() + 2,
        close.y0() + 2,
    )))
    .unwrap();
    let stats = d.render(&mut followed).unwrap();
    assert!(stats.pixels > 0 && stats.pixels < 120 * 80, "{stats:?}");
    d.close_window(w).unwrap();
    d.render(&mut followed).unwrap();
    assert!(full(&mut d).data() == followed.data(), "fenêtre fermée");
    assert_eq!(d.lost_events(), 0);
}

/// Le sélecteur ouvert, sur le même bureau minuscule : l'écran suivi reste
/// l'image d'une recomposition entière. Coupé en deux essais (ouvert, puis
/// validé), chacun assez court pour tenir sous Miri : ensemble ils
/// couvrent exactement ce que couvrait un seul.
#[test]
fn a_small_desktop_composes_the_switcher() {
    let env = Env::new();
    let (mut d, mut followed, w) = small_desktop(&env);
    hold_alt_tab(&mut d);
    assert_eq!(d.seat().mode(), Mode::Switcher);
    d.render(&mut followed).unwrap();
    assert!(full(&mut d).data() == followed.data(), "sélecteur ouvert");
    // Le même bureau, décrit en couches (tests/scene.rs, trop long sous Miri).
    let ids: Vec<LayerId> = d.layers().unwrap().iter().map(|l| l.id).collect();
    assert_eq!(
        ids,
        [
            LayerId::Wallpaper,
            LayerId::Window(w),
            LayerId::Panel,
            LayerId::Switcher
        ]
    );
    assert_eq!(d.lost_events(), 0);
}

/// Le sélecteur validé : ouvert et suivi (sans le comparer, l'essai
/// précédent le fait), puis refermé ; l'écran suivi est l'image d'une
/// recomposition entière.
#[test]
fn a_small_desktop_composes_the_validated_switcher() {
    let env = Env::new();
    let (mut d, mut followed, w) = small_desktop(&env);
    hold_alt_tab(&mut d);
    assert_eq!(d.seat().mode(), Mode::Switcher);
    d.render(&mut followed).unwrap();
    release_alt(&mut d);
    assert_eq!(d.seat().stack().focused(), Some(w));
    d.render(&mut followed).unwrap();
    assert!(full(&mut d).data() == followed.data(), "sélecteur validé");
    assert_eq!(d.lost_events(), 0);
}

/// Le tampon d'une fenêtre remplacé au redimensionnement, comme celui d'une
/// fenêtre fermée, est mis à zéro avant d'être lâché (il a pu porter un
/// secret montré).
#[test]
#[cfg_attr(
    miri,
    ignore = "recompose un écran de 2560 × 1600 ; sur l'hôte ; sous Miri, jaspe-raster a_wiped_surface_holds_only_zeros parcourt l'effacement du tampon"
)]
fn a_replaced_or_closed_window_buffer_is_wiped_first() {
    let env = Env::new();
    let (mut d, _followed, w) = small_desktop(&env);
    let before = d.buffer(w).unwrap().logical_size();
    // Octets du premier tampon (échelle 1) : l'effacement à attendre.
    let old_bytes = usize::try_from(before.width)
        .unwrap()
        .saturating_mul(usize::try_from(before.height).unwrap())
        .saturating_mul(4);
    // Un grand écran change l'échelle : le tampon est refait.
    d.resize(Size::new(2560, 1600)).unwrap();
    jaspe_wipe::witness::reset();
    let again = d.buffer(w).unwrap();
    let after = (again.logical_size(), again.scale());
    let (lw, lh) = (again.logical_size().width, again.logical_size().height);
    let new_bytes = usize::try_from(again.scale().length(lw))
        .unwrap()
        .saturating_mul(usize::try_from(again.scale().length(lh)).unwrap())
        .saturating_mul(4);
    assert_ne!(
        after,
        (before, jaspe_geom::Scale::ONE),
        "le tampon est refait"
    );
    assert_eq!(
        jaspe_wipe::witness::pods_of(old_bytes),
        1,
        "remplacé : l'ancien tampon ({old_bytes} octets) est effacé"
    );
    jaspe_wipe::witness::reset();
    d.close_window(w).unwrap();
    assert!(
        jaspe_wipe::witness::pods_of(new_bytes) >= 1,
        "fermé : le tampon ({new_bytes} octets) est effacé"
    );
}

/// Dans le sélecteur, les flèches, Début et Fin déplacent le choix, Entrée
/// le valide ; aucune de ces touches n'atteint une application.
#[test]
#[cfg_attr(
    miri,
    ignore = "trois fenêtres et leurs aperçus sur un écran de 1280 × 720 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer ouvre et valide le même sélecteur"
)]
fn the_switcher_is_driven_by_arrows_and_enter() {
    let env = Env::new();
    let mut d = env.desktop(SCREEN, light());
    let a = d.open_window(&spec("Ardoise", 400, 300)).unwrap();
    let b = d.open_window(&spec("Terminal", 400, 300)).unwrap();
    let c = d.open_window(&spec("Notes", 400, 300)).unwrap();
    let _ = events(&mut d);
    let alt = Mods {
        alt: true,
        ..Mods::NONE
    };
    let press = |d: &mut Desktop, k: Key| {
        d.handle(key(RawKey::Other, Some(k), true, alt)).unwrap();
        d.handle(key(RawKey::Other, Some(k), false, alt)).unwrap();
    };
    // Ouvert sur b ; Droite : a.
    hold_alt_tab(&mut d);
    press(&mut d, Key::Right);
    release_alt(&mut d);
    assert_eq!(d.seat().stack().focused(), Some(a));
    assert_eq!(d.seat().stack().recent(), [a, c, b]);
    // Ouvert sur c ; Fin puis Gauche : c.
    hold_alt_tab(&mut d);
    press(&mut d, Key::End);
    press(&mut d, Key::Left);
    release_alt(&mut d);
    assert_eq!(d.seat().stack().focused(), Some(c));
    // Début : la fenêtre active ; Entrée valide, Alt encore tenu.
    hold_alt_tab(&mut d);
    press(&mut d, Key::Home);
    press(&mut d, Key::Enter);
    assert_eq!(d.seat().mode(), Mode::Normal);
    assert_eq!(d.seat().stack().focused(), Some(c));
    release_alt(&mut d);
    assert_eq!(d.seat().stack().focused(), Some(c));
    // Validé par Entrée, Alt tenu : Tab rouvre le sélecteur.
    hold_alt_tab(&mut d);
    press(&mut d, Key::Enter);
    d.handle(key(RawKey::Tab, Some(Key::Tab), true, alt))
        .unwrap();
    assert_eq!(d.seat().mode(), Mode::Switcher);
    release_alt(&mut d);
    let got = events(&mut d);
    assert!(
        got.iter().all(|e| !matches!(
            e,
            DesktopEvent::Client {
                event: ClientEvent::Input(Input::KeyDown { .. } | Input::Text(_)),
                ..
            }
        )),
        "{got:?}"
    );
    let _ = b;
}
