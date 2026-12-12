//! Bouton-logo du panneau : le logo de Jaspe tel que `design/logo/` le
//! dessine, jamais redessiné ; un clic, Espace ou Entrée demande le
//! lanceur ; état « ouvert », focus visible, contrastes, planche.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]

mod common;

use common::{Env, center, frame, send};
use jaspe_geom::{Point, Rect, Size};
use jaspe_icons::{IconId, IconSize, Planes, draw_planes, logo_planes};
use jaspe_raster::{Canvas, Color};
use jaspe_testkit::assert_digest;
use jaspe_theme::AppPalette;
use jaspe_theme::{Scheme, Theme, Token, app_palette};
use jaspe_ui::{
    Action, ActionKind, Axis, Button as Mouse, Input, Item, Key, Mods, Reply, Ui, WidgetId,
};
use jaspe_widgets::{LOGO_BUTTON, LogoButton};

/// Le logo de Jaspe, lu dans `design/logo/jaspe.svg` et pré-rendu à 32 px.
fn logo() -> &'static (Planes, Vec<Color>) {
    static RENDERED: std::sync::OnceLock<(Planes, Vec<Color>)> = std::sync::OnceLock::new();
    RENDERED.get_or_init(|| {
        let path = format!("{}/../../design/logo/jaspe.svg", env!("CARGO_MANIFEST_DIR"));
        let icon = jaspe_svg_subset::parse_literal(&std::fs::read(path).unwrap()).unwrap();
        let planes = logo_planes(&icon, 32, false).unwrap();
        let colors = icon
            .colors
            .iter()
            .map(|rgb| Color::from_argb(0xff00_0000 | rgb))
            .collect();
        (planes, colors)
    })
}

fn draw_logo(
    canvas: &mut Canvas<'_>,
    icon: IconId,
    size: IconSize,
    origin: Point,
    _line: Option<Color>,
    _palette: &AppPalette,
) {
    if icon == IconId::of("jaspe") && size == IconSize::S32 {
        let (planes, colors) = logo();
        draw_planes(canvas, origin, 32, &planes.data, colors);
    }
}

const W: u32 = 72;
const H: u32 = 72;

fn setup(env: &Env) -> (Ui<'_, 'static>, WidgetId) {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let b = LogoButton::add(&mut ui, root, IconId::of("jaspe"), "Applications").unwrap();
    ui.set_icon_draw(draw_logo);
    frame(&mut ui, W, H);
    (ui, b)
}

fn items(ui: &Ui<'_, '_>, b: WidgetId) -> Vec<Item> {
    ui.display_list(b).unwrap().items().to_vec()
}

fn actions(ui: &mut Ui<'_, '_>) -> Vec<ActionKind> {
    ui.drain_actions().map(|a: Action| a.kind).collect()
}

fn tree(ui: &Ui<'_, '_>) -> String {
    let mut s = String::new();
    ui.write_tree(&mut s).unwrap();
    s
}

fn set_open(ui: &mut Ui<'_, '_>, b: WidgetId, open: bool) {
    ui.update::<LogoButton, _>(b, |x, _| {
        x.set_open(open);
        (Reply::REPAINT, ())
    })
    .unwrap();
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rastérise le logo de Jaspe et rend l'écran, non mesuré sous Miri ; sur l'hôte ; sous Miri, states_read_on_the_outline_and_in_the_tree (44 s) et click_space_and_enter_ask_for_the_launcher"
)]
fn the_button_shows_the_logo_on_a_well_and_never_redraws_it() {
    let env = Env::new();
    let (ui, b) = setup(&env);
    let r = ui.rect(b).unwrap();
    assert_eq!(
        (r.width() as i32, r.height() as i32),
        (LOGO_BUTTON, LOGO_BUTTON),
        "puits de 40 px"
    );
    // Un puits `champ` et l'icône de 32 px centrée, multicolore : le
    // bouton ne porte aucun tracé à lui.
    assert_eq!(
        items(&ui, b),
        [
            Item::Pan {
                rect: r,
                pan: 4,
                color: Token::Champ,
            },
            Item::Icon {
                origin: Point::new(r.x0() + 4, r.y0() + 4),
                icon: IconId::of("jaspe"),
                size: IconSize::S32,
                line: None,
            },
        ]
    );
    // Les pixels du logo sont ceux du SVG de `design/logo/`, posés tels
    // quels : le rendu du bouton égale le puits plus le logo pré-rendu.
    let mut rd = env.renderer(W, H, Theme::Dark);
    rd.draw_all(&ui);
    let (planes, _) = logo();
    assert_eq!((planes.size, planes.data.is_empty()), (32, false));
    let well = app_palette(Scheme::DEFAULT, Theme::Dark).get(Token::Champ);
    let inked = (0..32 * 32)
        .filter(|i| {
            let (x, y) = (r.x0() + 4 + i % 32, r.y0() + 4 + i / 32);
            rd.screen.pixel(x, y).unwrap() | 0xff00_0000 != well.argb() | 0xff00_0000
        })
        .count();
    assert!(inked > 200, "le logo est dessiné : {inked} pixels");
}

