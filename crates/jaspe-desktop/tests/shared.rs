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
use engine::{Bench, CONTENT, Orders, SECRET, SMALL, assert_true_image, session};
use jaspe_desktop::{DeviceEvent, EngineState, FrameButton, LayerId, Scale, Session};
use jaspe_geom::Size;
use jaspe_gpu::engine::{
    OP_DAMAGE, OP_DRAW, OP_OPEN, OP_SHARE, OP_SURFACE, OP_UNSHARE, OP_UPDATE, OP_WIPE,
    OWNER_DESKTOP, OWNER_SYSTEM, Shared,
};
use jaspe_gpu::fake_engine::{PRESENTED, SHOWN, Trouble, UNMAPPED};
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
        assert_eq!((bench.engine().torn(), bench.news.len()), (0, 0), "{what}");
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
        let engine = bench.engine();
        assert_eq!(engine.asked(OP_OPEN), 1, "{what}");
        assert_eq!(engine.torn(), 0, "{what}");
        if let Some((op, trouble)) = case {
            assert!(engine.asked(op) > 0, "{what} : pas demandé");
            let again = matches!(trouble, Trouble::Refuse(5, _)) || op == OP_UNSHARE;
            assert!(again || engine.shared().0 == 0, "{what} : partagée");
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
    for cause in 0..4 {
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
        let mut bench = sharing(SMALL, 120).watch(&orders).script(move |b, wait| {
            if wait == 30 {
                assert!(b.engine().mapped() > 0);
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
            assert_eq!(bench.news, [], "{what}");
            assert!(bench.card.shows_engine(), "{what}");
            assert_eq!(bench.engine().shared().0, 0, "{what} : à la copie");
        } else {
            assert_eq!(orders.engine.get(), EngineState::Condemned, "{what}");
        }
        assert!(bench.blackest <= 250, "{what} : {} ms", bench.blackest);
        assert!(bench.stalest <= 250, "{what} : {} ms", bench.stalest);
        assert_true_image(&bench, &mut s, SMALL, &what);
    }
}
