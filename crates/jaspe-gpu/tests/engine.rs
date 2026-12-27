//! Les mots du protocole de scène, et le faux moteur qui les lit.
#![allow(clippy::cast_possible_truncation)]

use jaspe_geom::{Rect, Size};
use jaspe_gpu::engine::{
    Ask, Engine, Image, Joined, Limits, Mapping, OWNER_DESKTOP, OWNER_SYSTEM, Outcome, Residue,
    SceneLayer, Shadow, Shared, is_transfer, pack, unpack,
};
use jaspe_gpu::fake::FakeCard;
use jaspe_gpu::fake_engine::FakeEngine;
use jaspe_gpu::{Card, engine::BlobFault};

const RED: u32 = 0xFFFF_0000;
const BLUE: u32 = 0xFF00_00FF;
const GREEN: u32 = 0xFF00_FF00;

fn ask(engine: &mut FakeEngine, ask: Ask) -> Outcome {
    let words = engine.send(ask.words(), ask.joined()).unwrap().unwrap();
    match ask.judge(words, false) {
        Outcome::Pending => ask.judge(engine.outcome().unwrap().unwrap(), true),
        now => now,
    }
}

const fn layer(id: u32, owner: u32, rect: Rect) -> SceneLayer {
    SceneLayer {
        id,
        owner,
        rect,
        surface: id,
        shadow: None,
    }
}

/// Les mots exacts du protocole : un écart ici casse l'accord avec Opale.
#[test]
fn every_ask_has_the_words_of_the_protocol() {
    let zone = Rect::from_ltrb(1, 2, 5, 4);
    let size = Size::new(8, 4);
    let cases = [
        (Ask::Open(size), [3, 8, 4, 0]),
        (Ask::Lend(1024), [7, 4096, 0, 0]),
        (
            Ask::Surface {
                number: 9,
                owner: 3,
                size,
                protected: false,
            },
            [8, 9 | 3 << 32, 8 | 4 << 32, 0],
        ),
        (
            Ask::Surface {
                number: 9,
                owner: 3,
                size,
                protected: true,
            },
            [8, 9 | 3 << 32, 8 | 4 << 32, 1],
        ),
        (Ask::Share { number: 9, size }, [13, 9, 0, 0]),
        (
            Ask::Damage {
                number: 9,
                buffer: 1,
                zone,
            },
            [14, 9 | 1 << 32, 1 | 2 << 16 | 5 << 32 | 4 << 48, 0],
        ),
        (Ask::Unshare(9), [15, 9, 0, 0]),
        (
            Ask::Update { number: 9, zone },
            [9, 9 | 16 << 32, 1 | 2 << 16 | 5 << 32 | 4 << 48, 0],
        ),
        (Ask::Forget(9), [10, 9, 0, 0]),
        (Ask::Scene(2), [11, 2, 0xFF00_0000, 0]),
        (Ask::Draw(None), [4, 0, 0, 0]),
        (Ask::Draw(Some((7, true))), [4, 7, 0, 0]),
        (Ask::Draw(Some((7, false))), [4, 7, 1, 0]),
        (Ask::Keep, [6, 0, 0, 0]),
        (Ask::Wipe, [12, 0, 0, 0]),
    ];
    for (ask, words) in cases {
        assert_eq!(ask.words(), words, "{ask:?}");
    }
    assert_eq!(Ask::Open(size).joined(), Joined::Witness);
    assert_eq!(Ask::Lend(1).joined(), Joined::Transfer);
    assert_eq!(Ask::Wipe.joined(), Joined::Nothing);
    let mut l = layer(5, 3, Rect::from_ltrb(-2, 1, 6, 5));
    l.shadow = Some(Shadow {
        strength: 120,
        reach: 64,
        drop: 10,
    });
    let shadow = 120 | 64 << 8 | 10 << 16;
    assert_eq!(l.words(), [5, 3, u32::MAX - 1, 1, 8, 4, 1, 5, 255, shadow]);
}

