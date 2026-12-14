# Jaspe dans le chargeur Galet : profil de démarrage, interface, pixels, clavier

> **Statut : tenu (0.35.0).** Exigence de l'utilisateur : « il faut que Galet utilise l'UI de Jaspe ». Décision du contrôleur (2026-12-11) : **Galet reçoit la vraie boîte à outils** — mise en page, cœur d'interface, liste et étiquettes — **alimentée par des glyphes pré-rendus, sans moteur de polices** (le lecteur de polices est la plus grosse surface d'attaque et le plus gros poids ; un chargeur n'analyse rien d'hostile) ; le plafond du chargeur passe de 256 à **320 Kio**, avec l'objectif de rester le plus bas possible. Le point de vue du système est dans `drafts/exigences-2026-12-11/03-galet-sur-jaspe.md` de l'arbre de Silex (exigences J-G1 à J-G8, § 8). **Rien n'est écrit dans le dépôt de Galet** : le § 7 liste ce que son écrivain doit faire.

## 1. Ce que Galet impose

Application UEFI `no_std` : pas de système de fichiers fiable (tout est embarqué), pas de fils, anneau 0 avant le noyau, dessin dans le tampon d'image du GOP ou par `Blt`, clavier par `EFI_SIMPLE_TEXT_INPUT_PROTOCOL`. **Budget : 320 Kio pour le binaire entier** (327 680 o) ; Galet seul en pèse 86 016 : **241 664 o** restent pour Jaspe.

## 2. Poids

Harnais : `mesures/galet/` (son propre espace de travail, jamais embarqué), un binaire UEFI qui dessine un menu de démarrage avec le sous-ensemble de chaque variante, compilé pour `x86_64-unknown-uefi` avec `opt-level = "z"`, LTO, une unité de code, `panic = "abort"`, symboles retirés. `mesures/galet/mesurer.sh` refait tout ; `check.sh` l'appelle, donc l'intégration continue aussi (J-G7). Le harnais contient les deux seuls blocs `unsafe` de cette mesure — un allocateur global à pointeur dans une arène (comme l'arène que Galet prendra par `AllocatePages`) et le point d'entrée — ; le code de Jaspe qu'il appelle reste sans `unsafe`. Mesuré le 2026-12-11, Rust 1.96.0, profil d'énergie « performance ».

| Variante | Contenu | Binaire UEFI | dont données de texte | Avec Galet (86 016 o) | Sous 320 Kio ? |
|---|---|---:|---:|---:|---|
| **boot (retenue)** | `jaspe-boot` : `jaspe-layout`, `jaspe-ui`, `jaspe-widgets` (liste, étiquette), `jaspe-display`, `jaspe-raster`, `jaspe-theme`, et **l'atlas pré-rendu `jaspe-atlas`** (3 faces, 211 glyphes) ; aucun moteur de polices, aucune icône | **166 912 o** (0.36.0 ; 165 376 o en 0.35.0) | atlas 73 717 o | **252 928 o** | **oui** : marge **74 752 o** (et même sous l'ancien plafond de 256 Kio : marge 9 216 o) |
| tracé seul | `jaspe-geom`, `jaspe-raster`, `jaspe-theme`, sans texte | 4 608 o | — | 90 624 o | oui |
| **(a)** | tracé + thème + **glyphes pré-rastérisés** (atlas A8 compressé par plages : Atkinson Hyperlegible Next à 16 px, graisses 400 et 600, ASCII, Latin-1, `œ Œ € ’ « » …` : 392 glyphes, masques bruts 53 547 o, **atlas 42 737 o**) | **49 664 o** | atlas 42 737 o ; **code 6 927 o** | **135 680 o** | oui |
| (b) | (a) + texte vectoriel : `jaspe-text` et la police variable entière | 262 656 o | 114 552 o | 348 672 o | non |
| (b) sans police | le code de `jaspe-text` seul | 147 968 o | 0 | 233 984 o | oui, mais sans police |
| (c) | (b) + `jaspe-layout`, `jaspe-ui`, `jaspe-widgets` (liste, bouton, étiquette) et l'atlas d'icônes | 392 704 o | 114 552 o | 478 720 o | non |
| (c) sans police | idem, sans la police | 278 016 o | 0 | 364 032 o | **non, même sans police** |

