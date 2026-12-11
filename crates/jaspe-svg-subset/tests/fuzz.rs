//! Entrées hostiles : bornes de taille, de profondeur, de nombre
//! d'éléments et de points ; fuzzing structuré (mutations d'icônes
//! valides, chemins tirés de la grammaire avec des nombres hostiles).
#![allow(clippy::cast_possible_truncation)]

use jaspe_svg_subset::{
    ErrorKind, MAX_DEPTH, MAX_ELEMENTS, MAX_INPUT, MAX_POINTS, OUT_OF_RANGE_UNITS, parse,
};
use jaspe_testkit::Rng;

const ITER: usize = if cfg!(miri) { 20 } else { 3000 };

const SEEDS: &[&str] = &[
    r##"<svg width="48" height="48" viewBox="0 0 48 48" fill="none" xmlns="http://www.w3.org/2000/svg"><rect width="48" height="48" fill="white" fill-opacity="0.01"/><path d="M5 8C5 6.89543 5.89543 6 7 6H19L24 12H41C42.1046 12 43 12.8954 43 14V40C43 41.1046 42.1046 42 41 42H7C5.89543 42 5 41.1046 5 40V8Z" fill="#2F88FF" stroke="#000" stroke-width="4" stroke-linejoin="round"/><path d="M43 22H5" stroke="#FFF" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/></svg>"##,
    r##"<svg viewBox="0 0 48 48"><g transform="translate(2 3) scale(0.5)" stroke="black" stroke-width="4"><circle cx="24" cy="24" r="20" fill="#43CCF8"/><polyline points="4,4 10,20 30,8"/><ellipse cx="9" cy="9" rx="3" ry="2"/></g><path d="m4 4a10 6 30 1 1 20 0t4 4q1 2 3 4s1 1 2 2z" stroke="white"/></svg>"##,
];

fn check(input: &[u8]) {
    // Ni panique ni boucle ; une erreur donne un décalage dans l'entrée.
    match parse(input) {
        Ok(icon) => {
            let n: usize = icon
                .layers
                .iter()
                .flat_map(|l| &l.contours)
                .map(|c| c.vertices.len())
                .sum();
            assert!(n <= MAX_POINTS);
            for v in icon
                .layers
                .iter()
                .flat_map(|l| &l.contours)
                .flat_map(|c| &c.vertices)
            {
                let lim = OUT_OF_RANGE_UNITS * 256;
                assert!(v.point.x.raw().abs() <= lim && v.point.y.raw().abs() <= lim);
            }
        }
        Err(e) => assert!(e.offset <= input.len(), "{e:?}"),
    }
}

#[test]
fn seeds_are_valid() {
    for s in SEEDS {
        parse(s.as_bytes()).unwrap();
    }
}

#[test]
fn mutated_icons_never_panic() {
    let mut rng = Rng::from_env(0x5_6f00);
    const ALPHABET: &[u8] = b"<>/=\"' MmLlHhVvCcSsQqTtAaZz0123456789.-+eE,#!?&;gpathrecl";
    for _ in 0..ITER {
        let mut b = SEEDS[rng.below(SEEDS.len() as u64) as usize]
            .as_bytes()
            .to_vec();
        for _ in 0..rng.range_i32(1, 8) {
            let len = b.len() as u64;
            let at = rng.below(len.max(1)) as usize;
            match rng.below(5) {
                0 => {
                    let i = at.min(b.len() - 1);
                    b[i] = ALPHABET[rng.below(ALPHABET.len() as u64) as usize];
                }
                1 => b.insert(at, ALPHABET[rng.below(ALPHABET.len() as u64) as usize]),
                2 => {
                    if b.len() > 1 {
                        b.remove(at.min(b.len() - 1));
                    }
                }
                3 => {
                    let end = (at + rng.below(40) as usize).min(b.len());
                    let chunk = b[at..end].to_vec();
                    let to = rng.below(b.len() as u64) as usize;
                    b.splice(to..to, chunk);
                }
                _ => {
                    let i = at.min(b.len() - 1);
                    b[i] = rng.next_u32() as u8;
                }
            }
        }
        check(&b);
    }
}

fn hostile_number(rng: &mut Rng) -> String {
    match rng.below(6) {
        0 => format!("{}", rng.hostile_i32()),
        1 => format!("{}e{}", rng.range_i32(-9, 9), rng.range_i32(-400, 400)),
        2 => format!(".{}", rng.below(1000)),
        3 => format!("{}.{}", rng.range_i32(-60, 60), rng.below(100)),
        4 => String::from(["0", "1", "-0", "1e", "--1", ".", "1..2"][rng.below(7) as usize]),
        _ => format!("{}", rng.range_i32(-100, 100)),
    }
}

