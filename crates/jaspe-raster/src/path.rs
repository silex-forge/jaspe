//! Rastériseur anticrénelé par couverture exacte.
//!
//! Méthode (celle des « cellules » de FreeType et de libart, refaite en
//! entiers) : chaque arête est découpée par rangée de pixels puis par
//! colonne ; dans chaque cellule traversée on accumule
//! - `cover` : la hauteur signée traversée (en 1/256 px) ;
//! - `area` : `cover × (fx₀ + fx₁)`, deux fois l'aire à gauche de l'arête
//!   dans la cellule.
//!
//! Le balayage de la rangée fait la somme courante des `cover` ; la
//! couverture signée d'un pixel vaut `Σcover × 512 − area` (un pixel plein
//! = 131 072), ramenée à 0..=255 par la règle de remplissage. L'aire est
//! exacte au 1/256 px des sommets près ; la seule approximation est
//! l'arrondi de la couverture sur 8 bits.
//!
//! **Déterminisme et tuiles.** Toutes les intersections sont calculées par
//! la même formule à partir des extrémités de l'arête (rangées) puis du
//! morceau de rangée (colonnes), avec une division entière arrondie vers
//! −∞ : le résultat d'un pixel ne dépend pas du rognage. Rendre par tuiles
//! ou par bandes donne donc les mêmes octets que rendre en entier, et deux
//! polygones qui partagent une arête s'y annulent exactement.
//!
//! **Entrées hostiles.** Les sommets sont ramenés dans ±2²⁸ (1/256 px),
//! soit ±1 048 576 px : les produits tiennent dans un `i64`. Le travail est
//! borné par le rognage (rangées et colonnes hors rognage ne sont pas
//! parcourues ; ce qui est à gauche est replié sur la première colonne).
//! Les accumulateurs `i32` s'enroulent au-delà de 16 384 arêtes empilées
//! dans un même pixel : résultat défini, jamais de panique.

use alloc::vec::Vec;

use jaspe_geom::{Fixed, PointF, Rect};

/// Règle de remplissage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FillRule {
    /// Non nul : intérieur si le nombre d'enroulements est non nul.
    NonZero,
    /// Pair-impair : intérieur si le nombre de traversées est impair.
    EvenOdd,
}

/// Bornes des coordonnées (en 1/256 px).
const COORD_LIMIT: i32 = 1 << 28;
/// Un pixel en 1/256 px.
const ONE: i64 = 256;
/// Couverture signée d'un pixel plein (`256 × 512`).
const FULL: i64 = 131_072;

/// Arête normalisée (`y0 < y1`), `dir` = +1 descendante, −1 montante.
#[derive(Clone, Copy, Debug)]
struct Edge {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    dir: i32,
}

impl Edge {
    /// Abscisse à l'ordonnée `y` (`y0 <= y <= y1`), arrondie vers −∞.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "abscisses et ordonnées ramenées à ±2²⁸ (COORD_LIMIT), cellules d'au plus MAX_DIM colonnes : produits de deux écarts < 2⁵⁸, couvertures ≤ 2¹⁷ par cellule"
    )]
    fn x_at(&self, y: i64) -> i64 {
        let (x0, y0, x1, y1) = (
            i64::from(self.x0),
            i64::from(self.y0),
            i64::from(self.x1),
            i64::from(self.y1),
        );
        if y <= y0 {
            return x0;
        }
        if y >= y1 {
            return x1;
        }
        x0 + ((y - y0) * (x1 - x0)).div_euclid(y1 - y0)
    }
}

fn clamp_coord(v: i32) -> i32 {
    v.clamp(-COORD_LIMIT, COORD_LIMIT)
}

/// Chemin de contours polygonaux et tampons de balayage réutilisables :
/// après le premier rendu d'une taille donnée, plus aucune allocation.
#[derive(Clone, Debug, Default)]
pub struct Rasterizer {
    edges: Vec<Edge>,
    active: Vec<u32>,
    start: Option<(i32, i32)>,
    last: (i32, i32),
    cover: Vec<i32>,
    area: Vec<i32>,
    row: Vec<u8>,
}

/// Cellules d'une rangée en cours d'accumulation.
struct Cells<'a> {
    cover: &'a mut [i32],
    area: &'a mut [i32],
    /// Bord gauche du rognage, en 1/256 px.
    left: i64,
    /// Bord droit du rognage, en 1/256 px.
    right: i64,
    /// Première et dernière cellule touchées.
    lo: usize,
    hi: usize,
}

