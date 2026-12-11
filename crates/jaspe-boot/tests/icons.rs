//! Icônes de tête des entrées du menu de démarrage : jeu fermé pré-rendu
//! depuis ses fichiers sources (empreinte figée), « autre système »
//! d'IconPark, logo de Silex, alignement,
//! menu sans icône identique, rendu incrémental, régime établi, contrastes
//! dans les douze palettes, images de référence (les deux sources).
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use jaspe_boot::{BootIcon, BootMenu, GopFormat, ICON_SOURCES_FNV, Key};
use jaspe_geom::Size;
use jaspe_testkit::{Pnm, PnmKind, assert_digest};
use jaspe_theme::{Rgb, Scheme, Theme, Token, app_palette};
use jaspe_ui::Item;

const ENTRIES: [&str; 4] = [
    "Silex",
    "Silex (sans échec)",
    "Windows Boot Manager",
    "Console UEFI",
];

/// Source du texte de cette construction.
#[cfg(feature = "engine")]
mod source {
    const ATKINSON: &[u8] =
        include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
    pub const NAME: &str = "moteur";

    pub struct Fonts {
        regular: Vec<jaspe_text::Font<'static>>,
        strong: Vec<jaspe_text::Font<'static>>,
    }

    impl Fonts {
        pub fn new() -> Self {
            let f = jaspe_text::Font::parse(ATKINSON).unwrap();
            Self {
                regular: vec![f.with_weight(400)],
                strong: vec![f.with_weight(600)],
            }
        }

        pub fn get(&self) -> jaspe_ui::Fonts<'_, 'static> {
            jaspe_ui::Fonts {
                regular: &self.regular,
                strong: &self.strong,
            }
        }
    }
}

#[cfg(not(feature = "engine"))]
mod source {
    pub const NAME: &str = "atlas";

    pub struct Fonts;

    impl Fonts {
        pub const fn new() -> Self {
            Self
        }

        pub const fn get(&self) -> jaspe_ui::Fonts<'static, 'static> {
            jaspe_ui::Fonts {
                atlas: &jaspe_atlas::BOOT,
            }
        }
    }
}

use source::Fonts;

// Sous Miri, un écran à peine plus grand que le panneau.
const W: u32 = if cfg!(miri) { 544 } else { 640 };
const H: u32 = if cfg!(miri) { 232 } else { 400 };

/// Icônes des entrées : Silex, Silex, autre système, aucune.
const ICONS: [Option<BootIcon>; 4] = [
    Some(BootIcon::Silex),
    Some(BootIcon::Silex),
    Some(BootIcon::OtherSystem),
    None,
];

/// Racine du dépôt.
fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Le logo de Silex est-il versé (`design/logo/silex.svg`) ?
fn logo_delivered() -> bool {
    root().join("design/logo/silex.svg").exists()
}

fn menu<'f>(
    fonts: &'f Fonts,
    theme: Theme,
    icons: &[Option<BootIcon>],
    seconds: u32,
) -> BootMenu<'f, 'static> {
    BootMenu::with_icons(
        fonts.get(),
        &ENTRIES,
        icons,
        0,
        seconds,
        Size::new(W, H),
        app_palette(Scheme::Etincelle, theme),
    )
    .unwrap()
}

fn plain<'f>(fonts: &'f Fonts, theme: Theme) -> BootMenu<'f, 'static> {
    BootMenu::new(
        fonts.get(),
        &ENTRIES,
        0,
        5,
        Size::new(W, H),
        app_palette(Scheme::Etincelle, theme),
    )
    .unwrap()
}

fn shot(m: &mut BootMenu<'_, '_>) -> Vec<u32> {
    let mut out = screen();
    m.render(&mut out, W as usize, GopFormat::Bgrx).unwrap();
    out
}

