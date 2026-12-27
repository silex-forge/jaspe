//! Les fenêtres partagées : le bureau les peint dans une mémoire de la carte.
//! L'image reste celle du processeur, tout refus ramène à la copie, rien
//! n'est peint dans un tampon que la carte lit, et rien n'est partagé ni
//! projeté dès que quelque chose est protégé.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod common;
mod engine;

use std::cell::Cell;
use std::rc::Rc;

use common::Env;
use engine::{Bench, CONTENT, Orders, SECRET, SMALL, assert_true_image, drag_out, session};
use jaspe_desktop::{
    DeviceEvent, EngineFault, EngineNews, EngineState, Exposure, FrameButton, LayerId, Scale,
    Session,
};
use jaspe_geom::{Rect, Size};
use jaspe_gpu::engine::{
    OP_CLOSE, OP_DAMAGE, OP_DRAW, OP_OPEN, OP_SHARE, OP_SURFACE, OP_UNSHARE, OP_UPDATE, OP_WIPE,
    OWNER_DESKTOP, OWNER_SYSTEM, Shared,
};
use jaspe_gpu::fake_engine::{KEPT, PRESENTED, SHOWN, Trouble, UNMAPPED};
use jaspe_ui::Button;

fn sharing<'s>(size: Size, turns: u32) -> Bench<'s> {
    let mut bench = Bench::new(size, turns);
    bench.engine().sharing();
    bench
}

fn click(b: &mut Bench<'_>) {
    for pressed in [true, false] {
        let button = Button::Primary;
        b.events.push(DeviceEvent::Button { button, pressed });
    }
}

/// Le pointeur sur le bouton qui agrandit la fenêtre du dessus.
fn point_at_maximize(s: &mut Session<'_, '_>) {
    let stack = s.desktop().seat().stack();
    let id = stack.focused().unwrap();
    let at = stack.button_rect(id, FrameButton::Maximize).unwrap();
    let from = s.pointer();
    let (dx, dy) = (at.x0() + 16 - from.x, at.y0() + 14 - from.y);
    s.feed(DeviceEvent::Motion { dx, dy }).unwrap();
}

/// Peintes en place, les fenêtres se voient comme le processeur les dessine, à
/// chaque changement ; aucune n'est plus copiée, et jamais dans le tampon que
/// la carte lit. Les surfaces du bureau et du système naissent protégées.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn shared_windows_show_the_image_of_the_processor() {
    let env = Env::new();
    for (size, scale, large) in [
        (SMALL, 1, false),
        (Size::new(1281, 961), 2, false),
        (Size::new(1360, 768), 1, true),
    ] {
        let what = format!("{size:?} × {scale}");
        let orders = Rc::new(Orders::default());
        orders.large.set(large);
        let mut s = session(&env, &orders, size, Scale::new(scale));
        let o = Rc::clone(&orders);
        let copied = Rc::new(Cell::new(0));
        let before = Rc::clone(&copied);
        let owners = Rc::new(Cell::new(false));
        let good = Rc::clone(&owners);
        let mut bench = sharing(size, 60)
            .watch(&orders)
            .script(move |b, wait| match wait {
                20 => {
                    assert!(b.card.shows_engine());
                    let (now, _) = b.engine().shared();
                    assert!(now > 0 && b.engine().mapped() == now, "{now}");
                    before.set(b.engine().asked(OP_UPDATE));
                    let desk = |o: &u32| matches!(*o, OWNER_DESKTOP | OWNER_SYSTEM);
                    let (kept, open) = (b.engine().owners(true), b.engine().owners(false));
                    good.set(kept.len() >= 2 && kept.iter().all(desk) && !open.iter().any(desk));
                }
                21..=50 if wait % 3 == 0 => {
                    o.color.set(wait);
                }
                _ => {}
            });
        s.run(&mut bench).unwrap();
        assert!(owners.get(), "{what} : propriétaires");
        assert_eq!(bench.engine().asked(OP_UPDATE), copied.get(), "{what}");
        assert!(bench.engine().asked(OP_DAMAGE) >= 10, "{what}");
        let engine = bench.engine();
        assert_eq!((engine.torn(), engine.reused()), (0, 0), "{what}");
        assert_eq!(bench.news, [], "{what}");
        assert_eq!(bench.blackest, 0, "{what}");
        assert!(bench.stalest <= 250, "{what} : {} ms", bench.stalest);
        assert!(bench.card.shows_engine(), "{what}");
        assert_eq!(orders.engine.get(), EngineState::Ready);
        assert_true_image(&bench, &mut s, size, &what);
    }
}

