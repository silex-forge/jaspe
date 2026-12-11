//! Menu de démarrage tel que Galet le dessinerait avec la variante (a) de
//! `docs/design/galet.md` : primitives de `jaspe-raster`, couleurs de
//! `jaspe-theme`, glyphes posés un à un (avance arrondie au pixel, sans
//! crénage ni mise en forme : exactement ce que permet un atlas de glyphes
//! pré-rastérisés). Ici, sur l'hôte, les glyphes viennent du rastériseur
//! de `jaspe-text` à la taille de l'atlas ; les masques sont les mêmes.
//!
//! Partagé par l'exemple `menu-demarrage` et par son test (images de
//! référence dans les deux thèmes, clavier, formats de pixels du GOP).

use jaspe_geom::{Fixed, PanRect, Point, Rect};
use jaspe_raster::{Canvas, Color};
use jaspe_text::{Font, GlyphCache};
use jaspe_theme::{AppPalette, Rgb};

/// Taille des glyphes de l'atlas (px par em).
pub const TEXT_PX: i32 = 16;
/// Hauteur d'une entrée.
const ROW: i32 = 36;
/// Marge intérieure du panneau.
const PAD: i32 = 24;
/// Largeur du panneau.
const PANEL_W: i32 = 520;
/// Pan des coins à 45°.
const PAN: u32 = 6;
/// Barre de l'entrée choisie.
const BAR: i32 = 3;

/// Touches qu'un chargeur lit par `EFI_SIMPLE_TEXT_INPUT_PROTOCOL.ReadKeyStroke`
/// (codes de balayage 0x01 haut, 0x02 bas, 0x05 début, 0x06 fin, 0x17
/// Échap ; caractère 0x0D pour Entrée).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Home,
    End,
    Enter,
    Escape,
    /// Toute autre touche : arrête seulement le compte à rebours.
    Other,
}

/// Ce que le chargeur fait après une touche.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Démarrer l'entrée de ce rang.
    Boot(usize),
    /// Revenir à la console de secours (mode texte).
    Console,
}

/// État du menu : entrée choisie et compte à rebours (secondes, `None`
/// quand l'utilisateur a touché le clavier).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootMenu {
    pub selected: usize,
    pub count: usize,
    pub countdown: Option<u32>,
}

impl BootMenu {
    #[must_use]
    pub const fn new(count: usize, default: usize, seconds: u32) -> Self {
        Self {
            selected: if default < count { default } else { 0 },
            count,
            countdown: Some(seconds),
        }
    }

    /// Une touche : flèches bouclantes, Début et Fin, Entrée démarre,
    /// Échap rend la console. Toute touche arrête le compte à rebours.
    pub fn key(&mut self, key: Key) -> Option<Action> {
        self.countdown = None;
        let last = self.count.checked_sub(1)?;
        match key {
            Key::Up => self.selected = self.selected.checked_sub(1).unwrap_or(last),
            Key::Down => {
                self.selected = if self.selected >= last {
                    0
                } else {
                    self.selected.saturating_add(1)
                };
            }
            Key::Home => self.selected = 0,
            Key::End => self.selected = last,
            Key::Enter => return Some(Action::Boot(self.selected)),
            Key::Escape => return Some(Action::Console),
            Key::Other => {}
        }
        None
    }

    /// Une seconde écoulée ; à zéro, l'entrée choisie démarre.
    pub fn tick(&mut self) -> Option<Action> {
        let left = self.countdown?.checked_sub(1)?;
        self.countdown = Some(left);
        (left == 0).then_some(Action::Boot(self.selected))
    }
}

/// Formats de pixels du GOP (`EFI_GRAPHICS_PIXEL_FORMAT`) qu'un chargeur
/// rencontre. `PixelBltOnly` se dessine dans un tampon BGRX posé par `Blt`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GopFormat {
    /// `PixelBlueGreenRedReserved8BitPerColor` : l'ordre de Jaspe (u32
    /// 0xXXRRGGBB, petit-boutiste), recopié tel quel.
    Bgrx,
    /// `PixelRedGreenBlueReserved8BitPerColor` : rouge et bleu échangés.
    Rgbx,
}

/// Convertit sur place un tampon dessiné par Jaspe vers le format du GOP.
pub fn to_gop(px: &mut [u32], format: GopFormat) {
    if format == GopFormat::Rgbx {
        for p in px {
            *p = (*p & 0x0000_ff00) | ((*p >> 16) & 0xff) | ((*p & 0xff) << 16);
        }
    }
}

const fn color(c: Rgb) -> Color {
    Color::from_argb(c.argb())
}

