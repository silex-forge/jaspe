//! Défilement exposé aux widgets : étendue (vue, contenu) et décalage
//! d'une pile défilante lus au dessin et à l'événement, décalage demandé
//! par le widget, la zone redessinée quand son décalage change.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]

use jaspe_geom::{Fixed, Point, Size};
use jaspe_text::Font;
use jaspe_theme::Token;
use jaspe_ui::{
    Axis, Content, Dim, DisplayList, Event, EventCx, Fonts, Input, Item, Key, Kind,
    MemoryClipboard, Mods, PaintCx, Reply, Role, Scroll, Style, Ui, Widget, WidgetId,
};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");

fn px(v: i32) -> Fixed {
    Fixed::from_int(v)
}

/// Zone d'essai : garde le défilement vu au dernier dessin et à la
/// dernière touche ; Page suiv. demande une vue plus bas, Début le haut.
#[derive(Default)]
struct Area {
    painted: Option<Scroll>,
    seen: Option<Scroll>,
    paints: u32,
}

impl Widget for Area {
    fn role(&self) -> Role {
        Role::Group
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let Event::Key(key, _) = *event else {
            return Reply::IGNORED;
        };
        self.seen = cx.scroll();
        let Some(s) = cx.scroll() else {
            return Reply::IGNORED;
        };
        match key {
            Key::PageDown => cx.scroll_to(s.offset.saturating_add(i64::from(s.view))),
            Key::Home => cx.scroll_to(i64::MIN),
            Key::End => cx.scroll_to(i64::MAX),
            _ => return Reply::IGNORED,
        }
        Reply::HANDLED
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        self.painted = cx.scroll();
        self.paints += 1;
        // Une « poignée » au décalage : la liste change avec lui.
        if let Some(s) = self.painted {
            let r = cx.rect();
            let y = r.y0() + i32::try_from(s.offset).unwrap_or(0) / 4;
            out.push(Item::Rect {
                rect: jaspe_geom::Rect::from_ltrb(r.x1() - 4, y, r.x1(), y + 8),
                color: Token::BordureForte,
            });
        }
    }
}

fn row() -> Style {
    Style {
        width: Dim::Px(px(40)),
        height: Dim::Px(px(32)),
        ..Style::new(Kind::Leaf(Content::Fixed {
            width: px(40),
            height: px(32),
        }))
    }
}

/// Zone de 100 px de haut, dix lignes de 32 px (contenu 320 px).
fn scene<'f>(f: &'f [Font<'static>]) -> (Ui<'f, 'static>, WidgetId, WidgetId) {
    let fonts = Fonts {
        regular: f,
        strong: f,
    };
    let mut root = Style::new(Kind::Stack(Axis::Vertical));
    root.align = jaspe_ui::Align::Start;
    let mut ui = Ui::new(fonts, root).unwrap();
    let mut s = Style::new(Kind::Stack(Axis::Vertical));
    s.scroll = true;
    s.height = Dim::Px(px(100));
    s.width = Dim::Px(px(48));
    let area = ui.add(ui.root(), s, Area::default()).unwrap();
    let mut first = None;
    for _ in 0..10 {
        let id = ui.add(area, row(), jaspe_ui::Group::default()).unwrap();
        first.get_or_insert(id);
    }
    (ui, area, first.unwrap())
}

fn frame(ui: &mut Ui<'_, '_>) -> jaspe_ui::FrameStats {
    let mut work = ui.default_work();
    ui.frame(Size::new(100, 200), &mut work).unwrap()
}

fn send(ui: &mut Ui<'_, '_>, input: Input) {
    let mut work = ui.default_work();
    ui.dispatch(input, &mut MemoryClipboard::default(), &mut work)
        .unwrap();
}

fn at(offset: i64) -> Scroll {
    Scroll {
        axis: Axis::Vertical,
        view: 100,
        content: 320,
        offset,
    }
}