/// Le partage refusé, menti, ou impossible à projeter : la copie, sans un
/// défaut à dire, sans une séance de plus, et l'écran reste juste. Un moteur
/// ou une plateforme d'avant : la copie aussi.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn every_refusal_is_a_copy() {
    let env = Env::new();
    let place = Shared::of(Size::new(300, 200)).unwrap().words();
    let lie = |words: [u64; 3]| Trouble::Lie([0, words[0], words[1], words[2]]);
    let mut cases = Vec::new();
    for reason in [0, 1, 5, 6, 7, 11, 12, 99] {
        cases.push((OP_SHARE, Trouble::Refuse(1, reason)));
        cases.push((OP_SHARE, Trouble::Lie([1, reason, 0, 0])));
    }
    // Une issue qui ment sur la taille, ou ne dit rien.
    cases.push((OP_SHARE, lie(place)));
    cases.push((OP_SHARE, lie([1 << 40, place[1], 1 << 39])));
    cases.push((OP_SHARE, lie([0; 3])));
    for reason in [6, 12] {
        cases.push((OP_DAMAGE, Trouble::Refuse(1, reason)));
    }
    cases.push((OP_UNSHARE, Trouble::Refuse(1, 12)));
    // Occupé : la même demande est refaite, rien n'est perdu.
    for op in [OP_SHARE, OP_DAMAGE, OP_UNSHARE] {
        cases.push((op, Trouble::Refuse(5, 0)));
    }
    let cases = cases.into_iter().map(Some).chain([None, None, None]);
    for (rank, case) in cases.enumerate() {
        let what = format!("{rank} : {case:?}");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        point_at_maximize(&mut s);
        let o = Rc::clone(&orders);
        let mut bench = Bench::new(SMALL, 90)
            .watch(&orders)
            .script(move |b, wait| match wait {
                // Agrandie, elle couvre l'autre, qui rend ses tampons.
                30 | 60 => click(b),
                _ if wait % 7 == 0 => o.color.set(wait),
                _ => {}
            });
        match (case, rank % 3) {
            (Some((op, trouble)), _) => {
                bench.engine().sharing();
                bench.engine().trouble(op, 1, trouble);
            }
            // La plateforme ne projette pas ; le moteur est plus ancien, et la
            // plateforme le croit neuf ; ni l'un ni l'autre ne connaît.
            (None, 0) => {
                bench.engine().sharing();
                bench.engine().unmappable();
            }
            (None, 1) => bench.engine().older(),
            (None, _) => {}
        }
        s.run(&mut bench).unwrap();
        let engine = bench.engine.as_ref().unwrap();
        assert_eq!(engine.asked(OP_OPEN), 1, "{what}");
        assert_eq!((engine.torn(), engine.reused()), (0, 0), "{what}");
        if let Some((op, trouble)) = case {
            assert!(engine.asked(op) > 0, "{what} : pas demandé");
            // Une zone refusée ne coûte que sa surface, refaite et repartagée.
            let kept = matches!(op, OP_UNSHARE | OP_DAMAGE);
            let again = matches!(trouble, Trouble::Refuse(5, _)) || kept;
            assert!(
                op != OP_DAMAGE || bench.sharing > 0,
                "{what} : plus partagée"
            );
            assert!(again || bench.sharing == 0, "{what} : partagée");
            assert!(again || engine.asked(OP_UPDATE) > 0, "{what}");
            // Partagée peut-être : elle est rendue avant d'être copiée.
            let unsure = matches!(trouble, Trouble::Lie([0, ..]));
            assert!(!unsure || engine.asked(OP_UNSHARE) > 0, "{what} : gardée");
        } else {
            assert_eq!(engine.mapped(), 0, "{what}");
        }
        assert_eq!(bench.news, [], "{what}");
        assert!(bench.card.shows_engine(), "{what}");
        assert_eq!(bench.blackest, 0, "{what}");
        assert!(bench.stalest <= 250, "{what} : {} ms", bench.stalest);
        assert_true_image(&bench, &mut s, SMALL, &what);
    }
}

/// Agrandie, une fenêtre rend les tampons de celle qu'elle couvre **avant** de
/// prendre les siens ; fermée, l'autre les reprend.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_covered_window_gives_its_buffers_back_first() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    point_at_maximize(&mut s);
    let marks = Rc::new(Cell::new((0, 0)));
    let held = Rc::clone(&marks);
    let o = Rc::clone(&orders);
    let mut bench = sharing(SMALL, 120).script(move |b, wait| match wait {
        40 => {
            assert_eq!(b.engine().shared().0, 2);
            held.set((b.trace().len(), 0));
            click(b);
        }
        80 => {
            // Une seule, visible ; l'autre garde son image chez le moteur.
            assert_eq!((b.engine().shared().0, b.engine().mapped()), (1, 1));
            held.set((held.get().0, b.trace().len()));
            o.quits.set(1);
            o.leave.set(true);
        }
        119 => {
            assert_eq!((b.engine().shared().0, b.engine().mapped()), (1, 1));
            assert_eq!(b.engine().surfaces(), 3, "fond, panneau, fenêtre");
        }
        _ => {}
    });
    s.run(&mut bench).unwrap();
    let (from, until) = marks.get();
    let all = bench.trace();
    assert!(all[until..].contains(&OP_SHARE), "reprise");
    let trace = &all[from..until];
    let at = |op| trace.iter().position(|e| *e == op);
    let (back, taken) = (at(OP_UNSHARE).unwrap(), at(OP_SHARE).unwrap());
    assert!(back < taken, "{trace:?}");
    assert!(at(UNMAPPED).unwrap() < back, "{trace:?}");
    assert_eq!(bench.news, []);
    assert_true_image(&bench, &mut s, SMALL, "agrandie puis fermée");
}

/// Le prédicat, sur toutes les sortes de couches : les fenêtres ordinaires d'un
/// bureau ouvert, et rien d'autre. Une seule surface protégée, ou le verrou, et
/// plus aucune ne l'est, celles d'à côté comprises.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn only_the_windows_of_an_open_desktop_may_be_shared() {
    let env = Env::new();
    for cause in 0..5 {
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        match cause {
            0 => {}
            1 => orders.locked.set(true),
            2 => orders.secret.set(true),
            3 => {
                orders.alone.set(true);
                orders.secret.set(true);
            }
            _ => orders.system.set(true),
        }
        s.run(&mut sharing(SMALL, 5)).unwrap();
        let stack = s.desktop().seat().stack();
        let windows: Vec<_> = stack.order().iter().map(|w| LayerId::Window(*w)).collect();
        assert_eq!(windows.len(), if cause == 4 { 3 } else { 2 });
        for id in windows {
            assert_eq!(s.desktop().may_share(id), cause == 0, "{cause}, {id:?}");
        }
        for id in [
            LayerId::Wallpaper,
            LayerId::Launcher,
            LayerId::Switcher,
            LayerId::Panel,
            LayerId::Cursor,
        ] {
            assert!(!s.desktop().may_share(id), "{cause}, {id:?}");
        }
    }
}