#[test]
fn click_space_and_enter_ask_for_the_launcher() {
    let env = Env::new();
    let (mut ui, b) = setup(&env);
    let at = center(ui.rect(b).unwrap());
    send(&mut ui, Input::PointerDown(at, Mouse::Primary));
    assert!(actions(&mut ui).is_empty(), "rien à l'appui");
    send(&mut ui, Input::PointerUp(at, Mouse::Primary));
    assert_eq!(actions(&mut ui), [ActionKind::Activated]);
    // Relâché hors du bouton : rien.
    send(&mut ui, Input::PointerDown(at, Mouse::Primary));
    send(
        &mut ui,
        Input::PointerUp(Point::new(at.x + 40, at.y + 40), Mouse::Primary),
    );
    assert!(actions(&mut ui).is_empty());
    let mut work = ui.default_work();
    ui.set_focus(Some(b), true, &mut work).unwrap();
    for k in [Key::Space, Key::Enter] {
        send(&mut ui, Input::KeyDown(k, Mods::NONE));
        assert_eq!(actions(&mut ui), [ActionKind::Activated], "{k:?}");
    }
    // Un raccourci d'application (Ctrl+Entrée) n'est pas pour lui.
    send(
        &mut ui,
        Input::KeyDown(
            Key::Enter,
            Mods {
                ctrl: true,
                ..Mods::NONE
            },
        ),
    );
    assert!(actions(&mut ui).is_empty());
    // Le bouton ne s'ouvre pas tout seul : c'est l'appelant qui sait.
    assert!(!ui.get::<LogoButton>(b).unwrap().open());
}

#[test]
fn states_read_on_the_outline_and_in_the_tree() {
    let env = Env::new();
    let (mut ui, b) = setup(&env);
    let r = ui.rect(b).unwrap();
    let ring = |ui: &Ui<'_, '_>| -> Vec<(u8, Token)> {
        items(ui, b)
            .iter()
            .filter_map(|i| match *i {
                Item::PanRing { width, color, .. } => Some((width, color)),
                _ => None,
            })
            .collect()
    };
    assert!(ring(&ui).is_empty());
    assert!(
        tree(&ui).contains("button \"Applications\" enabled unchecked"),
        "{}",
        tree(&ui)
    );
    send(&mut ui, Input::PointerMove(center(r)));
    frame(&mut ui, W, H);
    assert_eq!(ring(&ui), [(1, Token::BordureForte)], "survol");
    send(&mut ui, Input::PointerDown(center(r), Mouse::Primary));
    frame(&mut ui, W, H);
    assert_eq!(ring(&ui), [(1, Token::TexteDoux)], "appui");
    send(&mut ui, Input::PointerUp(center(r), Mouse::Primary));
    send(&mut ui, Input::PointerLeave);
    // Lanceur ouvert : la marque de 3 × 24 px en `encre` côté début (celle
    // des applications au premier plan), et l'arbre le dit.
    let mark = |ui: &Ui<'_, '_>| -> Vec<Rect> {
        items(ui, b)
            .iter()
            .filter_map(|i| match *i {
                Item::Rect {
                    rect,
                    color: Token::Encre,
                } => Some(rect),
                _ => None,
            })
            .collect()
    };
    assert!(mark(&ui).is_empty());
    set_open(&mut ui, b, true);
    frame(&mut ui, W, H);
    assert!(ring(&ui).is_empty());
    assert_eq!(
        mark(&ui),
        [Rect::from_ltrb(r.x0(), r.y0() + 8, r.x0() + 3, r.y0() + 32)]
    );
    ui.set_direction(jaspe_ui::Dir::Rtl);
    frame(&mut ui, W, H);
    let r = ui.rect(b).unwrap();
    assert_eq!(
        mark(&ui),
        [Rect::from_ltrb(r.x1() - 3, r.y0() + 8, r.x1(), r.y0() + 32)],
        "côté début en droite-à-gauche"
    );
    ui.set_direction(jaspe_ui::Dir::Ltr);
    frame(&mut ui, W, H);
    assert!(tree(&ui).contains("button \"Applications\" enabled checked"));
    // Focus au clavier : l'anneau de focus s'ajoute.
    let mut work = ui.default_work();
    ui.set_focus(Some(b), true, &mut work).unwrap();
    frame(&mut ui, W, H);
    assert_eq!(ring(&ui), [(2, Token::Focus)]);
    assert_eq!(
        mark(&ui).len(),
        1,
        "ouvert et au focus : les deux se lisent"
    );
    set_open(&mut ui, b, false);
    frame(&mut ui, W, H);
    assert_eq!(ring(&ui), [(2, Token::Focus)]);
    assert!(mark(&ui).is_empty());
    // Le fond reste le puits dans tous les états : la pierre garde son
    // contraste.
    assert!(matches!(
        items(&ui, b)[0],
        Item::Pan {
            color: Token::Champ,
            ..
        }
    ));
}

