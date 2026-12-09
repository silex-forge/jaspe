# Boîte à outils graphique de Silex (`ui/`)

**État : 0.13.0 — crates pures sur l'hôte, en cours.** La boîte à outils maison de Silex, rendue sur le processeur, commence par ses crates pures : `no_std` + `alloc`, sans `unsafe`, sans dépendance tierce, testées sur la machine de travail (tests unitaires, tests de propriétés, images de référence, Miri) avant tout noyau ni compositeur.

Cet espace de travail Cargo est séparé de celui de la racine (son propre `Cargo.toml`, `Cargo.lock`, version et `CHANGELOG.md`). La chaîne de compilation est celle de `rust-toolchain.toml` à la racine du dépôt ; Miri passe par la chaîne nocturne figée `nightly-2026-12-06`.

## Crates

| Crate | Rôle |
|---|---|
| `silex-geom` | géométrie entière en pixels physiques (`Point`, `Size`, `Rect` demi-ouvert à vide canonique, miroir), virgule fixe 24.8 (`Fixed`, `PointF`), plages de rangée et rectangles à pans à 45° en escalier exact (`Span`, `PanRect`), région de dégâts bornée à 16 rectangles (`Region`), échelle entière (`Scale`) ; arithmétique saturée vérifiée par `clippy::arithmetic_side_effects` |
| `silex-icons` | icônes : atlas binaire compact (`encode` à la construction, `Atlas::parse` vérifie tout au chargement : en-tête, index trié et contigu, chaque icône relue, bornes des valeurs), rendu (`render`) aux tailles de la charte 16, 24, 32, 48, 64 × 1 ou × 2 (20 px refusée, comme dans la charte), trait ramené à des pixels entiers par le facteur de trait des jetons (1, 2, 2, 4, 4 px), segments droits alignés sur la grille (bord de pixel ou milieu selon la parité du trait), couches peintes dans l'ordre en quatre poids (emplacements A à D, somme ≤ 255), teinte prémultipliée multicolore (`Paint::from_palette` : `icone_encre`, `icone_1`, `icone_2`, `icone_3`) ou « trait » d'une couleur (A et C seulement, obligatoire sous 24 px), cache borné en octets à éviction du moins récent (`IconCache`) |
| `silex-raster` | rastériseur processeur : `Canvas` sur tampon BGRA/BGRX emprunté (pas et hauteur vérifiés, au plus 16 384 px de côté), rognage rectangle ou à pans ; aplats, pans à 45°, contours, strate (seule la bande visible est écrite), mélange exact par couverture dans l'espace sRGB encodé, masques A8 teintés, copie de bloc, pose d'images prémultipliées (`blend_premultiplied`) ; polygones quelconques anticrénelés par couverture exacte (`Rasterizer`, règles non nulle et pair-impair, rendu par tuiles identique au rendu entier) ; courbes de Bézier quadratiques et cubiques (`quad_to`, `cubic_to`, `flatten_quad`, `flatten_cubic`) aplaties en entiers à une tolérance en 1/256 px (1/16 px par défaut), au plus 256 segments par courbe ; traits (`stroke_polyline`, `StrokeStyle`, jointures en pointe à limite, rondes ou en biseau, bouts plats, ronds ou carrés) convertis en polygones à remplir en non nul ; `Surface` et `Mask` possédés |
| `silex-svg-subset` | lecteur durci du sous-ensemble SVG des icônes, pour la construction (hôte) : `svg`, `g`, `path` (`M L H V C S Q T A Z` absolues et relatives), `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, attributs de remplissage et de trait hérités, transformations `matrix`/`translate`/`scale`/`rotate` ; les quatre couleurs gabarits d'IconPark donnent les emplacements A à D (charte 5.1) ; tout le reste est refusé avec son décalage ; lecture itérative, entrée (64 Kio), profondeur (16), éléments (512), couches (256) et sommets (16 384) bornés ; rend des contours aplatis en 24.8 (1/64 d'unité près), sommets des segments droits horizontaux ou verticaux marqués pour l'alignement sur la grille |
| `silex-theme` | jetons de `docs/design/desktop/tokens.toml` lus à la compilation (`build.rs`, lecteur TOML réduit, aucune dépendance) : `Scheme`, `Theme`, `AppPalette` typée par schéma et thème, mesures entières (`space`, `stroke`, `pan`, `strate`, `height`, `text`) ; `cadre_systeme` seulement dans `SystemPalette` (fonctionnalité `system`, réservée au compositeur et au sélecteur) ; contrastes WCAG AA des couples de la charte vérifiés par les tests |
| `silex-text` | lecture durcie des polices TrueType (`Font::parse` : table des tables, `head`, `hhea`, `maxp`, `hmtx`, `loca` croissante dans `glyf`, `cmap` Unicode formats 12 puis 4, tout vérifié à l'ouverture) ; `glyph_index`, `advance`, `vmetrics`, `kerning` (GPOS `kern` : paires formats 1 et 2, extensions ; sinon table `kern` format 0) ; `outline` vers un `OutlineSink` (quadratiques, composites, au plus 8 niveaux et 65 536 unités de travail) ; `rasterize` en masque de couverture à quatre positions sous le pixel, `GlyphCache` borné en octets. **Mise en forme simple** (`shape`, `shape_bytes`) : UTF-8 (séquences invalides → U+FFFD), grappes base + marques, repli par grappe sur une pile de polices, règles de la charte 3.3 (U+2011, U+202F, U+2009, glyphe manquant de la largeur d'un chiffre), GSUB (`ccmp`, `rlig`, `liga`, `tnum` sur demande ; types 1, 2, 4, 6 formats 1 à 3, extensions, drapeaux et jeux de marques GDEF), crénage hors marques, marques par GPOS (`mark`, `mkmk`) ou centrées sur leur base. **Paragraphe** (`Paragraph`, `Layout`, `measure`) : coupure aux espaces, après U+200B et après un trait d'union entre lettres, mot trop long coupé entre grappes, élision « … » au-delà de `max_lines`, alignements début, centre, fin, ligne de base au pixel, curseur (`caret`) et test de position (`hit`) par grappe, `draw` avec cadre des glyphes manquants. **Polices variables** : `axes`, `with_variation`, `with_weight` (graisse 600 de la charte), `coords` ; `fvar`, `avar`, `gvar` (tuples embarqués ou partagés, régions intermédiaires, points partagés ou propres, interpolation des points non touchés, fantômes, composites), avances par `HVAR` ou par les fantômes ; contours identiques à une instance statique de fontTools pour les deux polices de la charte ; le cache de glyphes distingue les instances. Ni bidirectionnel, ni CFF, ni variations du GPOS : voir le CHANGELOG |
| `silex-testkit` | outils de test maison (jamais embarqués) : générateur SplitMix64 à graine rejouable (`SILEX_SEED`), FNV-1a 64, images PGM/PPM en texte, comparaison aux références de `tests/ref/` |

Le jeu d'icônes d'origine de Silex est dans `icons/` (dossier, fichier, terminal, réglages, réseau, fermer, réduire, agrandir, recherche) : des SVG dessinés pour Silex sur la grille de 48 unités d'IconPark, trait de 4, coins à pans, avec les quatre couleurs gabarits (A `black`, B `#2F88FF`, C `white`, D `#43CCF8`) ; aucun dessin tiers n'y est recopié. La ligne de référence `tests/ref/text_lines.pgm` montre les deux polices de la charte rendues (20, 14 et 13 px). Les planches de référence `tests/ref/icons_*.ppm` les montrent à 48 px (Étincelle sombre), 24 px (Malachite clair) et 16 px en forme trait.

