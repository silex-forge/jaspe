//! Feuilles de texte multi-ligne mesurées par `jaspe-text`.
//!
//! [`TextMeasure`] garde des textes (octets UTF-8, style, contraintes de
//! paragraphe) sous des clés ; la mise en page les mesure par
//! [`Paragraph::with_work`], dans le budget du calcul : largeur
//! intrinsèque sans limite (une ligne par paragraphe dur), hauteur à la
//! largeur offerte (retour à la ligne automatique). Un texte qui change se
//! signale au nœud par [`crate::Tree::mark_dirty`].
//!
//! La taille intrinsèque d'un texte est gardée jusqu'à ce qu'il change :
//! offrir au moins cette largeur ne coupe aucune ligne, et la hauteur est
//! alors connue sans nouvelle mise en forme (le cas des étiquettes et des
//! boutons).

use alloc::vec::Vec;

use jaspe_text::{Font, Layout, Paragraph, Style};

use crate::{Fixed, Measure, Work};

/// Texte gardé sous une clé.
#[derive(Clone, Debug)]
struct Entry {
    text: Vec<u8>,
    style: Style,
    layout: Layout,
    /// Taille sans limite de largeur (largeur, hauteur), une fois mesurée.
    natural: Option<(Fixed, Fixed)>,
}

/// Textes mesurés avec une pile de polices.
#[derive(Clone, Debug)]
pub struct TextMeasure<'f, 'a> {
    fonts: &'f [Font<'a>],
    texts: Vec<Entry>,
}

/// Mesures d'un texte par calcul (largeur intrinsèque, puis hauteur).
const MEASURES_PER_TEXT: u64 = 2;

impl<'f, 'a> TextMeasure<'f, 'a> {
    /// Aucun texte, avec la pile `fonts` (première police d'abord).
    #[must_use]
    pub const fn new(fonts: &'f [Font<'a>]) -> Self {
        Self {
            fonts,
            texts: Vec::new(),
        }
    }

    /// Garde `text` (UTF-8 ; séquences invalides → U+FFFD) mis en forme
    /// par `style` et mis en page par `layout` (sa largeur maximale est
    /// remplacée par celle qu'offre la mise en page) ; rend sa clé, à
    /// donner à [`crate::Content::Measured`]. `None` au-delà de 2³² textes.
    pub fn push(&mut self, text: &[u8], style: Style, layout: Layout) -> Option<u32> {
        let key = u32::try_from(self.texts.len()).ok()?;
        self.texts.push(Entry {
            text: text.to_vec(),
            style,
            layout,
            natural: None,
        });
        Some(key)
    }

    /// Remplace le texte de `key` ; `false` si la clé est inconnue. Le
    /// nœud qui l'affiche doit être sali ([`crate::Tree::mark_dirty`]).
    pub fn set_text(&mut self, key: u32, text: &[u8]) -> bool {
        match usize::try_from(key)
            .ok()
            .and_then(|k| self.texts.get_mut(k))
        {
            Some(e) => {
                e.text.clear();
                e.text.extend_from_slice(text);
                e.natural = None;
                true
            }
            None => false,
        }
    }

    /// Texte de `key`.
    #[must_use]
    pub fn text(&self, key: u32) -> Option<&[u8]> {
        usize::try_from(key)
            .ok()
            .and_then(|k| self.texts.get(k))
            .map(|e| e.text.as_slice())
    }

    /// Budget de la mesure de tous les textes dans un calcul complet :
    /// deux mesures par texte, chacune [`Work::for_text`] de sa longueur.
    /// À ajouter à [`crate::Tree::default_work`].
    #[must_use]
    pub fn work(&self) -> u64 {
        self.texts.iter().fold(0u64, |a, e| {
            a.saturating_add(
                Work::for_text(e.text.len())
                    .limit()
                    .saturating_mul(MEASURES_PER_TEXT),
            )
        })
    }

    /// Paragraphe de `key` dans la largeur `max_width` (pour le dessin).
    ///
    /// # Errors
    /// [`jaspe_text::Exhausted`] si le budget `work` est dépassé.
    pub fn paragraph(
        &self,
        key: u32,
        max_width: Option<Fixed>,
        work: &mut Work,
    ) -> Option<Result<Paragraph, jaspe_text::Exhausted>> {
        let e = usize::try_from(key).ok().and_then(|k| self.texts.get(k))?;
        let layout = Layout {
            max_width,
            ..e.layout
        };
        Some(Paragraph::with_work(
            self.fonts, &e.text, &e.style, &layout, work,
        ))
    }
}

impl Measure for TextMeasure<'_, '_> {
    fn measure(&mut self, key: u32, max_width: Option<Fixed>, work: &mut Work) -> (Fixed, Fixed) {
        let k = usize::try_from(key).ok();
        let natural = k.and_then(|k| self.texts.get(k)).and_then(|e| e.natural);
        // Au moins la largeur intrinsèque : aucune ligne n'est coupée, la
        // taille est celle du texte sans limite.
        if let Some((w, h)) = natural
            && max_width.is_none_or(|m| m >= w)
        {
            return (w, h);
        }
        let size = match self.paragraph(key, max_width, work) {
            Some(Ok(p)) => (p.width(), p.height()),
            Some(Err(_)) | None => return (Fixed::ZERO, Fixed::ZERO),
        };
        if max_width.is_none()
            && let Some(e) = k.and_then(|k| self.texts.get_mut(k))
        {
            e.natural = Some(size);
        }
        size
    }
}
