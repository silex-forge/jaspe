//! Construction de l'atlas de glyphes de Jaspe (outil de construction,
//! `std`) : pour un jeu de caractères et des faces (taille, graisse)
//! déclarés, interroge le moteur de polices (`jaspe-text`) et écrit la
//! **source Rust** d'un `jaspe_atlas::Atlas` : rien n'est analysé à
//! l'exécution, le compilateur type les tables et `Atlas::check`, évaluée à
//! la compilation, en vérifie la cohérence.
//!
//! Ce que le moteur décide, l'atlas le recopie : la correspondance de
//! chaque caractère (glyphe, blanc et son avance, absent), les avances et
//! le crénage **en unités** de chaque graisse (la mise en page de l'atlas
//! les met à l'échelle par la même formule), les métriques verticales, et
//! les masques A8 de chaque glyphe à la position 0 sous le pixel, tels que
//! le cache de glyphes du moteur les rastérise.
//!
//! Masques compressés par plages : octet `n < 128` : `n + 1` octets
//! littéraux suivent ; `n ≥ 128` : `n − 126` fois l'octet suivant (3 à 129).
//! Crénage : classes de gauche et de droite (rangées et colonnes
//! identiques de la matrice des paires du jeu de caractères fusionnées),
//! paires de classes qui crènent (les autres valent zéro), triées.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use jaspe_geom::Fixed;
use jaspe_text::{Font, GlyphCache, GlyphKind, Style, shape};

/// Ce que l'atlas doit couvrir.
#[derive(Clone, Debug)]
pub struct Spec<'a> {
    /// Police variable de la charte (TrueType).
    pub font: &'a [u8],
    /// Caractères demandés (l'ordre et les doublons sont sans effet).
    pub chars: &'a [char],
    /// Faces : (taille en px, graisse).
    pub faces: &'a [(u16, u16)],
    /// Nom de la constante publique engendrée.
    pub name: &'a str,
}

/// Source engendrée et compte rendu.
#[derive(Clone, Debug)]
pub struct Generated {
    /// Source Rust (statiques privées et une constante publique).
    pub source: String,
    /// Compte rendu lisible : glyphes, absents, octets par partie.
    pub report: String,
    /// Caractères demandés que la police n'a pas (ni blanc, ni alias).
    pub missing: Vec<char>,
    /// Octets des données (masques, avances, crénage, tables).
    pub data_bytes: usize,
}

fn rle(src: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < src.len() {
        let mut run = 1;
        while i + run < src.len() && src[i + run] == src[i] && run < 129 {
            run += 1;
        }
        if run >= 3 {
            out.push(u8::try_from(run + 126).expect("plage ≤ 129"));
            out.push(src[i]);
            i += run;
        } else {
            let start = i;
            let mut n = 0;
            while i < src.len() && n < 128 {
                if i + 2 < src.len() && src[i] == src[i + 1] && src[i] == src[i + 2] {
                    break;
                }
                i += 1;
                n += 1;
            }
            out.push(u8::try_from(n - 1).expect("littéraux ≤ 128"));
            out.extend_from_slice(&src[start..i]);
        }
    }
}

/// Classes d'équivalence des rangées : (classe de chaque rangée, rangées
/// distinctes dans l'ordre de première apparition).
fn classes(rows: &[Vec<i32>]) -> (Vec<u8>, Vec<Vec<i32>>) {
    let mut seen: BTreeMap<Vec<i32>, u8> = BTreeMap::new();
    let mut distinct = Vec::new();
    let mut of = Vec::with_capacity(rows.len());
    for r in rows {
        let next = u8::try_from(distinct.len()).expect("au plus 256 classes de crénage");
        let c = *seen.entry(r.clone()).or_insert_with(|| {
            distinct.push(r.clone());
            next
        });
        of.push(c);
    }
    (of, distinct)
}

fn array<T: std::fmt::Display>(out: &mut String, name: &str, ty: &str, items: &[T]) {
    let _ = write!(out, "static {name}: [{ty}; {}] = [", items.len());
    for (k, v) in items.iter().enumerate() {
        if k % 32 == 0 {
            out.push_str("\n    ");
        }
        let _ = write!(out, "{v},");
    }
    out.push_str("\n];\n");
}

