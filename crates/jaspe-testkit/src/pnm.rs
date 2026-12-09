//! Images PGM (P2, niveaux de gris) et PPM (P3, couleur) en texte ASCII,
//! valeur maximale 255. Le texte se relit dans un diff et s'ouvre dans tout
//! visionneur ; pour les petites images de référence, c'est ce qu'on veut.

use std::fmt::Write as _;

/// Genre d'image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PnmKind {
    /// Niveaux de gris, un octet par pixel (P2).
    Gray,
    /// Couleur, trois octets R, V, B par pixel (P3).
    Rgb,
}

impl PnmKind {
    /// Octets par pixel.
    #[must_use]
    pub const fn channels(self) -> usize {
        match self {
            Self::Gray => 1,
            Self::Rgb => 3,
        }
    }

    /// Extension de fichier usuelle.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Gray => "pgm",
            Self::Rgb => "ppm",
        }
    }
}

/// Image PGM/PPM en mémoire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pnm {
    /// Genre.
    pub kind: PnmKind,
    /// Largeur en pixels.
    pub width: usize,
    /// Hauteur en pixels.
    pub height: usize,
    /// Octets, ligne par ligne, `channels()` par pixel.
    pub data: Vec<u8>,
}

/// Erreur de lecture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PnmError {
    /// Nombre magique autre que P2 ou P3.
    BadMagic,
    /// En-tête incomplet ou illisible.
    BadHeader,
    /// Valeur maximale autre que 255.
    BadMaxval,
    /// Valeur de pixel illisible ou hors de 0..=255.
    BadSample,
    /// Nombre de valeurs différent de largeur × hauteur × canaux.
    WrongLength,
}

impl Pnm {
    /// Image remplie de zéros.
    #[must_use]
    pub fn new(kind: PnmKind, width: usize, height: usize) -> Self {
        Self {
            kind,
            width,
            height,
            data: vec![0; width * height * kind.channels()],
        }
    }

    /// Texte P2/P3 ; une ligne de texte par ligne d'image.
    #[must_use]
    pub fn to_text(&self) -> String {
        let magic = match self.kind {
            PnmKind::Gray => "P2",
            PnmKind::Rgb => "P3",
        };
        let mut out = format!("{magic}\n{} {}\n255\n", self.width, self.height);
        let row_len = self.width * self.kind.channels();
        if row_len == 0 {
            return out;
        }
        for row in self.data.chunks(row_len) {
            let mut first = true;
            for v in row {
                if !first {
                    out.push(' ');
                }
                first = false;
                let _ = write!(out, "{v}");
            }
            out.push('\n');
        }
        out
    }

    /// Binaire P5/P6 (en-tête texte, puis les octets bruts).
    #[must_use]
    pub fn to_binary(&self) -> Vec<u8> {
        let magic = match self.kind {
            PnmKind::Gray => "P5",
            PnmKind::Rgb => "P6",
        };
        let mut out = format!("{magic}\n{} {}\n255\n", self.width, self.height).into_bytes();
        out.extend_from_slice(&self.data);
        out
    }

    /// Lit un texte P2/P3 (commentaires `#` acceptés).
    ///
    /// # Errors
    /// [`PnmError`] si le texte n'est pas une image P2/P3 valide de
    /// valeur maximale 255.
    pub fn parse(text: &str) -> Result<Self, PnmError> {
        let mut tokens = text
            .lines()
            .map(|l| l.split('#').next().unwrap_or(""))
            .flat_map(str::split_whitespace);
        let kind = match tokens.next() {
            Some("P2") => PnmKind::Gray,
            Some("P3") => PnmKind::Rgb,
            _ => return Err(PnmError::BadMagic),
        };
        let mut header = || -> Result<usize, PnmError> {
            tokens
                .next()
                .and_then(|t| t.parse().ok())
                .ok_or(PnmError::BadHeader)
        };
        let width = header()?;
        let height = header()?;
        if header()? != 255 {
            return Err(PnmError::BadMaxval);
        }
        let expected = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(kind.channels()))
            .ok_or(PnmError::BadHeader)?;
        let data = tokens
            .map(|t| t.parse::<u8>().map_err(|_| PnmError::BadSample))
            .collect::<Result<Vec<u8>, _>>()?;
        if data.len() != expected {
            return Err(PnmError::WrongLength);
        }
        Ok(Self {
            kind,
            width,
            height,
            data,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Pnm, PnmError, PnmKind};

    #[test]
    fn gray_round_trips_through_text() {
        let mut img = Pnm::new(PnmKind::Gray, 3, 2);
        img.data.copy_from_slice(&[0, 128, 255, 1, 2, 3]);
        let text = img.to_text();
        assert_eq!(text, "P2\n3 2\n255\n0 128 255\n1 2 3\n");
        assert_eq!(Pnm::parse(&text), Ok(img));
    }

    #[test]
    fn rgb_round_trips_and_accepts_comments() {
        let text = "P3 # couleur\n2 1\n255\n255 0 0  0 0 255\n";
        let img = Pnm::parse(text).unwrap();
        assert_eq!(img.kind, PnmKind::Rgb);
        assert_eq!(img.data, vec![255, 0, 0, 0, 0, 255]);
        assert_eq!(Pnm::parse(&img.to_text()), Ok(img));
    }

    #[test]
    fn binary_form_has_header_then_raw_bytes() {
        let mut img = Pnm::new(PnmKind::Rgb, 2, 1);
        img.data.copy_from_slice(&[1, 2, 3, 4, 5, 255]);
        assert_eq!(img.to_binary(), b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\xff");
        let g = Pnm::new(PnmKind::Gray, 1, 1);
        assert_eq!(g.to_binary(), b"P5\n1 1\n255\n\x00");
    }

    #[test]
    fn malformed_text_is_refused() {
        assert_eq!(Pnm::parse("P5\n1 1\n255\n0"), Err(PnmError::BadMagic));
        assert_eq!(Pnm::parse("P2\n1"), Err(PnmError::BadHeader));
        assert_eq!(Pnm::parse("P2\n1 1\n15\n0"), Err(PnmError::BadMaxval));
        assert_eq!(Pnm::parse("P2\n1 1\n255\n256"), Err(PnmError::BadSample));
        assert_eq!(Pnm::parse("P2\n2 1\n255\n0"), Err(PnmError::WrongLength));
        assert_eq!(
            Pnm::parse("P2\n99999999999 99999999999\n255\n"),
            Err(PnmError::BadHeader)
        );
    }
}
