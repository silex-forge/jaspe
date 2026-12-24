//! « Moniteur » : les mesures d'une seconde à l'autre, la navigation au
//! clavier et à la souris, les refus d'une source hostile, et l'écran au
//! pixel près en 1360 × 768 et en 2560 × 1600 à l'échelle 2, en clair et
//! en sombre.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Bench, pnm, setup_for};
use jaspe_bureau::{
    MONITOR, MetricsSource, ProcessSample, Sample, Scale, Services, SimulatedMetrics, Time,
};
use jaspe_geom::{Point, Size};
use jaspe_testkit::assert_digest;

/// Compare l'écran à son empreinte ; sous `JASPE_SHOTS=<dossier>`, le
/// dépose aussi en PPM (pour les captures).
fn check(name: &str, bench: &Bench) {
    assert_digest(name, &pnm(&bench.display));
    if let Ok(dir) = std::env::var("JASPE_SHOTS") {
        let (w, h) = (bench.display.width(), bench.display.height());
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        for p in bench.display.data() {
            let [_, r, g, b] = p.to_be_bytes();
            out.extend_from_slice(&[r, g, b]);
        }
        std::fs::write(format!("{dir}/{name}.ppm"), out).unwrap();
    }
}
use jaspe_theme::Theme;

const TAB: u8 = 0x2B;
const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const BACKSPACE: u8 = 0x2A;
const RIGHT: u8 = 0x4F;
const LEFT: u8 = 0x50;
const DOWN: u8 = 0x51;
const UP: u8 = 0x52;
const HOME: u8 = 0x4A;
const END: u8 = 0x4D;
const R: u8 = 0x15;

type Desk = (jaspe_bureau::Session<'static, 'static>, Bench);

fn desk_with(services: Services, screen: Size, scale: u8, theme: Theme) -> Desk {
    let mut setup = setup_for(screen, theme);
    setup.look.scale = Scale::new(scale);
    setup.autostart = &[MONITOR];
    let session = jaspe_bureau::session_with(setup, services).unwrap();
    assert_eq!(session.windows(), 1);
    (session, Bench::dense(screen, Scale::new(scale)))
}

fn desk(screen: Size, scale: u8, theme: Theme) -> Desk {
    desk_with(Services::default(), screen, scale, theme)
}

fn small() -> Desk {
    desk(Size::new(1360, 768), 1, Theme::Dark)
}

/// Fait passer `seconds` secondes, une mesure à la fois.
fn wait(session: &mut jaspe_bureau::Session<'static, 'static>, bench: &mut Bench, seconds: u64) {
    for _ in 0..seconds {
        bench.time.now += 1000;
        session.run(bench).unwrap();
    }
}

fn frame(session: &mut jaspe_bureau::Session<'static, 'static>, bench: &mut Bench) -> Vec<u32> {
    session.run(bench).unwrap();
    bench.display.data().to_vec()
}

/// Une touche, puis l'écran.
fn press(
    session: &mut jaspe_bureau::Session<'static, 'static>,
    bench: &mut Bench,
    key: u8,
) -> Vec<u32> {
    bench.tap(key);
    frame(session, bench)
}

/// Le moniteur s'ouvre avec un historique déjà plein, sans service de
/// mesures (la source simulée le dit), et ne laisse aucun pixel de fond.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768, polices et atlas entiers ; sur l'hôte ; sous Miri, les jumeaux par morceau de monitor::view::tests (correspondance fonction → jumeau en tête du module) et monitor::tests::the_monitor_draws_whole_once_then_keeps_still_and_closes et monitor::tests::a_new_second_repaints_only_the_body tracent les mêmes vues"
)]
fn it_opens_with_a_full_history_and_paints_every_pixel() {
    let (mut session, mut bench) = small();
    session.run(&mut bench).unwrap();
    assert!(bench.display.data().iter().all(|p| *p != 0xFF00_FF00));
    let first = bench.display.data().to_vec();
    assert_eq!(session.windows(), 1);
    // Même seconde : l'écran ne bouge pas.
    assert!(frame(&mut session, &mut bench) == first);
    // Une seconde de plus : une mesure nouvelle, l'écran change.
    wait(&mut session, &mut bench, 1);
    assert!(bench.display.data() != &first[..]);
}