#[test]
fn what_the_engine_says_is_judged() {
    let size = Size::new(8, 4);
    let surface = Ask::Surface {
        number: 1,
        owner: 1,
        size,
        protected: false,
    };
    for taken in [false, true] {
        assert_eq!(surface.judge([99; 4], taken), Outcome::Lie);
        let pending = if taken {
            Outcome::Lie
        } else {
            Outcome::Pending
        };
        assert_eq!(surface.judge([4, 0, 0, 0], taken), pending);
    }
    // Fait sans avoir été pris : impossible, sauf pour garder la séance.
    assert_eq!(surface.judge([0; 4], false), Outcome::Lie);
    assert_eq!(surface.judge([0; 4], true), Outcome::Done([0; 3]));
    assert_eq!(Ask::Keep.judge([0; 4], false), Outcome::Done([0; 3]));
    assert_eq!(Ask::Keep.judge([4, 0, 0, 0], false), Outcome::Lie);
    // Un mot réservé qui n'est pas nul, une génération impossible.
    assert_eq!(Ask::Scene(1).judge([0, 1, 0, 0], true), Outcome::Lie);
    assert_eq!(surface.judge([0, 0, 1, 0], true), Outcome::Lie);
    assert_eq!(Ask::Wipe.judge([0; 4], true), Outcome::Lie);
    assert_eq!(Ask::Wipe.judge([0, 1 << 32, 0, 0], true), Outcome::Lie);
    let zone = Rect::from_ltrb(1, 2, 5, 4);
    let name = 41 | 3 << 32;
    let image = Image::of([name, pack(zone), 0], 2).unwrap().unwrap();
    assert_eq!((image.resource, image.generation), (41, 3));
    assert_eq!(image.zone, zone);
    assert_eq!(Image::of([0, 0, 0], 2), Ok(None));
    // Génération déjà vue, ressource nulle : mensonges.
    assert!(Image::of([name, 0, 0], 3).is_err());
    assert!(Image::of([3 << 32, 0, 0], 2).is_err());
    assert!(unpack(u64::MAX).is_empty());
}

/// Ce que le moteur peut refuser, demande par demande : ses motifs, et ce que
/// sa carte peut dire de ce qui reste. Tout autre mot est impossible, dit
/// aussitôt ou avec l'issue.
#[test]
fn every_ask_has_its_own_refusals() {
    let size = Size::new(8, 4);
    let surface = Ask::Surface {
        number: 1,
        owner: 1,
        size,
        protected: false,
    };
    let update = Ask::Update {
        number: 1,
        zone: Rect::from_ltrb(1, 2, 5, 4),
    };
    let damage = Ask::Damage {
        number: 1,
        buffer: 1,
        zone: Rect::from_ltrb(1, 2, 5, 4),
    };
    let table: [(Ask, &[u64], &[u64]); 12] = [
        (Ask::Open(size), &[0, 1, 3], &[0, 1, 3]),
        (Ask::Lend(1024), &[0, 1, 3], &[0, 1, 3]),
        (surface, &[0, 1, 4, 5, 6, 7], &[0, 1, 3]),
        (update, &[0, 1, 2, 4, 5, 12], &[0, 1, 3, 5]),
        (damage, &[0, 1, 4, 5, 6, 12], &[0, 1, 3]),
        (Ask::Unshare(1), &[0, 1, 4, 12], &[0, 1, 3]),
        (Ask::Forget(1), &[0, 1, 4, 8], &[0, 1, 3]),
        (Ask::Scene(2), &[0, 1, 2, 9], &[0, 1, 3]),
        (Ask::Draw(None), &[0, 1, 10], &[0, 1, 2, 3, 4]),
        (Ask::Keep, &[0, 1], &[0, 1, 3]),
        (Ask::Wipe, &[0, 1], &[0, 1, 2, 3, 4]),
        (Ask::Close, &[0, 1], &[0, 1, 3]),
    ];
    let left = [
        Residue::Unsaid,
        Residue::Card,
        Residue::Output,
        Residue::Mapped,
        Residue::Spent,
        Residue::TooLong,
    ];
    for (ask, reasons, leaves) in table {
        for taken in [false, true] {
            let says = |words: [u64; 4], want| {
                let said = ask.judge(words, taken);
                assert_eq!(said, want, "{ask:?}, {words:?}, {taken}");
            };
            for word in (0..=12).chain([u64::MAX]) {
                let refused = match word {
                    _ if !reasons.contains(&word) => Outcome::Lie,
                    0 => Outcome::NoSession,
                    6 | 12 if ask == damage => Outcome::Apart,
                    12 if ask == Ask::Unshare(1) => Outcome::Apart,
                    6 | 7 => Outcome::Full,
                    _ => Outcome::Refused,
                };
                says([1, word, 0, 0], refused);
                // Un rang : celui d'une des deux couches envoyées.
                let ranked = if word == 9 { refused } else { Outcome::Lie };
                says([1, word, 1, 0], ranked);
                for rank in [2, u64::MAX] {
                    says([1, word, rank, 0], Outcome::Lie);
                }
                let device = match usize::try_from(word) {
                    Ok(at) if leaves.contains(&word) => Outcome::Device(left[at]),
                    _ => Outcome::Lie,
                };
                says([3, word, 0, 0], device);
                for status in [1, 3] {
                    says([status, word, 0, 1], Outcome::Lie);
                }
                says([3, word, 1, 0], Outcome::Lie);
            }
            let never = if matches!(ask, Ask::Open(_)) {
                Outcome::Never
            } else {
                Outcome::Lie
            };
            says([2, 0, 0, 0], never);
            says([5, 0, 0, 0], Outcome::Busy);
            for words in [[2, 1, 0, 0], [5, 0, 1, 0], [6, 0, 0, 0]] {
                says(words, Outcome::Lie);
            }
        }
    }
}

