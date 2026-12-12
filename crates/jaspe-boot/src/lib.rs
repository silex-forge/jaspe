//! Menu de démarrage de Galet, sur la vraie boîte à outils de Jaspe :
//! mise en page ([`jaspe_layout`] par [`jaspe_ui`]), cœur d'interface,
//! liste ([`jaspe_widgets::List`]) et étiquettes ([`jaspe_widgets::Label`]),
//! dans un panneau à pans de la charte (`docs/design/galet.md`).
//!
//! Le texte vient de la source choisie par fonctionnalité Cargo :
//! `atlas` pour Galet (atlas pré-rendu de `jaspe-atlas`, aucun lecteur de
//! polices dans le chargeur), `engine` pour les images de référence et
//! les essais sur l'hôte.
//!
//! Le chargeur garde un seul objet, [`BootMenu`] :
//!
//! 1. [`BootMenu::new`] avec l'atlas, les entrées, l'entrée par défaut, le
//!    délai, la taille de l'écran et la palette ;
//! 2. à chaque touche lue par `ReadKeyStroke`, [`Key::from_uefi`] puis
//!    [`BootMenu::key`] ; chaque seconde, [`BootMenu::tick`] ; une
//!    [`Action`] rendue dit quoi démarrer ;
//! 3. après chaque changement, [`BootMenu::render`] redessine les dégâts
//!    dans le tampon arrière et les recopie, au format du GOP, dans le
//!    tampon d'image (ou dans le tampon d'un `Blt`) ; le rectangle rendu
//!    est celui qui a changé.
//!
//! `no_std` + `alloc`, sans `unsafe`, arithmétique vérifiée, jamais de
//! panique : toute erreur est rendue ([`BootError`]) et le chargeur peut
//! se replier sur la console texte (même état : [`BootMenu::selected`],
//! [`BootMenu::countdown`]).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

extern crate alloc;

mod icons;

pub use icons::{BootIcon, ICON_SOURCES_FNV};

use alloc::boxed::Box;
use alloc::vec::Vec;

use jaspe_geom::{Fixed, Point, Rect, Size};
use jaspe_icons::IconCache;
use jaspe_raster::Canvas;
use jaspe_theme::{AppPalette, Token, font, height, pan, strate};
use jaspe_ui::{
    ActionKind, Align, Axis, DisplayList, Edges, Fonts, GlyphCache, Input, Item, Justify, Kind,
    MemoryClipboard, Mods, PaintCx, Resources, Role, Space, Style, TextId, Ui, UiError, Widget,
    WidgetId,
};
use jaspe_widgets::{Label, List, ListModel};

/// Entrées au plus.
pub const MAX_ENTRIES: usize = 32;
/// Octets au plus d'un libellé d'entrée (au-delà : tronqué au caractère).
pub const MAX_LABEL_BYTES: usize = 128;
/// Côté au plus de l'écran, en pixels (tampon arrière borné : 16 Mio à
/// 2048 × 2048).
pub const MAX_SIDE: u32 = 2048;
/// Largeur du panneau.
const PANEL_W: i32 = 520;

/// Titre du panneau.
const TITLE: &str = "Silex — démarrage";
/// Aide du clavier, une fois le compte à rebours arrêté.
const HELP: &str = "Flèches : choisir   Entrée : démarrer   Échap : console";

/// Touche lue par `EFI_SIMPLE_TEXT_INPUT_PROTOCOL.ReadKeyStroke`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Flèche haut.
    Up,
    /// Flèche bas.
    Down,
    /// Début.
    Home,
    /// Fin.
    End,
    /// Entrée.
    Enter,
    /// Échap.
    Escape,
    /// Toute autre touche : arrête seulement le compte à rebours.
    Other,
}

impl Key {
    /// Touche d'un `EFI_INPUT_KEY` : code de balayage (0x01 haut, 0x02
    /// bas, 0x05 début, 0x06 fin, 0x17 Échap) ou caractère UCS-2 (0x0D
    /// Entrée).
    #[must_use]
    pub const fn from_uefi(scan_code: u16, unicode_char: u16) -> Self {
        match (scan_code, unicode_char) {
            (0x01, _) => Self::Up,
            (0x02, _) => Self::Down,
            (0x05, _) => Self::Home,
            (0x06, _) => Self::End,
            (0x17, _) => Self::Escape,
            (0, 0x0D) => Self::Enter,
            _ => Self::Other,
        }
    }
}

