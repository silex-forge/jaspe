//! Couleurs littérales (`parse_literal`) : un dessin d'essai à couleurs
//! fixes, lu tel quel, sans emplacement de couleur ; bornes et refus ; tout
//! logo versé dans `design/logo/` passe le lecteur.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss
)]

use jaspe_svg_subset::{ErrorKind, MAX_COLORS, parse, parse_literal};

/// Dessin d'essai : six polygones, cinq couleurs littérales (ancienne
/// icône du site, simple donnée de test, pas un logo).
const LOGO: &[u8] = include_bytes!("../../../tests/data/couleurs-litterales.svg");

fn lit(body: &str) -> Result<jaspe_svg_subset::Icon, ErrorKind> {
    parse_literal(
        format!(r#"<svg viewBox="0 0 32 32" xmlns="http://www.w3.org/2000/svg">{body}</svg>"#)
            .as_bytes(),
    )
    .map_err(|e| e.kind)
}

#[test]
fn a_literal_drawing_is_read_with_its_own_colors() {
    let icon = parse_literal(LOGO).unwrap();
    assert_eq!(icon.width.raw(), 32 * 256);
    assert_eq!(icon.height.raw(), 32 * 256);
    assert_eq!(
        icon.colors,
        vec![0x7B8187, 0xB0B7BD, 0x9CA2A8, 0x5E646A, 0xFFA838]
    );
    assert_eq!(icon.layers.len(), 6);
    let order: Vec<_> = icon.layers.iter().map(|l| l.color).collect();
    assert_eq!(
        order,
        [Some(0), Some(1), Some(2), Some(3), Some(4), Some(4)]
    );
    assert!(
        icon.layers
            .iter()
            .all(|l| l.contours.len() == 1 && l.contours[0].closed)
    );
    // Le sous-ensemble à gabarits refuse toujours ces couleurs.
    assert_eq!(parse(LOGO).map_err(|e| e.kind), Err(ErrorKind::BadPaint));
}

#[test]
fn template_icons_have_no_literal_color() {
    let icon =
        parse(br##"<svg viewBox="0 0 48 48"><rect width="4" height="4" fill="#2F88FF"/></svg>"##)
            .unwrap();
    assert!(icon.colors.is_empty());
    assert_eq!(icon.layers[0].color, None);
}

#[test]
fn literal_forms_are_parsed_and_merged() {
    let icon = lit(r##"<rect width="1" height="1" fill="#abc"/><rect width="1" height="1" fill="#AABBCC" stroke="black"/><rect width="1" height="1" fill="white"/><g fill="#000000"><rect width="1" height="1"/></g>"##).unwrap();
    assert_eq!(icon.colors, vec![0xAABBCC, 0x000000, 0xFFFFFF]);
    let order: Vec<_> = icon.layers.iter().map(|l| l.color).collect();
    assert_eq!(order, [Some(0), Some(0), Some(1), Some(2), Some(1)]);
    // Remplissage initial de SVG : noir.
    let icon = lit(r#"<rect width="1" height="1"/>"#).unwrap();
    assert_eq!(icon.colors, vec![0]);
}

#[test]
fn bad_literals_are_refused() {
    for bad in [
        "#ab",
        "#abcd",
        "#abcdefa",
        "#ggg",
        "red",
        "#",
        "rgb(1,2,3)",
        "#12345g",
        " #abc",
    ] {
        assert_eq!(
            lit(&format!(r#"<rect width="1" height="1" fill="{bad}"/>"#)).map(|_| ()),
            Err(ErrorKind::BadPaint),
            "{bad}"
        );
    }
}

#[test]
fn colors_are_bounded() {
    let body = |n: usize| {
        (0..n)
            .map(|i| format!(r##"<rect width="1" height="1" fill="#{i:06x}"/>"##))
            .collect::<String>()
    };
    assert_eq!(lit(&body(MAX_COLORS)).unwrap().colors.len(), MAX_COLORS);
    assert_eq!(
        lit(&body(MAX_COLORS + 1)).map(|_| ()),
        Err(ErrorKind::TooManyColors)
    );
    // Une couleur répétée ne compte qu'une fois.
    let same: String = (0..3 * MAX_COLORS)
        .map(|_| r##"<rect width="1" height="1" fill="#123456"/>"##)
        .collect();
    assert_eq!(lit(&same).unwrap().colors.len(), 1);
}

/// Les logos des pierres (`design/logo/*.svg`, un fichier par minéral,
/// charte § 5.7) passent tous le lecteur à couleurs littérales : un
/// fichier refusé, manquant ou en trop fait échouer ce test.
#[test]
fn every_stone_logo_is_accepted() {
    const STONES: [&str; 14] = [
        "ardoise",
        "basalte",
        "cornaline",
        "galet",
        "geode",
        "gres",
        "jaspe",
        "obsidienne",
        "onyx",
        "opale",
        "pyrite",
        "quartz",
        "silex",
        "tourmaline",
    ];
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../design/logo");
    let mut found: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "svg"))
        .map(|p| p.file_stem().unwrap().to_str().unwrap().to_string())
        .collect();
    found.sort();
    assert_eq!(found, STONES, "un fichier par pierre, ni plus ni moins");
    for s in STONES {
        let bytes = std::fs::read(dir.join(format!("{s}.svg"))).unwrap();
        let icon = parse_literal(&bytes).unwrap_or_else(|e| panic!("{s}.svg refusé : {e:?}"));
        assert!(
            !icon.layers.is_empty() && icon.layers.iter().all(|l| l.color.is_some()),
            "{s}"
        );
    }
}

/// Chaque pierre a son nom et son rôle (`design/logo/pierres.toml`, charte
/// 5.7) : une entrée par logo, ni plus ni moins, chacune avec ses clés de
/// catalogue (`pierre.<id>.nom`, `pierre.<id>.role`) et son texte source.
#[test]
fn every_stone_has_a_name_and_a_role() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../design/logo");
    let text = std::fs::read_to_string(dir.join("pierres.toml")).unwrap();
    let mut stones: Vec<String> = Vec::new();
    let mut fields: Vec<(String, String)> = Vec::new();
    let check = |id: &str, f: &[(String, String)]| {
        let get = |k: &str| f.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str());
        assert_eq!(
            get("cle_nom"),
            Some(format!("pierre.{id}.nom").as_str()),
            "{id}"
        );
        assert_eq!(
            get("cle_role"),
            Some(format!("pierre.{id}.role").as_str()),
            "{id}"
        );
        for k in ["nom", "role"] {
            assert!(get(k).is_some_and(|v| !v.trim().is_empty()), "{id} : {k}");
        }
    };
    for line in text.lines().map(str::trim) {
        if let Some(id) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            if let Some(prev) = stones.last() {
                check(prev, &fields);
            }
            stones.push(id.to_string());
            fields.clear();
        } else if let Some((k, v)) = line.split_once('=')
            && !line.starts_with('#')
        {
            fields.push((k.trim().to_string(), v.trim().trim_matches('"').to_string()));
        }
    }
    check(stones.last().unwrap(), &fields);
    let mut logos: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "svg"))
        .map(|p| p.file_stem().unwrap().to_str().unwrap().to_string())
        .collect();
    logos.sort();
    stones.sort();
    assert_eq!(stones, logos, "une entrée par logo, ni plus ni moins");
}
