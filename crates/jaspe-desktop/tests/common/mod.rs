//! Décor commun aux essais du bureau et à l'exemple `bureau` : polices,
//! atlas, logos des pierres pré-rendus, et la scène de démonstration.
#![allow(
    dead_code,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use jaspe_desktop::{
    Desktop, DesktopTexts, Exposure, KeyEvent, Look, RawInput, WindowId, WindowSpec,
};
use jaspe_geom::{Point, Rect, Region, Size};
use jaspe_icons::{Atlas, IconCache, IconId, IconSize, Planes, draw_planes, logo_planes};
use jaspe_raster::{Canvas, Color, Surface};
use jaspe_testkit::{Pnm, PnmKind};
use jaspe_text::{Font, GlyphCache};
use jaspe_theme::{AppPalette, Scheme, Theme, Token, app_palette, font};
use jaspe_ui::{
    Align, Axis, Button as Mouse, Dir, Edges, Fonts, Key, Kind, Mods, RawKey, Resources, Space,
    Style, Ui,
};
use jaspe_widgets::{AppList, Button, ButtonKind, Label};

const ATKINSON: &[u8] =
    include_bytes!("../../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");

/// Écran de la scène.
pub const SCREEN: Size = Size::new(1280, 720);

/// Les onze pierres (nom, rôle, logo).
pub const STONES: [(&str, &str, &str); 11] = [
    ("Silex", "Système", "silex"),
    ("Basalte", "Kernel", "basalte"),
    ("Galet", "Amorceur", "galet"),
    ("Jaspe", "Interface", "jaspe"),
    ("Pyrite", "Compilateur", "pyrite"),
    ("Géode", "Applications", "geode"),
    ("Ardoise", "Fichiers", "ardoise"),
    ("Obsidienne", "Coffre", "obsidienne"),
    ("Onyx", "Cryptographie", "onyx"),
    ("Quartz", "Pilotes", "quartz"),
    ("Cornaline", "Comptes", "cornaline"),
];

/// Applications du lanceur.
#[derive(Clone)]
pub struct Apps(pub Vec<(String, String, Option<IconId>)>);

impl AppList for Apps {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn name(&self, index: usize) -> &str {
        self.0.get(index).map_or("", |a| a.0.as_str())
    }
    fn role(&self, index: usize) -> &str {
        self.0.get(index).map_or("", |a| a.1.as_str())
    }
    fn icon(&self, index: usize) -> Option<IconId> {
        self.0.get(index).and_then(|a| a.2)
    }
}

/// Les pierres, dans l'ordre de [`STONES`].
pub fn stones() -> Apps {
    Apps(
        STONES
            .iter()
            .map(|s| (s.0.to_owned(), s.1.to_owned(), Some(IconId::of(s.2))))
            .collect(),
    )
}

type Rendered = (Planes, Vec<Color>);
/// Logos déjà rendus, par pierre et par taille (aucun : pas une pierre).
type Logos = HashMap<(IconId, u32), Option<&'static Rendered>>;

/// Logo d'une pierre rendu à `px` depuis son SVG (jamais retouché), gardé.
fn stone(icon: IconId, px: u32) -> Option<&'static Rendered> {
    static LOGOS: OnceLock<Mutex<Logos>> = OnceLock::new();
    let mut logos = LOGOS.get_or_init(Mutex::default).lock().unwrap();
    *logos.entry((icon, px)).or_insert_with(|| {
        let name = STONES.iter().find(|s| IconId::of(s.2) == icon)?.2;
        let path = format!(
            "{}/../../design/logo/{name}.svg",
            env!("CARGO_MANIFEST_DIR")
        );
        let svg = jaspe_svg_subset::parse_literal(&std::fs::read(path).unwrap()).unwrap();
        let planes = logo_planes(&svg, px, false).unwrap();
        let colors = svg
            .colors
            .iter()
            .map(|rgb| Color::from_argb(0xff00_0000 | rgb))
            .collect();
        Some(&*Box::leak(Box::new((planes, colors))))
    })
}

