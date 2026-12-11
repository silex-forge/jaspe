//! Banc des effets futurs de Jaspe (docs/design/effets.md) : coût sur un
//! cœur, sans SIMD explicite, des opérations qu'un calque à effets
//! demanderait. Hors de l'espace de travail :
//! `rustc -C opt-level=3 -C target-cpu=x86-64-v2 --edition 2024 docs/design/effets-banc.rs -o banc`.
//! Meilleur de 31 essais, horloge murale.
use std::time::Instant;

/// Flou par boîtes, une passe horizontale de rayon `r` sur des pixels
/// BGRA 8 bits (somme glissante : coût indépendant du rayon).
fn box_h(src: &[u32], dst: &mut [u32], w: usize, h: usize, r: usize) {
    let div = (2 * r + 1) as u32;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let out = &mut dst[y * w..(y + 1) * w];
        let mut s = [0u32; 4];
        let px = |i: isize| row[i.clamp(0, w as isize - 1) as usize];
        for i in -(r as isize)..=(r as isize) {
            let p = px(i);
            for c in 0..4 {
                s[c] += (p >> (8 * c)) & 0xFF;
            }
        }
        for x in 0..w {
            let mut v = 0u32;
            for c in 0..4 {
                v |= (s[c] / div) << (8 * c);
            }
            out[x] = v;
            let add = px(x as isize + r as isize + 1);
            let sub = px(x as isize - r as isize);
            for c in 0..4 {
                s[c] = s[c] + ((add >> (8 * c)) & 0xFF) - ((sub >> (8 * c)) & 0xFF);
            }
        }
    }
}

fn transpose(src: &[u32], dst: &mut [u32], w: usize, h: usize) {
    for y in 0..h {
        for x in 0..w {
            dst[x * h + y] = src[y * w + x];
        }
    }
}

/// Trois boîtes horizontales et trois verticales (≈ gaussienne).
fn blur(buf: &mut Vec<u32>, tmp: &mut Vec<u32>, w: usize, h: usize, r: usize) {
    for _ in 0..3 {
        box_h(buf, tmp, w, h, r);
        std::mem::swap(buf, tmp);
    }
    transpose(buf, tmp, w, h);
    std::mem::swap(buf, tmp);
    for _ in 0..3 {
        box_h(buf, tmp, h, w, r);
        std::mem::swap(buf, tmp);
    }
    transpose(buf, tmp, h, w);
    std::mem::swap(buf, tmp);
}

/// Réduction par deux (moyenne de 2 × 2), puis agrandissement au plus
/// proche voisin doublé par une interpolation simple.
fn half(src: &[u32], w: usize, h: usize) -> Vec<u32> {
    let (hw, hh) = (w / 2, h / 2);
    let mut out = vec![0u32; hw * hh];
    for y in 0..hh {
        for x in 0..hw {
            let mut v = 0u32;
            for c in 0..4 {
                let g = |xx: usize, yy: usize| (src[yy * w + xx] >> (8 * c)) & 0xFF;
                let s = g(2 * x, 2 * y) + g(2 * x + 1, 2 * y) + g(2 * x, 2 * y + 1) + g(2 * x + 1, 2 * y + 1);
                v |= (s / 4) << (8 * c);
            }
            out[y * hw + x] = v;
        }
    }
    out
}

fn double(src: &[u32], dst: &mut [u32], w: usize, h: usize) {
    let hw = w / 2;
    for y in 0..h {
        for x in 0..w {
            dst[y * w + x] = src[(y / 2).min(h / 2 - 1) * hw + (x / 2).min(hw - 1)];
        }
    }
}

/// Pose d'un calque d'opacité `a` (0–255) sur le fond.
fn blend(dst: &mut [u32], src: &[u32], a: u32) {
    for (d, s) in dst.iter_mut().zip(src) {
        let mut v = 0u32;
        for c in 0..4 {
            let dc = (*d >> (8 * c)) & 0xFF;
            let sc = (*s >> (8 * c)) & 0xFF;
            v |= ((sc * a + dc * (255 - a) + 127) / 255) << (8 * c);
        }
        *d = v;
    }
}

/// Ombre portée : flou d'un masque A8 (une composante), puis pose teintée.
fn shadow(mask: &mut Vec<u8>, tmp: &mut Vec<u8>, w: usize, h: usize, r: usize) {
    let div = (2 * r + 1) as u32;
    for pass in 0..6 {
        let (ww, hh) = if pass < 3 { (w, h) } else { (h, w) };
        if pass == 3 {
            for y in 0..h {
                for x in 0..w {
                    tmp[x * h + y] = mask[y * w + x];
                }
            }
            std::mem::swap(mask, tmp);
        }
        for y in 0..hh {
            let row = &mask[y * ww..(y + 1) * ww];
            let out = &mut tmp[y * ww..(y + 1) * ww];
            let px = |i: isize| u32::from(row[i.clamp(0, ww as isize - 1) as usize]);
            let mut s: u32 = (-(r as isize)..=(r as isize)).map(px).sum();
            for x in 0..ww {
                out[x] = (s / div) as u8;
                s = s + px(x as isize + r as isize + 1) - px(x as isize - r as isize);
            }
        }
        std::mem::swap(mask, tmp);
    }
}

fn best<F: FnMut()>(mut f: F) -> f64 {
    let mut b = f64::MAX;
    for _ in 0..31 {
        let t = Instant::now();
        f();
        b = b.min(t.elapsed().as_secs_f64() * 1e6);
    }
    b
}

fn main() {
    let mut seed = 0x1234_5678u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for (name, w, h) in [("menu 300 × 260", 300usize, 260usize), ("dialogue 480 × 320", 480, 320), ("fenêtre 1280 × 800", 1280, 800)] {
        let img: Vec<u32> = (0..w * h).map(|_| rnd()).collect();
        let mut buf = img.clone();
        let mut tmp = vec![0u32; w * h];
        for r in [4usize, 8, 16] {
            let full = best(|| {
                buf.copy_from_slice(&img);
                blur(&mut buf, &mut tmp, w, h, r);
            });
            let mut out = vec![0u32; w * h];
            let halfres = best(|| {
                let mut s = half(&img, w, h);
                let mut t = vec![0u32; s.len()];
                blur(&mut s, &mut t, w / 2, h / 2, r / 2);
                double(&s, &mut out, w, h);
            });
            println!("{name} : flou r={r:2} plein {full:8.0} µs, à demi-résolution {halfres:7.0} µs");
        }
        let top: Vec<u32> = (0..w * h).map(|_| rnd()).collect();
        let op = best(|| {
            buf.copy_from_slice(&img);
            blend(&mut buf, &top, 230);
        });
        // Masque de l'ombre : la surface élargie de 2 r.
        let r = 8usize;
        let (mw, mh) = (w + 4 * r, h + 4 * r);
        let mut m = vec![0u8; mw * mh];
        let mut mt = vec![0u8; mw * mh];
        let sh = best(|| {
            m.fill(0);
            for y in 2 * r..mh - 2 * r {
                m[y * mw + 2 * r..y * mw + mw - 2 * r].fill(255);
            }
            shadow(&mut m, &mut mt, mw, mh, r / 2);
        });
        println!("{name} : opacité {op:6.0} µs ; masque d'ombre r=8 {sh:6.0} µs ; {} Kio par tampon BGRA", w * h * 4 / 1024);
    }
}
