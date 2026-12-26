//! Sélecteur d'applications (Alt-Tab, charte 6.3 bis) : bandeau centré de
//! grandes cases, une par fenêtre, dans l'ordre que donne l'appelant (usage
//! récent).
//!
//! Une case de 176 × 160 : un aperçu de 160 × 100 (image fixe gardée par
//! l'appelant, [`Ui::set_image_draw`]) avec l'icône de l'application en
//! pastille de 32 px, ou, sans aperçu, l'icône de 64 px au centre du
//! puits ; dessous, le nom de l'application. Sous la rangée, le titre de la
//! fenêtre choisie. Une rangée plus longue que l'écran suit le curseur et
//! dit ce qui reste (« 3 autres »).
//!
//! **Rendu sur processeur : opaque, sans animation, immédiat.** Le verre
//! givré, l'ombre douce, la pose du bandeau et le glissement du curseur
//! sont seulement *déclarés* ([`Switcher::appear`], [`Switcher::glide`], et
//! un [`Item::Effect`] en tête de la liste quand des effets sont posés)
//! pour le futur rendu sur carte graphique.
//!
//! Clavier : Tab et Maj+Tab (Alt tenu ou non), flèches, Début, Fin ; Entrée
//! valide ([`ActionKind::Selected`]), Échap annule
//! ([`ActionKind::Dismissed`]). Le relâchement d'Alt, que seul le
//! compositeur voit (aucun widget ne reçoit les modificateurs seuls),
//! valide la fenêtre [`Switcher::chosen`] ; le compositeur pilote aussi par
//! [`Switcher::next`] et [`Switcher::previous`]. Tout est borné : [`MAX_WINDOWS`] fenêtres,
//! [`MAX_NAME_BYTES`] octets lus par nom, [`MAX_TITLE_BYTES`] par titre,
//! [`MAX_CASES`] cases dessinées.

use alloc::boxed::Box;
use alloc::vec::Vec;

use jaspe_geom::{Fixed, Point, Rect, Size};
use jaspe_icons::{IconId, IconSize};
use jaspe_theme::{Effects, Token, font};
use jaspe_ui::display::{ImageId, Pose, Transition};
use jaspe_ui::{
    ActionKind, Content, Dim, Dir, DisplayList, Event, EventCx, Item, Key, Kind, Material, Mods,
    PaintCx, Reply, Role, Style, TextId, TextStore, TextStyle, Ui, UiError, Widget, WidgetId,
};

use crate::launcher::{MAX_NAME_BYTES, centered, clip, digits, fill, kept};
use crate::look::FOCUS;

/// Fenêtres lues au plus dans le modèle.
pub const MAX_WINDOWS: usize = 64;
/// Octets lus au plus dans un titre de fenêtre.
pub const MAX_TITLE_BYTES: usize = 256;
/// Cases dessinées au plus.
pub const MAX_CASES: usize = 8;
/// Largeur d'une case (px).
pub const CASE_WIDTH: i32 = 176;
/// Hauteur d'une case (px).
pub const CASE_HEIGHT: i32 = 160;
/// Aperçu : largeur et hauteur (px).
pub const PREVIEW: (i32, i32) = (160, 100);

/// Pan des cases et du bandeau (px).
const PAN: u8 = 4;
/// Marge de la case autour de l'aperçu, et écart sous lui.
const PAD: i32 = 8;
/// Marge du bandeau autour de la rangée.
const BAND_PAD: i32 = 16;
/// Marge basse du bandeau.
const BAND_FOOT: i32 = 12;
/// Pastille de l'icône sur un aperçu (px).
const BADGE: i32 = 40;
/// Largeur gardée à « 3 autres ».
const REST: i32 = 80;
/// Largeur du bandeau sans fenêtre.
const EMPTY_WIDTH: i32 = 352;
/// Marge du bandeau au bord de l'écran.
const MARGIN: i32 = 24;

/// Fenêtres à montrer, fournies par l'appelant (le compositeur), dans
/// l'ordre d'usage récent : la fenêtre au premier plan d'abord.
pub trait WindowList: Send + Sync {
    /// Nombre de fenêtres.
    fn len(&self) -> usize;
    /// Aucune fenêtre ?
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Nom de l'application de la fenêtre `index`.
    fn name(&self, index: usize) -> &str;
    /// Titre de la fenêtre (vide par défaut : le nom seul).
    fn title(&self, _index: usize) -> &str {
        ""
    }
    /// Icône de l'application (atlas ou crochet [`Ui::set_icon_draw`]) ;
    /// sans elle, l'initiale du nom.
    fn icon(&self, _index: usize) -> Option<IconId> {
        None
    }
    /// Aperçu : image fixe de [`PREVIEW`] px que l'appelant dessine
    /// ([`Ui::set_image_draw`]) ; sans lui, l'icône seule.
    fn preview(&self, _index: usize) -> Option<ImageId> {
        None
    }
}