/// Tant qu'une fenêtre est ouverte, le bureau demande à se réveiller à la
/// seconde suivante ; sans fenêtre, il ne demande rien.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768 ; sur l'hôte ; sous Miri, les jumeaux par morceau de monitor::view::tests (correspondance fonction → jumeau en tête du module) et monitor::tests::the_monitor_draws_whole_once_then_keeps_still_and_closes et monitor::tests::a_new_second_repaints_only_the_body tracent les mêmes vues"
)]
fn the_desktop_wakes_every_second_while_it_is_open() {
    let (mut session, _bench) = small();
    let at = |now| Time { now, day: None };
    assert_eq!(session.tick(at(0)).unwrap(), Some(1000));
    assert_eq!(session.tick(at(1_250)).unwrap(), Some(2000));
    assert_eq!(session.tick(at(1_999)).unwrap(), Some(2000));
    let bare = {
        let mut setup = setup_for(Size::new(1360, 768), Theme::Dark);
        setup.autostart = &[];
        jaspe_bureau::session_with(setup, Services::default()).unwrap()
    };
    let mut bare = bare;
    assert_eq!(bare.tick(at(500)).unwrap(), None);
}

/// Tout se fait au clavier : vues, durées, tri, choix, détail, retour.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768 ; sur l'hôte ; sous Miri, les jumeaux par morceau de monitor::view::tests (correspondance fonction → jumeau en tête du module) et monitor::tests::the_monitor_draws_whole_once_then_keeps_still_and_closes et monitor::tests::a_new_second_repaints_only_the_body tracent les mêmes vues"
)]
fn the_keyboard_drives_every_view() {
    let (mut session, mut bench) = small();
    let overview = frame(&mut session, &mut bench);
    // Durées : → les parcourt jusqu'à une heure et s'y arrête, ← revient.
    let five = press(&mut session, &mut bench, RIGHT);
    let hour = press(&mut session, &mut bench, RIGHT);
    assert!(five != overview);
    assert!(hour != five);
    assert!(
        press(&mut session, &mut bench, RIGHT) == hour,
        "l'heure est la dernière durée"
    );
    assert!(press(&mut session, &mut bench, LEFT) == five);
    assert!(press(&mut session, &mut bench, LEFT) == overview);
    assert!(
        press(&mut session, &mut bench, LEFT) == overview,
        "60 s est la première"
    );
    // Les touches sans effet ne changent rien.
    assert!(press(&mut session, &mut bench, UP) == overview);
    assert!(press(&mut session, &mut bench, ENTER) == overview);
    // Processus : trié par processeur ; ↓ choisit, ↑ revient.
    let list = press(&mut session, &mut bench, TAB);
    assert!(list != overview);
    let second = press(&mut session, &mut bench, DOWN);
    assert!(second != list);
    assert!(press(&mut session, &mut bench, UP) == list);
    assert!(
        press(&mut session, &mut bench, UP) == list,
        "on ne sort pas par le haut"
    );
    let last = press(&mut session, &mut bench, END);
    assert!(last != list);
    assert!(
        press(&mut session, &mut bench, DOWN) == last,
        "on ne sort pas par le bas"
    );
    assert!(press(&mut session, &mut bench, HOME) == list);
    // Colonnes : → change le tri, R l'inverse, ← revient.
    let by_memory = press(&mut session, &mut bench, RIGHT);
    assert!(by_memory != list);
    let reversed = press(&mut session, &mut bench, R);
    assert!(reversed != by_memory);
    assert!(press(&mut session, &mut bench, R) == by_memory);
    assert!(press(&mut session, &mut bench, LEFT) == list);
    // Détail : Entrée l'ouvre, Échap et Retour arrière le ferment.
    let detail = press(&mut session, &mut bench, ENTER);
    assert!(detail != list);
    assert!(press(&mut session, &mut bench, ESCAPE) == list);
    press(&mut session, &mut bench, ENTER);
    assert!(press(&mut session, &mut bench, BACKSPACE) == list);
    // Dans le détail, ← et → règlent aussi la durée.
    press(&mut session, &mut bench, ENTER);
    let five = press(&mut session, &mut bench, RIGHT);
    assert!(five != detail);
    // Tab revient à la vue d'ensemble, quelle que soit la vue.
    let back = press(&mut session, &mut bench, TAB);
    assert!(back != five);
}