impl Cells<'_> {
    /// Ajoute un morceau dans la cellule `c`, de `fx0` à `fx1` (dans
    /// `0..=256`), de hauteur `dy` signée.
    #[allow(clippy::cast_possible_truncation)]
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "abscisses et ordonnées ramenées à ±2²⁸ (COORD_LIMIT), cellules d'au plus MAX_DIM colonnes : produits de deux écarts < 2⁵⁸, couvertures ≤ 2¹⁷ par cellule"
    )]
    fn add(&mut self, c: usize, fx0: i64, fx1: i64, dy: i64) {
        if dy == 0 {
            return;
        }
        let (Some(cv), Some(ar)) = (self.cover.get_mut(c), self.area.get_mut(c)) else {
            return;
        };
        // |dy| ≤ 256 et fx0 + fx1 ≤ 512 : les deux tiennent dans un i32.
        *cv = cv.wrapping_add(dy as i32);
        *ar = ar.wrapping_add((dy * (fx0 + fx1)) as i32);
        self.lo = self.lo.min(c);
        self.hi = self.hi.max(c);
    }

    /// Index de cellule de l'abscisse `x` (dans `left..=right`).
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "abscisses et ordonnées ramenées à ±2²⁸ (COORD_LIMIT), cellules d'au plus MAX_DIM colonnes : produits de deux écarts < 2⁵⁸, couvertures ≤ 2¹⁷ par cellule"
    )]
    fn col(&self, x: i64) -> usize {
        ((x - self.left) >> 8) as usize
    }

    #[expect(
        clippy::arithmetic_side_effects,
        reason = "abscisses et ordonnées ramenées à ±2²⁸ (COORD_LIMIT), cellules d'au plus MAX_DIM colonnes : produits de deux écarts < 2⁵⁸, couvertures ≤ 2¹⁷ par cellule"
    )]
    fn col_start(&self, c: usize) -> i64 {
        self.left + i64::try_from(c).unwrap_or(0) * ONE
    }

    /// Morceau de rangée de `(xa, ya)` à `(xb, yb)` (`0 <= ya < yb <= 256`),
    /// signé par `dir`. Il est coupé aux bords de colonnes (et du rognage) ;
    /// chaque morceau, pris dans le sens des y croissants, ajoute sa hauteur
    /// à sa colonne. Ce qui est à gauche du rognage est replié sur la
    /// première colonne (une arête à gauche couvre tout ce qui est à sa
    /// droite) ; ce qui est à droite n'affecte aucun pixel visible.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "abscisses et ordonnées ramenées à ±2²⁸ (COORD_LIMIT), cellules d'au plus MAX_DIM colonnes : produits de deux écarts < 2⁵⁸, couvertures ≤ 2¹⁷ par cellule"
    )]
    fn line(&mut self, xa: i64, ya: i64, xb: i64, yb: i64, dir: i64) {
        // Ordonnée à l'abscisse `x`, toujours depuis les extrémités du
        // morceau : la même quel que soit le rognage.
        let y_at = |x: i64| {
            if xa == xb {
                ya
            } else {
                ya + ((x - xa) * (yb - ya)).div_euclid(xb - xa)
            }
        };
        let (l, r) = (self.left, self.right);
        if xa == xb {
            if xa < l {
                self.add(0, 0, 0, (yb - ya) * dir);
            } else if xa < r {
                let c = self.col(xa);
                let f = xa - self.col_start(c);
                self.add(c, f, f, (yb - ya) * dir);
            }
            return;
        }
        let (mut x, mut y) = (xa, ya);
        if xa < xb {
            if x < l {
                let nx = xb.min(l);
                let ny = y_at(nx);
                self.add(0, 0, 0, (ny - y) * dir);
                (x, y) = (nx, ny);
            }
            while x < xb && x < r {
                let c = self.col(x);
                let cs = self.col_start(c);
                let nx = xb.min(cs + ONE);
                let ny = y_at(nx);
                self.add(c, x - cs, nx - cs, (ny - y) * dir);
                (x, y) = (nx, ny);
            }
        } else {
            if x > r {
                if xb >= r {
                    return;
                }
                x = r;
                y = y_at(r);
            }
            while x > xb && x > l {
                let c = self.col(x - 1);
                let cs = self.col_start(c);
                let nx = xb.max(cs);
                let ny = y_at(nx);
                self.add(c, x - cs, nx - cs, (ny - y) * dir);
                (x, y) = (nx, ny);
            }
            if x > xb {
                self.add(0, 0, 0, (yb - y) * dir);
            }
        }
    }
}

impl Rasterizer {
    /// Rastériseur vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Oublie le chemin (garde les tampons).
    pub fn clear(&mut self) {
        self.edges.clear();
        self.start = None;
    }

