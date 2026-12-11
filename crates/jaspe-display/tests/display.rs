//! Liste d'affichage : bornes, rognages, emprise, rendu des formes et
//! délégation des textes et des icônes.

use jaspe_display::{
    ClipStack, DisplayList, Item, MAX_CLIP_DEPTH, MAX_ITEMS, Painter, TextId, TextRef, bounds,
    draw, shape_bounds,
};
use jaspe_geom::{Dir, Point, Rect};
use jaspe_icons::{IconId, IconSize};
use jaspe_raster::{Canvas, Color};
use jaspe_theme::{AppPalette, Scheme, Theme, Token, app_palette};

const W: u32 = 32;
const H: u32 = 24;

/// Peintre de test : encre fixe, texte peint en aplat sur tout le canevas
/// (le rognage seul le borne), appels comptés.
struct Fake {
    ink: Option<Rect>,
    texts: Vec<(TextRef, Point)>,
    icons: u32,
}

impl Fake {
    fn new(ink: Option<Rect>) -> Self {
        Self {
            ink,
            texts: Vec::new(),
            icons: 0,
        }
    }
}

impl Painter for Fake {
    fn text_ink(&self, _: &TextRef) -> Option<Rect> {
        self.ink
    }

    fn draw_text(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &TextRef,
        origin: Point,
        color: Color,
        _: Color,
    ) {
        self.texts.push((*text, origin));
        canvas.fill_rect(Rect::from_ltrb(-100, -100, 100, 100), color);
    }

    fn draw_icon(
        &mut self,
        _: &mut Canvas<'_>,
        _: IconId,
        _: IconSize,
        _: Point,
        _: Option<Color>,
        _: &AppPalette,
    ) {
        self.icons += 1;
    }
}

fn icon() -> IconId {
    jaspe_icons::Atlas::parse(jaspe_iconpark::ATLAS)
        .unwrap()
        .id("check")
        .unwrap()
}

fn palette() -> AppPalette {
    app_palette(Scheme::Etincelle, Theme::Light)
}

fn argb(t: Token) -> u32 {
    Color::from_argb(palette().get(t).argb()).argb()
}

fn text(origin: Point) -> Item {
    Item::Text {
        origin,
        text: TextId::new(3, 1),
        rev: 7,
        width: None,
        lines: 1,
        dir: Dir::Ltr,
        color: Token::Texte,
    }
}

fn render(items: &[Item], painter: &mut Fake, base: Rect, d: (i32, i32)) -> (Vec<u32>, u32) {
    let mut px = vec![0u32; (W * H) as usize];
    let missing = {
        let mut c = Canvas::new(&mut px, W, H, W as usize).unwrap();
        draw(&mut c, items, base, d, &palette(), painter)
    };
    (px, missing)
}

fn at(px: &[u32], x: u32, y: u32) -> u32 {
    px[(y * W + x) as usize]
}

#[test]
fn items_beyond_the_cap_are_dropped_and_counted() {
    let mut l = DisplayList::new();
    let r = Item::Rect {
        rect: Rect::from_ltrb(0, 0, 1, 1),
        color: Token::Surface,
    };
    for _ in 0..MAX_ITEMS + 3 {
        l.push(r);
    }
    assert_eq!(l.items().len(), MAX_ITEMS);
    assert_eq!(l.dropped(), 3);
    let mut m = DisplayList::new();
    m.assign(&l);
    assert!(m.same_items(&l));
    assert_eq!(m.dropped(), 3);
    l.clear();
    assert!(l.items().is_empty());
    assert_eq!(l.dropped(), 0);
    assert!(l.capacity() >= MAX_ITEMS);
}

#[test]
fn a_rect_is_drawn_offset_and_clipped_to_the_base() {
    let items = [Item::Rect {
        rect: Rect::from_ltrb(0, 0, 10, 10),
        color: Token::Encre,
    }];
    let (px, missing) = render(
        &items,
        &mut Fake::new(None),
        Rect::from_ltrb(0, 0, 6, 10),
        (2, 1),
    );
    assert_eq!(missing, 0);
    assert_eq!(at(&px, 2, 1), argb(Token::Encre));
    assert_eq!(at(&px, 7, 1), argb(Token::Encre));
    // Hors de la base (x ≥ 6 dans la liste, 8 dans le canevas).
    assert_eq!(at(&px, 8, 1), 0);
    assert_eq!(at(&px, 1, 1), 0);
}

#[test]
fn nested_clips_beyond_the_depth_draw_nothing_until_they_unwind() {
    let mut items = Vec::new();
    for _ in 0..=MAX_CLIP_DEPTH {
        items.push(Item::PushClip(Rect::from_ltrb(0, 0, 4, 4)));
    }
    items.push(Item::Rect {
        rect: Rect::from_ltrb(0, 0, 32, 24),
        color: Token::Danger,
    });
    items.push(Item::PopClip);
    // Retour à la profondeur maximale : on redessine.
    items.push(Item::Rect {
        rect: Rect::from_ltrb(0, 0, 1, 1),
        color: Token::Encre,
    });
    let (px, _) = render(
        &items,
        &mut Fake::new(None),
        Rect::from_ltrb(0, 0, 32, 24),
        (0, 0),
    );
    assert_eq!(at(&px, 0, 0), argb(Token::Encre));
    assert_eq!(at(&px, 1, 1), 0);
    assert_eq!(at(&px, 5, 5), 0);

    let mut s = ClipStack::new(Rect::from_ltrb(0, 0, 8, 8));
    s.pop();
    assert_eq!(s.current(), Rect::from_ltrb(0, 0, 8, 8));
}