/// La souris : les durées, les onglets, les colonnes, une rangée (un
/// second clic ouvre le détail).
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768 ; sur l'hôte ; sous Miri, les jumeaux par morceau de monitor::view::tests (correspondance fonction → jumeau en tête du module) et monitor::tests::the_monitor_draws_whole_once_then_keeps_still_and_closes et monitor::tests::a_new_second_repaints_only_the_body tracent les mêmes vues"
)]
fn the_mouse_picks_ranges_tabs_columns_and_rows() {
    let (mut session, mut bench) = small();
    let overview = frame(&mut session, &mut bench);
    let stack = session.desktop().seat().stack();
    let client = stack.client_rect(stack.order()[0]).unwrap();
    let (x0, y0) = (client.x0(), client.y0());
    let width = i32::try_from(client.width()).unwrap();
    // La pastille « 5 min » : deuxième en partant de la droite.
    let click = |session: &mut jaspe_bureau::Session<'static, 'static>,
                 bench: &mut Bench,
                 x: i32,
                 y: i32| {
        bench.point_at(Point::new(x, y));
        bench.button(true);
        bench.button(false);
        frame(session, bench)
    };
    let five = click(&mut session, &mut bench, x0 + width - 16 - 64 - 29, y0 + 28);
    assert!(five != overview);
    let by_key = {
        let (mut s2, mut b2) = small();
        frame(&mut s2, &mut b2);
        b2.point_at(Point::new(x0 + width - 16 - 64 - 29, y0 + 28));
        press(&mut s2, &mut b2, RIGHT)
    };
    assert!(five == by_key, "la pastille fait ce que → fait");
    // L'onglet « Processus » : après « Vue d'ensemble » (≈ 150 unités).
    let list = click(&mut session, &mut bench, x0 + 16 + 150 + 6 + 40, y0 + 28);
    assert!(list != five);
    let by_tab = {
        let (mut s2, mut b2) = small();
        frame(&mut s2, &mut b2);
        b2.point_at(Point::new(x0 + 16 + 150 + 6 + 40, y0 + 28));
        press(&mut s2, &mut b2, TAB)
    };
    assert!(list == by_tab, "l'onglet fait ce que Tab fait");
    // Une rangée : le premier clic la choisit, le second ouvre le détail.
    let row = (x0 + 60, y0 + 28 + 12 + 56 + 12 + 34 + 2 + 32 + 16 + 16);
    let picked = click(&mut session, &mut bench, row.0, row.1);
    let opened = click(&mut session, &mut bench, row.0, row.1);
    assert!(opened != picked);
    // Une zone sans effet : rien ne bouge.
    let dead = click(&mut session, &mut bench, x0 + 3, y0 + 3);
    let untouched = {
        // Même chemin, mais sans cliquer au dernier point.
        let (mut s2, mut b2) = small();
        frame(&mut s2, &mut b2);
        click(&mut s2, &mut b2, x0 + width - 16 - 64 - 29, y0 + 28);
        click(&mut s2, &mut b2, x0 + 16 + 150 + 6 + 40, y0 + 28);
        click(&mut s2, &mut b2, row.0, row.1);
        click(&mut s2, &mut b2, row.0, row.1);
        b2.point_at(Point::new(x0 + 3, y0 + 3));
        frame(&mut s2, &mut b2)
    };
    assert!(dead == untouched);
}