    /// Travail du remplissage du chemin en cours dans `clip`, à une
    /// constante près : un pas par arête, par rangée de pixels qu'elle
    /// traverse dans `clip` et par colonne qu'elle y balaie. Aucune
    /// horloge : un appelant le compare à un budget avant de remplir.
    #[must_use]
    pub fn cost(&self, clip: Rect) -> u64 {
        let top = i64::from(clip.y0()).saturating_mul(ONE);
        let bottom = i64::from(clip.y1()).saturating_mul(ONE);
        let width = u64::from(clip.width());
        self.edges.iter().fold(0u64, |sum, e| {
            let y0 = i64::from(e.y0).clamp(top, bottom);
            let y1 = i64::from(e.y1).clamp(top, bottom);
            let rows = u64::try_from(y1.saturating_sub(y0) / 256).unwrap_or(0);
            let cols = if y1 > y0 {
                (u64::from(e.x0.abs_diff(e.x1)) / 256).min(width)
            } else {
                0
            };
            sum.saturating_add(1)
                .saturating_add(rows)
                .saturating_add(cols)
        })
    }

    fn push_edge(&mut self, from: (i32, i32), to: (i32, i32)) {
        if from.1 == to.1 {
            return; // horizontale : aucune hauteur, aucune couverture
        }
        let (dir, (a, b)) = if from.1 < to.1 {
            (1, (from, to))
        } else {
            (-1, (to, from))
        };
        self.edges.push(Edge {
            x0: a.0,
            y0: a.1,
            x1: b.0,
            y1: b.1,
            dir,
        });
    }

    /// Commence un contour en `p` (ferme le précédent).
    pub fn move_to(&mut self, p: PointF) {
        self.close();
        let p = (clamp_coord(p.x.raw()), clamp_coord(p.y.raw()));
        self.start = Some(p);
        self.last = p;
    }

    /// Segment jusqu'à `p` (commence un contour s'il n'y en a pas).
    pub fn line_to(&mut self, p: PointF) {
        let p = (clamp_coord(p.x.raw()), clamp_coord(p.y.raw()));
        if self.start.is_none() {
            self.start = Some(p);
        } else {
            self.push_edge(self.last, p);
        }
        self.last = p;
    }

    /// Point courant (ramené dans les bornes) ; `None` hors contour.
    fn current(&self) -> Option<PointF> {
        self.start
            .map(|_| PointF::new(Fixed::from_raw(self.last.0), Fixed::from_raw(self.last.1)))
    }

    /// Quadratique jusqu'à `to`, contrôle `ctrl`, aplatie à
    /// [`DEFAULT_TOLERANCE`](crate::DEFAULT_TOLERANCE) près. Sans point
    /// courant, commence un contour en `to`.
    pub fn quad_to(&mut self, ctrl: PointF, to: PointF) {
        self.quad_to_within(ctrl, to, crate::DEFAULT_TOLERANCE);
    }

    /// [`quad_to`](Self::quad_to) avec une tolérance en 1/256 px.
    pub fn quad_to_within(&mut self, ctrl: PointF, to: PointF, tolerance_256: i32) {
        match self.current() {
            None => self.line_to(to),
            Some(from) => crate::flatten_quad(from, ctrl, to, tolerance_256, |p| self.line_to(p)),
        }
    }

    /// Cubique jusqu'à `to`, contrôles `c1` et `c2`, aplatie à
    /// [`DEFAULT_TOLERANCE`](crate::DEFAULT_TOLERANCE) près. Sans point
    /// courant, commence un contour en `to`.
    pub fn cubic_to(&mut self, c1: PointF, c2: PointF, to: PointF) {
        self.cubic_to_within(c1, c2, to, crate::DEFAULT_TOLERANCE);
    }

    /// [`cubic_to`](Self::cubic_to) avec une tolérance en 1/256 px.
    pub fn cubic_to_within(&mut self, c1: PointF, c2: PointF, to: PointF, tolerance_256: i32) {
        match self.current() {
            None => self.line_to(to),
            Some(from) => {
                crate::flatten_cubic(from, c1, c2, to, tolerance_256, |p| self.line_to(p));
            }
        }
    }

    /// Ferme le contour courant (segment vers son premier point).
    pub fn close(&mut self) {
        if let Some(s) = self.start.take() {
            self.push_edge(self.last, s);
        }
    }

    /// Ajoute le polygone fermé `points`.
    pub fn polygon(&mut self, points: &[PointF]) {
        let mut it = points.iter();
        if let Some(&first) = it.next() {
            self.move_to(first);
            for &p in it {
                self.line_to(p);
            }
            self.close();
        }
    }

