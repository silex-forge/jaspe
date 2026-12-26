//! Lanceur d'applications (charte 6.3) : grille plein écran de grandes
//! icônes, recherche dès la première lettre, pages.
//!
//! Une tuile de 152 × 160 : icône de 64 px (de l'atlas, ou pré-rendue à
//! l'installation et dessinée par le crochet de l'appelant,
//! [`Ui::set_icon_draw`]) sur un puits `champ` de 96 px, nom en
//! `corps`, rôle (libellé secondaire, pour les pierres : « Kernel » sous
//! « Basalte ») en `legende` `texte_doux`. Sept colonnes et quatre rangées
//! au plus par page ; au-delà, des pages.
//!
//! **Rendu sur processeur : opaque, sans animation, immédiat.** L'effet
//! d'apparition en profondeur et le fond flouté sont seulement *déclarés*
//! ([`Launcher::appear`], [`Launcher::disappear`], et un
//! [`Item::Effect`] en tête de la liste quand des effets sont posés par
//! [`Launcher::set_effects`]) pour le futur rendu sur carte graphique ;
//! le rendu sur processeur les ignore.
//!
//! La liste des applications vient d'un [`AppList`] de l'appelant : le
//! widget ne lit aucun fichier. Tout est borné : [`MAX_APPS`] applications,
//! [`MAX_NAME_BYTES`] octets lus par nom ou rôle (un nom hostile d'un
//! mégaoctet ne coûte pas plus), [`MAX_QUERY_BYTES`] octets de recherche,
//! [`MAX_TILES`] tuiles dessinées, recherche en temps linéaire.

use alloc::boxed::Box;
use alloc::vec::Vec;

use jaspe_geom::{Fixed, Point, Rect, Size};
use jaspe_icons::{IconId, IconSize};
use jaspe_theme::{Effects, Token, font};
use jaspe_ui::display::{Pose, Transition};
use jaspe_ui::{
    ActionKind, Content, Dim, Dir, DisplayList, Event, EventCx, Item, Key, Kind, Material, Mods,
    PaintCx, Reply, Role, Style, TextId, TextStore, TextStyle, Ui, UiError, Widget, WidgetId,
};

use crate::look::{BORDER, FOCUS};

/// Applications prises du modèle, au plus.
pub const MAX_APPS: usize = 4096;
/// Octets lus au plus d'un nom ou d'un rôle (affichage et recherche).
pub const MAX_NAME_BYTES: usize = 96;
/// Octets de la recherche, au plus.
pub const MAX_QUERY_BYTES: usize = 32;
/// Colonnes d'une page, au plus.
pub const MAX_COLUMNS: usize = 7;
/// Rangées d'une page, au plus.
pub const MAX_PAGE_ROWS: usize = 4;
/// Tuiles dessinées, au plus (une page).
pub const MAX_TILES: usize = MAX_COLUMNS * MAX_PAGE_ROWS;
/// Octets gardés au plus de chaque chaîne de [`LauncherTexts`].
pub const MAX_LABEL_BYTES: usize = 256;

/// Largeur d'une tuile (px).
pub const TILE_WIDTH: i32 = 152;
/// Hauteur d'une tuile (px).
pub const TILE_HEIGHT: i32 = 160;
/// Côté du puits de l'icône (px).
pub const WELL: i32 = 96;
/// Côté de l'icône (px).
pub const ICON: i32 = 64;

/// Pan des tuiles et des puits (surface flottante, charte 4.2).
const PAN: u8 = 4;
/// Marge autour du champ de recherche et de la grille.
const MARGIN: i32 = 24;
/// Haut du champ de recherche.
const FIELD_TOP: i32 = 32;
/// Largeur et hauteur du champ de recherche.
const FIELD: (i32, i32) = (480, 40);
/// Marge intérieure du champ, écart entre la loupe et le texte.
const FIELD_PAD: i32 = 12;
const FIELD_GAP: i32 = 8;
/// Écart entre le champ et la grille.
const GRID_TOP: i32 = 24;
/// Hauteur réservée au pied (marques et libellé des pages).
const FOOT: i32 = 56;
/// Marge du texte dans une tuile.
const TILE_PAD: i32 = 8;
/// Marque d'une page et son écart.
const MARK: i32 = 8;
/// Marques dessinées au plus ; au-delà, le libellé seul dit la page.
const MAX_MARKS: usize = 9;
/// Défilement de la molette qui tourne une page (px).
const WHEEL_PAGE: i32 = 120;

/// Source des applications. Le widget n'en lit que ce qu'il montre ou
/// cherche, et jamais plus de [`MAX_NAME_BYTES`] octets par chaîne.
pub trait AppList: Send + Sync {
    /// Nombre d'applications.
    fn len(&self) -> usize;
    /// Aucune application ?
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Nom de l'application `index`.
    fn name(&self, index: usize) -> &str;
    /// Libellé secondaire (rôle d'une pierre : « Kernel » pour Basalte) ;
    /// vide par défaut.
    fn role(&self, _index: usize) -> &str {
        ""
    }
    /// Icône de [`ICON`] px de côté : de l'atlas de l'interface, ou
    /// pré-rendue à l'installation et dessinée par le crochet de
    /// l'appelant ([`Ui::set_icon_draw`]) ; sans elle, l'initiale du nom.
    fn icon(&self, _index: usize) -> Option<IconId> {
        None
    }
}

