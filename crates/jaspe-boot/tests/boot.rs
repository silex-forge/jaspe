//! Menu de démarrage de Galet : clavier UEFI, compte à rebours, tampon
//! arrière et recopie des dégâts au format du GOP, régime établi, images
//! de référence dans les deux thèmes et identité entre l'atlas et le
//! moteur de polices (lancé dans les deux sources : `check.sh`).
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use jaspe_boot::{
    Action, BootError, BootMenu, GopFormat, Key, MAX_ENTRIES, MAX_LABEL_BYTES, MAX_SIDE,
};
use jaspe_geom::{Rect, Size};
use jaspe_testkit::{Pnm, PnmKind, assert_digest, reference_dir};
use jaspe_theme::{Scheme, Theme, app_palette, font};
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

fn menu<'f>(
    fonts: &'f Fonts,
    theme: Theme,
    entries: &[&str],
    seconds: u32,
) -> BootMenu<'f, 'static> {
    BootMenu::new(
        fonts.get(),
        entries,
        0,
        seconds,
        Size::new(W, H),
        app_palette(Scheme::Etincelle, theme),
    )
    .unwrap()
}

fn screen() -> Vec<u32> {
    vec![0xdead_beef; (W * H) as usize]
}

#[test]
fn uefi_keys_map_to_menu_keys() {
    let cases = [
        ((0x01, 0), Key::Up),
        ((0x02, 0), Key::Down),
        ((0x05, 0), Key::Home),
        ((0x06, 0), Key::End),
        ((0x17, 0), Key::Escape),
        ((0, 0x0D), Key::Enter),
        ((0, u16::from(b'a')), Key::Other),
        ((0x03, 0), Key::Other),
        ((0x01, 0x0D), Key::Up),
        ((0x08, 0x0D), Key::Other),
    ];
    for ((scan, ch), k) in cases {
        assert_eq!(Key::from_uefi(scan, ch), k, "{scan:#x} {ch:#x}");
    }
}

#[test]
fn arrows_move_the_choice_and_enter_boots_it() {
    let fonts = Fonts::new();
    let mut m = menu(&fonts, Theme::Dark, &ENTRIES, 5);
    assert_eq!(m.selected(), Some(0));
    assert_eq!(m.key(Key::Up), Ok(None));
    assert_eq!(m.selected(), Some(0), "pas de boucle en haut");
    assert_eq!(m.key(Key::Down), Ok(None));
    assert_eq!(m.selected(), Some(1));
    assert_eq!(m.key(Key::End), Ok(None));
    assert_eq!(m.selected(), Some(3));
    assert_eq!(m.key(Key::Down), Ok(None));
    assert_eq!(m.selected(), Some(3), "pas de boucle en bas");
    assert_eq!(m.key(Key::Home), Ok(None));
    m.key(Key::Down).unwrap();
    assert_eq!(m.key(Key::Enter), Ok(Some(Action::Boot(1))));
    assert_eq!(m.key(Key::Escape), Ok(Some(Action::Console)));
    assert_eq!(m.key(Key::Other), Ok(None));
    assert_eq!(m.selected(), Some(1));
}

#[test]
fn arrows_wrap_once_asked_to() {
    let fonts = Fonts::new();
    let mut m = menu(&fonts, Theme::Dark, &ENTRIES, 5);
    m.set_wrap(true);
    assert_eq!(m.key(Key::Up), Ok(None));
    assert_eq!(m.selected(), Some(3), "du haut au bas");
    assert_eq!(m.key(Key::Down), Ok(None));
    assert_eq!(m.selected(), Some(0), "du bas au haut");
    assert_eq!(m.key(Key::Down), Ok(None));
    assert_eq!(m.selected(), Some(1));
    m.set_wrap(false);
    m.key(Key::Home).unwrap();
    m.key(Key::Up).unwrap();
    assert_eq!(m.selected(), Some(0));
}

#[test]
fn the_default_entry_is_chosen_and_bounded() {
    let fonts = Fonts::new();
    let p = app_palette(Scheme::Etincelle, Theme::Light);
    let m = BootMenu::new(fonts.get(), &ENTRIES, 2, 5, Size::new(W, H), p).unwrap();
    assert_eq!(m.selected(), Some(2));
    let m = BootMenu::new(fonts.get(), &ENTRIES, 4, 5, Size::new(W, H), p).unwrap();
    assert_eq!(
        m.selected(),
        Some(0),
        "défaut hors des entrées : la première"
    );
    let mut empty = BootMenu::new(fonts.get(), &[], 0, 5, Size::new(W, H), p).unwrap();
    assert_eq!((empty.selected(), empty.countdown()), (None, None));
    assert_eq!(
        empty.key(Key::Enter),
        Ok(None),
        "sans entrée, rien ne démarre"
    );
    assert_eq!(empty.tick(), Ok(None));
}

