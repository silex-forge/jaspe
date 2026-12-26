//! La pile des fenêtres : cascade, ordre d'empilement et d'usage, focus,
//! déplacement et redimensionnement bornés, zones, dégâts, identifiants.
#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]

use jaspe_desktop::{
    CASCADE, FrameButton, Grip, KEEP, MAX_SIDE, MAX_WINDOWS, MIN_SIZE, STRATE, SYSTEM_WINDOWS,
    Stack, TITLE_BAR, WindowId, Zone,
};
use jaspe_geom::{Point, Rect, Size};
use jaspe_testkit::Rng;
use jaspe_ui::Dir;

const AREA: Rect = Rect::from_ltrb(56, 0, 1280, 720);

fn stack() -> Stack {
    Stack::new(AREA, Dir::Ltr)
}

fn open(s: &mut Stack, w: u32, h: u32) -> WindowId {
    s.open(Size::new(w, h), Size::new(0, 0)).unwrap()
}

/// Ce qui doit rester vrai après n'importe quelle suite d'opérations.
fn check(s: &Stack) {
    let mut order = s.order().to_vec();
    let mut recent = s.recent().to_vec();
    order.sort_unstable();
    recent.sort_unstable();
    assert_eq!(order, recent, "les deux ordres portent les mêmes fenêtres");
    order.dedup();
    assert_eq!(order.len(), s.len(), "aucune fenêtre en double");
    let visible = s.order().iter().any(|w| !s.is_minimized(*w));
    assert_eq!(
        s.focused().is_some(),
        visible,
        "le clavier va à une fenêtre visible"
    );
    if let Some(f) = s.focused() {
        assert_eq!(s.order().last(), Some(&f), "la fenêtre active est devant");
        assert_eq!(s.recent().first(), Some(&f));
        assert!(!s.is_minimized(f));
    }
    let a = s.area();
    for &w in s.order() {
        let r = s.rect(w).unwrap();
        assert!(r.width() >= MIN_SIZE.0 && r.height() >= MIN_SIZE.1, "{r:?}");
        if s.is_maximized(w) {
            assert_eq!(r, a);
            continue;
        }
        assert!(
            r.y0() >= a.y0() && r.y0() <= a.y1() - TITLE_BAR,
            "barre de titre à portée : {r:?}"
        );
        let inside = r.x1().min(a.x1()) - r.x0().max(a.x0());
        assert!(inside >= KEEP, "{inside} px de barre dans la zone : {r:?}");
    }
}

#[test]
fn new_windows_cascade_from_the_start_corner() {
    let mut s = stack();
    let a = open(&mut s, 400, 300);
    let b = open(&mut s, 400, 300);
    assert_eq!(
        s.rect(a).unwrap(),
        Rect::from_ltrb(56 + 32, 32, 56 + 432, 332)
    );
    assert_eq!(s.rect(b).unwrap().origin(), Point::new(56 + 64, 64));
    assert_eq!(CASCADE, 32);
    // La zone cliente : sous la barre de titre, dans le contour.
    assert_eq!(
        s.client_rect(a).unwrap(),
        Rect::from_ltrb(56 + 33, 32 + 36, 56 + 431, 331)
    );
    // La cascade repart du coin quand la fenêtre sortirait de la zone.
    let mut s = stack();
    let tops: Vec<i32> = (0..16)
        .map(|_| {
            let w = open(&mut s, 600, 400);
            s.rect(w).unwrap().y0()
        })
        .collect();
    assert_eq!(
        tops[..11],
        [32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 32]
    );
    // Droite-à-gauche : depuis le coin haut droit.
    let mut s = Stack::new(Rect::from_ltrb(0, 0, 1224, 720), Dir::Rtl);
    let w = open(&mut s, 400, 300);
    assert_eq!(
        s.rect(w).unwrap(),
        Rect::from_ltrb(1224 - 432, 32, 1224 - 32, 332)
    );
    // Tailles ramenées entre le minimum et la zone.
    let mut s = stack();
    let tiny = open(&mut s, 1, 1);
    assert_eq!(
        s.rect(tiny).unwrap().size(),
        Size::new(MIN_SIZE.0, MIN_SIZE.1)
    );
    let huge = open(&mut s, 100_000, 100_000);
    assert_eq!(
        s.rect(huge).unwrap(),
        AREA,
        "plus grande que la zone : au coin"
    );
    check(&s);
}