### Écritures prises en charge

La mise en forme est maison (aucune dépendance tierce, ni `harfrust` ni `unicode-bidi`) et avance par paliers : **palier 1** (fait) latin, grec et cyrillique avec marques combinantes et ligatures obligatoires ; palier 2, bidirectionnel UAX #9 ; palier 3, arabe (formes contextuelles). **Les écritures indiennes (dévanagari…), le thaï et les autres écritures complexes sont hors de l'étape 6** : leurs caractères s'affichent glyphe par glyphe, sans réordonnancement ni formes conjointes. Les règles de coupure des lignes sont simples et documentées dans `paragraph.rs` (pas toute l'UAX 14) ; les grappes sont « base + marques combinantes + U+200D » (pas toute l'UAX 29).

### Données Unicode

`third_party/unicode/` contient les fichiers officiels de la base de caractères **Unicode 18.0.0** (`DerivedGeneralCategory.txt`), sous la licence Unicode V3 (`third_party/unicode/LICENSE`). `crates/silex-text/build.rs` en tire à la construction des tables compactes (débuts de plages empaquetés sur 32 bits, recherche dichotomique) ; rien de généré n'est versionné.

## Vérifier

```sh
ui/check.sh            # fmt --check, clippy -D warnings, tests (dont silex-theme --features system), Miri
ui/check.sh --no-miri  # sans Miri, pour itérer
```