Les variantes (a), (b) et (c) sont gardées pour comparaison : (a) ne donnait que l'apparence (tracé et glyphes, sans arbre de widgets) ; (c) embarquait le moteur de polices et la police variable entière.

**Plafonds qui font échouer** (`mesurer.sh`, donc `check.sh` et l'intégration continue) : profil boot en UEFI **169 984 o** (mesure 165 376 o + 4 608 o, ≈ 3 %, en 0.35.0) ; le même profil pour `x86_64-unknown-none` (ELF dépouillé, point d'entrée `efi_main`) **166 912 o** (mesure 161 928 o + 4 984 o). En 0.36.0, le défilement exposé aux widgets (`Scroll`, calculé au placement de chaque pile défilante) ajoute 1 536 o au profil, qui n'en défile aucune : **166 912 o** en UEFI, **163 272 o** nu, plafonds inchangés. En 0.38.0, les icônes de tête pré-rendues (« autre système » à 24 px, 1 728 o de poids par plan, leur teinte, la colonne d'icônes de la liste ; l'emplacement du logo de Silex est encore vide) ajoutent 4 608 o : **171 520 o** en UEFI, **167 944 o** nu ; plafonds relevés à **176 640 o** (UEFI) et **173 080 o** (nu), soit la mesure + 5 Kio, de quoi recevoir le logo redessiné (≈ 3 Kio à 24 px). En 0.39.0, le logo de Silex versé (5 couleurs, 2 880 o de poids ; le contour épais et les courbes de la troisième version coûtent 1 536 o de plus que la seconde) porte le profil à **174 592 o** en UEFI et **170 856 o** nu, sous les mêmes plafonds (2 Kio de marge). Galet 0.2.0 pesant 212 992 o avec le Jaspe de 0.35.0, il reste ≈ 106 Kio sous les 320 Kio. Le code de la variante (a) garde son plafond de 48 Kio (J-G7). En 0.59.0 le profil pèse **177 152 o** en UEFI (172 840 o nu) et le plafond UEFI est relevé à **177 664 o** : la mesure tenait exactement à 176 640 o depuis 0.56.0, et le seul changement du numéro de version, aucune source du profil ne bougeant, a porté `.text` 24 o au-delà d'une frontière de 512 o ; un bloc pour la mesure, un de marge, la réserve de 0.38.0 étant consommée.

**Répartition** (symboles du binaire ELF équivalent pour `x86_64-unknown-none`, `llvm-nm --size-sort`) :

| Part | Octets |
|---|---:|
| atlas : masques compressés (54 303 o), boîtes des glyphes, avances, classes et paires de crénage, points de code | 73 717 |
| `jaspe-ui` (arbre retenu, focus, routage, couches, rendu, magasin de textes) | 23 013 |
| `jaspe-layout` | 17 333 |
| `jaspe-boot` (dont `Ui::render` et `Ui::frame` fondus dans `BootMenu::render`, 11 428 o) | 12 203 |
| harnais (`efi_main`, où `BootMenu::new` est fondu) | 7 016 |
| `jaspe-widgets` (liste, étiquette) | 5 991 |
| `core` et `alloc` hors tri | 5 132 |
| tri (`slice::sort`) | 4 293 |
| `jaspe-atlas` (code : mise en page, dessin) | 2 481 |
| `jaspe-geom`, `jaspe-display`, `jaspe-raster` | 2 884 |