/// Un moteur d'avant le partage refuse le drapeau : ce n'est pas une panne.
#[test]
fn an_older_engine_refuses_the_flag() {
    let surface = |protected| Ask::Surface {
        number: 1,
        owner: 1,
        size: Size::new(8, 4),
        protected,
    };
    for taken in [false, true] {
        let said = [true, false].map(|p| surface(p).judge([1, 1, 0, 0], taken));
        assert_eq!(said, [Outcome::Apart, Outcome::Refused]);
    }
}

/// Le partage n'est qu'un raccourci : tout refus ramène à la copie, et tout ce
/// qui n'est pas l'issue attendue, au mot près, à rendre la surface.
#[test]
fn a_share_is_exact_or_a_copy() {
    let size = Size::new(100, 3);
    let share = Ask::Share { number: 1, size };
    // Un pas de 448 octets (multiple de 64), une page par tampon.
    let good = [0, 8192, 448 | 2 << 32, 4096];
    assert_eq!(
        share.judge(good, true),
        Outcome::Done([8192, good[2], 4096])
    );
    assert_eq!(share.judge([4, 0, 0, 0], false), Outcome::Pending);
    assert_eq!(share.judge([5, 0, 0, 0], false), Outcome::Busy);
    for taken in [false, true] {
        for reason in [0, 1, 5, 6, 7, 11] {
            assert_eq!(share.judge([1, reason, 0, 0], taken), Outcome::Apart);
        }
        // Déjà partagée, motif inconnu, rang sans objet.
        for words in [[1, 12, 0, 0], [1, 99, 0, 0], [1, 6, 1, 0]] {
            assert_eq!(share.judge(words, taken), Outcome::Unsure);
        }
        // Une carte en faute, un état inconnu : comme à toute demande.
        let lost = Outcome::Device(Residue::Mapped);
        assert_eq!(share.judge([3, 3, 0, 0], taken), lost);
        assert_eq!(share.judge([99; 4], taken), Outcome::Lie);
    }
    assert_eq!(share.judge(good, false), Outcome::Unsure);
    for at in 1..4 {
        for off in [-1_i64, 1, 4096, i64::MAX] {
            let mut words = good;
            words[at] = words[at].wrapping_add_signed(off);
            assert_eq!(share.judge(words, true), Outcome::Unsure, "{words:?}");
        }
    }
    let damage = Ask::Damage {
        number: 1,
        buffer: 0,
        zone: Rect::from_ltrb(0, 0, 1, 1),
    };
    assert_eq!(damage.judge([0; 4], false), Outcome::Done([0; 3]));
    assert_eq!(damage.judge([0; 4], true), Outcome::Lie);
    assert_eq!(damage.judge([4, 0, 0, 0], false), Outcome::Lie);
}

