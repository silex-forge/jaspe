//! Une fenêtre donnée au moteur : les pixels que le processeur en montrerait,
//! sans que le tampon arrière y serve.

#![allow(clippy::arithmetic_side_effects)]

use alloc::boxed::Box;
use alloc::vec::Vec;

use jaspe_text::Font;

use super::*;

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
/// Ce qu'aucune peinture n'écrit.
const MARK: Color = Color::from_argb(0x0012_3456);

struct NoApps;

impl AppList for NoApps {
    fn len(&self) -> usize {
        0
    }
    fn name(&self, _: usize) -> &str {
        ""
    }
    fn role(&self, _: usize) -> &str {
        ""
    }
    fn icon(&self, _: usize) -> Option<IconId> {
        None
    }
}

/// La fenêtre entière, peinte d'un coup par ce que le processeur emploie, puis
/// découpée à sa forme.
fn reference(d: &mut Desktop<'_, '_>, id: WindowId, size: Size) -> Vec<u32> {
    let scale = d.scale;
    let rect = d.seat.stack().rect(id).unwrap();
    let client = d.seat.stack().client_rect(id).unwrap();
    let (dx, dy) = (-rect.x0(), -rect.y0());
    let place = Placed {
        rect: rect.translate(dx, dy),
        client: client.translate(dx, dy),
        chrome: d.seat.chrome(id),
    };
    let mut all = Surface::new(size.width, size.height, MARK)
        .unwrap()
        .with_scale(scale);
    let mut res = Resources {
        palette: d.palette,
        glyphs: &mut d.glyphs,
        icons: &mut d.icons,
    };
    let frame = d.frames[id.slot()].as_ref().unwrap();
    let foot = window_foot(place.rect);
    paint_window(&mut all.canvas(), &mut res, frame, place, d.look, foot);
    let shape = scale.pan_rect(&PanRect::new(place.rect, WINDOW_PAN));
    let strate = shape.translate(0, STRATE * i32::from(scale.factor()));
    let inside = |x: i32, y: i32| {
        let holds = |s: &PanRect| s.row_span(y).is_some_and(|s| (s.x0..s.x1).contains(&x));
        holds(&shape) || holds(&strate)
    };
    let width = i32::try_from(size.width).unwrap();
    (0..)
        .zip(all.data())
        .map(|(i, p)| {
            if inside(i % width, i / width) {
                p | 0xFF00_0000
            } else {
                0
            }
        })
        .collect()
}