**Chasse au poids** (chaque retrait mesuré sur le binaire UEFI) :
- **icônes hors du profil : −26 624 o** (193 024 → 166 400 o). Le rendu appelait le rastériseur d'icônes (chemins, courbes, cache en `BTreeMap`) par l'entrée `draw_icon` de la table virtuelle du `Painter`, même sans atlas d'icônes. Le dessin des icônes passe maintenant par un pointeur de fonction que seul `Ui::set_atlas` pose : une interface sans atlas d'icônes (le menu de démarrage) ne le référence pas, l'éditeur de liens le retire. Aucun coût pour les applications (un appel indirect par icône).
- **tri instable des coudes de la mise en page : −1 024 o** (tri stable et sa fusion retirés ; des coudes égaux sont interchangeables).
- **formatage : rien à gagner** — `core::fmt` pèse 2 o dans le profil (aucun `Display` ni `Debug` atteint ; `BootMenu` compose « Démarrage dans N s » sans formatage).
- **paniques : rien à gagner** — 18 o (`panic = "abort"`, aucun message : l'arithmétique est vérifiée et les accès sont bornés sans `unwrap`).
- **génériques monomorphisés** : aucune instance dupliquée au-delà de 1 Kio hors du tri ; les plus gros symboles sont des fonctions uniques où le compilateur a fondu leurs appelés (`BootMenu::render` 11 428 o, `TextStore::shape` 5 145 o, `Tree::arrange` 4 294 o).
- **pistes non prises** (à décider avec Galet si chaque Kio compte encore) : retirer la face du titre (16 px en 600) gagne ≈ 23 Kio (masques 20 691 o + boîtes 2 532 o), le titre passant en corps 14 px gras ; réduire le jeu de caractères à l'ASCII et aux lettres du français gagne ≈ 40 % des masques ; les couches flottantes (`Ui::close_from`, 2 164 o) ne servent pas au menu.

## 3. Pourquoi ce profil

- **(a) seule** (tracé + glyphes, 49 664 o) donnait l'apparence mais pas la boîte à outils : chaque menu aurait été redessiné à la main par Galet, sans mise en page, sans focus, sans les widgets de la charte.
- **(c)** (la boîte à outils avec le moteur de polices, 392 704 o) dépasse le plafond, et embarque le lecteur OpenType : la plus grosse surface d'attaque de Jaspe dans le code le plus privilégié de la machine.
- **Le profil boot** garde la boîte à outils entière (mise en page, cœur d'interface, liste, étiquettes, même liste d'affichage, même rastériseur, même charte) et remplace le moteur de polices par l'atlas pré-rendu : aucune police n'est lue à l'exécution, les tables sont vérifiées **à la compilation** (`Atlas::check`, `const`).

## 4. Atlas et fidélité au moteur

**Source du texte** : `jaspe-ui` (et `jaspe-widgets`, `jaspe-boot`) choisit sa source par fonctionnalité Cargo — `engine` (par défaut : `jaspe-text`) ou `atlas` (`jaspe-atlas`) — derrière les mêmes noms (`Fonts`, `Paragraph`, `GlyphCache` : `crates/jaspe-ui/src/source/`). Les applications qui gardent le moteur n'embarquent rien de l'atlas ; si les deux sont actives (unification de Cargo), le moteur l'emporte. `jaspe-layout` a sa fonctionnalité `text` (par défaut) pour `TextMeasure` ; le champ de saisie (`TextField`) n'existe qu'avec le moteur.

**Couverture** (`crates/jaspe-atlas/build.rs`) : ASCII, Latin-1, `Œ œ Ÿ`, ponctuation typographique (`‘ ’ “ ” « » … – — • ‰ € ™`), espaces fines (U+2009, U+202F), contrôles et caractères de format invisibles ; faces corps 14 px en 400 et 600, titre 16 px en 600 (une autre taille prend la première face de sa graisse). **Ce qui manque** : `µ ‐ ‛ ′ ″ �` (absents de la police, dessinés en cadre de glyphe manquant comme le moteur) ; latin étendu A au-delà de `Œ œ Ÿ` (polonais, tchèque, turc…), grec, cyrillique, écritures de droite à gauche et d'Asie. Un nom d'entrée NVRAM hors du jeu s'affiche en cadres, sans erreur.

**Identité avec le moteur** (`crates/jaspe-boot/tests/boot.rs`, lancé dans les deux sources par `check.sh`) : la mise en page est identique (largeurs, lignes, hauts, lignes de base, `crates/jaspe-atlas/tests/atlas.rs`) et chaque glyphe est identique au pixel ; seul le **placement** diffère : le moteur pose chaque glyphe au quart de pixel, l'atlas au pixel le plus proche (écart d'au plus ½ px par glyphe). Sur le menu de 640 × 400, **tous les pixels hors des boîtes des textes sont identiques au bit** dans les deux thèmes, en attente et après une touche (empreintes `boot_hors_texte_*` communes aux deux sources) ; dans les boîtes, 2 429 à 3 142 pixels sur 256 000 diffèrent (≈ 1 %, écart moyen 28 à 36 sur 255 par canal), et la somme des canaux de chaque boîte reste à **0,5 %** de celle du moteur (`boot_encre_*`). Empreintes propres à chaque source : `boot_moteur_*`, `boot_atlas_*`.

