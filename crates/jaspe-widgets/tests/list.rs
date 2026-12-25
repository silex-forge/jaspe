//! Liste virtualisée et barre de défilement : lectures bornées du modèle,
//! clavier, pointeur, molette, poignée, dessin par état, régime établi.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{Env, frame};
use jaspe_geom::{Point, Rect};
use jaspe_testkit::Rng;
use jaspe_theme::{Theme, Token};
use jaspe_ui::{
    ActionKind, Axis, Button as Mouse, Dir, Input, Item, Key, MemoryClipboard, Mods, Reply, Ui,
    WidgetId,
};
use jaspe_widgets::{List, ListModel, MAX_POOL, MAX_ROWS};

/// Modèle de `len` rangées « Rangée n » qui compte ses lectures.
struct Rows {
    len: usize,
    reads: Arc<AtomicUsize>,
}

impl ListModel for Rows {
    fn len(&self) -> usize {
        self.len
    }

    fn text(&self, index: usize, out: &mut Vec<u8>) {
        self.reads.fetch_add(1, Ordering::Relaxed);
        out.extend_from_slice(format!("Rangée {index}").as_bytes());
    }
}

const W: u32 = 300;
const H: u32 = 216;

fn setup(env: &Env, len: usize, dense: bool) -> (Ui<'_, 'static>, WidgetId, Arc<AtomicUsize>) {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let reads = Arc::new(AtomicUsize::new(0));
    let model = Box::new(Rows {
        len,
        reads: reads.clone(),
    });
    let l = List::add(&mut ui, root, model, dense).unwrap();
    frame(&mut ui, W, H);
    (ui, l, reads)
}

fn send(ui: &mut Ui<'_, '_>, input: Input) {
    let mut work = ui.default_work();
    ui.dispatch(input, &mut MemoryClipboard::default(), &mut work)
        .unwrap();
}

fn list<'u>(ui: &'u Ui<'_, '_>, l: WidgetId) -> &'u List {
    ui.get::<List>(l).unwrap()
}

fn items(ui: &Ui<'_, '_>, l: WidgetId) -> Vec<Item> {
    ui.display_list(l).unwrap().items().to_vec()
}

#[test]
fn a_million_rows_cost_one_view() {
    let env = Env::new();
    let (mut ui, l, reads) = setup(&env, 1_000_000, false);
    let r = ui.rect(l).unwrap();
    assert_eq!(r.height(), H - 16, "pleine hauteur");
    let pool = (r.height() as usize) / 32 + 2;
    assert_eq!(list(&ui, l).pooled(), pool);
    assert!(reads.load(Ordering::Relaxed) <= pool);
    let texts = items(&ui, l)
        .iter()
        .filter(|i| matches!(i, Item::Text { .. }))
        .count();
    assert!(
        texts <= pool,
        "seules les rangées visibles sont dessinées : {texts}"
    );
    // Au bout : quelques lectures de plus, pas un million.
    let mut work = ui.default_work();
    ui.set_focus(Some(l), true, &mut work).unwrap();
    send(&mut ui, Input::KeyDown(Key::End, Mods::NONE));
    frame(&mut ui, W, H);
    assert_eq!(list(&ui, l).selected(), Some(999_999));
    assert_eq!(
        list(&ui, l).offset(),
        1_000_000 * 32 - i64::from(r.height())
    );
    assert!(
        reads.load(Ordering::Relaxed) <= 3 * pool,
        "{}",
        reads.load(Ordering::Relaxed)
    );
    assert!(list(&ui, l).pooled() <= MAX_POOL);
}

#[test]
fn keyboard_moves_the_choice_and_keeps_it_visible() {
    let env = Env::new();
    let (mut ui, l, _) = setup(&env, 50, false);
    let mut work = ui.default_work();
    ui.set_focus(Some(l), true, &mut work).unwrap();
    let view = i64::from(ui.rect(l).unwrap().height());
    send(&mut ui, Input::KeyDown(Key::Down, Mods::NONE));
    send(&mut ui, Input::KeyDown(Key::Down, Mods::NONE));
    assert_eq!(list(&ui, l).selected(), Some(1));
    send(&mut ui, Input::KeyDown(Key::PageDown, Mods::NONE));
    let page = usize::try_from(view / 32 - 1).unwrap();
    assert_eq!(list(&ui, l).selected(), Some(1 + page));
    let sel = list(&ui, l).selected().unwrap() as i64;
    let off = list(&ui, l).offset();
    assert!(
        sel * 32 >= off && sel * 32 + 32 <= off + view,
        "rangée visible"
    );
    send(&mut ui, Input::KeyDown(Key::End, Mods::NONE));
    assert_eq!(list(&ui, l).offset(), 50 * 32 - view);
    send(&mut ui, Input::KeyDown(Key::Home, Mods::NONE));
    assert_eq!(
        (list(&ui, l).selected(), list(&ui, l).offset()),
        (Some(0), 0)
    );
    send(&mut ui, Input::KeyDown(Key::Up, Mods::NONE));
    assert_eq!(list(&ui, l).selected(), Some(0), "le haut reste le haut");
    send(&mut ui, Input::KeyDown(Key::Enter, Mods::NONE));
    let acts: Vec<_> = ui.drain_actions().map(|a| a.kind).collect();
    assert_eq!(
        acts,
        [
            ActionKind::Selected(0),
            ActionKind::Selected(1),
            ActionKind::Selected(1 + page),
            ActionKind::Selected(49),
            ActionKind::Selected(0),
            ActionKind::Activated
        ]
    );
    // Tab quitte la liste (les flèches ne sont pas des tabulations).
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
    assert_eq!(
        ui.focused(),
        Some(l),
        "seul widget : le focus boucle sur lui"
    );
}

