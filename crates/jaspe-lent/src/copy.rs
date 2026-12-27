//! La copie gardée : une faute d'écriture **dans la projection** y revient par
//! un refus ; toute autre arrête le processus, comme sans elle.
//!
//! Rien d'ici ne sort de la crate : seul [`crate::Shelf`] copie, une fois la
//! place jugée. **Pourquoi de l'assembleur** : pas pour aller vite. Le noyau
//! fait reprendre le fil au relais, qui doit savoir à quelle instruction la
//! copie s'est arrêtée et quels registres rendre ; Rust ne le dit d'aucune
//! boucle.

use core::sync::atomic::{Ordering, compiler_fence};

/// La pile du relais de faute. La copie y range la sienne, au mot où le noyau
/// fait commencer le relais (huit octets sous un multiple de seize) ;
/// au-dessus, la première adresse de la projection qu'on peint, et celle qui la
/// suit : les mêmes, donc rien à rattraper, hors d'une peinture.
///
/// Elle vit autant que le processus : un relais que le noyau n'aurait pas
/// retiré désigne toujours une pile, et n'y trouve rien à rattraper.
#[derive(Debug)]
#[repr(C, align(16))]
pub struct Stack([u64; 4]);

impl Default for Stack {
    fn default() -> Self {
        Self::new()
    }
}

impl Stack {
    /// Une pile au repos.
    #[must_use]
    pub const fn new() -> Self {
        Self([0; 4])
    }

    /// On va peindre de l'adresse `from` à `until`, exclue.
    pub(crate) fn arm(&mut self, from: u64, until: u64) {
        self.0 = [0, 0, from, until];
        compiler_fence(Ordering::SeqCst);
    }

    /// Plus aucune faute n'est à rattraper.
    pub(crate) fn rest(&mut self) {
        self.arm(0, 0);
    }

    /// Le haut de la pile à donner au noyau.
    pub(crate) fn top(&mut self) -> u64 {
        (&raw mut self.0)
            .cast::<u64>()
            .wrapping_add(2)
            .expose_provenance() as u64
    }

    fn slot(&mut self) -> *mut u64 {
        (&raw mut self.0).cast::<u64>().wrapping_add(1)
    }
}

/// Une façon de copier une rangée. [`Guarded`] est la seule du produit ; Miri,
/// qui n'exécute pas d'assembleur, en essaie une autre.
///
/// # Safety
///
/// [`Copier::copy`] n'écrit que les `row.len()` pixels à `to` ; aucun si la
/// rangée est vide.
pub(crate) unsafe trait Copier {
    /// L'entrée du relais.
    fn entry() -> u64;
    /// Copie `row` à `to` ; faux si une faute l'a arrêtée.
    ///
    /// # Safety
    ///
    /// `to` est multiple de quatre et désigne `row.len()` pixels d'une
    /// projection inscriptible, qu'aucune référence ne couvre, dont `stack`
    /// porte les bornes ; le relais est posé pour `stack`.
    unsafe fn copy(to: *mut u32, row: &[u32], stack: &mut Stack) -> bool;
    /// Tout ce qui est écrit avant est visible de la carte.
    fn fence();
}

/// La copie du produit, en assembleur : elle seule sait où une faute l'arrête.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Guarded;

core::arch::global_asm!(
    ".pushsection .text.jaspe_lent, \"ax\", @progbits",
    ".p2align 4",
    ".hidden jaspe_lent_row",
    ".globl jaspe_lent_row",
    "jaspe_lent_row:",
    "push rbx",
    "push rbp",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov [rcx], rsp",
    "test rdx, rdx",
    "jz 4f",
    // Un pixel seul jusqu'à huit octets, puis deux à la fois.
    "test dil, 4",
    "jz 2f",
    "mov eax, [rsi]",
    "movnti [rdi], eax",
    "add rsi, 4",
    "add rdi, 4",
    "dec rdx",
    "2:",
    "sub rdx, 2",
    "jb 3f",
    "mov rax, [rsi]",
    "movnti [rdi], rax",
    "add rsi, 8",
    "add rdi, 8",
    "jmp 2b",
    "3:",
    "add rdx, 2",
    "jz 4f",
    "mov eax, [rsi]",
    "movnti [rdi], eax",
    "4:",
    "xor eax, eax",
    "jaspe_lent_end:",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop rbp",
    "pop rbx",
    "ret",
    ".p2align 4",
    ".hidden jaspe_lent_relay",
    ".globl jaspe_lent_relay",
    "jaspe_lent_relay:",
    // `rdi` : l'adresse fautive ; `rsi` : l'instruction ; `[rsp]` : la pile de
    // la copie, puis les bornes de la projection.
    "lea rax, [rip + jaspe_lent_row]",
    "cmp rsi, rax",
    "jb 5f",
    "lea rax, [rip + jaspe_lent_end]",
    "cmp rsi, rax",
    "jae 5f",
    "cmp rdi, [rsp + 8]",
    "jb 5f",
    "cmp rdi, [rsp + 16]",
    "jae 5f",
    "mov rsp, [rsp]",
    "cld",
    "mov eax, 1",
    "jmp jaspe_lent_end",
    "5:",
    // Pas la nôtre : y retoucher, relais retiré. Absente, la faute revient à
    // cette adresse, et le noyau la dit ; lisible, on s'arrête ici.
    "mov al, [rdi]",
    "ud2",
    ".popsection",
);

unsafe extern "sysv64" {
    fn jaspe_lent_row(to: *mut u32, from: *const u32, count: usize, slot: *mut u64) -> u32;
    fn jaspe_lent_relay();
}

// SAFETY: l'assembleur ci-dessus écrit `count` pixels à partir de `to`, un ou
// deux à la fois, et rien au-delà.
unsafe impl Copier for Guarded {
    fn entry() -> u64 {
        (jaspe_lent_relay as *const ()).expose_provenance() as u64
    }

    unsafe fn copy(to: *mut u32, row: &[u32], stack: &mut Stack) -> bool {
        // SAFETY: tenu par l'appelant ; les registres que garde l'appelé sont
        // rendus par les deux chemins, et `slot` est dans `stack`.
        unsafe { jaspe_lent_row(to, row.as_ptr(), row.len(), stack.slot()) == 0 }
    }

    fn fence() {
        // SAFETY: `mfence` n'a pas d'opérande.
        unsafe { core::arch::asm!("mfence", options(nostack, preserves_flags)) };
    }
}