#[test]
fn the_countdown_boots_the_choice_unless_a_key_stops_it() {
    let fonts = Fonts::new();
    let mut m = menu(&fonts, Theme::Dark, &ENTRIES, 3);
    assert_eq!(m.countdown(), Some(3));
    assert_eq!((m.tick(), m.tick()), (Ok(None), Ok(None)));
    assert_eq!(m.countdown(), Some(1));
    assert_eq!(m.tick(), Ok(Some(Action::Boot(0))));
    assert_eq!(m.countdown(), None);
    assert_eq!(m.tick(), Ok(None), "une seule fois");
    let mut stopped = menu(&fonts, Theme::Dark, &ENTRIES, 3);
    stopped.key(Key::Other).unwrap();
    assert_eq!(stopped.countdown(), None);
    assert_eq!((stopped.tick(), stopped.tick()), (Ok(None), Ok(None)));
    let mut none = menu(&fonts, Theme::Dark, &ENTRIES, 0);
    assert_eq!((none.countdown(), none.tick()), (None, Ok(None)));
}

#[test]
fn the_hint_follows_the_countdown() {
    let fonts = Fonts::new();
    let mut m = menu(&fonts, Theme::Dark, &ENTRIES, 12);
    let hint = m.widgets()[2];
    let text = |m: &BootMenu<'_, '_>| {
        let id = m.ui().get::<jaspe_widgets::Label>(hint).unwrap().text();
        String::from_utf8(m.ui().texts().get(id).unwrap().to_vec()).unwrap()
    };
    assert_eq!(text(&m), "Démarrage dans 12 s");
    m.tick().unwrap();
    m.tick().unwrap();
    assert_eq!(text(&m), "Démarrage dans 10 s");
    m.tick().unwrap();
    assert_eq!(text(&m), "Démarrage dans 9 s");
    m.key(Key::Other).unwrap();
    assert_eq!(
        text(&m),
        "Flèches : choisir   Entrée : démarrer   Échap : console"
    );
    let mut quiet = menu(&fonts, Theme::Dark, &ENTRIES, 0);
    assert_eq!(text(&quiet), text(&m), "sans compte à rebours : l'aide");
    quiet.key(Key::Down).unwrap();
    assert_eq!(text(&quiet), text(&m));
}

#[test]
#[cfg_attr(
    miri,
    ignore = "écrans entiers rastérisés par le moteur : trop long sous Miri"
)]
fn entries_and_labels_are_bounded() {
    let fonts = Fonts::new();
    // Un libellé trop long, coupé au caractère : « a » puis des « é » de
    // deux octets, la borne tombe au milieu d'un « é ».
    let long = format!("a{}", "é".repeat(MAX_LABEL_BYTES));
    let many: Vec<&str> = (0..MAX_ENTRIES + 5).map(|_| long.as_str()).collect();
    let mut m = menu(&fonts, Theme::Dark, &many, 0);
    m.key(Key::End).unwrap();
    assert_eq!(m.selected(), Some(MAX_ENTRIES - 1));
    let mut out = screen();
    m.render(&mut out, W as usize, GopFormat::Bgrx).unwrap();
    let list = m.widgets()[1];
    let mut seen = 0;
    for i in m.ui().display_list(list).unwrap().items() {
        if let Item::Text { text, .. } = i {
            let t = m.ui().texts().get(*text).unwrap();
            assert_eq!(t.len(), MAX_LABEL_BYTES - 1, "coupé avant le « é » partagé");
            assert!(std::str::from_utf8(t).is_ok());
            seen += 1;
        }
    }
    assert!(seen > 0);
    let p = app_palette(Scheme::Etincelle, Theme::Dark);
    for size in [
        Size::new(0, H),
        Size::new(W, 0),
        Size::new(MAX_SIDE + 1, H),
        Size::new(W, MAX_SIDE + 1),
    ] {
        assert_eq!(
            BootMenu::new(fonts.get(), &ENTRIES, 0, 5, size, p).err(),
            Some(BootError::Size)
        );
    }
    assert!(BootMenu::new(fonts.get(), &ENTRIES, 0, 5, Size::new(MAX_SIDE, 8), p).is_ok());
}

