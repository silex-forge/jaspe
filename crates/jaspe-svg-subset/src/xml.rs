//! Lecteur XML réduit, itératif : balises ouvrantes (avec attributs),
//! fermantes et auto-fermantes, commentaires, déclaration `<?…?>`. Texte,
//! entités, `DOCTYPE` et sections `CDATA` sont refusés.

use alloc::vec::Vec;

use crate::{ErrorKind, SvgError};

/// Nombre maximal d'attributs par élément.
const MAX_ATTRS: usize = 32;

/// Attribut : nom, valeur (sans guillemets).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Attr<'a> {
    pub name: &'a [u8],
    pub value: &'a [u8],
}

/// Événement du lecteur.
pub(crate) enum Event<'a> {
    /// Balise ouvrante ; `empty` si auto-fermante.
    Start {
        name: &'a [u8],
        attrs: Vec<Attr<'a>>,
        empty: bool,
        offset: usize,
    },
    /// Balise fermante.
    End { name: &'a [u8], offset: usize },
}

pub(crate) struct Reader<'a> {
    s: &'a [u8],
    pos: usize,
}

fn is_ws(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

fn is_name_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c == b':'
}

fn is_name(c: u8) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == b'-' || c == b'.'
}

impl<'a> Reader<'a> {
    pub(crate) const fn new(s: &'a [u8]) -> Self {
        Self { s, pos: 0 }
    }

    fn err(&self, at: usize) -> SvgError {
        SvgError::new(ErrorKind::Syntax, at.min(self.s.len()))
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.pos).copied()
    }

    fn starts(&self, pat: &[u8]) -> bool {
        self.s.get(self.pos..).is_some_and(|r| r.starts_with(pat))
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(is_ws) {
            self.pos += 1;
        }
    }

    /// Avance jusqu'après `pat` ; erreur si absent.
    fn skip_past(&mut self, pat: &[u8], from: usize) -> Result<(), SvgError> {
        let rest = self.s.get(self.pos..).unwrap_or(&[]);
        match rest.windows(pat.len()).position(|w| w == pat) {
            Some(i) => {
                self.pos += i + pat.len();
                Ok(())
            }
            None => Err(self.err(from)),
        }
    }

    fn name(&mut self) -> Result<&'a [u8], SvgError> {
        let start = self.pos;
        if !self.peek().is_some_and(is_name_start) {
            return Err(self.err(start));
        }
        while self.peek().is_some_and(is_name) {
            self.pos += 1;
        }
        self.s.get(start..self.pos).ok_or_else(|| self.err(start))
    }

    /// Événement suivant ; `None` à la fin de l'entrée.
    pub(crate) fn next(&mut self) -> Result<Option<Event<'a>>, SvgError> {
        loop {
            self.skip_ws();
            let at = self.pos;
            match self.peek() {
                None => return Ok(None),
                Some(b'<') => {}
                Some(_) => return Err(self.err(at)), // texte
            }
            if self.starts(b"<?") {
                self.skip_past(b"?>", at)?;
            } else if self.starts(b"<!--") {
                self.pos += 4;
                self.skip_past(b"-->", at)?;
            } else if self.starts(b"<!") {
                return Err(self.err(at));
            } else if self.starts(b"</") {
                self.pos += 2;
                let name = self.name()?;
                self.skip_ws();
                if self.peek() != Some(b'>') {
                    return Err(self.err(at));
                }
                self.pos += 1;
                return Ok(Some(Event::End { name, offset: at }));
            } else {
                self.pos += 1;
                return self.start_tag(at).map(Some);
            }
        }
    }

    fn start_tag(&mut self, at: usize) -> Result<Event<'a>, SvgError> {
        let name = self.name()?;
        let mut attrs: Vec<Attr<'a>> = Vec::new();
        loop {
            let had_ws = self.peek().is_some_and(is_ws);
            self.skip_ws();
            match self.peek() {
                Some(b'>') => {
                    self.pos += 1;
                    return Ok(Event::Start {
                        name,
                        attrs,
                        empty: false,
                        offset: at,
                    });
                }
                Some(b'/') => {
                    self.pos += 1;
                    if self.peek() != Some(b'>') {
                        return Err(self.err(at));
                    }
                    self.pos += 1;
                    return Ok(Event::Start {
                        name,
                        attrs,
                        empty: true,
                        offset: at,
                    });
                }
                Some(_) if had_ws => {}
                _ => return Err(self.err(at)),
            }
            let an = self.name()?;
            self.skip_ws();
            if self.peek() != Some(b'=') {
                return Err(self.err(at));
            }
            self.pos += 1;
            self.skip_ws();
            let q = match self.peek() {
                Some(c @ (b'"' | b'\'')) => c,
                _ => return Err(self.err(at)),
            };
            self.pos += 1;
            let vs = self.pos;
            while let Some(c) = self.peek() {
                if c == q {
                    break;
                }
                if c == b'<' || c == b'&' {
                    return Err(self.err(at));
                }
                self.pos += 1;
            }
            if self.peek() != Some(q) {
                return Err(self.err(at));
            }
            let value = self.s.get(vs..self.pos).ok_or_else(|| self.err(at))?;
            self.pos += 1;
            if attrs.len() >= MAX_ATTRS || attrs.iter().any(|a| a.name == an) {
                return Err(self.err(at));
            }
            attrs.push(Attr { name: an, value });
        }
    }
}
