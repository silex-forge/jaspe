//! Rendu d'une icône à une taille de la charte : mise à l'échelle,
//! épaisseur ramenée à des pixels entiers, alignement sur la grille,
//! peinture des couches dans l'ordre en masques de poids, teinte.

use alloc::vec;
use alloc::vec::Vec;

use jaspe_geom::{Fixed, Point, PointF, Rect, Work};
use jaspe_raster::{Canvas, Color, FillRule, Mask, Pixels, Rasterizer, StrokeStyle};
use jaspe_svg_subset::{Icon, LayerKind, MAX_COLORS, Slot};
use jaspe_theme::AppPalette;

use crate::IconError;

/// Tailles d'icône de la charte (5.3) ; 20 px est interdite (trait flou).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IconSize {
    /// 16 px, trait × 0,75 (1 px).
    S16,
    /// 24 px, trait × 1 (2 px).
    S24,
    /// 32 px, trait × 0,75 (2 px).
    S32,
    /// 48 px, trait × 1 (4 px).
    S48,
    /// 64 px, trait × 0,75 (4 px).
    S64,
}

impl IconSize {
    /// Toutes les tailles.
    pub const ALL: [Self; 5] = [Self::S16, Self::S24, Self::S32, Self::S48, Self::S64];

    /// Côté en pixels à l'échelle 1.
    #[must_use]
    pub const fn px(self) -> u32 {
        match self {
            Self::S16 => 16,
            Self::S24 => 24,
            Self::S32 => 32,
            Self::S48 => 48,
            Self::S64 => 64,
        }
    }

    /// Facteur de trait (numérateur, dénominateur) : `facteur_trait` des
    /// jetons.
    const fn stroke_factor(self) -> (i64, i64) {
        match self {
            Self::S24 | Self::S48 => (1, 1),
            Self::S16 | Self::S32 | Self::S64 => (3, 4),
        }
    }

    /// La forme multicolore est permise (charte 5.2 : à partir de 24 px).
    #[must_use]
    pub const fn allows_color(self) -> bool {
        !matches!(self, Self::S16)
    }
}

/// Couleurs d'une icône.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Paint {
    /// Forme multicolore : une couleur par emplacement (A, B, C, D).
    Color([Color; 4]),
    /// Forme « trait » : A et C dans la couleur donnée (celle du texte
    /// voisin), B et D vides.
    Line(Color),
}

impl Paint {
    /// Forme multicolore aux couleurs d'icône d'une palette (`icone_encre`,
    /// `icone_1`, `icone_2`, `icone_3`).
    #[must_use]
    pub const fn from_palette(p: &AppPalette) -> Self {
        Self::Color([
            Color::from_argb(p.icone_encre.argb()),
            Color::from_argb(p.icone_1.argb()),
            Color::from_argb(p.icone_2.argb()),
            Color::from_argb(p.icone_3.argb()),
        ])
    }

    const fn is_line(&self) -> bool {
        matches!(self, Self::Line(_))
    }
}

/// Image d'icône teintée, en ARGB prémultiplié.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconImage {
    size: u32,
    data: Vec<u32>,
}

impl IconImage {
    /// Côté en pixels.
    #[must_use]
    pub const fn size(&self) -> u32 {
        self.size
    }

    /// Pixels prémultipliés, rangée par rangée.
    #[must_use]
    pub fn data(&self) -> &[u32] {
        &self.data
    }

    /// Octets occupés.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.data.len() * 4
    }

    /// Pose l'icône, coin haut gauche en `at`, dans le rognage du canevas.
    #[allow(clippy::cast_possible_wrap)]
    pub fn draw(&self, canvas: &mut Canvas<'_>, at: Point) {
        // Côté ≤ 192 et données pleines : la vue est toujours valide.
        if let Ok(px) = Pixels::new(&self.data, self.size, self.size, self.size as usize) {
            let r = Rect::from_ltrb(0, 0, self.size as i32, self.size as i32);
            canvas.blend_premultiplied(&px, r, at);
        }
    }
}

/// Arrondi au multiple de 256 le plus proche (pixel entier).
fn round_px(v: i64) -> i64 {
    (v + 128).div_euclid(256) * 256
}

