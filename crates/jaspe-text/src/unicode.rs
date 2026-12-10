//! Propriétés Unicode utiles à la mise en forme, tirées des fichiers
//! officiels de la base Unicode à la construction (`build.rs`).

#[allow(clippy::unreadable_literal)]
mod tables {
    include!(concat!(env!("OUT_DIR"), "/unicode_tables.rs"));
}

/// Valeur de la plage qui contient `cp` dans une table de débuts de plages
/// empaquetés (`début << 8 | valeur`).
fn lookup(table: &[u32], cp: u32) -> u8 {
    let i = table.partition_point(|&e| e >> 8 <= cp);
    // La première plage commence en 0 : `i` ≥ 1.
    table
        .get(i.wrapping_sub(1))
        .map_or(0, |&e| (e & 0xFF).to_le_bytes()[0])
}

/// Valeurs des 256 premiers points de code (Latin-1) d'une table de
/// plages, calculées à la compilation : le texte courant évite la
/// recherche dichotomique.
const fn latin1(table: &[u32]) -> [u8; 256] {
    let mut out = [0u8; 256];
    let mut rest = table;
    let mut current = 0u8;
    let mut cp = 0usize;
    while cp < out.len() {
        while let [e, tail @ ..] = rest {
            if (*e >> 8) as usize > cp {
                break;
            }
            current = (*e & 0xFF).to_le_bytes()[0];
            rest = tail;
        }
        out[cp] = current;
        cp = cp.wrapping_add(1);
    }
    out
}

static GENERAL_LATIN1: [u8; 256] = latin1(&tables::GENERAL);
static BIDI_LATIN1: [u8; 256] = latin1(&tables::BIDI);

/// [`lookup`], par la table Latin-1 `fast` sous U+0100.
fn lookup_fast(table: &[u32], fast: &[u8; 256], cp: u32) -> u8 {
    match usize::try_from(cp).ok().and_then(|i| fast.get(i)) {
        Some(&v) => v,
        None => lookup(table, cp),
    }
}

/// Classe d'un caractère pour la mise en forme (catégorie générale
/// réduite).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharClass {
    /// Lettres, chiffres, ponctuation, symboles.
    Other,
    /// Marque sans chasse ou englobante (Mn, Me).
    Mark,
    /// Marque avec chasse (Mc).
    SpacingMark,
    /// Format (Cf) : invisible.
    Format,
    /// Contrôle (Cc).
    Control,
    /// Espace (Zs).
    Space,
    /// Séparateur de ligne ou de paragraphe (Zl, Zp).
    Separator,
    /// Non attribué (Cn).
    Unassigned,
}

/// Classe de `c`.
#[must_use]
pub fn char_class(c: char) -> CharClass {
    match lookup_fast(&tables::GENERAL, &GENERAL_LATIN1, u32::from(c)) {
        1 => CharClass::Mark,
        2 => CharClass::Format,
        3 => CharClass::Control,
        4 => CharClass::Space,
        5 => CharClass::Separator,
        6 => CharClass::Unassigned,
        7 => CharClass::SpacingMark,
        _ => CharClass::Other,
    }
}

/// `c` prolonge la grappe précédente (marque combinante ou liant sans
/// chasse U+200D) ?
#[must_use]
pub fn extends_cluster(c: char) -> bool {
    matches!(char_class(c), CharClass::Mark | CharClass::SpacingMark) || c == '\u{200D}'
}

/// Écriture d'un caractère, pour choisir les fonctions OpenType : latin,
/// grec, cyrillique, hébreu, arabe ; `None` pour les caractères communs
/// (chiffres, ponctuation, espaces) et les autres écritures.
#[must_use]
pub fn script(c: char) -> Option<[u8; 4]> {
    let cp = u32::from(c);
    let tag = match cp {
        0x41..=0x5A | 0x61..=0x7A | 0xAA | 0xBA | 0xC0..=0xD6 | 0xD8..=0xF6 | 0xF8..=0x24F => {
            b"latn"
        }
        0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF | 0xAB30..=0xAB6F => b"latn",
        0xFF21..=0xFF3A | 0xFF41..=0xFF5A => b"latn",
        0x370..=0x3FF | 0x1F00..=0x1FFF => b"grek",
        0x400..=0x52F | 0x1C80..=0x1C8F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => b"cyrl",
        0x591..=0x5FF | 0xFB1D..=0xFB4F => b"hebr",
        0x600..=0x6FF | 0x750..=0x77F | 0x870..=0x8FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
            b"arab"
        }
        _ => return None,
    };
    Some(*tag)
}

/// Indice de classe bidirectionnelle (ordre de `bidi::BidiClass`).
pub(crate) fn bidi_class_raw(c: char) -> u8 {
    lookup_fast(&tables::BIDI, &BIDI_LATIN1, c as u32)
}

/// Glyphe miroir, en point de code.
pub(crate) fn mirror_raw(c: char) -> Option<u32> {
    let cp = c as u32;
    tables::MIRRORS
        .binary_search_by_key(&cp, |&(a, _)| a)
        .ok()
        .and_then(|i| tables::MIRRORS.get(i))
        .map(|&(_, m)| m)
}

/// Crochet apparié : (paire, ouvrant).
pub(crate) fn bracket_raw(c: char) -> Option<(u32, bool)> {
    let cp = c as u32;
    tables::BRACKETS
        .binary_search_by_key(&cp, |&(a, _, _)| a)
        .ok()
        .and_then(|i| tables::BRACKETS.get(i))
        .map(|&(_, p, o)| (p, o))
}

#[cfg(test)]
mod tests {
    use super::{BIDI_LATIN1, GENERAL_LATIN1, lookup, tables};

    #[test]
    fn latin1_tables_match_the_ranges() {
        for cp in 0..256u32 {
            let i = usize::try_from(cp).unwrap();
            assert_eq!(
                GENERAL_LATIN1[i],
                lookup(&tables::GENERAL, cp),
                "U+{cp:04X}"
            );
            assert_eq!(BIDI_LATIN1[i], lookup(&tables::BIDI, cp), "U+{cp:04X}");
        }
    }
}