/// Crochet de l'appelant : le logo pré-rendu d'une pierre, rien pour une
/// autre icône.
pub fn draw_stone(
    canvas: &mut Canvas<'_>,
    icon: IconId,
    size: IconSize,
    origin: Point,
    _line: Option<Color>,
    _palette: &AppPalette,
) {
    // Rendu à l'échelle du canevas, posé au pixel.
    let scale = canvas.scale();
    let side = scale.length(size.px());
    if let Some((planes, colors)) = stone(icon, side) {
        draw_planes(canvas, scale.point(origin), side, &planes.data, colors);
    }
}

/// Polices (400, 600) et atlas de la charte.
pub struct Env {
    regular: Vec<Font<'static>>,
    strong: Vec<Font<'static>>,
    pub atlas: Atlas<'static>,
}

impl Env {
    pub fn new() -> Self {
        let f = Font::parse(ATKINSON).unwrap();
        Self {
            regular: vec![f.with_weight(400)],
            strong: vec![f.with_weight(600)],
            atlas: Atlas::parse(jaspe_iconpark::ATLAS).unwrap(),
        }
    }

    pub fn fonts(&self) -> Fonts<'_, 'static> {
        Fonts {
            regular: &self.regular,
            strong: &self.strong,
        }
    }

    /// Bureau vide de taille `screen`, lanceur sur les pierres.
    pub fn desktop(&self, screen: Size, look: Look) -> Desktop<'_, 'static> {
        let mut d = Desktop::new(
            self.fonts(),
            self.atlas.clone(),
            screen,
            look,
            Box::new(stones()),
            &DesktopTexts::FR,
        )
        .unwrap();
        d.set_icon_draw(draw_stone);
        d
    }

    /// Contenu d'une application : un titre, des lignes et un
    /// bouton, rendus par sa propre interface dans le tampon `buffer`.
    pub fn fill_client(&self, buffer: &mut Surface, look: Look, title: &str, lines: &[&str]) {
        let mut root = Style::new(Kind::Stack(Axis::Vertical));
        root.padding = Edges::all(Space::L);
        root.gap = Space::S;
        root.align = Align::Start;
        let mut ui = Ui::new(self.fonts(), root).unwrap();
        ui.set_atlas(self.atlas.clone());
        ui.set_direction(look.dir);
        let r = ui.root();
        Label::add(&mut ui, r, title, font::TITRE, Token::Texte).unwrap();
        for l in lines {
            Label::add(&mut ui, r, l, font::CORPS, Token::TexteDoux).unwrap();
        }
        Button::add(&mut ui, r, "Ouvrir", ButtonKind::Primary, false).unwrap();
        let size = buffer.logical_size();
        let mut work = ui.default_work();
        ui.frame(size, &mut work).unwrap();
        let mut region = Region::new();
        region.add(Rect::from_origin_size(Point::ORIGIN, size));
        let mut glyphs = GlyphCache::new(1 << 20);
        let mut icons = IconCache::new(1 << 16);
        let mut res = Resources {
            palette: app_palette(look.scheme, look.theme),
            glyphs: &mut glyphs,
            icons: &mut icons,
        };
        assert_eq!(
            ui.render(&mut buffer.canvas(), Point::ORIGIN, &region, &mut res),
            0
        );
    }

    /// La scène : le panneau et deux fenêtres, Ardoise derrière, Terminal
    /// devant avec le clavier. À l'échelle de `look`, l'écran a autant de
    /// fois plus de pixels : la scène garde ses 1280 × 720 unités.
    pub fn scene(&self, look: Look) -> (Desktop<'_, 'static>, [WindowId; 2]) {
        let scale = look.scale.unwrap_or(jaspe_desktop::Scale::ONE);
        let mut d = self.desktop(scale.size(SCREEN), look);
        assert_eq!((d.scale(), d.screen()), (scale, SCREEN));
        let files = d
            .open_window(&WindowSpec {
                app: "Ardoise",
                title: "Documents",
                icon: Some(IconId::of("ardoise")),
                size: Size::new(600, 380),
                min: Size::new(240, 120),
            })
            .unwrap();
        let term = d
            .open_window(&WindowSpec {
                app: "Terminal",
                title: "seb@silex : ~/projets",
                icon: self.atlas.id("terminal"),
                size: Size::new(560, 340),
                min: Size::new(240, 120),
            })
            .unwrap();
        drag_window(&mut d, files, Point::new(120, 56));
        drag_window(&mut d, term, Point::new(520, 250));
        d.focus_window(term).unwrap();
        self.fill_client(
            d.buffer(files).unwrap(),
            look,
            "Documents",
            &[
                "Budget 2027.tab",
                "Lettre à la mairie.txt",
                "Photos de Bretagne",
            ],
        );
        self.fill_client(
            d.buffer(term).unwrap(),
            look,
            "Terminal",
            &["seb@silex ~/projets $ cargo test", "test result: ok."],
        );
        for w in [files, term] {
            d.damage_client(w, Rect::from_ltrb(0, 0, 4096, 4096));
            d.set_exposure(w, Exposure::Shareable);
        }
        // Le pointeur au repos sur le fond, loin de tout.
        d.handle(RawInput::PointerMove(Point::new(1200, 40)))
            .unwrap();
        (d, [files, term])
    }
}

