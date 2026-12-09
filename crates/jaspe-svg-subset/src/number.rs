//! Lecture des nombres et des listes de nombres (chemins, `viewBox`,
//! `points`, arguments de transformation).

use crate::ErrorKind;

/// Valeur absolue maximale d'un nombre lu.
const NUMBER_LIMIT: f64 = 1e6;
/// Longueur maximale de l'écriture d'un nombre.
const MAX_NUMBER_LEN: usize = 40;

/// Curseur sur une valeur d'attribut.
pub(crate) struct Cursor<'a> {
    s: &'a [u8],
    pos: usize,
}

fn is_ws(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

impl<'a> Cursor<'a> {
    pub(crate) const fn new(s: &'a [u8]) -> Self {
        Self { s, pos: 0 }
    }

    pub(crate) fn peek(&self) -> Option<u8> {
        self.s.get(self.pos).copied()
    }

    pub(crate) fn bump(&mut self) {
        self.pos += 1;
    }

    pub(crate) fn skip_ws(&mut self) {
        while self.peek().is_some_and(is_ws) {
            self.pos += 1;
        }
    }

    /// Blancs, au plus une virgule, blancs.
    pub(crate) fn skip_sep(&mut self) {
        self.skip_ws();
        if self.peek() == Some(b',') {
            self.pos += 1;
            self.skip_ws();
        }
    }

    pub(crate) fn at_end(&mut self) -> bool {
        self.skip_ws();
        self.pos >= self.s.len()
    }

    /// Un nombre commence ici (après les blancs).
    pub(crate) fn number_ahead(&mut self) -> bool {
        self.skip_ws();
        self.peek()
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, b'.' | b'-' | b'+'))
    }

    fn digits(&mut self) -> usize {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        self.pos - start
    }

    /// Lit un nombre (blancs devant permis), suivi d'un séparateur
    /// facultatif.
    pub(crate) fn number(&mut self) -> Result<f64, ErrorKind> {
        self.skip_ws();
        let start = self.pos;
        if matches!(self.peek(), Some(b'-' | b'+')) {
            self.pos += 1;
        }
        let mut n = self.digits();
        if self.peek() == Some(b'.') {
            self.pos += 1;
            n += self.digits();
        }
        if n == 0 {
            self.pos = start;
            return Err(ErrorKind::BadNumber);
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let mark = self.pos;
            self.pos += 1;
            if matches!(self.peek(), Some(b'-' | b'+')) {
                self.pos += 1;
            }
            if self.digits() == 0 {
                self.pos = mark;
            }
        }
        let text = self.s.get(start..self.pos).ok_or(ErrorKind::BadNumber)?;
        if text.len() > MAX_NUMBER_LEN {
            return Err(ErrorKind::BadNumber);
        }
        let text = core::str::from_utf8(text).map_err(|_| ErrorKind::BadNumber)?;
        let v: f64 = text.parse().map_err(|_| ErrorKind::BadNumber)?;
        if !v.is_finite() || crate::math::abs(v) > NUMBER_LIMIT {
            return Err(ErrorKind::BadNumber);
        }
        self.skip_sep();
        Ok(v)
    }

    /// Drapeau d'arc : un seul caractère `0` ou `1`, séparateur facultatif.
    pub(crate) fn flag(&mut self) -> Result<bool, ErrorKind> {
        self.skip_ws();
        let v = match self.peek() {
            Some(b'0') => false,
            Some(b'1') => true,
            _ => return Err(ErrorKind::BadPathData),
        };
        self.pos += 1;
        self.skip_sep();
        Ok(v)
    }
}

/// Lit exactement `N` nombres et rien d'autre.
pub(crate) fn exact<const N: usize>(s: &[u8], err: ErrorKind) -> Result<[f64; N], ErrorKind> {
    let mut c = Cursor::new(s);
    let mut out = [0.0; N];
    for v in &mut out {
        *v = c.number().map_err(|_| err)?;
    }
    if c.at_end() { Ok(out) } else { Err(err) }
}

/// Lit un nombre seul.
pub(crate) fn single(s: &[u8]) -> Result<f64, ErrorKind> {
    exact::<1>(s, ErrorKind::BadNumber).map(|[v]| v)
}
