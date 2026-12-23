//! Jetons de thème : valeurs lues de `tokens.toml` et contrastes WCAG AA
//! des couples de la charte (2.6), pour chaque schéma et chaque thème.
#![allow(clippy::cast_precision_loss)]

use std::collections::HashMap;
use std::sync::OnceLock;

use jaspe_theme::{
    AppPalette, EffectPrefs, Effects, Rgb, Scheme, Theme, Token, app_palette, data_palette, font,
    height, pan, space, strate, stroke, terminal_palette,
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

/// Couleur `key` de la table `[table]` de `design/tokens.toml`, lue telle
/// qu'écrite (`key = "#RRGGBB"`) : les attentes suivent les jetons, aucune
/// valeur n'est recopiée ici. Le fichier est lu une fois : le relire et le
/// parcourir à chaque jeton coûtait jusqu'à 352 s sous Miri chargé.
fn token(table: &str, key: &str) -> Rgb {
    static TOKENS: OnceLock<HashMap<(String, String), String>> = OnceLock::new();
    let tokens = TOKENS.get_or_init(|| {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.toml");
        let text = std::fs::read_to_string(path).unwrap();
        let mut table = "";
        let mut out = HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                table = name;
            } else if let Some((k, v)) = line.split_once('=') {
                let v = v.trim().trim_matches('"').trim_start_matches('#');
                out.insert((table.to_owned(), k.trim().to_owned()), v.to_owned());
            }
        }
        out
    });
    let hex = tokens
        .get(&(table.to_owned(), key.to_owned()))
        .unwrap_or_else(|| panic!("[{table}] {key} absent de tokens.toml"));
    Rgb::from_hex(u32::from_str_radix(hex, 16).unwrap())
}