/// Textes du sélecteur, dans la langue de l'appelant.
#[derive(Clone, Copy, Debug)]
pub struct SwitcherTexts<'s> {
    /// Nom accessible sans fenêtre.
    pub name: &'s str,
    /// Fenêtres hors de la rangée (`{}` : leur nombre).
    pub rest: &'s str,
    /// Aucune fenêtre ouverte.
    pub empty: &'s str,
}

impl SwitcherTexts<'static> {
    /// Textes français.
    pub const FR: Self = Self {
        name: "Fenêtres",
        rest: "{} autres",
        empty: "Aucune fenêtre ouverte",
    };
}

/// Textes d'une case et la fenêtre qu'ils portent.
#[derive(Clone, Copy, Debug)]
struct Case {
    name: TextId,
    strong: TextId,
    initial: TextId,
    /// Titre de la fenêtre, montré sous la rangée quand elle est choisie
    /// (un texte par case : déplacer le curseur ne remet rien en forme).
    title: TextId,
    window: Option<usize>,
}

/// Géométrie du bandeau dans un rectangle donné.
#[derive(Clone, Copy, Debug)]
struct Band {
    rect: Rect,
    /// Coin de la première case.
    origin: Point,
    /// Cases montrées.
    cases: usize,
    /// Première fenêtre montrée.
    first: usize,
    /// Fenêtres hors de la rangée.
    hidden: usize,
}

/// Sélecteur d'applications.
pub struct Switcher {
    model: Box<dyn WindowList>,
    cursor: usize,
    /// Première fenêtre de la rangée (elle ne glisse que si le curseur en
    /// sort).
    first: usize,
    pressed: Option<usize>,
    effects: Option<Effects>,
    label: TextId,
    /// « Aucune fenêtre ouverte ».
    empty: TextId,
    /// Titre montré au dernier dessin (nom accessible).
    title: TextId,
    rest: TextId,
    cases: Vec<Case>,
    rest_template: Vec<u8>,
    /// Fenêtres cachées dites par `rest`.
    shown: Option<usize>,
    buf: Vec<u8>,
    num: Vec<u8>,
}

impl core::fmt::Debug for Switcher {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Switcher")
            .field("windows", &self.len())
            .field("cursor", &self.cursor)
            .finish_non_exhaustive()
    }
}

/// Pose dans les textes de `case` la fenêtre `window` du modèle.
fn load(case: &mut Case, texts: &mut TextStore<'_, '_>, model: &dyn WindowList, window: usize) {
    if case.window == Some(window) {
        return;
    }
    case.window = Some(window);
    let name = clip(model.name(window), MAX_NAME_BYTES);
    texts.set(case.name, name.as_bytes());
    texts.set(case.strong, name.as_bytes());
    let mut utf8 = [0u8; 4];
    let initial = name
        .chars()
        .find(|c| !c.is_whitespace())
        .map(|c| c.to_uppercase().next().unwrap_or(c));
    texts.set(
        case.initial,
        initial.map_or(&[][..], |c| c.encode_utf8(&mut utf8).as_bytes()),
    );
    let title = clip(model.title(window), MAX_TITLE_BYTES);
    texts.set(
        case.title,
        if title.is_empty() { name } else { title }.as_bytes(),
    );
}