## 5. Interface que Galet appelle (`jaspe-boot`)

Dépendance : `jaspe-boot = { …, default-features = false, features = ["atlas"] }` et `jaspe-atlas`, `jaspe-ui`, `jaspe-geom`, `jaspe-theme` pour les types ci-dessous.

```rust
pub const MAX_ENTRIES: usize = 32;          // entrées au plus
pub const MAX_LABEL_BYTES: usize = 128;     // libellé tronqué au caractère
pub const MAX_SIDE: u32 = 2048;             // côté d'écran au plus

pub enum Key { Up, Down, Home, End, Enter, Escape, Other }
impl Key { pub const fn from_uefi(scan_code: u16, unicode_char: u16) -> Self; }
pub enum Action { Boot(usize), Console }
pub enum GopFormat { Bgrx, Rgbx }
impl GopFormat { pub const fn convert(self, argb: u32) -> u32; }
pub enum BootError { Size, Buffer, Ui(jaspe_ui::UiError) }
pub enum BootIcon { Silex, OtherSystem }                     // 0.38.0
impl BootIcon { pub const ALL: [Self; 2]; pub const fn id(self) -> jaspe_icons::IconId; }
pub const ICON_SOURCES_FNV: u64;   // empreinte des fichiers sources du jeu pré-rendu

impl<'f, 'a> BootMenu<'f, 'a> {
    pub fn new(fonts: jaspe_ui::Fonts<'f, 'a>,   // Fonts { atlas: &jaspe_atlas::BOOT }
               entries: &[&str], default: usize, seconds: u32,
               size: jaspe_geom::Size, palette: jaspe_theme::AppPalette)
        -> Result<Self, BootError>;
    // 0.38.0 : icône de tête de chaque entrée (même rang dans `icons` ;
    // None ou au-delà : aucune). Sans aucune icône : identique à `new`.
    pub fn with_icons(fonts: jaspe_ui::Fonts<'f, 'a>, entries: &[&str],
                      icons: &[Option<BootIcon>], default: usize, seconds: u32,
                      size: jaspe_geom::Size, palette: jaspe_theme::AppPalette)
        -> Result<Self, BootError>;
    pub fn set_wrap(&mut self, wrap: bool);                         // 0.37.0
    pub fn key(&mut self, key: Key) -> Result<Option<Action>, BootError>;
    pub fn tick(&mut self) -> Result<Option<Action>, BootError>;     // chaque seconde
    pub fn render(&mut self, out: &mut [u32], stride: usize, format: GopFormat)
        -> Result<jaspe_geom::Rect, BootError>;                     // rectangle recopié
    pub fn selected(&self) -> Option<usize>;
    pub const fn countdown(&self) -> Option<u32>;
    pub fn back_buffer(&self) -> &[u32];
}
```