#[test]
fn pointer_and_wheel() {
    let env = Env::new();
    let (mut ui, l, _) = setup(&env, 50, false);
    let r = ui.rect(l).unwrap();
    let p = Point::new(r.x0() + 40, r.y0() + 32 * 2 + 5);
    send(&mut ui, Input::PointerMove(p));
    send(&mut ui, Input::PointerDown(p, Mouse::Primary));
    send(&mut ui, Input::PointerUp(p, Mouse::Primary));
    assert_eq!(list(&ui, l).selected(), Some(2));
    assert_eq!(ui.focused(), Some(l));
    send(
        &mut ui,
        Input::Wheel {
            at: p,
            dx: 0,
            dy: 40,
        },
    );
    assert_eq!(list(&ui, l).offset(), 40);
    send(
        &mut ui,
        Input::Wheel {
            at: p,
            dx: 0,
            dy: -400,
        },
    );
    assert_eq!(list(&ui, l).offset(), 0, "borné en haut");
    send(
        &mut ui,
        Input::Wheel {
            at: p,
            dx: 0,
            dy: 1 << 30,
        },
    );
    assert_eq!(
        list(&ui, l).offset(),
        50 * 32 - i64::from(r.height()),
        "borné en bas"
    );
    // Survol dessiné sur la rangée sous le pointeur.
    send(
        &mut ui,
        Input::PointerMove(Point::new(r.x0() + 40, r.y0() + 5)),
    );
    frame(&mut ui, W, H);
    assert!(items(&ui, l).iter().any(|i| matches!(i, Item::Rect { color: Token::Survol, rect } if rect.y0() <= r.y0() + 5 && rect.y1() > r.y0() + 5)));
}

#[test]
fn scrollbar_appears_on_overflow_and_drags() {
    let env = Env::new();
    let (ui, short, _) = setup(&env, 3, false);
    assert!(
        !items(&ui, short).iter().any(|i| matches!(
            i,
            Item::Rect {
                color: Token::Bordure,
                ..
            }
        )),
        "pas de barre sans débordement"
    );
    drop(ui);
    let (mut ui, l, _) = setup(&env, 100, false);
    let r = ui.rect(l).unwrap();
    let view = i64::from(r.height());
    let max = 100 * 32 - view;
    let thumb = |ui: &Ui<'_, '_>| {
        items(ui, l)
            .into_iter()
            .find_map(|i| match i {
                Item::Pan { rect, color, .. } if rect.x0() >= r.x1() - 12 => Some((rect, color)),
                _ => None,
            })
            .unwrap()
    };
    let (t, c) = thumb(&ui);
    assert_eq!((t.width(), c), (6, Token::BordureForte));
    assert!(t.x1() <= r.x1() && t.x0() >= r.x1() - 12);
    // Survol puis saisie : 8 px, texte_doux puis encre.
    let grab = Point::new(r.x1() - 6, t.y0() + 4);
    send(&mut ui, Input::PointerMove(grab));
    frame(&mut ui, W, H);
    assert_eq!(thumb(&ui).1, Token::TexteDoux);
    assert_eq!(thumb(&ui).0.width(), 8);
    send(&mut ui, Input::PointerDown(grab, Mouse::Primary));
    frame(&mut ui, W, H);
    assert_eq!(thumb(&ui).1, Token::Encre);
    // Glisser jusqu'en bas, même hors de la liste : au bout.
    send(
        &mut ui,
        Input::PointerMove(Point::new(r.x1() + 50, r.y1() + 300)),
    );
    assert_eq!(list(&ui, l).offset(), max);
    send(
        &mut ui,
        Input::PointerMove(Point::new(r.x1() - 6, r.y0() - 300)),
    );
    assert_eq!(list(&ui, l).offset(), 0);
    send(&mut ui, Input::PointerUp(grab, Mouse::Primary));
    assert_eq!(list(&ui, l).selected(), None, "la barre ne choisit rien");
    // Clic dans la piste sous la poignée : une page plus bas.
    send(
        &mut ui,
        Input::PointerDown(Point::new(r.x1() - 6, r.y1() - 4), Mouse::Primary),
    );
    send(
        &mut ui,
        Input::PointerUp(Point::new(r.x1() - 6, r.y1() - 4), Mouse::Primary),
    );
    assert_eq!(list(&ui, l).offset(), view - view / 8);
    // Droite-à-gauche : barre à gauche, filet à sa droite.
    ui.set_direction(Dir::Rtl);
    frame(&mut ui, W, H);
    assert!(items(&ui, l).iter().any(|i| matches!(i, Item::Rect { color: Token::Bordure, rect } if rect.x0() == r.x0() + 11 && rect.width() == 1)));
}