    /// Rend le chemin (contour courant fermé) dans `clip`, et appelle
    /// `out(x, y, couvertures)` pour chaque plage touchée, de haut en bas.
    /// Le chemin est gardé : on peut le rendre à nouveau dans un autre
    /// rognage (tuiles, bandes). `clip` est borné à
    /// [`Canvas::MAX_DIM`](crate::Canvas::MAX_DIM) de côté.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "abscisses et ordonnées ramenées à ±2²⁸ (COORD_LIMIT), cellules d'au plus MAX_DIM colonnes : produits de deux écarts < 2⁵⁸, couvertures ≤ 2¹⁷ par cellule"
    )]
    pub fn render(&mut self, clip: Rect, rule: FillRule, mut out: impl FnMut(i32, i32, &[u8])) {
        self.close();
        let max = i32::try_from(crate::Canvas::MAX_DIM).unwrap_or(i32::MAX);
        let clip = clip.intersect(&Rect::from_ltrb(
            clip.x0(),
            clip.y0(),
            clip.x0().saturating_add(max),
            clip.y0().saturating_add(max),
        ));
        if clip.is_empty() || self.edges.is_empty() {
            return;
        }
        let width = clip.width() as usize;
        if self.cover.len() < width + 2 {
            self.cover.resize(width + 2, 0);
            self.area.resize(width + 2, 0);
            self.row.resize(width + 2, 0);
        }
        self.edges.sort_unstable_by_key(|e| e.y0);
        self.active.clear();
        let mut next = 0usize;
        let (left, right) = (i64::from(clip.x0()) * ONE, i64::from(clip.x1()) * ONE);
        let first_row = clip
            .y0()
            .max(self.edges.first().map_or(clip.y1(), |e| e.y0 >> 8));
        for y in first_row..clip.y1() {
            let top = i64::from(y) * ONE;
            let bottom = top + ONE;
            // Arêtes qui commencent avant le bas de la rangée.
            while let Some(e) = self.edges.get(next) {
                if i64::from(e.y0) >= bottom {
                    break;
                }
                self.active.push(u32::try_from(next).unwrap_or(u32::MAX));
                next += 1;
            }
            // Arêtes finies au-dessus de la rangée.
            let edges = &self.edges;
            self.active
                .retain(|&i| edges.get(i as usize).is_some_and(|e| i64::from(e.y1) > top));
            if self.active.is_empty() {
                if next >= self.edges.len() {
                    break;
                }
                continue;
            }
            let mut cells = Cells {
                cover: &mut self.cover[..width + 2],
                area: &mut self.area[..width + 2],
                left,
                right,
                lo: usize::MAX,
                hi: 0,
            };
            for &i in &self.active {
                let Some(e) = self.edges.get(i as usize) else {
                    continue;
                };
                let ya = i64::from(e.y0).max(top);
                let yb = i64::from(e.y1).min(bottom);
                if ya >= yb {
                    continue;
                }
                let (xa, xb) = (e.x_at(ya), e.x_at(yb));
                cells.line(xa, ya - top, xb, yb - top, i64::from(e.dir));
            }
            let (lo, hi) = (cells.lo, cells.hi);
            if lo == usize::MAX {
                continue;
            }
            // Balayage de lo à la fin (ce qui suit la dernière cellule a la
            // couverture constante de la somme courante).
            let mut acc: i32 = 0;
            let mut end = width;
            for i in lo..width {
                if i <= hi {
                    acc = acc.wrapping_add(self.cover[i]);
                    let v = i64::from(acc) * 512 - i64::from(self.area[i]);
                    self.row[i] = coverage(v, rule);
                } else if acc == 0 {
                    end = i;
                    break;
                } else {
                    let v = coverage(i64::from(acc) * 512, rule);
                    self.row[i..width].fill(v);
                    break;
                }
            }
            // Remise à zéro des cellules touchées (y compris les deux de
            // garde au-delà de la largeur).
            let hi_clear = (hi + 1).min(width + 2);
            self.cover[lo..hi_clear].fill(0);
            self.area[lo..hi_clear].fill(0);
            let x = clip
                .x0()
                .saturating_add(i32::try_from(lo).unwrap_or(i32::MAX));
            if lo < end {
                out(x, y, &self.row[lo..end]);
            }
        }
    }
}

/// Couverture signée → 0..=255 selon la règle.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "abscisses et ordonnées ramenées à ±2²⁸ (COORD_LIMIT), cellules d'au plus MAX_DIM colonnes : produits de deux écarts < 2⁵⁸, couvertures ≤ 2¹⁷ par cellule"
)]
fn coverage(v: i64, rule: FillRule) -> u8 {
    let a = v.unsigned_abs();
    let full = FULL.unsigned_abs();
    let a = match rule {
        FillRule::NonZero => a.min(full),
        FillRule::EvenOdd => {
            let m = a % (2 * full);
            if m > full { 2 * full - m } else { m }
        }
    };
    ((a * 255 + full / 2) >> 17) as u8
}
