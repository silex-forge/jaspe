//! Ce que les touches envoient au programme, comme xterm : caractères en
//! UTF-8, contrôles (Ctrl+lettre), Alt en préfixe ESC, flèches et touches
//! d'édition en séquences CSI ou SS3 (mode « touches curseur
//! application »), modificateurs en paramètre (`CSI 1 ; m A`). Et ce que
//! rapporte la souris quand le programme la suit (encodages X10 et SGR).

use alloc::vec::Vec;

use jaspe_ui::{Key, Mods};
use jaspe_vt::MouseMode;

/// Paramètre xterm des modificateurs : 1 + Maj + 2 × Alt + 4 × Ctrl.
fn modifier(mods: Mods) -> u8 {
    let mut m = 1u8;
    for (held, weight) in [(mods.shift, 1), (mods.alt, 2), (mods.ctrl, 4)] {
        if held {
            m = m.saturating_add(weight);
        }
    }
    m
}

/// Octet de contrôle de Ctrl+`c`, comme xterm (Ctrl+A = 1, Ctrl+[ = ESC,
/// Ctrl+? = DEL…).
fn control(c: char) -> Option<u8> {
    let c = c.to_ascii_lowercase();
    Some(match c {
        // `a` (0x61) donne 1.
        'a'..='z' => u8::try_from(c).ok()?.wrapping_sub(0x60),
        '@' | ' ' | '2' => 0,
        '[' | '3' => 0x1B,
        '\\' | '4' => 0x1C,
        ']' | '5' => 0x1D,
        '^' | '6' => 0x1E,
        '_' | '-' | '7' => 0x1F,
        '?' | '8' => 0x7F,
        _ => return None,
    })
}

/// Pousse `CSI 1 ; m <fin>` si des modificateurs sont tenus, sinon
/// `CSI <fin>` ou, en mode application, `SS3 <fin>`.
fn cursor_key(out: &mut Vec<u8>, last: u8, mods: Mods, app: bool) {
    let m = modifier(mods);
    if m > 1 {
        out.extend_from_slice(b"\x1b[1;");
        push_number(out, u32::from(m));
        out.push(last);
    } else if app {
        out.extend_from_slice(&[0x1B, b'O', last]);
    } else {
        out.extend_from_slice(&[0x1B, b'[', last]);
    }
}

/// Pousse `CSI n ~` ou `CSI n ; m ~`.
fn tilde_key(out: &mut Vec<u8>, n: u8, mods: Mods) {
    out.extend_from_slice(b"\x1b[");
    push_number(out, u32::from(n));
    let m = modifier(mods);
    if m > 1 {
        out.push(b';');
        push_number(out, u32::from(m));
    }
    out.push(b'~');
}

fn push_number(out: &mut Vec<u8>, n: u32) {
    let mut digits = [0u8; 10];
    let mut len = 0;
    let mut n = n;
    loop {
        if let Some(d) = digits.get_mut(len) {
            // Un chiffre : n % 10 < 10.
            *d = b'0'.saturating_add(u8::try_from(n % 10).unwrap_or(0));
        }
        len = len.saturating_add(1);
        n /= 10;
        if n == 0 {
            break;
        }
    }
    out.extend(digits.get(..len).unwrap_or(&[]).iter().rev());
}