#[test]
fn the_stack_is_bounded_and_ids_are_generational() {
    let mut s = stack();
    let ids: Vec<WindowId> = (0..MAX_WINDOWS).map(|_| open(&mut s, 300, 200)).collect();
    assert_eq!(s.open(Size::new(300, 200), Size::new(0, 0)), None);
    assert_eq!(s.len(), MAX_WINDOWS);
    // Une surface du système garde sa place : elle peut porter ce que
    // l'utilisateur doit lire.
    let fixed = |s: &mut Stack| s.open_fixed(Size::new(300, 200), Size::new(120, 80));
    let system: Vec<WindowId> = (0..SYSTEM_WINDOWS)
        .map(|_| fixed(&mut s).expect("une place gardée"))
        .collect();
    assert_eq!(s.len(), MAX_WINDOWS + SYSTEM_WINDOWS);
    assert!(fixed(&mut s).is_none());
    assert!(s.open(Size::new(300, 200), Size::new(120, 80)).is_none());
    // L'une détruite, sa place sert de nouveau à une surface du système, et
    // à elle seule.
    assert!(s.close(system[1]));
    assert!(s.open(Size::new(300, 200), Size::new(120, 80)).is_none());
    let again = fixed(&mut s).expect("la place rendue");
    assert_eq!(again.slot(), system[1].slot());
    assert_ne!(again, system[1]);
    for id in [system[0], again, system[2], system[3]] {
        assert!(s.close(id));
    }
    let gone = ids[7];
    assert!(s.close(gone));
    assert!(!s.close(gone), "déjà fermée");
    let again = open(&mut s, 300, 200);
    assert_eq!(again.slot(), gone.slot(), "l'emplacement est repris");
    assert_ne!(again, gone);
    assert_ne!(again.raw(), gone.raw());
    assert!(!s.contains(gone) && s.rect(gone).is_none());
    assert!(!s.focus(gone) && !s.minimize(gone) && !s.toggle_maximize(gone));
    assert!(!s.move_to(gone, Point::new(0, 0)));
    check(&s);
}

#[test]
fn focus_raises_and_keeps_the_order_of_recent_use() {
    let mut s = stack();
    let a = open(&mut s, 400, 300);
    let b = open(&mut s, 400, 300);
    let c = open(&mut s, 400, 300);
    assert_eq!(s.order(), [a, b, c]);
    assert_eq!(s.recent(), [c, b, a]);
    assert_eq!(s.focused(), Some(c));
    assert!(s.focus(a));
    assert_eq!(s.order(), [b, c, a]);
    assert_eq!(s.recent(), [a, c, b]);
    // Réduire la fenêtre active : le clavier va à la plus récente visible,
    // qui passe devant ; la réduite garde son rang d'usage.
    assert!(s.minimize(a));
    // Réduire une fenêtre réduite réussit encore, sans rien abîmer.
    let _ = s.take_damage();
    assert!(s.minimize(a) && s.is_minimized(a));
    assert!(s.take_damage().is_empty());
    assert_eq!(s.focused(), Some(c));
    assert_eq!(s.order().last(), Some(&c));
    assert_eq!(s.recent(), [c, a, b]);
    assert!(s.is_minimized(a));
    assert_eq!(
        s.hit(Point::new(56 + 40, 40)),
        None,
        "une réduite ne reçoit rien"
    );
    // La choisir la fait reparaître devant.
    assert!(s.focus(a));
    assert!(!s.is_minimized(a));
    assert_eq!((s.focused(), s.order().last()), (Some(a), Some(&a)));
    // Fermer l'active : la suivante visible reprend le clavier.
    assert!(s.close(a));
    assert_eq!(s.focused(), Some(c));
    s.minimize(c);
    s.minimize(b);
    assert_eq!(s.focused(), None, "plus rien de visible");
    check(&s);
}