#[test]
fn chosen_row_and_focus_follow_the_charter() {
    let env = Env::new();
    let (mut ui, l, _) = setup(&env, 10, false);
    let mut work = ui.default_work();
    ui.set_focus(Some(l), true, &mut work).unwrap();
    send(&mut ui, Input::KeyDown(Key::Down, Mods::NONE));
    frame(&mut ui, W, H);
    let r = ui.rect(l).unwrap();
    let it = items(&ui, l);
    // Dix rangées débordent : la barre prend 12 px au bout.
    let row = Rect::from_ltrb(r.x0(), r.y0(), r.x1() - 12, r.y0() + 32);
    assert!(
        it.iter()
            .any(|i| matches!(i, Item::Rect { rect, color: Token::Selection } if *rect == row))
    );
    assert!(it.iter().any(|i| matches!(i, Item::Rect { rect, color: Token::Encre } if rect.width() == 3 && rect.x0() == r.x0())));
    assert!(it.iter().any(
        |i| matches!(i, Item::PanRing { rect, width: 2, color: Token::Focus, .. } if *rect == row)
    ));
    // Le texte choisi est en 600 : un autre texte que celui de la réserve.
    let texts: Vec<_> = it
        .iter()
        .filter_map(|i| match i {
            Item::Text { text, .. } => Some(*text),
            _ => None,
        })
        .collect();
    assert_eq!(texts.len(), 7, "200 px : sept rangées entamées");
    let weight = |t| ui.texts().style(t).unwrap().kind.weight;
    assert_eq!(weight(texts[0]), 600);
    assert!(texts[1..].iter().all(|&t| weight(t) == 400));
    ui.set_direction(Dir::Rtl);
    frame(&mut ui, W, H);
    assert!(items(&ui, l).iter().any(|i| matches!(i, Item::Rect { rect, color: Token::Encre } if rect.width() == 3 && rect.x1() == r.x1())));
}

/// La liste dense : rangées de 28 px (l'autre moitié de l'essai précédent,
/// coupé en deux pour tenir sous Miri).
#[test]
fn a_dense_list_has_rows_of_28_px() {
    let env = Env::new();
    let (ui, l, _) = setup(&env, 10, true);
    let first = items(&ui, l)
        .into_iter()
        .find_map(|i| match i {
            Item::Text { origin, .. } => Some(origin.y),
            _ => None,
        })
        .unwrap();
    let second = items(&ui, l)
        .into_iter()
        .filter_map(|i| match i {
            Item::Text { origin, .. } => Some(origin.y),
            _ => None,
        })
        .nth(1)
        .unwrap();
    assert_eq!(second - first, 28);
}

#[test]
fn partial_renders_equal_full_renders() {
    let env = Env::new();
    let (mut ui, l, _) = setup(&env, 200, false);
    // Sous Miri, une vue de trois rangées : deux rendus entiers de moins
    // de pixels, les mêmes chemins.
    let h = if cfg!(miri) { 112 } else { H };
    frame(&mut ui, W, h);
    let mut r = env.renderer(W, h, Theme::Light);
    r.draw_all(&ui);
    let rect = ui.rect(l).unwrap();
    let mut rng = Rng::from_env(0x0115_7E57);
    for _ in 0..if cfg!(miri) { 4 } else { 300 } {
        let p = Point::new(
            rng.range_i32(rect.x0() - 10, rect.x1() + 10),
            rng.range_i32(rect.y0() - 10, rect.y1() + 10),
        );
        let input = match rng.below(6) {
            0 => Input::PointerMove(p),
            1 => Input::PointerDown(p, Mouse::Primary),
            2 => Input::PointerUp(p, Mouse::Primary),
            3 => Input::Wheel {
                at: p,
                dx: 0,
                dy: rng.range_i32(-100, 100),
            },
            4 => Input::KeyDown(
                [Key::Up, Key::Down, Key::PageDown, Key::Home, Key::End][rng.below(5) as usize],
                Mods::NONE,
            ),
            _ => Input::PointerLeave,
        };
        send(&mut ui, input);
        frame(&mut ui, W, h);
        r.draw(&mut ui);
    }
    assert!(r.equals_full(&ui), "rendu partiel = rendu entier");
}

#[test]
fn steady_state_does_not_allocate() {
    let env = Env::new();
    let (mut ui, l, _) = setup(&env, 200, false);
    let mut r = env.renderer(W, H, Theme::Light);
    // Sous Miri, sans pixels : le rendu est vérifié par le test précédent
    // et ne touche pas aux compteurs de l'interface.
    let draw = |ui: &mut Ui<'_, '_>, r: &mut common::Renderer| {
        if !cfg!(miri) {
            r.draw(ui);
        }
    };
    if !cfg!(miri) {
        r.draw_all(&ui);
    }
    let rect = ui.rect(l).unwrap();
    // Régime établi : survols sans défilement, rien n'est alloué ni remis
    // en forme (sous Miri, trois rangées au lieu de six).
    let hover = |ui: &mut Ui<'_, '_>, r: &mut common::Renderer| {
        for k in 0..if cfg!(miri) { 3 } else { 6 } {
            send(
                ui,
                Input::PointerMove(Point::new(rect.x0() + 20, rect.y0() + 5 + 32 * k)),
            );
            frame(ui, W, H);
            draw(ui, r);
        }
        send(ui, Input::PointerLeave);
        frame(ui, W, H);
        draw(ui, r);
    };
    hover(&mut ui, &mut r);
    let (a, s) = (ui.allocations(), ui.texts().shaped());
    for _ in 0..if cfg!(miri) { 1 } else { 10 } {
        hover(&mut ui, &mut r);
    }
    assert_eq!((ui.allocations(), ui.texts().shaped()), (a, s));
}