/// Octets qu'envoie la touche `key` avec `mods`, `app` si le programme a
/// demandé les touches curseur en mode application (DECCKM). Rien pour une
/// touche de caractère sans Ctrl ni Alt : son texte arrive à part
/// ([`text`]).
pub fn key(out: &mut Vec<u8>, key: Key, mods: Mods, app: bool) {
    match key {
        Key::Char(c) if mods.ctrl => {
            if let Some(b) = control(c) {
                if mods.alt {
                    out.push(0x1B);
                }
                out.push(b);
            }
        }
        Key::Char(c) if mods.alt => {
            out.push(0x1B);
            let c = if mods.shift {
                c.to_ascii_uppercase()
            } else {
                c
            };
            let mut buf = [0; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
        Key::Char(_) => {}
        Key::Space if mods.ctrl => out.push(0),
        Key::Space if mods.alt => out.extend_from_slice(b"\x1b "),
        Key::Space => {}
        Key::Enter => {
            if mods.alt {
                out.push(0x1B);
            }
            out.push(b'\r');
        }
        Key::Tab if mods.shift => out.extend_from_slice(b"\x1b[Z"),
        Key::Tab => out.push(b'\t'),
        Key::Escape => out.push(0x1B),
        Key::Backspace => {
            if mods.alt {
                out.push(0x1B);
            }
            out.push(if mods.ctrl { 0x08 } else { 0x7F });
        }
        Key::Up => cursor_key(out, b'A', mods, app),
        Key::Down => cursor_key(out, b'B', mods, app),
        Key::Right => cursor_key(out, b'C', mods, app),
        Key::Left => cursor_key(out, b'D', mods, app),
        Key::Home => cursor_key(out, b'H', mods, app),
        Key::End => cursor_key(out, b'F', mods, app),
        Key::PageUp => tilde_key(out, 5, mods),
        Key::PageDown => tilde_key(out, 6, mods),
        Key::Delete => tilde_key(out, 3, mods),
        Key::F2 => {
            let m = modifier(mods);
            if m > 1 {
                out.extend_from_slice(b"\x1b[1;");
                push_number(out, u32::from(m));
                out.push(b'Q');
            } else {
                out.extend_from_slice(b"\x1bOQ");
            }
        }
    }
}

/// Octets d'un caractère tapé (après composition : accents des touches
/// mortes, AltGr).
pub fn text(out: &mut Vec<u8>, c: char) {
    let mut buf = [0; 4];
    out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
}

/// Octets d'un collage : sauts de ligne en CR (comme une frappe), et, si
/// le programme a demandé le collage encadré, entre `CSI 200 ~` et
/// `CSI 201 ~`, sans aucun ESC (un texte collé ne doit pas pouvoir
/// fermer le cadre lui-même).
pub fn paste(out: &mut Vec<u8>, text: &[u8], bracketed: bool) {
    if bracketed {
        out.extend_from_slice(b"\x1b[200~");
    }
    let mut last = 0;
    for &b in text {
        match b {
            b'\n' if last == b'\r' => {}
            b'\n' => out.push(b'\r'),
            0x1B if bracketed => {}
            _ => out.push(b),
        }
        last = b;
    }
    if bracketed {
        out.extend_from_slice(b"\x1b[201~");
    }
}

/// Bouton de la souris dans un rapport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    /// Gauche.
    Left,
    /// Milieu.
    Middle,
    /// Droit.
    Right,
    /// Molette vers le haut.
    WheelUp,
    /// Molette vers le bas.
    WheelDown,
}

/// Ce que fait la souris.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    /// Bouton enfoncé (ou cran de molette).
    Press,
    /// Bouton relâché.
    Release,
    /// Le pointeur bouge, bouton tenu (`Some`) ou non.
    Move(Option<MouseButton>),
}

