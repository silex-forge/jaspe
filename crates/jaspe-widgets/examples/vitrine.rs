//! Vitrine : une fenêtre de gestionnaire de fichiers rendue par Jaspe seul
//! (sur le processeur, sans fenêtre ni dépendance), écrite en PPM.
//!
//! ```sh
//! cargo run --release -p jaspe-widgets --example vitrine -- vitrine.ppm
//! cargo run --release -p jaspe-widgets --example vitrine -- vitrine-rtl.ppm --sombre --rtl
//! cargo run --release -p jaspe-widgets --example vitrine -- menu.ppm --menu
//! ```
//!
//! `--menu` ouvre en plus le menu contextuel de la liste (celui de
//! `design/mockups/fichiers.html`) et le sous-menu « Ouvrir avec ».
//!
//! La liste compte un milliard de rangées : seules les rangées visibles
//! sont lues et mises en forme. Le panneau de réglages est une zone de
//! défilement, avancée de 48 px.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use std::time::Instant;

use jaspe_geom::{Point, Rect, Region, Size};
use jaspe_icons::{Atlas, IconCache};
use jaspe_raster::{Color, Surface};
use jaspe_testkit::{Pnm, PnmKind};
use jaspe_text::{Font, GlyphCache};
use jaspe_theme::{Scheme, Theme, Token, app_palette, font};
use jaspe_ui::{
    Align, Axis, Dim, Dir, Edges, Fonts, Group, Kind, Reply, Resources, Space, Style, Ui,
};
use jaspe_widgets::{
    Button, ButtonKind, CheckBox, ItemKind, Label, List, ListModel, Menu, MenuItem, ScrollArea,
    Separator, Switch, TextField, Toolbar,
};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
const W: u32 = 820;
const H: u32 = 420;

/// Un milliard de fichiers, nommés à la demande.
struct Files;

impl ListModel for Files {
    fn len(&self) -> usize {
        1_000_000_000
    }

    fn text(&self, index: usize, out: &mut Vec<u8>) {
        let kinds = ["rapport", "photo", "notes", "archive", "facture"];
        let ext = ["pdf", "png", "md", "zip", "pdf"];
        let k = index % kinds.len();
        out.extend_from_slice(format!("{}-{index:09}.{}", kinds[k], ext[k]).as_bytes());
    }
}

/// Menu contextuel de `fichiers.html`, au clavier, avec son sous-menu.
fn context_menu(ui: &mut Ui<'_, '_>, at: Point) -> Result<(), String> {
    let m = Menu::context(ui, at).map_err(err)?;
    let mut item = |icon, label, sc| Menu::add_item(ui, m, icon, label, sc).map_err(err);
    item(Some("folder-open"), "Ouvrir", Some("Entrée"))?;
    let with = Menu::add_submenu(ui, m, None, "Ouvrir avec").map_err(err)?;
    Menu::add_separator(ui, m).map_err(err)?;
    let mut item = |icon, label, sc| Menu::add_item(ui, m, icon, label, sc).map_err(err);
    item(Some("copy"), "Copier", Some("Ctrl+C"))?;
    let paste = item(Some("file-text"), "Coller", Some("Ctrl+V"))?;
    item(Some("info"), "Propriétés", Some("Alt+Entrée"))?;
    Menu::add_separator(ui, m).map_err(err)?;
    let delete = Menu::add_item(ui, m, Some("delete"), "Supprimer…", Some("Suppr")).map_err(err)?;
    ui.set_disabled(paste, true).map_err(err)?;
    ui.update::<MenuItem, _>(delete, |d, _| {
        d.set_kind(ItemKind::Destructive);
        (Reply::REPAINT, ())
    })
    .map_err(err)?;
    let mut work = ui.default_work();
    let sub = Menu::open_submenu(ui, with, &mut work).map_err(err)?;
    Menu::add_item(ui, sub, Some("notepad"), "Éditeur de texte", None).map_err(err)?;
    Menu::add_item(ui, sub, Some("picture"), "Visionneuse d'images", None).map_err(err)?;
    Menu::focus_first(ui, sub, true, &mut work).map_err(err)?;
    Ok(())
}

