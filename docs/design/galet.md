# Jaspe dans le chargeur Galet : sous-ensemble mesuré, découpage, pixels, clavier

> **Statut : mesures et proposition (0.32.0).** Exigence de l'utilisateur : « il faut que Galet utilise l'UI de Jaspe ». Le point de vue du système (budget, sécurité, protocole de démarrage) est dans `drafts/exigences-2026-12-11/03-galet-sur-jaspe.md` de l'arbre de Silex, qui fixe les exigences J-G1 à J-G8 ; ce document y répond avec des **mesures** et propose le découpage. Rien n'est écrit dans le dépôt de Galet.

## 1. Ce que Galet impose

Application UEFI `no_std` : pas de système de fichiers fiable (tout est embarqué), pas de fils, anneau 0 avant le noyau, dessin dans le tampon d'image du GOP ou par `Blt`, clavier par `EFI_SIMPLE_TEXT_INPUT_PROTOCOL`. **Budget : 256 Kio pour le binaire entier** (262 144 o), Galet en pèse 86 016 aujourd'hui : **176 128 o** restent pour Jaspe.

## 2. Mesures

Harnais : `mesures/galet/` (son propre espace de travail, jamais embarqué), un binaire UEFI qui dessine un menu de démarrage avec le sous-ensemble de chaque variante, compilé pour `x86_64-unknown-uefi` avec `opt-level = "z"`, LTO, une unité de code, `panic = "abort"`, symboles retirés. `mesures/galet/mesurer.sh` refait tout (et `check.sh` l'appelle, donc l'intégration continue aussi : J-G7). Le harnais contient les deux seuls blocs `unsafe` de cette mesure — un allocateur global à pointeur dans une arène (comme l'arène que Galet prendra par `AllocatePages`) et le point d'entrée — ; le code de Jaspe qu'il appelle reste sans `unsafe`.

| Variante | Contenu | Binaire UEFI | dont police | Avec Galet (86 016 o) | Sous 256 Kio ? |
|---|---|---:|---:|---:|---|
| tracé seul | `jaspe-geom`, `jaspe-raster`, `jaspe-theme`, sans texte | 4 608 o | — | 90 624 o | oui |
| **(a)** | tracé + thème + **glyphes pré-rastérisés** (atlas A8 compressé par plages : Atkinson Hyperlegible Next à 16 px, graisses 400 et 600, ASCII, Latin-1, `œ Œ € ’ « » …` : 392 glyphes, masques bruts 53 547 o, **atlas 42 737 o**) | **49 664 o** | atlas 42 737 o ; **code 6 927 o** | **135 680 o** | **oui** (marge 126 464 o) |
| (b) | (a) + texte vectoriel : `jaspe-text` et la police variable entière | 262 656 o | 114 552 o | 348 672 o | non |
| (b) sans police | le code de `jaspe-text` seul | 147 968 o | 0 | 233 984 o | oui, mais sans police |
| (c) | (b) + `jaspe-layout`, `jaspe-ui`, `jaspe-widgets` (liste, bouton, étiquette) et l'atlas d'icônes | 392 704 o | 114 552 o | 478 720 o | non |
| (c) sans police | idem, sans la police | 278 016 o | 0 | 364 032 o | **non, même sans police** |

Mesuré le 2026-12-11, Rust 1.96.0. Répartition du code (symboles d'un binaire ELF équivalent pour `x86_64-unknown-none`, `llvm-nm --size-sort`, sans police) :

| Part | (b) | (c) |
|---|---:|---:|
| `jaspe-ui` (arbre retenu, focus, routage, couches, rendu) | — | 56 483 o |
| `jaspe_text::shape` + tables Unicode (classes, écritures, UAX 14) | 38 730 o | 39 171 o |
| `core` + `alloc` (tri, formatage, collections) | 28 795 o | 40 745 o |
| `jaspe_text::paragraph` | 18 375 o | 8 192 o (en partie fondu dans `jaspe-ui`) |
| `jaspe-layout` | — | 17 214 o |
| OpenType : GSUB, GPOS, `kern`, marques | 10 599 o | 10 550 o |
| polices variables (`gvar`, `HVAR`, `avar`) | 6 441 o | 6 441 o |
| `glyf` et rastérisation des glyphes | 5 717 o | 6 031 o |
| `jaspe-raster`, `jaspe-geom`, `jaspe-icons`, `jaspe-widgets` | 1 466 o | 11 935 o |
| atlas d'icônes IconPark (données) | — | 37 219 o |

## 3. Variante retenue : (a), et pourquoi pas (c)

**La vraie interface de Jaspe (c) ne tient pas sous 256 Kio** : son code seul, sans police, dépasse déjà de 101 888 o ce qui reste à Jaspe. Même en retirant tout ce qu'on peut retirer sans réécrire (§ 4 : polices variables, OpenType, tables Unicode réduites au latin, atlas d'icônes réduit aux trois icônes du menu), on estime (c) à ≈ 195 Kio de code plus ≈ 35 Kio de police, soit ≈ 316 Kio avec Galet : **au-delà du budget d'environ 60 Kio**. La variante (b) n'y entre qu'avec ces retraits (≈ 100 Kio de code + ≈ 35 Kio de police + 86 Kio ≈ 221 Kio) et n'apporte, pour un menu de dix lignes en latin, rien que l'atlas ne donne.

**Retenue : (a)**, avec les exigences J-G2 et J-G3 (§ 6) : Galet dessine **la même charte avec le même rastériseur** que les applications (pans à 45°, strate, palette des douze schémas, mêmes masques de glyphes), dans 135 680 o, et garde 126 Kio de marge (images, langues de plus, glyphes d'une seconde taille).

**Si l'utilisateur veut l'arbre de widgets dans le chargeur**, deux voies, à décider par lui :
1. relever le budget de Galet à **≈ 480 Kio** (c telle quelle) ou **≈ 320 Kio** (c avec les retraits du § 4) : la partition système EFI ne l'interdit pas, le temps de chargement ajouté est de l'ordre de la milliseconde ;
2. garder 256 Kio et attendre que `jaspe-ui` accepte un texte pré-mis en ligne par l'atlas (fonctionnalité `atlas`, qui retirerait `jaspe-text` entier) : estimé ≈ 56 + 17 + 41 + 12 ≈ 126 Kio de code + 43 Kio d'atlas ≈ 255 Kio avec Galet — à la limite, sans marge.

Objection écrite, donc : **la demande « Galet avec l'interface de Jaspe » est tenue pour l'apparence et le code de dessin (a), pas pour l'arbre de widgets (c), qui coûte deux fois le budget.**

## 4. Découpage par fonctionnalités Cargo (proposé)

Ce qui suit réduit (b) et (c) ; aucune de ces fonctionnalités n'existe encore (YAGNI tant que (a) suffit), le coût de chaque retrait est mesuré ci-dessus ou estimé.

| Fonctionnalité de `jaspe-text` (par défaut : toutes) | Gain | Coût du retrait |
|---|---:|---|
| `variable` (polices variables) | 6,4 Kio de code ; la police variable (112 Kio) remplacée par **une instance statique d'une graisse** : ≈ 45 Kio pour le latin complet, ≈ 30 Kio pour le jeu de l'atlas (estimé : 300 à 400 o par glyphe de `glyf` + `hmtx`, sans `gvar`) | une graisse seule (le titre ne peut plus être en 600 : le distinguer par la taille ou la couleur) |
| `opentype` (GSUB, GPOS, `kern`, marques) | 10,6 Kio | pas de ligatures ni de crénage fin ; les accents viennent précomposés (Latin-1 et `œ` le sont tous) |
| `unicode-complet` (tables des écritures et de l'UAX 14 au-delà du latin) | ≈ 30 Kio (estimé : la part des tables dans les 38,7 Kio de `shape`) | pas d'arabe, d'hébreu ni d'écritures d'Asie : le menu de démarrage est en latin |
| `bidi` | 0,3 Kio de code, plus ses tables (comptées ci-dessus) | pas de droite-à-gauche ; un menu de démarrage ne s'affiche pas en arabe tant que Silex n'est pas traduit |
| sous-ensemble de glyphes | proportionnel : 392 glyphes = 42,7 Kio d'atlas ; ASCII seul (95 × 2 graisses) ≈ 19 Kio | caractères absents remplacés par le glyphe de remplacement (noms d'entrées NVRAM exotiques) |

Pour (a), le seul réglage est l'**ensemble de caractères et de graisses de l'atlas**, choisi à la construction par `jaspe-atlas-build`.

## 5. Pixels, tampons et clavier

**Formats du GOP** (`EFI_GRAPHICS_PIXEL_FORMAT`) :
- `PixelBlueGreenRedReserved8BitPerColor` : c'est l'ordre de Jaspe (u32 `0xXXRRGGBB` en petit-boutiste = octets B, G, R, X) : recopie directe ;
- `PixelRedGreenBlueReserved8BitPerColor` : rouge et bleu échangés à la pose (`to_gop` de l'exemple, testé) ;
- `PixelBitMask` : rare ; décalages tirés des masques à l'initialisation, conversion par pixel à la pose ; si un masque n'a pas 8 bits par couleur, repli en mode texte ;
- `PixelBltOnly` : pas de tampon accessible ; on dessine en mémoire et on pose par `Blt(EfiBltBufferToVideo)`, dont le tampon est **toujours** au format BGRX de Jaspe.

**Tampon** : toujours dessiner **en mémoire vive** puis poser, jamais dans le tampon du GOP directement : le mélange des glyphes **lit** la destination, et la lecture de la mémoire vidéo (non cachée ou en combinaison d'écriture) est de un à deux ordres de grandeur plus lente. Il n'y a **pas de double tampon** : un seul tampon, **de la taille du panneau** (J-G5 : `Canvas::new` sur un `&mut [u32]` de l'appelant), soit 520 × 330 × 4 ≈ 670 Kio, au lieu de 8 Mio pour un écran de 1 920 × 1 080 ; le fond uni est posé par `Blt(EfiBltVideoFill)`, sans tampon. Une touche ne redessine que les deux lignes qui changent, une seconde du compte à rebours que sa ligne (zones abîmées, comme dans `jaspe-ui`). Si même ce tampon ne peut être pris, Galet revient au mode texte (`SIMPLE_TEXT_OUTPUT`), qui reste le repli de toute erreur graphique.

**Clavier** : `ReadKeyStroke` après `WaitForEvent` sur la touche et sur une minuterie d'une seconde (compte à rebours). Codes de balayage : 0x01 haut, 0x02 bas, 0x05 début, 0x06 fin, 0x17 Échap ; caractère 0x0D pour Entrée. Flèches bouclantes, toute touche arrête le compte à rebours, Échap rend la console de secours : `BootMenu::key` et `BootMenu::tick` de l'exemple, testés.

**Exemple** : `cargo run --release -p jaspe-widgets --example menu-demarrage -- menu.ppm [--sombre] [--touche]` dessine sur l'hôte, dans un tampon au format du GOP, le menu tel que la variante (a) le dessinerait (glyphes posés un à un à leur avance arrondie, sans crénage : ce que permet l'atlas). Images de référence dans les deux thèmes, en attente et après une touche (`tests/menu_demarrage.rs`) ; captures dans `design/captures/galet/`.

## 6. J-G1 à J-G8

| Exigence | État |
|---|---|
| J-G1 construction UEFI | **tenue** : `check.sh` (et donc l'intégration continue) construit `jaspe-geom`, `jaspe-raster`, `jaspe-theme`, `jaspe-text`, `jaspe-icons`, `jaspe-iconpark`, `jaspe-layout`, `jaspe-ui` et `jaspe-widgets` pour `x86_64-unknown-uefi` et `x86_64-unknown-none`, `alloc` seul ; cibles déclarées dans `rust-toolchain.toml` |
| J-G2 `jaspe-display` | **tenue** (0.33.0) : `Item`, `DisplayList`, `ClipStack`, `TextId`, `draw` (formes ; textes et icônes par le `Painter` de l'appelant) et `bounds` sortis de `jaspe-ui`, qui les réexporte (`jaspe_ui::display`) ; `Item::Effect` y est parti avec eux |
| J-G3 `jaspe-atlas` et `jaspe-atlas-build` | **tenue** (0.34.0) : format en tables Rust typées (aucune analyse à l'exécution), vérifié à la compilation par `Atlas::check` (`const`), jeu de caractères et faces déclarés dans `crates/jaspe-atlas/build.rs`, glyphe de remplacement = le cadre du glyphe manquant du moteur, test à données hostiles (`hostile_atlases_are_refused_and_never_panic`), reproductibilité par somme figée (`the_boot_atlas_is_reproducible`) |
| J-G4 palette en constantes | **tenue** : `app_palette` est une `const fn` sur une table générée par `build.rs` ; pans, strate et espacements sont des constantes générées (`jaspe_theme::pan`, `strate`, `space`) |
| J-G5 `Canvas` sur un tampon de l'appelant | **tenue** : `Canvas::new(&mut [u32], largeur, hauteur, pas)`, rognage au tampon |
| J-G6 « touche Galet » | **adoptée** : tout changement d'API de `jaspe-geom`, `jaspe-raster`, `jaspe-theme` (et demain `jaspe-display`, `jaspe-atlas`) est noté « touche Galet » dans le CHANGELOG |
| J-G7 taille rapportée | **tenue** : `mesures/galet/mesurer.sh` dans `check.sh` affiche les six tailles et échoue si le code de (a) (sans les octets de l'atlas) dépasse 48 Kio ; il en fait 6,8 Kio |
| J-G8 ni `unsafe` ni flottant | **tenue** : `unsafe_code = "forbid"` dans tout l'espace ; aucun `f32` ni `f64` dans les crates du sous-ensemble (seul `jaspe-svg-subset`, outil de construction des icônes, en a) |
