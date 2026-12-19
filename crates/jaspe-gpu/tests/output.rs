//! La conduite de l'écran contre le faux pilote : carte prise, zones
//! abîmées seules présentées, curseur matériel, définition changée,
//! pilote mort puis relancé, carte absente.

use jaspe_geom::{Point, Rect, Size};
use jaspe_gpu::fake::FakeCard;
use jaspe_gpu::{CURSOR_SIDE, Card, Output, Switch};
use jaspe_raster::{Color, Pixels, Surface};

const SMALL: Size = Size::new(64, 48);
const LARGE: Size = Size::new(128, 80);
const LIMIT: Size = Size::new(3840, 2160);

/// Une image reconnaissable : chaque pixel dit sa place.
struct Image {
    size: Size,
    px: Vec<u32>,
}

impl Image {
    fn pixels(&self) -> Pixels<'_> {
        Pixels::new(
            &self.px,
            self.size.width,
            self.size.height,
            self.size.width as usize,
        )
        .unwrap()
    }

    fn data(&self) -> &[u32] {
        &self.px
    }
}

fn frame(size: Size, salt: u32) -> Image {
    let px = (0..size.height)
        .flat_map(|y| (0..size.width).map(move |x| (x, y)))
        .map(|(x, y)| {
            let v = (x * 7 + y * 13 + salt) & 0xFF;
            0xFF00_0000 | v << 16 | (255 - v) << 8 | salt & 0xFF
        })
        .collect();
    Image { size, px }
}

fn whole(size: Size) -> Rect {
    Rect::from_origin_size(Point::ORIGIN, size)
}

/// Présente `rect` de `image` par la conduite, puis la présentation.
fn show(
    output: &mut Output,
    card: &mut FakeCard,
    firmware: &mut Surface,
    image: &Image,
    rect: Rect,
) -> Switch {
    if !output.write(card, &image.pixels(), rect) {
        firmware.canvas().blit(&image.pixels(), rect, rect.origin());
    }
    output.finish(card)
}

fn arrow() -> Vec<u32> {
    let side = CURSOR_SIDE as usize;
    (0..side * side)
        .map(|i| if i % side <= i / side { 0xFFFF_FFFF } else { 0 })
        .collect()
}

#[test]
fn without_a_card_the_firmware_shows_everything() {
    let mut card = FakeCard::new(None);
    let mut output = Output::new(LIMIT);
    assert_eq!(output.tick(&mut card), Switch::Stay);
    assert_eq!(output.card(), None);
    let mut firmware = Surface::new(64, 48, Color::from_argb(0)).unwrap();
    let image = frame(SMALL, 1);
    assert_eq!(
        show(&mut output, &mut card, &mut firmware, &image, whole(SMALL)),
        Switch::Stay
    );
    assert!(firmware.data() == image.data());
    assert_eq!(card.calls().acquire, 0, "rien à prendre");
    assert_eq!(
        output.cursor(&mut card, &arrow(), Some(Point::new(3, 3))),
        Switch::Stay
    );
    assert_eq!(card.calls().shapes, 0);
}

#[test]
fn the_card_shows_exactly_what_the_firmware_would() {
    let mut card = FakeCard::new(Some(SMALL));
    let mut output = Output::new(LIMIT);
    assert_eq!(output.tick(&mut card), Switch::Card(SMALL));
    assert!(output.hardware_cursor());
    let image = frame(SMALL, 2);
    let mut firmware = Surface::new(64, 48, Color::from_argb(0)).unwrap();
    assert_eq!(
        show(&mut output, &mut card, &mut firmware, &image, whole(SMALL)),
        Switch::Stay
    );
    assert!(card.screen() == image.data(), "la carte montre l'image");
    assert!(
        firmware.data() == Surface::new(64, 48, Color::from_argb(0)).unwrap().data(),
        "le micrologiciel n'est plus écrit"
    );
    let mut gop = Surface::new(64, 48, Color::from_argb(0)).unwrap();
    gop.canvas()
        .blit(&image.pixels(), whole(SMALL), Point::ORIGIN);
    assert!(card.screen() == gop.data(), "identique au pixel au GOP");
    assert_eq!(card.calls().pixels, u64::from(SMALL.width * SMALL.height));
    // Rien d'abîmé : rien de présenté.
    assert_eq!(output.finish(&mut card), Switch::Stay);
    assert_eq!(card.calls().presents, 1);
}

