//! Le programme derrière un Terminal : le trait [`TermSession`] et deux
//! sessions sans processus — l'écho, pour les essais, et le journal du
//! système, en lecture seule.
//!
//! Silex n'a pas encore de pty ni d'interpréteur de commandes : la
//! plateforme branchera un vrai programme derrière ce trait
//! ([`crate::Services::terminal`]).

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;

/// Taille de la grille, en cellules (ce qu'un pty appelle `winsize`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GridSize {
    /// Colonnes.
    pub cols: u16,
    /// Lignes.
    pub rows: u16,
}

/// Un programme vu du terminal : des octets qui en sortent (ce qu'il
/// écrit, séquences VT comprises), des octets qui y entrent (ce que
/// l'utilisateur tape, les réponses du terminal), une taille, une fin.
pub trait TermSession {
    /// Range au début de `out` ce que le programme a écrit depuis le dernier
    /// appel, et rend le nombre d'octets rangés ; ce qui ne tient pas attend
    /// l'appel suivant. N'attend jamais. `out` est la place du terminal : une
    /// session n'en demande pas d'autre au tas pour lui.
    fn read(&mut self, out: &mut [u8]) -> usize;
    /// Donne au programme ce que l'utilisateur tape (ou ce que le terminal
    /// répond à une requête).
    fn write(&mut self, bytes: &[u8]);
    /// La grille change de taille (le terminal l'appelle aussi à
    /// l'ouverture).
    fn resize(&mut self, size: GridSize);
    /// Le programme a fini : plus rien à lire, rien à lui écrire.
    fn ended(&self) -> bool;
    /// Ce que la fenêtre montre peut-il venir du volume des fichiers ? Si
    /// oui, écran et historique sont effacés de la mémoire quand il se
    /// verrouille ([`jaspe_desktop::Client::volume_locked`]). Par défaut :
    /// oui, un shell lit les fichiers.
    fn shows_volume(&self) -> bool {
        true
    }
}

/// La place d'un programme fermé : rien à lire, rien n'est gardé de ce qui
/// lui est écrit.
pub(crate) struct Closed;

impl TermSession for Closed {
    fn read(&mut self, _: &mut [u8]) -> usize {
        0
    }
    fn write(&mut self, _: &[u8]) {}
    fn resize(&mut self, _: GridSize) {}
    fn ended(&self) -> bool {
        false
    }
}

/// Octets en attente d'une session d'écho, au plus : au-delà, ce qui est
/// tapé est perdu (personne ne lit).
const ECHO_PENDING: usize = 64 << 10;
/// Octets d'une ligne d'écho, au plus.
const ECHO_LINE: usize = 4096;

const ECHO_BANNER: &[u8] =
    "Session d'écho : aucun programme, ce que vous tapez revient.\r\nCtrl+D sur une ligne vide la termine.\r\n"
        .as_bytes();
const ECHO_PROMPT: &[u8] = b"> ";

/// Où en est la lecture d'une séquence d'échappement tapée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Escape {
    None,
    /// ESC vient d'arriver.
    Start,
    /// Dans `ESC [` ou `ESC O` : jusqu'à l'octet final.
    Sequence,
}

/// Session d'écho, pour les essais : une petite discipline de ligne,
/// comme un tty en mode canonique. Les caractères reviennent, Entrée passe
/// à la ligne, Retour arrière efface, Ctrl+C abandonne la ligne, Ctrl+D
/// sur une ligne vide termine ; les séquences des touches spéciales
/// (flèches…) sont ignorées.
pub struct EchoSession {
    pending: VecDeque<u8>,
    line: Vec<u8>,
    escape: Escape,
    size: GridSize,
    ended: bool,
}

impl Default for EchoSession {
    fn default() -> Self {
        Self::new()
    }
}

impl EchoSession {
    /// Session neuve : la bannière et l'invite attendent d'être lues.
    pub fn new() -> Self {
        let mut pending = VecDeque::new();
        pending.extend(ECHO_BANNER);
        pending.extend(ECHO_PROMPT);
        Self {
            pending,
            line: Vec::new(),
            escape: Escape::None,
            size: GridSize::default(),
            ended: false,
        }
    }

    /// Dernière taille reçue.
    pub fn size(&self) -> GridSize {
        self.size
    }

    fn say(&mut self, bytes: &[u8]) {
        let room = ECHO_PENDING.saturating_sub(self.pending.len());
        self.pending
            .extend(bytes.get(..room.min(bytes.len())).unwrap_or(&[]));
    }

