//! Débit de l'analyseur et du terminal, ignoré par défaut. À lancer en
//! optimisé :
//! `cargo test --release -p jaspe-vt --test bench -- --ignored --nocapture`
//!
//! Chaque flux pèse 16 Mio ; le débit retenu est le meilleur de cinq
//! passes (Mo/s, 10⁶ octets par seconde).

use std::hint::black_box;
use std::time::Instant;

use jaspe_vt::Term;
use jaspe_vt::parser::{Params, Parser, Perform};

const SIZE: usize = 16 << 20;

/// Répète `unit` jusqu'à `SIZE` octets.
fn stream(unit: &[u8]) -> Vec<u8> {
    unit.iter().copied().cycle().take(SIZE).collect()
}

/// Texte ASCII d'un `cat` : lignes de 60 à 100 caractères.
fn ascii() -> Vec<u8> {
    let mut unit = Vec::new();
    for i in 0..64 {
        let len = 60 + (i * 7) % 40;
        unit.extend((0..len).map(|k| b"abcdefghijklmnopqrstuvwxyz ,.;0123456789"[(i + k) % 40]));
        unit.extend_from_slice(b"\r\n");
    }
    stream(&unit)
}

/// Français en UTF-8.
fn french() -> Vec<u8> {
    stream(
        "Le cœur de Silex bat déjà : où sont-ils, ces élèves zélés ? Ça va, l'été arrive.\r\n"
            .as_bytes(),
    )
}

/// Sortie colorée : `ls --color`, invite, barres de htop, couleurs 256 et
/// 24 bits, déplacements du curseur.
fn colored() -> Vec<u8> {
    stream(
        b"\x1b[01;34mdocuments\x1b[0m  \x1b[01;32mlancer.sh\x1b[0m  \x1b[38;5;208mnotes\x1b[0m\r\n\x1b[1;1H\x1b[K\x1b[36m 0\x1b[39m[\x1b[32m||||\x1b[31m||\x1b[90m    \x1b[39m 8.1%]\x1b[2;1H\x1b[30;46m  PID USER \x1b[K\x1b[m\x1b[38;2;255;128;0mvrai\x1b[48;2;0;64;255m fond \x1b[m\r\n",
    )
}

/// Débit en Mo/s de `f` sur `bytes`, meilleur de cinq passes.
fn throughput(bytes: &[u8], mut f: impl FnMut(&[u8])) -> f64 {
    let mut best = f64::INFINITY;
    for _ in 0..5 {
        let t = Instant::now();
        f(bytes);
        best = best.min(t.elapsed().as_secs_f64());
    }
    bytes.len() as f64 / best / 1e6
}

struct Noop(u64);

impl Perform for Noop {
    fn print(&mut self, c: char) {
        self.0 = self.0.wrapping_add(u64::from(c));
    }
    fn execute(&mut self, byte: u8) {
        self.0 = self.0.wrapping_add(u64::from(byte));
    }
    fn csi_dispatch(&mut self, params: &Params, _: &[u8], _: bool, action: char) {
        self.0 = self.0.wrapping_add(params.len() as u64 + u64::from(action));
    }
}

#[test]
#[ignore = "mesure, à lancer en --release"]
fn bench_parser_and_terminal() {
    for (name, bytes) in [
        ("ASCII", ascii()),
        ("français UTF-8", french()),
        ("couleurs", colored()),
    ] {
        let parser = throughput(&bytes, |b| {
            let mut p = Parser::new();
            let mut sink = Noop(0);
            // Par morceaux de 64 Kio, comme le terminal lit son programme.
            for chunk in b.chunks(64 << 10) {
                p.advance(&mut sink, chunk);
            }
            black_box(sink.0);
        });
        let term = throughput(&bytes, |b| {
            let mut t = Term::new(80, 24, 2000);
            for chunk in b.chunks(64 << 10) {
                t.input(chunk);
            }
            black_box(t.cursor());
        });
        println!("{name:<16} analyseur {parser:>8.1} Mo/s   terminal 80 × 24 {term:>7.1} Mo/s");
    }
}