impl Switcher {
    /// Ajoute un sélecteur qui remplit `parent` ; le curseur est sur la
    /// deuxième fenêtre (celle d'avant), comme après un premier Alt-Tab.
    ///
    /// # Errors
    /// Celles de [`Ui::add`] et de [`Ui::add_text`].
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        model: Box<dyn WindowList>,
        texts: &SwitcherTexts<'_>,
    ) -> Result<WidgetId, UiError> {
        let label = ui.add_text(
            kept(texts.name).as_slice(),
            TextStyle::label(font::CORPS),
            1,
        )?;
        let empty = ui.add_text(
            kept(texts.empty).as_slice(),
            TextStyle::label(font::TITRE),
            1,
        )?;
        let rest = ui.add_text(b"", TextStyle::label(font::LEGENDE), 1)?;
        let mut cases = Vec::with_capacity(MAX_CASES);
        for _ in 0..MAX_CASES {
            cases.push(Case {
                name: ui.add_text(b"", TextStyle::user(font::CORPS), 1)?,
                strong: ui.add_text(b"", TextStyle::user(font::CORPS_FORT), 1)?,
                initial: ui.add_text(b"", TextStyle::user(font::ENTETE), 1)?,
                title: ui.add_text(b"", TextStyle::user(font::TITRE), 1)?,
                window: None,
            });
        }
        let side = Fixed::from_int(CASE_WIDTH);
        let style = Style {
            width: Dim::Fill(1),
            height: Dim::Fill(1),
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: side,
                height: side,
            }))
        };
        let mut switcher = Self {
            model,
            cursor: 0,
            first: 0,
            pressed: None,
            effects: None,
            label,
            empty,
            title: empty,
            rest,
            cases,
            rest_template: kept(texts.rest),
            shown: None,
            buf: Vec::new(),
            num: Vec::new(),
        };
        switcher.cursor = usize::from(switcher.len() > 1);
        // Les textes des premières cases existent dès la création : le
        // budget par défaut de la première image les compte.
        let store = ui.texts_mut();
        let n = switcher.len();
        if let Some(c) = switcher.cases.get(switcher.cursor).filter(|_| n > 0) {
            switcher.title = c.title;
        }
        for (k, case) in switcher.cases.iter_mut().enumerate().take(n) {
            load(case, store, switcher.model.as_ref(), k);
        }
        ui.add(parent, style, switcher)
    }

    /// Fenêtres prises en compte (au plus [`MAX_WINDOWS`]).
    #[must_use]
    pub fn len(&self) -> usize {
        self.model.len().min(MAX_WINDOWS)
    }

    /// Aucune fenêtre ?
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Remplace la liste des fenêtres (curseur sur la deuxième) ;
    /// l'appelant redessine ([`Ui::update`]).
    pub fn set_model(&mut self, model: Box<dyn WindowList>) {
        self.model = model;
        self.cursor = usize::from(self.len() > 1);
        self.first = 0;
        self.pressed = None;
        self.shown = None;
        for c in &mut self.cases {
            c.window = None;
        }
    }

    /// Vide le sélecteur (fermé, ou verrouillé) : plus de fenêtre dans le
    /// modèle, et les noms, titres et initiales de la dernière ouverture sont
    /// mis à zéro dans le magasin de textes. L'appelant redessine.
    pub fn forget(&mut self, texts: &mut TextStore<'_, '_>) {
        struct Nothing;
        impl WindowList for Nothing {
            fn len(&self) -> usize {
                0
            }
            fn name(&self, _index: usize) -> &str {
                ""
            }
        }
        self.set_model(Box::new(Nothing));
        for c in &self.cases {
            for t in [c.name, c.strong, c.initial, c.title] {
                texts.scrub(t);
            }
        }
        texts.scrub(self.title);
    }

    /// Fenêtre choisie (rang dans le modèle) : celle que le relâchement
    /// d'Alt valide.
    #[must_use]
    pub fn chosen(&self) -> Option<usize> {
        (self.cursor < self.len()).then_some(self.cursor)
    }

    /// Choisit la fenêtre de rang `at`, si elle existe ; l'appelant redessine.
    pub fn choose(&mut self, at: usize) {
        if at < self.len() {
            self.cursor = at;
        }
    }

    /// Passe à la fenêtre suivante (en boucle) ; l'appelant redessine.
    pub fn next(&mut self) {
        let n = self.len();
        if n > 0 {
            self.cursor = self.cursor.saturating_add(1).checked_rem(n).unwrap_or(0);
        }
    }

    /// Passe à la fenêtre précédente (en boucle) ; l'appelant redessine.
    pub fn previous(&mut self) {
        let n = self.len();
        if n > 0 {
            self.cursor = self.cursor.checked_sub(1).unwrap_or(n.saturating_sub(1));
        }
    }

    /// Effets du thème et des préférences d'accessibilité : ils ne
    /// changent que ce que le sélecteur **déclare** au futur rendu sur
    /// carte graphique ; le rendu sur processeur reste opaque et immédiat.
    pub fn set_effects(&mut self, effects: Option<Effects>) {
        self.effects = effects;
    }

    /// Transition d'apparition **déclarée** du bandeau : fondu et légère
    /// mise à l'échelle, sur un fond en verre givré. Jamais jouée par le
    /// rendu sur processeur. [`Transition::NONE`] sans effets posés ou sous
    /// « Réduire les animations » ; sans matériau sous « Réduire la
    /// transparence ».
    #[must_use]
    pub fn appear(&self) -> Transition {
        let Some(e) = self.effects else {
            return Transition::NONE;
        };
        let backdrop = (e.blur_panel > 0).then_some(Material::Frost);
        let narrow = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
        if e.durations.1 == 0 {
            return Transition {
                backdrop,
                ..Transition::NONE
            };
        }
        Transition {
            duration_ms: narrow(e.durations.1),
            stagger_ms: 0,
            curve: e.curve.map(narrow),
            from: Pose {
                opacity: 0,
                scale: narrow(e.open_scale),
                ..Pose::REST
            },
            to: Pose::REST,
            backdrop,
        }
    }

    /// Durée **déclarée** du glissement du curseur d'une case à l'autre
    /// (ms ; 0 : il saute, comme toujours sur processeur).
    #[must_use]
    pub fn glide(&self) -> u32 {
        self.effects.map_or(0, |e| e.durations.1)
    }

    fn go(&mut self, to: usize) -> Reply {
        let to = to.min(self.len().saturating_sub(1));
        if to == self.cursor {
            return Reply::HANDLED;
        }
        self.cursor = to;
        Reply::REPAINT
    }

    fn key(&mut self, key: Key, mods: Mods, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        // Ctrl et Super appartiennent à d'autres raccourcis.
        if mods.ctrl || mods.logo {
            return Reply::IGNORED;
        }
        let (back, forth) = match cx.dir() {
            Dir::Ltr => (Key::Left, Key::Right),
            Dir::Rtl => (Key::Right, Key::Left),
        };
        let before = self.cursor;
        match key {
            Key::Escape => {
                cx.emit(ActionKind::Dismissed);
                return Reply::HANDLED;
            }
            Key::Enter => {
                if let Some(w) = self.chosen() {
                    cx.emit(ActionKind::Selected(w));
                }
                return Reply::HANDLED;
            }
            Key::Tab if mods.shift => self.previous(),
            Key::Tab => self.next(),
            k if k == back => self.previous(),
            k if k == forth => self.next(),
            Key::Home => self.cursor = 0,
            Key::End => self.cursor = self.len().saturating_sub(1),
            _ => return Reply::IGNORED,
        }
        if self.cursor == before {
            Reply::HANDLED
        } else {
            Reply::REPAINT
        }
    }

    /// Bandeau dans `r` : autant de cases que l'écran en porte, la rangée
    /// suit le curseur.
    fn band(&mut self, r: Rect) -> Band {
        let n = self.len();
        let w = i32::try_from(r.width()).unwrap_or(i32::MAX);
        let h = i32::try_from(r.height()).unwrap_or(i32::MAX);
        let room = w.saturating_sub(
            MARGIN
                .saturating_mul(2)
                .saturating_add(BAND_PAD.saturating_mul(2)),
        );
        let fit = |room: i32| {
            // Une case au moins, même sur un écran trop étroit : la
            // fenêtre choisie se voit toujours (le rognage fait le reste).
            usize::try_from(room / CASE_WIDTH)
                .unwrap_or(0)
                .clamp(1, MAX_CASES)
        };
        let mut cases = fit(room).min(n);
        if cases < n {
            // La place de « 3 autres ».
            cases = fit(room.saturating_sub(REST)).min(n);
        }
        let hidden = n.saturating_sub(cases);
        // La rangée ne glisse que pour garder le curseur en vue.
        let first = self
            .first
            .max(self.cursor.saturating_add(1).saturating_sub(cases))
            .min(self.cursor)
            .min(hidden);
        self.first = first;
        let row = CASE_WIDTH.saturating_mul(i32::try_from(cases.max(1)).unwrap_or(1));
        let extra = if hidden > 0 { REST } else { 0 };
        let mut bw = row
            .saturating_add(extra)
            .saturating_add(BAND_PAD.saturating_mul(2));
        let title = i32::try_from(font::TITRE.line_height).unwrap_or(24);
        let mut bh = BAND_PAD
            .saturating_add(CASE_HEIGHT)
            .saturating_add(PAD)
            .saturating_add(title)
            .saturating_add(BAND_FOOT);
        if n == 0 {
            // Sans fenêtre : le bandeau se réduit à sa phrase.
            bw = EMPTY_WIDTH;
            bh = BAND_PAD.saturating_add(title).saturating_add(BAND_FOOT);
        }
        let x = r.x0().saturating_add(w.saturating_sub(bw) / 2);
        let y = r.y0().saturating_add(h.saturating_sub(bh) / 2);
        Band {
            rect: Rect::from_ltrb(x, y, x.saturating_add(bw), y.saturating_add(bh)),
            origin: Point::new(x.saturating_add(BAND_PAD), y.saturating_add(BAND_PAD)),
            cases,
            first,
            hidden,
        }
    }

    /// Case `slot` de la rangée (miroir en droite-à-gauche).
    fn case_rect(band: &Band, slot: usize, dir: Dir) -> Rect {
        let col = match dir {
            Dir::Ltr => slot,
            Dir::Rtl => band.cases.saturating_sub(1).saturating_sub(slot),
        };
        let shift = match dir {
            Dir::Rtl if band.hidden > 0 => REST,
            _ => 0,
        };
        let x = band
            .origin
            .x
            .saturating_add(shift)
            .saturating_add(CASE_WIDTH.saturating_mul(i32::try_from(col).unwrap_or(0)));
        Rect::from_origin_size(
            Point::new(x, band.origin.y),
            Size::new(CASE_WIDTH.unsigned_abs(), CASE_HEIGHT.unsigned_abs()),
        )
    }

    /// Fenêtre sous `at`.
    fn window_at(&self, band: &Band, at: Point, dir: Dir) -> Option<usize> {
        (0..band.cases)
            .find(|&k| Self::case_rect(band, k, dir).contains(at))
            .map(|k| band.first.saturating_add(k))
    }

    /// Dessine la case `slot` (fenêtre `window`).
    fn case(
        &mut self,
        cx: &mut PaintCx<'_, '_, '_>,
        out: &mut DisplayList,
        slot: usize,
        window: usize,
        rect: Rect,
    ) {
        let s = cx.state();
        let chosen = window == self.cursor;
        if chosen {
            out.push(Item::Pan {
                rect,
                pan: PAN,
                color: Token::Selection,
            });
            out.push(Item::PanRing {
                rect,
                pan: PAN,
                width: FOCUS,
                color: Token::Focus,
            });
        }
        let well = Rect::from_origin_size(
            Point::new(rect.x0().saturating_add(PAD), rect.y0().saturating_add(PAD)),
            Size::new(PREVIEW.0.unsigned_abs(), PREVIEW.1.unsigned_abs()),
        );
        out.push(Item::Rect {
            rect: well,
            color: Token::Champ,
        });
        let Some(case) = self.cases.get_mut(slot) else {
            return;
        };
        load(case, cx.texts(), self.model.as_ref(), window);
        let case = *case;
        if chosen {
            self.title = case.title;
        }
        let icon = self.model.icon(window);
        let icon_at = |size: i32, x: i32, y: i32| Point::new(x, y).offset(size, size);
        match (self.model.preview(window), icon) {
            (Some(image), icon) => {
                out.push(Item::Image { rect: well, image });
                // L'icône en pastille, au coin bas du début de l'aperçu.
                if let Some(icon) = icon {
                    let x = match cx.dir() {
                        Dir::Ltr => well.x0(),
                        Dir::Rtl => well.x1().saturating_sub(BADGE),
                    };
                    let y = well.y1().saturating_sub(BADGE);
                    out.push(Item::Rect {
                        rect: Rect::from_ltrb(x, y, x.saturating_add(BADGE), well.y1()),
                        color: Token::Champ,
                    });
                    out.push(Item::Icon {
                        origin: icon_at(4, x, y),
                        icon,
                        size: IconSize::S32,
                        line: None,
                    });
                }
            }
            (None, Some(icon)) => out.push(Item::Icon {
                origin: icon_at(
                    0,
                    well.x0().saturating_add(PREVIEW.0.saturating_sub(64) / 2),
                    well.y0().saturating_add(PREVIEW.1.saturating_sub(64) / 2),
                ),
                icon,
                size: IconSize::S64,
                line: None,
            }),
            (None, None) => {
                let line = i32::try_from(font::ENTETE.line_height).unwrap_or(28);
                let y = well.y0().saturating_add(PREVIEW.1.saturating_sub(line) / 2);
                centered(
                    cx,
                    out,
                    case.initial,
                    Rect::from_ltrb(well.x0(), y, well.x1(), y.saturating_add(line)),
                    Token::TexteDoux,
                );
            }
        }
        // Filet : en clair, `champ` et `eleve` sont le même blanc.
        out.push(Item::PanRing {
            rect: well,
            pan: 0,
            width: 1,
            color: Token::Bordure,
        });
        let y = well.y1().saturating_add(PAD);
        let line = i32::try_from(font::CORPS.line_height).unwrap_or(20);
        centered(
            cx,
            out,
            if chosen { case.strong } else { case.name },
            Rect::from_ltrb(well.x0(), y, well.x1(), y.saturating_add(line)),
            if s.disabled {
                Token::TexteInactif
            } else {
                Token::Texte
            },
        );
    }

    /// Met à jour « 3 autres » si le nombre de fenêtres cachées a changé.
    fn rest_text(&mut self, cx: &mut PaintCx<'_, '_, '_>, hidden: usize) {
        if self.shown == Some(hidden) {
            return;
        }
        self.shown = Some(hidden);
        digits(hidden, &mut self.num);
        fill(&self.rest_template, &[&self.num], &mut self.buf);
        cx.texts().set(self.rest, &self.buf);
    }
}