/// Au repos, le partage établi ne coûte plus rien.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn an_idle_desktop_asks_nothing_more() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let seen = Rc::new(Cell::new(0));
    let mark = Rc::clone(&seen);
    let calls = move |b: &mut Bench<'_>| {
        [OP_SHARE, OP_UNSHARE, OP_DAMAGE, OP_DRAW, OP_SURFACE]
            .map(|op| b.engine().asked(op))
            .iter()
            .sum::<u32>()
    };
    let mut bench = sharing(SMALL, 200).script(move |b, wait| {
        if wait == 40 {
            mark.set(calls(b));
        } else if wait == 199 {
            assert_eq!(calls(b), mark.get());
        }
    });
    s.run(&mut bench).unwrap();
    assert!(seen.get() > 0);
}

/// Verrouillé, un secret ou une surface du système à l'écran, le réglage
/// coupé : les projections sont retirées, **puis** l'oubli demandé, **puis**
/// l'écran présenté, même si le moteur tarde, se tait, ou finit de partager.
/// Rien n'y est plus peint.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn everything_shared_is_given_back_before_the_lock_screen() {
    let env = Env::new();
    for cause in 0..5 {
        for (op, trouble) in [
            (OP_DRAW, None),
            (OP_DRAW, Some(Trouble::Slow(20))),
            (OP_DRAW, Some(Trouble::Mute)),
            (OP_SHARE, Some(Trouble::Slow(400))),
            (OP_SHARE, Some(Trouble::Mute)),
            (OP_WIPE, Some(Trouble::Mute)),
        ] {
            let what = format!("cause {cause}, demande {op}, {trouble:?}");
            let orders = Rc::new(Orders::default());
            let mut s = session(&env, &orders, SMALL, None);
            let o = Rc::clone(&orders);
            let mark = Rc::new(Cell::new(0));
            let marked = Rc::clone(&mark);
            let told = what.clone();
            let mut bench = sharing(SMALL, 60).script(move |b, wait| {
                let mapped = b.engine().mapped();
                match wait {
                    19 => {
                        if let Some(trouble) = trouble.filter(|_| op != OP_SHARE) {
                            b.engine().trouble(op, 1, trouble);
                        }
                        o.color.set(1);
                    }
                    20 => {
                        // Le partage en route, ou établi.
                        assert_eq!(mapped > 0, op != OP_SHARE, "{told}");
                        assert!(b.engine().asked(OP_SHARE) > 0, "{told}");
                        marked.set(b.trace().len());
                        b.engine().forget_received();
                        match cause {
                            0 => o.locked.set(true),
                            1 => o.secret.set(true),
                            2 => o.system.set(true),
                            // Une seule des deux fenêtres se protège.
                            3 => {
                                o.alone.set(true);
                                o.secret.set(true);
                            }
                            _ => o.accelerated.set(Some(false)),
                        }
                        o.color.set(2);
                    }
                    21.. => {
                        assert!(!b.card.shows_engine(), "{told}, tour {wait}");
                        assert_eq!(mapped, 0, "{told}, tour {wait}");
                    }
                    _ => {}
                }
            });
            if let Some(trouble) = trouble.filter(|_| op == OP_SHARE) {
                bench.engine().trouble(op, 1, trouble);
            }
            s.run(&mut bench).unwrap();
            let after = bench.trace().split_off(mark.get());
            let at = |op| after.iter().position(|e| *e == op);
            let last = after.iter().rposition(|e| *e == UNMAPPED);
            let (wiped, presented) = (at(OP_WIPE), at(PRESENTED));
            assert!(wiped.is_some() && wiped < presented, "{what} : {after:?}");
            assert!(last < wiped, "{what} : {after:?}");
            for op in [OP_SHARE, OP_DAMAGE, OP_SURFACE, OP_UPDATE, OP_DRAW, SHOWN] {
                assert!(!after.contains(&op), "{what} : demande {op}");
            }
            for color in 0..3 {
                for own in [0, SECRET] {
                    assert!(!bench.engine().received(CONTENT + color + own), "{what}");
                }
            }
            if !matches!(trouble, Some(Trouble::Mute)) {
                assert!(bench.engine().is_blank(), "{what}");
                assert_eq!(bench.engine().shared().0, 0, "{what}");
            }
            assert_true_image(&bench, &mut s, SMALL, &what);
        }
    }
}

