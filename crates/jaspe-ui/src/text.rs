//! Textes des widgets : gardés par identifiant, mesurés pour la mise en
//! page ([`jaspe_layout::Measure`]) et mis en forme une fois par
//! (révision, largeur, lignes, sens) : redessiner un widget dont le texte
//! n'a pas changé ne refait aucune mise en forme.

use alloc::vec::Vec;

use jaspe_geom::Fixed;
use jaspe_layout::{Dir, Measure};
use jaspe_text::{Exhausted, Font, Layout, Paragraph, Work, bidi::Direction};
use jaspe_theme::font::Type;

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
}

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
    shaped: Option<Shaped>,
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
    live: usize,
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
            live: 0,
        }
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
            shaped: None,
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
            e.shaped = None;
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

    /// Paragraphe gardé pour exactement cette clé (sans mise en forme).
    #[must_use]
    pub fn cached(&self, id: TextId, width: Option<Fixed>, lines: u8) -> Option<&Paragraph> {
        let e = self.at(id)?;
        let dir = self.dir;
        e.shaped
            .as_ref()
            .filter(|s| s.rev == e.rev && s.width == width && s.lines == lines && s.dir == dir)
            .map(|s| &s.para)
    }

    /// Paragraphe du texte dans `width` sur au plus `lines` lignes (0 :
    /// sans limite), mis en forme seulement si la clé a changé.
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
        let (fonts, _) = self.fonts_of(id);
        let index = usize::try_from(id.index).ok()?;
        let e = self.at(id)?;
        let fresh = e.shaped.as_ref().is_some_and(|s| {
            s.rev == e.rev && s.width == width && s.lines == lines && s.dir == dir
        });
        if !fresh {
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
            let para = match Paragraph::with_work(fonts, &e.text, &style, &layout, work) {
                Ok(p) => p,
                Err(x) => return Some(Err(x)),
            };
            let rev = e.rev;
            self.shaped = self.shaped.saturating_add(1);
            let e = self.entries.get_mut(index)?;
            e.shaped = Some(Shaped {
                rev,
                width,
                lines,
                dir,
                para,
            });
        }
        let e = self.entries.get(index)?;
        e.shaped.as_ref().map(|s| Ok(&s.para))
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