#[test]
fn the_extent_and_offset_reach_paint_events_and_the_application() {
    let f = vec![Font::parse(ATKINSON).unwrap()];
    let (mut ui, area, first) = scene(&f);
    frame(&mut ui);
    assert_eq!(ui.scroll(area), Some(at(0)));
    assert_eq!(at(0).max_offset(), 220);
    assert_eq!(ui.get::<Area>(area).unwrap().painted, Some(at(0)));
    // Hors d'une pile défilante : rien.
    assert_eq!(ui.scroll(first), None);
    assert_eq!(ui.scroll(ui.root()), None);
    let mut work = ui.default_work();
    ui.set_focus(Some(area), true, &mut work).unwrap();
    send(&mut ui, Input::KeyDown(Key::Left, Mods::NONE));
    assert_eq!(ui.get::<Area>(area).unwrap().seen, Some(at(0)));
}

#[test]
fn a_new_offset_repaints_the_area_itself() {
    let f = vec![Font::parse(ATKINSON).unwrap()];
    let (mut ui, area, first) = scene(&f);
    frame(&mut ui);
    let before = ui.get::<Area>(area).unwrap().paints;
    // Molette (le cœur fait défiler) : la zone voit le nouveau décalage.
    send(
        &mut ui,
        Input::Wheel {
            at: Point::new(20, 50),
            dx: 0,
            dy: 40,
        },
    );
    let st = frame(&mut ui);
    assert!(!st.laid_out);
    let a = ui.get::<Area>(area).unwrap();
    assert_eq!(a.painted, Some(at(40)));
    assert_eq!(a.paints, before + 1);
    assert_eq!(ui.scroll(area), Some(at(40)));
    assert_eq!(ui.rect(first).unwrap().y0(), -40);
    // Une image sans changement ne redessine pas la zone.
    let st = frame(&mut ui);
    assert_eq!(st.painted, 0);
}

#[test]
fn the_widget_scrolls_itself_within_its_bounds() {
    let f = vec![Font::parse(ATKINSON).unwrap()];
    let (mut ui, area, first) = scene(&f);
    frame(&mut ui);
    let mut work = ui.default_work();
    ui.set_focus(Some(area), true, &mut work).unwrap();
    let page = |ui: &mut Ui<'_, '_>| {
        send(ui, Input::KeyDown(Key::PageDown, Mods::NONE));
        frame(ui);
        ui.scroll(area).unwrap().offset
    };
    assert_eq!(page(&mut ui), 100);
    assert_eq!(page(&mut ui), 200);
    assert_eq!(page(&mut ui), 220, "borné à contenu − vue");
    assert_eq!(ui.rect(first).unwrap().y0(), -220);
    send(&mut ui, Input::KeyDown(Key::Home, Mods::NONE));
    frame(&mut ui);
    assert_eq!(ui.scroll(area), Some(at(0)), "i64::MIN borné à zéro");
    send(&mut ui, Input::KeyDown(Key::End, Mods::NONE));
    frame(&mut ui);
    assert_eq!(ui.scroll(area), Some(at(220)), "i64::MAX borné au bout");
    // Le dépassement ne s'accumule pas : un cran de molette vers le haut
    // remonte d'un cran.
    send(
        &mut ui,
        Input::Wheel {
            at: Point::new(20, 50),
            dx: 0,
            dy: -10,
        },
    );
    frame(&mut ui);
    assert_eq!(ui.scroll(area), Some(at(210)));
}

#[test]
fn the_application_sets_the_offset() {
    let f = vec![Font::parse(ATKINSON).unwrap()];
    let (mut ui, area, first) = scene(&f);
    frame(&mut ui);
    ui.set_scroll(area, 64).unwrap();
    frame(&mut ui);
    assert_eq!(ui.scroll(area), Some(at(64)));
    assert_eq!(ui.get::<Area>(area).unwrap().painted, Some(at(64)));
    ui.set_scroll(area, 1 << 40).unwrap();
    frame(&mut ui);
    assert_eq!(ui.scroll(area), Some(at(220)));
    ui.set_scroll(area, -5).unwrap();
    frame(&mut ui);
    assert_eq!(ui.scroll(area), Some(at(0)));
    // Un décalage négatif est le haut : rien à replacer.
    ui.set_scroll(area, -5).unwrap();
    assert_eq!(frame(&mut ui).placed, 0);
    // Sans effet hors d'une pile défilante (rien à replacer) ;
    // identifiant périmé refusé.
    ui.set_scroll(first, 10).unwrap();
    assert_eq!(frame(&mut ui).placed, 0);
    ui.remove(first).unwrap();
    assert!(ui.set_scroll(first, 10).is_err());
    frame(&mut ui);
    assert_eq!(
        ui.scroll(area).map(|s| s.content),
        Some(288),
        "le contenu suit les enfants"
    );
}