#[test]
fn the_place_of_shared_pixels_is_deduced_from_the_size() {
    let place = Shared::of(Size::new(3840, 2160)).unwrap();
    assert_eq!((place.stride, place.step), (15_360, 33_177_600));
    assert_eq!(place.at(1, 2, 3), 33_177_600 + 3 * 15_360 + 8);
    // Une seule surface de cette taille tient à la fois, pas deux.
    let budget = Shared::budget(Size::new(3840, 2160));
    assert!((place.bytes()..2 * place.bytes()).contains(&budget));
    for (w, h) in [(0, 1), (1, 0), (4097, 1), (1, 4097)] {
        assert_eq!(Shared::of(Size::new(w, h)), None);
    }
    assert_eq!(Shared::budget(Size::new(0, 0)), 0);
}

/// Contre le faux moteur : peindre en place, dire la zone, dessiner ; seule la
/// zone dite est prise, une surface protégée ne se partage pas, une mémoire
/// reprise refuse, et tout oublier reprend tout.
#[test]
fn a_shared_surface_is_painted_in_place() {
    let screen = Size::new(16, 8);
    let size = Size::new(8, 4);
    let mut engine = FakeEngine::new(1024);
    engine.sharing();
    assert!(engine.shares());
    let ok = |o| matches!(o, Outcome::Done(_));
    assert!(ok(ask(&mut engine, Ask::Open(screen))));
    for (number, protected) in [(1, false), (2, true)] {
        let create = Ask::Surface {
            number,
            owner: 1,
            size,
            protected,
        };
        assert!(ok(ask(&mut engine, create)));
    }
    let share = |number| Ask::Share { number, size };
    assert_eq!(ask(&mut engine, share(2)), Outcome::Apart);
    assert!(ok(ask(&mut engine, share(1))));
    let place = Shared::of(size).unwrap();
    assert_eq!(
        engine.map(1, place.bytes() + 4096),
        Mapping::Refused,
        "taille refusée"
    );
    assert_eq!(ask(&mut engine, share(1)), Outcome::Unsure);
    assert!(ok(ask(&mut engine, Ask::Unshare(1))));
    assert!(ok(ask(&mut engine, share(1))));
    assert_eq!(engine.map(1, place.bytes()), Mapping::Done);
    assert_eq!((engine.shared(), engine.mapped()), ((1, 1), 1));
    assert!(engine.paint(1, place.at(1, 0, 0), place.stride, 8, &[RED; 16]));
    let zone = Rect::from_ltrb(0, 0, 8, 1);
    let damage = Ask::Damage {
        number: 1,
        buffer: 1,
        zone,
    };
    assert!(ok(ask(&mut engine, damage)));
    assert_eq!(
        ask(&mut engine, Ask::Update { number: 1, zone }),
        Outcome::Refused
    );
    assert!(!engine.holds(RED));
    // La carte lit le tampon 1 jusqu'à l'issue : y peindre se voit.
    let draw = Ask::Draw(None);
    engine.send(draw.words(), draw.joined()).unwrap();
    assert!(engine.paint(1, place.at(0, 0, 0), place.stride, 1, &[BLUE]));
    assert_eq!(engine.torn(), 0);
    assert!(engine.paint(1, place.at(1, 0, 0), place.stride, 1, &[BLUE]));
    assert_eq!((engine.torn(), engine.reused()), (1, 1));
    assert!(engine.holds(RED) && !engine.holds(BLUE));
    // Lue, l'issue rend le tampon.
    assert!(engine.outcome().unwrap().is_some_and(|o| o[0] == 0));
    assert!(engine.paint(1, place.at(1, 0, 0), place.stride, 1, &[BLUE]));
    assert_eq!((engine.torn(), engine.reused()), (1, 2));
    // Hors de la mémoire, vide ou incomplet : refusé, rien n'est peint.
    let stride = place.stride;
    for (at, stride, width, count) in [
        (0, stride, 0, 4),
        (0, stride, usize::MAX, 4),
        (0, stride, 4, 0),
        (0, stride, 4, 6),
        (2, stride, 4, 4),
        (0, 12, 4, 4),
        (place.bytes(), stride, 1, 1),
        (place.bytes() - 4, stride, 2, 2),
        (u64::MAX - 3, stride, 1, 1),
    ] {
        let pixels = [GREEN; 8];
        let painted = engine.paint(1, at, stride, width, &pixels[..count]);
        assert!(!painted, "{at} {stride} {width} {count}");
    }
    assert!(!engine.received(GREEN));
    engine.revoke();
    assert!(!engine.paint(1, 0, place.stride, 1, &[BLUE]));
    assert!(ok(ask(&mut engine, Ask::Wipe)));
    assert_eq!(engine.shared().0, 0);
    engine.stuck();
    assert!(!engine.unmap(Some(1)) && !engine.unmap(None));
    assert!(engine.unmap(Some(2)), "rien n'y est projeté");
    assert_eq!(engine.mapped(), 1);
}