/// Chaînes du lanceur, déjà traduites par l'appelant (catalogue de
/// messages). `{}` marque la place de la recherche (`no_result`) ou des
/// numéros (`page` : page courante puis nombre de pages).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LauncherTexts<'s> {
    /// Nom accessible du lanceur quand aucune tuile n'est choisie.
    pub name: &'s str,
    /// Invite du champ de recherche vide.
    pub search: &'s str,
    /// Titre quand il n'y a aucune application.
    pub empty: &'s str,
    /// Phrase d'aide sous ce titre.
    pub empty_hint: &'s str,
    /// Titre quand la recherche ne trouve rien ; `{}` : le texte cherché.
    pub no_result: &'s str,
    /// Phrase d'aide sous ce titre.
    pub no_result_hint: &'s str,
    /// Pied quand tout tient sur une page : ce que font les touches.
    pub help: &'s str,
    /// Libellé des pages ; `{}` : page courante, puis nombre de pages.
    pub page: &'s str,
}

impl LauncherTexts<'static> {
    /// Texte français source.
    pub const FR: Self = Self {
        name: "Applications",
        search: "Rechercher une application",
        empty: "Aucune application",
        empty_hint: "Les applications que vous installerez apparaîtront ici.",
        no_result: "Aucun résultat pour « {} »",
        no_result_hint: "Vérifiez l'orthographe, ou effacez la recherche avec Échap.",
        help: "Flèches : choisir    Entrée : ouvrir    Échap : fermer",
        page: "Page {} sur {}",
    };
}

/// Textes d'une tuile de la page et l'application qu'ils portent.
#[derive(Clone, Copy, Debug)]
struct Slot {
    name: TextId,
    /// Le même nom en gras, montré quand la tuile est choisie (un texte par
    /// tuile : déplacer le curseur ne remet rien en forme).
    strong: TextId,
    role: TextId,
    initial: TextId,
    app: Option<u32>,
}

/// Géométrie d'une page pour un rectangle donné.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Page {
    field: Rect,
    cols: usize,
    rows: usize,
    /// Coin haut gauche de la grille.
    origin: Point,
    /// Haut des marques de page.
    foot: i32,
}

impl Page {
    /// La page de `r` pour `count` tuiles : moins d'une rangée se centre.
    fn of(r: Rect, count: usize) -> Self {
        let w = i32::try_from(r.width()).unwrap_or(i32::MAX);
        let fw = FIELD
            .0
            .min(w.saturating_sub(MARGIN.saturating_mul(2)))
            .max(0);
        let fx = r.x0().saturating_add(w.saturating_sub(fw) / 2);
        let fy = r.y0().saturating_add(FIELD_TOP);
        let field = Rect::from_ltrb(fx, fy, fx.saturating_add(fw), fy.saturating_add(FIELD.1));
        let top = field.y1().saturating_add(GRID_TOP);
        let foot = r.y1().saturating_sub(FOOT);
        let cols = w.saturating_sub(MARGIN.saturating_mul(2)) / TILE_WIDTH;
        let rows = foot.saturating_sub(top) / TILE_HEIGHT;
        let cols = usize::try_from(cols)
            .unwrap_or(0)
            .min(MAX_COLUMNS)
            .min(count.max(1));
        let rows = usize::try_from(rows).unwrap_or(0).min(MAX_PAGE_ROWS);
        let gw = TILE_WIDTH.saturating_mul(i32::try_from(cols).unwrap_or(0));
        Self {
            field,
            cols,
            rows,
            origin: Point::new(r.x0().saturating_add(w.saturating_sub(gw) / 2), top),
            foot,
        }
    }

    const fn tiles(&self) -> usize {
        self.cols.saturating_mul(self.rows)
    }

    /// Rectangle de la tuile `slot` de la page.
    fn tile(&self, slot: usize, dir: Dir) -> Rect {
        let col = slot.checked_rem(self.cols).unwrap_or(0);
        let row = slot.checked_div(self.cols).unwrap_or(0);
        let col = match dir {
            Dir::Ltr => col,
            Dir::Rtl => self.cols.saturating_sub(1).saturating_sub(col),
        };
        let x = self
            .origin
            .x
            .saturating_add(TILE_WIDTH.saturating_mul(i32::try_from(col).unwrap_or(0)));
        let y = self
            .origin
            .y
            .saturating_add(TILE_HEIGHT.saturating_mul(i32::try_from(row).unwrap_or(0)));
        Rect::from_ltrb(
            x,
            y,
            x.saturating_add(TILE_WIDTH),
            y.saturating_add(TILE_HEIGHT),
        )
    }

    /// Tuile de la page sous `at`.
    fn slot_at(&self, at: Point, dir: Dir) -> Option<usize> {
        (0..self.tiles()).find(|&k| self.tile(k, dir).contains(at))
    }

    /// Rectangle de la marque de la page `k` sur `pages`.
    fn mark(&self, r: Rect, k: usize, pages: usize) -> Rect {
        let n = i32::try_from(pages).unwrap_or(0);
        let k = i32::try_from(k).unwrap_or(0);
        let total = n
            .saturating_mul(MARK)
            .saturating_add(n.saturating_sub(1).max(0).saturating_mul(MARK));
        let w = i32::try_from(r.width()).unwrap_or(0);
        let x = r
            .x0()
            .saturating_add(w.saturating_sub(total) / 2)
            .saturating_add(k.saturating_mul(MARK.saturating_mul(2)));
        Rect::from_ltrb(
            x,
            self.foot,
            x.saturating_add(MARK),
            self.foot.saturating_add(MARK),
        )
    }
}

