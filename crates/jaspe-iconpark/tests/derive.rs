//! Dérivation des dessins IconPark (charte, § 5.2) : retouches déclarées
//! et règle du cœur, sur des dessins synthétiques et sur les 73 fichiers.

#![allow(dead_code)]

#[path = "../derive.rs"]
mod derive;

use derive::{Bounds, Drawing, Element, Retouch, derive, heart_rule, parse_retouches, retouch};
use std::path::PathBuf;

const HEAD: &str = r#"<svg width="48" height="48" viewBox="0 0 48 48" fill="none" xmlns="http://www.w3.org/2000/svg">"#;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn icon_files() -> Vec<(String, String)> {
    let base = root().join("assets/icons/iconpark");
    let mut out = Vec::new();
    for dir in std::fs::read_dir(&base).unwrap() {
        let dir = dir.unwrap().path();
        if !dir.is_dir() {
            continue;
        }
        for f in std::fs::read_dir(&dir).unwrap() {
            let f = f.unwrap().path();
            if f.extension().is_some_and(|x| x == "svg") {
                let key = format!(
                    "{}/{}",
                    dir.file_name().unwrap().to_str().unwrap(),
                    f.file_stem().unwrap().to_str().unwrap()
                );
                out.push((key, std::fs::read_to_string(&f).unwrap()));
            }
        }
    }
    out.sort();
    out
}

fn retouches() -> Vec<(String, Retouch)> {
    let text = std::fs::read_to_string(root().join("design/outils/retouches.toml")).unwrap();
    parse_retouches(&text).unwrap()
}

fn drawing(body: &str) -> Drawing {
    Drawing::parse(&format!("{HEAD}\n{body}\n</svg>")).unwrap()
}

/// Boîtes déclarées à la main : `data-b="x0 y0 x1 y1"` (attribut de test).
fn test_bounds(e: &Element) -> Option<Bounds> {
    let v = &e.attrs.iter().find(|(n, _)| n == "data-b")?.1;
    let n: Vec<f64> = v.split(' ').map(|t| t.parse().unwrap()).collect();
    Some((n[0], n[1], n[2], n[3]))
}

fn attr<'a>(e: &'a Element, name: &str) -> &'a str {
    &e.attrs.iter().find(|(n, _)| n == name).unwrap().1
}

#[test]
#[cfg_attr(
    miri,
    ignore = "les 73 dessins : lent sous Miri ; build.rs les dérive tous à chaque construction"
)]
fn every_icon_round_trips_through_the_subset() {
    let files = icon_files();
    assert_eq!(files.len(), 73);
    for (name, svg) in &files {
        let d = Drawing::parse(svg).unwrap();
        assert!(!d.elements.is_empty(), "{name}");
        let a = jaspe_svg_subset::parse(svg.as_bytes()).unwrap();
        let b = jaspe_svg_subset::parse(d.to_svg().as_bytes()).unwrap();
        assert_eq!(a, b, "{name} : réécriture différente");
    }
}

#[test]
fn retouches_file_is_read() {
    let r = retouches();
    let names: Vec<&str> = r.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "Office/folder-open",
            "Office/notepad",
            "Office/picture",
            "Office/file-zip",
            "Music/voice",
            "Travel/earth",
            "Build/great-wall",
            "Hardware/dashboard-one"
        ]
    );
    let zip = &r[3].1;
    assert_eq!(zip.fill, [(4, 'B')]);
    assert_eq!(zip.stroke, [(5, 'C'), (6, 'C'), (7, 'C'), (8, 'C')]);
    assert_eq!(zip.add.len(), 1);
    assert_eq!(zip.add[0].0, 0);
    assert_eq!(attr(&zip.add[0].1, "fill"), "#43CCF8");
    let notepad = &r[1].1;
    assert_eq!(notepad.add.len(), 2);
    let line = &notepad.add[0].1;
    assert_eq!(line.tag, "path");
    assert_eq!(attr(line, "d"), "M17 24H33");
    assert_eq!(attr(line, "stroke"), "white");
    assert_eq!(attr(line, "stroke-width"), "4");
    assert_eq!(attr(line, "stroke-linecap"), "round");
    let wall = &r[6].1;
    assert_eq!(attr(&wall.add[0].1, "width"), "36");
}