/// Écran entier en PPM.
fn pnm(px: &[u32]) -> Pnm {
    let mut out = Pnm::new(PnmKind::Rgb, W as usize, H as usize);
    for (i, p) in px.iter().enumerate() {
        out.data[i * 3..i * 3 + 3].copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    out
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Luminance relative de WCAG 2.
fn luminance(c: Rgb) -> f64 {
    let lin = |v: u8| {
        let x = f64::from(v) / 255.0;
        if x <= 0.040_45 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

fn screen() -> Vec<u32> {
    vec![0xdead_beef; (W * H) as usize]
}

/// Le jeu pré-rendu vient des fichiers sources du dépôt (les tables sont
/// régénérées à chaque construction), et ces fichiers sont ceux dont les
/// images de référence ont été relues : un fichier source modifié (le logo
/// retouché) fait échouer ce test jusqu'à `design/outils/regenerer-logos.sh`,
/// qui réécrit cette empreinte (`tests/ref/boot_icones_sources.txt`), les
/// références et les captures d'une seule commande.
#[test]
fn the_pre_rendered_set_comes_from_the_reviewed_sources() {
    let mut sources = Vec::new();
    if let Ok(svg) = std::fs::read(root().join("design/logo/silex.svg")) {
        sources.extend_from_slice(b"silex.svg\0");
        sources.extend_from_slice(&svg);
    }
    for rel in [
        "assets/icons/iconpark/Hardware/computer.svg",
        "design/outils/retouches.toml",
    ] {
        sources.extend_from_slice(rel.as_bytes());
        sources.push(0);
        sources.extend_from_slice(&std::fs::read(root().join(rel)).unwrap());
    }
    assert_eq!(
        ICON_SOURCES_FNV,
        fnv(&sources),
        "tables engendrées d'autres fichiers"
    );
    let path = jaspe_testkit::reference_dir().join("boot_icones_sources.txt");
    let got = format!("{:#018x}\n", fnv(&sources));
    if std::env::var_os("JASPE_BLESS").is_some_and(|v| v == "1") {
        std::fs::write(&path, &got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{} illisible ({e}) ; JASPE_BLESS=1", path.display()));
    assert_eq!(
        got, want,
        "sources modifiées : design/outils/regenerer-logos.sh"
    );
}

/// Le logo de Silex versé se dessine (sans lui, l'emplacement resterait
/// vide et la colonne réservée).
#[test]
#[cfg_attr(miri, ignore = "deux écrans entiers par thème : trop long sous Miri")]
fn the_silex_logo_is_drawn() {
    let fonts = Fonts::new();
    let without = [None, None, Some(BootIcon::OtherSystem), None];
    for theme in [Theme::Light, Theme::Dark] {
        let a = shot(&mut menu(&fonts, theme, &ICONS, 5));
        let b = shot(&mut menu(&fonts, theme, &without, 5));
        assert!(logo_delivered() && a != b, "{theme:?}");
    }
}

#[test]
#[cfg_attr(miri, ignore = "trois écrans entiers par thème : trop long sous Miri")]
fn without_any_icon_the_menu_is_the_plain_one() {
    let fonts = Fonts::new();
    for theme in [Theme::Light, Theme::Dark] {
        let want = shot(&mut plain(&fonts, theme));
        assert!(shot(&mut menu(&fonts, theme, &[], 5)) == want);
        assert!(shot(&mut menu(&fonts, theme, &[None; 4], 5)) == want);
    }
}

#[test]
#[cfg_attr(miri, ignore = "écran entier et cases de texte : trop long sous Miri")]
fn icons_lead_the_labels_and_keep_them_aligned() {
    let fonts = Fonts::new();
    let mut m = menu(&fonts, Theme::Dark, &ICONS, 5);
    let _ = shot(&mut m);
    let list = m.widgets()[1];
    let r = m.ui().rect(list).unwrap();
    let items = m.ui().display_list(list).unwrap().items().to_vec();
    let icons: Vec<_> = items
        .iter()
        .filter_map(|i| match *i {
            Item::Icon {
                origin,
                icon,
                size,
                line,
            } => Some((origin, icon, size.px(), line)),
            _ => None,
        })
        .collect();
    let ids: Vec<_> = icons.iter().map(|i| i.1).collect();
    assert_eq!(
        ids,
        [
            BootIcon::Silex.id(),
            BootIcon::Silex.id(),
            BootIcon::OtherSystem.id()
        ]
    );
    assert!(
        icons
            .iter()
            .all(|i| i.2 == 24 && i.3.is_none() && i.0.x == r.x0() + 12)
    );
    let xs: Vec<i32> = items
        .iter()
        .filter_map(|i| match *i {
            Item::Text { origin, .. } => Some(origin.x),
            _ => None,
        })
        .collect();
    assert_eq!(
        xs,
        [r.x0() + 44; 4],
        "la quatrième, sans icône, reste alignée"
    );
    // Au-delà des entrées, les icônes sont ignorées.
    let mut more = ICONS.to_vec();
    more.extend([Some(BootIcon::Silex); 40]);
    let mut long = menu(&fonts, Theme::Dark, &more, 5);
    assert!(shot(&mut long) == shot(&mut menu(&fonts, Theme::Dark, &ICONS, 5)));
}

#[test]
#[cfg_attr(
    miri,
    ignore = "écrans entiers rastérisés par le moteur : trop long sous Miri"
)]
fn incremental_renders_with_icons_equal_a_whole_render() {
    let fonts = Fonts::new();
    let mut m = menu(&fonts, Theme::Light, &ICONS, 5);
    let mut out = shot(&mut m);
    let script = [Key::Down, Key::Down, Key::End, Key::Up, Key::Home];
    for (n, &k) in script.iter().enumerate() {
        m.key(k).unwrap();
        m.render(&mut out, W as usize, GopFormat::Bgrx).unwrap();
        let mut fresh = menu(&fonts, Theme::Light, &ICONS, 5);
        fresh.key(Key::Other).unwrap();
        for k in &script[..=n] {
            fresh.key(*k).unwrap();
        }
        assert!(out == shot(&mut fresh), "après {n} touches");
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "écrans entiers rastérisés par le moteur : trop long sous Miri"
)]
fn a_steady_menu_with_icons_does_not_allocate() {
    let fonts = Fonts::new();
    let mut m = menu(&fonts, Theme::Dark, &ICONS, 0);
    let mut out = shot(&mut m);
    for _ in 0..2 {
        for k in [Key::Down, Key::Up] {
            m.key(k).unwrap();
            m.render(&mut out, W as usize, GopFormat::Bgrx).unwrap();
        }
    }
    let before = m.ui().allocations();
    for _ in 0..4 {
        m.key(Key::Other).unwrap();
        m.key(Key::Up).unwrap();
        assert!(
            m.render(&mut out, W as usize, GopFormat::Bgrx)
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(m.ui().allocations(), before);
    // Un mouvement : la rangée choisie remise en forme, icônes comprises,
    // sans autre allocation que le paragraphe.
    for k in [Key::Down, Key::Up] {
        m.key(k).unwrap();
        m.render(&mut out, W as usize, GopFormat::Bgrx).unwrap();
    }
    assert_eq!(m.ui().allocations(), before + 2);
}

/// Lisibilité sur les fonds d'une rangée (champ, survol, sélection) dans
/// les douze palettes : « autre système » par l'encre d'icône à 3:1
/// (objet graphique, WCAG 1.4.11) ; le logo de Silex, jamais recoloré :
/// la plus forte de ses teintes contre chaque fond (sa silhouette se lit
/// si une teinte au moins s'en détache à 3:1) ; pire cas affiché
/// (`--nocapture`).
#[test]
fn icon_contrasts_in_every_palette() {
    let logo = jaspe_svg_subset::parse_literal(
        &std::fs::read(root().join("design/logo/silex.svg")).unwrap(),
    )
    .unwrap()
    .colors;
    let logo: Vec<Rgb> = logo.into_iter().map(Rgb::from_hex).collect();
    let mut worst = (f64::MAX, String::new());
    let mut failures = Vec::new();
    for scheme in Scheme::ALL {
        for theme in Theme::ALL {
            let p = app_palette(scheme, theme);
            for bg in [Token::Champ, Token::Survol, Token::Selection] {
                let c = contrast(p.icone_encre, p.get(bg));
                if c < 3.0 {
                    failures.push(format!(
                        "{scheme:?} {theme:?} : encre d'icône sur {bg:?} = {c:.2}:1"
                    ));
                }
                let best = logo
                    .iter()
                    .map(|&l| contrast(l, p.get(bg)))
                    .fold(0.0, f64::max);
                if best < worst.0 {
                    worst = (best, format!("{scheme:?} {theme:?} {bg:?}"));
                }
                if best < 3.0 {
                    failures.push(format!(
                        "{scheme:?} {theme:?} : logo sur {bg:?}, meilleure teinte {best:.2}:1"
                    ));
                }
            }
        }
    }
    println!("logo de Silex : pire cas {:.2}:1 ({})", worst.0, worst.1);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[cfg_attr(miri, ignore = "deux écrans entiers par thème : trop long sous Miri")]
fn icon_menu_images_in_both_themes() {
    let fonts = Fonts::new();
    for (theme, t) in [(Theme::Light, "clair"), (Theme::Dark, "sombre")] {
        for touched in [false, true] {
            let state = if touched { "touche" } else { "attente" };
            let mut m = menu(&fonts, theme, &ICONS, 5);
            if touched {
                m.key(Key::Down).unwrap();
            }
            let out = shot(&mut m);
            assert_digest(
                &format!("boot_icones_{}_{t}_{state}", source::NAME),
                &pnm(&out),
            );
            // Hors des boîtes des textes (icônes comprises), les deux
            // sources donnent les mêmes pixels au bit près.
            let mut masked = out.clone();
            let bg = app_palette(Scheme::Etincelle, theme).bureau.argb();
            let line = jaspe_theme::font::CORPS.line_height as i32;
            for id in m.widgets() {
                let r = m.ui().rect(id).unwrap();
                for i in m.ui().display_list(id).unwrap().items() {
                    if let Item::Text { origin, width, .. } = i {
                        let b = match width {
                            Some(w) => jaspe_geom::Rect::from_ltrb(
                                origin.x,
                                origin.y,
                                origin.x + w.ceil(),
                                (origin.y + line).min(r.y1()),
                            ),
                            None => jaspe_geom::Rect::from_ltrb(origin.x, origin.y, r.x1(), r.y1()),
                        }
                        .inset(-2);
                        for y in b.y0()..b.y1() {
                            for x in b.x0()..b.x1() {
                                masked[(y as u32 * W + x as u32) as usize] = bg;
                            }
                        }
                    }
                }
            }
            assert_digest(
                &format!("boot_icones_hors_texte_{t}_{state}"),
                &pnm(&masked),
            );
        }
    }
}
