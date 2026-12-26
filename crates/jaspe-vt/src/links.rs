//! Table des hyperliens OSC 8 d'un terminal : chaque cellule porte un
//! `LinkId`, la table donne l'URI et le paramètre `id`.

use alloc::string::String;
use alloc::string::ToString;
use alloc::vec;
use alloc::vec::Vec;

use core::num::NonZeroU16;

/// Identifiant d'un lien dans la table ; `NonZeroU16` pour que
/// `Option<LinkId>` tienne dans deux octets de la cellule.
pub type LinkId = NonZeroU16;

/// Un hyperlien tel que déclaré par `OSC 8 ; id=… ; URI`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// Adresse du lien.
    pub uri: String,
    /// Paramètre `id=` de la séquence, qui distingue deux liens de même URI.
    pub id_param: Option<String>,
}

/// Liens d'un terminal, dédupliqués par `(uri, id)`, bornés en nombre
/// ([`LinkTable::MAX_LINKS`]) et en octets ([`LinkTable::MAX_BYTES`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkTable {
    links: Vec<Link>,
    /// Les identifiants, dans l'ordre de `(uri, id)` : chaque texte n'est
    /// gardé qu'une fois.
    order: Vec<LinkId>,
    /// Somme des [`cost`] gardés.
    bytes: usize,
}

/// Une adresse est du contenu montré : effacée quand la table part.
impl Drop for LinkTable {
    fn drop(&mut self) {
        self.links.drain(..).for_each(wipe_link);
    }
}

fn wipe_link(link: Link) {
    jaspe_wipe::wipe(&mut link.uri.into_bytes());
    if let Some(id) = link.id_param {
        jaspe_wipe::wipe(&mut id.into_bytes());
    }
}

const ENTRY: usize = 3 * (size_of::<Link>() + size_of::<LinkId>());

/// Octets qu'un lien demande au tas, au plus : ses textes, et sa place dans
/// les deux tables, comptée trois fois (une table qui double tient un instant
/// l'ancienne et la nouvelle).
fn cost(uri: &str, id_param: Option<&str>) -> usize {
    let id = id_param.map_or(0, str::len);
    ENTRY.saturating_add(uri.len()).saturating_add(id)
}

impl LinkTable {
    /// Capacité de `LinkId` : au-delà, `insert` refuse les liens nouveaux.
    pub const MAX_LINKS: usize = u16::MAX as usize;

    /// Octets que la table demande au tas, au plus : environ 9 000 adresses
    /// de 80 octets, 900 des plus longues.
    pub const MAX_BYTES: usize = 2 << 20;

    /// Les liens que [`LinkTable::MAX_BYTES`] laisse tenir, au plus.
    pub(crate) const MOST: usize = Self::MAX_BYTES / ENTRY;

    /// La place de `(uri, id_param)` dans `order`, ou celle où l'insérer.
    fn position(&self, uri: &str, id_param: Option<&str>) -> Result<usize, usize> {
        self.order.binary_search_by(|&id| {
            self.get(id).map_or(core::cmp::Ordering::Less, |l| {
                (l.uri.as_str(), l.id_param.as_deref()).cmp(&(uri, id_param))
            })
        })
    }

    /// L'identifiant d'un lien déjà connu, sans rien modifier.
    pub fn find(&self, uri: &str, id_param: Option<&str>) -> Option<LinkId> {
        let at = self.position(uri, id_param).ok()?;
        self.order.get(at).copied()
    }

    /// Déclare un lien (ou retrouve le même) ; `None` si la table est
    /// pleine, en nombre ou en octets.
    pub fn insert(&mut self, uri: &str, id_param: Option<&str>) -> Option<LinkId> {
        let at = match self.position(uri, id_param) {
            Ok(at) => return self.order.get(at).copied(),
            Err(at) => at,
        };
        let bytes = self.bytes.saturating_add(cost(uri, id_param));
        if self.links.len() >= Self::MAX_LINKS || bytes > Self::MAX_BYTES {
            return None;
        }
        let id = LinkId::new(u16::try_from(self.links.len() + 1).ok()?)?;
        self.links.push(Link {
            uri: uri.to_string(),
            id_param: id_param.map(str::to_string),
        });
        self.order.insert(at, id);
        self.bytes = bytes;
        Some(id)
    }

    /// Octets comptés, bornés par [`LinkTable::MAX_BYTES`].
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Le lien `id`.
    pub fn get(&self, id: LinkId) -> Option<&Link> {
        self.links.get(usize::from(id.get()) - 1)
    }