/// Poids par plan d'une icône rendue, avant teinte : un plan par
/// emplacement (4) pour une icône à gabarits, un par couleur littérale
/// pour un dessin aux couleurs littérales (le logo), un seul pour la forme
/// « trait ». Ce que le profil de démarrage pré-calcule à la construction
/// pour teindre ensuite sans rastériseur ([`draw_planes`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planes {
    /// Côté en pixels.
    pub size: u32,
    /// Nombre de plans.
    pub count: usize,
    /// Poids, plan après plan, chacun rangée par rangée (`size²` octets).
    pub data: Vec<u8>,
}

impl Planes {
    /// Le plan `k` a-t-il au moins un poids non nul ?
    #[must_use]
    pub fn used(&self, k: usize) -> bool {
        let n = (self.size as usize) * (self.size as usize);
        self.data
            .get(k * n..(k + 1) * n)
            .is_some_and(|p| p.iter().any(|&w| w != 0))
    }
}

/// Le dessin porte-t-il ses propres couleurs ?
fn is_literal(icon: &Icon) -> bool {
    !icon.colors.is_empty() || icon.layers.iter().any(|l| l.color.is_some())
}

/// Rend `icon` à la taille `size` × `scale` (1 à [`MAX_ICON_SCALE`]) avec
/// `paint`.
///
/// Un dessin aux couleurs littérales ([`jaspe_svg_subset::parse_literal`])
/// garde ses couleurs en forme multicolore (celles de `paint` sont
/// ignorées), permise dès 16 px ; en forme « trait », toutes ses couches
/// prennent la couleur du trait.
///
/// Mise à l'échelle sur le plus grand côté du `viewBox`, dessin centré.
/// Épaisseur des traits : `trait × taille / 48 × facteur`, arrondie au
/// pixel entier (au moins 1). Alignement sur la grille : les bouts des
/// segments droits horizontaux ou verticaux tombent sur un bord de pixel
/// pour les remplissages et les traits d'épaisseur paire, sur un milieu de
/// pixel pour les traits d'épaisseur impaire ; les points de courbe ne
/// bougent pas. Couches peintes dans l'ordre : chacune recouvre les
/// précédentes (poids par emplacement, somme ≤ 255), puis teinte.
///
/// # Errors
/// [`IconError::BadScale`] si `scale` est nul ou dépasse
/// [`MAX_ICON_SCALE`], [`IconError::ColorTooSmall`] pour la forme
/// multicolore sous 24 px.
#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
pub fn render(
    icon: &Icon,
    size: IconSize,
    scale: u32,
    paint: &Paint,
) -> Result<IconImage, IconError> {
    let p = planes(icon, size, scale, paint.is_line())?;
    let mut colors = [Color::from_argb(0); MAX_COLORS];
    let used = match *paint {
        Paint::Line(c) => {
            colors[0] = c;
            1
        }
        Paint::Color(c4) if !is_literal(icon) => {
            colors[..4].copy_from_slice(&c4);
            4
        }
        Paint::Color(_) => {
            for (d, &rgb) in colors.iter_mut().zip(&icon.colors) {
                *d = Color::from_argb(0xff00_0000 | rgb);
            }
            icon.colors.len().min(MAX_COLORS)
        }
    };
    Ok(tint(&p, &colors[..used]))
}

/// Plus grande échelle d'une icône : ×3 (64 px rendus à 192).
pub const MAX_ICON_SCALE: u32 = 3;

/// Poids par plan de `icon` à la taille `size` × `scale` (1 à
/// [`MAX_ICON_SCALE`]), en forme « trait » si `line` (voir [`render`] et
/// [`Planes`]).
///
/// # Errors
/// [`IconError::BadScale`] si `scale` est nul ou dépasse [`MAX_ICON_SCALE`],
/// [`IconError::ColorTooSmall`] pour la forme multicolore d'une icône à
/// gabarits sous 24 px, [`IconError::TooComplex`] si le rendu dépasse
/// [`MAX_RENDER_WORK`].
pub fn planes(icon: &Icon, size: IconSize, scale: u32, line: bool) -> Result<Planes, IconError> {
    if !(1..=MAX_ICON_SCALE).contains(&scale) {
        return Err(IconError::BadScale);
    }
    if !line && !is_literal(icon) && !size.allows_color() {
        return Err(IconError::ColorTooSmall);
    }
    rasterize(
        icon,
        size.px() * scale,
        line,
        Fit::Icon(size.stroke_factor()),
        &mut Work::new(MAX_RENDER_WORK),
    )
}