**Icônes de tête** (0.38.0) : jeu fermé pré-rendu à la construction par `crates/jaspe-boot/build.rs` — `computer` d'IconPark pris dans l'atlas du bureau (couleurs d'icône de la palette) pour `BootIcon::OtherSystem`, et le logo de Silex lu dans son fichier canonique `design/logo/silex.svg` par `parse_literal` (ses propres couleurs, jamais recolorées ; charte § 5.7) pour `BootIcon::Silex`. Le logo (troisième version, 0.39.0, rendu fidèle au fichier par `logo_planes`) est une **validé le 2026-12-11, révisable** : une retouche se régénère d'une commande (`design/outils/regenerer-logos.sh`) et arrive à Galet par une nouvelle version de Jaspe, mêmes appels — en poids par plan à 24 px, vérifiés à la compilation (`const` : tailles des tables, plans bornés), teints à l'exécution sans rastériseur ni allocation (`jaspe_icons::draw_planes`, accès bornés), posés par `Ui::set_icon_draw` (jamais `set_atlas`). Colonne d'icônes au bord de début : 12 px de marge, 24 px d'icône, 8 px d'écart ; une entrée sans icône garde l'alignement des libellés. Rien de neuf n'est lu ni analysé au démarrage. Licence : l'icône `computer` vient d'IconPark (Apache-2.0) ; `jaspe-boot` est donc sous `(MIT OR Apache-2.0) AND Apache-2.0`, et Galet recopie `assets/icons/iconpark/LICENSE` et `NOTICE` de Jaspe avec ses notices.

Palette : `jaspe_theme::app_palette(Scheme::DEFAULT, Theme::DEFAULT)` (Galet, sombre, depuis Jaspe 0.40.0) (ou le schéma et le thème choisis par l'utilisateur, lus en NVRAM). Rien ne panique ; toute erreur est rendue.

## 6. Pixels, tampons, clavier, repli en texte

**Formats du GOP** (`EFI_GRAPHICS_PIXEL_FORMAT`) :
- `PixelBlueGreenRedReserved8BitPerColor` → `GopFormat::Bgrx` : l'ordre de Jaspe (u32 `0x00RRGGBB` en petit-boutiste = octets B, G, R, X), octet réservé mis à zéro ;
- `PixelRedGreenBlueReserved8BitPerColor` → `GopFormat::Rgbx` : rouge et bleu échangés à la recopie ;
- `PixelBltOnly` : pas de tampon accessible ; `render` dans un tampon de Galet en `Bgrx` (le format de `Blt`), puis `Blt(EfiBltBufferToVideo)` du rectangle rendu ;
- `PixelBitMask` : **repli en texte** (rare, et un masque de moins de 8 bits par couleur ne se convertit pas sans perte).

**Tampons** : `BootMenu` dessine dans son **tampon arrière** (taille de l'écran, `size.width × size.height × 4` octets : 3,0 Mio en 1 024 × 768, 7,9 Mio en 1 920 × 1 080 ; au plus 16 Mio à `MAX_SIDE`), jamais dans la mémoire vidéo : le mélange des glyphes lit la destination, et la lecture de la mémoire vidéo (non cachée ou en combinaison d'écriture) est d'un à deux ordres de grandeur plus lente. `render` ne redessine que les dégâts (une touche : la liste et la ligne d'aide ; une seconde : la ligne du compte à rebours) et ne recopie que leur rectangle englobant dans `out` (`stride` = `PixelsPerScanLine`). Le rendu incrémental est identique au pixel à un rendu entier (test `incremental_renders_equal_a_whole_render`) ; en régime établi (touches sans effet, rendus sans dégât) rien n'est alloué, un changement de choix coûte une allocation (le paragraphe de la rangée choisie, en 600).

**Clavier** : `ReadKeyStroke` après `WaitForEvent` sur la touche et sur une minuterie d'une seconde. `Key::from_uefi` : codes de balayage 0x01 haut, 0x02 bas, 0x05 début, 0x06 fin, 0x17 Échap ; caractère 0x0D Entrée ; tout le reste `Other`. Les flèches ne bouclent pas par défaut (comportement de la liste de Jaspe) ; `BootMenu::set_wrap(true)` (0.37.0, additif) les fait boucler comme l'ancien menu dessiné à la main ; toute touche arrête le compte à rebours et remplace la ligne « Démarrage dans N s » par l'aide du clavier ; Entrée rend `Action::Boot(choix)`, Échap `Action::Console` ; à zéro, `tick` rend `Action::Boot(choix)`.

**Repli en texte** : sans GOP, en `PixelBitMask`, si l'allocation du tampon arrière échoue (`BootError::Memory` depuis 0.41.5 : l'allocation est faillible et faite avant toute autre ; jusque-là un refus de l'allocateur arrêtait le chargeur), sur un écran de plus de `MAX_SIDE` = 2 048 px de côté (`BootError::Size` : un mode de 2 560 × 1 440 ou de 3 840 × 2 160 n'est pas dessiné, voir § 7, point 3), ou sur toute autre `BootError`, Galet affiche le même menu par `SIMPLE_TEXT_OUTPUT` (une ligne par entrée, la choisie marquée, le compte à rebours) à partir du même état : `BootMenu::selected` et `BootMenu::countdown` s'il existe, sinon son propre état ; les touches sont les mêmes.