#[test]
fn malformed_retouches_are_errors() {
    for bad in [
        "[icone.\"a\"]\nremplir = { \"0\" = \"E\" }",
        "[icone.\"a\"]\nremplir = { \"x\" = \"B\" }",
        "[icone.\"a\"]\nremplir = { \"0\" = \"B\"",
        "[icone.\"a\"]\najouter = [ { avant = 0, balise = \"script\" } ]",
        "[icone.\"a\"]\najouter = [ { balise = \"path\", d = \"M0 0\" } ]",
        "[icone.\"a\"]\nautre = 1",
        "[autre]\nx = 1",
        "[icone.\"a\"]\n[icone.\"a\"]",
        "[icone.\"a\"]\nremplir = { \"0\" = \"B }",
    ] {
        assert!(parse_retouches(bad).is_err(), "accepté : {bad}");
    }
    assert_eq!(parse_retouches("# rien\n").unwrap(), []);
}

#[test]
fn retouch_fills_strokes_and_inserts_at_original_indices() {
    let d = drawing(
        r##"<path d="M1 1" stroke="black"/>
<path d="M2 2" stroke="black"/>
<path d="M3 3" fill="#2F88FF"/>"##,
    );
    let text = r#"[icone."x"]
remplir = { "1" = "D" }
tracer = { "2" = "C" }
ajouter = [ { avant = 2, balise = "path", d = "M9 9", stroke = "C" },
            { avant = 2, balise = "path", d = "M8 8", stroke = "C" },
            { avant = 0, balise = "rect", x = 1, y = 2, width = 3, height = 4, fill = "B" },
            { avant = 3, balise = "path", d = "M7 7", stroke = "A" } ]"#;
    let r = &parse_retouches(text).unwrap()[0].1;
    let out = retouch(&d, r).unwrap();
    let ds: Vec<&str> = out
        .elements
        .iter()
        .map(|e| {
            e.attrs
                .iter()
                .find(|(n, _)| n == "d" || n == "x")
                .unwrap()
                .1
                .as_str()
        })
        .collect();
    assert_eq!(ds, ["1", "M1 1", "M2 2", "M9 9", "M8 8", "M3 3", "M7 7"]);
    assert_eq!(attr(&out.elements[2], "fill"), "#43CCF8");
    assert_eq!(attr(&out.elements[5], "stroke"), "white");
    assert_eq!(attr(&out.elements[5], "fill"), "#2F88FF");
    let far = Retouch {
        fill: vec![(3, 'B')],
        ..Retouch::default()
    };
    assert!(retouch(&d, &far).is_err());
    let far_add = Retouch {
        add: vec![(4, out.elements[0].clone())],
        ..Retouch::default()
    };
    assert!(retouch(&d, &far_add).is_err());
    let end = Retouch {
        add: vec![(3, out.elements[0].clone())],
        ..Retouch::default()
    };
    assert_eq!(retouch(&d, &end).unwrap().elements.len(), 4);
}

#[test]
fn heart_rule_puts_a_plate_under_each_group() {
    let d = drawing(
        r##"<rect x="4" y="4" width="40" height="40" fill="#2F88FF" stroke="black" data-b="4 4 44 44"/>
<path d="L" stroke="white" data-b="16 14 32 14"/>
<path d="L" stroke="white" data-b="16 18 26 18"/>
<path d="L" stroke="white" data-b="8 36 30 36"/>
<path d="L" stroke="white" data-b="40 40 41 41"/>"##,
    );
    let out = heart_rule(&d, test_bounds).unwrap();
    let plates: Vec<(usize, &Element)> = out
        .elements
        .iter()
        .enumerate()
        .filter(|(_, e)| e.tag == "rect" && attr(e, "fill") == "#43CCF8")
        .collect();
    // Deux groupes : (14, 18) réunis à moins de 6 unités ; (36) seul.
    // Le petit trait du coin donnerait une plaque de 2 × 2 : abandonnée.
    assert_eq!(plates.len(), 2, "{out:#?}");
    let geo =
        |e: &Element| ["x", "y", "width", "height"].map(|n| attr(e, n).parse::<f64>().unwrap());
    // Débord de 4 unités autour du groupe.
    assert_eq!(plates[0].0, 1, "posée sous le premier trait du groupe");
    assert_eq!(geo(plates[0].1), [12.0, 10.0, 24.0, 12.0]);
    // Tenue à 3 unités du bord du corps (x ≥ 7).
    assert_eq!(geo(plates[1].1), [7.0, 32.0, 27.0, 8.0]);
    assert_eq!(out.slots(), "ABCD");
}