/// Planche : liste au repos, survolée, avec choix et focus, dense, et la
/// barre dans ses trois états.
fn planche(env: &Env, theme: Theme) -> jaspe_testkit::Pnm {
    let shots: Vec<Vec<common::Shot>> = [(false, 0u8), (false, 1), (false, 2), (true, 3)]
        .iter()
        .map(|&(dense, state)| {
            let mut ui = env.ui(Axis::Vertical);
            let root = ui.root();
            let names: Vec<String> = [
                "Documents",
                "Images",
                "Musique",
                "Téléchargements",
                "Vidéos",
                "Archives",
                "notes-de-reunion-du-comité-de-pilotage-trimestriel.txt",
                "Projets",
            ]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
            let l = List::add(&mut ui, root, Box::new(names), dense).unwrap();
            let (w, h) = (240, 6 * 32 + 16 - 4);
            frame(&mut ui, w, h);
            let r = ui.rect(l).unwrap();
            let mut work = ui.default_work();
            match state {
                1 => send(
                    &mut ui,
                    Input::PointerMove(Point::new(r.x0() + 30, r.y0() + 40)),
                ),
                2 => {
                    ui.set_focus(Some(l), true, &mut work).unwrap();
                    send(&mut ui, Input::KeyDown(Key::Down, Mods::NONE));
                    send(&mut ui, Input::KeyDown(Key::Down, Mods::NONE));
                    send(
                        &mut ui,
                        Input::PointerMove(Point::new(r.x1() - 6, r.y0() + 10)),
                    );
                }
                3 => {
                    ui.update::<List, _>(l, |l, _| {
                        l.select(Some(5));
                        (jaspe_ui::Reply::REPAINT, ())
                    })
                    .unwrap();
                    send(
                        &mut ui,
                        Input::PointerMove(Point::new(r.x1() - 6, r.y0() + 10)),
                    );
                    send(
                        &mut ui,
                        Input::PointerDown(Point::new(r.x1() - 6, r.y0() + 10), Mouse::Primary),
                    );
                }
                _ => {}
            }
            frame(&mut ui, w, h);
            let mut rd = env.renderer(w, h, theme);
            rd.draw_all(&ui);
            vec![common::Shot::crop(&rd, r)]
        })
        .collect();
    common::snap_row(&[shots.into_iter().flatten().collect()], theme)
}

#[test]
#[cfg_attr(
    miri,
    ignore = "planches : rendu entier trop lent sous Miri, couvert par les autres tests"
)]
fn list_sheets_match_their_digest() {
    let env = Env::new();
    jaspe_testkit::assert_digest("widgets_listes_galet_sombre", &planche(&env, Theme::Dark));
    jaspe_testkit::assert_digest("widgets_listes_galet_clair", &planche(&env, Theme::Light));
}

/// I6 : la poignée saisie est lâchée quand la capture est annulée (la
/// fenêtre perd le focus) ; le pointeur qui revient ne fait plus défiler.
#[test]
fn cancelled_capture_releases_the_scroll_thumb() {
    let env = Env::new();
    let (mut ui, l, _) = setup(&env, 1000, false);
    let r = ui.rect(l).unwrap();
    let grab = Point::new(r.x1() - 6, r.y0() + 4);
    send(&mut ui, Input::PointerMove(grab));
    send(&mut ui, Input::PointerDown(grab, Mouse::Primary));
    frame(&mut ui, W, H);
    assert!(list(&ui, l).offset() == 0);
    send(&mut ui, Input::Blur);
    send(
        &mut ui,
        Input::PointerMove(Point::new(r.x1() - 6, r.y1() - 4)),
    );
    assert_eq!(
        list(&ui, l).offset(),
        0,
        "la poignée suit encore le pointeur"
    );
    frame(&mut ui, W, H);
    let thumb = ui.display_list(l).unwrap().items().iter().any(
        |i| matches!(i, Item::Pan { rect, color: Token::Encre, .. } if rect.x0() >= r.x1() - 12),
    );
    assert!(!thumb, "poignée encore dessinée saisie");
}

/// I4 (preuve P6 de la relecture 2) : avec 10⁹ rangées, la dernière est
/// atteignable et dessinée (choisie, anneau de focus), au clavier comme à
/// la souris ; le défilement tient sur 64 bits. Le modèle est virtuel :
/// rien n'est alloué en proportion des rangées.
#[test]
fn a_billion_rows_reach_the_last_one() {
    let env = Env::new();
    let n = 1_000_000_000;
    let (mut ui, l, reads) = setup(&env, n, false);
    let mut work = ui.default_work();
    ui.set_focus(Some(l), true, &mut work).unwrap();
    send(&mut ui, Input::KeyDown(Key::End, Mods::NONE));
    frame(&mut ui, W, H);
    let r = ui.rect(l).unwrap();
    let view = i64::from(r.height());
    assert_eq!(list(&ui, l).selected(), Some(n - 1));
    assert_eq!(list(&ui, l).offset(), n as i64 * 32 - view);
    let items = ui.display_list(l).unwrap().items();
    let chosen = items
        .iter()
        .find_map(|i| match i {
            Item::Rect {
                rect,
                color: Token::Selection,
            } => Some(*rect),
            _ => None,
        })
        .expect("rangée choisie dessinée");
    assert_eq!(chosen.y1(), r.y1(), "la dernière rangée touche le bas");
    assert!(
        items.iter().any(
            |i| matches!(i, Item::PanRing { rect, color: Token::Focus, .. } if *rect == chosen)
        ),
        "anneau de focus sur la dernière rangée"
    );
    // Seules les rangées visibles sont lues.
    assert!(reads.load(Ordering::Relaxed) <= 2 * MAX_POOL);
    // À la souris : l'avant-dernière rangée, juste au-dessus.
    let p = Point::new(r.x0() + 20, chosen.y0() - 4);
    send(&mut ui, Input::PointerDown(p, Mouse::Primary));
    send(&mut ui, Input::PointerUp(p, Mouse::Primary));
    assert_eq!(list(&ui, l).selected(), Some(n - 2));
    // La poignée tirée en bas atteint la fin, en haut le début.
    let bar_x = r.x1() - 6;
    frame(&mut ui, W, H);
    let thumb_y = ui
        .display_list(l)
        .unwrap()
        .items()
        .iter()
        .find_map(|i| match i {
            Item::Pan { rect, .. } if rect.x0() >= r.x1() - 12 => Some(rect.y0() + 2),
            _ => None,
        })
        .unwrap();
    send(&mut ui, Input::PointerMove(Point::new(bar_x, thumb_y)));
    send(
        &mut ui,
        Input::PointerDown(Point::new(bar_x, thumb_y), Mouse::Primary),
    );
    send(&mut ui, Input::PointerMove(Point::new(bar_x, r.y0() - 500)));
    assert_eq!(list(&ui, l).offset(), 0);
    send(&mut ui, Input::PointerMove(Point::new(bar_x, r.y1() + 500)));
    assert_eq!(list(&ui, l).offset(), n as i64 * 32 - view);
    send(
        &mut ui,
        Input::PointerUp(Point::new(bar_x, r.y1() + 500), Mouse::Primary),
    );
}