    fn byte(&mut self, byte: u8) {
        match self.escape {
            Escape::Start => {
                self.escape = if matches!(byte, b'[' | b'O') {
                    Escape::Sequence
                } else {
                    Escape::None
                };
                return;
            }
            Escape::Sequence => {
                if (0x40..=0x7E).contains(&byte) {
                    self.escape = Escape::None;
                }
                return;
            }
            Escape::None => {}
        }
        match byte {
            0x1B => self.escape = Escape::Start,
            b'\r' | b'\n' => {
                self.line.clear();
                self.say(b"\r\n");
                self.say(ECHO_PROMPT);
            }
            0x7F | 0x08 => {
                // Le dernier caractère entier, pas le dernier octet.
                while let Some(b) = self.line.pop() {
                    if b & 0xC0 != 0x80 {
                        self.say(b"\x08 \x08");
                        break;
                    }
                }
            }
            0x03 => {
                self.line.clear();
                self.say(b"^C\r\n");
                self.say(ECHO_PROMPT);
            }
            0x04 if self.line.is_empty() => {
                self.say(b"\r\n");
                self.ended = true;
            }
            0x00..=0x1F => {}
            _ if self.line.len() < ECHO_LINE => {
                self.line.push(byte);
                self.say(&[byte]);
            }
            _ => {}
        }
    }
}

impl TermSession for EchoSession {
    fn read(&mut self, out: &mut [u8]) -> usize {
        let n = out.len().min(self.pending.len());
        for (to, b) in out.iter_mut().zip(self.pending.drain(..n)) {
            *to = b;
        }
        n
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if self.ended {
                return;
            }
            self.byte(b);
        }
    }

    fn resize(&mut self, size: GridSize) {
        self.size = size;
    }

    fn ended(&self) -> bool {
        self.ended && self.pending.is_empty()
    }
}

/// Le journal du système, tel que la plateforme le donne : du texte, ligne
/// par ligne.
pub trait Journal {
    /// Pose au début de `out` ce qui s'est écrit au journal depuis le dernier
    /// appel, et rend le nombre d'octets posés ; n'attend jamais. `out` est à
    /// la fenêtre : le journal ne lui fait rien allouer.
    fn read(&mut self, out: &mut [u8]) -> usize;
}

/// Octets gardés par un [`MemoryJournal`] : au-delà, les plus anciens
/// partent.
pub const MEMORY_JOURNAL_BYTES: usize = 64 << 10;

/// Journal en mémoire, partagé : qui le tient y écrit
/// ([`MemoryJournal::push_line`]), chaque session du journal en lit la
/// suite.
#[derive(Clone, Default)]
pub struct MemoryJournal {
    bytes: Rc<RefCell<VecDeque<u8>>>,
}

impl MemoryJournal {
    /// Journal vide.
    pub fn new() -> Self {
        Self::default()
    }

    /// Ajoute une ligne (le saut de ligne est ajouté).
    pub fn push_line(&self, line: &str) {
        let Ok(mut bytes) = self.bytes.try_borrow_mut() else {
            return;
        };
        bytes.extend(line.as_bytes());
        bytes.push_back(b'\n');
        let over = bytes.len().saturating_sub(MEMORY_JOURNAL_BYTES);
        bytes.drain(..over);
    }
}

impl Journal for MemoryJournal {
    fn read(&mut self, out: &mut [u8]) -> usize {
        let Ok(mut bytes) = self.bytes.try_borrow_mut() else {
            return 0;
        };
        let n = out.len().min(bytes.len());
        for (to, b) in out.iter_mut().zip(bytes.drain(..n)) {
            *to = b;
        }
        n
    }
}

/// Bannière du journal ; le curseur est caché : rien ne s'y tape.
const JOURNAL_BANNER: &[u8] =
    "\x1b[?25lJournal du système. Le shell n'est pas encore là : rien ne se saisit.\r\n\r\n"
        .as_bytes();

/// Une tranche qui se remplit depuis le début, sans jamais déborder.
struct Filled<'a> {
    out: &'a mut [u8],
    len: usize,
}

impl Filled<'_> {
    fn room(&self) -> usize {
        self.out.len().saturating_sub(self.len)
    }

    fn put(&mut self, bytes: &[u8]) {
        let end = self.len.saturating_add(bytes.len());
        if let Some(to) = self.out.get_mut(self.len..end) {
            to.copy_from_slice(bytes);
            self.len = end;
        }
    }
}

/// Session du journal du système : son texte défile, rien de ce qui est
/// tapé n'est lu. Le texte est assaini : ses contrôles et ses séquences
/// d'échappement (un service pourrait en écrire) deviennent visibles au
/// lieu d'agir sur le terminal ; chaque fin de ligne devient CR LF.
pub struct JournalSession {
    journal: Box<dyn Journal>,
    /// Octets de la bannière déjà rendus.
    banner: usize,
}

impl JournalSession {
    /// Session qui lit `journal`.
    pub fn new(journal: Box<dyn Journal>) -> Self {
        Self { journal, banner: 0 }
    }
}

