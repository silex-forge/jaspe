//! Textes des widgets : gardés par identifiant, mesurés pour la mise en
//! page ([`jaspe_layout::Measure`]) et mis en forme une fois par
//! (révision, largeur, lignes, sens) : redessiner un widget dont le texte
//! n'a pas changé ne refait aucune mise en forme. La mise en forme que le
//! rendu dessine est gardée à part de celle que la mise en page mesure :
//! l'une ne remplace jamais l'autre.

use alloc::vec::Vec;

use jaspe_geom::{Exhausted, Fixed, Point, Rect, Work};
use jaspe_layout::{Dir, Measure};
use jaspe_raster::{Canvas, Color};
use jaspe_theme::font::Type;

pub use crate::source::Fonts;
use crate::source::{GlyphCache, Paragraph, Shaper};

pub use jaspe_display::TextId;

use crate::WidgetId;
use crate::display::{DisplayList, Item};

/// Octets au plus par texte : au-delà, le texte est tronqué à la dernière
/// frontière de caractère.
pub const MAX_TEXT_BYTES: usize = 64 * 1024;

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

    pub(crate) const fn strong(&self) -> bool {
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

/// Une mise en forme lâchée est effacée : elle porte l'ordre des glyphes du
/// texte, donc d'un secret montré. Aucun chemin (remplacement pendant la
/// frappe, retrait, chute du magasin) ne peut l'oublier.
impl Drop for Shaped {
    fn drop(&mut self) {
        self.para.scrub();
    }
}

impl Shaped {
    fn is(&self, rev: u32, width: Option<Fixed>, lines: u8, dir: Dir) -> bool {
        self.rev == rev && self.width == width && self.lines == lines && self.dir == dir
    }
}

/// Englobants de glyphes gardés au plus : au-delà, le cache est vidé
/// (mémoire bornée, recalcul au besoin).
pub const MAX_INK_GLYPHS: usize = 4096;

/// Un texte et ses trois mises en forme. Un texte appartient à un seul
/// widget (`owner`, le premier qui le dessine) : il n'a qu'une mise en
/// forme dessinée, que deux widgets se disputeraient. Celle de la mise en page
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
    owner: Option<WidgetId>,
    /// Place réservée ([`TextStore::reserve`]) : un texte plus long est
    /// refusé plutôt que de laisser le vecteur se réallouer en silence.
    fixed: Option<usize>,
    /// Plus grande longueur atteinte depuis la dernière allocation du texte :
    /// ce qui a été écrit dans son tampon (et que `residue` relit). Suivi
    /// réservé aux essais : le binaire de démarrage ne le porte pas.
    #[cfg(any(test, feature = "witness"))]
    high: usize,
    /// Capacité vue au dernier changement (essais seulement).
    #[cfg(any(test, feature = "witness"))]
    cap: usize,
}

/// Le texte d'une entrée est mis à zéro quand elle tombe (retrait, magasin
/// détruit, case réutilisée) : un secret montré n'en reste pas dans le tas.
impl Drop for Entry {
    fn drop(&mut self) {
        jaspe_wipe::wipe(&mut self.text);
    }
}

impl Entry {
    /// Le texte a changé : révision suivante. Quand le compteur boucle,
    /// plus aucune mise en forme n'est gardée (une vieille révision ne
    /// passe jamais pour la nouvelle).
    fn bump(&mut self) {
        #[cfg(any(test, feature = "witness"))]
        if self.cap == self.text.capacity() {
            self.high = self.high.max(self.text.len());
        } else {
            self.cap = self.text.capacity();
            self.high = self.text.len();
        }
        self.rev = self.rev.wrapping_add(1);
        self.natural = None;
        if self.rev == 0 {
            self.layout = None;
            self.pending = None;
            self.drawn = None;
        }
    }

