//! La copie du produit, sur l'hôte : où vont les pixels, et la faute qui lui
//! revient au lieu d'arrêter le processus. Un signal joue le noyau de Silex :
//! il fait reprendre le fil à l'entrée donnée, sur la pile donnée, `rdi`
//! l'adresse, `rsi` l'instruction, tous les autres registres brouillés.
#![allow(clippy::cast_possible_truncation)]

use std::cell::Cell;
use std::ffi::c_void;

use crate::copy::{Copier, Guarded};
use crate::shelf_tests::stack;
use crate::{Fault, Kernel, PAGE, SLOTS, Shelf};

#[repr(C)]
struct Action {
    handler: extern "C" fn(i32, *mut c_void, *mut u64),
    mask: [u64; 16],
    flags: i32,
    restorer: usize,
}

unsafe extern "C" {
    fn sigaction(signal: i32, new: *const Action, old: *mut c_void) -> i32;
    fn mmap(at: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn mprotect(at: *mut u8, len: usize, prot: i32) -> i32;
    fn _exit(code: i32) -> !;
}

std::thread_local! {
    static RELAY: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

/// Le processus est mort d'une faute que personne ne rattrape.
const UNCAUGHT: i32 = 77;
const SPAN: u64 = 4 * PAGE;

extern "C" fn kernel(_: i32, info: *mut c_void, context: *mut u64) {
    let (entry, stack) = RELAY.replace((0, 0));
    if entry == 0 {
        // SAFETY: ne revient pas.
        unsafe { _exit(UNCAUGHT) };
    }
    // SAFETY: `si_addr` de `siginfo_t`, donné par le système.
    let address = unsafe { info.cast::<u64>().add(2).read() };
    // Les registres de `ucontext_t` : r8 à r15, rdi, rsi, rbp, rbx, rdx, rax,
    // rcx, rsp, rip.
    // SAFETY: le contexte que le système donne au traitant.
    let registers = unsafe { core::slice::from_raw_parts_mut(context.add(5), 17) };
    let rip = registers[16];
    registers.fill(0xDEAD_BEEF_DEAD_BEEF);
    registers[8] = address;
    registers[9] = rip;
    registers[15] = stack - 8;
    registers[16] = entry;
}

struct Host;

/// Un noyau qui ne retire pas le relais.
struct Keeper;

// SAFETY: celle de `Host`, le relais restant posé.
unsafe impl Kernel for Keeper {
    fn bytes(&mut self, handle: u64) -> Option<u64> {
        Host.bytes(handle)
    }
    fn map(&mut self, handle: u64, va: u64, first: u64, count: u64) -> bool {
        Host.map(handle, va, first, count)
    }
    fn unmap(&mut self, va: u64, count: u64) -> Option<u64> {
        Host.unmap(va, count)
    }
    fn close(&mut self, _: u64) {}
    fn relay(&mut self, entry: u64, stack: u64) -> bool {
        entry != 0 && Host.relay(entry, stack)
    }
    fn most(&self) -> u64 {
        u64::MAX
    }
}

// SAFETY: la réserve de `shelf` est projetée en entier, et le signal ci-dessus
// tient la promesse du relais.
unsafe impl Kernel for Host {
    fn bytes(&mut self, _: u64) -> Option<u64> {
        Some(2 * PAGE)
    }
    fn map(&mut self, _: u64, _: u64, _: u64, _: u64) -> bool {
        true
    }
    fn unmap(&mut self, _: u64, count: u64) -> Option<u64> {
        Some(count)
    }
    fn close(&mut self, _: u64) {}
    fn relay(&mut self, entry: u64, stack: u64) -> bool {
        RELAY.set((entry, stack));
        true
    }
    fn most(&self) -> u64 {
        u64::MAX
    }
}

/// Une étagère qui tient deux pages pour la surface 1, et leur adresse.
fn shelf() -> (Shelf, *mut u8) {
    let action = Action {
        handler: kernel,
        mask: [0; 16],
        // SA_SIGINFO | SA_NODEFER.
        flags: 0x4000_0004,
        restorer: 0,
    };
    // SAFETY: une disposition de glibc, un traitant qui vit toujours.
    let set = unsafe { sigaction(11, &raw const action, core::ptr::null_mut()) };
    assert_eq!(set, 0);
    let len = SLOTS * SPAN as usize;
    // SAFETY: une projection neuve, privée et anonyme.
    let base = unsafe { mmap(core::ptr::null_mut(), len, 3, 0x22, -1, 0) };
    assert!(!base.is_null() && base.addr() != usize::MAX);
    // SAFETY: la projection ci-dessus, que rien d'autre ne désigne.
    let mut shelf = unsafe { Shelf::new(base.expose_provenance() as u64, SPAN, stack()) };
    assert_eq!(shelf.take(&mut Host, 1, 10, 2 * PAGE), Ok(()));
    (shelf, base)
}

#[test]
#[cfg_attr(
    miri,
    ignore = "assembleur, mmap et signal ; sur l'hôte ; sous Miri, shelf_tests.rs passe par le même chemin avec une copie en Rust"
)]
fn every_width_and_place_lands_exactly() {
    let source: Vec<u32> = (1..=64).collect();
    let (mut shelf, base) = shelf();
    for x in 0..5_usize {
        for width in 1..9 {
            for rows in 1..4 {
                // SAFETY: nos deux pages, sans référence.
                unsafe { base.write_bytes(0, 4096) };
                let pixels = &source[..width * rows];
                let at = 8 + x as u64 * 4;
                shelf.paint(&mut Host, 1, (at, 64), width, pixels).unwrap();
                let mut wanted = vec![0_u32; 1024];
                for (row, line) in pixels.chunks(width).enumerate() {
                    wanted[2 + x + row * 16..][..width].copy_from_slice(line);
                }
                // SAFETY: la première page, que rien n'écrit plus.
                let got = unsafe { core::slice::from_raw_parts(base.cast::<u32>(), 1024) };
                assert_eq!(got, wanted, "{x} {width} {rows}");
                assert_eq!(RELAY.get(), (0, 0));
            }
        }
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "assembleur, mmap et signal ; sur l'hôte ; sous Miri, shelf_tests.rs passe par le même chemin avec une copie en Rust"
)]
fn a_memory_taken_back_under_the_copy_is_a_refusal() {
    let (mut shelf, base) = shelf();
    // La seconde page est reprise.
    // SAFETY: la nôtre.
    assert_eq!(unsafe { mprotect(base.add(4096), 4096, 0) }, 0);
    let source = [0x5A5A_5A5A_u32; 2048];
    // Sur le premier pixel seul, au milieu des paires, sur le dernier seul.
    for (at, width) in [(PAGE, 8), (PAGE + 4, 7), (PAGE - 16, 9), (PAGE - 8, 3)] {
        let kept = (at, width, source.len());
        for _ in 0..3 {
            let painted = shelf.paint(&mut Host, 1, (at, PAGE), width, &source[..width]);
            assert_eq!(painted, Err(Fault::Reclaimed), "{at} {width}");
            assert_eq!(RELAY.get(), (0, 0), "le noyau l'a consommé");
        }
        assert_eq!(kept, (at, width, source.len()), "registres rendus");
    }
    // La page qui reste se peint toujours.
    let whole = shelf.paint(&mut Host, 1, (0, PAGE), 1024, &source[..1024]);
    assert_eq!(whole, Ok(()));
    // SAFETY: la première page, inscrite à l'instant.
    assert_eq!(unsafe { base.cast::<u32>().add(1023).read() }, 0x5A5A_5A5A);
}