Le script borne la compilation à 8 tâches (`CARGO_BUILD_JOBS`). Il lance Miri avec `-Zmiri-disable-isolation`, parce que les tests d'images lisent `tests/ref/`.

## Mesurer

```sh
cargo test --release -p silex-raster --test bench -- --ignored --nocapture --test-threads 1
```

Mesures d'un fil (hôte, 1920 × 1080, 0.4.0) : aplat plein écran 0,18 ms ; fenêtre type 1040 × 720 avec strate, pans, contour et 40 contrôles 0,21 ms ; copie de bloc plein écran 0,33 ms ; 8 000 glyphes 9 × 13 teintés 2,3 ms ; étoile anticrénelée de 1 000 px 0,48 ms ; masque d'icône 48 × 48 (64 côtés) 4 µs. Budget de l'architecture : fenêtre pleine en texte dense < 6 ms sur un fil.

```sh
cargo test --release -p silex-icons --test bench -- --ignored --nocapture
```

```sh
cargo test --release -p silex-text --test bench -- --ignored --nocapture
```

Polices (hôte, un fil, 0.11.0) : ouverture vérifiée d'Atkinson Hyperlegible Next 0,6 µs, de JetBrains Mono 1,0 µs ; contours de tous les glyphes 0,15 ms (392) et 0,39 ms (1 179) ; crénage GPOS d'Atkinson environ 50 ns par paire. Écran 1080p de 8 000 glyphes à 14 px (80 lignes de 100, avances, crénage, positions sous le pixel, cache de 1 Mio) : 3,8 ms cache froid et 3,0 ms cache chaud en Atkinson, 3,1 ms et 2,7 ms en JetBrains Mono ; budget de l'architecture : fenêtre de texte dense < 6 ms sur un fil (estimation du brouillon : 2,5 ms).

Icônes (hôte, un fil, 0.9.0) : lecture SVG des 9 icônes 31 µs ; atlas de 2 459 octets vérifié en 2,7 µs ; rendu froid des 9 icônes 0,19 ms à 24 px, 0,32 ms à 48 px, 0,42 ms à 64 px ; 100 icônes de 24 px posées depuis le cache 74 µs.

Graisse 600 et mise en page (hôte chargé par un autre travail, un fil, 0.13.0) : écran de 8 000 glyphes d'Atkinson à 14 px, 5,2 ms froid et 4,3 ms chaud à 400, 5,3 ms et 4,5 ms à 600 ; paragraphe de 8 000 caractères mis en forme et coupé à 1 900 px : 2,8 ms.

## Règles

- `#![forbid(unsafe_code)]` dans chaque crate (et `unsafe_code = "forbid"` dans les lints de l'espace) ; un `unsafe` futur devra être isolé dans un module dédié et justifié bloc par bloc.
- `#![no_std]` + `alloc` pour tout ce qui sera embarqué ; `std` seulement dans les tests et dans `silex-testkit`.
- Entrées hostiles : toute valeur donne un résultat défini, jamais de panique ; les tests tournent avec les vérifications de débordement.
- Images de référence : `SILEX_BLESS=1 cargo test` les régénère dans `tests/ref/` ; une différence écrit l'image obtenue dans `target/raster-diff/`. Les relire avant de les verser.