/// Rapport de souris pour le programme, selon le suivi qu'il a demandé
/// (`mode`) et son encodage (`sgr` : `CSI < b ; x ; y M/m`, sinon X10 :
/// `CSI M` et trois octets, colonnes et lignes jusqu'à 223), sur la
/// cellule `(colonne, ligne)` comptée depuis 0. Rien si le mode n'en veut
/// pas.
pub fn mouse(
    out: &mut Vec<u8>,
    mode: MouseMode,
    sgr: bool,
    action: MouseAction,
    button: MouseButton,
    mods: Mods,
    (col, row): (usize, usize),
) {
    let wanted = match (mode, action) {
        (MouseMode::None, _) => false,
        (MouseMode::X10, MouseAction::Press) => true,
        (MouseMode::X10, _) => false,
        (_, MouseAction::Press | MouseAction::Release) => true,
        (MouseMode::ButtonEvent, MouseAction::Move(held)) => held.is_some(),
        (MouseMode::AnyEvent, MouseAction::Move(_)) => true,
        (MouseMode::Normal, MouseAction::Move(_)) => false,
    };
    if !wanted {
        return;
    }
    let pressed = match action {
        MouseAction::Move(held) => held.unwrap_or(button),
        _ => button,
    };
    let mut code: u32 = match pressed {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::WheelUp => 64,
        MouseButton::WheelDown => 65,
    };
    if let MouseAction::Move(held) = action {
        code = code.saturating_add(32);
        if held.is_none() {
            code = 35;
        }
    }
    if mode != MouseMode::X10 {
        for (held, weight) in [(mods.shift, 4), (mods.alt, 8), (mods.ctrl, 16)] {
            if held {
                code = code.saturating_add(weight);
            }
        }
    }
    let x = u32::try_from(col).unwrap_or(u32::MAX).saturating_add(1);
    let y = u32::try_from(row).unwrap_or(u32::MAX).saturating_add(1);
    if sgr {
        out.extend_from_slice(b"\x1b[<");
        push_number(out, code);
        out.push(b';');
        push_number(out, x);
        out.push(b';');
        push_number(out, y);
        out.push(if action == MouseAction::Release {
            b'm'
        } else {
            b'M'
        });
    } else {
        // X10 : relâchement sans bouton (3), positions au-delà de 223
        // perdues (un octet chacune).
        let code = if action == MouseAction::Release {
            3
        } else {
            code
        };
        let (Ok(b), Ok(x), Ok(y)) = (
            u8::try_from(code.saturating_add(32)),
            u8::try_from(x.saturating_add(32)),
            u8::try_from(y.saturating_add(32)),
        ) else {
            return;
        };
        out.extend_from_slice(&[0x1B, b'[', b'M', b, x, y]);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec;

    const NONE: Mods = Mods::NONE;
    const CTRL: Mods = Mods {
        ctrl: true,
        ..Mods::NONE
    };
    const ALT: Mods = Mods {
        alt: true,
        ..Mods::NONE
    };
    const SHIFT: Mods = Mods {
        shift: true,
        ..Mods::NONE
    };

    fn k(key_: Key, mods: Mods, app: bool) -> Vec<u8> {
        let mut out = Vec::new();
        key(&mut out, key_, mods, app);
        out
    }

    #[test]
    fn control_keys() {
        assert_eq!(k(Key::Char('c'), CTRL, false), [3]);
        assert_eq!(k(Key::Char('a'), CTRL, false), [1]);
        assert_eq!(k(Key::Char('z'), CTRL, false), [26]);
        assert_eq!(k(Key::Char('D'), CTRL, false), [4]);
        assert_eq!(k(Key::Char('['), CTRL, false), [0x1B]);
        assert_eq!(k(Key::Space, CTRL, false), [0]);
        assert_eq!(k(Key::Char('é'), CTRL, false), b"");
    }

    #[test]
    fn plain_characters_come_as_text_only() {
        assert_eq!(k(Key::Char('a'), NONE, false), b"");
        assert_eq!(k(Key::Char('a'), SHIFT, false), b"");
        assert_eq!(k(Key::Space, NONE, false), b"");
        let mut out = Vec::new();
        text(&mut out, 'é');
        text(&mut out, '€');
        assert_eq!(out, "é€".as_bytes());
    }

    #[test]
    fn alt_prefixes_escape() {
        assert_eq!(k(Key::Char('b'), ALT, false), b"\x1bb");
        assert_eq!(
            k(Key::Char('b'), Mods { shift: true, ..ALT }, false),
            b"\x1bB"
        );
        assert_eq!(k(Key::Backspace, ALT, false), b"\x1b\x7f");
        assert_eq!(
            k(Key::Char('x'), Mods { alt: true, ..CTRL }, false),
            b"\x1b\x18"
        );
    }

    #[test]
    fn editing_keys() {
        assert_eq!(k(Key::Enter, NONE, false), b"\r");
        assert_eq!(k(Key::Tab, NONE, false), b"\t");
        assert_eq!(k(Key::Tab, SHIFT, false), b"\x1b[Z");
        assert_eq!(k(Key::Escape, NONE, false), b"\x1b");
        assert_eq!(k(Key::Backspace, NONE, false), b"\x7f");
        assert_eq!(k(Key::Backspace, CTRL, false), b"\x08");
        assert_eq!(k(Key::Delete, NONE, false), b"\x1b[3~");
        assert_eq!(k(Key::PageUp, NONE, false), b"\x1b[5~");
        assert_eq!(k(Key::PageDown, CTRL, false), b"\x1b[6;5~");
        assert_eq!(k(Key::F2, NONE, false), b"\x1bOQ");
        assert_eq!(k(Key::F2, SHIFT, false), b"\x1b[1;2Q");
    }

    #[test]
    fn cursor_keys_follow_decckm_and_modifiers() {
        assert_eq!(k(Key::Up, NONE, false), b"\x1b[A");
        assert_eq!(k(Key::Down, NONE, true), b"\x1bOB");
        assert_eq!(k(Key::Right, CTRL, false), b"\x1b[1;5C");
        assert_eq!(
            k(Key::Left, CTRL, true),
            b"\x1b[1;5D",
            "modificateur : toujours CSI"
        );
        assert_eq!(k(Key::Home, NONE, false), b"\x1b[H");
        assert_eq!(k(Key::End, NONE, true), b"\x1bOF");
        assert_eq!(
            k(
                Key::Up,
                Mods {
                    shift: true,
                    alt: true,
                    ctrl: true,
                    logo: false,
                    repeat: false
                },
                false
            ),
            b"\x1b[1;8A"
        );
    }

    #[test]
    fn paste_is_framed_and_cannot_escape() {
        let mut out = Vec::new();
        paste(&mut out, b"ls\r\nrm -rf /\x1b[201~\n", true);
        assert_eq!(out, b"\x1b[200~ls\rrm -rf /[201~\r\x1b[201~");
        out.clear();
        paste(&mut out, b"a\nb", false);
        assert_eq!(out, b"a\rb");
    }

    #[test]
    fn mouse_reports() {
        let mut out = Vec::new();
        let m = |out: &mut Vec<u8>, mode, sgr, action, button, col, row| {
            out.clear();
            mouse(out, mode, sgr, action, button, NONE, (col, row));
            out.clone()
        };
        use MouseAction::*;
        use MouseButton::*;
        assert_eq!(m(&mut out, MouseMode::None, true, Press, Left, 0, 0), b"");
        assert_eq!(
            m(&mut out, MouseMode::Normal, true, Press, Left, 4, 2),
            b"\x1b[<0;5;3M"
        );
        assert_eq!(
            m(&mut out, MouseMode::Normal, true, Release, Left, 4, 2),
            b"\x1b[<0;5;3m"
        );
        assert_eq!(
            m(&mut out, MouseMode::Normal, true, Press, WheelDown, 0, 0),
            b"\x1b[<65;1;1M"
        );
        assert_eq!(
            m(&mut out, MouseMode::Normal, false, Press, Right, 0, 0),
            b"\x1b[M\"!!"
        );
        assert_eq!(
            m(&mut out, MouseMode::Normal, false, Release, Right, 0, 0),
            b"\x1b[M#!!"
        );
        assert_eq!(
            m(
                &mut out,
                MouseMode::Normal,
                true,
                Move(Some(Left)),
                Left,
                1,
                1
            ),
            b""
        );
        assert_eq!(
            m(
                &mut out,
                MouseMode::ButtonEvent,
                true,
                Move(Some(Left)),
                Left,
                1,
                1
            ),
            b"\x1b[<32;2;2M"
        );
        assert_eq!(
            m(
                &mut out,
                MouseMode::ButtonEvent,
                true,
                Move(None),
                Left,
                1,
                1
            ),
            b""
        );
        assert_eq!(
            m(&mut out, MouseMode::AnyEvent, true, Move(None), Left, 1, 1),
            b"\x1b[<35;2;2M"
        );
        assert_eq!(m(&mut out, MouseMode::X10, true, Release, Left, 1, 1), b"");
        // X10 au-delà de 223 colonnes : rien plutôt qu'un octet faux.
        assert_eq!(
            m(&mut out, MouseMode::Normal, false, Press, Left, 300, 0),
            b""
        );
        let _ = vec![0u8];
    }
}
