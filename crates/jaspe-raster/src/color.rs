//! Couleur opaque et mélange par couverture.
//!
//! **Espace du mélange : sRGB encodé, sans linéarisation.** Le seul alpha de
//! Jaspe est la couverture au bord des glyphes et des icônes (charte 13.1) ;
//! toutes les surfaces sont opaques. Mélanger dans l'espace encodé :
//! - garde l'aspect des maquettes de la charte, rendues par Chromium qui
//!   mélange lui aussi les bords dans l'espace encodé ;
//! - garde la même graisse perçue dans les deux thèmes : mesurée sur
//!   l'échelle de la charte (`jaspe-text/tests/gamma.rs`), l'épaisseur
//!   perçue des fûts vaut 1,03 fois la géométrie en clair sur sombre et
//!   0,97 en sombre sur clair, contre 1,19 et 0,80 en mélange linéaire,
//!   qui épaissit le texte clair et amincit le texte sombre (il faudrait
//!   alors un « assombrissement des fûts » selon le thème) ;
//! - coûte deux multiplications par paire de canaux et aucune table, au
//!   lieu de trois lectures de table vers le linéaire (256 × `u16`) et une
//!   de retour (4096 octets) par pixel de bord.
//!
//! Le prix : la luminance s'écarte du mélange physique (jusqu'à 0,22 de Y
//! à mi-couverture). Décision et chiffres : `docs/architecture.md`,
//! « Gamma du texte ». Le mélange est isolé dans [`blend`] : passer au
//! linéaire plus tard ne toucherait que cette fonction (et les images de
//! référence).

/// Couleur opaque `0xAARRGGBB`, `AA = 0xFF`. En mémoire (petit-boutiste)
/// les octets sont B, V, R, A : le format BGRA/BGRX du tampon de trame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(u32);

impl Color {
    /// Couleur `(r, g, b)`.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self(0xff00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32)
    }

    /// Couleur depuis `0xAARRGGBB` ; l'alpha est forcé à `0xFF` (la pierre
    /// est opaque, charte principe 2).
    #[must_use]
    pub const fn from_argb(argb: u32) -> Self {
        Self(argb | 0xff00_0000)
    }

    /// Valeur `0xAARRGGBB` (le mot écrit dans la surface).
    #[must_use]
    pub const fn argb(self) -> u32 {
        self.0
    }

    /// Rouge.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub const fn r(self) -> u8 {
        (self.0 >> 16) as u8
    }

    /// Vert.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub const fn g(self) -> u8 {
        (self.0 >> 8) as u8
    }

    /// Bleu.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub const fn b(self) -> u8 {
        self.0 as u8
    }
}

/// `round(x / 255)` sur deux canaux à la fois (16 bits chacun, `x ≤ 65 025`).
#[inline]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "canaux ≤ 255 : produits ≤ 0xff00ff × 255 + 0xff00ff × 255 < 2³², sommes de deux canaux ≤ 510"
)]
const fn div255_pair(x: u32) -> u32 {
    let t = x + 0x0080_0080;
    ((t + ((t >> 8) & 0x00ff_00ff)) >> 8) & 0x00ff_00ff
}

/// `src` posée sur `dst` avec la couverture `alpha` (0 = rien, 255 =
/// `src`), canal par canal : `round((s·α + d·(255 − α)) / 255)`, exact.
/// Le résultat est opaque.
#[inline]
#[must_use]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "canaux ≤ 255 : produits ≤ 0xff00ff × 255 + 0xff00ff × 255 < 2³², sommes de deux canaux ≤ 510"
)]
pub const fn blend(dst: u32, src: Color, alpha: u8) -> u32 {
    match alpha {
        0 => dst,
        255 => src.0,
        _ => {
            let a = alpha as u32;
            let ia = 255 - a;
            let s = src.0;
            let rb = (s & 0x00ff_00ff) * a + (dst & 0x00ff_00ff) * ia;
            let g = ((s >> 8) & 0xff) * a + ((dst >> 8) & 0xff) * ia;
            0xff00_0000 | div255_pair(rb) | (div255_pair(g) << 8)
        }
    }
}

/// Pose le pixel prémultiplié `src` (`0xAARRGGBB`, canaux déjà multipliés
/// par l'alpha) sur `dst` : `s + round(d·(255 − α) / 255)` par canal,
/// saturé à 255 (une source mal prémultipliée ne s'enroule pas). Le
/// résultat est opaque. Sert aux icônes teintées, dont les quatre couleurs
/// se partagent des bords anticrénelés.
#[inline]
#[must_use]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "canaux ≤ 255 : produits ≤ 0xff00ff × 255 + 0xff00ff × 255 < 2³², sommes de deux canaux ≤ 510"
)]
pub const fn blend_premultiplied(dst: u32, src: u32) -> u32 {
    let ia = 255 - (src >> 24);
    let d = div255_pair((dst & 0x00ff_00ff) * ia) | (div255_pair(((dst >> 8) & 0xff) * ia) << 8);
    let mut out = 0xff00_0000;
    let mut shift = 0;
    while shift < 24 {
        let c = ((src >> shift) & 0xff) + ((d >> shift) & 0xff);
        out |= (if c > 255 { 255 } else { c }) << shift;
        shift += 8;
    }
    out
}
