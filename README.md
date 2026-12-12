# Jaspe

**Jaspe est la boîte à outils graphique de [Silex](https://github.com/silex-forge/silex), rendue sur le processeur, et son système de design.**

Silex est un système d'exploitation écrit en Rust. Il est découpé en huit projets qui portent des noms de pierres : **Silex** (le système), **Basalte** (le noyau), **Galet** (le chargeur de démarrage UEFI), **Jaspe** (ce dépôt), **Pyrite** (le compilateur Rust), **Géode** (les applications), **Ardoise** (le système de fichiers) et **Obsidienne** (le coffre de mots de passe) ; le terminal, **rustty**, est un projet à part qui réutilisera les widgets de Jaspe. Le jaspe est une pierre de la famille du silex, qu'on taille et qu'on polit pour l'ornement. La direction artistique s'appelle d'ailleurs « pierre taillée » : surfaces opaques, coins à pans à 45°, strates, icônes trichromes.

Jaspe fournit au bureau de Silex sa géométrie, son rastériseur, son texte, ses icônes et ses jetons de thème. Le compositeur, la session et les applications du bureau restent dans Silex et s'appuieront sur ces crates.

**État : 0.32.0, crates pures en cours.** Toutes les crates sont `no_std` + `alloc` et sans `unsafe` (`#![forbid(unsafe_code)]`). Aucune n'a de dépendance tierce. Elles sont testées sur la machine de travail (tests unitaires, tests de propriétés, entrées hostiles, images de référence, Miri) avant tout noyau ni compositeur.

## Aperçu

Une fenêtre de gestionnaire de fichiers, rendue par Jaspe seul, sur le processeur, sans fenêtre ni bibliothèque : barre d'outils, liste d'un milliard de fichiers (seules les rangées visibles sont lues), panneau de réglages dans une zone de défilement (champ, cases, segment, boutons), et le menu contextuel de la liste avec son sous-menu. À gauche en clair, à droite en sombre et de droite à gauche. Premier passage et rendu entier en 1,8 ms sur un fil.

<p>
<img src="design/captures/vitrine/vitrine-clair.png" alt="Gestionnaire de fichiers en thème clair : barre d'outils, liste de fichiers, panneau de partage, menu contextuel ouvert sur la liste avec le sous-menu Ouvrir avec" width="49%">
<img src="design/captures/vitrine/vitrine-sombre-rtl.png" alt="La même fenêtre en thème sombre, de droite à gauche, menus en miroir" width="49%">
</p>

Chaque widget est vérifié dans tous ses états, dans les deux thèmes (planches de `design/captures/widgets/`, empreintes dans `tests/ref/`) :

<p>
<img src="design/captures/widgets/boutons-cases-segments-clair.png" alt="Boutons, cases et segments en thème clair" width="49%">
<img src="design/captures/widgets/boutons-cases-segments-sombre.png" alt="Boutons, cases et segments en thème sombre" width="49%">
<img src="design/captures/widgets/barre-outils-clair.png" alt="Barre d'outils en thème clair : repos, survol, appui, focus, inactive, droite-à-gauche" width="49%">
<img src="design/captures/widgets/barre-outils-sombre.png" alt="Barre d'outils en thème sombre" width="49%">
<img src="design/captures/widgets/menus-clair.png" alt="Menus en thème clair : ouvert au clavier, survolé, avec un sous-menu, de droite à gauche" width="49%">
<img src="design/captures/widgets/menus-sombre.png" alt="Menus en thème sombre" width="49%">
<img src="design/captures/widgets/defilement-clair.png" alt="Zones de défilement en thème clair : repos, poignée survolée, saisie, focus au clavier, de droite à gauche, un milliard de lignes virtuelles" width="49%">
<img src="design/captures/widgets/defilement-sombre.png" alt="Zones de défilement en thème sombre" width="49%">
</p>

Le menu de démarrage de Galet (`jaspe-boot`, profil sans moteur de polices), avec ses icônes de tête : le logo de Silex (un seul fichier, `design/logo/silex.svg`, validé le 2026-12-11, révisable, charte § 5.7) devant les entrées Silex, « autre système » devant Windows :

<p>
<img src="design/captures/galet/menu-demarrage-icones-clair.png" alt="Menu de démarrage en thème clair : logo de Silex devant les deux entrées Silex, icône d'ordinateur devant Windows Boot Manager, console UEFI sans icône mais alignée" width="49%">
<img src="design/captures/galet/menu-demarrage-icones-sombre.png" alt="Le même menu en thème sombre" width="49%">
</p>

## Essayer

Il faut Rust 1.96 (la chaîne est fixée par `rust-toolchain.toml`).

```sh
cargo run --release -p jaspe-widgets --example vitrine -- vitrine.ppm                 # clair
cargo run --release -p jaspe-widgets --example vitrine -- vitrine.ppm --sombre --rtl  # sombre, de droite à gauche
cargo run --release -p jaspe-widgets --example vitrine -- vitrine.ppm --menu          # avec le menu contextuel
python3 -I design/outils/ppm_vers_png.py vitrine.ppm vitrine.png
```

L'exemple écrit une image PPM (lisible par la plupart des visionneuses) ; le script la convertit en PNG sans dépendance. Les planches de tous les widgets se refont avec `JASPE_BLESS=1 cargo test -p jaspe-widgets` (images dans `target/raster-diff/`).

## État, crate par crate

| Crate | Ce qui est fait | Ce qui n'est pas fait |
|---|---|---|
| `jaspe-geom` | Géométrie entière en pixels physiques : `Point`, `Size`, `Rect` demi-ouvert, miroir. Virgule fixe **24.8** (`Fixed`, `PointF`). Plages de rangée et rectangles à pans à 45° en escalier exact (`Span`, `PanRect`). Région de dégâts bornée à 16 rectangles (`Region`), échelle entière (`Scale`), sens de lecture (`Dir`) et budget de travail compté de toute la boîte (`Work`, `Exhausted`), descendus ici en 0.33.0 pour le profil de démarrage. Arithmétique saturée (`Fixed::round` compris). | — (`Edges` logiques vivent dans `jaspe-layout`). |
| `jaspe-raster` | `Canvas` sur un tampon BGRA/BGRX emprunté (pas et hauteur vérifiés, 16 384 px de côté au plus), rognage rectangle ou à pans. Aplats, pans, contours, strate, masques A8 teintés, copie de bloc, pose d'images prémultipliées. Polygones anticrénelés par couverture exacte (non nul, pair-impair, rendu par tuiles identique au rendu entier), courbes de Bézier aplaties en entiers, traits (jointures, bouts). Mélange des bords en sRGB encodé, **tranché par la mesure** : même graisse perçue dans les deux thèmes (1,03 et 0,97 de la géométrie, contre 1,19 et 0,80 en linéaire ; voir `docs/architecture.md`, « Gamma du texte », et `design/captures/texte/`). | Pas de rendu en bandes sur plusieurs fils. |
| `jaspe-display` | **Liste d'affichage** sortie de `jaspe-ui` (0.33.0, exigence J-G2 de Galet) : `Item` (aplat, pan, contour à pans, strate, texte, icône, rognages emboîtés, effets réservés), `DisplayList` bornée à 256 éléments sans allocation en régime établi, `ClipStack` (8 rognages emboîtés), `TextId`. `draw` dessine les formes par `jaspe-raster` et confie textes et icônes à un `Painter` (la crate ne connaît ni police, ni atlas, ni cache) ; `bounds` donne les pixels touchés, d'où les dégâts. | — |
| `jaspe-svg-subset` | Lecteur durci du sous-ensemble SVG des icônes, utilisé à la construction : `svg`, `g`, `path` (toutes les commandes), `rect` (coins arrondis `rx`/`ry` compris), `circle`, `ellipse`, `line`, `polyline`, `polygon`, transformations. Les quatre couleurs gabarits d'IconPark donnent les emplacements A à D ; `parse_literal` lit à la place des couleurs littérales (au plus 16), pour les logos. Tout le reste est refusé avec son décalage. `clip-rule` est vérifié et sans effet (pas de `clipPath`). Entrée, profondeur, éléments, couches et sommets sont bornés. | `clipPath`, `mask`, dégradés, texte : hors du sous-ensemble, refusés. |
| `jaspe-theme` | Jetons de `design/tokens.toml` lus à la compilation (`build.rs`, lecteur TOML réduit) : `Scheme`, `Theme`, `AppPalette` typée, jetons de couleur nommés (`Token`, lus dans une palette par `AppPalette::get`), échelle typographique (`font`), mesures entières. `cadre_systeme` n'existe que dans `SystemPalette` (fonctionnalité `system`). Les contrastes WCAG AA de la charte sont vérifiés par les tests. | Binaire `.tokens` chargé à l'exécution, changement de thème à chaud. |
| `jaspe-icons` | Atlas binaire compact (`encode` à la construction, `Atlas::parse` qui vérifie tout au chargement). Rendu aux tailles de la charte (16, 24, 32, 48, 64, × 1 ou × 2), trait ramené à des pixels entiers, segments alignés sur la grille. Quatre emplacements de couleur recolorables (rendu trichrome `icone_encre`, `icone_1`, `icone_2`, `icone_3`), forme « trait » ; dessin aux couleurs littérales gardées (les logos). Poids par plan (`planes`) pré-calculables à la construction et teints sans allocation ni rastériseur (`draw_planes`, identique au pixel). Logos des pierres (`render_logo`, `logo_planes`) : rendu fidèle au fichier, tailles libres de 1 à 256 px. Cache borné en octets. | Masques pré-rastérisés dans l'atlas. Rendu à budget de travail compté, sans horloge (`MAX_RENDER_WORK`, `logo_planes_within`) : un dessin trop coûteux rend `IconError::TooComplex` (0.41.6). |
| `jaspe-iconpark` | Atlas des icônes **IconPark** de `assets/icons/iconpark/`, compilé par `build.rs` avec `jaspe-svg-subset` et `jaspe-icons` : les **73** icônes. Avant l'encodage, `derive.rs` applique les retouches de `design/outils/retouches.toml` puis la règle du cœur de la charte (§ 5.2) : les 16 icônes que la charte veut trichromes portent corps, traits et cœur. Planches de référence aux tailles de la charte dans les deux thèmes (`design/captures/icones/`). La construction échoue si un dessin est refusé. | — |
| `jaspe-text` | Lecture durcie des polices TrueType (`cmap`, `head`, `hhea`, `hmtx`, `maxp`, `loca`, `glyf`, `kern`, GPOS). Contours, rastérisation en masques à quatre positions sous le pixel. Cache de glyphes **par fil, borné à 1 Mio**. Polices variables (`fvar`, `avar`, `gvar`, `HVAR`, graisse 600). Mise en forme maison, palier 1 : latin, grec et cyrillique (GSUB, marques GPOS, crénage variable par le magasin de `GDEF`, repli sur une pile de polices, règles de la charte 3.3). **Bidirectionnel UAX #9** maison (`bidi`) : niveaux explicites, isolats, crochets, profondeur 125, 100 % de `BidiTest.txt` et `BidiCharacterTest.txt` (Unicode 18.0.0). Budget de travail par appel (`Work`, erreur typée `Exhausted`) : mise en forme et mise en page linéaires en la taille du texte, prouvées par compteur. Paragraphes : coupure par mots, élision, remise en page sans nouvelle mise en forme (`Paragraph::rewrap`), caches de mise en forme gardés d'un texte à l'autre (`ShapeCache`), alignements selon le sens, ordre visuel, curseur, test de position et sélection (`selection`) en texte mixte ; déplacement visuel du curseur aux flèches (`move_visual`) et curseur double aux frontières de sens (`carets`). Dessin refusé (`FontsMismatch`) avec une autre pile de polices que celle de la mise en forme (`Font::fingerprint`). Polices et paragraphes `Send + Sync` (rendu en bandes sur plusieurs fils). | **Arabe** (palier 3). Coupure de lignes UAX 14 complète, CFF/CFF2, variations des placements et des marques GPOS, `MVAR`. Écritures indiennes hors périmètre. |
| `jaspe-atlas`, `jaspe-atlas-build` | **Atlas de glyphes pré-rendus** (0.34.0, exigence J-G3 de Galet) : le texte sans moteur de polices. À la construction, `jaspe-atlas-build` interroge `jaspe-text` pour un jeu de caractères et des faces déclarés (`crates/jaspe-atlas/build.rs` : ASCII, Latin-1, `Œ œ Ÿ`, ponctuation typographique, espaces fines, contrôles ; corps 14 px en 400 et 600, titre 16 px en 600) et écrit la source Rust des tables (avances et crénage en unités, paires de classes, masques A8 compressés par plages), que `Atlas::check`, évaluée **à la compilation**, vérifie : rien n'est analysé à l'exécution, les accès restent bornés même sur un atlas hostile. `Paragraph` reprend la mise en page du moteur (coupures, paragraphes durs, élision, lignes de base, avances) : **identique au moteur** sur le jeu de caractères (propriété sur 400 textes tirés au hasard), chaque glyphe identique au pixel, placé à moins d'un demi-pixel (le moteur pose au quart de pixel). 211 glyphes, 73 717 o de données. | Bidirectionnel, ligatures et marques combinantes (le moteur les garde) ; latin étendu A (la police n'en a qu'une partie), grec, cyrillique ; `µ ‐ ‛ ′ ″ �` absents de la police. |
| `jaspe-boot` | **Menu de démarrage de Galet** sur la vraie boîte à outils (0.35.0) : panneau à pans, titre, `List` des entrées, ligne d'aide ou compte à rebours ; touches UEFI (`Key::from_uefi`), `tick` par seconde, `Action::Boot` ou `Action::Console` ; rendu des seuls dégâts dans un tampon arrière recopié au format du GOP (`Bgrx`, `Rgbx`) dans le tampon d'image de Galet, avec son pas. Texte par l'**atlas pré-rendu** (fonctionnalité `atlas`, le profil de Galet : **174 592 o** en UEFI, plafond 176 640 o vérifié à chaque `check.sh`) ou par le moteur (`engine`). Hors du texte, image identique au bit dans les deux sources. Flèches qui bouclent sur demande (`set_wrap`, 0.37.0). **Icônes de tête** (`with_icons`, 0.38.0) : jeu fermé pré-rendu à la construction depuis ses fichiers SVG (logo de Silex lu dans `design/logo/silex.svg`, « autre système » d'IconPark). | Choix à la souris. Mémoire refusée pour le tampon arrière : `BootError::Memory`, jamais l'arrêt du chargeur (0.41.5) ; écran de plus de 2 048 px de côté : `BootError::Size` ; dans les deux cas Galet passe à son menu en texte. |
| `jaspe-layout` | Arbre de mise en page borné (65 536 nœuds, 64 niveaux, identifiants générationnels, erreurs typées) : piles horizontales et verticales, grille à colonnes égales, superposition, feuilles fixes ou mesurées. Tailles intrinsèques, fixes ou pondérées (`Fill`), minimums et maximums, rétrécissement proportionnel, marges et écarts en jetons, alignements, justification, défilement, repli (`collapsed`) et **délestage** des derniers enfants d'une pile trop étroite (`Shed`, pour les menus de débordement), taille naturelle d'une surface flottante (`compute_fit`). API en début et fin, **miroir droite-à-gauche exact** sans recalcul. **Calcul incrémental** prouvé par compteur (`Stats`) ; travail linéaire compté dans le `Work` de `jaspe-text`, erreur `Exhausted` sans rien garder de partiel. Texte multi-ligne mesuré par `Paragraph::with_work` (`text::TextMeasure`). Placement de haut en bas sans allocation (`place_child`, `viewport_at`). Virgule fixe 24.8. Sans sa fonctionnalité `text` (par défaut), aucun moteur de polices. | Grilles à pistes de tailles différentes, enfants sur plusieurs cellules. |
| `jaspe-ui` | Arbre **retenu** des widgets sur l'arbre de `jaspe-layout` : `WidgetId` générationnel, trait `Widget` (rôle, focus, événements, dessin en liste d'affichage, textes possédés). Événements : pointeur au widget interactif le plus haut, **capture** de la pression au relâchement (annulée par `PointerCancel` à la perte du focus de la fenêtre ou à la désactivation), molette du plus profond vers ses ancêtres puis zone défilante, clavier au focalisé puis à ses ancêtres ; **Tab/Maj+Tab** dans l'ordre de l'arbre (le même en droite-à-gauche), inactifs sautés, widget focalisé au clavier révélé dans ses zones défilantes ; **focus itinérant** (`Widget::roving`) : un groupe est un seul arrêt de tabulation qui retient son dernier membre, parcouru aux flèches de son axe (en miroir en droite-à-gauche), Début et Fin. États repos, survol, pressé, focus (anneau seulement au clavier), inactif hérité. **Invalidation fine** : une liste d'affichage par widget, comparée élément par élément ; dégâts = ancienne et nouvelle emprise du seul widget changé (prouvé : le survol d'un bouton n'abîme que son rectangle). Magasin des textes (mise en forme mesurée et mise en forme dessinée gardées à part, comptées) ; emprise d'un texte = son encre réelle, à laquelle le rendu le rogne. Propriété : l'écran tenu par les dégâts est, au pixel, le rendu d'une interface neuve, budgets épuisés compris. Budget par défaut d'une image : mise en page, 1 024 pas par widget et 256 par octet de texte (une étiquette de 64 Kio en prend 12 %) ; budget épuisé : l'image d'avant reste, puis les textes trop longs sont dessinés tronqués et comptés (`Ui::truncated_texts`) plutôt que de laisser la fenêtre vide. Rendu des seuls dégâts par `jaspe-raster` avec les jetons de `jaspe-theme`, en bandes sur plusieurs fils (`&self`). **Défilement exposé aux widgets** (`Scroll` : axe, vue, contenu et décalage sur 64 bits ; `PaintCx::scroll`, `EventCx::scroll` et `scroll_to`, `Ui::scroll` et `set_scroll`) : une zone se redessine quand son décalage change, un décalage demandé avant la mise en page est gardé puis borné. **Couches flottantes** (`open_layer`) : menus posés contre un widget, un rectangle ou un point, retournés et gardés dans la fenêtre, dessinés au-dessus et servis en premier, pointeur et Tab confinés, fermés par Échap, un clic dehors, un widget ou la perte du focus, focus rendu à l'ouvreur ; widgets cachés (`set_hidden`) ou délestés (`shed`). Arbre sémantique `ui-tree:`. **Source du texte** au choix par fonctionnalité Cargo : moteur de polices (`engine`, par défaut) ou atlas pré-rendu (`atlas`, profil de démarrage), derrière les mêmes `Fonts`, `Paragraph` et `GlyphCache` ; le dessin des icônes n'est embarqué que si l'application pose un atlas d'icônes (`set_atlas`). Budgets : `Work` par image et par événement, 65 536 widgets, 256 éléments par widget ; **aucune allocation en régime établi** (compteurs `allocations`, `shaped`). | Infobulles (les couches les porteront), copie de bloc au défilement (attend le compositeur), glisser-déposer. Un texte du magasin appartient à un seul widget, le premier qui le dessine ; le dessin d'un autre est refusé et compté par `Ui::missing_texts` (0.41.4). |
| `jaspe-widgets` | Sur `jaspe-ui`, aux mesures et jetons de la charte (6) : `Label` (passe à la ligne) ; `Button` normal, principal, danger, destructif, barre d'outils, en formes normale (32 px), compacte (24), avec icône, icône seule (32 et 24), large (pleine largeur, passe à la ligne), 64 à 320 px, élidé au-delà ; `CheckBox` (toute la rangée est la cible) ; `Switch`, segment à deux options (charte 14), largeur fixe ; `TextField` d'une ligne (avec le moteur de polices seulement) : curseur visuel et double aux frontières de sens, flèches visuelles dans un texte mêlé, sélection en morceaux, effacement par grappe, défilement qui garde le curseur visible, presse-papiers abstrait lu jusqu'à la borne du champ seulement, taille bornée, indice, erreur ; `List` virtualisée (un milliard de rangées : une vue de textes réutilisés ; défilement sur 64 bits, la dernière rangée atteinte), choix au clavier (flèches qui bouclent sur demande, `set_wrap`), à la souris et à la molette, et sa `ScrollBar` (poignée saisie, clic dans la piste) ; **`ScrollArea`**, zone de défilement verticale sur des enfants (gouttière stable de 12 px, défilement par le cœur) ou sur un contenu virtuel de hauteur 64 bits (`VirtualContent` : un milliard de lignes, décalage entier, sans dérive) : molette (passée à la zone englobante au bout), flèches, pages, Début et Fin, glisser de la poignée, clic dans la piste, barre à gauche en droite-à-gauche ; `Toolbar`, barre d'outils de 44 px à un seul arrêt de tabulation (boutons d'outil sans fond au repos, flèches de sens inversées en droite-à-gauche, `Separator`, place extensible ; trop étroite, ses derniers outils passent dans un **menu de débordement**) ; **`Menu`** et menu contextuel (éléments à icône, raccourci affiché, sous-menu, destructif, inactif, séparateur ; groupe clavier vertical qui boucle ; sous-menus ouverts et fermés aux flèches du sens de lecture). Navigation complète au clavier, cibles de 24 px au moins (la barre de 12 px a l'équivalent clavier et molette). Planches dans les deux thèmes (`design/captures/widgets/`, écarts à la maquette justifiés). | Les autres widgets d'É6 7.5 (compteur, curseur, jauge, tableau, onglets, infobulles, dialogue…), barre de défilement horizontale, cases et choix exclusifs dans les menus, clignotement du curseur, méthodes de saisie. |
| `jaspe-testkit` | Outils de test maison, jamais embarqués : SplitMix64 à graine rejouable (`JASPE_SEED`), FNV-1a 64, images PGM/PPM en texte (et binaires pour les planches), comparaison aux références de `tests/ref/` (texte, ou empreinte FNV-1a pour les grandes planches), ou à une bande de rangées seulement (`assert_reference_rows`, pour Miri). | — |

