//! Textes des widgets : gardés par identifiant, mesurés pour la mise en
//! page ([`jaspe_layout::Measure`]) et mis en forme une fois par
//! (révision, largeur, lignes, sens) : redessiner un widget dont le texte
//! n'a pas changé ne refait aucune mise en forme. La mise en forme que le
//! rendu dessine est gardée à part de celle que la mise en page mesure :
//! l'une ne remplace jamais l'autre.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use jaspe_geom::{Fixed, Rect};
use jaspe_layout::{Dir, Measure};
use jaspe_text::{
    Bounds, Exhausted, Font, GlyphId, GlyphKind, Layout, Paragraph, ShapeCache, Work,
    bidi::Direction,
};
use jaspe_theme::font::Type;

use crate::display::{DisplayList, Item};

/// Octets au plus par texte : au-delà, le texte est tronqué à la dernière
/// frontière de caractère.
pub const MAX_TEXT_BYTES: usize = 64 * 1024;

/// Identifiant d'un texte ; périmé quand le texte est rendu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextId {
    index: u32,
    generation: u32,
}

impl TextId {
    /// Clé de mesure de la mise en page.
    #[must_use]
    pub const fn key(self) -> u32 {
        self.index
    }
}

/// Style d'un texte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextStyle {
    /// Taille et interligne de l'échelle typographique.
    pub kind: Type,
    /// Sens de base : celui de l'interface (libellés) ou le premier
    /// caractère fort (texte saisi par l'utilisateur).
    pub auto_dir: bool,
}

impl TextStyle {
    /// Libellé de l'interface (sens de l'interface).
    #[must_use]
    pub const fn label(kind: Type) -> Self {
        Self {
            kind,
            auto_dir: false,
        }
    }

    /// Texte de l'utilisateur (sens du premier caractère fort).
    #[must_use]
    pub const fn user(kind: Type) -> Self {
        Self {
            kind,
            auto_dir: true,
        }
    }

    const fn strong(&self) -> bool {
        self.kind.weight >= 600
    }
}

/// Paragraphe gardé et sa clé.
#[derive(Debug)]
struct Shaped {
    rev: u32,
    width: Option<Fixed>,
    lines: u8,
    dir: Dir,
    para: Paragraph,
    /// Encre du paragraphe, relative au coin haut gauche de sa boîte
    /// (calculée seulement pour un paragraphe dessiné).
    ink: Option<Rect>,
}

impl Shaped {
    fn is(&self, rev: u32, width: Option<Fixed>, lines: u8, dir: Dir) -> bool {
        self.rev == rev && self.width == width && self.lines == lines && self.dir == dir
    }
}

/// Clé de cache d'un englobant de glyphe : pile (0 : 400, 1 : 600), rang
/// de la police dans la pile, glyphe.
type InkKey = (u8, u8, u16);

/// Englobants de glyphes gardés au plus : au-delà, le cache est vidé
/// (mémoire bornée, recalcul au besoin).
pub const MAX_INK_GLYPHS: usize = 4096;

/// Marge, en pixels, ajoutée autour de l'englobant d'un glyphe : la
/// position du glyphe est arrondie au quart de pixel au dessin (écart d'au
/// plus 1/8 px que l'arrondi vers l'extérieur couvre déjà) ; ce pixel est
/// une sûreté, l'emprise reste ainsi juste au-delà de l'encre exacte. Le
/// rendu rogne de toute façon le texte à l'emprise : rien n'en sort.
const INK_MARGIN: i32 = 1;

/// Cases de la mémoire directe (sur la pile, indexée par les bits bas du
/// glyphe) des englobants mis à l'échelle pendant le calcul d'une encre,
/// moins un.
const INK_MEMO_MASK: usize = 63;