/// Un modèle de `usize::MAX` rangées est pris jusqu'à `MAX_ROWS` : la
/// dernière rangée prise est atteinte et dessinée, rien ne sature.
#[test]
fn rows_beyond_the_cap_are_not_taken() {
    let env = Env::new();
    let (mut ui, l, _) = setup(&env, usize::MAX, false);
    let mut work = ui.default_work();
    ui.set_focus(Some(l), true, &mut work).unwrap();
    send(&mut ui, Input::KeyDown(Key::End, Mods::NONE));
    frame(&mut ui, W, H);
    assert_eq!(list(&ui, l).selected(), Some(MAX_ROWS - 1));
    assert!(
        ui.display_list(l).unwrap().items().iter().any(|i| matches!(
            i,
            Item::Rect {
                color: Token::Selection,
                ..
            }
        )),
        "dernière rangée prise dessinée"
    );
}

/// Modèle aux textes invalides en UTF-8 (premier octet, milieu, bout coupé
/// au-delà de la borne).
struct Bad;

impl ListModel for Bad {
    fn len(&self) -> usize {
        // Sous Miri, sans la rangée de 1 Kio (sa mise en forme coûte cher
        // sous l'interprète).
        if cfg!(miri) { 2 } else { 3 }
    }

    fn text(&self, index: usize, out: &mut Vec<u8>) {
        match index {
            0 => out.extend_from_slice(b"\xFFrapport-annuel.pdf"),
            1 => out.extend_from_slice(b"note\xC3(2).txt"),
            _ => {
                // 1 023 octets puis « é » à cheval sur la borne de 1 024.
                out.resize(1023, b'a');
                out.extend_from_slice("é".as_bytes());
            }
        }
    }
}

/// M2 (preuve P7 de la relecture 2) : un octet invalide ne vide plus la
/// rangée : le texte est coupé à la borne sur une frontière de caractère,
/// et la mise en forme remplace chaque séquence invalide par U+FFFD.
#[test]
fn invalid_bytes_do_not_blank_a_row() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let l = List::add(&mut ui, root, Box::new(Bad), false).unwrap();
    frame(&mut ui, W, H);
    let lens: Vec<usize> = ui
        .display_list(l)
        .unwrap()
        .items()
        .iter()
        .filter_map(|i| match i {
            Item::Text { text, .. } => Some(ui.texts().get(*text).unwrap().len()),
            _ => None,
        })
        .collect();
    assert_eq!(lens, [19, 12, 1023][..Bad.len()]);
}

/// M8 : Ctrl+Entrée et Alt+Espace n'activent pas la rangée choisie.
#[test]
fn list_activation_ignores_shortcut_modifiers() {
    let env = Env::new();
    let (mut ui, l, _) = setup(&env, 10, false);
    let mut work = ui.default_work();
    ui.set_focus(Some(l), true, &mut work).unwrap();
    send(&mut ui, Input::KeyDown(Key::Down, Mods::NONE));
    ui.drain_actions().for_each(drop);
    send(&mut ui, Input::KeyDown(Key::Enter, Mods::CTRL));
    send(
        &mut ui,
        Input::KeyDown(
            Key::Space,
            Mods {
                alt: true,
                ..Mods::NONE
            },
        ),
    );
    assert_eq!(ui.drain_actions().count(), 0);
    send(&mut ui, Input::KeyDown(Key::Enter, Mods::NONE));
    assert_eq!(ui.drain_actions().count(), 1);
}

#[test]
fn wrapping_arrows_go_round_and_the_default_stays_bounded() {
    let env = Env::new();
    let (mut ui, l, _) = setup(&env, 50, false);
    let mut work = ui.default_work();
    ui.set_focus(Some(l), true, &mut work).unwrap();
    let key = |ui: &mut Ui<'_, '_>, k: Key| {
        send(ui, Input::KeyDown(k, Mods::NONE));
        frame(ui, W, H);
        list(ui, l).selected()
    };
    assert!(!list(&ui, l).wraps(), "pas de boucle par défaut");
    assert_eq!(key(&mut ui, Key::Down), Some(0));
    assert_eq!(key(&mut ui, Key::Up), Some(0));
    assert_eq!(key(&mut ui, Key::End), Some(49));
    assert_eq!(key(&mut ui, Key::Down), Some(49));
    ui.update::<List, _>(l, |li, _| {
        li.set_wrap(true);
        (jaspe_ui::Reply::IGNORED, ())
    })
    .unwrap();
    assert!(list(&ui, l).wraps());
    // Du bas au haut, et la première rangée est rendue visible.
    assert_eq!(key(&mut ui, Key::Down), Some(0));
    assert_eq!(list(&ui, l).offset(), 0);
    assert_eq!(key(&mut ui, Key::Up), Some(49));
    assert_eq!(
        list(&ui, l).offset(),
        50 * 32 - i64::from(ui.rect(l).unwrap().height())
    );
    assert_eq!(key(&mut ui, Key::Up), Some(48));
    assert_eq!(key(&mut ui, Key::Down), Some(49));
    // Début, Fin et les pages restent bornés.
    assert_eq!(key(&mut ui, Key::PageDown), Some(49));
    assert_eq!(key(&mut ui, Key::Home), Some(0));
    assert_eq!(key(&mut ui, Key::PageUp), Some(0));
}