    /// Mise en forme gardée pour exactement cette clé, quelle que soit sa
    /// place.
    fn find(&self, width: Option<Fixed>, lines: u8, dir: Dir) -> Option<&Shaped> {
        [&self.drawn, &self.pending, &self.layout]
            .into_iter()
            .flatten()
            .find(|s| s.is(self.rev, width, lines, dir))
    }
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
    live: usize,
    /// Mise en forme, encre et dessin de la source (moteur ou atlas) et
    /// leurs caches.
    shaper: Shaper,
    /// Octets mis en forme au plus par texte ([`TextStore::cap`]).
    cap: usize,
    /// Dessins refusés depuis la dernière lecture (texte d'un autre widget).
    refused: u32,
}

/// Coupe `text` à `max` octets sur une frontière de caractère UTF-8.
fn clamp_to(text: &[u8], max: usize) -> &[u8] {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while end > 0 && text.get(end).is_some_and(|b| b & 0xC0 == 0x80) {
        end = end.saturating_sub(1);
    }
    text.get(..end).unwrap_or_default()
}

/// Coupe `text` à [`MAX_TEXT_BYTES`] sur une frontière de caractère UTF-8.
fn clamp_len(text: &[u8]) -> &[u8] {
    clamp_to(text, MAX_TEXT_BYTES)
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
            live: 0,
            shaper: Shaper::new(),
            cap: MAX_TEXT_BYTES,
            refused: 0,
        }
    }

    /// Somme des octets des textes vivants : ce que [`Ui::default_work`]
    /// compte pour le texte.
    ///
    /// [`Ui::default_work`]: crate::Ui::default_work
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.entries.iter().filter(|e| e.live).fold(0u64, |a, e| {
            a.saturating_add(u64::try_from(e.text.len()).unwrap_or(u64::MAX))
        })
    }

    /// Octets mis en forme au plus par texte : [`MAX_TEXT_BYTES`] en temps
    /// normal ; moins quand des images se sont épuisées (dégradation de
    /// [`Ui::frame`]). Un texte plus long est mis en forme et dessiné
    /// tronqué à cette borne, sur une frontière de caractère ; son contenu
    /// ([`TextStore::get`]) n'est pas touché.
    ///
    /// [`Ui::frame`]: crate::Ui::frame
    #[must_use]
    pub const fn cap(&self) -> usize {
        self.cap
    }

    /// Textes vivants plus longs que [`TextStore::cap`] : ceux qui sont
    /// mis en forme tronqués (0 en temps normal).
    #[must_use]
    pub fn truncated(&self) -> usize {
        if self.cap >= MAX_TEXT_BYTES {
            return 0;
        }
        self.entries
            .iter()
            .filter(|e| e.live && e.text.len() > self.cap)
            .count()
    }

    /// Change la borne ; `true` si la mise en forme d'un texte au moins en
    /// dépend (sa révision change : mise en page et dessin à refaire).
    pub(crate) fn set_cap(&mut self, cap: usize) -> bool {
        let cap = cap.min(MAX_TEXT_BYTES);
        if cap == self.cap {
            return false;
        }
        let low = cap.min(self.cap);
        self.cap = cap;
        let mut changed = false;
        for e in &mut self.entries {
            if e.live && e.text.len() > low {
                e.bump();
                changed = true;
            }
        }
        changed
    }

    /// Contours de glyphes lus pour mesurer l'encre depuis la création
    /// (compteur : un glyphe déjà vu n'en coûte aucun).
    #[must_use]
    pub const fn ink_outlines(&self) -> u64 {
        self.shaper.ink_outlines()
    }

    /// Recherches dans le cache des englobants de glyphes depuis la
    /// création : une par glyphe distinct de chaque paragraphe dessiné
    /// (les répétitions sont lues dans une mémoire du paragraphe).
    #[must_use]
    pub const fn ink_lookups(&self) -> u64 {
        self.shaper.ink_lookups()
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
        self.shaper.shaping_resets()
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
        let e = self.entries.get(usize::try_from(id.key()).ok()?)?;
        (e.live && e.generation == id.generation()).then_some(e)
    }

    fn at_mut(&mut self, id: TextId) -> Option<&mut Entry> {
        let e = self.entries.get_mut(usize::try_from(id.key()).ok()?)?;
        (e.live && e.generation == id.generation()).then_some(e)
    }

    /// Ajoute un texte ; `lines` borne ses lignes dans la mise en page
    /// (0 : sans limite). `None` au-delà de 2³² textes.
    pub fn add(&mut self, text: &[u8], style: TextStyle, lines: u8) -> Option<TextId> {
        let text = clamp_len(text);
        let entry = |generation| {
            let bytes = text.to_vec();
            Entry {
                generation,
                live: true,
                #[cfg(any(test, feature = "witness"))]
                high: bytes.len(),
                #[cfg(any(test, feature = "witness"))]
                cap: bytes.capacity(),
                text: bytes,
                style,
                lines,
                rev: 0,
                natural: None,
                extra: (Fixed::ZERO, Fixed::ZERO),
                layout: None,
                pending: None,
                drawn: None,
                owner: None,
                fixed: None,
            }
        };
        let id = if let Some(index) = self.free.pop() {
            let e = self.entries.get_mut(usize::try_from(index).ok()?)?;
            let generation = e.generation.wrapping_add(1);
            *e = entry(generation);
            TextId::new(index, generation)
        } else {
            let index = u32::try_from(self.entries.len()).ok()?;
            self.entries.push(entry(0));
            TextId::new(index, 0)
        };
        self.live = self.live.saturating_add(1);
        Some(id)
    }

    /// Rend un texte que `by` déclare, sauf s'il appartient à un autre
    /// widget.
    pub(crate) fn remove_owned(&mut self, id: TextId, by: WidgetId) {
        if self.at(id).is_some_and(|e| e.owner.is_none_or(|o| o == by)) {
            self.remove(id);
        }
    }

    /// Les textes dont le propriétaire n'est plus (`alive` faux) sont à
    /// qui les dessinera.
    pub(crate) fn disown(&mut self, alive: impl Fn(WidgetId) -> bool) {
        for e in &mut self.entries {
            if e.owner.is_some_and(|w| !alive(w)) {
                e.owner = None;
            }
        }
    }

    /// Rend et remet à zéro le nombre de dessins refusés (texte d'un
    /// autre widget).
    pub(crate) fn take_refused(&mut self) -> u32 {
        core::mem::take(&mut self.refused)
    }

    /// Rend un texte ; son identifiant est périmé.
    pub fn remove(&mut self, id: TextId) {
        if let Some(e) = self.at_mut(id) {
            e.live = false;
            jaspe_wipe::wipe(&mut e.text);
            e.text = Vec::new();
            e.layout = None;
            e.pending = None;
            e.drawn = None;
            self.free.push(id.key());
            self.live = self.live.saturating_sub(1);
        }
    }

    /// Efface un texte secret : ses octets sont mis à zéro, ses mises en
    /// forme gardées (mise en page, dessin) sont effacées puis lâchées, et la
    /// révision avance. Le texte reste vivant, vide.
    pub fn scrub(&mut self, id: TextId) {
        let Some(e) = self.at_mut(id) else {
            return;
        };
        jaspe_wipe::wipe(&mut e.text);
        // Lâchées, les mises en forme s'effacent d'elles-mêmes (`Drop`).
        e.layout = None;
        e.pending = None;
        e.drawn = None;
        e.bump();
    }

    /// Réserve la place de `bytes` octets pour ce texte, d'un coup : un texte
    /// secret qui grandit sans jamais se réallouer ne laisse aucune copie du
    /// préfixe dans le tas libéré.
    pub fn reserve(&mut self, id: TextId, bytes: usize) {
        if let Some(e) = self.at_mut(id) {
            e.text.reserve_exact(bytes.saturating_sub(e.text.len()));
            e.fixed = Some(bytes.max(e.text.len()));
        }
    }

    /// Mises en forme (mise en page, dessin) gardées pour ce texte : zéro
    /// après [`TextStore::scrub`].
    #[must_use]
    pub fn kept_shapes(&self, id: TextId) -> usize {
        self.at(id).map_or(0, |e| {
            [&e.layout, &e.pending, &e.drawn]
                .into_iter()
                .filter(|s| s.is_some())
                .count()
        })
    }

    /// Remplace le texte (s'il change) ; `true` s'il a changé. Un texte
    /// réservé ([`TextStore::reserve`]) plus long que sa réserve est
    /// refusé (`false`, l'ancien texte reste) : il ne se réalloue jamais.
    pub fn set(&mut self, id: TextId, text: &[u8]) -> bool {
        let text = clamp_len(text);
        let Some(e) = self.at_mut(id) else {
            return false;
        };
        if e.text == text || e.fixed.is_some_and(|room| text.len() > room) {
            return false;
        }
        // L'ancien texte est mis à zéro avant d'être remplacé : ni sa fin
        // (si le nouveau est plus court), ni l'ancien bloc (si le texte se
        // réalloue) ne gardent de copie. Vrai pour tous les textes, pas
        // seulement les secrets : un nom de fichier est un contenu du volume.
        jaspe_wipe::wipe(&mut e.text);
        e.text.extend_from_slice(text);
        e.bump();
        true
    }

    /// Combien de textes du magasin portent encore `needle`, dans leur
    /// contenu ou dans ce que leur tampon a gardé derrière (zone mise à zéro
    /// par un effacement). Pour les essais : `0` prouve qu'aucune copie ne
    /// reste dans la réserve du magasin.
    #[cfg(any(test, feature = "witness"))]
    #[must_use]
    pub fn residue(&self, needle: &[u8]) -> usize {
        self.entries
            .iter()
            .filter(|e| {
                !needle.is_empty()
                    && (e.text.windows(needle.len()).any(|w| w == needle)
                        || jaspe_wipe::stale_contains(&e.text, e.high, needle))
            })
            .count()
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
            e.bump();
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

    /// Dessine `para`, mise en forme du texte `id`, coin haut gauche en
    /// `origin` (glyphes par `glyphs`, le cache du fil).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &self,
        id: TextId,
        para: &Paragraph,
        glyphs: &mut GlyphCache,
        canvas: &mut Canvas<'_>,
        origin: Point,
        color: Color,
        soft: Color,
    ) {
        if let Some(e) = self.at(id) {
            Shaper::draw(
                &self.fonts,
                para,
                e.style,
                glyphs,
                canvas,
                origin,
                color,
                soft,
            );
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
        let size = self.measure_text(id.key(), None, work);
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
        let cap = self.cap;
        let e = self.entries.get(index)?;
        // La mise en forme ne dépend pas de la largeur : une mise en forme
        // gardée du même texte est remise en page plutôt que refaite.
        let reuse = [&e.drawn, &e.pending, &e.layout]
            .into_iter()
            .flatten()
            .filter(|s| s.rev == e.rev)
            .map(|s| &s.para);
        let built = self
            .shaper
            .shape(
                &self.fonts,
                clamp_to(&e.text, cap),
                e.style,
                width,
                lines,
                dir,
                reuse,
                work,
            )
            .map(|(p, rewrapped)| {
                if rewrapped {
                    self.rewrapped = self.rewrapped.saturating_add(1);
                }
                p
            });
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
        let index = usize::try_from(id.key()).ok()?;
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
    ///
    /// Le texte appartient au premier widget qui le dessine : `None` pour
    /// un autre (`by`), et le refus est compté. Dans un même dessin, la
    /// dernière clé demandée est la seule gardée.
    pub(crate) fn paint_paragraph(
        &mut self,
        by: WidgetId,
        id: TextId,
        width: Option<Fixed>,
        lines: u8,
        work: &mut Work,
    ) -> Option<Result<(&Paragraph, Rect), Exhausted>> {
        let dir = self.dir;
        let index = usize::try_from(id.key()).ok()?;
        let e = self.at_mut(id)?;
        if *e.owner.get_or_insert(by) != by {
            self.refused = self.refused.saturating_add(1);
            return None;
        }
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
        } else if in_drawn {
            // Une autre clé demandée plus tôt dans ce dessin ne prendra
            // pas la place de celle-ci à la validation.
            self.entries.get_mut(index)?.pending = None;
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
            match self.shaper.ink(&self.fonts, &shaped.para, style, work) {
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
        let id = TextId::new(key, e.generation);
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

// Polices du moteur : sans police, un paragraphe vide suffit au test.
#[cfg(all(test, feature = "engine"))]
mod tests {
    use super::*;

    /// Remplacer un texte par un plus court, ou par un plus long (réallocation),
    /// ne laisse aucune copie de l'ancien : ni sa fin, ni l'ancien bloc. La
    /// recherche couvre toute la réserve du magasin, pas seulement les
    /// effacements vus.
    #[test]
    fn replacing_a_text_leaves_no_copy_of_the_old_one() {
        let fonts = Fonts {
            regular: &[],
            strong: &[],
        };
        let mut store = TextStore::new(fonts);
        let style = TextStyle::label(jaspe_theme::font::CORPS);
        let id = store
            .add(b"liste-de-courses-secrete.txt", style, 1)
            .unwrap();
        assert_eq!(store.residue(b"courses-secrete"), 1, "le détecteur voit");
        // Plus court : la fin de l'ancien ne reste pas.
        assert!(store.set(id, b"liste"));
        assert_eq!(store.residue(b"courses-secrete"), 0, "fin effacée");
        assert_eq!(store.residue(b"secrete.txt"), 0);
        // Plus long (réallocation) : l'ancien texte est mis à zéro AVANT que
        // le bloc soit libéré (`residue` ne voit pas un bloc libéré : c'est le
        // témoin de l'effacement qui le prouve ; sans effacement, il compte 0).
        let long = [b'x'; 300];
        jaspe_wipe::witness::reset();
        assert!(store.set(id, &long));
        assert_eq!(
            jaspe_wipe::witness::count(b"liste"),
            1,
            "ancien texte mis à zéro avant la réallocation"
        );
        assert!(store.set(id, b"visible"));
        assert_eq!(store.residue(b"visible"), 1, "le détecteur voit encore");
        assert_eq!(store.residue(&long[..20]), 0);
    }

    /// Un texte réservé ne grandit pas au-delà de sa réserve : `set` refuse
    /// plutôt que de laisser le vecteur se réallouer (copie dans le tas).
    #[test]
    fn a_reserved_text_refuses_what_exceeds_its_room() {
        let fonts = Fonts {
            regular: &[],
            strong: &[],
        };
        let mut store = TextStore::new(fonts);
        let id = store
            .add(b"", TextStyle::label(jaspe_theme::font::CORPS), 1)
            .unwrap();
        store.reserve(id, 8);
        let at = store.get(id).unwrap().as_ptr();
        assert!(store.set(id, b"12345678"));
        assert!(!store.set(id, b"123456789"), "un octet de trop : refusé");
        assert_eq!(store.get(id).unwrap(), b"12345678", "l'ancien texte reste");
        assert_eq!(store.get(id).unwrap().as_ptr(), at, "jamais déplacé");
        assert!(store.set(id, b"abc"));
    }

    /// S3 : quand la révision boucle (2³² modifications), une mise en
    /// forme gardée d'une vieille révision ne passe pas pour la nouvelle.
    #[test]
    fn a_wrapped_revision_keeps_no_old_shaping() {
        let fonts = Fonts {
            regular: &[],
            strong: &[],
        };
        let mut store = TextStore::new(fonts);
        let style = TextStyle::label(jaspe_theme::font::CORPS);
        let id = store.add(b"ancien", style, 0).unwrap();
        let mut work = Work::new(1 << 20);
        // Une mise en forme gardée à la révision 0.
        assert!(store.paragraph(id, None, 0, &mut work).unwrap().is_ok());
        assert!(store.cached(id, None, 0).is_some());
        // 2³² − 1 modifications plus tard, sans nouvelle mise en forme.
        store.entries[0].rev = u32::MAX;
        assert!(store.cached(id, None, 0).is_none());
        assert!(
            store.entries[0].layout.is_some(),
            "avant la boucle, elle reste"
        );
        // La suivante ramène la révision à 0.
        assert!(store.set(id, b"nouveau"));
        assert_eq!(store.rev(id), Some(0));
        assert!(
            store.cached(id, None, 0).is_none(),
            "la mise en forme de l'ancienne révision 0 passe pour la nouvelle"
        );
    }
}
