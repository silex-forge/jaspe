//! Atlas des icônes IconPark de Jaspe.
//!
//! Le script de construction lit les SVG IconPark de
//! `assets/icons/iconpark/` (intacts, licence Apache-2.0, voir le `NOTICE`
//! de ce dossier) par `jaspe-svg-subset` et les encode par
//! `jaspe_icons::encode` : aucun SVG n'est lu à l'exécution. L'atlas se
//! charge par `jaspe_icons::Atlas::parse(ATLAS)` et une icône se trouve par
//! son nom de fichier IconPark sans extension (`"home"`, `"folder-open"`).
//!
//! Les icônes que le sous-ensemble SVG refuse encore sont listées dans
//! [`UNSUPPORTED`], avec la raison ; elles ne sont pas dans l'atlas.
//!
//! L'atlas, dérivé des dessins d'IconPark, suit leur licence (Apache-2.0).
#![no_std]
#![forbid(unsafe_code)]

include!(concat!(env!("OUT_DIR"), "/iconpark.rs"));

/// Atlas binaire des icônes de [`NAMES`] (format de `jaspe-icons`).
pub static ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/iconpark.atlas"));