/// Un texte et ses trois mises en forme. Celle de la mise en page
/// (`layout`) et celle du dessin (`drawn`) ne se remplacent jamais l'une
/// l'autre : remesurer un texte sans le redessiner ne retire rien à ce que
/// le rendu dessine. `pending` est celle d'un dessin pas encore validé
/// (liste refaite mais pas encore gardée, budget épuisé) ; elle devient
/// `drawn` quand la liste qui la cite est gardée ([`TextStore::commit`]).
#[derive(Debug)]
struct Entry {
    generation: u32,
    live: bool,
    text: Vec<u8>,
    style: TextStyle,
    /// Lignes au plus pour la mise en page (0 : sans limite).
    lines: u8,
    rev: u32,
    natural: Option<(u32, Fixed, Fixed)>,
    /// Place réservée autour du texte dans sa mesure (icône d'un bouton,
    /// marges qui ne sont pas des jetons).
    extra: (Fixed, Fixed),
    layout: Option<Shaped>,
    pending: Option<Shaped>,
    drawn: Option<Shaped>,
}

impl Entry {
    /// Mise en forme gardée pour exactement cette clé, quelle que soit sa
    /// place.
    fn find(&self, width: Option<Fixed>, lines: u8, dir: Dir) -> Option<&Shaped> {
        [&self.drawn, &self.pending, &self.layout]
            .into_iter()
            .flatten()
            .find(|s| s.is(self.rev, width, lines, dir))
    }
}

/// Les deux piles de polices de l'interface (graisses 400 et 600).
#[derive(Clone, Copy, Debug)]
pub struct Fonts<'f, 'a> {
    /// Graisse 400.
    pub regular: &'f [Font<'a>],
    /// Graisse 600.
    pub strong: &'f [Font<'a>],
}

/// Magasin des textes d'une fenêtre.
#[derive(Debug)]
pub struct TextStore<'f, 'a> {
    fonts: Fonts<'f, 'a>,
    entries: Vec<Entry>,
    free: Vec<u32>,
    dir: Dir,
    shaped: u64,
    /// Mises en forme reprises d'une autre largeur ([`TextStore::rewrapped`]).
    rewrapped: u64,
    /// Caches de mise en forme gardés d'un texte à l'autre, graisses 400
    /// et 600 : recherches, classes, avances et crénage lus une fois pour
    /// la fenêtre.
    shaping: [ShapeCache; 2],
    live: usize,
    /// Englobants réels des glyphes déjà vus (au plus
    /// [`MAX_INK_GLYPHS`]).
    ink: BTreeMap<InkKey, Option<Bounds>>,
    /// Contours lus pour l'encre depuis la création (compteur).
    outlines: u64,
    /// Recherches dans le cache des englobants depuis la création
    /// (compteur : une par glyphe distinct d'un paragraphe).
    ink_lookups: u64,
}

/// Coupe `text` à [`MAX_TEXT_BYTES`] sur une frontière de caractère UTF-8.
fn clamp_len(text: &[u8]) -> &[u8] {
    if text.len() <= MAX_TEXT_BYTES {
        return text;
    }
    let mut end = MAX_TEXT_BYTES;
    while end > 0 && text.get(end).is_some_and(|b| b & 0xC0 == 0x80) {
        end = end.saturating_sub(1);
    }
    text.get(..end).unwrap_or_default()
}

impl<'f, 'a> TextStore<'f, 'a> {
    /// Magasin vide.
    #[must_use]
    pub const fn new(fonts: Fonts<'f, 'a>) -> Self {
        Self {
            fonts,
            entries: Vec::new(),
            free: Vec::new(),
            dir: Dir::Ltr,
            shaped: 0,
            rewrapped: 0,
            shaping: [ShapeCache::new(), ShapeCache::new()],
            live: 0,
            ink: BTreeMap::new(),
            outlines: 0,
            ink_lookups: 0,
        }
    }

    /// Contours de glyphes lus pour mesurer l'encre depuis la création
    /// (compteur : un glyphe déjà vu n'en coûte aucun).
    #[must_use]
    pub const fn ink_outlines(&self) -> u64 {
        self.outlines
    }

    /// Recherches dans le cache des englobants de glyphes depuis la
    /// création : une par glyphe distinct de chaque paragraphe dessiné
    /// (les répétitions sont lues dans une mémoire du paragraphe).
    #[must_use]
    pub const fn ink_lookups(&self) -> u64 {
        self.ink_lookups
    }

