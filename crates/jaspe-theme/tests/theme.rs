//! Jetons de thème : valeurs lues de `tokens.toml` et contrastes WCAG AA
//! des couples de la charte (2.6), pour chaque schéma et chaque thème.
#![allow(clippy::cast_precision_loss)]

use jaspe_theme::{
    AppPalette, Rgb, Scheme, Theme, Token, app_palette, font, height, pan, space, strate, stroke,
};

/// Luminance relative WCAG 2.1 d'une couleur sRGB.
fn luminance(c: Rgb) -> f64 {
    let lin = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.040_45 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// Rapport de contraste WCAG (1 à 21).
fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[test]
fn values_come_from_tokens_toml() {
    let p = app_palette(Scheme::Etincelle, Theme::Dark);
    assert_eq!(p.bureau, Rgb::from_hex(0x18_1c21));
    assert_eq!(p.strate, Rgb::from_hex(0x08_0d11));
    assert_eq!(p.accent, Rgb::from_hex(0xff_a838));
    assert_eq!(p.danger, Rgb::from_hex(0xf5_827b));
    assert_eq!(
        app_palette(Scheme::Etincelle, Theme::Light).bureau,
        Rgb::from_hex(0xcd_d0d2)
    );
    assert_eq!(
        app_palette(Scheme::Lapis, Theme::Dark).accent,
        Rgb::from_hex(0x9d_bdff)
    );
    assert_eq!(Rgb::from_hex(0x12_3456).argb(), 0xff12_3456);
    assert_eq!(Scheme::DEFAULT, Scheme::Etincelle);
    assert_eq!(Theme::DEFAULT, Theme::Dark);
    assert_eq!(Scheme::ALL.len(), 6);
    assert_eq!(Scheme::Amethyste.name(), "Améthyste");
    assert_eq!(Scheme::Amethyste.id(), "amethyste");
    assert_eq!(Theme::Light.id(), "clair");
}

#[test]
fn metrics_come_from_tokens_toml() {
    assert_eq!((space::UNITE, space::XS, space::XXXL), (4, 4, 48));
    assert_eq!(
        (stroke::BORDURE, stroke::FOCUS, stroke::MARQUE_SELECTION),
        (1, 2, 3)
    );
    assert_eq!(
        (pan::FENETRE, pan::SURFACE_FLOTTANTE, pan::CONTROLE),
        (6, 4, 2)
    );
    assert_eq!((strate::FENETRE, strate::SURFACE_FLOTTANTE), (4, 2));
    assert_eq!((height::BARRE_TITRE, height::CONTROLE), (36, 32));
}

#[test]
fn contrast_formula_matches_the_charter_measurements() {
    // Charte 2.6 : `texte` / `bureau` = 14,63 (sombre) et 10,91 (clair).
    let d = app_palette(Scheme::DEFAULT, Theme::Dark);
    let l = app_palette(Scheme::DEFAULT, Theme::Light);
    assert!((contrast(d.texte, d.bureau) - 14.63).abs() < 0.006);
    assert!((contrast(l.texte, l.bureau) - 10.91).abs() < 0.006);
}

type Pair = (&'static str, fn(&AppPalette) -> (Rgb, Rgb), f64);

/// Couples de la charte 2.6 et leurs seuils (4,5:1 texte, 3:1 contours et
/// éléments graphiques).
const PAIRS: &[Pair] = &[
    ("texte/bureau", |p| (p.texte, p.bureau), 4.5),
    ("texte/surface", |p| (p.texte, p.surface), 4.5),
    ("texte/champ", |p| (p.texte, p.champ), 4.5),
    ("texte/eleve", |p| (p.texte, p.eleve), 4.5),
    ("texte/survol", |p| (p.texte, p.survol), 4.5),
    ("texte/systeme", |p| (p.texte, p.systeme), 4.5),
    ("texte_doux/surface", |p| (p.texte_doux, p.surface), 4.5),
    ("texte_doux/champ", |p| (p.texte_doux, p.champ), 4.5),
    ("texte_doux/systeme", |p| (p.texte_doux, p.systeme), 4.5),
    ("texte_doux/survol", |p| (p.texte_doux, p.survol), 4.5),
    (
        "bordure_forte/surface",
        |p| (p.bordure_forte, p.surface),
        3.0,
    ),
    ("bordure_forte/champ", |p| (p.bordure_forte, p.champ), 3.0),
    (
        "bordure_forte/systeme",
        |p| (p.bordure_forte, p.systeme),
        3.0,
    ),
    ("danger/surface", |p| (p.danger, p.surface), 4.5),
    ("danger/champ", |p| (p.danger, p.champ), 4.5),
    ("sur_danger/danger", |p| (p.sur_danger, p.danger), 4.5),
    ("sur_accent/accent", |p| (p.sur_accent, p.accent), 4.5),
    ("encre/surface", |p| (p.encre, p.surface), 4.5),
    ("encre/systeme", |p| (p.encre, p.systeme), 4.5),
    ("encre/bureau", |p| (p.encre, p.bureau), 3.0),
    ("texte/selection", |p| (p.texte, p.selection), 4.5),
    ("encre/selection", |p| (p.encre, p.selection), 3.0),
    // Menus : élément destructif et raccourci sur l'élément courant,
    // liseré de l'élément courant sur la surface du menu.
    ("danger/selection", |p| (p.danger, p.selection), 4.5),
    ("texte_doux/selection", |p| (p.texte_doux, p.selection), 4.5),
    ("encre/eleve", |p| (p.encre, p.eleve), 3.0),
    ("texte_doux/eleve", |p| (p.texte_doux, p.eleve), 4.5),
    ("danger/eleve", |p| (p.danger, p.eleve), 4.5),
];

#[test]
fn every_charter_pair_meets_wcag_aa_in_every_scheme_and_theme() {
    let mut failures = Vec::new();
    for scheme in Scheme::ALL {
        for theme in Theme::ALL {
            let p = app_palette(scheme, theme);
            for (name, pick, min) in PAIRS {
                let (fg, bg) = pick(&p);
                let c = contrast(fg, bg);
                if c < *min {
                    failures.push(format!(
                        "{}/{} {name} : {c:.2} < {min}",
                        scheme.id(),
                        theme.id()
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "contrastes insuffisants :\n{}",
        failures.join("\n")
    );
}

#[cfg(feature = "system")]
#[test]
fn system_palette_adds_the_system_frame() {
    use jaspe_theme::system_palette;
    let s = system_palette(Scheme::Lapis, Theme::Dark);
    assert_eq!(s.app, app_palette(Scheme::Lapis, Theme::Dark));
    assert_ne!(s.cadre_systeme, s.app.surface);
}

#[test]
fn tokens_name_every_palette_field() {
    // Un jeton par champ de la palette d'application, dans l'ordre, et
    // `get` lit le bon champ : les listes d'affichage ne portent que des
    // jetons, la couleur se choisit au dessin.
    let p = app_palette(Scheme::Etincelle, Theme::Dark);
    assert_eq!(p.get(Token::Surface), p.surface);
    assert_eq!(p.get(Token::TexteDoux), p.texte_doux);
    assert_eq!(p.get(Token::Focus), p.focus);
    assert_eq!(p.get(Token::SurAccent), p.sur_accent);
    assert_eq!(
        (Token::TexteDoux.name(), Token::Icone1.name()),
        ("texte_doux", "icone_1")
    );
    let mut names: Vec<&str> = Token::ALL.iter().map(|t| t.name()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), Token::ALL.len(), "noms distincts");
    assert!(
        !names.contains(&"cadre_systeme"),
        "le cadre système n'est pas un jeton d'application"
    );
}

#[test]
fn type_scale_comes_from_tokens_toml() {
    let t = |f: font::Type| (f.size, f.line_height, f.weight);
    assert_eq!(t(font::CORPS), (14, 20, 400));
    assert_eq!(t(font::CORPS_FORT), (14, 20, 600));
    assert_eq!(t(font::LEGENDE), (12, 16, 400));
    assert_eq!(t(font::TITRE), (16, 24, 600));
    assert_eq!(t(font::ENTETE), (20, 28, 600));
    assert_eq!(t(font::AFFICHAGE), (28, 36, 600));
    assert_eq!(t(font::CODE), (13, 20, 400));
    assert_eq!(t(font::CODE_PETIT), (12, 16, 400));
}