#[test]
fn shapes_are_drawn_at_the_offset() {
    let items = [Item::Rect {
        rect: Rect::from_ltrb(0, 0, 3, 3),
        color: Token::Encre,
    }];
    let (px, _) = render(
        &items,
        &mut Fake::new(None),
        Rect::from_ltrb(-10, -10, 32, 24),
        (2, 1),
    );
    assert_eq!(at(&px, 1, 1), 0);
    assert_eq!(at(&px, 2, 1), argb(Token::Encre));
    assert_eq!(at(&px, 4, 3), argb(Token::Encre));
    assert_eq!(at(&px, 5, 3), 0);
}

#[test]
fn nothing_reaches_the_painter_under_an_empty_clip() {
    let mut p = Fake::new(Some(Rect::from_ltrb(0, 0, 4, 4)));
    let items = [
        Item::PushClip(Rect::EMPTY),
        Item::Icon {
            origin: Point::new(0, 0),
            icon: icon(),
            size: IconSize::S16,
            line: None,
        },
        text(Point::new(0, 0)),
        Item::PopClip,
    ];
    let (px, _) = render(&items, &mut p, Rect::from_ltrb(0, 0, 32, 24), (0, 0));
    assert_eq!(p.icons, 0);
    assert!(p.texts.is_empty());
    assert!(px.iter().all(|&v| v == 0));
}

#[test]
fn a_text_is_clipped_to_its_ink_and_drawn_at_its_offset_origin() {
    let ink = Rect::from_ltrb(1, 1, 5, 3);
    let mut p = Fake::new(Some(ink));
    let items = [text(Point::new(10, 10))];
    let (px, missing) = render(&items, &mut p, Rect::from_ltrb(0, 0, 100, 100), (-8, -8));
    assert_eq!(missing, 0);
    assert_eq!(p.texts.len(), 1);
    assert_eq!(p.texts[0].1, Point::new(2, 2));
    assert_eq!(p.texts[0].0.text, TextId::new(3, 1));
    assert_eq!(p.texts[0].0.rev, 7);
    // Encre (11..15, 11..13) dans la liste, (3..7, 3..5) dans le canevas.
    assert_eq!(at(&px, 3, 3), argb(Token::Texte));
    assert_eq!(at(&px, 6, 4), argb(Token::Texte));
    assert_eq!(at(&px, 7, 4), 0);
    assert_eq!(at(&px, 3, 5), 0);
}

#[test]
fn a_missing_text_is_counted_and_not_drawn() {
    let mut p = Fake::new(None);
    let items = [text(Point::new(0, 0))];
    let (px, missing) = render(&items, &mut p, Rect::from_ltrb(0, 0, 10, 10), (0, 0));
    assert_eq!(missing, 1);
    assert!(p.texts.is_empty());
    assert!(px.iter().all(|&v| v == 0));
    let (_, missing) = bounds(&items, Rect::from_ltrb(0, 0, 10, 10), &p);
    assert_eq!(missing, 1);
}

#[test]
fn bounds_cover_shapes_strate_text_ink_and_icons_within_the_clips() {
    let p = Fake::new(Some(Rect::from_ltrb(0, 0, 3, 2)));
    let items = [
        Item::Strate {
            rect: Rect::from_ltrb(2, 2, 6, 6),
            pan: 1,
            offset: 2,
        },
        Item::PushClip(Rect::from_ltrb(0, 0, 20, 20)),
        text(Point::new(18, 18)),
        Item::PopClip,
        Item::Effect {
            rect: Rect::from_ltrb(0, 0, 50, 50),
            opacity: 128,
            elevation: 2,
            material: None,
        },
    ];
    let (b, missing) = bounds(&items, Rect::from_ltrb(0, 0, 100, 100), &p);
    assert_eq!(missing, 0);
    // Strate jusqu'à y = 8 ; texte (18..21, 18..20) rogné à 20.
    assert_eq!(b, Rect::from_ltrb(2, 2, 20, 20));
    assert_eq!(
        shape_bounds(&Item::Icon {
            origin: Point::new(1, 2),
            icon: icon(),
            size: IconSize::S16,
            line: None,
        }),
        Rect::from_ltrb(1, 2, 17, 18)
    );
    assert_eq!(shape_bounds(&items[2]), Rect::EMPTY);
    // Strate seule : son décalage compte.
    let (b, _) = bounds(&items[..1], Rect::from_ltrb(0, 0, 100, 100), &p);
    assert_eq!(b, Rect::from_ltrb(2, 2, 6, 8));
}

#[test]
fn icons_go_to_the_painter_and_effects_draw_nothing() {
    let mut p = Fake::new(None);
    let items = [
        Item::Effect {
            rect: Rect::from_ltrb(0, 0, 50, 50),
            opacity: 10,
            elevation: 0,
            material: None,
        },
        Item::Icon {
            origin: Point::new(0, 0),
            icon: icon(),
            size: IconSize::S16,
            line: Some(Token::Texte),
        },
    ];
    let (px, _) = render(&items, &mut p, Rect::from_ltrb(0, 0, 50, 50), (0, 0));
    assert_eq!(p.icons, 1);
    assert!(px.iter().all(|&v| v == 0));
}