/// Lanceur d'applications.
pub struct Launcher {
    model: Box<dyn AppList>,
    /// Recherche (UTF-8, au plus [`MAX_QUERY_BYTES`]).
    query: Vec<u8>,
    /// Applications montrées (rangs dans le modèle), dans l'ordre.
    matches: Vec<u32>,
    /// Tuile du curseur (rang dans `matches`).
    cursor: usize,
    /// Tuile survolée et tuile pressée (rangs dans `matches`).
    hover: Option<usize>,
    pressed: Option<Option<usize>>,
    /// Reste de molette en attente d'une page.
    wheel: i32,
    effects: Option<Effects>,
    // Textes : fixes (créés à l'ajout), puis ceux des tuiles (au dessin).
    label: TextId,
    prompt: TextId,
    typed: TextId,
    title: TextId,
    hint: TextId,
    pager: TextId,
    slots: Vec<Slot>,
    /// Nom en 600 de la tuile du curseur.
    // Chaînes gardées (bornées).
    name: Vec<u8>,
    empty: (Vec<u8>, Vec<u8>),
    no_result: (Vec<u8>, Vec<u8>),
    /// Ce que font les touches, au pied d'une page unique.
    help: Vec<u8>,
    page: Vec<u8>,
    /// Ce que portent les textes fixes : révision de l'état montré.
    rev: u32,
    shown: Option<u32>,
    buf: Vec<u8>,
}

impl core::fmt::Debug for Launcher {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Launcher")
            .field("apps", &self.model.len())
            .field("shown", &self.matches.len())
            .field("cursor", &self.cursor)
            .finish_non_exhaustive()
    }
}

/// Début de `s` d'au plus `max` octets, coupé sur une frontière de
/// caractère : coût indépendant de la longueur de `s`.
pub(crate) fn clip(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    // Au plus trois octets de continuation à reculer.
    while end > 0 && !s.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    s.get(..end).unwrap_or("")
}

/// Caractère replié pour la recherche : minuscule, sans les accents du
/// latin courant (« geode » trouve « Géode »).
fn fold(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'à'..='å' => 'a',
        'ç' => 'c',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ñ' => 'n',
        'ò'..='ö' | 'ø' => 'o',
        'ù'..='ü' => 'u',
        'ý' | 'ÿ' => 'y',
        _ => c,
    }
}

/// Recherche repliée, prête à être comparée : caractères et table des
/// reports de Knuth, Morris et Pratt (temps linéaire, même contre un nom
/// fait pour ralentir une recherche naïve).
struct Needle {
    chars: [char; MAX_QUERY_BYTES],
    fail: [u8; MAX_QUERY_BYTES],
    len: usize,
}

impl Needle {
    fn new(query: &[u8]) -> Self {
        let mut n = Self {
            chars: ['\0'; MAX_QUERY_BYTES],
            fail: [0; MAX_QUERY_BYTES],
            len: 0,
        };
        let text = core::str::from_utf8(query).unwrap_or("");
        for (slot, c) in n.chars.iter_mut().zip(text.trim().chars()) {
            *slot = fold(c);
            n.len = n.len.saturating_add(1);
        }
        let mut k = 0usize;
        for i in 1..n.len {
            let c = n.chars.get(i).copied();
            while k > 0 && n.chars.get(k).copied() != c {
                k = n
                    .fail
                    .get(k.saturating_sub(1))
                    .copied()
                    .map_or(0, usize::from);
            }
            if n.chars.get(k).copied() == c {
                k = k.saturating_add(1);
            }
            if let Some(f) = n.fail.get_mut(i) {
                *f = u8::try_from(k).unwrap_or(0);
            }
        }
        n
    }

    /// `text` (ses [`MAX_NAME_BYTES`] premiers octets) contient-il la
    /// recherche ? Une recherche vide est partout.
    fn inside(&self, text: &str) -> bool {
        if self.len == 0 {
            return true;
        }
        let mut k = 0usize;
        for c in clip(text, MAX_NAME_BYTES).chars().map(fold) {
            while k > 0 && self.chars.get(k).copied() != Some(c) {
                k = self
                    .fail
                    .get(k.saturating_sub(1))
                    .copied()
                    .map_or(0, usize::from);
            }
            if self.chars.get(k).copied() == Some(c) {
                k = k.saturating_add(1);
            }
            if k == self.len {
                return true;
            }
        }
        false
    }
}

/// Recopie `template` dans `out` (vidé), chaque `{}` remplacé par
/// l'argument suivant.
pub(crate) fn fill(template: &[u8], args: &[&[u8]], out: &mut Vec<u8>) {
    out.clear();
    let mut args = args.iter();
    let mut rest = template;
    while let Some(at) = rest.windows(2).position(|w| w == b"{}") {
        out.extend_from_slice(rest.get(..at).unwrap_or(&[]));
        out.extend_from_slice(args.next().copied().unwrap_or(&[]));
        rest = rest.get(at.saturating_add(2)..).unwrap_or(&[]);
    }
    out.extend_from_slice(rest);
}

/// Écrit `n` en chiffres dans `out` (vidé).
pub(crate) fn digits(mut n: usize, out: &mut Vec<u8>) {
    out.clear();
    loop {
        out.push(b'0'.saturating_add(u8::try_from(n.checked_rem(10).unwrap_or(0)).unwrap_or(0)));
        n = n.checked_div(10).unwrap_or(0);
        if n == 0 {
            break;
        }
    }
    out.reverse();
}

/// Pose dans les textes de `slot` l'application `app` du modèle (nom, nom
/// en gras, rôle, initiale), s'il ne la porte pas déjà. Au plus
/// [`MAX_NAME_BYTES`] octets lus par nom ou rôle.
fn load(slot: &mut Slot, texts: &mut TextStore<'_, '_>, model: &dyn AppList, app: u32) {
    if slot.app == Some(app) {
        return;
    }
    slot.app = Some(app);
    let index = usize::try_from(app).unwrap_or(usize::MAX);
    let name = clip(model.name(index), MAX_NAME_BYTES);
    texts.set(slot.name, name.as_bytes());
    texts.set(slot.strong, name.as_bytes());
    texts.set(
        slot.role,
        clip(model.role(index), MAX_NAME_BYTES).as_bytes(),
    );
    let mut utf8 = [0u8; 4];
    let initial = name
        .chars()
        .find(|c| !c.is_whitespace())
        .map(|c| c.to_uppercase().next().unwrap_or(c));
    texts.set(
        slot.initial,
        initial.map_or(&[][..], |c| c.encode_utf8(&mut utf8).as_bytes()),
    );
}