    /// Textes vivants.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.live
    }

    /// Aucun texte ?
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// Paragraphes remis en page d'une mise en forme gardée, sans mise en
    /// forme nouvelle, depuis la création (compris dans
    /// [`TextStore::shaped`]).
    #[must_use]
    pub const fn rewrapped(&self) -> u64 {
        self.rewrapped
    }

    /// Caches de mise en forme (re)faits depuis la création : un par
    /// graisse employée, la pile de polices ne changeant pas.
    #[must_use]
    pub const fn shaping_resets(&self) -> u64 {
        self.shaping[0]
            .resets()
            .saturating_add(self.shaping[1].resets())
    }

    /// Mises en forme faites depuis la création (compteur : un texte
    /// inchangé n'en coûte aucune).
    #[must_use]
    pub const fn shaped(&self) -> u64 {
        self.shaped
    }

    pub(crate) fn set_dir(&mut self, dir: Dir) {
        self.dir = dir;
    }

    fn at(&self, id: TextId) -> Option<&Entry> {
        let e = self.entries.get(usize::try_from(id.index).ok()?)?;
        (e.live && e.generation == id.generation).then_some(e)
    }

    fn at_mut(&mut self, id: TextId) -> Option<&mut Entry> {
        let e = self.entries.get_mut(usize::try_from(id.index).ok()?)?;
        (e.live && e.generation == id.generation).then_some(e)
    }

    /// Ajoute un texte ; `lines` borne ses lignes dans la mise en page
    /// (0 : sans limite). `None` au-delà de 2³² textes.
    pub fn add(&mut self, text: &[u8], style: TextStyle, lines: u8) -> Option<TextId> {
        let text = clamp_len(text);
        let entry = |generation| Entry {
            generation,
            live: true,
            text: text.to_vec(),
            style,
            lines,
            rev: 0,
            natural: None,
            extra: (Fixed::ZERO, Fixed::ZERO),
            layout: None,
            pending: None,
            drawn: None,
        };
        let id = if let Some(index) = self.free.pop() {
            let e = self.entries.get_mut(usize::try_from(index).ok()?)?;
            let generation = e.generation.wrapping_add(1);
            *e = entry(generation);
            TextId { index, generation }
        } else {
            let index = u32::try_from(self.entries.len()).ok()?;
            self.entries.push(entry(0));
            TextId {
                index,
                generation: 0,
            }
        };
        self.live = self.live.saturating_add(1);
        Some(id)
    }

    /// Rend un texte ; son identifiant est périmé.
    pub fn remove(&mut self, id: TextId) {
        if let Some(e) = self.at_mut(id) {
            e.live = false;
            e.text = Vec::new();
            e.layout = None;
            e.pending = None;
            e.drawn = None;
            self.free.push(id.index);
            self.live = self.live.saturating_sub(1);
        }
    }

    /// Remplace le texte (s'il change) ; `true` s'il a changé.
    pub fn set(&mut self, id: TextId, text: &[u8]) -> bool {
        let text = clamp_len(text);
        let Some(e) = self.at_mut(id) else {
            return false;
        };
        if e.text == text {
            return false;
        }
        e.text.clear();
        e.text.extend_from_slice(text);
        e.rev = e.rev.wrapping_add(1);
        e.natural = None;
        true
    }

    /// Octets du texte.
    #[must_use]
    pub fn get(&self, id: TextId) -> Option<&[u8]> {
        self.at(id).map(|e| e.text.as_slice())
    }

    /// Accès en écriture au texte (édition en place) ; [`TextStore::touch`]
    /// doit suivre toute modification.
    pub(crate) fn bytes_mut(&mut self, id: TextId) -> Option<&mut Vec<u8>> {
        self.at_mut(id).map(|e| &mut e.text)
    }

    /// Signale une modification faite par [`TextStore::bytes_mut`].
    pub(crate) fn touch(&mut self, id: TextId) {
        if let Some(e) = self.at_mut(id) {
            if e.text.len() > MAX_TEXT_BYTES {
                let keep = clamp_len(&e.text).len();
                e.text.truncate(keep);
            }
            e.rev = e.rev.wrapping_add(1);
            e.natural = None;
        }
    }

    /// Révision (change à chaque modification).
    #[must_use]
    pub fn rev(&self, id: TextId) -> Option<u32> {
        self.at(id).map(|e| e.rev)
    }

    /// Style.
    #[must_use]
    pub fn style(&self, id: TextId) -> Option<TextStyle> {
        self.at(id).map(|e| e.style)
    }

    /// Pile de polices du texte et son rang de cache de glyphes.
    pub(crate) fn fonts_of(&self, id: TextId) -> (&'f [Font<'a>], u32) {
        match self.at(id) {
            Some(e) if e.style.strong() => (self.fonts.strong, 1),
            _ => (self.fonts.regular, 0),
        }
    }

    /// Taille sans limite de largeur (largeur, hauteur), si la mise en page
    /// l'a déjà mesurée pour la révision courante.
    #[must_use]
    pub fn natural(&self, id: TextId) -> Option<(Fixed, Fixed)> {
        let e = self.at(id)?;
        e.natural
            .filter(|&(rev, ..)| rev == e.rev)
            .map(|(_, w, h)| (w, h))
    }

    /// Réserve `width` × `height` px de plus dans la mesure du texte par la
    /// mise en page (une icône au début d'un bouton, des marges hors
    /// jetons) ; le propriétaire doit être remis en page.
    pub fn set_extra(&mut self, id: TextId, width: Fixed, height: Fixed) {
        if let Some(e) = self.at_mut(id) {
            e.extra = (width.max(Fixed::ZERO), height.max(Fixed::ZERO));
        }
    }

    /// Taille sans limite de largeur, mesurée maintenant si besoin (une
    /// mise en forme gardée pour la mise en page).
    pub fn measure_natural(&mut self, id: TextId, work: &mut Work) -> Option<(Fixed, Fixed)> {
        self.at(id)?;
        let size = self.measure_text(id.index, None, work);
        if work.is_exhausted() {
            return None;
        }
        Some(size)
    }

    /// Paragraphe gardé pour exactement cette clé (révision courante, sens
    /// de l'interface), sans mise en forme.
    #[must_use]
    pub fn cached(&self, id: TextId, width: Option<Fixed>, lines: u8) -> Option<&Paragraph> {
        self.at(id)?.find(width, lines, self.dir).map(|s| &s.para)
    }

    /// Met le texte d'index `index` en forme pour la clé donnée (aucune
    /// place n'est touchée).
    fn shape(
        &mut self,
        index: usize,
        width: Option<Fixed>,
        lines: u8,
        work: &mut Work,
    ) -> Option<Result<Shaped, Exhausted>> {
        let dir = self.dir;
        let e = self.entries.get(index)?;
        let fonts = if e.style.strong() {
            self.fonts.strong
        } else {
            self.fonts.regular
        };
        let layout = Layout {
            max_width: width,
            max_lines: (lines > 0).then_some(usize::from(lines)),
            align: jaspe_text::Align::Start,
            direction: if e.style.auto_dir {
                Direction::Auto
            } else {
                match dir {
                    Dir::Ltr => Direction::Ltr,
                    Dir::Rtl => Direction::Rtl,
                }
            },
            line_height: Fixed::from_int(i32::try_from(e.style.kind.line_height).unwrap_or(0)),
        };
        let style = jaspe_text::Style::new(i32::try_from(e.style.kind.size).unwrap_or(0));
        // La mise en forme ne dépend pas de la largeur : une mise en forme
        // gardée du même texte est remise en page plutôt que refaite.
        let reused = [&e.drawn, &e.pending, &e.layout]
            .into_iter()
            .flatten()
            .filter(|s| s.rev == e.rev)
            .find_map(|s| s.para.rewrap(fonts, &e.text, &layout, work));
        let built = match reused {
            Some(r) => {
                self.rewrapped = self.rewrapped.saturating_add(1);
                r
            }
            None => {
                let [regular, strong] = &mut self.shaping;
                let cache = if e.style.strong() { strong } else { regular };
                Paragraph::with_cache(fonts, &e.text, &style, &layout, work, cache)
            }
        };
        let para = match built {
            Ok(p) => p,
            Err(x) => return Some(Err(x)),
        };
        self.shaped = self.shaped.saturating_add(1);
        Some(Ok(Shaped {
            rev: e.rev,
            width,
            lines,
            dir,
            para,
            ink: None,
        }))
    }

    /// Paragraphe du texte dans `width` sur au plus `lines` lignes (0 :
    /// sans limite), mis en forme seulement si aucune mise en forme gardée
    /// n'a cette clé. Une nouvelle mise en forme prend la place de la mise
    /// en page, jamais celle du dessin.
    ///
    /// # Errors
    /// [`Exhausted`] si le budget `work` est dépassé (rien n'est gardé).
    pub fn paragraph(
        &mut self,
        id: TextId,
        width: Option<Fixed>,
        lines: u8,
        work: &mut Work,
    ) -> Option<Result<&Paragraph, Exhausted>> {
        let dir = self.dir;
        let index = usize::try_from(id.index).ok()?;
        if self.at(id)?.find(width, lines, dir).is_none() {
            let shaped = match self.shape(index, width, lines, work)? {
                Ok(s) => s,
                Err(x) => return Some(Err(x)),
            };
            self.entries.get_mut(index)?.layout = Some(shaped);
        }
        self.entries
            .get(index)?
            .find(width, lines, dir)
            .map(|s| Ok(&s.para))
    }

    /// Paragraphe à dessiner pour cette clé et son encre (relative au coin
    /// haut gauche de la boîte) : la mise en forme du dessin si elle a la
    /// clé, sinon une mise en forme en attente ([`TextStore::commit`] la
    /// rendra dessinée), reprise de la mise en page si elle a la clé.
    pub(crate) fn paint_paragraph(
        &mut self,
        id: TextId,
        width: Option<Fixed>,
        lines: u8,
        work: &mut Work,
    ) -> Option<Result<(&Paragraph, Rect), Exhausted>> {
        let dir = self.dir;
        let index = usize::try_from(id.index).ok()?;
        let e = self.at(id)?;
        let rev = e.rev;
        let in_drawn = e
            .drawn
            .as_ref()
            .is_some_and(|s| s.is(rev, width, lines, dir));
        let in_pending = e
            .pending
            .as_ref()
            .is_some_and(|s| s.is(rev, width, lines, dir));
        if !in_drawn && !in_pending {
            let from_layout = e
                .layout
                .as_ref()
                .is_some_and(|s| s.is(rev, width, lines, dir));
            let shaped = if from_layout {
                self.entries.get_mut(index)?.layout.take()?
            } else {
                match self.shape(index, width, lines, work)? {
                    Ok(s) => s,
                    Err(x) => return Some(Err(x)),
                }
            };
            self.entries.get_mut(index)?.pending = Some(shaped);
        }
        // Encre calculée une fois par mise en forme dessinée.
        let style = self.at(id)?.style;
        let slot = |e: &mut Entry| {
            if in_drawn {
                e.drawn.take()
            } else {
                e.pending.take()
            }
        };
        let mut shaped = slot(self.entries.get_mut(index)?)?;
        if shaped.ink.is_none() {
            match self.ink_of(&shaped.para, style, work) {
                Ok(ink) => shaped.ink = Some(ink),
                Err(x) => {
                    let e = self.entries.get_mut(index)?;
                    if in_drawn {
                        e.drawn = Some(shaped);
                    } else {
                        e.pending = Some(shaped);
                    }
                    return Some(Err(x));
                }
            }
        }
        let e = self.entries.get_mut(index)?;
        let place = if in_drawn {
            &mut e.drawn
        } else {
            &mut e.pending
        };
        let s = place.insert(shaped);
        Some(Ok((&s.para, s.ink.unwrap_or(Rect::EMPTY))))
    }

    /// Valide les textes d'une liste gardée : la mise en forme en attente
    /// qu'un élément cite devient celle du dessin.
    pub(crate) fn commit(&mut self, list: &DisplayList) {
        for item in list.items() {
            let Item::Text {
                text,
                rev,
                width,
                lines,
                dir,
                ..
            } = *item
            else {
                continue;
            };
            let Some(e) = self.at_mut(text) else {
                continue;
            };
            if e.drawn
                .as_ref()
                .is_some_and(|s| s.is(rev, width, lines, dir))
            {
                continue;
            }
            if e.pending
                .as_ref()
                .is_some_and(|s| s.is(rev, width, lines, dir))
            {
                e.drawn = e.pending.take();
            }
        }
    }

    /// Paragraphe dessiné par un élément de liste gardée et son encre ;
    /// `None` si aucune mise en forme dessinée n'a sa clé.
    pub(crate) fn drawn(
        &self,
        id: TextId,
        rev: u32,
        width: Option<Fixed>,
        lines: u8,
        dir: Dir,
    ) -> Option<(&Paragraph, Rect)> {
        let s = self.at(id)?.drawn.as_ref()?;
        s.is(rev, width, lines, dir)
            .then(|| (&s.para, s.ink.unwrap_or(Rect::EMPTY)))
    }

    /// Englobant réel (points du contour, variations comprises) d'un
    /// glyphe, gardé ; un pas de travail par contour lu.
    fn glyph_ink(&mut self, strong: bool, font: u8, g: GlyphId, work: &mut Work) -> Option<Bounds> {
        let key = (u8::from(strong), font, g.0);
        self.ink_lookups = self.ink_lookups.saturating_add(1);
        if let Some(b) = self.ink.get(&key) {
            return *b;
        }
        let stack = if strong {
            self.fonts.strong
        } else {
            self.fonts.regular
        };
        let b = stack
            .get(usize::from(font))
            .and_then(|f| f.ink(g).ok())
            .flatten();
        work.spend(1);
        self.outlines = self.outlines.saturating_add(1);
        if self.ink.len() >= MAX_INK_GLYPHS {
            self.ink.clear();
        }
        self.ink.insert(key, b);
        b
    }

    /// Encre d'un paragraphe, relative au coin haut gauche de sa boîte :
    /// union des englobants réels de ses glyphes posés comme
    /// [`Paragraph::draw`] les pose, élargis de [`INK_MARGIN`], et des
    /// cadres des glyphes manquants.
    ///
    /// # Errors
    /// [`Exhausted`] si le budget est dépassé.
    fn ink_of(
        &mut self,
        para: &Paragraph,
        style: TextStyle,
        work: &mut Work,
    ) -> Result<Rect, Exhausted> {
        let strong = style.strong();
        let size = i64::from(Fixed::from_int(i32::try_from(style.kind.size).unwrap_or(0)).raw());
        let mut ink = Rect::EMPTY;
        let mut memo = [(u32::MAX, None); INK_MEMO_MASK + 1];
        for line in para.lines() {
            let mut pen = i64::from(line.pen.raw());
            let y = line.baseline.floor();
            for g in para.glyphs().get(line.glyphs.clone()).unwrap_or_default() {
                if !work.spend(1) {
                    return Err(Exhausted {
                        spent: work.spent(),
                        limit: work.limit(),
                    });
                }
                let gx = pen.saturating_add(i64::from(g.x_offset.raw()));
                let gy = i64::from(y.saturating_add(g.y_offset.round()));
                let px = |raw: i64, up: bool| {
                    let v = if up {
                        raw.saturating_add(255).div_euclid(256)
                    } else {
                        raw.div_euclid(256)
                    };
                    i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX })
                };
                let r = match g.kind {
                    GlyphKind::Glyph(id) => {
                        // Englobant mis à l'échelle : mémorisé pour le
                        // paragraphe, un glyphe répété ne refait ni la
                        // recherche dans le cache ni les divisions.
                        let key = (u32::from(g.font) << 16) | u32::from(id.0);
                        let slot = usize::from(id.0) & INK_MEMO_MASK;
                        let hit = memo.get(slot).filter(|m| m.0 == key).map(|m| m.1);
                        let scaled = if let Some(s) = hit {
                            s
                        } else {
                            let s = self.glyph_ink(strong, g.font, id, work).map(|b| {
                                let upem = self
                                    .fonts_of_style(strong)
                                    .get(usize::from(g.font))
                                    .map_or(1, |f| i64::from(f.units_per_em().max(1)));
                                let scale =
                                    |u: i32| i64::from(u).saturating_mul(size).div_euclid(upem);
                                [
                                    scale(b.x_min),
                                    scale(b.y_min),
                                    scale(b.x_max),
                                    scale(b.y_max),
                                ]
                            });
                            if let Some(m) = memo.get_mut(slot) {
                                *m = (key, s);
                            }
                            s
                        };
                        let Some([x_min, y_min, x_max, y_max]) = scaled else {
                            pen = pen.saturating_add(i64::from(g.advance.raw()));
                            continue;
                        };
                        Rect::from_ltrb(
                            px(gx.saturating_add(x_min), false).saturating_sub(INK_MARGIN),
                            px(gy.saturating_mul(256).saturating_sub(y_max), false)
                                .saturating_sub(INK_MARGIN),
                            px(gx.saturating_add(x_max), true).saturating_add(INK_MARGIN),
                            px(gy.saturating_mul(256).saturating_sub(y_min), true)
                                .saturating_add(INK_MARGIN),
                        )
                    }
                    GlyphKind::Missing(_) => Rect::from_ltrb(
                        px(gx, false).saturating_sub(INK_MARGIN),
                        px(
                            gy.saturating_mul(256)
                                .saturating_sub(size.saturating_mul(7) / 10),
                            false,
                        )
                        .saturating_sub(INK_MARGIN),
                        px(gx.saturating_add(i64::from(g.advance.raw())), true)
                            .saturating_add(INK_MARGIN),
                        px(gy.saturating_mul(256), true).saturating_add(INK_MARGIN),
                    ),
                    GlyphKind::Blank => Rect::EMPTY,
                };
                ink = ink.union(&r);
                pen = pen.saturating_add(i64::from(g.advance.raw()));
            }
        }
        Ok(ink)
    }

    const fn fonts_of_style(&self, strong: bool) -> &'f [Font<'a>] {
        if strong {
            self.fonts.strong
        } else {
            self.fonts.regular
        }
    }
}