#[test]
fn a_steady_scroll_area_does_not_allocate() {
    let f = vec![Font::parse(ATKINSON).unwrap()];
    let (mut ui, area, _) = scene(&f);
    frame(&mut ui);
    let mut work = ui.default_work();
    ui.set_focus(Some(area), true, &mut work).unwrap();
    let cycle = |ui: &mut Ui<'_, '_>| {
        for k in [Key::PageDown, Key::End, Key::Home] {
            send(ui, Input::KeyDown(k, Mods::NONE));
            frame(ui);
        }
        send(
            ui,
            Input::Wheel {
                at: Point::new(20, 50),
                dx: 0,
                dy: 30,
            },
        );
        frame(ui);
    };
    cycle(&mut ui);
    let before = ui.allocations();
    for _ in 0..4 {
        cycle(&mut ui);
    }
    assert_eq!(ui.allocations(), before);
}

#[test]
fn an_offset_set_before_the_first_frame_is_kept() {
    let f = vec![Font::parse(ATKINSON).unwrap()];
    let (mut ui, area, first) = scene(&f);
    ui.set_scroll(area, 150).unwrap();
    frame(&mut ui);
    assert_eq!(ui.scroll(area), Some(at(150)));
    assert_eq!(ui.rect(first).unwrap().y0(), -150);
    // Au-delà du bout : borné au placement, et le dépassement n'est pas
    // gardé (le contenu qui grandit ne le fait pas réapparaître).
    ui.set_scroll(area, 5000).unwrap();
    frame(&mut ui);
    assert_eq!(ui.scroll(area), Some(at(220)));
    let mut st = ui.style(area).unwrap();
    st.height = Dim::Px(px(50));
    ui.set_style(area, st).unwrap();
    frame(&mut ui);
    let s = ui.scroll(area).unwrap();
    assert_eq!((s.view, s.offset), (50, 220));
}

#[test]
fn requests_between_two_frames_add_up() {
    let f = vec![Font::parse(ATKINSON).unwrap()];
    let (mut ui, area, _) = scene(&f);
    frame(&mut ui);
    let mut work = ui.default_work();
    ui.set_focus(Some(area), true, &mut work).unwrap();
    // Répétition du clavier plus rapide que les images : l'événement voit
    // le décalage demandé par le précédent.
    send(&mut ui, Input::KeyDown(Key::PageDown, Mods::NONE));
    send(&mut ui, Input::KeyDown(Key::PageDown, Mods::NONE));
    assert_eq!(ui.get::<Area>(area).unwrap().seen.unwrap().offset, 100);
    frame(&mut ui);
    assert_eq!(ui.scroll(area), Some(at(200)));
}

#[test]
fn a_horizontal_stack_reports_its_width() {
    let f = vec![Font::parse(ATKINSON).unwrap()];
    let fonts = Fonts {
        regular: &f,
        strong: &f,
    };
    let mut root = Style::new(Kind::Stack(Axis::Vertical));
    root.align = jaspe_ui::Align::Start;
    let mut ui = Ui::new(fonts, root).unwrap();
    let mut s = Style::new(Kind::Stack(Axis::Horizontal));
    s.scroll = true;
    s.height = Dim::Px(px(32));
    s.width = Dim::Px(px(100));
    let area = ui.add(ui.root(), s, Area::default()).unwrap();
    for _ in 0..10 {
        ui.add(area, row(), jaspe_ui::Group::default()).unwrap();
    }
    ui.set_scroll(area, 30).unwrap();
    frame(&mut ui);
    assert_eq!(
        ui.scroll(area),
        Some(Scroll {
            axis: Axis::Horizontal,
            view: 100,
            content: 400,
            offset: 30,
        })
    );
}