/// Ce que le chargeur fait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Démarrer l'entrée de ce rang.
    Boot(usize),
    /// Revenir à la console de secours (mode texte).
    Console,
}

/// Formats de pixels du GOP (`EFI_GRAPHICS_PIXEL_FORMAT`). Pour
/// `PixelBltOnly`, dessiner en [`GopFormat::Bgrx`] dans un tampon posé par
/// `Blt(EfiBltBufferToVideo)` ; pour `PixelBitMask`, se replier sur la
/// console texte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GopFormat {
    /// `PixelBlueGreenRedReserved8BitPerColor` : l'ordre de Jaspe (u32
    /// 0x00RRGGBB, petit-boutiste), octet réservé à zéro.
    Bgrx,
    /// `PixelRedGreenBlueReserved8BitPerColor` : rouge et bleu échangés.
    Rgbx,
}

impl GopFormat {
    /// Un pixel de Jaspe au format du GOP.
    #[must_use]
    pub const fn convert(self, argb: u32) -> u32 {
        match self {
            Self::Bgrx => argb & 0x00ff_ffff,
            Self::Rgbx => (argb & 0x0000_ff00) | ((argb >> 16) & 0xff) | ((argb & 0xff) << 16),
        }
    }
}

/// Refus du menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootError {
    /// Écran vide ou plus grand que [`MAX_SIDE`].
    Size,
    /// Tampon d'image trop court pour sa taille et son pas.
    Buffer,
    /// Mémoire refusée pour le tampon arrière (`largeur × hauteur × 4`
    /// octets, jusqu'à 16 Mio) : rien n'est construit, l'appelant se
    /// replie sur son menu en texte.
    Memory,
    /// Refus du cœur d'interface.
    Ui(UiError),
}

impl From<UiError> for BootError {
    fn from(e: UiError) -> Self {
        Self::Ui(e)
    }
}

/// Entrées du menu (libellés copiés, bornés) et leurs icônes de tête.
struct Entries {
    labels: Vec<Vec<u8>>,
    icons: Vec<Option<BootIcon>>,
}

impl ListModel for Entries {
    fn len(&self) -> usize {
        self.labels.len()
    }

    fn text(&self, index: usize, out: &mut Vec<u8>) {
        if let Some(e) = self.labels.get(index) {
            out.extend_from_slice(e);
        }
    }

    fn icon(&self, index: usize) -> Option<jaspe_icons::IconId> {
        self.icons.get(index).copied().flatten().map(BootIcon::id)
    }

    fn has_icons(&self) -> bool {
        self.icons.iter().any(Option::is_some)
    }
}

/// Panneau du menu : surface élevée à pans, strate, contour.
struct Panel;

impl Widget for Panel {
    fn role(&self) -> Role {
        Role::Group
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let p = u8::try_from(pan::FENETRE).unwrap_or(u8::MAX);
        out.push(Item::Strate {
            rect: r,
            pan: p,
            offset: u8::try_from(strate::FENETRE).unwrap_or(u8::MAX),
        });
        out.push(Item::Pan {
            rect: r,
            pan: p,
            color: Token::Eleve,
        });
        out.push(Item::PanRing {
            rect: r,
            pan: p,
            width: 1,
            color: Token::Bordure,
        });
    }
}

/// Le préfixe de `s` d'au plus `max` octets, coupé à une frontière de
/// caractère.
fn clip(s: &str, max: usize) -> &[u8] {
    let mut end = s.len().min(max);
    while end > 0 && !s.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    s.as_bytes().get(..end).unwrap_or_default()
}

/// « Démarrage dans N s » sans formatage.
fn countdown_text(out: &mut Vec<u8>, seconds: u32) {
    out.clear();
    out.extend_from_slice("Démarrage dans ".as_bytes());
    let mut digits = [0u8; 10];
    let mut n = 0usize;
    let mut v = seconds;
    loop {
        if let Some(d) = digits.get_mut(n) {
            *d = b'0'.saturating_add(u8::try_from(v % 10).unwrap_or(0));
        }
        n = n.saturating_add(1);
        v /= 10;
        if v == 0 {
            break;
        }
    }
    while n > 0 {
        n = n.saturating_sub(1);
        out.push(digits.get(n).copied().unwrap_or(b'0'));
    }
    out.extend_from_slice(b" s");
}