pub(crate) fn kept(s: &str) -> Vec<u8> {
    clip(s, MAX_LABEL_BYTES).as_bytes().to_vec()
}

impl Launcher {
    /// Ajoute un lanceur qui remplit `parent`.
    ///
    /// # Errors
    /// Celles de [`Ui::add`] et de [`Ui::add_text`].
    pub fn add(
        ui: &mut Ui<'_, '_>,
        parent: WidgetId,
        model: Box<dyn AppList>,
        texts: &LauncherTexts<'_>,
    ) -> Result<WidgetId, UiError> {
        let label = TextStyle::label(font::CORPS);
        let fixed = [
            ui.add_text(clip(texts.name, MAX_LABEL_BYTES).as_bytes(), label, 1)?,
            ui.add_text(clip(texts.search, MAX_LABEL_BYTES).as_bytes(), label, 1)?,
            ui.add_text(b"", TextStyle::user(font::CORPS), 1)?,
            ui.add_text(b"", TextStyle::label(font::TITRE), 1)?,
            ui.add_text(b"", label, 2)?,
            ui.add_text(b"", TextStyle::label(font::LEGENDE), 1)?,
        ];
        let [label, prompt, typed, title, hint, pager] = fixed;
        let side = Fixed::from_int(TILE_WIDTH);
        let style = Style {
            width: Dim::Fill(1),
            height: Dim::Fill(1),
            ..Style::new(Kind::Leaf(Content::Fixed {
                width: side,
                height: side,
            }))
        };
        let mut launcher = Self {
            model,
            query: Vec::with_capacity(MAX_QUERY_BYTES),
            matches: Vec::new(),
            cursor: 0,
            hover: None,
            pressed: None,
            wheel: 0,
            effects: None,
            label,
            prompt,
            typed,
            title,
            hint,
            pager,
            slots: Vec::new(),
            name: kept(texts.name),
            empty: (kept(texts.empty), kept(texts.empty_hint)),
            no_result: (kept(texts.no_result), kept(texts.no_result_hint)),
            help: kept(texts.help),
            page: kept(texts.page),
            rev: 0,
            shown: None,
            buf: Vec::new(),
        };
        launcher.rematch();
        // Les textes de la première page existent dès la création : le
        // budget par défaut de la première image les compte.
        let texts = ui.texts_mut();
        launcher.reserve(texts, MAX_TILES);
        for (slot, &app) in launcher.slots.iter_mut().zip(&launcher.matches) {
            load(slot, texts, launcher.model.as_ref(), app);
        }
        ui.add(parent, style, launcher)
    }

    /// Remplace la liste des applications (recherche et curseur remis à
    /// zéro) ; l'appelant redessine ([`Ui::update`]).
    pub fn set_model(&mut self, model: Box<dyn AppList>) {
        self.model = model;
        self.query.clear();
        self.rematch();
    }

    /// La liste des applications a changé sur place : la recherche est
    /// refaite ; l'appelant redessine.
    pub fn refresh(&mut self) {
        self.rematch();
    }

    /// Texte cherché.
    #[must_use]
    pub fn query(&self) -> &str {
        core::str::from_utf8(&self.query).unwrap_or("")
    }

    /// Remplace le texte cherché (borné à [`MAX_QUERY_BYTES`]) ; l'appelant
    /// redessine.
    pub fn set_query(&mut self, query: &str) {
        self.query.clear();
        self.query
            .extend_from_slice(clip(query, MAX_QUERY_BYTES).as_bytes());
        self.rematch();
    }

    /// Applications montrées (toutes, ou celles que la recherche trouve).
    #[must_use]
    pub fn shown(&self) -> usize {
        self.matches.len()
    }

    /// Application du curseur : son rang dans le modèle.
    #[must_use]
    pub fn chosen(&self) -> Option<usize> {
        self.app(self.cursor).and_then(|a| usize::try_from(a).ok())
    }

    /// Pose le curseur sur l'application de rang `index` du modèle, si elle
    /// est montrée ; l'appelant redessine.
    pub fn choose(&mut self, index: usize) {
        if let Some(k) = self
            .matches
            .iter()
            .position(|&a| usize::try_from(a).ok() == Some(index))
        {
            self.cursor = k;
            self.touch();
        }
    }

    /// Effets du thème et des préférences d'accessibilité : ils ne
    /// changent que ce que le lanceur **déclare** au futur rendu sur carte
    /// graphique ([`Launcher::appear`], matériau du fond) ; le rendu sur
    /// processeur reste opaque et immédiat. L'appelant redessine.
    pub fn set_effects(&mut self, effects: Option<Effects>) {
        self.effects = effects;
    }