#[test]
fn a_window_cannot_be_moved_out_of_reach() {
    let mut s = stack();
    let w = open(&mut s, 400, 300);
    s.move_to(w, Point::new(500, 200));
    assert_eq!(s.rect(w).unwrap(), Rect::from_ltrb(500, 200, 900, 500));
    // Vers le haut : la barre de titre ne passe pas sous le bord.
    s.move_to(w, Point::new(500, -500));
    assert_eq!(s.rect(w).unwrap().y0(), 0);
    // Vers le bas : la barre de titre reste entière dans la zone.
    s.move_to(w, Point::new(500, 5000));
    assert_eq!(s.rect(w).unwrap().y0(), 720 - TITLE_BAR);
    // De côté : 64 px de barre restent dans la zone (pas sous le panneau).
    s.move_to(w, Point::new(-5000, 100));
    assert_eq!(s.rect(w).unwrap().x1(), 56 + KEEP);
    s.move_to(w, Point::new(i32::MAX, i32::MIN));
    assert_eq!(s.rect(w).unwrap().origin(), Point::new(1280 - KEEP, 0));
    assert_eq!(s.rect(w).unwrap().size(), Size::new(400, 300));
    check(&s);
}

#[test]
fn resizing_moves_only_the_grabbed_edges_and_stops_at_the_minimum() {
    let mut s = stack();
    let w = s.open(Size::new(400, 300), Size::new(320, 200)).unwrap();
    s.move_to(w, Point::new(300, 200));
    let from = s.rect(w).unwrap();
    let se = Grip { dx: 1, dy: 1 };
    s.resize(w, from, se, 50, 20);
    assert_eq!(s.rect(w).unwrap(), Rect::from_ltrb(300, 200, 750, 520));
    // Le déplacement se compte depuis le rectangle saisi, pas du courant.
    s.resize(w, from, se, -1000, -1000);
    assert_eq!(
        s.rect(w).unwrap(),
        Rect::from_ltrb(300, 200, 620, 400),
        "taille minimale demandée par la fenêtre"
    );
    // Bord gauche et haut : le coin opposé ne bouge pas.
    let nw = Grip { dx: -1, dy: -1 };
    s.resize(w, from, nw, -100, -50);
    assert_eq!(s.rect(w).unwrap(), Rect::from_ltrb(200, 150, 700, 500));
    s.resize(w, from, nw, 1000, 1000);
    assert_eq!(
        s.rect(w).unwrap(),
        Rect::from_ltrb(700 - 320, 500 - 200, 700, 500)
    );
    s.resize(w, from, nw, 0, -5000);
    assert_eq!(
        s.rect(w).unwrap().y0(),
        0,
        "le haut s'arrête au bord de la zone"
    );
    // Un seul axe.
    s.resize(w, from, Grip { dx: 0, dy: 1 }, 500, 40);
    assert_eq!(s.rect(w).unwrap(), Rect::from_ltrb(300, 200, 700, 540));
    s.resize(w, from, Grip { dx: 1, dy: 0 }, i32::MAX, i32::MAX);
    assert_eq!(
        (s.rect(w).unwrap().x0(), s.rect(w).unwrap().y1()),
        (300, 500)
    );
    check(&s);
}

