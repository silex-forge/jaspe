//! Fuzzing structuré de l'analyseur et du terminal : octets au hasard,
//! séquences réelles mutées, séquences hostiles fabriquées (nombres
//! géants, paramètres sans fin, chaînes OSC et DCS sans terminaison,
//! changements de taille entre deux morceaux). Aucune panique, la grille
//! garde sa taille, l'historique sa borne.
//!
//! `JASPE_SEED` rejoue une graine ; `JASPE_VT_FUZZ` multiplie le nombre
//! d'entrées (campagne longue : `JASPE_VT_FUZZ=1000 cargo test --release
//! -p jaspe-vt --test fuzz`).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "tirages bornés du générateur, convertis en index et en octets"
)]

use jaspe_testkit::Rng;
use jaspe_vt::Term;
use jaspe_vt::parser::{Params, Parser, Perform};

/// Facteur de la campagne longue.
fn factor() -> usize {
    std::env::var("JASPE_VT_FUZZ")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
}

fn iterations(base: usize) -> usize {
    if cfg!(miri) { 2 } else { base * factor() }
}

/// Graines : extraits de bash, vim, htop et des couleurs.
const SEEDS: &[&[u8]] = &[
    b"\x1b[?2004h\x1b]0;seb@silex: ~\x07\x1b[01;32mseb@silex\x1b[00m:\x1b[01;34m~\x1b[00m$ ",
    b"\x1b[?1049h\x1b[1;24r\x1b[?12h\x1b[?25l\x1b[24;1H\"x\" 3L\x1b[1;1H\x1b[94m~\x1b[m\x1b[?1049l",
    b"\x1b[?1000h\x1b[?1006h\x1b(B\x1b[0;1m[\x1b[32m||\x1b[30m\x1b[46m PID\x1b[K\x1b[2d\x1b[3X",
    b"\x1b[38;5;196m\x1b[48;2;1;2;3m\x1b[38:2::10:20:30m\xe6\xbc\xa2\xe5\xad\x97e\xcc\x81\x1b#8",
    b"\x1b]8;id=1;http://a/b\x1b\\lien\x1b]8;;\x1b\\\x1b]52;c;aGVsbG8=\x07\x1bP1$qm\x1b\\",
    b"\x1b[2;5r\x1b[5;1H\n\n\x1bM\x1b[4@\x1b[2P\x1b[L\x1b[M\x1b[S\x1b[T\x1b[6n\x1b[c\x1b[>c",
];

/// Les invariants après chaque morceau.
fn check(t: &Term, cols: usize, rows: usize, seed: u64) {
    assert_eq!(
        (t.grid().cols(), t.grid().rows()),
        (cols, rows),
        "graine {seed:#x}"
    );
    let c = t.cursor();
    assert!(
        c.col < cols && c.row < rows,
        "curseur hors grille, graine {seed:#x}"
    );
    assert!(t.scrollback().len() <= t.scrollback().max_lines());
    assert!(t.display_offset() <= t.scrollback().len());
    for line in t.grid().lines() {
        assert_eq!(line.len(), cols, "graine {seed:#x}");
    }
}

fn mutate(rng: &mut Rng, bytes: &mut Vec<u8>) {
    for _ in 0..rng.range_i32(1, 8) {
        let at = rng.below(bytes.len() as u64 + 1) as usize;
        match rng.below(5) {
            0 if at < bytes.len() => bytes[at] = rng.next_u32() as u8,
            1 => bytes.insert(
                at,
                [0x1b, b'[', b';', b':', 0x07, 0x9c, 0xff][rng.below(7) as usize],
            ),
            2 if at < bytes.len() => {
                bytes.remove(at);
            }
            3 => {
                let n: Vec<u8> = (0..rng.below(40))
                    .map(|_| b'0' + rng.below(10) as u8)
                    .collect();
                bytes.splice(at..at, n);
            }
            _ => {
                let len = bytes.len();
                if len > 0 {
                    let from = rng.below(len as u64) as usize;
                    let to = (from + rng.below(16) as usize).min(len);
                    let piece = bytes[from..to].to_vec();
                    bytes.splice(at..at, piece);
                }
            }
        }
    }
}

/// Fait passer `bytes` en morceaux de tailles au hasard, avec parfois un
/// changement de taille ou un défilement de la vue entre deux morceaux.
fn run(rng: &mut Rng, bytes: &[u8], seed: u64) {
    let mut cols = rng.range_i32(1, 90) as usize;
    let mut rows = rng.range_i32(1, 30) as usize;
    let mut t = Term::new(cols, rows, rng.below(200) as usize);
    let mut at = 0;
    while at < bytes.len() {
        let n = (rng.below(64) as usize + 1).min(bytes.len() - at);
        t.input(&bytes[at..at + n]);
        at += n;
        match rng.below(8) {
            0 => {
                cols = rng.range_i32(1, 90) as usize;
                rows = rng.range_i32(1, 30) as usize;
                t.resize(cols, rows);
            }
            1 => t.scroll_display(rng.range_i32(-50, 50) as isize),
            2 => {
                let _ = t.snapshot();
                let _ = t.drain_events();
                let _ = t.drain_responses();
            }
            _ => {}
        }
        check(&t, cols, rows, seed);
    }
}