    /// Transition d'apparition **déclarée** : chaque tuile surgit du fond
    /// (échelle, inclinaison, recul, fondu), l'une après l'autre, sur un
    /// fond en verre givré. Jamais jouée par le rendu sur processeur.
    /// [`Transition::NONE`] sans effets posés ou sous « Réduire les
    /// animations » ; sans matériau sous « Réduire la transparence ».
    #[must_use]
    pub fn appear(&self) -> Transition {
        let Some(e) = self.effects else {
            return Transition::NONE;
        };
        let backdrop = (e.blur_panel > 0).then_some(Material::Frost);
        let l = e.launcher;
        if l.duration == 0 {
            return Transition {
                backdrop,
                ..Transition::NONE
            };
        }
        let narrow = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
        let signed = |v: u32| i16::try_from(v).unwrap_or(i16::MAX);
        Transition {
            duration_ms: narrow(l.duration),
            stagger_ms: narrow(l.stagger),
            curve: e.curve.map(narrow),
            from: Pose {
                opacity: 0,
                scale: narrow(l.scale),
                tilt: signed(l.tilt).saturating_neg(),
                depth: signed(l.depth),
            },
            to: Pose::REST,
            backdrop,
        }
    }

    /// Transition de disparition déclarée : l'apparition à l'envers, sans
    /// décalage entre les tuiles.
    #[must_use]
    pub fn disappear(&self) -> Transition {
        let t = self.appear();
        Transition {
            stagger_ms: 0,
            from: t.to,
            to: t.from,
            ..t
        }
    }

    /// Inclinaison déclarée d'une tuile survolée (degrés ; 0 : aucune).
    #[must_use]
    pub fn hover_tilt(&self) -> u32 {
        self.effects.map_or(0, |e| e.tilt_max)
    }

    fn app(&self, k: usize) -> Option<u32> {
        self.matches.get(k).copied()
    }

    /// L'état montré par les textes fixes a changé.
    const fn touch(&mut self) {
        self.rev = self.rev.wrapping_add(1);
    }

    /// Refait la liste des applications montrées ; curseur au début.
    fn rematch(&mut self) {
        let needle = Needle::new(&self.query);
        let len = self.model.len().min(MAX_APPS);
        self.matches.clear();
        // Une seule réservation, à la taille du modèle borné.
        self.matches.reserve(len);
        for i in 0..len {
            if (needle.inside(self.model.name(i)) || needle.inside(self.model.role(i)))
                && let Ok(i) = u32::try_from(i)
            {
                self.matches.push(i);
            }
        }
        self.cursor = 0;
        self.hover = None;
        self.pressed = None;
        for s in &mut self.slots {
            s.app = None;
        }
        self.touch();
    }

    /// Déplace le curseur en `to` (borné).
    fn go(&mut self, to: usize) -> Reply {
        let to = to.min(self.matches.len().saturating_sub(1));
        if to == self.cursor {
            return Reply::HANDLED;
        }
        self.cursor = to;
        self.touch();
        Reply::REPAINT
    }

    fn key(&mut self, key: Key, mods: Mods, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        if mods.ctrl || mods.alt || mods.logo {
            return Reply::IGNORED;
        }
        let page = Page::of(cx.rect(), self.matches.len());
        let (cols, per) = (page.cols.max(1), page.tiles().max(1));
        let len = self.matches.len();
        let last = len.saturating_sub(1);
        let at = self.cursor;
        let (before, after) = match cx.dir() {
            Dir::Ltr => (Key::Left, Key::Right),
            Dir::Rtl => (Key::Right, Key::Left),
        };
        match key {
            Key::Escape if self.query.is_empty() => {
                cx.emit(ActionKind::Dismissed);
                Reply::HANDLED
            }
            Key::Escape => {
                self.query.clear();
                self.rematch();
                Reply::REPAINT
            }
            Key::Backspace => {
                if self.query.is_empty() {
                    return Reply::HANDLED;
                }
                let text = core::str::from_utf8(&self.query).unwrap_or("");
                let end = text.char_indices().next_back().map_or(0, |(i, _)| i);
                self.query.truncate(end);
                self.rematch();
                Reply::REPAINT
            }
            _ if len == 0 => match key {
                Key::Tab | Key::Enter => Reply::HANDLED,
                _ => Reply::IGNORED,
            },
            Key::Enter => {
                if let Some(app) = self.chosen() {
                    cx.emit(ActionKind::Selected(app));
                }
                Reply::HANDLED
            }
            // Le lanceur est modal : Tab parcourt les tuiles et boucle, le
            // focus n'en sort pas.
            Key::Tab if mods.shift => self.go(at.checked_sub(1).unwrap_or(last)),
            Key::Tab => self.go(if at >= last { 0 } else { at.saturating_add(1) }),
            k if k == before => self.go(at.saturating_sub(1)),
            k if k == after => self.go(at.saturating_add(1)),
            Key::Up => self.go(at.checked_sub(cols).unwrap_or(at)),
            Key::Down => {
                let to = at.saturating_add(cols);
                // Sous la dernière rangée pleine : la dernière tuile, si
                // elle est sur une rangée plus basse.
                let row = |i: usize| i.checked_div(cols).unwrap_or(0);
                self.go(if to <= last || row(last) > row(at) {
                    to
                } else {
                    at
                })
            }
            Key::Home => self.go(0),
            Key::End => self.go(last),
            Key::PageUp => self.go(at.saturating_sub(per)),
            Key::PageDown => self.go(at.saturating_add(per)),
            _ => Reply::IGNORED,
        }
    }

    fn typed(&mut self, c: char) -> Reply {
        if c.is_control() || (c == ' ' && self.query.is_empty()) {
            return Reply::IGNORED;
        }
        let mut utf8 = [0u8; 4];
        let bytes = c.encode_utf8(&mut utf8).as_bytes();
        if self.query.len().saturating_add(bytes.len()) > MAX_QUERY_BYTES {
            return Reply::HANDLED;
        }
        self.query.extend_from_slice(bytes);
        self.rematch();
        Reply::REPAINT
    }