#[test]
fn maximizing_fills_the_area_and_restores_the_rectangle() {
    let mut s = stack();
    let w = open(&mut s, 400, 300);
    s.move_to(w, Point::new(300, 200));
    let before = s.rect(w).unwrap();
    assert!(s.toggle_maximize(w));
    assert!(s.is_maximized(w));
    assert_eq!(s.rect(w).unwrap(), AREA);
    // Agrandie, elle ne se déplace ni ne se redimensionne.
    s.move_to(w, Point::new(100, 100));
    s.resize(w, AREA, Grip { dx: 1, dy: 1 }, -100, -100);
    assert_eq!(s.rect(w).unwrap(), AREA);
    assert_eq!(
        s.hit(Point::new(57, 300)),
        Some((w, Zone::Client)),
        "sans bord à saisir"
    );
    // La zone change : elle la suit.
    let wide = Rect::from_ltrb(56, 0, 1920, 1080);
    s.set_area(wide, Dir::Ltr);
    assert_eq!(s.rect(w).unwrap(), wide);
    assert!(s.toggle_maximize(w));
    assert_eq!(s.rect(w).unwrap(), before);
    // Une zone plus petite ramène les fenêtres tout entières dedans.
    s.move_to(w, Point::new(1500, 900));
    let small = Rect::from_ltrb(56, 0, 800, 600);
    s.set_area(small, Dir::Ltr);
    let r = s.rect(w).unwrap();
    assert_eq!(r.size(), before.size(), "elle y tient : même taille");
    assert_eq!((r.x1(), r.y1()), (800, 600), "au plus près d'où elle était");
    check(&s);
}

/// L'écran rétrécit (échelle agrandie, autre mode) : aucune fenêtre n'en
/// sort, même plus grande que lui, réduite dans le panneau ou agrandie.
#[test]
fn no_window_leaves_a_smaller_area() {
    let mut s = stack();
    let min = Size::new(700, 500);
    let big = s.open(Size::new(900, 600), min).unwrap();
    let hidden = open(&mut s, 800, 400);
    let maximized = s.open(Size::new(900, 600), min).unwrap();
    assert!(s.minimize(hidden));
    assert!(s.toggle_maximize(maximized));
    let small = Rect::from_ltrb(56, 0, 640, 400);
    s.set_area(small, Dir::Ltr);
    assert_eq!(
        s.rect(big),
        Some(small),
        "plus grande que la zone : la zone"
    );
    assert_eq!(s.rect(maximized), Some(small));
    assert!(s.focus(hidden));
    assert!(small.contains_rect(&s.rect(hidden).unwrap()));
    // Rendue à sa taille, une fenêtre agrandie tient aussi.
    assert!(s.toggle_maximize(maximized));
    assert!(small.contains_rect(&s.rect(maximized).unwrap()));
    check(&s);
}