**Exemple** : `cargo run --release -p jaspe-boot --no-default-features --features atlas --example menu-demarrage -- menu.ppm [--sombre] [--touche] [--icones]` (sans `--no-default-features --features atlas` : le moteur) ; captures dans `design/captures/galet/`.

## 7. Ce que l'écrivain de Galet devra faire

1. Ajouter les dépendances (chemin ou étiquette Git de Jaspe ≥ 0.35.0) : `jaspe-boot` avec `default-features = false, features = ["atlas"]`, `jaspe-atlas`, `jaspe-ui` (`default-features = false`), `jaspe-geom`, `jaspe-theme` ; profil `release` : `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`.
2. Fournir l'allocateur global sur une région prise par `AllocatePages` **avant** de construire le menu : taille = tampon arrière (`HorizontalResolution × VerticalResolution × 4`) + 1 Mio pour l'interface ; si `AllocatePages` échoue, repli en texte (une allocation refusée plus tard passerait par le gestionnaire d'échec d'allocation de Rust, donc par l'arrêt : il faut la rendre impossible en dimensionnant d'avance). L'allocateur doit **libérer** (liste libre simple suffit) : l'interface rend et reprend un paragraphe à chaque changement de choix ; une arène sans libération (celle du harnais de mesure) grandirait de quelques centaines d'octets par touche.
3. Ouvrir le GOP et choisir le mode : le mode courant s'il tient dans 2 048 × 2 048 (`jaspe_boot::MAX_SIDE`), sinon le plus grand mode du GOP qui y tient (`QueryMode` puis `SetMode` ; un écran 4K a d'ordinaire un mode de 1 920 × 1 080), sinon le repli en texte ; `BootMenu::new` refuse un écran plus grand par `BootError::Size`. Lire `PixelFormat`, `PixelsPerScanLine` et la résolution ; mapper le format vers `GopFormat` (ou repli en texte pour `PixelBitMask`, `Blt` pour `PixelBltOnly`).
4. Construire `BootMenu::new(Fonts { atlas: &jaspe_atlas::BOOT }, &libellés, défaut, délai, Size::new(l, h), palette)` à partir des entrées de démarrage (libellés UTF-8 convertis depuis l'UCS-2 de NVRAM) ; puis `render` une première fois (tout l'écran).
5. Boucle : `WaitForEvent([clavier, minuterie 1 s])` ; touche → `ReadKeyStroke` → `Key::from_uefi(ScanCode, UnicodeChar)` → `key` ; minuterie → `tick` ; après chaque appel, `render` dans le tampon du GOP (ou `Blt` du rectangle rendu) ; agir sur l'`Action` rendue (démarrer l'entrée, ou console de secours).
6. Écrire le repli en texte (§ 6) et l'utiliser pour toute `BootError`, `BootError::Memory` comprise (Jaspe ≥ 0.41.5 : le tampon arrière refusé par l'allocateur est une erreur rendue, plus un arrêt). L'allocateur global de Galet doit donc **rendre un pointeur nul** quand sa région est épuisée, et le gestionnaire d'échec d'allocation ne reste que pour les petites allocations bornées de l'interface (quelques dizaines de Kio), que le Mio du point 2 couvre.
7. Garder le binaire sous 320 Kio : `mesurer.sh` de Jaspe donne le poids de Jaspe ; Galet mesure le sien et échoue au-delà.
8. Ne jamais appeler `Ui::set_atlas` (icônes) : il ramènerait le rastériseur d'icônes (≈ 26 Kio).
9. Facultatif (Jaspe ≥ 0.37.0) : `BootMenu::set_wrap(true)` après `new`, pour que les flèches bouclent comme l'ancien menu.
10. Logo en regard des entrées (Jaspe ≥ 0.38.0) : remplacer `BootMenu::new(f, &libellés, défaut, délai, taille, palette)` par `BootMenu::with_icons(f, &libellés, &icônes, défaut, délai, taille, palette)` avec `icônes[i] = Some(BootIcon::Silex)` pour une entrée qui lance Silex (noyau Basalte, sans échec compris), `Some(BootIcon::OtherSystem)` pour un autre système (Windows Boot Manager, autre chargeur), `None` pour la console UEFI ou une action ; ajouter `jaspe-icons` aux dépendances si `BootIcon::id` sert ; recopier la licence et le `NOTICE` d'IconPark ; vérifier le poids (+7,5 Kio avec le logo, Jaspe ≥ 0.39.0).