    /// Tuile (rang dans `matches`) sous `at`.
    fn tile_at(&self, page: &Page, at: Point, dir: Dir) -> Option<usize> {
        let per = page.tiles();
        let first = self.cursor.checked_div(per)?.saturating_mul(per);
        let k = first.saturating_add(page.slot_at(at, dir)?);
        (k < self.matches.len()).then_some(k)
    }

    fn pages(&self, per: usize) -> usize {
        self.matches.len().div_ceil(per.max(1))
    }

    /// Met à jour les textes fixes si l'état montré a changé.
    fn fixed_texts(&mut self, cx: &mut PaintCx<'_, '_, '_>, per: usize) {
        if self.shown == Some(self.rev) {
            return;
        }
        self.shown = Some(self.rev);
        let query = self.query.clone();
        cx.texts().set(self.typed, &query);
        // Nom accessible : « Basalte, Kernel » pour la tuile du curseur.
        self.buf.clear();
        match self.chosen() {
            Some(app) => {
                let name = clip(self.model.name(app), MAX_NAME_BYTES);
                let role = clip(self.model.role(app), MAX_NAME_BYTES);
                self.buf.extend_from_slice(name.as_bytes());
                if !role.is_empty() {
                    self.buf.extend_from_slice(b", ");
                    self.buf.extend_from_slice(role.as_bytes());
                }
            }
            None => self.buf.extend_from_slice(&self.name),
        }
        cx.texts().set(self.label, &self.buf);
        if self.matches.is_empty() {
            let (title, hint) = if self.query.is_empty() {
                &self.empty
            } else {
                &self.no_result
            };
            fill(title, &[&query], &mut self.buf);
            cx.texts().set(self.title, &self.buf);
            cx.texts().set(self.hint, hint);
        }
        let pages = self.pages(per);
        if pages > 1 {
            let (mut a, mut b) = (Vec::new(), Vec::new());
            digits(
                self.cursor.checked_div(per).unwrap_or(0).saturating_add(1),
                &mut a,
            );
            digits(pages, &mut b);
            fill(&self.page, &[&a, &b], &mut self.buf);
            cx.texts().set(self.pager, &self.buf);
        } else {
            cx.texts().set(self.pager, &self.help);
        }
    }

    /// Réserve les textes d'au moins `need` tuiles (bornée).
    fn reserve(&mut self, texts: &mut TextStore<'_, '_>, need: usize) {
        let need = need.min(MAX_TILES);
        while self.slots.len() < need {
            let (Some(name), Some(strong), Some(role), Some(initial)) = (
                texts.add(b"", TextStyle::user(font::CORPS), 1),
                texts.add(b"", TextStyle::user(font::CORPS_FORT), 1),
                texts.add(b"", TextStyle::user(font::LEGENDE), 1),
                texts.add(b"", TextStyle::user(font::ENTETE), 1),
            ) else {
                break;
            };
            self.slots.push(Slot {
                name,
                strong,
                role,
                initial,
                app: None,
            });
        }
    }

    /// Dessine la tuile `k` (rang dans `matches`) dans `rect`.
    fn tile(
        &mut self,
        cx: &mut PaintCx<'_, '_, '_>,
        out: &mut DisplayList,
        slot: usize,
        k: usize,
        rect: Rect,
    ) {
        let Some(app) = self.app(k) else { return };
        let Ok(index) = usize::try_from(app) else {
            return;
        };
        let s = cx.state();
        let chosen = k == self.cursor;
        if chosen {
            out.push(Item::Pan {
                rect,
                pan: PAN,
                color: Token::Selection,
            });
        } else if s.hovered && !s.disabled && self.hover == Some(k) {
            out.push(Item::Pan {
                rect,
                pan: PAN,
                color: Token::Survol,
            });
        }
        let well_x = rect
            .x0()
            .saturating_add(TILE_WIDTH.saturating_sub(WELL) / 2);
        let well = Rect::from_origin_size(
            Point::new(well_x, rect.y0().saturating_add(TILE_PAD)),
            Size::new(WELL.unsigned_abs(), WELL.unsigned_abs()),
        );
        out.push(Item::Pan {
            rect: well,
            pan: PAN,
            color: Token::Champ,
        });
        let Some(texts) = self.slots.get_mut(slot) else {
            return;
        };
        load(texts, cx.texts(), self.model.as_ref(), app);
        let role = clip(self.model.role(index), MAX_NAME_BYTES);
        let texts = *texts;
        match self.model.icon(index) {
            Some(icon) => {
                let inset = WELL.saturating_sub(ICON) / 2;
                out.push(Item::Icon {
                    origin: Point::new(
                        well.x0().saturating_add(inset),
                        well.y0().saturating_add(inset),
                    ),
                    icon,
                    size: IconSize::S64,
                    line: None,
                });
            }
            None => {
                let line = i32::try_from(font::ENTETE.line_height).unwrap_or(28);
                let y = well.y0().saturating_add(WELL.saturating_sub(line) / 2);
                centered(
                    cx,
                    out,
                    texts.initial,
                    Rect::from_ltrb(well.x0(), y, well.x1(), y.saturating_add(line)),
                    Token::TexteDoux,
                );
            }
        }
        let text_box = |top: i32, height: u32| {
            let y = well.y1().saturating_add(top);
            Rect::from_ltrb(
                rect.x0().saturating_add(TILE_PAD),
                y,
                rect.x1().saturating_sub(TILE_PAD),
                y.saturating_add(i32::try_from(height).unwrap_or(0)),
            )
        };
        let ink = if s.disabled {
            Token::TexteInactif
        } else {
            Token::Texte
        };
        let shown = if chosen { texts.strong } else { texts.name };
        centered(
            cx,
            out,
            shown,
            text_box(TILE_PAD, font::CORPS.line_height),
            ink,
        );
        if !role.is_empty() {
            let soft = if s.disabled {
                Token::TexteInactif
            } else {
                Token::TexteDoux
            };
            let top = TILE_PAD.saturating_add(i32::try_from(font::CORPS.line_height).unwrap_or(20));
            centered(
                cx,
                out,
                texts.role,
                text_box(top, font::LEGENDE.line_height),
                soft,
            );
        }
        if chosen && s.focus_visible {
            out.push(Item::PanRing {
                rect,
                pan: PAN,
                width: FOCUS,
                color: Token::Focus,
            });
        }
    }