/// Budget de travail d'un rendu d'icône ou de logo ([`planes`],
/// [`logo_planes`]) : arêtes, rangées et colonnes traversées,
/// pixels des masques. Compté, jamais chronométré. Le plus coûteux des
/// logos du dépôt en dépense 1,12 million à 256 px, moins du tiers ; un
/// dessin hostile de la taille admise (un zigzag de 8 000 points au trait
/// épais à jointures rondes, 42 Kio, 12,4 millions) est refusé au
/// lieu d'occuper le processeur près d'une seconde. Un appelant qui veut
/// une autre borne donne la sienne à [`logo_planes_within`].
pub const MAX_RENDER_WORK: u64 = 1 << 22;

/// Côté au plus d'un logo rendu par [`logo_planes`] ou [`render_logo`]
/// (lanceur d'applications, écran de connexion, « À propos ») : 256 px,
/// soit au plus 1 Mio de poids pour un logo à 16 couleurs.
pub const MAX_LOGO_SIDE: u32 = 256;

/// Poids par plan d'un logo (dessin aux couleurs littérales,
/// [`jaspe_svg_subset::parse_literal`]) à `side` pixels de côté
/// (1 à [`MAX_LOGO_SIDE`]), un plan par couleur, ou un seul en forme
/// « trait » si `line`.
///
/// Rendu fidèle au fichier, à la différence des icônes ([`planes`]) : pas de
/// facteur de trait (un contour de 2 unités sur 32 fait 4 px à 64 px),
/// épaisseurs gardées fractionnaires et anticrénelées (un trait de moins
/// d'un demi-pixel est sauté, au lieu de grossir jusqu'à l'épaisseur du
/// contour), aucun calage des segments droits sur la grille.
///
/// # Errors
/// [`IconError::BadScale`] si `side` est nul ou dépasse [`MAX_LOGO_SIDE`],
/// [`IconError::BadIcon`] pour un dessin à gabarits (une icône),
/// [`IconError::TooComplex`] si le rendu dépasse [`MAX_RENDER_WORK`].
pub fn logo_planes(icon: &Icon, side: u32, line: bool) -> Result<Planes, IconError> {
    logo_planes_within(icon, side, line, &mut Work::new(MAX_RENDER_WORK))
}

/// [`logo_planes`] avec le budget de l'appelant (`work.spent()` dit ce que
/// le rendu a coûté).
///
/// # Errors
/// Celles de [`logo_planes`] ; [`IconError::TooComplex`] si `work` est
/// dépassé.
pub fn logo_planes_within(
    icon: &Icon,
    side: u32,
    line: bool,
    work: &mut Work,
) -> Result<Planes, IconError> {
    if !(1..=MAX_LOGO_SIDE).contains(&side) {
        return Err(IconError::BadScale);
    }
    if !is_literal(icon) {
        return Err(IconError::BadIcon);
    }
    rasterize(icon, side, line, Fit::Logo, work)
}

/// Rend un logo à `side` pixels (voir [`logo_planes`]) dans ses propres
/// couleurs, ou tout entier dans `line` (forme « trait »).
///
/// # Errors
/// Celles de [`logo_planes`].
pub fn render_logo(icon: &Icon, side: u32, line: Option<Color>) -> Result<IconImage, IconError> {
    let p = logo_planes(icon, side, line.is_some())?;
    let mut colors = [Color::from_argb(0); MAX_COLORS];
    let used = match line {
        Some(c) => {
            colors[0] = c;
            1
        }
        None => {
            for (d, &rgb) in colors.iter_mut().zip(&icon.colors) {
                *d = Color::from_argb(0xff00_0000 | rgb);
            }
            icon.colors.len().min(MAX_COLORS)
        }
    };
    Ok(tint(&p, &colors[..used]))
}

/// Ajustement du dessin à la grille de pixels.
#[derive(Clone, Copy)]
enum Fit {
    /// Icône : facteur de trait (numérateur, dénominateur), épaisseur
    /// arrondie au pixel entier (au moins 1), segments droits calés.
    Icon((i64, i64)),
    /// Logo : fidèle au fichier (voir [`logo_planes`]).
    Logo,
}