/// Amène la fenêtre `id` en `to` par sa barre de titre, à la souris.
pub fn drag_window(d: &mut Desktop<'_, '_>, id: WindowId, to: Point) {
    d.focus_window(id).unwrap();
    let r = d.seat().stack().rect(id).unwrap();
    let grip = Point::new(r.x0() + 150, r.y0() + 18);
    let drop = Point::new(to.x + 150, to.y + 18);
    d.handle(RawInput::PointerDown(grip, Mouse::Primary))
        .unwrap();
    d.handle(RawInput::PointerMove(drop)).unwrap();
    d.handle(RawInput::PointerUp(drop, Mouse::Primary)).unwrap();
    assert_eq!(d.seat().stack().rect(id).unwrap().origin(), to);
}

/// Clic du bouton principal en `p`.
pub fn click(d: &mut Desktop<'_, '_>, p: Point) {
    d.handle(RawInput::PointerMove(p)).unwrap();
    d.handle(RawInput::PointerDown(p, Mouse::Primary)).unwrap();
    d.handle(RawInput::PointerUp(p, Mouse::Primary)).unwrap();
}

/// Touche brute appuyée ou relâchée.
pub fn key(raw: RawKey, key: Option<Key>, pressed: bool, mods: Mods) -> RawInput {
    RawInput::Key(KeyEvent {
        raw,
        key,
        pressed,
        mods,
    })
}

/// Appui puis relâchement de la touche Silex.
pub fn tap_silex(d: &mut Desktop<'_, '_>) {
    d.handle(key(RawKey::Silex, None, true, Mods::NONE))
        .unwrap();
    d.handle(key(RawKey::Silex, None, false, Mods::NONE))
        .unwrap();
}

/// Alt enfoncé puis Tab : le sélecteur est ouvert, Alt toujours tenu.
pub fn hold_alt_tab(d: &mut Desktop<'_, '_>) {
    let alt = Mods {
        alt: true,
        ..Mods::NONE
    };
    d.handle(key(RawKey::Alt, None, true, Mods::NONE)).unwrap();
    d.handle(key(RawKey::Tab, Some(Key::Tab), true, alt))
        .unwrap();
    d.handle(key(RawKey::Tab, Some(Key::Tab), false, alt))
        .unwrap();
}

/// Relâche Alt : le sélecteur valide.
pub fn release_alt(d: &mut Desktop<'_, '_>) {
    d.handle(key(RawKey::Alt, None, false, Mods::NONE)).unwrap();
}

/// Écran de l'essai, d'une couleur qu'aucun thème n'emploie.
pub fn screen(size: Size) -> Surface {
    Surface::new(size.width, size.height, Color::from_argb(0xFF00_FF00)).unwrap()
}

/// Image d'une surface.
pub fn pnm(s: &Surface) -> Pnm {
    let mut out = Pnm::new(PnmKind::Rgb, s.width() as usize, s.height() as usize);
    for (i, p) in s.data().iter().enumerate() {
        out.data[i * 3..i * 3 + 3].copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    out
}

/// Apparence d'un thème, schéma par défaut.
pub fn look(theme: Theme, dir: Dir) -> Look {
    Look {
        scheme: Scheme::DEFAULT,
        theme,
        dir,
        scale: None,
    }
}