    fn field(&self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList, field: Rect) {
        crate::look::control(out, field, Token::Champ, Token::BordureForte, BORDER);
        let dir = cx.dir();
        let side = i32::try_from(IconSize::S16.px()).unwrap_or(16);
        let icon_x = match dir {
            Dir::Ltr => field.x0().saturating_add(FIELD_PAD),
            Dir::Rtl => field.x1().saturating_sub(FIELD_PAD).saturating_sub(side),
        };
        if let Some(icon) = cx.icon("search") {
            out.push(Item::Icon {
                origin: Point::new(
                    icon_x,
                    field.y0().saturating_add(FIELD.1.saturating_sub(side) / 2),
                ),
                icon,
                size: IconSize::S16,
                line: Some(Token::TexteDoux),
            });
        }
        let reserve = FIELD_PAD.saturating_add(side).saturating_add(FIELD_GAP);
        let (x0, x1) = match dir {
            Dir::Ltr => (
                field.x0().saturating_add(reserve),
                field.x1().saturating_sub(FIELD_PAD),
            ),
            Dir::Rtl => (
                field.x0().saturating_add(FIELD_PAD),
                field.x1().saturating_sub(reserve),
            ),
        };
        let line = i32::try_from(font::CORPS.line_height).unwrap_or(20);
        let y = field.y0().saturating_add(FIELD.1.saturating_sub(line) / 2);
        let area = Rect::from_ltrb(x0, y, x1.max(x0), y.saturating_add(line));
        if self.query.is_empty() {
            let _ = at_start(cx, out, self.prompt, area, Token::TexteDoux);
            return;
        }
        // Le curseur de saisie suit le texte ; il ne clignote pas.
        if let Some((x, w)) = at_start(cx, out, self.typed, area, Token::Texte) {
            let caret = match dir {
                Dir::Ltr => x
                    .saturating_add(w)
                    .saturating_add(1)
                    .min(area.x1().saturating_sub(2)),
                Dir::Rtl => x.saturating_sub(3).max(area.x0()),
            };
            out.push(Item::Rect {
                rect: Rect::from_ltrb(caret, y, caret.saturating_add(2), y.saturating_add(line)),
                color: Token::Encre,
            });
        }
    }
}

/// Largeur (px entiers) du texte `text` sur une ligne d'au plus `width`.
fn measure(cx: &mut PaintCx<'_, '_, '_>, text: TextId, width: i32) -> Option<i32> {
    let w = cx
        .paragraph(text, Some(Fixed::from_int(width)), 1)
        .map(|p| p.width().ceil())?;
    Some(w.clamp(0, width))
}

/// Pose `text` sur une ligne, centré dans `area`, élidé à sa largeur.
pub(crate) fn centered(
    cx: &mut PaintCx<'_, '_, '_>,
    out: &mut DisplayList,
    text: TextId,
    area: Rect,
    color: Token,
) {
    let width = i32::try_from(area.width()).unwrap_or(0);
    let Some(w) = measure(cx, text, width) else {
        return;
    };
    if w == 0 {
        return;
    }
    let x = area.x0().saturating_add(width.saturating_sub(w) / 2);
    let _ = cx.text(
        out,
        text,
        Point::new(x, area.y0()),
        Some(Fixed::from_int(w)),
        1,
        color,
    );
}

/// Pose `text` sur une ligne au début de `area` (à droite en
/// droite-à-gauche), élidé à sa largeur ; rend son abscisse et sa largeur.
fn at_start(
    cx: &mut PaintCx<'_, '_, '_>,
    out: &mut DisplayList,
    text: TextId,
    area: Rect,
    color: Token,
) -> Option<(i32, i32)> {
    let width = i32::try_from(area.width()).unwrap_or(0);
    let w = measure(cx, text, width)?;
    let x = match cx.dir() {
        Dir::Ltr => area.x0(),
        Dir::Rtl => area.x1().saturating_sub(w),
    };
    if w > 0 {
        let _ = cx.text(
            out,
            text,
            Point::new(x, area.y0()),
            Some(Fixed::from_int(w)),
            1,
            color,
        );
    }
    Some((x, w))
}