#[test]
fn only_damaged_zones_are_presented() {
    let mut card = FakeCard::new(Some(SMALL));
    let mut output = Output::new(LIMIT);
    let mut firmware = Surface::new(1, 1, Color::from_argb(0)).unwrap();
    output.tick(&mut card);
    show(
        &mut output,
        &mut card,
        &mut firmware,
        &frame(SMALL, 3),
        whole(SMALL),
    );
    let before = card.calls().pixels;
    let next = frame(SMALL, 4);
    let zone = Rect::from_ltrb(10, 20, 18, 24);
    show(&mut output, &mut card, &mut firmware, &next, zone);
    assert_eq!(card.calls().pixels - before, 32, "8 × 4 pixels seulement");
    let old = frame(SMALL, 3);
    for y in 0..48i32 {
        for x in 0..64i32 {
            let at = usize::try_from(y * 64 + x).unwrap();
            let want = if zone.contains(Point::new(x, y)) {
                next.data()[at]
            } else {
                old.data()[at]
            };
            assert_eq!(card.screen()[at], want, "{x},{y}");
        }
    }
    // Une zone hors de l'écran est rognée, sans erreur.
    let outside = Rect::from_ltrb(60, 40, 200, 200);
    show(&mut output, &mut card, &mut firmware, &next, outside);
    assert_eq!(card.calls().pixels - before, 32 + 4 * 8);
}

#[test]
fn beyond_sixteen_zones_they_are_merged() {
    let mut card = FakeCard::new(Some(SMALL));
    let mut output = Output::new(LIMIT);
    output.tick(&mut card);
    let image = frame(SMALL, 5);
    for i in 0..20 {
        assert!(output.write(
            &mut card,
            &image.pixels(),
            Rect::from_ltrb(i * 2, 0, i * 2 + 1, 1)
        ));
    }
    assert_eq!(output.finish(&mut card), Switch::Stay);
    assert_eq!(card.calls().presents, 1);
    // Les dix-sept premières fondues en une (33 pixels), puis trois.
    assert_eq!(card.calls().pixels, 33 + 3);
}

#[test]
fn the_cursor_shape_goes_once_then_only_its_place() {
    let mut card = FakeCard::new(Some(SMALL));
    let mut output = Output::new(LIMIT);
    output.tick(&mut card);
    let shape = arrow();
    for at in [
        Point::new(5, 5),
        Point::new(9, 7),
        Point::new(9, 7),
        Point::new(1, 2),
    ] {
        assert_eq!(output.cursor(&mut card, &shape, Some(at)), Switch::Stay);
        assert_eq!(card.cursor_at(), Some(at));
    }
    assert_eq!(card.calls().shapes, 1, "la forme, une fois");
    assert_eq!(card.calls().moves, 3, "une place par mouvement");
    assert!(card.cursor() == shape.as_slice());
    // Caché, puis remontré : la forme est redonnée.
    assert_eq!(output.cursor(&mut card, &shape, None), Switch::Stay);
    assert_eq!(card.cursor_at(), None);
    assert_eq!(card.calls().hides, 1);
    output.cursor(&mut card, &shape, None);
    assert_eq!(card.calls().hides, 1, "déjà caché");
    output.cursor(&mut card, &shape, Some(Point::new(4, 4)));
    assert_eq!(card.calls().shapes, 2);
    assert_eq!(card.cursor_at(), Some(Point::new(4, 4)));
    // Une autre forme (thème changé) : redonnée.
    let mut dark = shape.clone();
    dark[0] = 0xFF00_0000;
    output.cursor(&mut card, &dark, Some(Point::new(4, 4)));
    assert_eq!(card.calls().shapes, 3);
    assert!(card.cursor() == dark.as_slice());
}

#[test]
fn without_hardware_cursor_the_compositor_draws_it() {
    let mut card = FakeCard::new(Some(SMALL)).without_cursor();
    let mut output = Output::new(LIMIT);
    assert_eq!(output.tick(&mut card), Switch::Card(SMALL));
    assert!(!output.hardware_cursor());
    output.cursor(&mut card, &arrow(), Some(Point::new(1, 1)));
    assert_eq!(card.calls().shapes, 0);
}