/// Un service de mesures hostile ne fait pas paniquer le moniteur : trop de
/// cœurs et de processus, des noms immenses, des compteurs qui reculent,
/// des processus qui apparaissent et disparaissent.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768 ; sur l'hôte ; sous Miri, les jumeaux par morceau de monitor::view::tests (correspondance fonction → jumeau en tête du module) et monitor::tests::the_monitor_draws_whole_once_then_keeps_still_and_closes et monitor::tests::a_new_second_repaints_only_the_body tracent les mêmes vues"
)]
fn a_hostile_source_does_not_panic() {
    struct Hostile(u64);
    impl MetricsSource for Hostile {
        fn sample(&mut self, now_ms: u64) -> Option<Sample> {
            let t = now_ms / 1000;
            if t < self.0 {
                return None;
            }
            self.0 = t + 1;
            let wild = if t.is_multiple_of(2) { u64::MAX } else { 7 };
            Some(Sample {
                at_ms: now_ms,
                cpu: vec![u16::MAX; 300],
                mem_total: if t.is_multiple_of(3) { 0 } else { u64::MAX },
                mem_kernel: Some(u64::MAX),
                mem_services: u64::MAX,
                mem_buffers: Some(wild),
                mem_drivers: wild,
                mem_free: Some(wild),
                net_rx: Some(wild),
                net_tx: Some(u64::MAX - wild),
                disk_read: Some(wild),
                disk_write: Some(wild),
                irq: wild,
                ipc: wild,
                processes: (0..400u32)
                    .filter(|p| (p + u32::try_from(t).unwrap()) % 5 != 0)
                    .map(|pid| ProcessSample {
                        pid,
                        name: "é\u{7}x".repeat(200),
                        cpu_ns: wild,
                        resident: wild,
                        quota_used: u64::MAX,
                        quota: if pid % 2 == 0 { 0 } else { 1 },
                        caps: u32::MAX,
                        ipc: Some(wild),
                    })
                    .collect(),
            })
        }
    }
    let services = Services {
        metrics: Some(Box::new(|| Box::new(Hostile(0)) as Box<dyn MetricsSource>)),
        ..Services::default()
    };
    let (mut session, mut bench) = desk_with(services, Size::new(1360, 768), 1, Theme::Light);
    for key in [
        None,
        Some(TAB),
        Some(DOWN),
        Some(END),
        Some(ENTER),
        Some(RIGHT),
        Some(ESCAPE),
        Some(TAB),
    ] {
        if let Some(key) = key {
            bench.tap(key);
        }
        wait(&mut session, &mut bench, 3);
    }
    assert!(bench.display.data().iter().all(|p| *p != 0xFF00_FF00));
}

/// Une source qui ne répond jamais : la fenêtre s'ouvre et reste vide mais
/// lisible.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768 ; sur l'hôte ; sous Miri, monitor::history::tests parcourt l'historique vide"
)]
fn a_silent_source_leaves_an_empty_but_drawn_window() {
    struct Silent;
    impl MetricsSource for Silent {
        fn sample(&mut self, _now_ms: u64) -> Option<Sample> {
            None
        }
    }
    let services = Services {
        metrics: Some(Box::new(|| Box::new(Silent) as Box<dyn MetricsSource>)),
        ..Services::default()
    };
    let (mut session, mut bench) = desk_with(services, Size::new(1360, 768), 1, Theme::Dark);
    wait(&mut session, &mut bench, 2);
    for key in [TAB, DOWN, ENTER, TAB, RIGHT] {
        press(&mut session, &mut bench, key);
    }
    assert!(bench.display.data().iter().all(|p| *p != 0xFF00_FF00));
}

/// Deux fenêtres lisent chacune leur source, et les mesures données par la
/// plateforme remplacent la simulation.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 1360 × 768 ; sur l'hôte ; sous Miri, les jumeaux par morceau de monitor::view::tests (correspondance fonction → jumeau en tête du module) et monitor::tests::the_monitor_draws_whole_once_then_keeps_still_and_closes et monitor::tests::a_new_second_repaints_only_the_body tracent les mêmes vues"
)]
fn the_platform_source_replaces_the_simulation() {
    let opened = Rc::new(RefCell::new(0u32));
    let count = Rc::clone(&opened);
    let services = Services {
        metrics: Some(Box::new(move || {
            *count.borrow_mut() += 1;
            Box::new(SimulatedMetrics::new(99)) as Box<dyn MetricsSource>
        })),
        ..Services::default()
    };
    let (mut session, mut bench) = desk_with(services, Size::new(1360, 768), 1, Theme::Dark);
    session.run(&mut bench).unwrap();
    assert_eq!(*opened.borrow(), 1);
}