**Pas encore commencé** : le rendu sans fenêtre pour les tests (`jaspe-ui-headless`) et la galerie. Le **compositeur** est un binaire de Silex et attend le protocole d'affichage du système. Le chargeur de démarrage Galet dessinera avec Jaspe : **la vraie boîte à outils** (mise en page, cœur d'interface, liste, étiquettes) avec l'atlas de glyphes pré-rendus, sans moteur de polices, dans `jaspe-boot` (174 592 o, plafond vérifié à chaque vérification et en intégration continue) ; `docs/design/galet.md` donne les poids, l'interface que Galet appelle et ce que son écrivain doit faire ; `cargo run --release -p jaspe-boot --no-default-features --features atlas --example menu-demarrage -- menu.ppm` en montre le rendu. Les effets visuels futurs (transparence, flou, élévation, micro-effets 3D) sont conçus et leur place réservée dans `docs/design/effets.md`. La conception est décrite dans `docs/architecture.md` et le découpage dans `docs/plans.md`. Les décisions et les questions restantes sont dans `docs/questions-ouvertes.md`.

La mise en forme du texte est maison et avance par paliers : latin, grec et cyrillique (fait), bidirectionnel UAX #9 (fait), puis arabe. Aucune bibliothèque tierce (`harfrust`, `unicode-bidi`…) n'est embarquée. Les écritures indiennes, le thaï et les autres écritures complexes s'affichent glyphe par glyphe, sans réordonnancement.

