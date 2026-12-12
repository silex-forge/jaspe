//! Atlas de glyphes pré-rastérisés (exigence J-G3 de Galet, prototype de
//! mesure) : Atkinson Hyperlegible Next à 16 px, graisses 400 et 600, ASCII
//! imprimable, Latin-1 et `œ Œ € ’ « » …`. Par glyphe : caractère (u32),
//! graisse (u8), décalages (i8, i8), largeur, hauteur, avance (u8), longueur
//! des données (u16), puis le masque A8 compressé par plages (octet n < 128 :
//! n + 1 octets littéraux ; n ≥ 128 : n − 126 fois l'octet suivant).
use jaspe_geom::Fixed;
use jaspe_text::{Font, GlyphCache};

// Lecture bornée des fichiers sources (`outils/lecture_bornee.rs`).
include!("../../outils/lecture_bornee.rs");

fn rle(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < src.len() {
        let mut run = 1;
        while i + run < src.len() && src[i + run] == src[i] && run < 129 {
            run += 1;
        }
        if run >= 3 {
            out.push((run + 126) as u8);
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
            out.push((n - 1) as u8);
            out.extend_from_slice(&src[start..i]);
        }
    }
    out
}

fn main() {
    println!("cargo:rerun-if-changed=../../outils/lecture_bornee.rs");
    let ttf = read_bounded(
        std::path::Path::new("../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf"),
        8 << 20,
    );
    let face = Font::parse(&ttf).unwrap();
    let chars: Vec<char> = (0x20u32..0x7f)
        .chain(0xa0..0x100)
        .filter_map(char::from_u32)
        .chain("œŒ€’«»…".chars())
        .collect();
    let mut out = Vec::new();
    let (mut raw, mut glyphs) = (0usize, 0usize);
    for (wi, weight) in [400, 600].into_iter().enumerate() {
        let font = face.with_weight(weight);
        let mut cache = GlyphCache::new(1 << 24);
        let upem = u32::from(font.units_per_em());
        for &c in &chars {
            let Some(g) = font.glyph_index(c) else {
                continue;
            };
            let adv = (u32::from(font.advance(g)) * 16 + upem / 2) / upem;
            let img = cache
                .glyph(wi as u32, &font, g, Fixed::from_int(16), 0)
                .unwrap();
            let (left, top, w, h, data) = match img {
                Some(i) => (
                    i.left(),
                    i.top(),
                    i.mask().width(),
                    i.mask().height(),
                    i.mask().data().to_vec(),
                ),
                None => (0, 0, 0, 0, Vec::new()),
            };
            let packed = rle(&data);
            raw += data.len();
            glyphs += 1;
            out.extend_from_slice(&(c as u32).to_le_bytes());
            out.push(wi as u8);
            out.push(left as i8 as u8);
            out.push(top as i8 as u8);
            out.push(w as u8);
            out.push(h as u8);
            out.push(adv as u8);
            out.extend_from_slice(&(packed.len() as u16).to_le_bytes());
            out.extend_from_slice(&packed);
        }
    }
    let dir = std::env::var("OUT_DIR").unwrap();
    std::fs::write(format!("{dir}/atlas.bin"), &out).unwrap();
    std::fs::write(
        format!("{dir}/atlas.txt"),
        format!(
            "{glyphs} glyphes, masques {raw} o bruts, atlas {} o compressé\n",
            out.len()
        ),
    )
    .unwrap();
    println!("cargo::rerun-if-changed=build.rs");
}