/// La mémoire reprise sous la main du bureau, ou le moteur mort pendant qu'il
/// peint : le bureau continue, sur une image juste.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_memory_taken_back_does_not_stop_the_desktop() {
    let env = Env::new();
    for case in 0..3 {
        let what = format!("cas {case}");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let o = Rc::clone(&orders);
        let painted = Cell::new(0);
        let mut bench = sharing(SMALL, 120).watch(&orders).script(move |b, wait| {
            if case == 0 && wait > 30 && b.engine().paints() > painted.get() {
                // Retirée au tour même où la peinture a échoué.
                // L'autre, pas encore peinte, se rend aux tours suivants.
                assert!(b.engine().mapped() < 2, "tour {wait}");
                painted.set(u32::MAX);
            }
            if wait == 30 {
                assert_eq!(b.engine().mapped(), 2);
                painted.set(b.engine().paints());
                match case {
                    // Reprise, le moteur vivant.
                    0 => b.engine().revoke(),
                    // Mort, et personne ne le sait : peindre réussit encore.
                    1 => b.engine().die(),
                    // Il meurt sur la zone dite.
                    _ => b.engine().trouble(OP_DAMAGE, 1, Trouble::Die),
                }
            }
            if wait >= 30 && wait % 5 == 0 {
                o.color.set(wait);
            }
        });
        s.run(&mut bench).unwrap();
        assert_eq!(bench.engine().mapped(), 0, "{what}");
        if case == 0 {
            // Dit au journal, une fois : le bureau continue par la copie.
            assert_eq!(bench.news, [EngineNews::Unshared], "{what}");
            assert!(bench.card.shows_engine(), "{what}");
            assert_eq!(bench.sharing, 0, "{what} : à la copie");
        } else {
            assert_eq!(orders.engine.get(), EngineState::Condemned, "{what}");
        }
        assert!(bench.blackest <= 250, "{what} : {} ms", bench.blackest);
        assert!(bench.stalest <= 250, "{what} : {} ms", bench.stalest);
        assert_true_image(&bench, &mut s, SMALL, &what);
    }
}

/// La zone cliente de la fenêtre du dessus, à l'écran.
fn client_of_the_top(s: &Session<'_, '_>) -> Rect {
    let stack = s.desktop().seat().stack();
    stack.client_rect(stack.focused().unwrap()).unwrap()
}

/// Une grande fenêtre qui change à chaque tour, peinte lentement, par
/// morceaux éloignés : chaque image du moteur la montre telle qu'elle a été à
/// un instant, jamais moitié avant, moitié après.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn an_image_never_mixes_two_states_of_a_window() {
    let env = Env::new();
    let size = Size::new(1360, 768);
    for quilt in [false, true] {
        let orders = Rc::new(Orders::default());
        orders.large.set(true);
        orders.quilt.set(quilt);
        let mut s = session(&env, &orders, size, None);
        let o = Rc::clone(&orders);
        let mut bench = sharing(size, 160).script(move |_, wait| {
            if (60..140).contains(&wait) {
                o.color.set(wait);
            }
        });
        bench.client = Some((Rc::clone(&orders), client_of_the_top(&s)));
        bench.engine().brush(1);
        s.run(&mut bench).unwrap();
        let (mixed, all) = bench.mixed;
        assert!(all > 60, "{all}");
        assert_eq!(mixed, 0, "sur {all}, morceaux : {quilt}");
        assert!(bench.sharing > 0);
        assert_eq!((bench.engine().torn(), bench.engine().reused()), (0, 0));
        assert_eq!(bench.news, []);
        // Prises par chaque image, les zones ne s'accumulent pas : jamais rendue.
        assert_eq!(bench.engine().asked(OP_SHARE), 2);
        assert!(bench.engine().waiting() <= 4);
        assert_true_image(&bench, &mut s, size, "peinte lentement");
    }
}

/// Un transfert d'une page, une fenêtre plus large que lui, des dégâts
/// partout : jamais plus de zones que le moteur n'en garde, et le partage
/// tient.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn the_zones_of_an_image_stay_few() {
    let env = Env::new();
    let size = Size::new(1360, 768);
    let orders = Rc::new(Orders::default());
    orders.quilt.set(true);
    let mut s = session(&env, &orders, size, None);
    point_at_maximize(&mut s);
    let o = Rc::clone(&orders);
    let said = Rc::new(Cell::new((0, 0)));
    let mark = Rc::clone(&said);
    let mut bench = Bench::new(size, 200).room(1024).script(move |b, wait| {
        if wait == 20 {
            click(b);
        }
        let (damages, draws) = (b.engine().asked(OP_DAMAGE), b.engine().asked(OP_DRAW));
        if draws > mark.get().1 {
            mark.set((damages, draws));
        }
        assert!(damages - mark.get().0 <= 4, "tour {wait}");
        if (60..140).contains(&wait) {
            o.tint.set((1, wait));
        }
    });
    bench.engine().sharing();
    s.run(&mut bench).unwrap();
    let engine = bench.engine.as_ref().unwrap();
    assert_eq!(bench.sharing, 1, "agrandie, et toujours partagée");
    assert!(engine.asked(OP_DAMAGE) > 20);
    assert_eq!(bench.news, []);
    assert_true_image(&bench, &mut s, size, "une page");
}

/// Un moteur qui refuse chaque zone dite n'est pas recru sans fin : la surface
/// est refaite une fois, puis tout se copie.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn an_engine_that_refuses_every_zone_is_given_copies() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = sharing(SMALL, 120).script(move |b, wait| {
        if b.engine().asked(OP_DAMAGE) < 6 {
            b.engine().trouble(OP_DAMAGE, 1, Trouble::Refuse(1, 6));
        }
        if wait % 5 == 0 {
            o.color.set(wait);
        }
    });
    bench.engine().trouble(OP_DAMAGE, 1, Trouble::Refuse(1, 6));
    s.run(&mut bench).unwrap();
    let engine = bench.engine.as_ref().unwrap();
    assert!((2..=6).contains(&engine.asked(OP_DAMAGE)));
    assert_eq!(bench.sharing, 0);
    assert_eq!(bench.news, []);
    assert!(bench.card.shows_engine());
    assert_true_image(&bench, &mut s, SMALL, "zones refusées");
}