## Dépôt

| Chemin | Contenu |
|---|---|
| `crates/` | Les crates `jaspe-*`. |
| `design/` | La charte (`charte.md`), les jetons (`tokens.toml`) et les maquettes HTML (`mockups/`, reconstruites par `python3 -I design/mockups/construire.py`). Voir `design/README.md`. `design/outils/` : sources des jetons et leur dérivation (`sources.toml`, `dimensions.toml`, `construire.py`), régénération de toutes les références d'une commande (`regenerer-references.sh`, ou `regenerer-logos.sh` pour les seuls logos), retouches déclarées des icônes (`retouches.toml`) et `ppm_vers_png.py`. `design/captures/` : planches produites par les tests (icônes aux tailles de la charte, widgets dans leurs états). |
| `assets/fonts/` | Atkinson Hyperlegible Next et JetBrains Mono (polices variables). |
| `assets/icons/iconpark/` | Les 73 SVG IconPark choisis par la charte, intacts. |
| `icons/` | Neuf icônes de test dessinées à la main (dossier, fichier, terminal, réglages, réseau, fermer, réduire, agrandir, recherche), sur la grille d'IconPark. Elles servent aux tests de `jaspe-icons`. |
| `tests/ref/` | Les images de référence (PGM/PPM en texte), relues à l'œil, et les empreintes FNV-1a des grandes planches (`.fnv`, l'image va dans `target/raster-diff/` sous `JASPE_BLESS=1`). |
| `third_party/unicode/` | Données de la base Unicode 18.0.0 lues par `jaspe-text/build.rs` (catégories, classes bidirectionnelles, miroirs, crochets). Les fichiers de conformité du bidirectionnel (15 Mo) ne sont pas versés : `recuperer-tests-bidi.sh` les met dans `tests/` (ignoré par Git) et vérifie leurs sommes ; `check.sh` le lance. |
| `docs/` | Architecture, plans, questions ouvertes. |
| `essais/` | Essais qui ne peuvent pas vivre dans l'espace de travail, lancés par `check.sh`. `memoire-boot/` : un allocateur global qui refuse (du code `unsafe`, interdit dans l'espace de travail) prouve que `BootMenu::new` rend `BootError::Memory` au lieu d'arrêter le chargeur (0.41.5). Rien n'en est embarqué. |
| `outils/` | La porte de qualité hors de `check.sh` : `aucun_c.py` (Rust seul), `miri-ignores.txt` (tests ignorés sous Miri, relus), `muter.sh` et `bilan-mutations.sh` (campagnes de mutations), `essais-porte.sh` (la porte mise devant les défauts qu'elle doit arrêter), `lecture_bornee.rs` (la seule façon de lire un fichier ou un dossier dans un script de construction : fichier ordinaire, taille bornée avant la lecture ; `check.sh` refuse toute lecture directe, 0.41.6). |

## Vérifier

```sh
./check.sh             # essais de la porte, aucun C, fmt --check, clippy -D warnings, tests (dont jaspe-theme --features system), Miri
./check.sh --no-miri   # sans Miri, pour itérer
./check.sh --miri-only # Miri seul
```

La chaîne stable vient de `rust-toolchain.toml` (1.96.0, avec rustfmt et clippy). Miri passe par la chaîne nocturne figée `nightly-2026-12-06` (variable `MIRI_TOOLCHAIN`). Si elle n'est pas installée, l'étape est sautée :

```sh
rustup toolchain install nightly-2026-12-06 --component miri rust-src
```

Le script borne la compilation à 8 tâches (`CARGO_BUILD_JOBS`). Il lance Miri avec `-Zmiri-disable-isolation`, parce que les tests d'images lisent `tests/ref/`. Miri n'interprète que sur un fil : après une compilation commune, chaque test passe dans son propre processus, 8 à la fois (`MIRI_JOBS`), et les plus lents sont affichés. Chaque test est chronométré en temps de processeur (indépendant de la charge de la machine) : au-delà de 150 s (`MIRI_MAX_SECS`), le passage échoue même si tout est vert, pour que la dérive se voie avant de pousser ; un test lourd s'allège alors sous `cfg(miri)` sans perdre de chemin (moins de cas, des bandes d'image de référence au lieu de l'image entière). `MIRI_SHARD=k/n` ne lance que la k-ième tranche sur n (tests distribués tour à tour). L'intégration continue (`.github/workflows/ci.yml`) lance les mêmes étapes, Miri en six tranches parallèles de 20 minutes au plus, plafond de 300 s par test (les exécuteurs vont environ deux fois moins vite).

**Rust seul.** `outils/aucun_c.py` (lancé par `check.sh`, pour l'hôte et pour `x86_64-unknown-uefi`, sur l'espace de travail, sur le banc `mesures/galet/` et sur l'essai `essais/memoire-boot/`) échoue si `cargo tree` contient une crate `*-sys`, `cc`, `cmake`, `bindgen` ou `pkg-config` (dépendances normales, de construction et de test), si un paquet déclare `links`, si un script de construction lance un processus ou demande une liaison native, si une crate locale contient une source C, C++ ou assembleur, et aussi si `cargo tree` échoue ou ne rend rien : un contrôle qui n'a rien regardé n'est pas vert.

**Miri : vert veut dire « a tourné et réussi ».** Chaque test laisse un résultat dans l'une de trois classes : vert (un test passé), ignoré, en échec (un test que le filtre ne trouve pas en fait partie). Le bilan les donne à part (« 552 verts, 56 ignorés (comptés à part, jamais verts), 0 en échec, sur 608 »), nomme les ignorés, et échoue si l'un d'eux n'est pas inscrit, avec sa raison, dans `outils/miri-ignores.txt`.

**Mutations.** `outils/muter.sh <nom> <fichier> <expression perl> <arguments de cargo test>` construit le mutant (`cargo test --no-run`) puis lance les tests, en deux étapes : `TUÉE` seulement si un test nommé échoue sur un mutant construit ; `NE COMPILE PAS`, `NON APPLIQUÉE` et `INDÉTERMINÉE` (délai, mémoire, disque, sortie sans bilan) sont des verdicts à part. `outils/bilan-mutations.sh <journal>` compte chaque classe et ne rend 0 que si tous les mutants sont tués.

**La porte se contrôle.** `outils/essais-porte.sh` (lancé en tête de `check.sh`, quelques secondes) met chaque garde devant le défaut qu'elle doit arrêter : sept espaces de travail jetables pour « aucun C » (crate `-sys`, `cc` en dépendance de construction, `cmake` pour la seule cible UEFI, `build.rs` qui lance `cc` sans la crate, source `.c`, `links`, `cargo tree` en échec ou muet), un faux `cargo` pour Miri (test ignoré inscrit ou non, test introuvable) et pour les mutations (les cinq verdicts, le bilan).

Images de référence : `JASPE_BLESS=1 cargo test` les régénère. Une différence écrit l'image obtenue dans `target/raster-diff/`. Il faut les relire avant de les verser.

## Mesurer

```sh
cargo test --release -p jaspe-raster --test bench -- --ignored --nocapture --test-threads 1
cargo test --release -p jaspe-icons --test bench -- --ignored --nocapture
cargo test --release -p jaspe-text --test bench -- --ignored --nocapture
cargo test --release -p jaspe-widgets --test bench -- --ignored --nocapture
```

Mesures sur un fil, sur l'hôte, en 1920 × 1080 :

- **Rastériseur** : aplat plein écran 0,18 ms ; fenêtre type avec strate, pans et 40 contrôles 0,21 ms ; copie de bloc plein écran 0,33 ms ; 8 000 glyphes teintés 2,3 ms.
- **Texte** : écran de 8 000 glyphes à 14 px, 3,8 ms cache froid et 3,0 ms cache chaud (Atkinson, graisse 400) ; paragraphe de 8 000 caractères mis en forme et coupé, 1,5 ms ; cas nominal (8 000 caractères de français, 600 px, graisses 400 et 600), 1,3 ms de temps processeur, 24 pas comptés par octet.
- **Mise en page** : 10 001 nœuds (100 rangées de 99 feuilles) construits en 0,5 ms et calculés entiers en 1,7 ms de plus ; une feuille changée en 0,02 ms, rien de changé en moins d'1 µs ; 200 paragraphes (53 Ko de français) dans une colonne de 600 px, 31 ms au mieux sur une machine chargée (la mise en forme du texte domine), un texte changé en 0,05 ms.
- **Icônes** : atlas des 9 icônes de test vérifié en 2,7 µs ; rendu froid à 24 px, 0,19 ms pour les 9.
- **Interface** (image typique : 31 widgets, 800 × 1 400, profil d'énergie « performance », meilleur de 41) : premier passage (mise en page et listes d'affichage) 0,24 ms, rendu entier 0,86 ms, passage sans changement 0,03 µs, survol d'un bouton 8 µs ; fenêtre rétrécie à 240 px puis rendue à 800 px, 68 µs. Le garde-fou de non-régression compte le travail (`first_pass_work_is_bounded`), pas le temps.

Budget de l'architecture : une fenêtre pleine de texte dense en moins de 6 ms sur un fil.

## Règles

- `#![forbid(unsafe_code)]` dans chaque crate, et `unsafe_code = "forbid"` dans les lints de l'espace de travail.
- `#![no_std]` + `alloc` pour tout ce qui sera embarqué. `std` seulement dans les tests, les scripts de construction et `jaspe-testkit`.
- Entrées hostiles : toute valeur donne un résultat défini, jamais de panique. Les tests tournent avec les vérifications de débordement.
- Aucune dépendance tierce, ni dans les crates ni dans leurs tests.

## Licences et ressources tierces

Le code, la charte, les jetons et les maquettes de Jaspe sont sous licence **MIT ou Apache-2.0**, au choix (`LICENSE-MIT`, `LICENSE-APACHE`).

Ressources tierces recopiées, détaillées dans `NOTICE` :

| Ressource | Licence | Où |
|---|---|---|
| Atkinson Hyperlegible Next 2.001 (Braille Institute of America), JetBrains Mono 2.211 (JetBrains) | SIL Open Font License 1.1 | `assets/fonts/` (textes `OFL-*.txt`, `NOTICE`) |
| IconPark (ByteDance), 73 SVG | Apache-2.0 | `assets/icons/iconpark/` (`LICENSE`, `NOTICE`) |
| Base de caractères Unicode 18.0.0 | Licence Unicode V3 | `third_party/unicode/` (`LICENSE`) |

L'atlas compilé par `jaspe-iconpark` est dérivé des dessins d'IconPark et suit donc l'Apache-2.0. Attribution à afficher dans « À propos » : « Icônes : IconPark, © ByteDance, licence Apache-2.0, modifiées par Silex. »