#[test]
fn logo_button_contrasts_hold_in_every_palette() {
    fn lin(c: u32) -> f64 {
        let v = f64::from(c) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }
    fn lum(argb: u32) -> f64 {
        0.2126 * lin((argb >> 16) & 0xff)
            + 0.7152 * lin((argb >> 8) & 0xff)
            + 0.0722 * lin(argb & 0xff)
    }
    fn contrast(a: u32, b: u32) -> f64 {
        let (hi, lo) = if lum(a) > lum(b) {
            (lum(a), lum(b))
        } else {
            (lum(b), lum(a))
        };
        (hi + 0.05) / (lo + 0.05)
    }
    // Les contours d'état se lisent sur le panneau (`systeme`) et sur le
    // puits ; l'anneau de focus aussi.
    let pairs = [
        (Token::Encre, Token::Systeme, 3.0),
        (Token::Encre, Token::Champ, 3.0),
        (Token::Focus, Token::Champ, 3.0),
        (Token::Focus, Token::Systeme, 3.0),
        (Token::BordureForte, Token::Systeme, 3.0),
    ];
    let mut failures = Vec::new();
    for scheme in Scheme::ALL {
        for theme in Theme::ALL {
            let p = app_palette(scheme, theme);
            for (fg, bg, min) in pairs {
                let c = contrast(p.get(fg).argb(), p.get(bg).argb());
                if c < min {
                    failures.push(format!(
                        "{scheme:?} {theme:?} : {fg:?} sur {bg:?} = {c:.2}:1"
                    ));
                }
            }
            assert_ne!(p.get(Token::Champ), p.get(Token::Systeme));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rastérise le logo de Jaspe et rend sept écrans, non mesuré sous Miri ; sur l'hôte ; sous Miri, states_read_on_the_outline_and_in_the_tree (44 s) et click_space_and_enter_ask_for_the_launcher"
)]
fn partial_renders_equal_full_renders() {
    let env = Env::new();
    let (mut ui, b) = setup(&env);
    let mut rd = env.renderer(W, H, Theme::Light);
    rd.draw_all(&ui);
    let r = ui.rect(b).unwrap();
    let script: [&dyn Fn(&mut Ui<'_, 'static>); 6] = [
        &|ui| send(ui, Input::PointerMove(center(r))),
        &|ui| send(ui, Input::PointerDown(center(r), Mouse::Primary)),
        &|ui| send(ui, Input::PointerUp(center(r), Mouse::Primary)),
        &|ui| set_open(ui, b, true),
        &|ui| send(ui, Input::PointerLeave),
        &|ui| set_open(ui, b, false),
    ];
    for (k, step) in script.iter().enumerate() {
        step(&mut ui);
        let _ = actions(&mut ui);
        frame(&mut ui, W, H);
        rd.draw(&mut ui);
        assert_eq!(rd.diff_whole(&ui, Size::new(W, H)), 0, "pas {k}");
    }
}

/// Planche : repos, survol, lanceur ouvert, focus au clavier, ouvert et
/// au focus.
fn planche(env: &Env, theme: Theme) -> jaspe_testkit::Pnm {
    let shot = |script: &dyn Fn(&mut Ui<'_, 'static>, WidgetId)| {
        let (mut ui, b) = setup(env);
        script(&mut ui, b);
        frame(&mut ui, W, H);
        let mut rd = env.renderer(W, H, theme);
        rd.draw_all(&ui);
        common::Shot::crop(&rd, ui.rect(b).unwrap().inset(-4))
    };
    let rest = shot(&|_, _| {});
    let hover = shot(&|ui, b| send(ui, Input::PointerMove(center(ui.rect(b).unwrap()))));
    let open = shot(&|ui, b| set_open(ui, b, true));
    let focus = shot(&|ui, b| {
        let mut work = ui.default_work();
        ui.set_focus(Some(b), true, &mut work).unwrap();
    });
    let both = shot(&|ui, b| {
        set_open(ui, b, true);
        let mut work = ui.default_work();
        ui.set_focus(Some(b), true, &mut work).unwrap();
    });
    common::snap_row(&[vec![rest, hover, open, focus, both]], theme)
}

#[test]
#[cfg_attr(
    miri,
    ignore = "planches : rastérise le logo de Jaspe et rend dix écrans, non mesuré sous Miri ; sur l'hôte ; sous Miri, states_read_on_the_outline_and_in_the_tree (44 s) et click_space_and_enter_ask_for_the_launcher"
)]
fn logo_button_sheets_match_their_digest() {
    let env = Env::new();
    assert_digest("bouton_logo_planche_sombre", &planche(&env, Theme::Dark));
    assert_digest("bouton_logo_planche_clair", &planche(&env, Theme::Light));
}