/// Huit zones d'une fenêtre (entière, coins, bords, milieu) donnent les pixels
/// du processeur, aux trois échelles, chaque sens, avec un tampon transparent, trop petit ou d'une autre
/// échelle ; et le tampon arrière garde les siens.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_window_is_painted_without_the_back_buffer() {
    let font = Font::parse(ATKINSON).unwrap();
    let (regular, strong) = ([font.with_weight(400)], [font.with_weight(600)]);
    let atlas = Atlas::parse(jaspe_iconpark::ATLAS).unwrap();
    for case in 0..12 {
        let factor = case % 3 + 1;
        let scale = Scale::new(factor).unwrap();
        let k = u32::from(factor);
        let look = Look {
            scheme: Scheme::DEFAULT,
            theme: Theme::Dark,
            dir: if case % 2 == 0 { Dir::Ltr } else { Dir::Rtl },
            scale: Some(scale),
        };
        let fonts = Fonts {
            regular: &regular,
            strong: &strong,
        };
        let screen = Size::new(700 * k + 1, 420 * k + 1);
        let apps = Box::new(NoApps);
        let texts = DesktopTexts::FR;
        let mut d = Desktop::new(fonts, atlas.clone(), screen, look, apps, &texts).unwrap();
        let spec = WindowSpec {
            app: "Essai",
            title: "Une fenêtre",
            icon: None,
            size: Size::new(300, 160),
            min: Size::new(100, 80),
        };
        let id = if case == 9 {
            d.open_system_window(&spec).unwrap()
        } else {
            d.open_window(&spec).unwrap()
        };
        let buffer = d.buffer(id).unwrap();
        // Des pixels bruts, chacun le sien, ni opaques ni vides.
        let (w, h) = (buffer.width(), buffer.height());
        let raw: Vec<u32> = (0..w * h).map(|i| (i % 200) << 24 | (i + 1)).collect();
        let raw = Pixels::new(&raw, w, h, w as usize).unwrap();
        buffer.canvas().blit(&raw, raw.bounds(), Point::ORIGIN);
        assert!(buffer.data().iter().any(|p| p >> 24 == 7), "cas {case}");
        let frame = d.frames[id.slot()].as_mut().unwrap();
        match case {
            // Refusé faute de mémoire, ou pas encore refait.
            10 => frame.buffer = Surface::scaled(Size::new(90, 50), scale, MARK).unwrap(),
            11 => frame.buffer = Surface::new(300, 160, MARK).unwrap(),
            _ => {}
        }
        d.render(&mut Surface::new(screen.width, screen.height, MARK).unwrap())
            .unwrap();
        let layer = LayerId::Window(id);
        let size = d.layer_rect(layer).unwrap().size();
        let want = reference(&mut d, id, size);
        let whole = Rect::from_origin_size(Point::ORIGIN, d.back.logical_size());
        d.back.canvas().fill_rect(whole, MARK);
        let before = d.back.data().to_vec();
        let (w, h) = (size.width.cast_signed(), size.height.cast_signed());
        let q = i32::from(factor);
        for (rank, zone) in [
            Rect::from_ltrb(0, 0, w, h),
            Rect::from_ltrb(0, 0, 1, 1),
            Rect::from_ltrb(w - 1, h - 1, w, h),
            Rect::from_ltrb(5, 30 * q, w - 3, 45 * q + 1),
            Rect::from_ltrb(0, 60 * q, w, 70 * q),
            Rect::from_ltrb(20 * q + 1, 60 * q + 1, 90 * q, 100 * q),
            Rect::from_ltrb(q, h - 9 * q, 40 * q, h - q),
            Rect::from_ltrb(w - 4 * q, 40 * q, w - q, 50 * q),
        ]
        .into_iter()
        .enumerate()
        {
            let mut got = Vec::new();
            let given = d.paint_layer(layer, size, zone, &mut |rows| {
                got.extend_from_slice(rows);
                true
            });
            let index = |v: i32| usize::try_from(v).unwrap();
            let rows = (zone.y0()..zone.y1()).map(|y| index(y * w));
            let want: Vec<u32> = rows
                .flat_map(|at| &want[at + index(zone.x0())..at + index(zone.x1())])
                .copied()
                .collect();
            assert!(given && got == want, "cas {case}, zone {rank}");
        }
        assert!(d.back.data() == before, "cas {case} : le tampon arrière");
    }
}

/// Une rangée qui n'est pas toute dans l'image est refusée : comptée vide, elle
/// décalerait toutes les suivantes. La peinture s'arrête, et le dit.
#[test]
fn a_row_out_of_the_image_is_refused() {
    let raw = [7; 12];
    let from = Pixels::new(&raw, 4, 3, 4).unwrap();
    let row = |x0, x1, y| {
        let mut line = Vec::new();
        let part = Rect::from_ltrb(x0, 0, x1, 3);
        let good = add_row(&mut line, &from, part, y, &(0..4));
        (good, line.len())
    };
    assert_eq!(row(0, 4, 2), (true, 4));
    for (x0, x1, y) in [(0, 5, 0), (-1, 4, 0), (0, 4, 3), (0, 4, -1)] {
        assert_eq!(row(x0, x1, y), (false, 0), "{x0} {x1} {y}");
    }
    let zone = Rect::from_ltrb(0, 0, 4, 5);
    let mut given = 0;
    let good = Band::new(4).unwrap().give(
        &zone,
        &mut |rows| {
            given += rows.len();
            true
        },
        |y, line| add_row(line, &from, zone, y, &(0..4)),
    );
    assert!(!good && given == 0);
}