/// Modèle à icônes : une rangée sur deux en porte une, la troisième
/// aucune.
struct Iconic(usize);

impl ListModel for Iconic {
    fn len(&self) -> usize {
        self.0
    }

    fn text(&self, index: usize, out: &mut Vec<u8>) {
        out.extend_from_slice(format!("Système {index}").as_bytes());
    }

    fn icon(&self, index: usize) -> Option<jaspe_icons::IconId> {
        index
            .is_multiple_of(2)
            .then(|| jaspe_icons::IconId::of(if index == 0 { "a" } else { "b" }))
    }

    fn has_icons(&self) -> bool {
        true
    }
}

#[allow(clippy::type_complexity)]
fn row_items(
    ui: &Ui<'_, '_>,
    l: WidgetId,
) -> (
    Vec<(
        Point,
        jaspe_icons::IconId,
        jaspe_icons::IconSize,
        Option<Token>,
    )>,
    Vec<(Point, Option<jaspe_geom::Fixed>)>,
) {
    let items = items(ui, l);
    let icons = items
        .iter()
        .filter_map(|i| match *i {
            Item::Icon {
                origin,
                icon,
                size,
                line,
            } => Some((origin, icon, size, line)),
            _ => None,
        })
        .collect();
    let texts = items
        .iter()
        .filter_map(|i| match *i {
            Item::Text { origin, width, .. } => Some((origin, width)),
            _ => None,
        })
        .collect();
    (icons, texts)
}

#[test]
fn leading_icons_keep_texts_aligned_in_both_directions() {
    use jaspe_icons::{IconId, IconSize};
    let env = Env::new();
    // Sans icônes (défaut du modèle) : aucun élément d'icône, texte à 12 px.
    let (ui, l, _) = setup(&env, 3, false);
    let r = ui.rect(l).unwrap();
    let (icons, plain) = row_items(&ui, l);
    assert!(icons.is_empty());
    assert_eq!(plain[0].0.x, r.x0() + 12);
    for dense in [false, true] {
        let mut ui = env.ui(Axis::Vertical);
        let root = ui.root();
        let l = List::add(&mut ui, root, Box::new(Iconic(3)), dense).unwrap();
        frame(&mut ui, W, H);
        let r = ui.rect(l).unwrap();
        let (icons, texts) = row_items(&ui, l);
        let (side, size) = if dense {
            (16, IconSize::S16)
        } else {
            (24, IconSize::S24)
        };
        assert_eq!(icons.len(), 2, "rangées 0 et 2 seulement");
        let rh = (icons[1].0.y - icons[0].0.y) / 2;
        assert_eq!(rh, if dense { 28 } else { 32 }, "hauteur de rangée");
        // À 16 px la charte (5.2) n'admet que la forme au trait : sans
        // elle, l'icône d'une liste dense ne serait pas dessinée du tout.
        let (icons, _) = row_items(&ui, l);
        assert!(!icons.is_empty());
        assert!(
            icons.iter().all(|i| i.3 == dense.then_some(Token::Texte)),
            "forme des icônes, dense = {dense}"
        );
        assert_eq!(icons[0].1, IconId::of("a"));
        assert_eq!(icons[1].1, IconId::of("b"));
        assert!(icons.iter().all(|i| i.2 == size));
        assert_eq!(
            icons[0].0,
            Point::new(r.x0() + 12, r.y0() + (rh - side) / 2)
        );
        // Toutes les rangées, avec ou sans icône, gardent le même alignement.
        assert_eq!(texts.len(), 3);
        assert!(
            texts.iter().all(|t| t.0.x == r.x0() + 12 + side + 8),
            "{texts:?}"
        );
        let full = plain[0].1.unwrap();
        assert!(
            texts
                .iter()
                .all(|t| t.1 == Some(jaspe_geom::Fixed::from_raw(full.raw() - (side + 8) * 256)))
        );
        // Droite-à-gauche : icône au bord droit, texte rogné de la même place.
        ui.set_direction(Dir::Rtl);
        frame(&mut ui, W, H);
        let r = ui.rect(l).unwrap();
        let (icons, texts) = row_items(&ui, l);
        assert_eq!(icons[0].0.x, r.x1() - 12 - side);
        assert!(texts.iter().all(|t| t.0.x == r.x0() + 12));
        assert!(
            texts
                .iter()
                .all(|t| t.1 == Some(jaspe_geom::Fixed::from_raw(full.raw() - (side + 8) * 256)))
        );
    }
}

#[test]
fn icons_of_a_disabled_list_take_the_inactive_line_form() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let l = List::add(&mut ui, root, Box::new(Iconic(3)), false).unwrap();
    ui.set_disabled(l, true).unwrap();
    frame(&mut ui, W, H);
    let (icons, _) = row_items(&ui, l);
    assert!(icons.iter().all(|i| i.3 == Some(Token::TexteInactif)));
}