/// L'écran au pixel près : la vue d'ensemble (en 60 s, 5 min, 1 h), les
/// processus (tri par processeur puis par mémoire) et le détail d'un
/// processus, sur l'écran du portable et sur 2560 × 1600 à l'échelle 2.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet en 1360 × 768 et 2560 × 1600, comparé à des images ; sur l'hôte ; sous Miri, les jumeaux par morceau de monitor::view::tests (correspondance fonction → jumeau en tête du module) et monitor::tests::the_monitor_draws_whole_once_then_keeps_still_and_closes et monitor::tests::a_new_second_repaints_only_the_body tracent les mêmes vues"
)]
fn the_monitor_is_drawn_on_both_screens() {
    for (screen, scale, label) in [
        (Size::new(1360, 768), 1u8, "1360x768"),
        (Size::new(2560, 1600), 2u8, "2560x1600"),
    ] {
        for (theme, suffix) in [(Theme::Dark, "sombre"), (Theme::Light, "clair")] {
            let (mut session, mut bench) = desk(screen, scale, theme);
            session.run(&mut bench).unwrap();
            assert!(bench.display.data().iter().all(|p| *p != 0xFF00_FF00));
            // Le pointeur hors des graphes : les captures le montrent au repos.
            let desk = Size::new(
                screen.width / u32::from(scale),
                screen.height / u32::from(scale),
            );
            bench.point_at(Point::new(
                i32::try_from(desk.width).unwrap() - 4,
                i32::try_from(desk.height).unwrap() - 4,
            ));
            wait(&mut session, &mut bench, 4);
            let name = |what: &str| format!("moniteur_{label}_{what}_{suffix}");
            check(&name("ensemble"), &bench);
            bench.tap(RIGHT);
            session.run(&mut bench).unwrap();
            check(&name("cinq-minutes"), &bench);
            bench.tap(RIGHT);
            session.run(&mut bench).unwrap();
            check(&name("une-heure"), &bench);
            bench.tap(TAB);
            session.run(&mut bench).unwrap();
            check(&name("processus"), &bench);
            bench.tap(DOWN);
            bench.tap(DOWN);
            bench.tap(RIGHT);
            session.run(&mut bench).unwrap();
            check(&name("processus-memoire"), &bench);
            bench.tap(LEFT);
            bench.tap(HOME);
            bench.tap(DOWN);
            bench.tap(ENTER);
            session.run(&mut bench).unwrap();
            check(&name("detail"), &bench);
        }
    }
}

/// Mesure (à lancer à la main : `cargo test --release -p jaspe-bureau
/// --test moniteur -- --ignored --nocapture`) : temps d'une image du
/// moniteur, vue d'ensemble et processus, à chaque seconde simulée.
#[test]
#[ignore = "mesure, pas une vérification : à lancer à la main en release"]
fn render_time_of_one_frame() {
    use std::time::Instant;
    for (screen, scale) in [(Size::new(1360, 768), 1u8), (Size::new(2560, 1600), 2u8)] {
        let (mut session, mut bench) = desk(screen, scale, Theme::Dark);
        session.run(&mut bench).unwrap();
        for (what, tabs) in [("ensemble", 0), ("processus", 1)] {
            for _ in 0..tabs {
                bench.tap(TAB);
            }
            session.run(&mut bench).unwrap();
            let n = 60u32;
            let start = Instant::now();
            for _ in 0..n {
                bench.time.now += 1000;
                session.run(&mut bench).unwrap();
            }
            let per = start.elapsed() / n;
            println!(
                "moniteur {}x{} {what} : {per:?} par seconde simulée (image comprise)",
                screen.width, screen.height
            );
        }
    }
}