#[test]
fn gop_formats_keep_or_swap_red_and_blue() {
    assert_eq!(GopFormat::Bgrx.convert(0xff12_3456), 0x0012_3456);
    assert_eq!(GopFormat::Rgbx.convert(0xff12_3456), 0x0056_3412);
    assert_eq!(GopFormat::Rgbx.convert(0xff00_ff00), 0x0000_ff00);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "écrans entiers rastérisés par le moteur : trop long sous Miri"
)]
fn render_copies_only_the_damage_into_the_gop_buffer() {
    let fonts = Fonts::new();
    let mut m = menu(&fonts, Theme::Dark, &ENTRIES, 5);
    let stride = W as usize + 16;
    let mut out = vec![0xdead_beef; stride * H as usize];
    assert_eq!(
        m.render(
            &mut out[..stride * (H as usize - 1)],
            stride,
            GopFormat::Rgbx
        ),
        Err(BootError::Buffer)
    );
    assert_eq!(
        m.render(&mut out, W as usize - 1, GopFormat::Rgbx),
        Err(BootError::Buffer)
    );
    let r = m.render(&mut out, stride, GopFormat::Rgbx).unwrap();
    assert_eq!(
        r,
        Rect::from_ltrb(0, 0, W as i32, H as i32),
        "premier rendu : tout"
    );
    let check = |m: &BootMenu<'_, '_>, out: &[u32]| {
        for y in 0..H as usize {
            for x in 0..W as usize {
                let want = GopFormat::Rgbx.convert(m.back_buffer()[y * W as usize + x]);
                assert_eq!(out[y * stride + x], want, "({x}, {y})");
            }
            assert!(
                out[y * stride + W as usize..(y + 1) * stride]
                    .iter()
                    .all(|&p| p == 0xdead_beef),
                "marge du pas intacte"
            );
        }
    };
    check(&m, &out);
    assert!(
        m.render(&mut out, stride, GopFormat::Rgbx)
            .unwrap()
            .is_empty(),
        "rien n'a changé"
    );
    m.key(Key::Down).unwrap();
    // Des pixels hors des dégâts, effacés : ils doivent le rester (en haut,
    // et à gauche de la liste sur ses rangées).
    let list = m.ui().rect(m.widgets()[1]).unwrap();
    out[0] = 0;
    let left = (list.y0() as usize + 4) * stride + 2;
    out[left] = 0;
    let d = m.render(&mut out, stride, GopFormat::Rgbx).unwrap();
    let hint = m.ui().rect(m.widgets()[2]).unwrap();
    assert!(!d.is_empty() && d.intersects(&list) && d.intersects(&hint));
    assert!(
        d.y0() >= list.y0() - 8,
        "le titre n'est pas redessiné : {d:?}"
    );
    assert_eq!(
        (out[0], out[left]),
        (0, 0),
        "hors des dégâts, rien n'est recopié"
    );
    out[0] = GopFormat::Rgbx.convert(m.back_buffer()[0]);
    out[left] = GopFormat::Rgbx.convert(m.back_buffer()[(list.y0() as usize + 4) * W as usize + 2]);
    check(&m, &out);
}