impl Measure for TextStore<'_, '_> {
    /// Taille du texte, plus la place réservée ([`TextStore::set_extra`]).
    fn measure(&mut self, key: u32, max_width: Option<Fixed>, work: &mut Work) -> (Fixed, Fixed) {
        let (ew, eh) = usize::try_from(key)
            .ok()
            .and_then(|k| self.entries.get(k))
            .map_or((Fixed::ZERO, Fixed::ZERO), |e| e.extra);
        let (w, h) = self.measure_text(
            key,
            max_width.map(|m| m.saturating_sub(ew).max(Fixed::ZERO)),
            work,
        );
        (w.saturating_add(ew), h.saturating_add(eh))
    }
}

impl TextStore<'_, '_> {
    fn measure_text(
        &mut self,
        key: u32,
        max_width: Option<Fixed>,
        work: &mut Work,
    ) -> (Fixed, Fixed) {
        let Some(e) = usize::try_from(key).ok().and_then(|k| self.entries.get(k)) else {
            return (Fixed::ZERO, Fixed::ZERO);
        };
        if !e.live {
            return (Fixed::ZERO, Fixed::ZERO);
        }
        let id = TextId {
            index: key,
            generation: e.generation,
        };
        let lines = e.lines;
        // Taille sans limite gardée par révision : une largeur offerte au
        // moins égale ne coupe rien.
        if let Some((rev, w, h)) = e.natural
            && rev == e.rev
            && max_width.is_none_or(|m| m >= w)
        {
            return (w, h);
        }
        let natural = e.natural.is_none_or(|(rev, ..)| rev != e.rev);
        let width = if natural { None } else { max_width };
        let size = match self.paragraph(id, width, lines, work) {
            Some(Ok(p)) => (p.width(), p.height()),
            Some(Err(_)) | None => return (Fixed::ZERO, Fixed::ZERO),
        };
        if natural {
            if let Some(e) = usize::try_from(key)
                .ok()
                .and_then(|k| self.entries.get_mut(k))
            {
                e.natural = Some((e.rev, size.0, size.1));
            }
            if max_width.is_none_or(|m| m >= size.0) {
                return size;
            }
            return match self.paragraph(id, max_width, lines, work) {
                Some(Ok(p)) => (p.width(), p.height()),
                Some(Err(_)) | None => (Fixed::ZERO, Fixed::ZERO),
            };
        }
        size
    }
}