#[test]
fn generated_path_data_never_panics() {
    let mut rng = Rng::from_env(0xd_a7a);
    for _ in 0..ITER {
        let mut d = String::new();
        for _ in 0..rng.range_i32(0, 12) {
            d.push(b"MmLlHhVvCcSsQqTtAaZz"[rng.below(20) as usize] as char);
            for _ in 0..rng.range_i32(0, 8) {
                d.push_str(&hostile_number(&mut rng));
                d.push([' ', ',', ' ', '-'][rng.below(4) as usize]);
            }
        }
        let text = format!(
            r#"<svg viewBox="0 0 48 48"><path d="{d}" stroke="black" stroke-width="{}" transform="rotate({} 3 4) scale({})"/></svg>"#,
            hostile_number(&mut rng),
            hostile_number(&mut rng),
            hostile_number(&mut rng)
        );
        check(text.as_bytes());
    }
}

#[test]
fn input_size_is_bounded() {
    let mut text = String::from(r#"<svg viewBox="0 0 48 48">"#);
    while text.len() <= MAX_INPUT {
        text.push_str("<!-- remplissage -->");
    }
    text.push_str("</svg>");
    assert_eq!(
        parse(text.as_bytes()).unwrap_err().kind,
        ErrorKind::TooLarge
    );
}

#[test]
fn nesting_depth_is_bounded() {
    let deep = |n: usize| {
        format!(
            r#"<svg viewBox="0 0 48 48">{}{}</svg>"#,
            "<g>".repeat(n),
            "</g>".repeat(n)
        )
    };
    assert!(parse(deep(MAX_DEPTH - 1).as_bytes()).is_ok());
    let e = parse(deep(MAX_DEPTH).as_bytes()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::TooDeep);
    assert_eq!(
        parse(deep(5000).as_bytes()).unwrap_err().kind,
        ErrorKind::TooDeep
    );
}

#[test]
fn element_count_is_bounded() {
    let many = |n: usize| format!(r#"<svg viewBox="0 0 48 48">{}</svg>"#, "<g/>".repeat(n));
    assert!(parse(many(MAX_ELEMENTS - 1).as_bytes()).is_ok());
    assert_eq!(
        parse(many(MAX_ELEMENTS).as_bytes()).unwrap_err().kind,
        ErrorKind::TooManyElements
    );
}

#[test]
fn point_count_is_bounded() {
    // Chaque cubique en boucle serrée donne beaucoup de points.
    let curve = "C48 0 0 48 48 48 C0 48 48 0 0 0 ";
    let d = format!("M0 0 {}", curve.repeat(200));
    let text =
        format!(r#"<svg viewBox="0 0 48 48" fill="none"><path d="{d}" stroke="black"/></svg>"#);
    assert!(text.len() < MAX_INPUT);
    assert_eq!(
        parse(text.as_bytes()).unwrap_err().kind,
        ErrorKind::TooManyPoints
    );
}

/// Plus petit nombre de boucles dont le chemin tracé tient dans la borne
/// et dont le double la dépasse (cherché sur l'hôte, vérifié sous Miri).
const LOOPS_AT_HALF: usize = 49;

#[test]
fn duplicated_layers_count_their_points_twice() {
    // Un chemin seul tient dans la borne, mais pas rempli et tracé.
    let curve = "C48 0 0 48 48 48 C0 48 48 0 0 0 ";
    let points = |k: usize, paint: &str| {
        let d = format!("M0 0 {}", curve.repeat(k));
        let text = format!(r#"<svg viewBox="0 0 48 48" fill="none"><path d="{d}" {paint}/></svg>"#);
        parse(text.as_bytes()).map(|i| {
            i.layers
                .iter()
                .flat_map(|l| &l.contours)
                .map(|c| c.vertices.len())
                .sum::<usize>()
        })
    };
    // Sous Miri, le nombre cherché sur l'hôte et ses deux voisins : mêmes
    // lectures, mêmes bornes, sans les centaines d'essais de la recherche.
    let k = if cfg!(miri) {
        LOOPS_AT_HALF
    } else {
        (1..400)
            .find(|&k| points(k, r#"stroke="black""#).is_ok_and(|n| 2 * n > MAX_POINTS))
            .unwrap()
    };
    assert_eq!(k, LOOPS_AT_HALF);
    assert!(points(k - 1, r#"stroke="black""#).is_ok_and(|n| 2 * n <= MAX_POINTS));
    assert!(points(k, r#"stroke="black""#).unwrap() <= MAX_POINTS);
    assert_eq!(
        points(k, r##"stroke="black" fill="#2F88FF""##)
            .unwrap_err()
            .kind,
        ErrorKind::TooManyPoints
    );
}

#[test]
fn truncations_of_a_valid_icon_never_panic() {
    let s = SEEDS[1].as_bytes();
    let step = if cfg!(miri) { 37 } else { 1 };
    for n in (0..s.len()).step_by(step) {
        check(&s[..n]);
    }
}