/// Écran entier de `m` en PPM.
fn pnm(px: &[u32]) -> Pnm {
    let mut out = Pnm::new(PnmKind::Rgb, W as usize, H as usize);
    for (i, p) in px.iter().enumerate() {
        out.data[i * 3..i * 3 + 3].copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    out
}

#[test]
#[cfg_attr(
    miri,
    ignore = "écrans entiers rastérisés par le moteur : trop long sous Miri"
)]
fn incremental_renders_equal_a_whole_render() {
    let fonts = Fonts::new();
    let mut m = menu(&fonts, Theme::Light, &ENTRIES, 5);
    let mut out = screen();
    m.render(&mut out, W as usize, GopFormat::Bgrx).unwrap();
    let script = [Key::Down, Key::Down, Key::End, Key::Up, Key::Home];
    let script = if cfg!(miri) {
        &script[..2]
    } else {
        &script[..]
    };
    for (n, &k) in script.iter().enumerate() {
        m.key(k).unwrap();
        m.render(&mut out, W as usize, GopFormat::Bgrx).unwrap();
        let mut fresh = menu(&fonts, Theme::Light, &ENTRIES, 5);
        fresh.key(Key::Other).unwrap();
        for k in &script[..=n] {
            fresh.key(*k).unwrap();
        }
        let mut whole = screen();
        fresh
            .render(&mut whole, W as usize, GopFormat::Bgrx)
            .unwrap();
        assert!(out == whole, "après {n} touches");
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "écrans entiers rastérisés par le moteur : trop long sous Miri"
)]
fn a_steady_menu_does_not_allocate_and_a_move_costs_one_paragraph() {
    let fonts = Fonts::new();
    let mut m = menu(&fonts, Theme::Dark, &ENTRIES, 0);
    let mut out = screen();
    for _ in 0..2 {
        for k in [Key::Down, Key::Up] {
            m.key(k).unwrap();
            m.render(&mut out, W as usize, GopFormat::Bgrx).unwrap();
        }
    }
    // Régime établi : touches sans effet et rendus sans dégât.
    let before = m.ui().allocations();
    for _ in 0..if cfg!(miri) { 1 } else { 4 } {
        m.key(Key::Other).unwrap();
        m.key(Key::Up).unwrap();
        assert!(
            m.render(&mut out, W as usize, GopFormat::Bgrx)
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(
        m.ui().allocations(),
        before,
        "aucune allocation en régime établi"
    );
    // Un changement de choix remet en forme la rangée choisie (en 600) :
    // une allocation, celle du paragraphe.
    for k in [Key::Down, Key::Up, Key::Down, Key::Up] {
        m.key(k).unwrap();
        m.render(&mut out, W as usize, GopFormat::Bgrx).unwrap();
    }
    assert_eq!(
        m.ui().allocations(),
        before + 4,
        "une allocation par mouvement"
    );
}

/// Boîtes des textes de `m` (élargies de 2 px ; une rangée de liste : sa
/// ligne de texte).
fn text_boxes(m: &BootMenu<'_, '_>) -> Vec<Rect> {
    let mut boxes = Vec::new();
    let line = font::CORPS.line_height as i32;
    for id in m.widgets() {
        let r = m.ui().rect(id).unwrap();
        for i in m.ui().display_list(id).unwrap().items() {
            if let Item::Text { origin, width, .. } = i {
                let b = match width {
                    Some(w) => Rect::from_ltrb(
                        origin.x,
                        origin.y,
                        origin.x + w.ceil(),
                        (origin.y + line).min(r.y1()),
                    ),
                    None => Rect::from_ltrb(origin.x, origin.y, r.x1(), r.y1()),
                };
                boxes.push(b.inset(-2));
            }
        }
    }
    boxes
}

/// Écrit ou compare la référence texte `name` (une ligne par valeur).
fn assert_lines(name: &str, values: &[u64], tolerance: impl Fn(u64, u64) -> bool) {
    let path = reference_dir().join(format!("{name}.txt"));
    let text: String = values.iter().map(|v| format!("{v}\n")).collect();
    // Versée par le moteur seulement : l'atlas s'y compare.
    if source::NAME == "moteur" && std::env::var_os("JASPE_BLESS").is_some_and(|v| v == "1") {
        std::fs::write(&path, text).unwrap();
        return;
    }
    let want: Vec<u64> = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{} illisible ({e}) ; JASPE_BLESS=1", path.display()))
        .lines()
        .map(|l| l.parse().unwrap())
        .collect();
    assert_eq!(want.len(), values.len(), "{name} : nombre de textes");
    for (k, (w, v)) in want.iter().zip(values).enumerate() {
        assert!(
            tolerance(*w, *v),
            "{name} : texte {k}, attendu {w}, obtenu {v}"
        );
    }
}

#[test]
#[cfg_attr(miri, ignore = "deux écrans entiers par thème : trop long sous Miri")]
fn boot_menu_images_in_both_themes_and_both_sources() {
    let fonts = Fonts::new();
    for (theme, t) in [(Theme::Light, "clair"), (Theme::Dark, "sombre")] {
        for touched in [false, true] {
            let state = if touched { "touche" } else { "attente" };
            let mut m = menu(&fonts, theme, &ENTRIES, 5);
            if touched {
                m.key(Key::Down).unwrap();
            }
            let mut out = screen();
            m.render(&mut out, W as usize, GopFormat::Bgrx).unwrap();
            let name = format!("boot_{}_{t}_{state}", source::NAME);
            assert_digest(&name, &pnm(&out));
            // Identité hors du texte : les pixels hors des boîtes des
            // textes sont les mêmes au bit près dans les deux sources
            // (même mise en page, même largeur de chaque texte).
            let boxes = text_boxes(&m);
            let mut masked = out.clone();
            let mut ink = Vec::new();
            let bg = app_palette(Scheme::Etincelle, theme).bureau.argb();
            for b in &boxes {
                let mut sum = 0u64;
                for y in b.y0()..b.y1() {
                    for x in b.x0()..b.x1() {
                        let i = (y as u32 * W + x as u32) as usize;
                        let p = masked[i];
                        sum += u64::from((p >> 16) & 0xff)
                            + u64::from((p >> 8) & 0xff)
                            + u64::from(p & 0xff);
                        masked[i] = bg;
                    }
                }
                ink.push(sum);
            }
            assert_digest(&format!("boot_hors_texte_{t}_{state}"), &pnm(&masked));
            // Dans les boîtes : le moteur pose chaque glyphe au quart de
            // pixel, l'atlas au pixel le plus proche ; la somme des canaux
            // de chaque boîte (fond et encre) reste à 0,5 % de celle du
            // moteur (versée par le moteur, comparée par l'atlas).
            let tolerance = |w: u64, v: u64| {
                if source::NAME == "moteur" {
                    w == v
                } else {
                    w.abs_diff(v) * 200 <= w
                }
            };
            assert_lines(&format!("boot_encre_{t}_{state}"), &ink, tolerance);
        }
    }
}

/// Sous Miri, l'essentiel du rendu : un menu d'une entrée, un rendu entier
/// recopié avec un pas, puis plus rien à recopier.
#[test]
fn a_small_render_under_miri() {
    let fonts = Fonts::new();
    let mut m = menu(&fonts, Theme::Dark, &["S"], 0);
    let stride = W as usize + 3;
    let mut out = vec![0xdead_beef; stride * H as usize];
    let r = m.render(&mut out, stride, GopFormat::Rgbx).unwrap();
    assert_eq!(r, Rect::from_ltrb(0, 0, W as i32, H as i32));
    let list = m.ui().rect(m.widgets()[1]).unwrap();
    assert_eq!(list.height(), jaspe_theme::height::LIGNE, "une rangée");
    let y = H as usize / 2;
    for x in 0..W as usize {
        assert_eq!(
            out[y * stride + x],
            GopFormat::Rgbx.convert(m.back_buffer()[y * W as usize + x])
        );
    }
    assert_eq!(out[y * stride + W as usize], 0xdead_beef);
    assert!(
        m.render(&mut out, stride, GopFormat::Rgbx)
            .unwrap()
            .is_empty()
    );
}

/// Avec l'atlas, l'encre d'un texte coûte un pas par glyphe : une image
/// coûte la mise en page du texte (une fois) plus son encre.
#[cfg(not(feature = "engine"))]
#[test]
fn the_atlas_ink_costs_one_step_per_glyph() {
    use jaspe_geom::{Fixed, Work};
    use jaspe_ui::{Axis, Kind, Style, Ui};
    let spent = |t: &str| {
        let mut ui = Ui::new(Fonts::new().get(), Style::new(Kind::Stack(Axis::Vertical))).unwrap();
        let root = ui.root();
        jaspe_widgets::Label::add(&mut ui, root, t, font::CORPS, jaspe_theme::Token::Texte)
            .unwrap();
        let mut w = Work::new(1 << 20);
        ui.frame(Size::new(200, 100), &mut w).unwrap();
        w.spent()
    };
    let para = |t: &str| {
        let mut w = Work::new(1 << 20);
        let l = jaspe_atlas::Layout {
            max_width: None,
            max_lines: None,
            rtl: false,
            line_height: Fixed::from_int(20),
        };
        jaspe_atlas::Paragraph::new(&jaspe_atlas::BOOT, 0, t.as_bytes(), &l, &mut w).unwrap();
        w.spent()
    };
    let (short, long) = ("aaaa", "aaaaaaaa");
    assert_eq!(
        spent(long) - spent(short),
        para(long) - para(short) + 4,
        "quatre glyphes de plus : quatre pas d'encre"
    );
}