/// Le noyau ne confirme pas un retrait, ou la plateforme perd le moteur avec
/// ses projections : c'est dit, plus rien n'est peint dans la mémoire prêtée,
/// le moteur ne sert plus jusqu'au prochain démarrage, et le verrouillage garde
/// son ordre.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_projection_that_stays_condemns_the_engine() {
    let env = Env::new();
    for case in 0..4 {
        let what = format!("cas {case}");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        point_at_maximize(&mut s);
        let o = Rc::clone(&orders);
        let mark = Rc::new(Cell::new((0, 0)));
        let marked = Rc::clone(&mark);
        let mut bench = sharing(SMALL, 90).script(move |b, wait| {
            if wait == 30 {
                assert_eq!(b.engine().mapped(), 2);
                marked.set((b.trace().len(), b.engine().paints()));
                match case {
                    // Verrouillé, puis rouvert.
                    0 => o.locked.set(true),
                    // Agrandie, elle couvre l'autre, qui rend sa mémoire.
                    1 => click(b),
                    // Une fenêtre se ferme.
                    2 => o.leave.set(true),
                    _ => b.engine = None,
                }
                if let Some(engine) = &mut b.engine {
                    engine.stuck();
                }
            }
            if case == 0 && wait == 50 {
                o.locked.set(false);
            }
            if wait > 30 {
                o.color.set(wait);
            }
        });
        s.run(&mut bench).unwrap();
        let held = [
            EngineNews::Condemned(EngineFault::Held),
            EngineNews::Failed(EngineFault::Held),
        ];
        let told = bench.news.iter().filter(|n| held.contains(n)).count();
        assert_eq!(told, 1, "{what} : {:?}", bench.news);
        assert_eq!(orders.engine.get(), EngineState::Condemned, "{what}");
        assert!(!bench.card.shows_engine(), "{what}");
        assert_true_image(&bench, &mut s, SMALL, &what);
        if case == 3 {
            continue;
        }
        let (from, paints) = mark.get();
        if case == 0 {
            assert_eq!(bench.engine().paints(), paints, "{what}");
            let after = bench.trace().split_off(from);
            let at = |op| after.iter().position(|e| *e == op);
            assert!(
                at(OP_WIPE).is_some() && at(OP_WIPE) < at(PRESENTED),
                "{after:?}"
            );
        }
        assert_eq!(bench.engine().surfaces(), 0, "{what} : oublié");
        let paints = bench.engine().paints();
        bench.turns += 20;
        orders.color.set(200);
        s.run(&mut bench).unwrap();
        assert_eq!(bench.engine().paints(), paints, "{what} : boucle relancée");
    }
}

/// Une fenêtre traînée exactement sur l'autre rend la mémoire de celle qu'elle
/// couvre, même si elle change sans repos.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_busy_window_does_not_delay_what_is_given_back() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let stack = s.desktop().seat().stack();
    let rect = |w| stack.rect(w).unwrap();
    let top = stack.focused().unwrap();
    let under = *stack.order().iter().find(|w| **w != top).unwrap();
    let (a, b) = (rect(top), rect(under));
    assert_eq!(a.size(), b.size());
    let from = s.pointer();
    let (dx, dy) = (a.x0() + 100 - from.x, a.y0() + 12 - from.y);
    s.feed(DeviceEvent::Motion { dx, dy }).unwrap();
    let (dx, dy) = (b.x0() - a.x0(), b.y0() - a.y0());
    let o = Rc::clone(&orders);
    let mut bench = sharing(SMALL, 90).script(move |b, wait| {
        let button = Button::Primary;
        match wait {
            30 => assert_eq!(b.engine().shared().0, 2),
            31 => b.events.push(DeviceEvent::Button {
                button,
                pressed: true,
            }),
            32 => b.events.push(DeviceEvent::Motion { dx, dy }),
            33 => b.events.push(DeviceEvent::Button {
                button,
                pressed: false,
            }),
            60 => assert_eq!((b.engine().shared().0, b.engine().mapped()), (1, 1)),
            _ => {}
        }
        o.color.set(wait);
    });
    s.run(&mut bench).unwrap();
    assert_eq!(s.desktop().seat().stack().rect(top).unwrap(), b);
    assert_eq!(bench.news, []);
    assert_true_image(&bench, &mut s, SMALL, "traînée");
}

/// Ce que l'application déclare l'emporte à chaque tour sur ce que quiconque
/// a dit de sa fenêtre : une protégée ne devient pas partageable par la main
/// d'un autre.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn nobody_lifts_the_protection_an_application_declares() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    orders.alone.set(true);
    orders.secret.set(true);
    let mut s = session(&env, &orders, SMALL, None);
    let windows: Vec<_> = s.desktop().seat().stack().order().to_vec();
    for window in windows {
        s.desktop_mut().set_exposure(window, Exposure::Shareable);
    }
    let mut bench = sharing(SMALL, 40);
    s.run(&mut bench).unwrap();
    assert_eq!(bench.engine().asked(OP_SURFACE), 0);
    assert_eq!(bench.engine().asked(OP_SHARE), 0);
}

/// La bande de travail d'une peinture en place ne laisse pas de pixels dans le
/// tas du bureau.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn the_working_band_is_wiped() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let stack = s.desktop().seat().stack();
    let size = stack.rect(stack.focused().unwrap()).unwrap().size();
    let width = size.width as usize;
    // Des rangées entières, dès 16 384 pixels.
    let band = (16_usize << 10).div_ceil(width) * width * 4;
    assert!(size.area() as usize * 4 > band);
    jaspe_wipe::witness::reset();
    let mut bench = sharing(SMALL, 40);
    s.run(&mut bench).unwrap();
    assert!(bench.engine().paints() > 0);
    assert!(
        jaspe_wipe::witness::pods_of(band) >= 2,
        "une par fenêtre au moins"
    );
}