impl Widget for Switcher {
    fn role(&self) -> Role {
        Role::List
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let band = self.band(cx.rect());
        let dir = cx.dir();
        match *event {
            Event::Key(key, mods) => self.key(key, mods, cx),
            Event::PointerDown {
                at,
                button: jaspe_ui::Button::Primary,
            } => {
                self.pressed = self.window_at(&band, at, dir);
                match self.pressed {
                    Some(w) => self.go(w),
                    None => Reply::HANDLED,
                }
            }
            Event::PointerUp { at, inside, .. } => {
                let Some(pressed) = self.pressed.take() else {
                    // Clic hors du bandeau : annuler.
                    if inside && !band.rect.contains(at) {
                        cx.emit(ActionKind::Dismissed);
                    }
                    return Reply::HANDLED;
                };
                if inside && self.window_at(&band, at, dir) == Some(pressed) {
                    cx.emit(ActionKind::Selected(pressed));
                }
                Reply::HANDLED
            }
            Event::PointerCancel | Event::FocusOut => {
                self.pressed = None;
                Reply::IGNORED
            }
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let dir = cx.dir();
        let band = self.band(cx.rect());
        if let Some(e) = self.effects
            && e.blur_panel > 0
        {
            out.push(Item::Effect {
                rect: band.rect,
                opacity: u8::MAX,
                elevation: e.elevation_max,
                material: Some(Material::Frost),
            });
        }
        out.push(Item::Strate {
            rect: band.rect,
            pan: PAN,
            offset: 2,
        });
        out.push(Item::Pan {
            rect: band.rect,
            pan: PAN,
            color: Token::Eleve,
        });
        out.push(Item::PanRing {
            rect: band.rect,
            pan: PAN,
            width: 1,
            color: Token::BordureForte,
        });
        self.rest_text(cx, band.hidden);
        self.title = self.empty;
        for slot in 0..band.cases {
            let window = band.first.saturating_add(slot);
            self.case(cx, out, slot, window, Self::case_rect(&band, slot, dir));
        }
        let row = CASE_WIDTH.saturating_mul(i32::try_from(band.cases).unwrap_or(0));
        if band.hidden > 0 {
            let x = match dir {
                Dir::Ltr => band.origin.x.saturating_add(row),
                Dir::Rtl => band.origin.x,
            };
            let line = i32::try_from(font::LEGENDE.line_height).unwrap_or(16);
            let y = band
                .origin
                .y
                .saturating_add(CASE_HEIGHT.saturating_sub(line) / 2);
            centered(
                cx,
                out,
                self.rest,
                Rect::from_ltrb(x, y, x.saturating_add(REST), y.saturating_add(line)),
                Token::TexteDoux,
            );
        }
        let line = i32::try_from(font::TITRE.line_height).unwrap_or(24);
        let y = band
            .rect
            .y1()
            .saturating_sub(BAND_FOOT)
            .saturating_sub(line);
        centered(
            cx,
            out,
            self.title,
            Rect::from_ltrb(
                band.rect.x0().saturating_add(BAND_PAD),
                y,
                band.rect.x1().saturating_sub(BAND_PAD),
                y.saturating_add(line),
            ),
            Token::Texte,
        );
    }

    fn name(&self) -> Option<TextId> {
        Some(if self.is_empty() {
            self.label
        } else {
            self.title
        })
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.extend([self.label, self.empty, self.rest]);
        for c in &self.cases {
            out.extend([c.name, c.strong, c.initial, c.title]);
        }
    }
}