#[test]
fn values_come_from_tokens_toml() {
    let p = app_palette(Scheme::Galet, Theme::Dark);
    assert_eq!(p.bureau, token("theme.sombre.neutre", "bureau"));
    assert_eq!(p.strate, token("theme.sombre.neutre", "strate"));
    assert_eq!(p.accent, token("schema.galet.sombre", "accent"));
    assert_eq!(p.danger, token("theme.sombre.etat", "danger"));
    assert_eq!(
        app_palette(Scheme::Galet, Theme::Light).bureau,
        token("theme.clair.neutre", "bureau")
    );
    for scheme in Scheme::ALL {
        for (theme, t) in [(Theme::Dark, "sombre"), (Theme::Light, "clair")] {
            let p = app_palette(scheme, theme);
            let table = format!("schema.{}.{t}", scheme.id());
            for (k, v) in [
                ("accent", p.accent),
                ("encre", p.encre),
                ("focus", p.focus),
                ("selection", p.selection),
                ("icone_encre", p.icone_encre),
                ("icone_1", p.icone_1),
                ("icone_2", p.icone_2),
                ("icone_3", p.icone_3),
            ] {
                assert_eq!(v, token(&table, k), "{table} {k}");
            }
        }
    }
    assert_eq!(Rgb::from_hex(0x12_3456).argb(), 0xff12_3456);
    assert_eq!(Scheme::DEFAULT, Scheme::Galet);
    assert_eq!(Theme::DEFAULT, Theme::Dark);
    assert_eq!(Scheme::ALL.len(), 6);
    assert_eq!(Scheme::Geode.name(), "Géode");
    assert_eq!(Scheme::Geode.id(), "geode");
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
    // Charte 2.6 : `texte` / `bureau` = 14,63 (sombre) et 10,95 (clair).
    let d = app_palette(Scheme::DEFAULT, Theme::Dark);
    let l = app_palette(Scheme::DEFAULT, Theme::Light);
    assert!((contrast(d.texte, d.bureau) - 14.63).abs() < 0.006);
    assert!((contrast(l.texte, l.bureau) - 10.95).abs() < 0.006);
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

/// Charte 2.6, « Couples interdits » (relecture 3, S2) : le contour des
/// contrôles ne tient pas 3:1 sur le bureau en thème clair (2,67:1). La
/// charte interdit donc ce couple ; ce test tient les deux moitiés de la
/// règle. Le contour tient 3:1 sur chaque fond qui porte un contrôle, dans
/// les douze palettes ; et l'interdit reste justifié : le jour où le
/// couple tient partout, il faut le retirer de la charte et d'ici.
#[test]
fn forbidden_pairs_stay_forbidden_for_a_reason() {
    let mut worst_on_desk = f64::MAX;
    for scheme in Scheme::ALL {
        for theme in Theme::ALL {
            let p = app_palette(scheme, theme);
            let outline = p.get(Token::BordureForte);
            for carrier in [Token::Surface, Token::Champ, Token::Eleve, Token::Systeme] {
                let c = contrast(outline, p.get(carrier));
                assert!(
                    c >= 3.0,
                    "{}/{} : bordure_forte sur {carrier:?} = {c:.2}",
                    scheme.id(),
                    theme.id()
                );
            }
            worst_on_desk = worst_on_desk.min(contrast(outline, p.get(Token::Bureau)));
            // Ce que la charte permet sur le bureau tient son seuil.
            assert!(contrast(p.get(Token::Texte), p.get(Token::Bureau)) >= 4.5);
            assert!(contrast(p.get(Token::Encre), p.get(Token::Bureau)) >= 3.0);
        }
    }
    assert!(
        worst_on_desk < 3.0,
        "bordure_forte tient {worst_on_desk:.2} sur le bureau partout : l'interdit n'a plus lieu d'être"
    );
}

#[cfg(feature = "system")]
#[test]
fn system_palette_adds_the_system_frame() {
    use jaspe_theme::system_palette;
    let s = system_palette(Scheme::Ardoise, Theme::Dark);
    assert_eq!(s.app, app_palette(Scheme::Ardoise, Theme::Dark));
    assert_ne!(s.cadre_systeme, s.app.surface);
}

#[test]
fn tokens_name_every_palette_field() {
    // Un jeton par champ de la palette d'application, dans l'ordre, et
    // `get` lit le bon champ : les listes d'affichage ne portent que des
    // jetons, la couleur se choisit au dessin.
    let p = app_palette(Scheme::Galet, Theme::Dark);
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

#[test]
fn effects_come_from_the_effect_tokens() {
    let e = Effects::derive(Theme::Dark, EffectPrefs::default());
    assert_eq!((e.blur_menu, e.blur_panel), (12, 16));
    assert_eq!(e.frost_opacity, 230);
    assert_eq!(e.shadow, (8, 4, 115));
    assert_eq!(e.durations, (80, 120));
    assert_eq!(e.open_scale, 980);
    assert_eq!(e.curve, [0, 0, 580, 1000]);
    assert_eq!(
        Effects::derive(Theme::Light, EffectPrefs::default())
            .shadow
            .2,
        64
    );
    // Une surface givrée reste une cible : son opacité dépasse le seuil
    // sous lequel les clics passent au travers.
    assert!(e.frost_opacity >= e.input_opacity_min);
    assert!(e.blur_panel <= jaspe_theme::effects::FLOU_RAYON_MAX);
}

#[test]
fn reduced_preferences_turn_the_effects_off() {
    for theme in Theme::ALL {
        let full = Effects::derive(theme, EffectPrefs::default());
        let opaque = Effects::derive(
            theme,
            EffectPrefs {
                reduce_transparency: true,
                reduce_motion: false,
            },
        );
        assert_eq!((opaque.blur_menu, opaque.blur_panel), (0, 0));
        assert_eq!(opaque.frost_opacity, 255);
        assert_eq!(opaque.shadow, (0, 0, 0));
        assert_eq!(opaque.durations, full.durations, "mouvement gardé");
        let still = Effects::derive(
            theme,
            EffectPrefs {
                reduce_transparency: false,
                reduce_motion: true,
            },
        );
        assert_eq!(still.durations, (0, 0));
        assert_eq!(
            (still.tilt_max, still.press_depth, still.open_scale),
            (0, 0, 1000)
        );
        assert_eq!(still.frost_opacity, full.frost_opacity, "verre gardé");
    }
}

/// Texte sur le verre givré, au pire : la teinte `eleve` à l'opacité du
/// givre sur un fond noir et sur un fond blanc (mélange en sRGB encodé,
/// comme le rastériseur). Texte et texte doux gardent 4,5:1 dans les douze
/// palettes, quoi qu'il y ait derrière.
#[test]
fn text_on_frost_keeps_its_contrast_over_any_background() {
    let mix = |fg: Rgb, bg: u8, a: u8| {
        let m = |c: u8| {
            (u32::from(c) * u32::from(a) + u32::from(bg) * (255 - u32::from(a)) + 127) / 255
        };
        Rgb::from_hex((m(fg.r()) << 16) | (m(fg.g()) << 8) | m(fg.b()))
    };
    let mut failures = Vec::new();
    for scheme in Scheme::ALL {
        for theme in Theme::ALL {
            let p = app_palette(scheme, theme);
            let a = Effects::derive(theme, EffectPrefs::default()).frost_opacity;
            for bg in [0u8, 255] {
                let glass = mix(p.eleve, bg, a);
                for (name, fg) in [("texte", p.texte), ("texte_doux", p.texte_doux)] {
                    let c = contrast(fg, glass);
                    if c < 4.5 {
                        failures.push(format!(
                            "{}/{} {name} sur givre ({bg}) : {c:.2}",
                            scheme.id(),
                            theme.id()
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Palette du terminal (charte 2.5) : fond, texte et les seize couleurs
/// ANSI dans l'ordre des index 0 à 15, lus de `[theme.<thème>.terminal]`.
#[test]
fn terminal_palette_comes_from_tokens_toml() {
    const ANSI: [&str; 8] = [
        "noir", "rouge", "vert", "jaune", "bleu", "magenta", "cyan", "blanc",
    ];
    for (theme, name) in [(Theme::Dark, "sombre"), (Theme::Light, "clair")] {
        let table = format!("theme.{name}.terminal");
        let p = terminal_palette(theme);
        assert_eq!(p.background, token(&table, "fond"));
        assert_eq!(p.foreground, token(&table, "texte"));
        for (i, color) in ANSI.iter().enumerate() {
            assert_eq!(p.ansi[i], token(&table, color), "{name} {color}");
            assert_eq!(
                p.ansi[i + 8],
                token(&table, &format!("{color}_vif")),
                "{name} {color}_vif"
            );
        }
        // Le texte se lit sur le fond (charte 2.6 : 4,5:1 au moins).
        assert!(contrast(p.foreground, p.background) >= 4.5);
    }
}

/// Couleurs de données (charte 2.5b) : lues de `[theme.<thème>.donnees]`
/// dans l'ordre, chacune tient 3:1 sur la surface et sur les cartes, et
/// deux d'entre elles ne se confondent pas.
#[test]
fn data_palette_comes_from_tokens_toml_and_is_readable() {
    const NAMES: [&str; 8] = [
        "bleu", "violet", "sarcelle", "orange", "rose", "vert", "ambre", "ardoise",
    ];
    for (theme, name) in [(Theme::Dark, "sombre"), (Theme::Light, "clair")] {
        let table = format!("theme.{name}.donnees");
        let neutral = format!("theme.{name}.neutre");
        let colors = data_palette(theme).colors;
        for (i, color) in NAMES.iter().enumerate() {
            assert_eq!(colors[i], token(&table, color), "{name} {color}");
            for ground in ["surface", "champ"] {
                assert!(
                    contrast(colors[i], token(&neutral, ground)) >= 3.0,
                    "{name} {color} sur {ground}"
                );
            }
        }
        for (i, a) in colors.iter().enumerate() {
            for b in &colors[i + 1..] {
                assert_ne!(a, b, "{name} : deux couleurs de données identiques");
            }
        }
    }
}