## 8. J-G1 à J-G8

| Exigence | État |
|---|---|
| J-G1 construction UEFI | **tenue** : `check.sh` (et donc l'intégration continue) construit `jaspe-geom`, `jaspe-raster`, `jaspe-theme`, `jaspe-display`, `jaspe-atlas`, `jaspe-text`, `jaspe-icons`, `jaspe-iconpark`, `jaspe-layout`, `jaspe-ui` et `jaspe-widgets`, et **le profil de démarrage `jaspe-boot` en source atlas**, pour `x86_64-unknown-uefi` et `x86_64-unknown-none`, `alloc` seul ; cibles déclarées dans `rust-toolchain.toml` |
| J-G2 `jaspe-display` | **tenue** (0.33.0) : `Item`, `DisplayList`, `ClipStack`, `TextId`, `draw` (formes ; textes et icônes par le `Painter` de l'appelant) et `bounds` sortis de `jaspe-ui`, qui les réexporte (`jaspe_ui::display`) ; `Item::Effect` y est parti avec eux |
| J-G3 `jaspe-atlas` et `jaspe-atlas-build` | **tenue** (0.34.0) : format en tables Rust typées (aucune analyse à l'exécution), vérifié à la compilation par `Atlas::check` (`const`), jeu de caractères et faces déclarés dans `crates/jaspe-atlas/build.rs`, glyphe de remplacement = le cadre du glyphe manquant du moteur, test à données hostiles (`hostile_atlases_are_refused_and_never_panic`), reproductibilité par somme figée (`the_boot_atlas_is_reproducible`) ; branché sur `jaspe-ui` par la source `atlas` (0.35.0) |
| J-G4 palette en constantes | **tenue** : `app_palette` est une `const fn` sur une table générée par `build.rs` ; pans, strate et espacements sont des constantes générées (`jaspe_theme::pan`, `strate`, `space`) |
| J-G5 `Canvas` sur un tampon de l'appelant | **tenue** : `Canvas::new(&mut [u32], largeur, hauteur, pas)`, rognage au tampon ; `BootMenu::render` recopie dans le tampon de Galet avec son pas |
| J-G6 « touche Galet » | **adoptée** : tout changement d'API de `jaspe-geom`, `jaspe-raster`, `jaspe-theme`, `jaspe-display`, `jaspe-atlas` et `jaspe-boot` est noté « touche Galet » dans le CHANGELOG |
| J-G7 taille rapportée | **tenue** : `mesures/galet/mesurer.sh` dans `check.sh` affiche toutes les tailles et échoue au-delà des plafonds (§ 2) : profil boot 176 640 o en UEFI et 173 080 o nu (0.38.0) ; code de (a) 48 Kio |
| J-G8 ni `unsafe` ni flottant | **tenue** : `unsafe_code = "forbid"` dans tout l'espace ; aucun `f32` ni `f64` dans les crates du sous-ensemble (seul `jaspe-svg-subset`, outil de construction des icônes, en a) |