/// Presse ou relâche le bouton principal.
fn press(b: &mut Bench<'_>, pressed: bool) {
    let button = Button::Primary;
    b.events.push(DeviceEvent::Button { button, pressed });
}

/// Une fenêtre glissée en partie sous le panneau, une autre agrandie : aucune
/// des deux ne la couvre seule, ensemble si. Elle rend sa mémoire.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn several_layers_together_take_the_memory_of_what_they_hide() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let stack = s.desktop().seat().stack();
    let top = stack.focused().unwrap();
    let under = *stack.order().iter().find(|w| **w != top).unwrap();
    let panel = s.desktop().seat().panel_rect();
    let at = stack.rect(top).unwrap();
    let button = stack.button_rect(under, FrameButton::Maximize).unwrap();
    let grip = (at.x0() + 100, at.y0() + 12);
    let slide = panel.x1() - 20 - at.x0();
    let from = s.pointer();
    let (dx, dy) = (grip.0 - from.x, grip.1 - from.y);
    s.feed(DeviceEvent::Motion { dx, dy }).unwrap();
    let mut bench = sharing(SMALL, 90).script(move |b, wait| match wait {
        30 => {
            assert_eq!(b.engine().shared().0, 2);
            press(b, true);
        }
        31 => b.events.push(DeviceEvent::Motion { dx: slide, dy: 0 }),
        32 => press(b, false),
        33 => b.events.push(DeviceEvent::Motion {
            dx: button.x0() + 16 - grip.0 - slide,
            dy: button.y0() + 14 - grip.1,
        }),
        34 => click(b),
        _ => {}
    });
    s.run(&mut bench).unwrap();
    let stack = s.desktop().seat().stack();
    let (hidden, over) = (stack.rect(top).unwrap(), stack.rect(under).unwrap());
    assert!(
        hidden.x0() < over.x0() && panel.x1() < hidden.x1(),
        "{hidden:?} {over:?}"
    );
    assert_eq!(bench.sharing, 1);
    assert_eq!(bench.news, []);
    assert_true_image(&bench, &mut s, SMALL, "panneau et fenêtre");
}

/// Ce qui changeait dans une fenêtre au moment où elle rend sa mémoire n'est
/// pas perdu : découverte, sans être repartagée, elle est entière.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn what_was_not_painted_yet_is_copied_once_given_back() {
    let env = Env::new();
    for last in 30..37 {
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        let stack = s.desktop().seat().stack();
        let top = stack.focused().unwrap();
        let under = *stack.order().iter().find(|w| **w != top).unwrap();
        let (a, b) = (stack.rect(top).unwrap(), stack.rect(under).unwrap());
        let from = s.pointer();
        let (dx, dy) = (a.x0() + 100 - from.x, a.y0() + 12 - from.y);
        s.feed(DeviceEvent::Motion { dx, dy }).unwrap();
        let (dx, dy) = (b.x0() - a.x0(), b.y0() - a.y0());
        let o = Rc::clone(&orders);
        let mut bench = sharing(SMALL, 110).script(move |b, wait| {
            match wait {
                31 | 70 => press(b, true),
                32 => b.events.push(DeviceEvent::Motion { dx, dy }),
                50 => {
                    assert_eq!(b.engine().shared().0, 1);
                    b.engine().trouble(OP_SHARE, 1, Trouble::Refuse(1, 1));
                }
                71 => b.events.push(DeviceEvent::Motion { dx: -dx, dy: -dy }),
                33 | 72 => press(b, false),
                _ => {}
            }
            if (20..=last).contains(&wait) {
                o.color.set(wait);
            }
        });
        s.run(&mut bench).unwrap();
        assert_eq!(bench.sharing, 0, "jusqu'au tour {last}");
        assert_true_image(&bench, &mut s, SMALL, &format!("jusqu'au tour {last}"));
    }
}

/// **L'écran entier, à chaque tour** : ce que montre le moteur est ce que le
/// processeur a montré à un tour, pas un mélange de deux, et jamais un tour
/// d'avant celui déjà montré. Une fenêtre est partagée, l'autre copiée, et les
/// deux changent ensemble ; les appels et la peinture prennent leur temps.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn every_image_is_the_whole_desktop_at_one_instant() {
    let env = Env::new();
    let size = Size::new(1360, 768);
    for (case, brush, copy) in [(0, 0, 0), (1, 1, 0), (2, 1, 60), (3, 0, 60), (4, 0, 60)] {
        let show = |accelerated: bool| {
            let orders = Rc::new(Orders::default());
            orders.large.set(true);
            orders.tiny.set(true);
            orders.quilt.set(case % 2 == 1);
            let mut s = session(&env, &orders, size, None);
            orders.accelerated.set(Some(accelerated));
            if case == 4 {
                // Deux fenêtres copiées, et une partagée.
                orders.wants.set(Some(2));
            }
            // À deux copies, l'image est au processeur : le temps d'une autre.
            let every = if case == 4 { 40 } else { 7 };
            let o = Rc::clone(&orders);
            let mut bench = sharing(size, 200).script(move |_, wait| {
                // Sans repos, puis de loin en loin.
                if wait >= 40 && (wait < 100 || wait % every == 0) {
                    o.color.set(wait);
                }
            });
            bench.engine().brush(brush);
            bench.engine().work(copy, 0);
            s.run(&mut bench).unwrap();
            (bench.frames.clone(), bench.sharing, bench.news.clone())
        };
        let (states, ..) = show(false);
        let (frames, shared, news) = show(true);
        assert_eq!((shared, news), (1, vec![]), "cas {case}");
        let (mut past, mut seen) = (0, 0);
        for (turn, (print, by_engine)) in frames.iter().enumerate() {
            // Le dernier tour où le bureau sans moteur a montré cet écran.
            let state = states[..=turn].iter().rposition(|(p, _)| p == print);
            let state = state.unwrap_or_else(|| panic!("cas {case}, tour {turn} : un mélange"));
            assert!(state >= past, "cas {case}, tour {turn} : en arrière");
            (past, seen) = (state, seen + u32::from(*by_engine));
        }
        assert!(seen > 40, "cas {case} : {seen}");
    }
}