/// Une rangée choisie par le programme hors de la vue y est amenée au
/// dessin suivant, au plus près, comme au clavier ; une rangée déjà
/// visible ne fait pas défiler, et la liste ne reprend pas ensuite la
/// main sur le défilement de l'utilisateur.
#[test]
fn a_row_chosen_by_the_program_is_brought_into_view() {
    let env = Env::new();
    let (mut ui, l, _) = setup(&env, 200, false);
    let choose = |ui: &mut Ui<'_, '_>, index: Option<usize>| {
        ui.update::<List, _>(l, |li, _| {
            li.select(index);
            (jaspe_ui::Reply::REPAINT, ())
        })
        .unwrap();
        frame(ui, W, H);
    };
    let view = i64::from(ui.rect(l).unwrap().height());
    let visible = |ui: &Ui<'_, '_>, index: i64| {
        let off = list(ui, l).offset();
        off <= index * 32 && (index + 1) * 32 <= off + view
    };
    // Vers le bas : la rangée affleure le bas de la vue.
    choose(&mut ui, Some(120));
    assert_eq!(list(&ui, l).offset(), 121 * 32 - view);
    assert!(visible(&ui, 120));
    // Déjà visible : rien ne bouge.
    let before = list(&ui, l).offset();
    choose(&mut ui, Some(119));
    assert_eq!(list(&ui, l).offset(), before);
    // Vers le haut : la rangée affleure le haut.
    choose(&mut ui, Some(7));
    assert_eq!(list(&ui, l).offset(), 7 * 32);
    // Hors du modèle : aucun choix, aucun défilement.
    choose(&mut ui, Some(200));
    assert_eq!(
        (list(&ui, l).selected(), list(&ui, l).offset()),
        (None, 7 * 32)
    );
    // L'utilisateur fait défiler : la rangée choisie sort de la vue et la
    // liste l'y laisse.
    choose(&mut ui, Some(7));
    let r = ui.rect(l).unwrap();
    send(
        &mut ui,
        Input::Wheel {
            at: Point::new(r.x0() + 20, r.y0() + 20),
            dx: 0,
            dy: 3200,
        },
    );
    frame(&mut ui, W, H);
    assert_eq!(list(&ui, l).offset(), 7 * 32 + 3200);
    assert!(!visible(&ui, 7));
    frame(&mut ui, W, H);
    assert_eq!(list(&ui, l).offset(), 7 * 32 + 3200);
    // Un modèle neuf repart du haut, sans rangée à montrer.
    ui.update::<List, _>(l, |li, texts| {
        li.select(Some(150));
        li.set_model(texts, Box::new(vec!["a".to_owned(); 100]));
        (jaspe_ui::Reply::REPAINT, ())
    })
    .unwrap();
    frame(&mut ui, W, H);
    assert_eq!((list(&ui, l).selected(), list(&ui, l).offset()), (None, 0));
}

/// Un clic choisit la rangée ; un second clic sur la rangée déjà choisie
/// l'active, comme Entrée. Sans délai de double-clic réglé, le second clic
/// vaut quel que soit le temps passé.
#[test]
fn a_second_click_on_the_chosen_row_activates_it() {
    let env = Env::new();
    let (mut ui, l, _) = setup(&env, 50, false);
    let r = ui.rect(l).unwrap();
    let at = |row: i32| Point::new(r.x0() + 40, r.y0() + 32 * row + 5);
    let click = |ui: &mut Ui<'_, '_>, p: Point| {
        send(ui, Input::PointerDown(p, Mouse::Primary));
        send(ui, Input::PointerUp(p, Mouse::Primary));
        ui.drain_actions()
            .filter(|a| a.id == l)
            .map(|a| a.kind)
            .collect::<Vec<_>>()
    };
    assert_eq!(click(&mut ui, at(2)), [ActionKind::Selected(2)]);
    assert_eq!(click(&mut ui, at(2)), [ActionKind::Activated]);
    // Une autre rangée : choisie, pas activée.
    assert_eq!(click(&mut ui, at(4)), [ActionKind::Selected(4)]);
    assert_eq!(list(&ui, l).selected(), Some(4));
}

/// Avec un délai, le second clic n'active que s'il vient à temps et au même
/// endroit ; un troisième ne vaut pas un second double-clic.
#[test]
fn a_double_click_delay_judges_the_second_click() {
    let env = Env::new();
    let (mut ui, l, _) = setup(&env, 50, false);
    let r = ui.rect(l).unwrap();
    let at = |x: i32, row: i32| Point::new(r.x0() + x, r.y0() + 32 * row + 5);
    let click = |ui: &mut Ui<'_, '_>, now: u64, p: Point| {
        ui.set_click_time(now, Some(500));
        send(ui, Input::PointerDown(p, Mouse::Primary));
        send(ui, Input::PointerUp(p, Mouse::Primary));
        ui.drain_actions()
            .filter(|a| a.id == l)
            .map(|a| a.kind)
            .collect::<Vec<_>>()
    };
    let (chosen, opened) = (ActionKind::Selected(2), ActionKind::Activated);
    assert_eq!(click(&mut ui, 1_000, at(40, 2)), [chosen]);
    assert_eq!(click(&mut ui, 1_501, at(40, 2)), [], "trop tard");
    assert_eq!(click(&mut ui, 2_001, at(42, 2)), [opened], "500 ms juste");
    assert_eq!(click(&mut ui, 2_100, at(42, 2)), [], "troisième clic");
    assert_eq!(click(&mut ui, 2_200, at(42, 2)), [opened]);
    assert_eq!(click(&mut ui, 3_000, at(40, 2)), []);
    assert_eq!(click(&mut ui, 3_100, at(80, 2)), [], "ailleurs");
    // Entrée ne dépend pas du délai.
    send(&mut ui, Input::KeyDown(Key::Enter, Mods::NONE));
    assert_eq!(ui.drain_actions().last().unwrap().kind, opened);
}