#[test]
fn random_bytes_never_panic() {
    let mut rng = Rng::from_env(0x5eed_0001);
    let seed = rng.seed();
    for _ in 0..iterations(300) {
        let len = rng.below(2048) as usize;
        let bytes: Vec<u8> = (0..len)
            .map(|_| match rng.below(4) {
                // Beaucoup d'ESC et de chiffres : les séquences s'ouvrent.
                0 => 0x1b,
                1 => b"[]P;:?0123456789#(_^\x07\x18\\"[rng.below(21) as usize],
                _ => rng.next_u32() as u8,
            })
            .collect();
        run(&mut rng, &bytes, seed);
    }
}

#[test]
fn mutated_real_sequences_never_panic() {
    let mut rng = Rng::from_env(0x5eed_0002);
    let seed = rng.seed();
    for k in 0..iterations(600) {
        let mut bytes = SEEDS[k % SEEDS.len()].to_vec();
        mutate(&mut rng, &mut bytes);
        run(&mut rng, &bytes, seed);
    }
}

/// Les séquences hostiles ; sous Miri, des tailles réduites qui dépassent
/// encore chaque borne (32 paramètres, 4 096 octets d'OSC, nombres
/// au-delà de u16).
fn hostile() -> Vec<Vec<u8>> {
    let small = cfg!(miri);
    let huge = "9".repeat(if small { 40 } else { 4000 });
    let many = "1;".repeat(if small { 100 } else { 5000 });
    let subs = "1:".repeat(if small { 100 } else { 5000 });
    let osc = "a".repeat(if small { 4200 } else { 100_000 });
    let repeat = |n: usize| if small { n / 20 } else { n };
    vec![
        format!("\x1b[{huge};{huge}H\x1b[{huge}@\x1b[{huge}L\x1b[{huge}S\x1b[{huge}T").into_bytes(),
        format!("\x1b[{many}m\x1b[?{many}h\x1b[{subs}m").into_bytes(),
        format!("\x1b]2;{osc}\x07\x1b]8;;{osc}\x1b\\x\x1b]52;c;{osc}\x07").into_bytes(),
        format!("\x1bP{many}q{osc}\x1b\\\x1b_{osc}").into_bytes(),
        format!("\x1b[{huge}X\x1b[{huge}P\x1b[{huge}M\x1b[{huge}b\x1b[{huge}r").into_bytes(),
        "\u{301}\u{301}漢😀\u{200D}\u{FE0F}"
            .repeat(repeat(500))
            .into_bytes(),
        // Un lien différent par caractère : la table des liens se remplit.
        (0..repeat(3000))
            .flat_map(|i| format!("\x1b]8;;u{i}\x07x").into_bytes())
            .collect(),
        // Mille entrées et sorties de l'écran alternatif, avec des lignes.
        "\x1b[?1049hx\r\n\x1b[?1049l\x1b[?47h\x1b[?1047l"
            .repeat(repeat(1000))
            .into_bytes(),
    ]
}

/// Chaque séquence hostile, `iterations(3)` fois, pour celles dont le rang
/// a le reste `part` modulo deux : les deux essais couvrent ensemble toutes
/// les séquences, chacune assez courte pour tenir sous Miri.
fn run_hostile(seed_base: u64, part: usize) {
    let mut rng = Rng::from_env(seed_base);
    let seed = rng.seed();
    for (i, bytes) in hostile().iter().enumerate() {
        if i % 2 != part {
            continue;
        }
        for _ in 0..iterations(3) {
            run(&mut rng, bytes, seed);
        }
    }
}

#[test]
fn hostile_sequences_never_panic_even_ranks() {
    run_hostile(0x5eed_0003, 0);
}

#[test]
fn hostile_sequences_never_panic_odd_ranks() {
    run_hostile(0x5eed_0013, 1);
}

/// L'analyseur seul, sur des octets au hasard : chaque appel reçoit des
/// paramètres et des chaînes dans les bornes annoncées.
#[test]
fn parser_respects_its_bounds() {
    struct Bounds;
    impl Perform for Bounds {
        fn csi_dispatch(&mut self, params: &Params, inter: &[u8], _: bool, _: char) {
            assert!(params.len() <= jaspe_vt::parser::MAX_PARAMS);
            assert!(params.iter().map(<[u16]>::len).sum::<usize>() <= jaspe_vt::parser::MAX_PARAMS);
            assert!(inter.len() <= jaspe_vt::parser::MAX_INTERMEDIATES);
        }
        fn osc_dispatch(&mut self, params: &[&[u8]], _: bool) {
            assert!(params.len() <= jaspe_vt::parser::MAX_OSC_PARAMS);
            let total: usize = params.iter().map(|p| p.len()).sum();
            assert!(total <= jaspe_vt::parser::MAX_OSC_BYTES);
        }
    }
    let mut rng = Rng::from_env(0x5eed_0004);
    let mut parser = Parser::new();
    for _ in 0..iterations(200) {
        let bytes: Vec<u8> = (0..rng.below(4096))
            .map(|_| match rng.below(3) {
                0 => b"\x1b[]P;:0123456789\x07"[rng.below(17) as usize],
                _ => rng.next_u32() as u8,
            })
            .collect();
        parser.advance(&mut Bounds, &bytes);
    }
}