/// Une application qui ne change que hors de l'écran, sans fin et sans que rien
/// n'ait à se redessiner : rien n'est dit, et rien n'est perdu quand la fenêtre
/// revient.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn what_changes_off_the_screen_waits_there() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    orders.corner.set(true);
    let mut s = session(&env, &orders, SMALL, None);
    drag_out(&mut s);
    let top = s.desktop().seat().stack().focused().unwrap();
    let home = s.desktop().seat().stack().rect(top).unwrap();
    let from = s.pointer();
    let grip = (home.x0() + 30 - from.x, home.y0() + 12 - from.y);
    s.feed(DeviceEvent::Motion {
        dx: grip.0,
        dy: grip.1,
    })
    .unwrap();
    let o = Rc::clone(&orders);
    let said = Rc::new(Cell::new(0));
    let mark = Rc::clone(&said);
    let mut bench = sharing(SMALL, 300).script(move |b, wait| {
        match wait {
            40 => {
                assert_eq!(b.engine().shared().0, 2);
                mark.set(b.engine().asked(OP_DAMAGE));
            }
            260 => {
                assert_eq!(b.engine().asked(OP_DAMAGE), mark.get(), "rien à dire");
                assert!(b.card.shows_engine());
                press(b, true);
            }
            261 => b.events.push(DeviceEvent::Motion { dx: -300, dy: -300 }),
            262 => press(b, false),
            _ => {}
        }
        if (40..250).contains(&wait) {
            o.tint.set((1, wait));
        }
    });
    s.run(&mut bench).unwrap();
    assert!(
        bench.engine().waiting() <= 4,
        "{}",
        bench.engine().waiting()
    );
    assert_eq!((bench.sharing, bench.news.len()), (2, 0));
    assert_true_image(&bench, &mut s, SMALL, "revenue");
}

/// Après un retrait que rien ne confirme, le moteur ne reçoit plus que l'oubli
/// et la fermeture, **dès l'instant même** : ni une peinture, ni une demande,
/// alors que deux fenêtres ont chacune de quoi peindre.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_condemned_engine_receives_nothing_more() {
    let env = Env::new();
    for case in 0..3 {
        let what = format!("cas {case}");
        let orders = Rc::new(Orders::default());
        let mut s = session(&env, &orders, SMALL, None);
        point_at_maximize(&mut s);
        let o = Rc::clone(&orders);
        let paints = Rc::new(Cell::new(0));
        let mark = Rc::clone(&paints);
        let mut bench = sharing(SMALL, 90).script(move |b, wait| {
            if wait == 30 {
                assert_eq!(b.engine().mapped(), 2);
                mark.set(b.engine().paints());
                b.engine().stuck();
                match case {
                    // La première peinture échoue, et son retrait aussi.
                    0 => b.engine().revoke(),
                    1 => click(b),
                    _ => o.leave.set(true),
                }
            }
            if wait >= 30 {
                o.color.set(wait);
            }
        });
        s.run(&mut bench).unwrap();
        let trace = bench.trace();
        let at = trace.iter().position(|e| *e == KEPT).unwrap();
        let after = &trace[at..];
        let allowed = [KEPT, OP_WIPE, OP_CLOSE, PRESENTED];
        assert!(
            after.iter().all(|e| allowed.contains(e)),
            "{what} : {after:?}"
        );
        assert!(after.contains(&OP_WIPE), "{what}");
        if case == 0 {
            assert_eq!(bench.engine().paints(), paints.get() + 1, "{what}");
        }
        assert_eq!(orders.engine.get(), EngineState::Condemned, "{what}");
        assert_true_image(&bench, &mut s, SMALL, &what);
    }
}

/// Projeter s'arrête en route, et le retrait n'est pas confirmé : dit aussitôt,
/// pas au prochain verrouillage.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_memory_projected_halfway_condemns_at_once() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let mut bench = sharing(SMALL, 60).script(|b, _| {
        // Au tour même du refus.
        let kept = b.trace().contains(&KEPT);
        assert_eq!(kept, !b.news.is_empty());
    });
    bench.engine().halfway();
    s.run(&mut bench).unwrap();
    assert_eq!(bench.news, [EngineNews::Condemned(EngineFault::Held)]);
    let engine = bench.engine();
    assert_eq!(
        (engine.paints(), engine.surfaces(), engine.asked(OP_SHARE)),
        (0, 0, 1)
    );
    assert_eq!(orders.engine.get(), EngineState::Condemned);
    assert_true_image(&bench, &mut s, SMALL, "à moitié");
}