#[test]
fn a_new_definition_is_taken_and_redrawn_at_its_size() {
    let mut card = FakeCard::new(Some(SMALL));
    let mut output = Output::new(LIMIT);
    let mut firmware = Surface::new(1, 1, Color::from_argb(0)).unwrap();
    output.tick(&mut card);
    show(
        &mut output,
        &mut card,
        &mut firmware,
        &frame(SMALL, 6),
        whole(SMALL),
    );
    output.cursor(&mut card, &arrow(), Some(Point::new(30, 20)));
    assert_eq!(output.tick(&mut card), Switch::Stay, "même génération");
    card.set_mode(Some(LARGE));
    assert_eq!(output.tick(&mut card), Switch::Card(LARGE));
    assert_eq!(output.card(), Some(LARGE));
    let big = frame(LARGE, 7);
    assert_eq!(
        show(&mut output, &mut card, &mut firmware, &big, whole(LARGE)),
        Switch::Stay
    );
    assert!(card.screen() == big.data());
    // Le curseur est redonné à l'image nouvelle.
    output.cursor(&mut card, &arrow(), Some(Point::new(30, 20)));
    assert_eq!(card.calls().shapes, 2);
    assert_eq!(card.cursor_at(), Some(Point::new(30, 20)));
}

#[test]
fn a_stale_image_at_presentation_is_taken_again() {
    let mut card = FakeCard::new(Some(SMALL));
    let mut output = Output::new(LIMIT);
    let mut firmware = Surface::new(1, 1, Color::from_argb(0)).unwrap();
    output.tick(&mut card);
    card.set_mode(Some(SMALL));
    assert_eq!(
        show(
            &mut output,
            &mut card,
            &mut firmware,
            &frame(SMALL, 8),
            whole(SMALL)
        ),
        Switch::Card(SMALL),
        "présentation refusée : image reprise, tout à redessiner"
    );
    assert_eq!(card.calls().acquire, 2);
    let image = frame(SMALL, 9);
    show(&mut output, &mut card, &mut firmware, &image, whole(SMALL));
    assert!(card.screen() == image.data());
}

#[test]
fn a_dead_driver_sends_back_to_the_firmware_until_it_returns() {
    let mut card = FakeCard::new(Some(SMALL));
    card.die_at_present(2);
    let mut output = Output::new(LIMIT);
    let mut firmware = Surface::new(64, 48, Color::from_argb(0)).unwrap();
    output.tick(&mut card);
    output.cursor(&mut card, &arrow(), Some(Point::new(8, 8)));
    show(
        &mut output,
        &mut card,
        &mut firmware,
        &frame(SMALL, 10),
        whole(SMALL),
    );
    // Le pilote meurt à la deuxième présentation.
    let image = frame(SMALL, 11);
    assert_eq!(
        show(
            &mut output,
            &mut card,
            &mut firmware,
            &image,
            Rect::from_ltrb(0, 0, 4, 4)
        ),
        Switch::Firmware
    );
    assert_eq!(output.card(), None);
    assert!(
        !output.hardware_cursor(),
        "le compositeur redessine le curseur"
    );
    // Le compositeur redessine tout sur le micrologiciel.
    show(&mut output, &mut card, &mut firmware, &image, whole(SMALL));
    assert!(firmware.data() == image.data());
    // Tant que le pilote se tait, il reste sur le micrologiciel.
    for _ in 0..3 {
        assert_eq!(output.tick(&mut card), Switch::Stay);
    }
    // Relancé, il reprend la carte, tout présenté, curseur remontré.
    card.restart();
    assert_eq!(output.tick(&mut card), Switch::Card(SMALL));
    let again = frame(SMALL, 12);
    show(&mut output, &mut card, &mut firmware, &again, whole(SMALL));
    assert!(card.screen() == again.data());
    output.cursor(&mut card, &arrow(), Some(Point::new(8, 8)));
    assert_eq!(card.calls().shapes, 2);
    assert_eq!(card.cursor_at(), Some(Point::new(8, 8)));
}