/// Menu de démarrage : interface, état du compte à rebours, tampon
/// arrière.
pub struct BootMenu<'f, 'a> {
    ui: Ui<'f, 'a>,
    title: WidgetId,
    list: WidgetId,
    hint: WidgetId,
    hint_text: TextId,
    countdown: Option<u32>,
    palette: AppPalette,
    size: Size,
    back: Vec<u32>,
    glyphs: GlyphCache,
    icons: IconCache,
    buf: Vec<u8>,
}

impl core::fmt::Debug for BootMenu<'_, '_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("BootMenu")
            .field("selected", &self.selected())
            .field("countdown", &self.countdown)
            .finish_non_exhaustive()
    }
}

impl<'f, 'a> BootMenu<'f, 'a> {
    /// Menu des `entries` (au plus [`MAX_ENTRIES`], libellés tronqués à
    /// [`MAX_LABEL_BYTES`]), `default` choisie, démarrée au bout de
    /// `seconds` secondes sans touche (0 : pas de compte à rebours), sur un
    /// écran de `size` en `palette`.
    ///
    /// # Errors
    /// [`BootError::Size`] pour un écran vide ou trop grand ;
    /// [`BootError::Memory`] si le tampon arrière ne peut pas être
    /// alloué ; celles du cœur d'interface.
    pub fn new(
        fonts: Fonts<'f, 'a>,
        entries: &[&str],
        default: usize,
        seconds: u32,
        size: Size,
        palette: AppPalette,
    ) -> Result<Self, BootError> {
        Self::with_icons(fonts, entries, &[], default, seconds, size, palette)
    }