    /// Adresse du lien `id`.
    pub fn uri(&self, id: LinkId) -> Option<&str> {
        self.get(id).map(|l| l.uri.as_str())
    }

    /// Nombre de liens.
    pub fn len(&self) -> usize {
        self.links.len()
    }

    /// Aucun lien ?
    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }

    /// Réduit la table, sur place, aux liens `used`, renumérotés ; rend la
    /// correspondance ancien identifiant (indexée par `id.get()`, entrée 0
    /// inutilisée) → nouvel identifiant.
    pub fn retain_remapped(&mut self, used: impl Fn(LinkId) -> bool) -> Vec<Option<LinkId>> {
        let mut map = vec![None; self.links.len() + 1];
        let mut kept: u16 = 0;
        for (old, new) in map.iter_mut().enumerate().skip(1) {
            let Some(id) = u16::try_from(old).ok().and_then(LinkId::new) else {
                break;
            };
            if used(id) {
                self.links.swap(usize::from(kept), old - 1);
                kept += 1;
                *new = LinkId::new(kept);
            }
        }
        self.links.drain(usize::from(kept)..).for_each(wipe_link);
        self.order
            .retain_mut(|id| match map[usize::from(id.get())] {
                Some(new) => {
                    *id = new;
                    true
                }
                None => false,
            });
        // La place rendue n'est plus comptée : elle est rendue vraiment.
        self.links.shrink_to_fit();
        self.order.shrink_to_fit();
        let costs = self
            .links
            .iter()
            .map(|l| cost(&l.uri, l.id_param.as_deref()));
        self.bytes = costs.sum();
        map
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_uri_and_id_share_one_link() {
        let mut t = LinkTable::default();
        let a = t.insert("https://a.example", None).unwrap();
        let b = t.insert("https://a.example", None).unwrap();
        let c = t.insert("https://a.example", Some("x")).unwrap();
        let d = t.insert("https://b.example", None).unwrap();
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_ne!(a, d);
        assert_eq!(t.uri(c), Some("https://a.example"));
        assert_eq!(t.get(c).unwrap().id_param.as_deref(), Some("x"));
        assert_eq!(t.len(), 3);
    }

    #[test]
    #[cfg_attr(
        miri,
        ignore = "table des liens remplie jusqu'à ses 2 Mio : trop long sous Miri ; sur l'hôte ; sous Miri, retain_remapped_keeps_only_used_links_and_renumbers parcourt la table"
    )]
    fn the_table_is_bounded_in_bytes() {
        for size in [1, 80, 2000] {
            let mut t = LinkTable::default();
            let mut n = 0;
            while t.insert(&format!("{n:0size$}"), Some("id")).is_some() {
                n += 1;
            }
            assert_eq!(t.len(), n);
            assert!(t.bytes() <= LinkTable::MAX_BYTES);
            assert!(
                t.bytes() + size + 200 > LinkTable::MAX_BYTES,
                "pleine : {} o",
                t.bytes()
            );
            let known = format!("{:0size$}", 0);
            assert!(t.insert(&known, Some("id")).is_some(), "un lien connu");
            // Tout reste trouvable, à son numéro.
            for i in 0..n {
                let id = t.find(&format!("{i:0size$}"), Some("id")).unwrap();
                assert_eq!(usize::from(id.get()), i + 1);
            }
        }
    }

    /// Un seul lien ne passe pas la borne : refusé, rien n'est gardé.
    #[test]
    fn a_link_larger_than_the_table_is_refused() {
        let mut t = LinkTable::default();
        assert_eq!(t.insert(&"u".repeat(LinkTable::MAX_BYTES), None), None);
        assert!(t.is_empty() && t.bytes() == 0);
    }

    #[test]
    fn retain_remapped_keeps_only_used_links_and_renumbers() {
        let mut t = LinkTable::default();
        let a = t.insert("a", None).unwrap();
        let b = t.insert("b", None).unwrap();
        let c = t.insert("c", None).unwrap();
        let map = t.retain_remapped(|id| id == b || id == c);
        let mut kept = t;
        assert_eq!(kept.len(), 2);
        assert_eq!(map[a.get() as usize], None);
        assert_eq!(kept.uri(map[b.get() as usize].unwrap()), Some("b"));
        assert_eq!(kept.uri(map[c.get() as usize].unwrap()), Some("c"));
        assert_eq!(
            kept.insert("b", None),
            map[b.get() as usize],
            "la déduplication survit"
        );
    }
}