/// Épaisseur minimale d'un trait de logo : un demi-pixel (24.8).
const MIN_LOGO_STROKE: i64 = 128;

#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
fn rasterize(
    icon: &Icon,
    px: u32,
    line: bool,
    fit: Fit,
    work: &mut Work,
) -> Result<Planes, IconError> {
    let literal = is_literal(icon);
    let n = (px * px) as usize;
    let p = i64::from(px);
    let max_raw = i64::from(icon.width.raw().max(icon.height.raw()).max(1));
    // Unités (24.8) → pixels (24.8), centré.
    let off_x = (p * 256 - i64::from(icon.width.raw()) * p * 256 / max_raw) / 2;
    let off_y = (p * 256 - i64::from(icon.height.raw()) * p * 256 / max_raw) / 2;
    let map = |v: Fixed, off: i64| off + (i64::from(v.raw()) * p * 256 + max_raw / 2) / max_raw;
    let planes = match (line, literal) {
        (true, _) => 1,
        (false, true) => icon.colors.len().clamp(1, MAX_COLORS),
        (false, false) => 4,
    };
    let mut weights = vec![0u8; n * planes];
    let mut mask = Mask::new(px, px).map_err(|_| IconError::BadScale)?;
    let mut ras = Rasterizer::new();
    let mut pts: Vec<PointF> = Vec::new();
    for layer in &icon.layers {
        if let LayerKind::Stroke(st) = layer.kind
            && st.width.raw() <= 0
        {
            continue;
        }
        let plane = match (line, literal, layer.slot) {
            (true, true, _) | (true, false, Slot::A | Slot::C) => 0,
            (true, false, Slot::B | Slot::D) => continue,
            (false, true, _) => usize::from(layer.color.unwrap_or(0)).min(planes - 1),
            (false, false, s) => s.index(),
        };
        // Icône : épaisseur en pixels entiers, demi-pixel de grille si
        // impaire. Logo : épaisseur exacte (24.8), sautée sous le demi-pixel.
        let (rule, stroke, half) = match (layer.kind, fit) {
            (LayerKind::Fill(rule), _) => (rule, None, false),
            (LayerKind::Stroke(st), Fit::Icon((fnum, fden))) => {
                let w = i64::from(st.width.raw());
                let wpx = ((w * p * fnum * 2 + max_raw * fden) / (2 * max_raw * fden)).max(1);
                let style = StrokeStyle {
                    width: Fixed::from_int(wpx as i32),
                    ..st
                };
                (FillRule::NonZero, Some(style), wpx % 2 == 1)
            }
            (LayerKind::Stroke(st), Fit::Logo) => {
                let w = (i64::from(st.width.raw()) * p * 256 + max_raw / 2) / max_raw;
                if w < MIN_LOGO_STROKE {
                    continue;
                }
                let style = StrokeStyle {
                    width: Fixed::from_raw(w.min(i64::from(i32::MAX)) as i32),
                    ..st
                };
                (FillRule::NonZero, Some(style), false)
            }
        };
        let grid = matches!(fit, Fit::Icon(_));
        let snap = |v: i64| {
            if half {
                round_px(v - 128) + 128
            } else {
                round_px(v)
            }
        };
        ras.clear();
        for c in &layer.contours {
            pts.clear();
            for v in &c.vertices {
                let (mut x, mut y) = (map(v.point.x, off_x), map(v.point.y, off_y));
                if grid && v.snap_x {
                    x = snap(x);
                }
                if grid && v.snap_y {
                    y = snap(y);
                }
                let c = |v: i64| {
                    Fixed::from_raw(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
                };
                pts.push(PointF::new(c(x), c(y)));
            }
            match stroke {
                Some(st) => ras.stroke_polyline(&pts, c.closed, &st),
                None => ras.polygon(&pts),
            }
        }
        // Le remplissage de la couche est payé avant d'être fait : arêtes,
        // rangées et colonnes traversées, puis les pixels du masque.
        let fill = ras.cost(Rect::from_ltrb(0, 0, p as i32, p as i32));
        if !work.spend(usize::try_from(fill).unwrap_or(usize::MAX)) || !work.spend(n) {
            return Err(IconError::TooComplex);
        }
        mask.data_mut().fill(0);
        mask.fill_path(&mut ras, rule);
        composite(&mut weights, planes, plane, mask.data());
    }
    Ok(Planes {
        size: px,
        count: planes,
        data: weights,
    })
}

/// Peint une couche de couverture `cov` dans le plan `plane` : les poids
/// déjà posés sont recouverts (`w·(255 − a)/255`, par défaut, pour que la
/// somme reste ≤ 255), puis `a` s'ajoute au plan.
fn composite(weights: &mut [u8], planes: usize, plane: usize, cov: &[u8]) {
    let n = cov.len();
    for (i, &a) in cov.iter().enumerate() {
        if a == 0 {
            continue;
        }
        let ia = 255 - u32::from(a);
        let mut k = i;
        for _ in 0..planes {
            if let Some(w) = weights.get_mut(k) {
                #[allow(clippy::cast_possible_truncation)]
                let v = (u32::from(*w) * ia / 255) as u8;
                *w = v;
            }
            k += n;
        }
        if let Some(w) = weights.get_mut(plane * n + i) {
            *w = w.saturating_add(a);
        }
    }
}

/// Côté au plus d'une image de poids posée par [`draw_planes`] (64 px à
/// l'échelle 3).
const MAX_DRAW_SIDE: usize = 192;

/// Pixel prémultiplié `i` : `α = Σw`, canal = `round(Σ w·c / 255)`, un
/// plan de `n` poids par couleur.
fn tint_pixel(weights: &[u8], n: usize, i: usize, colors: &[Color]) -> u32 {
    let (mut a, mut r, mut g, mut b) = (0u32, 0u32, 0u32, 0u32);
    for (k, c) in colors.iter().enumerate() {
        let w = u32::from(weights.get(k * n + i).copied().unwrap_or(0));
        a += w;
        r += w * u32::from(c.r());
        g += w * u32::from(c.g());
        b += w * u32::from(c.b());
    }
    let d = |v: u32| (v + 127) / 255;
    (a.min(255) << 24) | (d(r) << 16) | (d(g) << 8) | d(b)
}

/// Image prémultipliée des poids teints par `colors` (une par plan).
fn tint(p: &Planes, colors: &[Color]) -> IconImage {
    let n = (p.size as usize) * (p.size as usize);
    let colors = colors.get(..p.count.min(colors.len())).unwrap_or(&[]);
    let data = (0..n).map(|i| tint_pixel(&p.data, n, i, colors)).collect();
    IconImage { size: p.size, data }
}

/// Teint et pose des poids pré-calculés ([`Planes::data`] : plans de
/// `size²` octets), une couleur par plan (les plans au-delà de `colors`
/// sont ignorés), coin haut gauche en `at`, dans le rognage du canevas.
/// Sans allocation ni rastériseur ; identique au pixel à
/// [`IconImage::draw`] de [`render`]. Ne pose rien si `size` est nul ou
/// dépasse 192, si `weights` n'est pas fait de plans entiers ou si
/// `colors` est vide.
#[allow(clippy::cast_possible_wrap, clippy::cast_possible_truncation)]
pub fn draw_planes(
    canvas: &mut Canvas<'_>,
    at: Point,
    size: u32,
    weights: &[u8],
    colors: &[Color],
) {
    let side = size as usize;
    if side > MAX_DRAW_SIDE {
        return;
    }
    // Côté nul : `n` = 0, aucune longueur non vide n'en est un multiple.
    let n = side * side;
    if weights.is_empty() || !weights.len().is_multiple_of(n) {
        return;
    }
    let colors = colors
        .get(..(weights.len() / n).min(colors.len()))
        .unwrap_or(&[]);
    // Sans couleur, chaque pixel est transparent : rien ne change.
    let mut row = [0u32; MAX_DRAW_SIDE];
    for y in 0..side {
        for (x, px) in row.iter_mut().take(side).enumerate() {
            *px = tint_pixel(weights, n, y * side + x, colors);
        }
        if let Ok(px) = Pixels::new(&row[..side], size, 1, side) {
            let r = Rect::from_ltrb(0, 0, size as i32, 1);
            canvas.blend_premultiplied(&px, r, at.offset(0, y as i32));
        }
    }
}