    /// Comme [`BootMenu::new`], chaque entrée portant l'icône de tête de
    /// même rang dans `icons` (`None`, ou au-delà de `icons` : aucune). Dès
    /// qu'une entrée en porte une, tous les libellés s'alignent après la
    /// colonne d'icônes (24 px et 8 px d'écart, au bord de début de
    /// lecture) ; sans aucune icône, le menu est celui de
    /// [`BootMenu::new`], au pixel près.
    ///
    /// # Errors
    /// Celles de [`BootMenu::new`].
    #[allow(clippy::too_many_arguments)]
    pub fn with_icons(
        fonts: Fonts<'f, 'a>,
        entries: &[&str],
        icons: &[Option<BootIcon>],
        default: usize,
        seconds: u32,
        size: Size,
        palette: AppPalette,
    ) -> Result<Self, BootError> {
        if size.width == 0 || size.height == 0 || size.width > MAX_SIDE || size.height > MAX_SIDE {
            return Err(BootError::Size);
        }
        let pixels = usize::try_from(size.width)
            .unwrap_or(0)
            .saturating_mul(usize::try_from(size.height).unwrap_or(0));
        // La seule allocation dont la taille vient de l'écran, faite avant
        // tout le reste et faillible : si l'allocateur refuse, une erreur
        // et non l'arrêt du chargeur (`panic = "abort"`). Les autres
        // allocations sont petites et bornées (32 libellés de 128 octets,
        // une interface de quelques widgets).
        let mut back: Vec<u32> = Vec::new();
        back.try_reserve_exact(pixels)
            .map_err(|_| BootError::Memory)?;
        back.resize(pixels, 0);
        let mut root = Style::new(Kind::Stack(Axis::Vertical));
        root.align = Align::Center;
        root.justify = Justify::Center;
        let mut ui = Ui::new(fonts, root)?;
        ui.set_background(Token::Bureau);
        let mut panel = Style::new(Kind::Stack(Axis::Vertical));
        panel.width = jaspe_ui::Dim::Px(Fixed::from_int(PANEL_W));
        panel.padding = Edges::all(Space::L);
        panel.gap = Space::M;
        panel.align = Align::Stretch;
        let root_id = ui.root();
        let panel = ui.add(root_id, panel, Panel)?;
        let title = Label::add(&mut ui, panel, TITLE, font::TITRE, Token::Texte)?;
        let rows: Vec<Vec<u8>> = entries
            .iter()
            .take(MAX_ENTRIES)
            .map(|e| clip(e, MAX_LABEL_BYTES).to_vec())
            .collect();
        let count = rows.len();
        let icons: Vec<Option<BootIcon>> = icons.iter().take(count).copied().collect();
        if icons.iter().any(Option::is_some) {
            ui.set_icon_draw(icons::draw);
        }
        let model = Entries {
            labels: rows,
            icons,
        };
        let list = List::add(&mut ui, panel, Box::new(model), false)?;
        let mut ls = Style::new(Kind::Leaf(jaspe_ui::Content::Fixed {
            width: Fixed::ZERO,
            height: Fixed::ZERO,
        }));
        let row = i32::try_from(height::LIGNE).unwrap_or(0);
        ls.width = jaspe_ui::Dim::Fill(1);
        ls.height = jaspe_ui::Dim::Px(Fixed::from_int(
            row.saturating_mul(i32::try_from(count.max(1)).unwrap_or(1)),
        ));
        ui.set_style(list, ls)?;
        if count > 0 {
            let chosen = if default < count { default } else { 0 };
            ui.update::<List, _>(list, |l, _| {
                l.select(Some(chosen));
                (jaspe_ui::Reply::REPAINT, ())
            })?;
        }
        let countdown = (seconds > 0 && count > 0).then_some(seconds);
        let mut buf = Vec::new();
        match countdown {
            Some(s) => countdown_text(&mut buf, s),
            None => buf.extend_from_slice(HELP.as_bytes()),
        }
        let hint = Label::add(
            &mut ui,
            panel,
            core::str::from_utf8(&buf).unwrap_or(""),
            font::CORPS,
            Token::TexteDoux,
        )?;
        let hint_text = ui.get::<Label>(hint).map_or(TextId::new(0, 0), Label::text);
        let mut work = ui.default_work();
        ui.set_focus(Some(list), true, &mut work)?;
        Ok(Self {
            ui,
            title,
            list,
            hint,
            hint_text,
            countdown,
            palette,
            size,
            back,
            glyphs: GlyphCache::new(1 << 16),
            icons: IconCache::new(0),
            buf,
        })
    }

    /// Fait boucler les flèches haut et bas (de la dernière entrée à la
    /// première et inversement), comme l'ancien menu dessiné à la main de
    /// Galet ; elles ne bouclent pas par défaut. Rien n'est redessiné.
    pub fn set_wrap(&mut self, wrap: bool) {
        let _ = self.ui.update::<List, _>(self.list, |l, _| {
            l.set_wrap(wrap);
            (jaspe_ui::Reply::IGNORED, ())
        });
    }

    /// Entrée choisie (`None` : aucune entrée).
    #[must_use]
    pub fn selected(&self) -> Option<usize> {
        self.ui.get::<List>(self.list).and_then(List::selected)
    }

    /// Secondes restantes (`None` : arrêté par une touche, ou pas de
    /// compte à rebours).
    #[must_use]
    pub const fn countdown(&self) -> Option<u32> {
        self.countdown
    }

    /// Widgets du titre, de la liste et de la ligne d'aide.
    #[must_use]
    pub const fn widgets(&self) -> [WidgetId; 3] {
        [self.title, self.list, self.hint]
    }

    /// L'interface (lecture : rectangles, listes d'affichage).
    #[must_use]
    pub const fn ui(&self) -> &Ui<'f, 'a> {
        &self.ui
    }

    fn set_hint(&mut self) -> Result<(), BootError> {
        match self.countdown {
            Some(s) => countdown_text(&mut self.buf, s),
            None => {
                self.buf.clear();
                self.buf.extend_from_slice(HELP.as_bytes());
            }
        }
        self.ui.set_text(self.hint, self.hint_text, &self.buf)?;
        Ok(())
    }