/// Une faute ailleurs que dans la projection n'est pas une reprise : elle
/// n'est pas masquée, le processus en meurt.
#[test]
#[cfg_attr(
    miri,
    ignore = "assembleur, mmap et signal ; sur l'hôte ; sous Miri, shelf_tests.rs passe par le même chemin avec une copie en Rust"
)]
fn a_fault_elsewhere_still_kills() {
    const CHILD: &str = "JASPE_LENT_CHILD";
    let Ok(case) = std::env::var(CHILD) else {
        for case in ["copy", "elsewhere", "left"] {
            let own = std::env::current_exe().unwrap();
            let ended = std::process::Command::new(own)
                .args([
                    "--exact",
                    "fault_tests::a_fault_elsewhere_still_kills",
                    "--test-threads=1",
                ])
                .env(CHILD, case)
                .output()
                .unwrap();
            assert_eq!(ended.status.code(), Some(UNCAUGHT), "{case} : {ended:?}");
        }
        return;
    };
    let (mut shelf, base) = shelf();
    let missing = base.wrapping_add(3 * 4096);
    // SAFETY: la page de garde, à nous.
    assert_eq!(unsafe { mprotect(missing, 4096, 0) }, 0);
    if case == "left" {
        // Le relais d'une peinture finie, resté chez le noyau : il n'a plus rien
        // à rattraper, pas même la copie dans la projection.
        let painted = shelf.paint(&mut Keeper, 1, (0, 64), 1, &[1]);
        assert_eq!(painted, Err(Fault::Relay));
        assert_ne!(RELAY.get(), (0, 0));
        // SAFETY: la nôtre, interdite exprès : le processus doit en mourir.
        let done = unsafe {
            assert_eq!(mprotect(base, 4096, 0), 0);
            Guarded::copy(base.cast(), &[1], shelf.stack)
        };
        panic!("vraie faute masquée : {done:?}");
    }
    let from = base.addr() as u64;
    let stack = stack();
    stack.arm(from, from + 2 * PAGE);
    RELAY.set((Guarded::entry(), stack.top()));
    // Hors de la projection : par la copie elle-même, puis hors d'elle.
    // SAFETY: exprès : cette page est interdite, et le processus doit en
    // mourir ici.
    let done = unsafe {
        if case == "copy" {
            Guarded::copy(missing.cast(), &[1], stack)
        } else {
            missing.write_volatile(1);
            true
        }
    };
    panic!("vraie faute masquée : {done:?}");
}

/// Une rangée vide n'est ni lue ni écrite, où que tombe sa place.
#[test]
#[cfg_attr(
    miri,
    ignore = "assembleur, mmap et signal ; sur l'hôte ; sous Miri, shelf_tests.rs passe par le même chemin avec une copie en Rust"
)]
fn an_empty_row_touches_nothing() {
    let (_shelf, base) = shelf();
    let stack = stack();
    let from = base.addr() as u64;
    stack.arm(from, from + 2 * PAGE);
    for at in 0..4 {
        // Rattrapée, une faute rendrait un refus.
        RELAY.set((Guarded::entry(), stack.top()));
        // SAFETY: nos deux pages, sans référence, et le relais est posé.
        let done = unsafe { Guarded::copy(base.cast::<u32>().add(at), &[], stack) };
        assert!(done, "{at}");
        assert_ne!(RELAY.replace((0, 0)), (0, 0), "{at} : une faute");
    }
    // SAFETY: la première page, que rien n'écrit plus.
    let got = unsafe { core::slice::from_raw_parts(base.cast::<u32>(), 1024) };
    assert!(got.iter().all(|p| *p == 0));
}