/// Le verrouillage demandé au milieu d'une grande peinture très lente : elle
/// s'arrête à sa borne, et l'écran est fermé, tout rendu, bien avant qu'elle
/// n'aurait fini.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_large_painting_does_not_hold_the_lock() {
    let env = Env::new();
    let size = Size::new(1360, 768);
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, size, None);
    point_at_maximize(&mut s);
    let o = Rc::clone(&orders);
    let closed = Rc::new(Cell::new(None));
    let start = Rc::new(Cell::new(0));
    let asked = Rc::clone(&start);
    let mark = Rc::clone(&closed);
    let mut bench = sharing(size, 90).script(move |b, wait| {
        match wait {
            20 => click(b),
            50 => {
                assert_eq!(b.engine().shared().0, 1);
                // Soixante bandes : 240 ms.
                b.engine().brush(4);
                o.color.set(wait);
                let at = b.engine().paints() + 1;
                b.lock_at = Some((at, Rc::clone(&o)));
            }
            // Le début du tour qui a peint.
            51 => asked.set(b.turned),
            _ => {}
        }
        if wait > 50 && mark.get().is_none() && !b.card.shows_engine() && o.locked.get() {
            let done = (b.engine().mapped(), b.engine().asked(OP_WIPE));
            if done == (0, 1) {
                mark.set(Some((b.clock(), b.engine().paints())));
            }
        }
    });
    s.run(&mut bench).unwrap();
    assert!(bench.lock_at.is_none(), "jamais demandé");
    let (at, paints) = closed.get().expect("jamais fermé");
    assert_eq!(bench.engine().paints(), paints, "peinte sous le verrou");
    // Cinquante, une tranche de seize bandes, et les appels de l'arrêt.
    let took = at - start.get();
    assert!(took <= 50 + 64 + 30, "{took} ms");
}

/// Une peinture trop longue laisse l'image au processeur ; deux de suite, tout
/// se copie jusqu'à la prochaine séance.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_painting_that_is_too_long_ends_the_sharing() {
    let env = Env::new();
    let size = Size::new(1360, 768);
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, size, None);
    point_at_maximize(&mut s);
    let o = Rc::clone(&orders);
    let mut bench = sharing(size, 160).script(move |b, wait| {
        match wait {
            20 => click(b),
            // Une seule : la suivante aboutit, et le partage tient.
            50 | 90 => b.engine().brush(4),
            51 => b.engine().brush(0),
            89 => assert_eq!(b.engine().shared().0, 1, "une seule fois"),
            _ => {}
        }
        if wait % 10 == 0 && wait <= 100 {
            o.color.set(wait);
        }
    });
    s.run(&mut bench).unwrap();
    assert_eq!(
        (bench.sharing, bench.news.as_slice()),
        (0, &[EngineNews::Unshared][..])
    );
    assert!(bench.card.shows_engine());
    assert_true_image(&bench, &mut s, size, "trop lente");
}

/// Un refus d'une séance ne compte pas dans la suivante : une zone refusée,
/// verrouillé puis rouvert, une autre refusée, et le partage tient.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_refusal_counts_in_its_own_session_only() {
    let env = Env::new();
    let orders = Rc::new(Orders::default());
    let mut s = session(&env, &orders, SMALL, None);
    let o = Rc::clone(&orders);
    let mut bench = sharing(SMALL, 200).script(move |b, wait| {
        match wait {
            30 => {
                assert_eq!(b.engine().shared().0, 2);
                b.engine().trouble(OP_DAMAGE, 1, Trouble::Refuse(1, 6));
                o.color.set(wait);
            }
            // Avant qu'une image ne paraisse.
            32 => {
                assert!(!b.card.shows_engine());
                o.locked.set(true);
            }
            50 => {
                o.locked.set(false);
                b.engine().trouble(OP_DAMAGE, 1, Trouble::Refuse(1, 6));
            }
            // Avant la première image de la seconde séance.
            51..=120 => o.color.set(wait),
            _ => {}
        }
    });
    s.run(&mut bench).unwrap();
    assert_eq!(bench.engine().asked(OP_OPEN), 2);
    assert_eq!((bench.sharing, bench.news.len()), (2, 0));
    assert_true_image(&bench, &mut s, SMALL, "deux séances");
}

/// Deux petites fenêtres copiées changent sans repos à côté d'une partagée, bien
/// plus longtemps que les cinq bornes de remplissage : l'écran est au
/// processeur par choix, rien n'est compté ni dit, et le moteur reprend dès
/// qu'elles cessent.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau entier composé plusieurs fois ; sur l'hôte ; sous Miri, jaspe-gpu (tests/engine.rs) parcourt les mots, la voie et le faux moteur"
)]
fn a_chosen_fallback_is_not_a_failure() {
    const BUSY: u32 = 200;
    let env = Env::new();
    let size = Size::new(1360, 768);
    let orders = Rc::new(Orders::default());
    orders.large.set(true);
    orders.tiny.set(true);
    orders.wants.set(Some(2));
    let mut s = session(&env, &orders, size, None);
    let o = Rc::clone(&orders);
    let by_processor = Rc::new(Cell::new(0));
    let count = Rc::clone(&by_processor);
    let mut bench = sharing(size, BUSY + 60).script(move |b, wait| {
        if (40..BUSY).contains(&wait) {
            o.color.set(wait);
            b.now += 2_000;
            count.set(count.get() + u32::from(!b.card.shows_engine()));
        }
    });
    s.run(&mut bench).unwrap();
    assert!(bench.now > 250_000, "{}", bench.now);
    assert!(by_processor.get() > BUSY / 2, "{}", by_processor.get());
    assert_eq!((bench.sharing, bench.news.as_slice()), (1, &[][..]));
    assert_eq!(orders.engine.get(), EngineState::Ready);
    assert!(bench.card.shows_engine());
    assert_true_image(&bench, &mut s, size, "reprise");
}