    /// Une touche : flèches, Début et Fin dans la liste (les flèches
    /// bouclent après [`BootMenu::set_wrap`]),
    /// Entrée démarre l'entrée choisie, Échap rend la console. Toute
    /// touche arrête le compte à rebours.
    ///
    /// # Errors
    /// Celles du cœur d'interface.
    pub fn key(&mut self, key: Key) -> Result<Option<Action>, BootError> {
        if self.countdown.take().is_some() {
            self.set_hint()?;
        }
        let k = match key {
            Key::Up => jaspe_ui::Key::Up,
            Key::Down => jaspe_ui::Key::Down,
            Key::Home => jaspe_ui::Key::Home,
            Key::End => jaspe_ui::Key::End,
            Key::Enter => jaspe_ui::Key::Enter,
            Key::Escape => return Ok(Some(Action::Console)),
            Key::Other => return Ok(None),
        };
        let mut work = self.ui.default_work();
        self.ui.dispatch(
            Input::KeyDown(k, Mods::NONE),
            &mut MemoryClipboard::default(),
            &mut work,
        )?;
        let list = self.list;
        // Toutes les actions sont vidées (pas d'arrêt au premier trouvé).
        let activated = self
            .ui
            .drain_actions()
            .filter(|act| act.id == list && act.kind == ActionKind::Activated)
            .count()
            > 0;
        Ok(if activated {
            self.selected().map(Action::Boot)
        } else {
            None
        })
    }

    /// Une seconde écoulée ; à zéro, l'entrée choisie démarre.
    ///
    /// # Errors
    /// Celles du cœur d'interface.
    pub fn tick(&mut self) -> Result<Option<Action>, BootError> {
        let Some(left) = self.countdown.and_then(|s| s.checked_sub(1)) else {
            return Ok(None);
        };
        if left == 0 {
            self.countdown = None;
            return Ok(self.selected().map(Action::Boot));
        }
        self.countdown = Some(left);
        self.set_hint()?;
        Ok(None)
    }

    /// Met en page, redessine les dégâts dans le tampon arrière et les
    /// recopie au format `format` dans `out` (le tampon d'image du GOP,
    /// `stride` pixels par ligne, `PixelsPerScanLine`). Rend le rectangle
    /// recopié (vide : rien n'a changé) : pour `PixelBltOnly`, c'est le
    /// rectangle à poser par `Blt`.
    ///
    /// # Errors
    /// [`BootError::Buffer`] si `out` est trop court ; celles du cœur
    /// d'interface.
    pub fn render(
        &mut self,
        out: &mut [u32],
        stride: usize,
        format: GopFormat,
    ) -> Result<Rect, BootError> {
        let w = usize::try_from(self.size.width).unwrap_or(0);
        let h = usize::try_from(self.size.height).unwrap_or(0);
        let need = stride
            .checked_mul(h.saturating_sub(1))
            .and_then(|n| n.checked_add(w));
        if stride < w || need.is_none_or(|n| out.len() < n) {
            return Err(BootError::Buffer);
        }
        let mut work = self.ui.default_work();
        self.ui.frame(self.size, &mut work)?;
        let damage = self.ui.take_damage();
        let Ok(mut canvas) = Canvas::new(&mut self.back, self.size.width, self.size.height, w)
        else {
            return Err(BootError::Buffer);
        };
        let mut res = Resources {
            palette: self.palette,
            glyphs: &mut self.glyphs,
            icons: &mut self.icons,
        };
        self.ui
            .render(&mut canvas, Point::ORIGIN, &damage, &mut res);
        let r = damage.bounds();
        let (x0, x1) = (
            usize::try_from(r.x0()).unwrap_or(0),
            usize::try_from(r.x1()).unwrap_or(0).min(w),
        );
        for y in usize::try_from(r.y0()).unwrap_or(0)..usize::try_from(r.y1()).unwrap_or(0).min(h) {
            let src = self.back.get(y.saturating_mul(w)..).unwrap_or_default();
            let dst = out.get_mut(y.saturating_mul(stride)..).unwrap_or_default();
            for (d, s) in dst.iter_mut().zip(src).take(x1).skip(x0) {
                *d = format.convert(*s);
            }
        }
        Ok(r)
    }

    /// Tampon arrière (pixels de Jaspe, `size.width` par ligne).
    #[must_use]
    pub fn back_buffer(&self) -> &[u32] {
        &self.back
    }
}
