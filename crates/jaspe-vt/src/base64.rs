//! Décodage base64 (alphabet standard, remplissage `=` facultatif), pour
//! OSC 52 : remplace la crate `base64` qu'emploie rustty-vt.

use alloc::vec::Vec;

/// Valeur d'un caractère de l'alphabet.
fn value(byte: u8) -> Option<u32> {
    let v = match byte {
        b'A'..=b'Z' => byte - b'A',
        b'a'..=b'z' => byte - b'a' + 26,
        b'0'..=b'9' => byte - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    };
    Some(u32::from(v))
}

/// Décode `text` ; `None` s'il n'est pas du base64 (caractère hors de
/// l'alphabet, longueur impossible, remplissage au milieu).
pub(crate) fn decode(text: &[u8]) -> Option<Vec<u8>> {
    let body = text
        .strip_suffix(b"==")
        .or_else(|| text.strip_suffix(b"="))
        .unwrap_or(text);
    if body.len() % 4 == 1 || (body.len() != text.len() && !text.len().is_multiple_of(4)) {
        return None;
    }
    let mut out = Vec::with_capacity(body.len() / 4 * 3 + 2);
    for chunk in body.chunks(4) {
        let mut acc = 0u32;
        for &b in chunk {
            acc = (acc << 6) | value(b)?;
        }
        // Un dernier morceau court est complété de zéros.
        for _ in chunk.len()..4 {
            acc <<= 6;
        }
        let bytes = acc.to_be_bytes();
        let n = chunk.len() - 1;
        out.extend_from_slice(bytes.get(1..1 + n)?);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn decodes_with_and_without_padding() {
        assert_eq!(decode(b"aGVsbG8=").as_deref(), Some(&b"hello"[..]));
        assert_eq!(decode(b"aGVsbG8").as_deref(), Some(&b"hello"[..]));
        assert_eq!(decode(b"aGk=").as_deref(), Some(&b"hi"[..]));
        assert_eq!(decode(b"YWJj").as_deref(), Some(&b"abc"[..]));
        assert_eq!(decode(b"w6k=").as_deref(), Some("é".as_bytes()));
        assert_eq!(decode(b"").as_deref(), Some(&b""[..]));
    }

    #[test]
    fn refuses_what_is_not_base64() {
        for bad in [&b"!!!"[..], b"a", b"aGk=aGk=", b"a=b=", b"aG k"] {
            assert_eq!(decode(bad), None, "{bad:?}");
        }
    }
}