#[test]
fn heart_rule_needs_a_host_and_skips_drawings_with_a_heart() {
    let with_heart = drawing(
        r##"<rect x="4" y="4" width="40" height="40" fill="#2F88FF" data-b="4 4 44 44"/>
<circle cx="24" cy="24" r="4" fill="#43CCF8" data-b="20 20 28 28"/>
<path d="L" stroke="white" data-b="16 14 32 14"/>"##,
    );
    assert_eq!(heart_rule(&with_heart, test_bounds).unwrap(), with_heart);
    // Groupe hors de tout corps : pas de plaque.
    let outside = drawing(
        r##"<rect x="4" y="4" width="10" height="10" fill="#2F88FF" data-b="4 4 14 14"/>
<path d="L" stroke="white" data-b="20 30 40 30"/>"##,
    );
    assert_eq!(heart_rule(&outside, test_bounds).unwrap(), outside);
    // Le plus petit corps qui contient le centre du groupe est l'hôte.
    let nested = drawing(
        r##"<rect fill="#2F88FF" data-b="0 0 48 48"/>
<rect fill="#2F88FF" data-b="10 10 38 38"/>
<path d="L" stroke="white" data-b="12 24 36 24"/>"##,
    );
    let out = heart_rule(&nested, test_bounds).unwrap();
    let p = &out.elements[2];
    assert_eq!(attr(p, "x"), "13");
    assert_eq!(attr(p, "width"), "22");
}

/// Icônes que la NOTICE dit retouchées ou couvertes par la règle du cœur :
/// toutes portent après dérivation les trois couleurs du schéma (B, C, D).
const TRICHROME: &[&str] = &[
    "Office/folder-open",
    "Office/notepad",
    "Office/picture",
    "Office/file-zip",
    "Music/voice",
    "Travel/earth",
    "Build/great-wall",
    "Office/folder-close",
    "Office/folder-code",
    "Office/file-text",
    "Office/file-code",
    "Office/box",
    "Office/file-cabinet",
    "Others/terminal",
    "Hardware/server",
    "Hardware/router",
];

#[test]
#[cfg_attr(
    miri,
    ignore = "les 73 dessins : lent sous Miri ; build.rs les dérive tous à chaque construction"
)]
fn notice_icons_end_up_trichrome() {
    let r = retouches();
    let files = icon_files();
    for name in TRICHROME {
        let (_, svg) = files
            .iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("{name} absente"));
        let rt = r.iter().find(|(n, _)| n == name).map(|(_, r)| r);
        let d = derive(svg, rt).unwrap();
        let slots = d.slots();
        assert!(
            slots.contains('B') && slots.contains('C') && slots.contains('D'),
            "{name} : {slots}"
        );
        jaspe_svg_subset::parse(d.to_svg().as_bytes()).unwrap();
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "les 73 dessins : lent sous Miri ; build.rs les dérive tous à chaque construction"
)]
fn rule_only_icons_get_plates_and_hearted_icons_are_untouched() {
    let r = retouches();
    let mut plated = Vec::new();
    for (name, svg) in icon_files() {
        let original = Drawing::parse(&svg).unwrap();
        let rt = r.iter().find(|(n, _)| *n == name).map(|(_, r)| r);
        let d = derive(&svg, rt).unwrap();
        if rt.is_none() && d != original {
            plated.push(name.clone());
        }
        if rt.is_none() && original.slots().contains('D') {
            assert_eq!(d, original, "{name} a un cœur d'origine");
        }
    }
    for name in &TRICHROME[7..] {
        assert!(plated.iter().any(|p| p == name), "{name} sans plaque");
    }
}