/// Changer le modèle efface les rangées déjà montrées : aucune ne reste dans
/// la réserve de textes du magasin (recherche dans toute la réserve, pas
/// seulement les effacements vus).
#[test]
fn replacing_the_model_leaves_no_row_in_the_text_store() {
    let env = Env::new();
    let (mut ui, l, _) = setup(&env, 50, false);
    assert!(
        ui.texts_mut().residue("Rangée 3".as_bytes()) >= 1,
        "le détecteur voit la rangée montrée"
    );
    ui.update::<List, _>(l, |li, texts| {
        li.set_model(texts, Box::new(vec!["Volume verrouillé".to_owned()]));
        (jaspe_ui::Reply::REPAINT, ())
    })
    .unwrap();
    // Avant même le dessin suivant : plus aucune copie.
    for row in 0..8 {
        let needle = format!("Rangée {row}");
        assert_eq!(ui.texts_mut().residue(needle.as_bytes()), 0, "{needle}");
    }
    frame(&mut ui, W, H);
    assert_eq!(ui.texts_mut().residue("Rangée".as_bytes()), 0);
}

/// La copie de travail de la liste (la dernière rangée relue du modèle) ne
/// garde rien derrière elle : une rangée plus longue que la suivante est mise
/// à zéro avant que la suivante soit écrite, et le changement de modèle la
/// vide.
#[test]
fn the_scratch_row_keeps_nothing_behind_it_and_is_emptied_by_a_new_model() {
    let env = Env::new();
    let (mut ui, l, _) = setup(&env, 50, false);
    assert!(
        list(&ui, l).scratch_residue("Rangée".as_bytes()),
        "le détecteur voit la dernière rangée relue"
    );
    // Une rangée longue puis une courte : la fin de la longue ne reste pas.
    ui.update::<List, _>(l, |li, texts| {
        li.set_model(
            texts,
            Box::new(vec![
                "Rangée très longue qui dépasse toutes les suivantes".to_owned(),
                "Rangée 1".to_owned(),
            ]),
        );
        (jaspe_ui::Reply::REPAINT, ())
    })
    .unwrap();
    assert!(!list(&ui, l).scratch_residue("Rangée".as_bytes()), "vidée");
    frame(&mut ui, W, H);
    assert!(list(&ui, l).scratch_residue("Rangée 1".as_bytes()));
    assert!(!list(&ui, l).scratch_residue("dépasse".as_bytes()));
}

/// Une liste détruite (fenêtre fermée, volume ouvert) ne rend pas au tas la
/// dernière rangée relue : sa copie de travail est mise à zéro à la chute. La
/// dernière rangée est vue deux fois par le témoin (sa case et cette copie).
#[test]
fn a_dropped_list_wipes_its_scratch_row() {
    let env = Env::new();
    let (ui, _l, _) = setup(&env, 50, false);
    jaspe_wipe::witness::reset();
    drop(ui);
    let most = (0..50)
        .map(|row| jaspe_wipe::witness::count(format!("Rangée {row}").as_bytes()))
        .max()
        .unwrap_or(0);
    assert!(most >= 2, "la copie de travail est effacée à la chute");
}

/// Modèle qui écrit chaque rangée octet par octet (« Pièce n »).
struct Pieces;

impl ListModel for Pieces {
    fn len(&self) -> usize {
        40
    }

    fn text(&self, index: usize, out: &mut Vec<u8>) {
        for b in format!("Pièce {index} d'un nom du volume").bytes() {
            out.push(b);
        }
    }
}

/// Un modèle qui écrit chaque rangée en plusieurs ajouts (le contrat : il
/// allonge seulement) ne laisse rien dans la copie de travail finale : ni dans
/// sa longueur, ni derrière, après un changement de modèle.
#[test]
fn a_model_that_writes_a_row_in_pieces_leaves_nothing_in_the_final_scratch() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let l = List::add(&mut ui, root, Box::new(Pieces), false).unwrap();
    frame(&mut ui, W, H);
    assert!(list(&ui, l).scratch_residue("Pièce".as_bytes()), "montrée");
    ui.update::<List, _>(l, |li, texts| {
        li.set_model(texts, Box::new(Vec::<String>::new()));
        (Reply::default(), ())
    })
    .unwrap();
    assert!(!list(&ui, l).scratch_residue("Pièce".as_bytes()));
}

/// La recherche dans la copie de travail ne lit que de la mémoire
/// initialisée : une rangée de 9 octets puis une de 10 (la capacité a grossi
/// sans que tout y soit écrit) ne la fait pas lire plus loin que ce qui a été
/// écrit.
#[test]
fn the_scratch_search_reads_only_what_was_written() {
    let env = Env::new();
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let rows = vec!["123456789".to_owned(), "0123456789".to_owned()];
    let l = List::add(&mut ui, root, Box::new(rows), false).unwrap();
    frame(&mut ui, W, H);
    assert!(list(&ui, l).scratch_residue(b"0123456789"));
    assert!(!list(&ui, l).scratch_residue(b"absent"));
}
