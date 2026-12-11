//! Jeu fermé d'icônes de tête des entrées : tables pré-rendues par
//! `build.rs` (poids par plan à 24 px), teintes ici sans rastériseur ni
//! allocation, accès bornés (`jaspe_icons::draw_planes`).

use jaspe_geom::Point;
use jaspe_icons::{IconId, IconSize, draw_planes};
use jaspe_raster::{Canvas, Color};
use jaspe_theme::AppPalette;

include!(concat!(env!("OUT_DIR"), "/boot_icons.rs"));

/// Plans au plus d'une icône du jeu (taille des tableaux de couleurs).
const MAX_PLANES: usize = 8;

// Vérifié à la compilation : tables de la taille annoncée, plans bornés.
const _: () = {
    let n = (SIDE as usize) * (SIDE as usize);
    assert!(SIDE == 24);
    assert!(LOGO_COLORS.len() <= MAX_PLANES && OTHER_SLOTS.len() <= MAX_PLANES);
    // Logo absent (en cours de redessin) : zéro plan, rien de dessiné.
    assert!(LOGO_PLANES.len() == n * LOGO_COLORS.len());
    assert!(OTHER_PLANES.len() == n * OTHER_SLOTS.len());
    let mut i = 0;
    while i < OTHER_SLOTS.len() {
        assert!(OTHER_SLOTS[i] < 4);
        i += 1;
    }
};

/// Icône de tête d'une entrée du menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BootIcon {
    /// Logo de Silex (`design/logo/silex.svg`, ses propres couleurs ; en
    /// cours de redessin : tant que le fichier n'est pas versé, l'icône ne
    /// dessine rien et sa colonne reste réservée).
    Silex,
    /// Autre système (`computer` d'IconPark, couleurs d'icône de la
    /// palette).
    OtherSystem,
}

impl BootIcon {
    /// Toutes les icônes du jeu.
    pub const ALL: [Self; 2] = [Self::Silex, Self::OtherSystem];

    /// Identifiant de l'icône dans les listes d'affichage.
    #[must_use]
    pub const fn id(self) -> IconId {
        match self {
            Self::Silex => IconId::of("jaspe-boot/silex"),
            Self::OtherSystem => IconId::of("jaspe-boot/other-system"),
        }
    }
}

/// Dessine une icône du jeu (`Ui::set_icon_draw`) : 24 px seulement, toute
/// autre taille ou icône ne pose rien. Forme « trait » : la silhouette
/// dans la couleur du trait.
pub(crate) fn draw(
    canvas: &mut Canvas<'_>,
    icon: IconId,
    size: IconSize,
    origin: Point,
    line: Option<Color>,
    palette: &AppPalette,
) {
    if size.px() != SIDE {
        return;
    }
    let mut colors = [Color::from_argb(0); MAX_PLANES];
    let (planes, count): (&[u8], usize) = if icon == BootIcon::Silex.id() {
        for (c, &rgb) in colors.iter_mut().zip(LOGO_COLORS.iter()) {
            *c = Color::from_argb(0xff00_0000 | rgb);
        }
        (&LOGO_PLANES, LOGO_COLORS.len())
    } else if icon == BootIcon::OtherSystem.id() {
        let slots = [
            palette.icone_encre,
            palette.icone_1,
            palette.icone_2,
            palette.icone_3,
        ];
        for (c, &k) in colors.iter_mut().zip(OTHER_SLOTS.iter()) {
            *c = slots
                .get(k)
                .map_or(Color::from_argb(0), |t| Color::from_argb(t.argb()));
        }
        (&OTHER_PLANES, OTHER_SLOTS.len())
    } else {
        return;
    };
    if let Some(c) = line {
        colors = [c; MAX_PLANES];
    }
    draw_planes(
        canvas,
        origin,
        SIDE,
        planes,
        colors.get(..count).unwrap_or_default(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use jaspe_theme::{Scheme, Theme, app_palette};

    fn paint(icon: IconId, size: IconSize, line: Option<Color>) -> alloc::vec::Vec<u32> {
        let mut px = vec![0xff10_2030u32; 32 * 32];
        if let Ok(mut c) = Canvas::new(&mut px, 32, 32, 32) {
            let p = app_palette(Scheme::Etincelle, Theme::Dark);
            draw(&mut c, icon, size, Point::new(4, 4), line, &p);
        }
        px
    }

    #[test]
    fn only_the_pre_rendered_size_is_drawn() {
        let blank = vec![0xff10_2030u32; 32 * 32];
        let other = BootIcon::OtherSystem.id();
        assert_ne!(paint(other, IconSize::S24, None), blank);
        for size in [IconSize::S16, IconSize::S32, IconSize::S48] {
            assert_eq!(paint(other, size, None), blank, "{size:?}");
        }
        assert_eq!(paint(IconId::of("inconnue"), IconSize::S24, None), blank);
    }

    #[test]
    fn the_line_form_is_one_color() {
        let px = paint(
            BootIcon::OtherSystem.id(),
            IconSize::S24,
            Some(Color::from_argb(0xffff_0000)),
        );
        // Fond 0x102030 mélangé au seul rouge : vert et bleu ne montent jamais.
        assert!(px.contains(&0xffff_0000));
        assert!(
            px.iter()
                .all(|&p| (p >> 8) & 0xff <= 0x20 && p & 0xff <= 0x30)
        );
    }
}