/// Engendre l'atlas.
///
/// # Errors
/// Police illisible, face hors des graisses de la police, glyphe trop
/// grand pour le format (masque de plus de 255 px de côté), caractère que
/// le moteur met en forme en plusieurs glyphes, métriques verticales qui
/// changent avec la graisse.
#[allow(clippy::too_many_lines)]
pub fn generate(spec: &Spec<'_>) -> Result<Generated, String> {
    let face = Font::parse(spec.font).map_err(|e| format!("police illisible : {e:?}"))?;
    let upem = face.units_per_em();
    let mut chars: Vec<char> = spec.chars.to_vec();
    chars.sort_unstable();
    chars.dedup();
    let mut weights: Vec<u16> = spec.faces.iter().map(|f| f.1).collect();
    weights.sort_unstable();
    weights.dedup();
    let base = face.with_weight(i32::from(weights.first().copied().unwrap_or(400)));
    let vm = base.vmetrics();
    // Correspondance décidée par le moteur, à la graisse la plus légère
    // (la table des caractères ne dépend pas de la graisse).
    let probe = Style::new(16);
    let mut glyph_chars: Vec<(char, u16)> = Vec::new();
    let mut blanks: Vec<(char, u16)> = Vec::new();
    let mut missing = Vec::new();
    for &c in &chars {
        let s = c.to_string();
        let g = shape(std::slice::from_ref(&base), &s, &probe);
        match g.as_slice() {
            [one] => match one.kind {
                GlyphKind::Glyph(id) => glyph_chars.push((c, id.0)),
                GlyphKind::Blank => {
                    let units = if one.advance == Fixed::ZERO {
                        0
                    } else {
                        upem / 5
                    };
                    blanks.push((c, units));
                }
                GlyphKind::Missing(_) => missing.push(c),
            },
            _ => {
                return Err(format!(
                    "U+{:04X} mis en forme en {} glyphes",
                    c as u32,
                    g.len()
                ));
            }
        }
    }
    let n = glyph_chars.len();
    let mut out = String::new();
    let mut report = String::new();
    let mut data_bytes = 0usize;
    let codes: Vec<u32> = glyph_chars.iter().map(|&(c, _)| c as u32).collect();
    array(&mut out, "CHARS", "u32", &codes);
    data_bytes += 4 * n;
    let blank_codes: Vec<u32> = blanks.iter().map(|&(c, _)| c as u32).collect();
    let blank_units: Vec<u16> = blanks.iter().map(|&(_, u)| u).collect();
    array(&mut out, "BLANK_CHARS", "u32", &blank_codes);
    array(&mut out, "BLANK_UNITS", "u16", &blank_units);
    data_bytes += 6 * blanks.len();
    let mut weight_items = String::new();
    for (wi, &w) in weights.iter().enumerate() {
        let font = face.with_weight(i32::from(w));
        let v = font.vmetrics();
        if (v.ascender, v.descender) != (vm.ascender, vm.descender) {
            return Err(format!("métriques verticales différentes en graisse {w}"));
        }
        let adv: Vec<u16> = glyph_chars
            .iter()
            .map(|&(_, g)| font.advance(jaspe_text::GlyphId(g)))
            .collect();
        let rows: Vec<Vec<i32>> = glyph_chars
            .iter()
            .map(|&(_, a)| {
                glyph_chars
                    .iter()
                    .map(|&(_, b)| font.kerning(jaspe_text::GlyphId(a), jaspe_text::GlyphId(b)))
                    .collect()
            })
            .collect();
        let (left, lrows) = classes(&rows);
        let cols: Vec<Vec<i32>> = (0..n)
            .map(|j| rows.iter().map(|r| r[j]).collect())
            .collect();
        let (right, rcols) = classes(&cols);
        let mut pairs: Vec<u16> = Vec::new();
        let mut kern: Vec<i16> = Vec::new();
        for li in 0..lrows.len() {
            // Représentants : premier glyphe de chaque classe.
            let a = left.iter().position(|&x| usize::from(x) == li).unwrap_or(0);
            for rj in 0..rcols.len() {
                let b = right
                    .iter()
                    .position(|&x| usize::from(x) == rj)
                    .unwrap_or(0);
                let k = rows[a][b];
                if k != 0 {
                    pairs.push(u16::try_from(li * 256 + rj).map_err(|_| "classe")?);
                    kern.push(i16::try_from(k).map_err(|_| "crénage hors de i16")?);
                }
            }
        }
        let zero = font.glyph_index('0').map_or(upem / 2, |g| font.advance(g));
        array(&mut out, &format!("ADV_{wi}"), "u16", &adv);
        array(&mut out, &format!("LEFT_{wi}"), "u8", &left);
        array(&mut out, &format!("RIGHT_{wi}"), "u8", &right);
        array(&mut out, &format!("PAIRS_{wi}"), "u16", &pairs);
        array(&mut out, &format!("KERN_{wi}"), "i16", &kern);
        data_bytes += 4 * n + 4 * kern.len();
        let _ = writeln!(
            report,
            "graisse {w} : crénage {} × {} classes, {} paires qui crènent ({} o)",
            lrows.len(),
            rcols.len(),
            kern.len(),
            4 * kern.len()
        );
        let _ = writeln!(
            weight_items,
            "        Weight {{ weight: {w}, advances: &ADV_{wi}, left: &LEFT_{wi}, right: &RIGHT_{wi}, pairs: &PAIRS_{wi}, kerning: &KERN_{wi}, missing_advance: {zero} }},"
        );
    }
    let mut face_items = String::new();
    for (fi, &(size, w)) in spec.faces.iter().enumerate() {
        let wi = weights.iter().position(|&x| x == w).unwrap_or(0);
        let font = face.with_weight(i32::from(w));
        let mut cache = GlyphCache::new(1 << 26);
        let mut masks = Vec::new();
        let mut glyphs = String::new();
        let mut raw = 0usize;
        for (k, &(c, g)) in glyph_chars.iter().enumerate() {
            let img = cache
                .glyph(
                    0,
                    &font,
                    jaspe_text::GlyphId(g),
                    Fixed::from_int(i32::from(size)),
                    0,
                )
                .map_err(|e| format!("U+{:04X} : {e:?}", c as u32))?;
            let (left, top, width, height, data) = match img {
                Some(i) => (
                    i.left(),
                    i.top(),
                    i.mask().width(),
                    i.mask().height(),
                    i.mask().data().to_vec(),
                ),
                None => (0, 0, 0, 0, Vec::new()),
            };
            let (Ok(width), Ok(height), Ok(left), Ok(top)) = (
                u8::try_from(width),
                u8::try_from(height),
                i16::try_from(left),
                i16::try_from(top),
            ) else {
                return Err(format!("U+{:04X} : masque trop grand", c as u32));
            };
            let start = masks.len();
            rle(&data, &mut masks);
            if u16::try_from(masks.len() - start).is_err() {
                return Err(format!("U+{:04X} : masque compressé trop long", c as u32));
            }
            raw += data.len();
            if k % 4 == 0 {
                glyphs.push_str("\n    ");
            }
            let _ = write!(
                glyphs,
                "GlyphMask {{ offset: {start}, left: {left}, top: {top}, len: {}, width: {width}, height: {height} }},",
                masks.len() - start
            );
        }
        array(&mut out, &format!("MASKS_{fi}"), "u8", &masks);
        let _ = write!(
            out,
            "static GLYPHS_{fi}: [GlyphMask; {n}] = [{glyphs}\n];\n"
        );
        data_bytes += masks.len() + 12 * n;

        let _ = writeln!(
            report,
            "face {size} px / {w} : masques {raw} o bruts, {} o compressés",
            masks.len()
        );
        let _ = writeln!(
            face_items,
            "        Face {{ size: {size}, weight: {wi}, glyphs: &GLYPHS_{fi}, masks: &MASKS_{fi} }},"
        );
    }
    let _ = write!(
        out,
        "/// Atlas engendré par `jaspe-atlas-build` (`build.rs`).\npub const {}: Atlas<'static> = Atlas {{\n    upem: {upem},\n    ascender: {},\n    descender: {},\n    chars: &CHARS,\n    blank_chars: &BLANK_CHARS,\n    blank_units: &BLANK_UNITS,\n    weights: &[\n{weight_items}    ],\n    faces: &[\n{face_items}    ],\n}};\n",
        spec.name, vm.ascender, vm.descender
    );
    let missing_list: String = missing.iter().collect();
    let _ = writeln!(
        report,
        "{n} glyphes, {} blancs, {} absents de la police : {missing_list:?} ; données {data_bytes} o",
        blanks.len(),
        missing.len()
    );
    Ok(Generated {
        source: out,
        report,
        missing,
        data_bytes,
    })
}