/// Rendre une surface prend ses zones, et laisse celles des autres à l'image
/// suivante.
#[test]
fn giving_one_surface_back_leaves_the_zones_of_the_others() {
    let size = Size::new(8, 4);
    let mut engine = FakeEngine::new(1024);
    engine.sharing();
    let ok = |o| matches!(o, Outcome::Done(_));
    assert!(ok(ask(&mut engine, Ask::Open(Size::new(16, 8)))));
    let place = Shared::of(size).unwrap();
    for (number, color) in [(1, RED), (2, BLUE)] {
        let create = Ask::Surface {
            number,
            owner: 1,
            size,
            protected: false,
        };
        assert!(ok(ask(&mut engine, create)));
        assert!(ok(ask(&mut engine, Ask::Share { number, size })));
        assert_eq!(engine.map(number, place.bytes()), Mapping::Done);
        assert!(engine.paint(number, 0, place.stride, 8, &[color; 8]));
        let damage = Ask::Damage {
            number,
            buffer: 0,
            zone: Rect::from_ltrb(0, 0, 8, 1),
        };
        assert!(ok(ask(&mut engine, damage)));
    }
    assert!(ok(ask(&mut engine, Ask::Unshare(1))));
    assert!(engine.holds(RED) && !engine.holds(BLUE));
    assert!(ok(ask(&mut engine, Ask::Draw(None))));
    assert!(engine.holds(BLUE));
}

/// Écrêter d'abord : un rectangle qui sort de l'écran par la gauche n'y a
/// plus rien, le pilote le dit aussi.
#[test]
fn a_rectangle_is_clipped_before_it_is_judged_empty() {
    assert_eq!(pack(Rect::from_ltrb(-5, 2, -1, 4)), 0);
    assert_eq!(pack(Rect::from_ltrb(20_000, 2, 30_000, 4)), 0);
    let edge = Rect::from_ltrb(-5, -1, 3, 4);
    assert_eq!(unpack(pack(edge)), Rect::from_ltrb(0, 0, 3, 4));
}