impl Widget for Launcher {
    fn role(&self) -> Role {
        Role::Grid
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        let r = cx.rect();
        let dir = cx.dir();
        let page = Page::of(r, self.matches.len());
        match *event {
            Event::Key(key, mods) => self.key(key, mods, cx),
            Event::Text(c) => self.typed(c),
            Event::PointerMove { at } => {
                let hover = self.tile_at(&page, at, dir);
                if hover == self.hover {
                    return Reply::IGNORED;
                }
                self.hover = hover;
                Reply::REPAINT
            }
            Event::PointerDown {
                at,
                button: jaspe_ui::Button::Primary,
            } => {
                let tile = self.tile_at(&page, at, dir);
                self.pressed = Some(tile);
                match tile {
                    Some(k) => self.go(k),
                    None => Reply::HANDLED,
                }
            }
            Event::PointerUp { at, inside, .. } => {
                let Some(pressed) = self.pressed.take() else {
                    return Reply::IGNORED;
                };
                if !inside {
                    return Reply::HANDLED;
                }
                let per = page.tiles().max(1);
                let pages = self.pages(per);
                match (pressed, self.tile_at(&page, at, dir)) {
                    // Clic sur une tuile : elle est lancée.
                    (Some(a), Some(b)) if a == b => {
                        if let Some(app) = self.chosen() {
                            cx.emit(ActionKind::Selected(app));
                        }
                        Reply::HANDLED
                    }
                    (None, None) if page.field.contains(at) => Reply::HANDLED,
                    (None, None) => {
                        // Marque de page, sinon le fond : fermer.
                        let mark = (pages > 1 && pages <= MAX_MARKS)
                            .then(|| {
                                (0..pages).find(|&k| page.mark(r, k, pages).inset(-4).contains(at))
                            })
                            .flatten();
                        match mark {
                            Some(k) => self.go(k.saturating_mul(per)),
                            None => {
                                cx.emit(ActionKind::Dismissed);
                                Reply::HANDLED
                            }
                        }
                    }
                    _ => Reply::HANDLED,
                }
            }
            Event::PointerCancel => {
                self.pressed = None;
                Reply::HANDLED
            }
            Event::Wheel { dy, .. } if dy != 0 => {
                self.wheel = self.wheel.saturating_add(dy);
                if self.wheel.abs() < WHEEL_PAGE {
                    return Reply::HANDLED;
                }
                let down = self.wheel > 0;
                self.wheel = 0;
                let per = page.tiles().max(1);
                let first = self
                    .cursor
                    .checked_div(per)
                    .unwrap_or(0)
                    .saturating_mul(per);
                if down {
                    // Rien après la dernière page.
                    let next = first.saturating_add(per);
                    if next < self.matches.len() {
                        self.go(next)
                    } else {
                        Reply::HANDLED
                    }
                } else {
                    self.go(first.saturating_sub(per))
                }
            }
            Event::FocusOut => {
                self.pressed = None;
                self.wheel = 0;
                Reply::IGNORED
            }
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let dir = cx.dir();
        let page = Page::of(r, self.matches.len());
        let per = page.tiles();
        self.cursor = self.cursor.min(self.matches.len().saturating_sub(1));
        self.fixed_texts(cx, per);
        out.push(Item::PushClip(r));
        // Déclaré pour le rendu sur carte graphique ; ignoré ici.
        if let Some(e) = self.effects
            && e.blur_panel > 0
        {
            out.push(Item::Effect {
                rect: r,
                opacity: u8::MAX,
                elevation: 0,
                material: Some(Material::Frost),
            });
        }
        out.push(Item::Rect {
            rect: r,
            color: Token::Systeme,
        });
        if !page.field.is_empty() {
            self.field(cx, out, page.field);
        }
        if self.matches.is_empty() {
            // Aucune application, ou aucun résultat : un titre et une
            // phrase qui dit quoi faire, au milieu de la place libre.
            let w = i32::try_from(r.width()).unwrap_or(0);
            let (x0, x1) = (r.x0().saturating_add(MARGIN), r.x1().saturating_sub(MARGIN));
            let (lt, lh) = (
                i32::try_from(font::TITRE.line_height).unwrap_or(24),
                i32::try_from(font::CORPS.line_height).unwrap_or(20),
            );
            let top = page.field.y1().saturating_add(GRID_TOP);
            let free = r
                .y1()
                .saturating_sub(top)
                .saturating_sub(lt)
                .saturating_sub(lh);
            let y = top.saturating_add(free.max(0) / 2);
            if w > MARGIN.saturating_mul(2) {
                centered(
                    cx,
                    out,
                    self.title,
                    Rect::from_ltrb(x0, y, x1, y.saturating_add(lt)),
                    Token::Texte,
                );
                let y = y.saturating_add(lt).saturating_add(4);
                centered(
                    cx,
                    out,
                    self.hint,
                    Rect::from_ltrb(x0, y, x1, y.saturating_add(lh)),
                    Token::TexteDoux,
                );
            }
        } else if per > 0 {
            self.reserve(cx.texts(), per);
            let first = self
                .cursor
                .checked_div(per)
                .unwrap_or(0)
                .saturating_mul(per);
            for slot in 0..per {
                let k = first.saturating_add(slot);
                if k >= self.matches.len() {
                    break;
                }
                self.tile(cx, out, slot, k, page.tile(slot, dir));
            }
            let pages = self.pages(per);
            if pages > 1 {
                let current = self.cursor.checked_div(per).unwrap_or(0);
                if pages <= MAX_MARKS {
                    for k in 0..pages {
                        // En droite-à-gauche, la première page est à droite.
                        let at = match dir {
                            Dir::Ltr => k,
                            Dir::Rtl => pages.saturating_sub(1).saturating_sub(k),
                        };
                        out.push(Item::Rect {
                            rect: page.mark(r, at, pages),
                            color: if k == current {
                                Token::Encre
                            } else {
                                Token::BordureForte
                            },
                        });
                    }
                }
            }
            let y = page.foot.saturating_add(MARK).saturating_add(8);
            let lh = i32::try_from(font::LEGENDE.line_height).unwrap_or(16);
            centered(
                cx,
                out,
                self.pager,
                Rect::from_ltrb(
                    r.x0().saturating_add(MARGIN),
                    y,
                    r.x1().saturating_sub(MARGIN),
                    y.saturating_add(lh),
                ),
                Token::TexteDoux,
            );
        }
        out.push(Item::PopClip);
    }

    fn name(&self) -> Option<TextId> {
        Some(self.label)
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.extend([
            self.label,
            self.prompt,
            self.typed,
            self.title,
            self.hint,
            self.pager,
        ]);
        for s in &self.slots {
            out.extend([s.name, s.strong, s.role, s.initial]);
        }
    }
}