/// Texte posé glyphe à glyphe ; rend l'abscisse après le dernier.
fn text(
    canvas: &mut Canvas<'_>,
    font: &Font<'_>,
    cache: &mut GlyphCache,
    font_id: u32,
    s: &str,
    at: Point,
    ink: Color,
) -> i32 {
    let upem = i32::from(font.units_per_em());
    let mut x = at.x;
    for c in s.chars() {
        let Some(g) = font.glyph_index(c) else {
            continue;
        };
        let adv = i32::from(font.advance(g))
            .saturating_mul(TEXT_PX)
            .saturating_add(upem / 2)
            / upem;
        if let Ok(Some(img)) = cache.glyph(font_id, font, g, Fixed::from_int(TEXT_PX), 0) {
            img.draw(canvas, Point::new(x, at.y), ink);
        }
        x = x.saturating_add(adv);
    }
    x
}

/// Dessine le menu entier (le chargeur n'a pas de dégâts à suivre : un
/// écran par touche, au plus quelques fois par seconde).
#[allow(clippy::too_many_arguments)]
pub fn draw(
    canvas: &mut Canvas<'_>,
    size: (i32, i32),
    p: &AppPalette,
    regular: &Font<'_>,
    strong: &Font<'_>,
    cache: &mut GlyphCache,
    entries: &[&str],
    menu: &BootMenu,
) {
    let (w, h) = size;
    canvas.fill_rect(Rect::from_ltrb(0, 0, w, h), color(p.bureau));
    let rows = i32::try_from(entries.len()).unwrap_or(0);
    let panel_h = PAD * 2 + 40 + rows * ROW + 16 + 28;
    let x0 = (w - PANEL_W) / 2;
    let y0 = (h - panel_h) / 2;
    let r = Rect::from_ltrb(x0, y0, x0 + PANEL_W, y0 + panel_h);
    canvas.fill_strate(&PanRect::new(r, PAN), 4, color(p.strate));
    canvas.fill_pan(&PanRect::new(r, PAN), color(p.eleve));
    canvas.stroke_pan(&PanRect::new(r, PAN), 1, color(p.bordure));
    let ink = color(p.texte);
    let soft = color(p.texte_doux);
    text(
        canvas,
        strong,
        cache,
        1,
        "Silex — démarrage",
        Point::new(x0 + PAD, y0 + PAD + 18),
        ink,
    );
    let list_y = y0 + PAD + 40;
    for (k, label) in entries.iter().enumerate() {
        let ki = i32::try_from(k).unwrap_or(0);
        let top = list_y + ki * ROW;
        let row = Rect::from_ltrb(x0 + 1, top, x0 + PANEL_W - 1, top + ROW);
        let chosen = k == menu.selected;
        if chosen {
            canvas.fill_rect(row, color(p.selection));
            canvas.fill_rect(
                Rect::from_ltrb(row.x0(), top, row.x0() + BAR, top + ROW),
                color(p.encre),
            );
        }
        let font = if chosen { strong } else { regular };
        let id = u32::from(chosen);
        text(
            canvas,
            font,
            cache,
            id,
            label,
            Point::new(x0 + PAD, top + 23),
            ink,
        );
    }
    let foot = list_y + rows * ROW + 16;
    canvas.fill_rect(
        Rect::from_ltrb(x0 + PAD, foot, x0 + PANEL_W - PAD, foot + 1),
        color(p.bordure),
    );
    let mut buf = [0u8; 48];
    let hint = match menu.countdown {
        Some(left) => {
            let n = write_countdown(&mut buf, left);
            core::str::from_utf8(&buf[..n]).unwrap_or("")
        }
        None => "Flèches : choisir   Entrée : démarrer   Échap : console",
    };
    text(
        canvas,
        regular,
        cache,
        0,
        hint,
        Point::new(x0 + PAD, foot + 22),
        soft,
    );
}

/// « Démarrage dans N s » sans `format!` (le chargeur n'a pas `std`).
fn write_countdown(out: &mut [u8; 48], s: u32) -> usize {
    let head = "Démarrage dans ".as_bytes();
    out[..head.len()].copy_from_slice(head);
    let mut n = head.len();
    let mut digits = [0u8; 10];
    let mut d = 0;
    let mut v = s;
    loop {
        digits[d] = b'0' + u8::try_from(v % 10).unwrap_or(0);
        d += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    while d > 0 {
        d -= 1;
        out[n] = digits[d];
        n += 1;
    }
    out[n..n + 2].copy_from_slice(b" s");
    n + 2
}