/// Un pilote relancé tout de suite (le superviseur n'attend pas) ne fait
/// pas reprendre la carte au battement qui suit la perte : le
/// micrologiciel montre d'abord une image entière, puis la carte est
/// reprise au battement d'après.
#[test]
fn after_a_loss_the_firmware_shows_one_frame_before_the_card_is_taken_again() {
    let mut card = FakeCard::new(Some(SMALL));
    card.die_at_present(2);
    let mut output = Output::new(LIMIT);
    let mut firmware = Surface::new(64, 48, Color::from_argb(0)).unwrap();
    output.tick(&mut card);
    show(
        &mut output,
        &mut card,
        &mut firmware,
        &frame(SMALL, 1),
        whole(SMALL),
    );
    let image = frame(SMALL, 2);
    assert_eq!(
        show(&mut output, &mut card, &mut firmware, &image, whole(SMALL)),
        Switch::Firmware
    );
    card.restart();
    assert_eq!(
        output.tick(&mut card),
        Switch::Stay,
        "la carte reprise sans repos"
    );
    show(&mut output, &mut card, &mut firmware, &image, whole(SMALL));
    assert!(firmware.data() == image.data());
    assert_eq!(output.tick(&mut card), Switch::Card(SMALL));
}

#[test]
fn a_silent_driver_at_the_heartbeat_sends_back_to_the_firmware() {
    let mut card = FakeCard::new(Some(SMALL));
    let mut output = Output::new(LIMIT);
    output.tick(&mut card);
    card.die();
    assert_eq!(output.tick(&mut card), Switch::Firmware);
    assert_eq!(
        output.cursor(&mut card, &arrow(), Some(Point::new(1, 1))),
        Switch::Stay
    );
    card.restart();
    // Un battement de repos, puis la carte reprise.
    assert_eq!(output.tick(&mut card), Switch::Stay);
    assert_eq!(output.tick(&mut card), Switch::Card(SMALL));
}

#[test]
fn a_dead_driver_at_the_cursor_sends_back_to_the_firmware() {
    let mut card = FakeCard::new(Some(SMALL));
    let mut output = Output::new(LIMIT);
    output.tick(&mut card);
    card.die();
    assert_eq!(
        output.cursor(&mut card, &arrow(), Some(Point::new(1, 1))),
        Switch::Firmware
    );
}

#[test]
fn a_card_larger_than_the_compositor_holds_is_not_taken() {
    let mut card = FakeCard::new(Some(LARGE));
    let mut output = Output::new(SMALL);
    assert_eq!(output.tick(&mut card), Switch::Stay);
    assert_eq!(card.calls().acquire, 0);
    // Une carte qui grandit au-delà est rendue.
    let mut card = FakeCard::new(Some(SMALL));
    output.tick(&mut card);
    card.set_mode(Some(LARGE));
    assert_eq!(output.tick(&mut card), Switch::Firmware);
    assert_eq!(output.card(), None);
}

#[test]
fn a_card_that_vanishes_sends_back_to_the_firmware() {
    let mut card = FakeCard::new(Some(SMALL));
    let mut output = Output::new(LIMIT);
    output.tick(&mut card);
    card.set_mode(None);
    assert_eq!(output.tick(&mut card), Switch::Firmware);
    assert_eq!(output.tick(&mut card), Switch::Stay);
}

/// Une carte qui ne tient pas sa parole (mot faux, refus quelconque) ne
/// fait jamais paniquer : au pire, retour au micrologiciel.
#[test]
fn every_refusal_leaves_a_usable_screen() {
    let mut card = FakeCard::new(Some(SMALL));
    let mut output = Output::new(LIMIT);
    let mut firmware = Surface::new(64, 48, Color::from_argb(0)).unwrap();
    for step in 0..12u32 {
        let switch = match step % 4 {
            0 => output.tick(&mut card),
            1 => show(
                &mut output,
                &mut card,
                &mut firmware,
                &frame(SMALL, step),
                whole(SMALL),
            ),
            2 => output.cursor(&mut card, &arrow(), Some(Point::new(2, 2))),
            _ => {
                if step % 8 == 3 {
                    card.die();
                } else {
                    card.restart();
                }
                Switch::Stay
            }
        };
        if switch == Switch::Firmware {
            assert_eq!(output.card(), None);
        }
    }
    let _ = card.hello();
}