/// Erreur d'une crate `no_std` (sans `std::error::Error`), en texte.
fn err<E: std::fmt::Debug>(e: E) -> String {
    format!("{e:?}")
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .map_or("vitrine.ppm", String::as_str);
    let theme = if args.iter().any(|a| a == "--sombre") {
        Theme::Dark
    } else {
        Theme::Light
    };
    let rtl = args.iter().any(|a| a == "--rtl");
    let menu = args.iter().any(|a| a == "--menu");

    let face = Font::parse(ATKINSON).map_err(err)?;
    let regular = [face.with_weight(400)];
    let strong = [face.with_weight(600)];
    let mut root = Style::new(Kind::Stack(Axis::Vertical));
    root.align = Align::Start;
    let mut ui = Ui::new(
        Fonts {
            regular: &regular,
            strong: &strong,
        },
        root,
    )
    .map_err(err)?;
    ui.set_atlas(Atlas::parse(jaspe_iconpark::ATLAS).map_err(err)?);
    let r = ui.root();

    // Barre d'outils : un seul arrêt de tabulation, parcouru aux flèches.
    let bar = Toolbar::add(&mut ui, r).map_err(err)?;
    Toolbar::add_directional_tool(&mut ui, bar, "left", "right", "Précédent").map_err(err)?;
    let next =
        Toolbar::add_directional_tool(&mut ui, bar, "right", "left", "Suivant").map_err(err)?;
    ui.set_disabled(next, true).map_err(err)?;
    Toolbar::add_tool(&mut ui, bar, "up", "Dossier parent").map_err(err)?;
    Separator::add(&mut ui, bar).map_err(err)?;
    Toolbar::add_tool(&mut ui, bar, "refresh", "Actualiser").map_err(err)?;
    Toolbar::add_space(&mut ui, bar).map_err(err)?;
    Button::add(&mut ui, bar, "Nouveau dossier", ButtonKind::Normal, false).map_err(err)?;
    Toolbar::add_tool(&mut ui, bar, "more", "Plus d'actions").map_err(err)?;

    // Contenu : la liste à gauche, un panneau de réglages à droite.
    let body = ui
        .add(
            r,
            Style {
                width: Dim::Fill(1),
                height: Dim::Fill(1),
                padding: Edges::all(Space::L),
                gap: Space::L,
                ..Style::new(Kind::Stack(Axis::Horizontal))
            },
            Group::default(),
        )
        .map_err(err)?;
    let list = List::add(&mut ui, body, Box::new(Files), false).map_err(err)?;
    ui.update::<List, _>(list, |l, _| {
        l.select(Some(2));
        (jaspe_ui::Reply::REPAINT, ())
    })
    .map_err(err)?;
    // Panneau de réglages dans une zone de défilement (gouttière au bout).
    let side = ScrollArea::add(&mut ui, body).map_err(err)?;
    let st = ui.style(side).map_err(err)?;
    ui.set_style(
        side,
        Style {
            width: Dim::Px(jaspe_geom::Fixed::from_int(300)),
            gap: Space::M,
            align: Align::Start,
            ..st
        },
    )
    .map_err(err)?;
    Label::add(&mut ui, side, "Partage", font::TITRE, Token::Texte).map_err(err)?;
    TextField::add(&mut ui, side, "Nom", "Nom du dossier", "Vacances 2026").map_err(err)?;
    CheckBox::add(&mut ui, side, "Afficher les fichiers masqués", true).map_err(err)?;
    CheckBox::add(&mut ui, side, "Disponible hors ligne", false).map_err(err)?;
    CheckBox::add(&mut ui, side, "Garder l'historique des versions", true).map_err(err)?;
    CheckBox::add(&mut ui, side, "Me prévenir des changements", false).map_err(err)?;
    let mut work = ui.default_work();
    Switch::add(&mut ui, side, "Privé", "Partagé", false, &mut work).map_err(err)?;
    let actions = ui
        .add(
            side,
            Style {
                gap: Space::S,
                ..Style::new(Kind::Stack(Axis::Horizontal))
            },
            Group::default(),
        )
        .map_err(err)?;
    Button::add(&mut ui, actions, "Annuler", ButtonKind::Normal, false).map_err(err)?;
    Button::add(&mut ui, actions, "Enregistrer", ButtonKind::Primary, false).map_err(err)?;
    Label::add(&mut ui, side, "Historique", font::TITRE, Token::Texte).map_err(err)?;
    Label::add(
        &mut ui,
        side,
        "Les versions des sept derniers jours sont gardées ; les plus anciennes \
         sont effacées chaque nuit, sauf celles que vous épinglez.",
        font::CORPS,
        Token::TexteDoux,
    )
    .map_err(err)?;
    if rtl {
        ui.set_direction(Dir::Rtl);
    }
    ui.set_scroll(side, 48).map_err(err)?;
    if menu {
        // Clic secondaire sur la troisième rangée de la liste.
        let x = if rtl { W as i32 - 200 } else { 200 };
        context_menu(&mut ui, Point::new(x, 150))?;
    }

    let started = Instant::now();
    let mut work = ui.default_work();
    let stats = ui.frame(Size::new(W, H), &mut work).map_err(err)?;
    let mut screen = Surface::new(W, H, Color::from_argb(0xFF00_0000)).map_err(err)?;
    let mut glyphs = GlyphCache::new(1 << 20);
    let mut icons = IconCache::new(1 << 20);
    let mut region = Region::new();
    region.add(Rect::from_ltrb(0, 0, W as i32, H as i32));
    let mut res = Resources {
        palette: app_palette(Scheme::DEFAULT, theme),
        glyphs: &mut glyphs,
        icons: &mut icons,
    };
    ui.render(&mut screen.canvas(), Point::ORIGIN, &region, &mut res);
    let spent = started.elapsed();

    let mut img = Pnm::new(PnmKind::Rgb, W as usize, H as usize);
    for y in 0..H as i32 {
        for x in 0..W as i32 {
            let p = screen.pixel(x, y).unwrap_or(0);
            let i = (y as usize * W as usize + x as usize) * 3;
            img.data[i..i + 3].copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
    }
    std::fs::write(out, img.to_binary()).map_err(err)?;
    println!(
        "{out} : {W} × {H}, {} widgets placés, {} dessinés, {:.2} ms (premier passage et rendu entier)",
        stats.placed,
        stats.painted,
        spent.as_secs_f64() * 1000.0
    );
    Ok(())
}