impl TermSession for JournalSession {
    fn read(&mut self, out: &mut [u8]) -> usize {
        let mut out = Filled { out, len: 0 };
        let rest = JOURNAL_BANNER.get(self.banner..).unwrap_or(&[]);
        let n = out.room().min(rest.len());
        out.put(rest.get(..n).unwrap_or(&[]));
        self.banner = self.banner.saturating_add(n);
        // Chaque octet lu en donne deux au plus.
        let mut piece = [0; 512];
        loop {
            let room = piece.len().min(out.room() / 2);
            let piece = piece.get_mut(..room).unwrap_or_default();
            // Un journal qui en annonce plus que la place n'est pas cru.
            let n = self.journal.read(piece).min(room);
            if n == 0 {
                break;
            }
            for &b in piece.iter().take(n) {
                match b {
                    b'\n' => out.put(b"\r\n"),
                    b'\t' => out.put(b"\t"),
                    // Contrôles C0 et DEL : montrés, jamais exécutés.
                    0x00..=0x1F => out.put(&[b'^', b.wrapping_add(0x40)]),
                    0x7F => out.put(b"^?"),
                    _ => out.put(&[b]),
                }
            }
        }
        out.len
    }

    fn write(&mut self, _bytes: &[u8]) {}

    fn resize(&mut self, _size: GridSize) {}

    fn ended(&self) -> bool {
        false
    }

    /// Le journal n'est pas sur le volume : il reste lisible verrouillé.
    fn shows_volume(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::string::String;

    fn drain(s: &mut dyn TermSession) -> String {
        let mut out = std::vec![0; 1 << 20];
        let n = s.read(&mut out);
        out.truncate(n);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn echo_greets_then_echoes_a_line() {
        let mut s = EchoSession::new();
        let hello = drain(&mut s);
        assert!(hello.starts_with("Session d'écho"));
        assert!(hello.ends_with("> "));
        s.write("été\r".as_bytes());
        assert_eq!(drain(&mut s), "été\r\n> ");
        assert!(!s.ended());
    }

    #[test]
    fn echo_erases_whole_characters_and_ignores_key_sequences() {
        let mut s = EchoSession::new();
        drain(&mut s);
        s.write("aé".as_bytes());
        s.write(b"\x7f");
        s.write(b"\x1b[A\x1bOB\x1b[1;5C\x1b[3~");
        s.write(b"\x7f\x7f");
        assert_eq!(drain(&mut s), "aé\x08 \x08\x08 \x08");
        s.write(b"x\x03");
        assert_eq!(drain(&mut s), "x^C\r\n> ");
    }

    #[test]
    fn echo_ends_on_ctrl_d_at_an_empty_line() {
        let mut s = EchoSession::new();
        drain(&mut s);
        s.write(b"a\x04");
        assert!(!s.ended(), "Ctrl+D sur une ligne non vide ne fait rien");
        s.write(b"\r\x04");
        assert!(!s.ended(), "il reste à lire");
        drain(&mut s);
        assert!(s.ended());
        s.write(b"apres");
        assert_eq!(drain(&mut s), "");
    }

    #[test]
    fn echo_keeps_the_size_and_bounds_what_waits() {
        let mut s = EchoSession::new();
        s.resize(GridSize { cols: 80, rows: 24 });
        assert_eq!(s.size(), GridSize { cols: 80, rows: 24 });
        // 17 lignes de 4 097 octets : un peu plus que ECHO_PENDING (64 Kio).
        for _ in 0..17 {
            s.write(&[b'x'; 4096]);
            s.write(b"\r");
        }
        assert_eq!(drain(&mut s).len(), ECHO_PENDING, "plein, et pas plus");
        // Ce qui ne tient pas attend.
        s.write(b"abc");
        let mut out = [0; 2];
        assert_eq!((s.read(&mut out), &out), (2, b"ab"));
        assert_eq!((s.read(&mut out), out[0]), (1, b'c'));
    }

    #[test]
    fn journal_scrolls_sanitized_lines() {
        let journal = MemoryJournal::new();
        let mut s = JournalSession::new(Box::new(journal.clone()));
        journal.push_line("basalte : démarré");
        journal.push_line("pirate \x1b]0;titre\x07 \x1b[2J fin\x7f");
        let text = drain(&mut s);
        assert!(text.starts_with("\x1b[?25lJournal du système"));
        assert!(text.contains("Le shell n'est pas encore là"));
        assert!(text.ends_with("basalte : démarré\r\npirate ^[]0;titre^G ^[[2J fin^?\r\n"));
        s.write(b"ignored");
        assert_eq!(drain(&mut s), "");
        journal.push_line("suite");
        assert_eq!(drain(&mut s), "suite\r\n");
        assert!(!s.ended());
    }

    #[test]
    fn journal_respects_max_and_its_own_bound() {
        let journal = MemoryJournal::new();
        for _ in 0..1000 {
            journal.push_line(&"x".repeat(200));
        }
        let mut s = JournalSession::new(Box::new(journal.clone()));
        assert_eq!(s.read(&mut [0; 10]), 10);
        let mut total = 0;
        loop {
            let n = s.read(&mut [0; 4096]);
            assert!(n <= 4096);
            if n == 0 {
                break;
            }
            total += n;
        }
        assert!(total <= 2 * MEMORY_JOURNAL_BYTES);
    }
}