#[test]
fn zones_under_the_pointer() {
    let mut s = stack();
    let w = open(&mut s, 400, 300);
    s.move_to(w, Point::new(100, 100));
    let at = |s: &Stack, x: i32, y: i32| s.hit(Point::new(x, y)).map(|(_, z)| z);
    assert_eq!(at(&s, 99, 150), None);
    assert_eq!(at(&s, 300, 120), Some(Zone::Title));
    assert_eq!(
        at(&s, 300, 136),
        Some(Zone::Client),
        "sous la barre de 36 px"
    );
    // Les trois boutons, 32 × 28, côté fin : réduire, agrandir, fermer.
    let close = s.button_rect(w, FrameButton::Close).unwrap();
    assert_eq!(close, Rect::from_ltrb(500 - 3 - 32, 104, 500 - 3, 132));
    let max = s.button_rect(w, FrameButton::Maximize).unwrap();
    let min = s.button_rect(w, FrameButton::Minimize).unwrap();
    assert_eq!((max.x1(), min.x1()), (close.x0(), max.x0()));
    for (b, r) in [
        (FrameButton::Minimize, min),
        (FrameButton::Maximize, max),
        (FrameButton::Close, close),
    ] {
        assert_eq!(at(&s, r.x0() + 16, r.y0() + 14), Some(Zone::Button(b)));
    }
    // Bords : 6 px ; coins : 16 px le long de chaque bord.
    let grip = |dx, dy| Some(Zone::Resize(Grip { dx, dy }));
    assert_eq!(at(&s, 102, 250), grip(-1, 0));
    assert_eq!(at(&s, 497, 250), grip(1, 0));
    assert_eq!(at(&s, 300, 101), grip(0, -1));
    assert_eq!(at(&s, 300, 398), grip(0, 1));
    assert_eq!(at(&s, 106, 250), Some(Zone::Client), "au-delà de la bande");
    assert_eq!(at(&s, 101, 101), grip(-1, -1));
    assert_eq!(
        at(&s, 112, 101),
        grip(-1, -1),
        "coin étendu le long du bord"
    );
    assert_eq!(at(&s, 101, 388), grip(-1, 1));
    assert_eq!(at(&s, 490, 398), grip(1, 1));
    assert_eq!(
        at(&s, 498, 102),
        grip(1, -1),
        "le coin passe avant le bouton fermer"
    );
    // La fenêtre du dessus cache celle du dessous.
    let top = open(&mut s, 300, 200);
    s.move_to(top, Point::new(150, 150));
    assert_eq!(s.hit(Point::new(200, 200)), Some((top, Zone::Client)));
    assert_eq!(s.hit(Point::new(120, 120)), Some((w, Zone::Title)));
    // Droite-à-gauche : les boutons passent à gauche.
    s.set_area(AREA, Dir::Rtl);
    let close = s.button_rect(w, FrameButton::Close).unwrap();
    assert_eq!(close, Rect::from_ltrb(103, 104, 135, 132));
    assert_eq!(
        s.button_rect(w, FrameButton::Minimize).unwrap().x0(),
        103 + 64
    );
}

#[test]
fn damage_covers_what_changed_on_screen() {
    let mut s = stack();
    let a = open(&mut s, 400, 300);
    let foot = |r: Rect| Rect::from_ltrb(r.x0(), r.y0(), r.x1(), r.y1() + STRATE);
    let ra = s.rect(a).unwrap();
    assert_eq!(s.footprint(a), Some(foot(ra)));
    assert_eq!(
        s.take_damage().rects(),
        [foot(ra)],
        "la fenêtre et sa strate"
    );
    assert!(s.take_damage().is_empty());
    s.move_to(a, Point::new(700, 300));
    let d = s.take_damage();
    let rb = s.rect(a).unwrap();
    assert!(
        d.rects().contains(&foot(ra)) && d.rects().contains(&foot(rb)),
        "{:?}",
        d.rects()
    );
    s.move_to(a, Point::new(700, 300));
    assert!(s.take_damage().is_empty(), "rien ne bouge : rien d'abîmé");
    // Changer de fenêtre active abîme les deux (arête, empilement).
    let b = open(&mut s, 300, 200);
    let _ = s.take_damage();
    s.focus(a);
    let d = s.take_damage();
    let covers = |d: &jaspe_geom::Region, r: Rect| d.rects().iter().any(|q| q.contains_rect(&r));
    assert!(covers(&d, foot(rb)) && covers(&d, foot(s.rect(b).unwrap())));
    s.focus(a);
    assert!(s.take_damage().is_empty(), "déjà devant");
    s.minimize(b);
    assert!(covers(&s.take_damage(), foot(s.rect(b).unwrap())));
    s.close(b);
    assert!(
        s.take_damage().is_empty(),
        "fermer une réduite ne change rien à l'écran"
    );
    s.toggle_maximize(a);
    let d = s.take_damage();
    assert!(covers(&d, AREA));
}

