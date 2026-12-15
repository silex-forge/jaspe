//! Le lien avec le programme qui parle à la console.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// Pseudo-terminal, vu de la console : des octets dans les deux sens,
/// sans jamais attendre.
pub trait Pty {
    /// Envoie `bytes` au programme (ce que l'utilisateur a saisi).
    /// `false` : le programme n'est plus là, rien n'est envoyé.
    fn write(&mut self, bytes: &[u8]) -> bool;

    /// Copie dans `out` ce que le programme a écrit et rend le nombre
    /// d'octets copiés ; `0` : rien pour l'instant.
    fn read(&mut self, out: &mut [u8]) -> usize;

    /// La console change de taille.
    fn resize(&mut self, _cols: u16, _rows: u16) {}
}

/// Faux pseudo-terminal en mémoire : garde ce que la console envoie, rend
/// ce que l'essai y dépose.
#[derive(Debug, Default)]
pub struct MemoryPty {
    /// Ce que le « programme » a écrit, pas encore lu.
    output: VecDeque<u8>,
    /// Ce que la console a envoyé.
    pub sent: Vec<u8>,
    /// Dernière taille annoncée.
    pub size: Option<(u16, u16)>,
    /// Le programme est parti : les écritures sont refusées.
    pub closed: bool,
}

impl MemoryPty {
    /// Le « programme » écrit `bytes`.
    pub fn put(&mut self, bytes: &[u8]) {
        self.output.extend(bytes);
    }
}

impl Pty for MemoryPty {
    fn write(&mut self, bytes: &[u8]) -> bool {
        if self.closed {
            return false;
        }
        self.sent.extend_from_slice(bytes);
        true
    }

    fn read(&mut self, out: &mut [u8]) -> usize {
        let mut n = 0usize;
        for slot in out.iter_mut() {
            let Some(byte) = self.output.pop_front() else {
                break;
            };
            *slot = byte;
            n = n.saturating_add(1);
        }
        n
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        self.size = Some((cols, rows));
    }
}
