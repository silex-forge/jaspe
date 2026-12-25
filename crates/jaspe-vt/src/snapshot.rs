//! Copie figée de ce qui doit être dessiné. Le renderer ne touche jamais
//! `Term` directement : il reçoit un `Snapshot` pris sous verrou.

use alloc::string::String;
use alloc::vec::Vec;

use alloc::sync::Arc;

use crate::cursor::{Cursor, CursorShape};
use crate::line::Line;
use crate::links::{LinkId, LinkTable};

/// Ce qui est en vue, figé pour le dessin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// Colonnes.
    pub cols: usize,
    /// Lignes.
    pub rows: usize,
    /// Les `rows` lignes visibles, de haut en bas, historique compris.
    pub lines: Vec<Line>,
    /// Position à l'écran, `None` si invisible ou hors de la zone affichée.
    pub cursor: Option<Cursor>,
    /// Forme du curseur.
    pub cursor_shape: CursorShape,
    /// Lignes d'historique au-dessus de la vue.
    pub display_offset: usize,
    /// Lignes dans l'historique.
    pub scrollback_len: usize,
    /// Titre.
    pub title: String,
    /// Table des hyperliens, partagée avec le terminal sans copie.
    pub links: Arc<LinkTable>,
}

/// Le titre d'un programme peut nommer un fichier : effacé, comme les lignes.
impl Drop for Snapshot {
    fn drop(&mut self) {
        jaspe_wipe::wipe(&mut core::mem::take(&mut self.title).into_bytes());
    }
}

impl Snapshot {
    /// Adresse du lien `id`.
    pub fn link_uri(&self, id: LinkId) -> Option<&str> {
        self.links.uri(id)
    }
}