#[test]
fn random_operations_keep_the_stack_sound() {
    let mut rng = Rng::from_env(0x51_1e_c5);
    let mut s = stack();
    let mut ids: Vec<WindowId> = Vec::new();
    let rounds = if cfg!(miri) { 300 } else { 20_000 };
    for _ in 0..rounds {
        let pick = |rng: &mut Rng, ids: &[WindowId]| -> Option<WindowId> {
            (!ids.is_empty()).then(|| ids[rng.below(ids.len() as u64) as usize])
        };
        match rng.below(9) {
            0 => {
                let size = Size::new(rng.below(2000) as u32, rng.below(1500) as u32);
                let min = Size::new(rng.below(600) as u32, rng.below(400) as u32);
                if let Some(w) = s.open(size, min) {
                    ids.push(w);
                }
            }
            1 => {
                if let Some(w) = pick(&mut rng, &ids) {
                    s.close(w);
                }
            }
            2 => {
                if let Some(w) = pick(&mut rng, &ids) {
                    s.focus(w);
                }
            }
            3 => {
                if let Some(w) = pick(&mut rng, &ids) {
                    s.minimize(w);
                }
            }
            4 => {
                if let Some(w) = pick(&mut rng, &ids) {
                    s.toggle_maximize(w);
                }
            }
            5 => {
                if let Some(w) = pick(&mut rng, &ids) {
                    s.move_to(w, Point::new(rng.hostile_i32(), rng.hostile_i32()));
                }
            }
            6 => {
                if let Some(w) = pick(&mut rng, &ids) {
                    let grip = Grip {
                        dx: rng.range_i32(-1, 1) as i8,
                        dy: rng.range_i32(-1, 1) as i8,
                    };
                    let from = s.rect(w).unwrap_or(Rect::EMPTY);
                    s.resize(w, from, grip, rng.hostile_i32(), rng.hostile_i32());
                }
            }
            7 => {
                let w = 300 + rng.below(3000) as i32;
                let h = 200 + rng.below(2000) as i32;
                let dir = if rng.coin() { Dir::Ltr } else { Dir::Rtl };
                s.set_area(Rect::from_ltrb(56, 0, 56 + w, h), dir);
            }
            _ => {
                let p = Point::new(rng.range_i32(-50, 3500), rng.range_i32(-50, 2300));
                if let Some((w, _)) = s.hit(p) {
                    assert!(s.rect(w).unwrap().contains(p) && !s.is_minimized(w));
                }
            }
        }
        check(&s);
    }
}

/// Une taille minimale plus grande qu'une fenêtre ne peut l'être est bornée,
/// jamais une panique.
#[test]
fn an_excessive_minimum_is_bounded() {
    let mut s = Stack::new(Rect::from_ltrb(0, 0, 20_000, 20_000), Dir::Ltr);
    for min in [MAX_SIDE, 18_000, u32::MAX] {
        let id = s
            .open(Size::new(400, 300), Size::new(min, min))
            .expect("fenêtre");
        assert_eq!(
            s.rect(id).unwrap().size(),
            Size::new(MAX_SIDE, MAX_SIDE),
            "{min}"
        );
        assert!(s.open_fixed(Size::new(1, 1), Size::new(min, min)).is_some());
    }
}

/// Un écran plus petit que la plus petite fenêtre : elle s'y réduit, elle n'en
/// sort pas, qu'elle s'y ouvre ou qu'il rapetisse ; un glissement n'y change rien.
#[test]
fn a_tiny_screen_shrinks_even_the_smallest_window() {
    let tiny = Rect::from_ltrb(0, 0, 160, 90);
    let size = Size::new(400, 300);
    let mut opened = Stack::new(tiny, Dir::Ltr);
    let mut shrunk = stack();
    let ids = [&mut opened, &mut shrunk].map(|s| {
        [
            s.open(size, size).unwrap(),
            s.open_fixed(size, size).unwrap(),
        ]
    });
    shrunk.set_area(tiny, Dir::Ltr);
    for (s, ids) in [opened, shrunk].iter_mut().zip(ids) {
        for id in ids {
            assert_eq!(s.rect(id), Some(tiny));
        }
        s.move_to(ids[1], Point::new(500, 500));
        assert_eq!(s.rect(ids[1]), Some(tiny));
    }
}