#[test]
fn what_an_opening_announces_is_bounded() {
    let size = Size::new(1920, 1080);
    let screen = 1920 * 1080 * 4;
    let counts = 64 | 64 << 32;
    let good = Limits::of([64 << 20, screen, counts], size).unwrap();
    assert_eq!((good.surfaces, good.layers), (64, 64));
    assert_eq!(good.ordinary(), 56 << 20);
    for words in [
        // Moins qu'un écran, plus que permis, budget trop petit ou énorme.
        [64 << 20, screen - 1, counts],
        [64 << 20, (8 << 20) + 1, counts],
        [screen - 1, screen, counts],
        [(256 << 20) + 1, screen, counts],
        [64 << 20, screen, 64 << 32],
        [64 << 20, screen, 64],
        [64 << 20, screen, 65 | 64 << 32],
        [u64::MAX; 3],
    ] {
        assert_eq!(Limits::of(words, size), None, "{words:?}");
        let [a, b, c] = words;
        assert_eq!(Ask::Open(size).judge([0, a, b, c], true), Outcome::Lie);
    }
    assert!(is_transfer(1024) && is_transfer(16 << 20));
    assert!(!is_transfer(0) && !is_transfer(1023) && !is_transfer((16 << 20) + 1024));
}

/// Une séance entière contre le faux moteur : créer, remplir, décrire,
/// dessiner, montrer ; puis tout oublier, et rien ne ressort.
#[test]
fn a_scene_is_composed_shown_and_forgotten() {
    let size = Size::new(4, 2);
    let mut engine = FakeEngine::new(1024);
    let mut card = FakeCard::new(Some(size)).with_engine(engine.offers());
    card.acquire().unwrap();
    assert!(matches!(
        ask(&mut engine, Ask::Open(size)),
        Outcome::Done(_)
    ));
    let done = Outcome::Done([0; 3]);
    assert_eq!(ask(&mut engine, Ask::Lend(1024)), done);
    let whole = Rect::from_ltrb(0, 0, 4, 2);
    let small = Rect::from_ltrb(3, 1, 5, 2);
    for (number, owner, rect, color) in [(1, OWNER_DESKTOP, whole, RED), (2, 7, small, BLUE)] {
        let size = rect.size();
        let zone = Rect::from_ltrb(
            0,
            0,
            rect.width().cast_signed(),
            rect.height().cast_signed(),
        );
        let create = Ask::Surface {
            number,
            owner,
            size,
            protected: false,
        };
        let left = ask(&mut engine, create);
        assert!(
            matches!(left, Outcome::Done([left, 0, 0]) if left > 0),
            "{left:?}"
        );
        engine.write(0, &vec![color; rect.area() as usize]);
        assert_eq!(ask(&mut engine, Ask::Update { number, zone }), done);
    }
    let scene = [layer(1, OWNER_DESKTOP, whole), layer(2, 7, small)];
    let words: Vec<u32> = scene.iter().flat_map(SceneLayer::words).collect();
    engine.write(0, &words);
    assert_eq!(ask(&mut engine, Ask::Scene(2)), done);
    let Outcome::Done(words) = ask(&mut engine, Ask::Draw(None)) else {
        panic!("image refusée");
    };
    let image = Image::of(words, 0).unwrap().unwrap();
    card.show_blob(image.resource, &[]).unwrap();
    assert_eq!(card.screen(), [RED, RED, RED, RED, RED, RED, RED, BLUE]);
    // Rien de neuf : rien à montrer.
    let again = ask(&mut engine, Ask::Draw(Some((image.generation, true))));
    assert_eq!(again, done);
    // Une application derrière le système est la seule place permise.
    let wrong = [layer(1, OWNER_SYSTEM, whole), layer(2, 7, small)];
    let words: Vec<u32> = wrong.iter().flat_map(SceneLayer::words).collect();
    engine.write(0, &words);
    assert_eq!(ask(&mut engine, Ask::Scene(2)), Outcome::Refused);
    engine.wipe();
    assert!(matches!(ask(&mut engine, Ask::Wipe), Outcome::Done(_)));
    assert!(engine.is_blank());
    assert_eq!(card.show_blob(image.resource, &[]), Err(BlobFault::Taken));
    // Mort : son image quitte l'écran.
    engine.die();
    card.follow_engine();
    assert_eq!(card.screen(), [0; 8]);
    assert!(engine.send(Ask::Keep.words(), Joined::Nothing).is_err());
}
