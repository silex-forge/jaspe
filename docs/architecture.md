# Architecture de Jaspe (boîte à outils graphique) et du compositeur de Silex

Rédigé le 9 décembre 2026 pour l'étape 6 de Silex (le bureau), mis à jour le même jour quand la boîte à outils est devenue le projet Jaspe (crates `jaspe-*`, ce dépôt) ; le compositeur, la session et les applications restent dans Silex. Il précise la conception de l'étape 6 (`docs/design/2026-12-07-silex-etape-6-bureau.md` du dépôt de Silex, citée « É6 ») et la charte (`design/charte.md`, citée « charte ») sans les contredire ; là où elles se contredisent entre elles ou avec la conception d'ensemble, la question est posée dans `questions-ouvertes.md` (citée « Q n ») et ce document suit la décision ou la recommandation qui y est faite. Les identifiants de code sont en anglais.

Décisions reprises telles quelles : boîte à outils **à nous**, rendue **sur le processeur** (GPU plus tard, sans toucher aux widgets) ; arbre de widgets **retenu** (le mode immédiat d'É6 est abandonné en 0.20.0 : un arbre retenu garde l'identité, le focus, la capture et la liste d'affichage de chaque widget sans les reconstruire à chaque événement, et ne salit que ce qui change ; c'est ce qui rend les dégâts minimaux et le régime établi sans allocation) ; logique `no_std` + `alloc`, liaison et applications en `std` ; icônes IconPark trichromes pré-rastérisées ; thèmes par jetons (`tokens.toml`), six schémas × clair/sombre ; autorisations explicites par application et cinq quotas ; applications confinées dans `config`, `cache`, `data` ; tout localisable ; multi-fil partout où l'ordre n'est pas l'argument de sécurité.

Décisions prises depuis (Q n et D n de `questions-ouvertes.md`) : quotas modifiés pris en compte **au prochain lancement**, avec « Relancer maintenant » (Q 1) ; fond du bureau **peint par le compositeur** depuis un masque 1 bit (Q 2) ; curseur du terminal en couleur **`encre`** (Q 3) ; **8 surfaces par application** (Q 4) ; cache de glyphes **par fil, 1 Mio** (Q 5) ; cibles de **24 px minimum, 32 visé**, boutons de fenêtre **32 × 32** (Q 6) ; mise en forme du texte **maison, par paliers**, sans `harfrust` ni `unicode-bidi` embarqués (D 1) ; virgule fixe **24.8** (D 2) ; crates **`jaspe-*`** (D 3).

---

## 1. Vue d'ensemble

```
   application (std)                                  compositeur (std, de confiance)
  ┌───────────────────────────────────────┐          ┌───────────────────────────────────────┐
  │ App::ui(&mut Ui)   ← état métier       │          │ fil d'entrée   ──▶ routage, focus,      │
  │   jaspe-widgets                        │          │                    raccourcis réservés  │
  │   jaspe-ui : ids, focus, liste         │ commit   │ fils de service ─▶ canal MPSC borné     │
  │     d'affichage, dégâts, arbre         │ ───────▶ │ fil de composition : arbre des surfaces │
  │     sémantique                         │ (tampon, │   dégâts → tuiles 64×64 → réserve       │
  │   jaspe-layout   jaspe-text            │  zones)  │   → tampon de balayage → present        │
  │   jaspe-icons    jaspe-theme           │ ◀─────── │ couche système : barres de titre,       │
  │   jaspe-raster (bandes en parallèle)   │ tampon   │   puces, demandes, indicateurs          │
  │ jaspe-ui-window : protocole, anneau,   │ rendu,   │   (jaspe-ui + jaspe-widgets internes,   │
  │   Memory partagée, theme_changed       │ événem.  │    SystemPalette)                       │
  └───────────────────────────────────────┘          └───────────────────────────────────────┘
          ▲ fonts, resources, locale (Memory en lecture seule, partagées)        │ display, input
          └──────────────────────────── session ───────────────────────────────────┘ (pilotes)
```

Trois invariants guident tout le reste :

1. **Rien n'est redessiné tant que rien ne change.** Au repos : zéro réveil pour le compositeur et les applications ; une par minute pour le panneau (horloge).
2. **Un pixel est écrit par un seul fil.** Tuiles du compositeur et bandes de la boîte à outils ne se recouvrent jamais : le rendu est déterministe quel que soit le nombre de fils (mêmes sommes de contrôle sous `-smp 1` et `-smp 4`).
3. **Aucune décision ne dépend d'un octet qu'un client peut modifier.** Le compositeur copie les messages avant de les valider et ne lit les pixels d'un client que pour les composer (É6 3.4).

## 2. Les crates

Répertoires indicatifs d'É6 18 ; « hôte maintenant » = développable et testable sur la machine de travail dès aujourd'hui, sans noyau ni `std` de Silex (section 9).

| Crate | Rôle | `no_std` | `unsafe` | Dépend de | Hôte maintenant | Taille visée |
|---|---|---|---|---|---|---|
| `jaspe-geom` *(livrée)* | `Fixed` (virgule fixe 24.8, D 2), `Point`, `Size`, `Rect` (entiers, px physiques), `Edges` logiques (`start`, `end`, `top`, `bottom`), `Dir` (`Ltr`/`Rtl`, dans `jaspe-geom` depuis 0.33.0), `Work` et `Exhausted` (budget de travail, depuis 0.33.0), `PanRect` (rectangle + pan), `Region` (≤ 16 rectangles, fusion), miroir | oui | non | — | **oui** | < 800 lignes |
| `jaspe-raster` | `Canvas` sur surfaces opaques (`0xFFRRGGBB`, aucun canal alpha gardé ; seules les icônes teintées sont posées depuis des pixels prémultipliés) ; aplats, polygones à pans et leurs contours, strate, filets, masques teintés, icônes à 4 emplacements, copie de bloc ; rognage rectangle et pan ; chemins (droites, quadratiques, cubiques) par accumulation de couverture signée ; traits (fonction `build`, pour `xtask` seulement) | oui | non | `jaspe-geom` | **oui** | < 2 500 |
| `jaspe-display` *(livrée, 0.33.0)* | liste d'affichage (3.1) : `Item`, `DisplayList` bornée, `ClipStack`, `TextId` ; `draw` (formes par `jaspe-raster`, textes et icônes par un `Painter` de l'appelant, appel dynamique : un seul exemplaire du code), `bounds` (emprise, dégâts) ; sortie de `jaspe-ui` pour Galet (J-G2) ; `Pose`, `Transition` (0.42.0) : transitions déclarées, jamais jouées sur processeur ; `Item::Image`, `ImageId`, `Painter::draw_image` (0.43.0) | oui (+ `alloc`) | non | `jaspe-geom`, `jaspe-raster`, `jaspe-theme`, `jaspe-icons` (identifiants) | **oui** | < 600 |
| `jaspe-svg-subset` | lecture du sous-ensemble SVG d'IconPark en chemins + emplacement (ou couleur littérale, `parse_literal`, pour le logo de Silex) ; refuse tout élément inconnu | oui | non | `jaspe-geom` | **oui** | < 1 200 |
| `jaspe-theme` | énumération `Token` générée ; `AppPalette` (sans `cadre_systeme`), `SystemPalette` (fonction `system`), `Metrics`, `TypeScale` ; lecture du binaire `.tokens` | oui | non | — | **oui** | < 600 |
| `jaspe-icons` | lecture de l'atlas (index FNV-1a, masques RLE), cache LRU des masques et des images teintées, `Monogram` ; rendu de logo fidèle au fichier (`render_logo`, `logo_planes`, 1 à 256 px : ni facteur de trait, ni épaisseur arrondie, ni calage sur la grille) ; poids par plan (`planes`) et teinte sans allocation (`draw_planes`) pour les jeux pré-rendus ; rendu à budget de travail compté (`MAX_RENDER_WORK` : arêtes, rangées et colonnes traversées, pixels ; `IconError::TooComplex` au-delà, 0.41.6) | oui | non | `jaspe-raster` | **oui** | < 800 |
| `jaspe-text` | magasin de polices, mise en forme, bidirectionnel, coupure UAX 14, repli par caractère, glyphe manquant, troncature, cache de glyphes | oui (+ `alloc`) | non | aucune (lecteur de polices, mise en forme et bidirectionnel maison, D 1 ; tables Unicode tirées à la construction) | **oui** | < 6 000 |
| `jaspe-atlas` *(livrée, 0.34.0)* | atlas de glyphes pré-rendus (Galet, J-G3) : tables engendrées à la construction, vérifiées à la compilation (`Atlas::check` en `const`), accès bornés ; `Paragraph` mono-niveau fidèle à `jaspe_text::Paragraph` ; dessin des masques de la position 0 au pixel le plus proche | oui (+ `alloc`) | non | `jaspe-geom`, `jaspe-raster` (construction : `jaspe-atlas-build`, `jaspe-theme`) | **oui** | < 1 200 |
| `jaspe-atlas-build` *(livrée, 0.34.0, construction)* | génération de l'atlas par `jaspe-text` : correspondance des caractères, avances et crénage en unités, classes de crénage, masques compressés, source Rust | non (`std`, outil de construction) | non | `jaspe-text`, `jaspe-geom` | **oui** | < 400 |
| `jaspe-boot` *(livrée, 0.35.0)* | menu de démarrage de Galet sur `jaspe-ui` et `jaspe-widgets` : touches UEFI, compte à rebours, tampon arrière et recopie des dégâts au format du GOP ; source du texte `atlas` (Galet) ou `engine` | oui (+ `alloc`) | non | `jaspe-ui`, `jaspe-widgets`, `jaspe-raster`, `jaspe-theme`, `jaspe-icons`, `jaspe-geom` | **oui** | < 600 |
| `jaspe-layout` | piles horizontales et verticales, grille à colonnes égales, superposition ; tailles intrinsèque, fixe, remplissage pondéré ; min/max ; marges et écarts en jetons ; alignements ; défilement ; début/fin, miroir ; calcul incrémental ; texte mesuré par `jaspe-text` (fonctionnalité `text`, par défaut) | oui | non | `jaspe-geom`, `jaspe-text` (`text`), `jaspe-theme` | **oui** | < 1 900 (fait : 1 900 avec la documentation) |
| `silex-l10n` | (étape 3) catalogues, pluriels, formateurs ; ici : pseudo-langues `qps-ploc` (+40 %) et `qps-plocm` (droite à gauche) | oui | non | — | **oui** (si l'étape 3 ne l'a pas encore écrite : la partie formateurs) | — |
| `jaspe-ui` *(livrée, 0.20.0)* | `Ui` : arbre **retenu** des widgets posé sur l'arbre de `jaspe-layout` (un nœud par widget), `WidgetId` générationnel, états (survol, pression, focus et focus visible, inactif hérité), routage (pointeur au plus haut interactif, capture de la pression au relâchement, molette du plus profond vers ses ancêtres puis zone défilante, clavier au focalisé puis à ses ancêtres), Tab/Maj+Tab dans l'ordre de l'arbre, révélation au clavier, liste d'affichage par widget, comparaison et dégâts, magasin des textes (mise en forme de la mise en page et mise en forme dessinée gardées à part, encre des glyphes), arbre sémantique `ui-tree:`, rendu par dégâts et par bandes sur plusieurs fils ; défilement exposé aux widgets (`Scroll`, 0.36.0) ; source du texte `engine` (`jaspe-text`, par défaut) ou `atlas` (`jaspe-atlas`, 0.35.0) derrière les mêmes noms (`src/source/`) | oui | non | `jaspe-geom`, `jaspe-raster`, `jaspe-text` ou `jaspe-atlas`, `jaspe-layout`, `jaspe-theme`, `jaspe-icons`, `jaspe-display` | **oui** | < 5 000 (fait : 3 000 avec la documentation) |
| `jaspe-widgets` | les widgets d'É6 7.5 ; livrés en 0.21.0 : `Label`, `Button` (normal, principal, danger, destructif, barre d'outils ; compact, icône, icône seule, large), `CheckBox`, `Switch` (segment à deux options, charte 14), `TextField`, `List` (virtualisée) et sa `ScrollBar` ; 0.30.0 : `Toolbar`, `Menu` ; 0.36.0 : `ScrollArea` (enfants ou `VirtualContent` de hauteur 64 bits) ; `Launcher` (0.42.0) : grille plein écran, modèle `AppList` de l'appelant, textes des 28 tuiles créés à l'ajout (le budget par défaut de la première image les compte), effets seulement déclarés ; `Switcher` (0.43.0) : bandeau Alt-Tab, modèle `WindowList`, aperçus par `Item::Image` (crochet `Ui::set_image_draw`), un titre par case, effets seulement déclarés ; `LogoButton` (0.44.0) : bouton-logo du panneau ; `Tabs` (0.45.0) : barre d'onglets, croix, rétrécissement à 64 px puis menu de débordement | oui | non | `jaspe-ui` | **oui** | < 5 000 (fait : 2 300 pour ceux-là, documentation comprise) |
| `silex-proto-window`, `-notify`, `-netpolicy`, `-perm` | types des messages, encodage/décodage bornés, versions | oui | non | `jaspe-geom` | **oui** (codage, décodage, fuzzing) | < 800 chacune |
| `jaspe-bureau` (0.49.0) | le bureau prêt à tourner comme processus de Silex : `run(platform, setup)`, police, atlas, logos pré-rendus, premières applications dans le même processus, ouvertes par le lanceur, au démarrage (`Setup::autostart`) ou par `Session::launch` ; heure et échéance d'attente dans `Platform` (0.50.0) ; interface attendue des pilotes dans `docs/interface-bureau.md` | oui | non | `jaspe-desktop`, `jaspe-geom`, `jaspe-iconpark`, `jaspe-icons`, `jaspe-raster`, `jaspe-text`, `jaspe-theme`, `jaspe-ui`, `jaspe-vt`, `jaspe-widgets` | **oui** | < 1 000 |
| `jaspe-desktop` (0.46.0, dessin en 0.47.0) | la part de `silex-comp-core` qui ne dépend pas du protocole, côté Jaspe : `Stack` (pile des fenêtres, z-ordre, ordre d'usage, focus, cascade, déplacement et redimensionnement bornés, zones, dégâts), `Seat` (routage du clavier et du pointeur, saisies, surfaces modales, raccourcis globaux par `GlobalKeys`, jamais livrés) et `Desktop` (composition du fond, des fenêtres décorées, du panneau, du lanceur et du sélecteur dans un tampon arrière, présenté zone abîmée par zone abîmée à un `Screen` abstrait ; depuis 0.48.0, `Session` et les traits `Platform`, `Shell`, `Client` qui bornent le bureau, `Devices` qui traduit les usages HID et les déplacements des pilotes, le curseur du pointeur ; une interface `jaspe-ui` par surface du système, non opaque pour les décorations et le sélecteur ; tampon client par fenêtre, que le protocole remplacera par la mémoire partagée de l'application) ; l'automate des demandes et les séries restent à `silex-comp-core` | oui | non | `jaspe-geom`, `jaspe-icons`, `jaspe-raster`, `jaspe-theme`, `jaspe-ui`, `jaspe-widgets` | **oui** | < 3 000 |
| `jaspe-gpu` (0.66.0) | le bureau montré par une carte graphique : trait `Card` (offre, image de balayage prêtée, zones présentées, curseur matériel), conduite `Output` (carte prise dès qu'elle répond, zones abîmées seules présentées, curseur matériel, génération nouvelle recomposée, retour au tampon du micrologiciel et reprise), faux pilote `fake::FakeCard` ; rendu sur processeur, opaque ; `jaspe-desktop` s'en sert (`Platform::card`) ; depuis 0.84.0, voie vers un moteur de rendu (`engine::Engine`, protocole d'Opale) et son faux moteur (`Platform::engine`) | oui (+ `alloc`) | non | `jaspe-raster`, `jaspe-geom` | **oui** | < 800 |
| `jaspe-lent` (0.88.0) | peindre dans une mémoire que le moteur de rendu prête et peut reprendre à tout instant : étagère de 16 places (`Shelf`), noyau derrière un trait (`Kernel`), copie qui rend un refus au lieu de mourir d'une faute de page (assembleur x86-64, repris d'Opale ; interne à la crate, seule `Shelf::paint` l'atteint, une fois la place jugée) ; seule crate du bureau avec `unsafe`, avec `jaspe-wipe` | oui | **oui** | aucune | non : branchée par l'assemblage | < 800 |
| `jaspe-vt` (0.67.0) | émulateur de terminal VT/xterm copié de `rustty-vt` (révision fe3fe12, MIT OR Apache-2.0, `crates/jaspe-vt/NOTICE`) : analyseur d'octets maison (machine d'états de Paul Williams, bornée), grille, attributs, couleurs 16, 256 et 24 bits, historique borné (lignes et octets) et effacé par `jaspe-wipe` quand il part (0.77.0), région de défilement, écran alternatif, modes, souris, liens OSC 8, reflux au redimensionnement, réponses au programme ; sans images ni rendu | oui | non | rien | **oui** | < 10 000 |
| `jaspe-charts` (0.69.0) | briques de graphes dessinées sur le processeur : courbe, aire, aire empilée, barres, jauge, barre de mesure, mini-courbe, axes à graduations rondes, légende, carte ; `Ring` borné ; formats français ; couleurs du thème et de six séries (teintes opaques calculées) ; texte des graduations | oui | non | `jaspe-geom`, `jaspe-raster`, `jaspe-text`, `jaspe-theme` | **oui** | < 1 500 |
| `silex-comp-core` *(proposée)* | logique pure du compositeur : arbre des surfaces et couches, z-ordre, focus et routage, dégâts, mise en page des décorations, automate des demandes (armement 500 ms + geste), contrôle des séries (presse-papiers, activation), un `commit` par fenêtre et par trame | oui | non | `jaspe-geom`, `silex-proto-window` | **oui** | < 3 500 |
| `jaspe-ui-headless` *(proposée, test)* | fausse fenêtre : rejoue une interface (`jaspe_ui::Ui`) avec des événements synthétiques, rastérise en mémoire, écrit des PPM et les lignes `ui-tree:` | non (`std` de l'hôte) | non | `jaspe-ui`, `jaspe-widgets` | **oui** | < 600 |
| `jaspe-ui-window` | liaison au protocole : `hello`, surfaces, `commit`, anneau d'événements, presse-papiers, `theme_changed`, `locale` | non (`std` de Silex) | non | tout | non (attend l'étape 4) | < 1 500 |
| `compositor` | binaire : pilotes, fils, `Renderer` processeur, couche système | non | non | `silex-comp-core`, `jaspe-raster`, `jaspe-text`, `jaspe-theme` (`system`), `jaspe-icons`, `jaspe-ui`, `jaspe-widgets` | non | < 6 000 avec `comp-core` |

Deux crates sont proposées en plus d'É6 7.2, toutes deux pour tester sur l'hôte : **`jaspe-geom`** (sans elle, `jaspe-layout` dépendrait de `jaspe-raster`, et le protocole de l'un ou l'autre) et **`silex-comp-core`** (la logique de sécurité du compositeur — focus, couches, demandes, presse-papiers — devient testable sans écran ni noyau ; le binaire ne garde que les fils, les appels système et le rendu). Q 17.

**La séparation `AppPalette` / `SystemPalette` est vérifiée par le compilateur** : `jaspe-theme` n'expose `cadre_systeme` qu'avec la fonction `system`, que seuls `compositor` et `picker` activent. Une application qui voudrait dessiner le cadre système ne compile pas (charte, principe 3).

## 3. Rendu

### 3.1 La liste d'affichage

Chaque widget produit, quand il est sali, une suite d'éléments ; c'est la seule interface entre widgets et rendu (le futur rendu GPU la consommera telle quelle, É6 7.10).

```rust
pub enum Item {                                                   // jaspe_ui::display
    Rect { rect: Rect, color: Token },
    Pan { rect: Rect, pan: u8, color: Token },                     // polygone à pans plein
    PanRing { rect: Rect, pan: u8, width: u8, color: Token },      // contour intérieur à pans
    Strate { rect: Rect, pan: u8, offset: u8 },                    // couleur `strate`
    Text { origin: Point, text: TextId, rev: u32,                  // paragraphe gardé par le
           width: Option<Fixed>, lines: u8, dir: Dir,              //   magasin des textes (la
           color: Token },                                         //   clé de sa mise en forme)
    Icon { origin: Point, icon: IconId, size: IconSize, line: Option<Token> },
    PushClip(Rect), PopClip,                                        // rognage (8 niveaux ; au-delà, rien n'est dessiné)
}
```

Au plus 256 éléments par widget (au-delà, ils sont comptés et perdus, jamais de panique). Les filets sont des `Rect` d'un pixel ; la copie de bloc des pixels déjà dessinés (`Scroll`) attend le compositeur, qui seul garde les tampons d'avant : aujourd'hui, un défilement redessine la zone.

Les couleurs sont des **jetons**, jamais des valeurs : la liste ne change pas quand le schéma change, seule la palette change. Chaque widget garde sa liste précédente (indexée par `WidgetId`) ; la comparaison est élément par élément, et un widget dont la liste et l'emprise sont identiques n'abîme rien. Sinon il abîme son ancienne et sa nouvelle emprise (englobants des éléments, rognés par les zones défilantes ; pour un texte, son **encre** : union des englobants réels des glyphes posés, contours lus une fois par glyphe et gardés, 4 096 au plus) : les dégâts sont minimaux au widget près, et le test `hover_damages_only_the_hovered_widget` exige que le survol d'un bouton n'abîme que son rectangle. L'invalidation découle de ce qui est peint : le rendu rogne chaque texte à cette emprise, dessine chaque liste dans le rognage avec lequel elle a été gardée, et un élément de texte porte toute la clé de sa mise en forme (révision, largeur, lignes, sens) ; une liste identique donne donc des pixels identiques. Jusqu'à 0.21.1, l'emprise d'un texte était sa boîte de lignes élargie de 2 px : des marques empilées laissaient des pixels périmés (relecture 2, I2). Un texte au plus un pixel plus large que sa boîte (arrondi du cadre) n'est pas replié mais rogné à la boîte.

**Deux mises en forme par texte.** Le magasin garde à part la mise en forme que mesure la mise en page et celle que le rendu dessine ; une troisième, en attente, devient la dessinée quand la liste qui la cite est gardée (une liste refaite puis rejetée faute de budget ne retire rien au rendu). Jusqu'à 0.21.1, une seule mise en forme était gardée : remesurer une étiquette repliée sans la redessiner (une voisine change d'un caractère, un style sans effet visible) effaçait son texte de l'écran (relecture 2, C1). Le rendu compte les textes introuvables (`Ui::render` rend leur nombre, `Ui::missing_texts` ceux des listes gardées ; 0 attendu, vérifié par tous les tests de rendu). La propriété `incremental_render_equals_a_fresh_ui` compare, après chaque mutation (textes, styles, largeur, ajouts et retraits, sens, cases, budgets épuisés), l'écran tenu par les seuls dégâts au rendu entier d'une interface **neuve** construite dans le même état, et, entre deux passages épuisés, au rendu entier des listes gardées.

**Un texte, un widget.** Un texte du magasin n'a qu'une mise en forme dessinée : il appartient à un seul widget, le premier qui le dessine (`PaintCx::text`). Le dessin d'un autre widget est refusé (`None`, rien n'entre dans sa liste) et compté par `Ui::missing_texts` ; qui est refusé ne dépend pas de l'ordre des dessins suivants. Retirer un widget ne rend que les textes qu'il déclare (`Widget::texts`) **et** possède ; un texte non déclaré dont le propriétaire est retiré est à qui le dessinera ensuite. Pour montrer le même contenu à deux endroits, deux textes (`Ui::add_text` deux fois). Dans un même widget, un texte dessiné à deux largeurs dans la même liste ne garde que la dernière demandée, toujours la même, et l'autre élément est compté. Jusqu'à 0.41.3, deux widgets qui dessinaient le même texte à deux largeurs se prenaient la mise en forme tour à tour : l'un des deux n'était pas rendu, lequel dépendait du dernier repeint, et le compteur restait à 0 (relecture 3, N4). Le partage a été interdit plutôt que rendu légal (une mise en forme dessinée par largeur) : `Ui::set_text` ne redessine que le widget qu'on lui nomme et `Ui::remove` rend les textes du widget retiré, deux règles qui supposent déjà un seul propriétaire. La révision d'un texte (`u32`) qui boucle après 2³² modifications ne laisse aucune mise en forme gardée (relecture 3, S3).

**Widgets retenus** (`jaspe-ui`) : l'application construit l'arbre une fois (`Ui::add`), puis le modifie (`set_text`, `update`, `set_disabled`, `remove`) ; chaque modification salit le dessin ou la mise en page du seul widget touché (`Reply::REPAINT`, `Reply::RELAYOUT`). `Ui::frame` refait la mise en page incrémentale, place les widgets de haut en bas (`Tree::place_child`, sans remonter la chaîne des parents), puis redessine les seuls widgets salis. Un widget ne voit jamais l'arbre (`EventCx` sans accès à `Ui`) : ses demandes (focus, révélation) sont **différées**. Une demande de focus est appliquée à la fin de l'entrée qui l'a faite (`dispatch`, `set_focus`), jamais au milieu d'un changement de focus ; un changement peut en demander un autre (un champ qui redemande le focus en le perdant), appliqué au tour suivant, au plus `MAX_FOCUS_ROUNDS` (4) tours, puis les demandes sont comptées et perdues (`Ui::dropped_focus_requests`). Rien n'est récursif : la pile ne dépend pas des widgets. Jusqu'à 0.22.1, la demande rappelait le changement de focus en son milieu : deux widgets se disaient focalisés, ou deux widgets qui se disputaient le focus faisaient déborder la pile (relecture 2, I3). **Capture** : chaque pression qui donne la capture à un widget est close par exactement un `PointerUp` ou un `PointerCancel` ; la perte du focus de la fenêtre (`Input::Blur`) et la désactivation du widget annulent la capture en le lui disant (relecture 2, I6 : jusqu'à 0.22.2, `Blur` la lâchait en silence, et un simple survol étirait ensuite la sélection d'un champ). `set_disabled` n'ayant ni budget ni presse-papiers, `PointerCancel` et `FocusOut` dus à une désactivation sont livrés au début de l'entrée, de l'image ou du changement de focus suivants. **Inactivité** : un widget est inactif s'il l'est lui-même ou si un ancêtre l'est (M6 : réactiver l'enfant d'un parent inactif ne le réactive plus). **Presse-papiers** : son contenu vient d'une autre application ; `Clipboard::read(out, max)` n'en recopie que les `max` premiers octets (erreurs typées `ClipboardError::Refused`, `TooLarge { len }`), et le champ ne demande que sa borne et ne garde pas plus de mémoire qu'elle (relecture 2, I5 : jusqu'à 0.23.0, un collage de 64 Mio était recopié en entier et gardé pour la vie du champ). **Révélation** : le widget focalisé au clavier est amené en vue dans chaque zone défilante ancêtre, de la plus proche à la racine, dans les deux sens d'écriture (M3 : jusqu'à 0.25.1, en droite-à-gauche, la position suivie pour l'ancêtre suivant partait du mauvais côté). **Défilement exposé** (0.36.0) : une pile défilante voit son étendue et son décalage (`Scroll` : axe, vue, contenu, décalage, en pixels entiers sur 64 bits) au dessin (`PaintCx::scroll`, ceux du dernier placement) et à l'événement (`EventCx::scroll` : vue et contenu du dernier placement, décalage courant de l'arbre, si bien que deux touches reçues sans image entre elles s'additionnent) ; elle demande un décalage par `EventCx::scroll_to` (appliqué après l'événement), l'application par `Ui::set_scroll`. Le décalage demandé est gardé tel quel jusqu'au placement suivant (une zone neuve, pas encore mise en page, le garde), puis borné à `[0, contenu − vue]` et réécrit borné : un dépassement ne s'accumule pas. Le placement compare le `Scroll` de chaque widget à celui d'avant et redessine la zone quand il change (molette par le cœur, révélation, demande) : sa barre suit, sans autre invalidation. La mise en page tient le décalage en 24.8 (±2²³ px) ; un contenu plus long est virtuel et tenu par le widget (`jaspe_widgets::ScrollArea` et `VirtualContent`, `List`). **Cases** : un widget ajouté reprend la liste d'affichage de la case d'un widget retiré, capacité et compteur de croissance compris (M7). Le rendu (`Ui::render(&self, …)`) ne modifie rien : des bandes disjointes se dessinent sur plusieurs fils (`bands_on_threads_equal_one_render`), et des bandes de hauteurs irrégulières, chacune sur ses caches neufs, donnent l'image entière au pixel (`bands_of_irregular_heights_equal_the_whole_render`). Aucune allocation en régime établi : tampons réutilisés, croissance comptée (`Ui::allocations`, `TextStore::shaped`).

**Couches flottantes** (menus, sous-menus ; plus tard bulles et listes déroulantes) : `Ui::open_layer(ancre, placement, style, racine)` ouvre une racine hors de l'arbre, mise en page à sa taille naturelle bornée par la fenêtre (`Tree::compute_fit`) et posée contre son ancre — un widget (la couche le suit quand il bouge, et garde sa dernière place s'il disparaît), un rectangle ou un **point** (clic secondaire : un `Rect` vide ne garderait pas sa place, d'où `Anchor::Point`) — sous l'ancre et alignée à son début (`Placement::Below`) ou après elle et alignée en haut (`Placement::After`, sous-menu), retournée de l'autre côté si la place manque puis poussée dans la fenêtre, en miroir en droite-à-gauche. Au plus `MAX_LAYERS` (8) couches. Les couches sont dessinées après l'arbre, chacune d'un seul tenant dans l'ordre de dessin, et prennent le pointeur en premier ; tant qu'une couche est ouverte, pointeur, molette et Tab restent dans les couches. Échap ferme la couche du focus, un clic hors de toutes les couches les ferme toutes et n'atteint rien dessous, un widget demande la fermeture de la sienne ou de toutes (`EventCx::close_layer`, `close_all_layers`, appliquées après l'entrée), la perte du focus de la fenêtre ferme tout ; l'action `Closed` le signale, et le focus revient à l'ouvreur s'il est encore là. Un widget **caché** (`Ui::set_hidden`, ou délesté par la mise en page) ne prend ni place, ni dessin, ni pointeur, ni focus. **Délestage** (`Style::shed`) : dans une pile horizontale trop étroite, les enfants `Shed::Drop` sont repliés du dernier vers le premier jusqu'à ce que le reste tienne, et les enfants `Shed::Marker` ne sont montrés que si un enfant est délesté ; `Ui::shed` distingue un délesté d'un widget caché par l'application. La barre d'outils s'en sert pour son menu de débordement.

### 3.2 Des dégâts aux pixels

1. `Ui::frame` : mise en page incrémentale, placement, dessin des seuls widgets salis par les événements → listes par widget.
2. Comparaison → `Region` abîmée (≤ 16 rectangles, fusionnés au-delà, en alignant sur 8 px horizontaux pour des copies alignées).
3. Âge du tampon = 2 : on recopie d'abord dans le tampon libre les zones abîmées à l'avant-dernier rendu.
4. Rastérisation des seules zones abîmées, en **bandes horizontales** de 32 lignes réparties sur la réserve quand la zone dépasse 64 Kpixels (É6 3.4) ; chaque bande parcourt la liste, rogne à sa bande, écrit ses lignes.
5. `commit(fenêtre, tampon, zones)`.

### 3.3 Primitives et leur coût

Débit de référence pour les calculs : écriture mémoire ≈ 8 Go/s par cœur sous KVM (à mesurer en 6.1). En 1920 × 1080, un écran plein = 8,3 Mo.

| Primitive | Méthode | Coût |
|---|---|---|
| Aplat | `fill` 32 bits par ligne (vectorisé par le compilateur) | ≈ 1 ms pour l'écran entier |
| Polygone à pans | rectangle + 4 coins en escalier exact : pour la ligne `y < p`, la plage commence à `x0 + (p - y)` ; aucun anticrénelage (pan entier, charte 4.2) | celui de l'aplat |
| Contour à pans | anneau = polygone extérieur moins intérieur, calculé par ligne (pas de double peinture) | ∝ périmètre |
| Strate | même polygone, décalé, peint avant la surface ; seule la bande non recouverte est écrite après élimination | ≈ 4 × largeur pixels |
| Filet | aplat de 1 à 3 px | négligeable |
| Glyphe | masque A8 du cache, mélangé : `dst = src·α + dst·(1-α)` sur 8 bits | ≈ 1 ns/pixel ; 8 000 glyphes 13 px ≈ 2,5 ms |
| Icône | jusqu'à 4 masques de poids ; `c = Σ wₑ·colorₑ` + `dst·(255 - Σw)` ; image teintée mise en cache par schéma | blit d'une image cachée après la première fois |
| Défilement | `copy_within` par ligne, puis seule la bande découverte est rastérisée | une copie par ligne |
| Motif du fond | masque 1 bit pré-rastérisé par taille d'écran (≈ 253 Kio en 1080p), développé par plages | celui de l'aplat, sur la zone abîmée |

Pas de flou, de dégradé, de transparence, de rayon, de transformation (charte 13.2) : il n'y a donc **aucune passe hors écran**, aucun tampon intermédiaire, et aucune ombre à mettre en cache — la strate n'est qu'un polygone. Transparence, flou d'arrière-plan (calculé par le compositeur seul), ombres douces et élévation sont **prévus** pour une version future : la liste d'affichage leur réserve `Item::Effect` (que le rendu actuel ignore, mêmes pixels), chaque couche flottante des `LayerEffects`, et les jetons `effets.*` leurs valeurs ; tant qu'ils ne servent pas, rien ne coûte (`FrameStats::effects` = 0). Conception, coûts mesurés et replis : `docs/design/effets.md`.

### 3.4 Composition

Le compositeur compose directement dans le tampon de balayage (É6 5.1). Pour chaque rectangle abîmé : peinture d'arrière en avant avec élimination des surfaces entièrement cachées (toutes opaques), copie de lignes depuis les tampons adoptés, pans par rognage du polygone de la surface (les pixels du client hors forme ne sont pas copiés), strate, décorations, couche système. Au-delà de 16 tuiles de 64 × 64 abîmées, les tuiles sont réparties sur la réserve ; en deçà, un seul fil.

Le trait `Renderer` (É6 7.10) a deux méthodes : `compose(&Scene, &Region, &mut Target)` et `present(&Region)`. Le rendu processeur l'implémente aujourd'hui ; un rendu `virtio-gpu` 3D plus tard.

## 4. Texte

```
&str ──▶ segmentation (grappes, mots : tables Unicode maison)
     ──▶ bidi (UAX #9 maison, palier 2 : paragraphe, isolats pour le texte cité)
     ──▶ découpage en séquences (écriture, sens, police par caractère : repli)
     ──▶ mise en forme maison (GSUB, GPOS : crénage, variable par le magasin de GDEF, ligatures obligatoires, marques ; `tnum` sur demande)
     ──▶ coupure UAX 14 (tables générées par xtask) + troncature (début, milieu, fin, « … »)
     ──▶ TextRun (glyphes positionnés au quart de pixel) — mis en cache par (chaîne, style, largeur)
     ──▶ rendu : GlyphCache (police, glyphe, taille, graisse, x % 4) → masque A8 par jaspe-raster
```

- **Paliers de la mise en forme (D 1)** : (1) latin, grec, cyrillique — fait ; (2) bidirectionnel UAX #9 — fait (0.16.0, ci-dessous) ; (3) arabe (formes contextuelles, ligatures obligatoires). Écritures indiennes hors périmètre. Aucune bibliothèque tierce (`harfrust`, `rustybuzz`, `skrifa`, `unicode-bidi`) n'est embarquée.
- **Bidirectionnel (palier 2, fait en 0.16.0)** : `jaspe_text::bidi`, UAX #9 complet et maison : paragraphes (P1 à P3), niveaux explicites, forçages et isolats (X1 à X10, profondeur bornée à 125, débordements comptés comme le veut BD2), types faibles (W1 à W7), crochets appariés (N0, pile de 63, équivalence canonique U+2329/U+232A), neutres (N1, N2), niveaux implicites (I1, I2), puis par ligne L1 et L2 ; miroirs (L4) par `bidi::mirror`. Tables tirées à la construction de `DerivedBidiClass.txt` (lignes `@missing` comprises), `BidiMirroring.txt` et `BidiBrackets.txt` d'Unicode 18.0.0. Conformité : **100 %** de `BidiTest.txt` (770 241 cas, trois directions) et de `BidiCharacterTest.txt` (91 707 cas) ; ces deux fichiers (15 Mo) ne sont pas versés, `third_party/unicode/recuperer-tests-bidi.sh` les récupère et vérifie leurs sommes SHA-256. Travail et mémoire linéaires ; les caractères retirés par X9 prennent le niveau du précédent.
- **Paragraphes bidirectionnels** : `Layout::direction` (automatique par défaut) ; un paragraphe dur finit à chaque séparateur de classe B (U+000A, U+000D, U+001C à U+001E, U+0085, U+2029), U+2028 ne coupant que la ligne ; chaque paragraphe dur est résolu, mis en forme par suite de niveau (caractères miroirs aux niveaux impairs), coupé en lignes dans l'ordre logique, puis chaque ligne est réordonnée par grappes. `Paragraph::glyphs` est dans l'ordre visuel ; `Line::level` donne le sens du paragraphe, `Line::pen` où commence le dessin (en droite-à-gauche, les espaces de fin sont à gauche). Début et fin d'alignement suivent le sens du paragraphe. Le curseur se pose sur le bord d'attaque de la grappe, la fin d'une ligne au bout de la ligne dans le sens du paragraphe ; `hit` choisit le bord de grappe le plus proche ; `Paragraph::selection` rend une plage visuelle par morceau contigu (une sélection logique en texte mixte peut en donner plusieurs par ligne). Depuis 0.17.0, **déplacement visuel** (`Paragraph::move_visual`, flèches `Arrow::Left` et `Arrow::Right`) : une ligne a ses positions de curseur de gauche à droite, (abscisse, octet), tirées des bords de grappe ; la flèche mène à la voisine à l'écran. À une frontière de sens, une même abscisse porte deux octets (celui de la grappe de gauche, puis celui de la grappe de droite) : une pression y change le côté d'attache sans déplacer le trait, comme dans les traitements de texte courants ; ce choix garantit par construction l'aller-retour et l'accès à toute position logique, au prix d'une pression « immobile » par frontière. Au bout d'une ligne, la flèche qui avance dans le sens de lecture de la ligne passe au début de la suivante, l'autre à la fin de la précédente ; l'aller-retour n'est garanti qu'entre lignes de même sens (paragraphes durs de sens différents en direction automatique). **Curseur double** (`Paragraph::carets`) : trait principal au bord d'attaque de la grappe, second trait au bord de fuite de la grappe qui précède logiquement quand il tombe ailleurs (frontière de sens) ; c'est là qu'un caractère du sens opposé s'insère à l'écran. Planche : `design/captures/texte/curseur-visuel-bidi.png` (empreinte `tests/ref/text_caret_walk.fnv` ; les polices de la charte n'ont pas d'hébreu, d'où les cadres de glyphes manquants).
- **Polices** : lues une fois par la session dans des `Memory` en lecture seule partagées (capacité `fonts`) ; `jaspe-text` les lit sans copie (lecteur TrueType durci maison). Graisses 400 et 600 par l'axe `wght` des polices variables.
- **Repli** par caractère dans l'ordre de `[police] repli` ; glyphe absent de toutes les polices : cadre de 1 px `texte_doux` de la largeur d'un chiffre, code hexadécimal s'il y a la place (charte 3.3). U+202F, U+2009 absents : avance de 0,2 em sans glyphe ; U+2011 dessiné comme U+002D.
- **Interligne** : `max(interligne du jeton, 1,4 × taille)` pour les écritures à marques hautes.
- **Cache de glyphes** : un par fil de rastérisation, 1 Mio chacun, LRU, sans verrou (É6 3.4 ; décision Q 5). Les échecs sont gardés (cache négatif) ; une image de plus d'un quart du budget n'y entre pas et n'en chasse rien, elle est gardée à part (la dernière seule). Le masque d'un glyphe suit l'englobant des points de son contour (jamais l'englobant déclaré, que `Font::outline` ne rend plus non plus depuis 0.26.0 : un composite débordant de son englobant déclaré nul est dessiné entier) et ne dépasse pas 4 em + 4 px de côté (`FontError::BadGlyph` au-delà). `GlyphCache::rasterized` compte les rastérisations. Le cache de mise en forme est sur le fil d'interface. Chaque police a ses caches (`FontCache`) : recherches GSUB et GPOS par écriture, classes GDEF lues une fois par glyphe distinct (1 octet par glyphe de la police), avances d'une instance variable (2 octets par glyphe), 1 024 paires de crénage à correspondance directe (12 octets chacune), écarts variables et englobants (4 096 entrées au plus chacun, `MAX_KEPT`) ; alloués au premier besoin, au plus 204 Kio de tableaux par police. Depuis 0.27.0, le magasin des textes de `jaspe-ui` les garde d'un texte à l'autre (`ShapeCache`, un par graisse, vidé si la pile change) : le premier passage d'une fenêtre ne relit plus les tables à chaque texte. Le résultat ne dépend pas du contenu du cache, seul le travail compté baisse (prouvé par `a_kept_shaping_cache_changes_nothing`). Une nouvelle largeur ne refait pas la mise en forme d'un texte gauche-à-droite d'un seul niveau : `Paragraph::rewrap` remet en page les glyphes gardés, exactement comme une mise en forme neuve (propriété `rewrapping_equals_a_fresh_layout`) ; le redimensionnement d'une fenêtre d'étiquettes repliées y gagne un facteur 4. L'encre d'un texte lit chaque contour une fois par glyphe distinct (`Font::ink`, points seuls, sans parcours des contours) et une mémoire du paragraphe évite les recherches répétées. Les classes Unicode et bidirectionnelles des 256 premiers points de code sont tirées d'un tableau calculé à la compilation.
- **Texte non fiable** (titres, raisons, notifications) : le courtier et le compositeur retirent les contrôles bidi (U+202A–U+202E, U+2066–U+2069), les retours à la ligne et les caractères de contrôle, puis isolent le texte cité (charte 11.4).

### Gamma du texte : mélange en sRGB encodé (tranché le 9 décembre 2026)

Le seul alpha de Jaspe est la couverture au bord des glyphes et des icônes. Deux façons de la poser ont été mesurées sur l'échelle de la charte (3.2 : `legende` 12, `code` 13, `corps` 14 en 400 et 600, `titre` 16, `entete` 20, `affichage` 28), schéma Étincelle (le défaut d'alors, avant 0.40.0), `texte` sur `surface`, dans les deux thèmes (`crates/jaspe-text/tests/gamma.rs`, planche dans `design/captures/texte/gamma-srgb-lineaire.png` : sombre sRGB, sombre linéaire, clair sRGB, clair linéaire).

| Mesure | sRGB encodé, sombre | linéaire, sombre | sRGB encodé, clair | linéaire, clair |
|---|---|---|---|---|
| écart max de luminance Y au mélange physique | 0,188 | 0,003 | 0,218 | 0,004 |
| épaisseur perçue des fûts / géométrique (L*) | 1,027 | 1,192 | 0,970 | 0,797 |
| rapport sombre / clair de l'épaisseur perçue | 1,058 | | 1,495 | |

- Le mélange linéaire est physiquement juste (Y suit la couverture), mais la clarté perçue n'est pas linéaire en Y : en linéaire, le texte clair sur sombre paraît 19 % plus gras que sa géométrie et le texte sombre sur clair 20 % plus maigre. Passer d'un thème à l'autre changerait la graisse apparente de moitié (1,495), au point qu'il faudrait compenser par un « assombrissement des fûts » qui dépende du thème.
- Le mélange en sRGB encodé s'écarte du physique (jusqu'à 0,22 de Y à mi-couverture) mais l'encodage sRGB est déjà presque uniforme en clarté : la graisse perçue reste à ± 3 % de la géométrie dans les deux thèmes (rapport 1,058). C'est aussi ce que montrent les maquettes, rendues par Chromium, qui pose les bords dans l'espace encodé.
- Coût : deux multiplications par paire de canaux, aucune table ; le linéaire demande trois lectures de table vers le linéaire et une de retour par pixel de bord.

**Décision : on garde le mélange en sRGB encodé** (`jaspe_raster::blend`, inchangé). Le test `srgb_mixing_keeps_stem_weight_equal_across_themes` fige la mesure : il échoue si l'écart entre thèmes dépasse 6 % en sRGB ou si le linéaire cesse d'être au moins trois fois plus inégal. Le choix tient tout entier dans `blend` : le revoir ne toucherait que cette fonction et les images de référence.

### Mise en page (`jaspe-layout`)

Un `Tree` par fenêtre : arène de nœuds à identifiants générationnels (une case réutilisée ne ressuscite pas un ancien identifiant), au plus 65 536 nœuds et 64 niveaux, erreurs typées (`TooManyNodes`, `TooDeep`, `UnknownNode`, `HasParent`, `Cycle`, `NotAContainer`, `Exhausted`). Chaque nœud a un `Style` : genre (pile horizontale ou verticale, grille à colonnes égales, superposition, feuille fixe ou mesurée), largeur et hauteur (`Auto` intrinsèque, `Px` fixe, `Fill(poids)`), minimums et maximums, marges (`Edges` début, fin, haut, bas) et écart en jetons d'espacement (`Space`, tirés de `design/tokens.toml`), alignement en travers, justification le long, défilement.

**Modèle.** Les largeurs descendent, les hauteurs remontent. Trois passes, chacune visite un nœud au plus une fois par calcul : largeur intrinsèque de bas en haut (gardée jusqu'à ce que le nœud soit sali), hauteur pour la largeur que le parent donne (gardée avec cette largeur), placement de haut en bas. Le long d'une pile, la répartition est un problème de remplissage : chaque enfant part de sa taille intrinsèque et suit une pente (son poids s'il grandit, sa taille s'il rétrécit) entre son minimum et son maximum ; `solve::distribute` essaie d'abord le niveau qui ignore les bornes (linéaire, le cas courant : aucun enfant ne touche son minimum ni son maximum), sinon trouve le niveau commun par recherche dichotomique sur les coudes triés (k log k pour k enfants) ; rationnels sur 128 bits, reste de l'arrondi distribué au 1/256 de pixel près. Les deux chemins donnent la même somme et diffèrent au plus d'une unité par enfant (vérifié sur 20 000 tirages). Rien ne déborde si les minimums et les tailles fixes tiennent ; sinon `overflows` le dit. Les écarts qui ne tiennent pas sont réduits.

**Sens.** Les cadres sont logiques (abscisse comptée depuis le début, relative au parent) ; `absolute` les rend physiques, et le miroir droite-à-gauche y est exact : `x' = largeur − x − w` à chaque niveau. Changer de sens ne recalcule rien (prouvé : `Stats` nul).

**Incrémental.** Modifier un style, un enfant ou un texte salit le nœud et ses ancêtres, caches vidés ; la remontée s'arrête au premier ancêtre déjà sale **et** sans cache (invariant : un nœud sans cache a tous ses ancêtres sales et sans cache). Jusqu'à 0.21.1, elle s'arrêtait au premier ancêtre sale : un calcul épuisé laisse des caches sur des nœuds restés sales, et le grand-parent gardait une largeur calculée sur l'ancien contenu (relecture 2, I1 ; `exhausted_then_changed_leaf_refreshes_every_ancestor`, et des calculs épuisés entre les mutations de `incremental_equals_full_under_random_mutations`). Un nœud propre placé à la même taille est sauté avec tout son sous-arbre : le voisin d'une feuille élargie glisse sans être recalculé, puisque son cadre est relatif à son parent. `Stats` compte largeurs, hauteurs, placements et mesures ; sur 10 001 nœuds (100 rangées de 99 feuilles), changer une feuille coûte 2 largeurs, 2 hauteurs et 3 placements, et moins d'un vingtième des pas du calcul complet. Le défilement n'est appliqué que par `absolute` : défiler ne recalcule rien. **Tout ou rien** : un calcul qui épuise son budget ne laisse aucun état partiel en cache. Une valeur n'entre dans un cache qu'une fois entière, un nœud n'est propre qu'une fois son sous-arbre placé, et un nœud dont le placement commence oublie d'abord la taille à laquelle il était placé (0.41.2 : sans cela, un nœud replacé à une autre taille par un calcul interrompu, puis remis à la première, gardait les cadres de l'autre). Le calcul réussi qui suit donne exactement le calcul complet, à toute taille ; la propriété aléatoire épuise plus de la moitié de ses calculs à court de budget, à trois tailles par cas, et le compte.

**Texte.** `text::TextMeasure` garde des textes sous des clés et les mesure par `Paragraph::with_work`, dans le budget du calcul : largeur intrinsèque sans limite, puis hauteur à la largeur offerte. La taille sans limite est gardée jusqu'au changement du texte : offrir au moins cette largeur ne coupe aucune ligne, la taille est connue sans mise en forme (étiquettes, boutons) ; le test `natural_text_size_is_reused_exactly` vérifie l'égalité avec une mesure fraîche (marques, bidirectionnel, lignes dures, texte vide).

**Bornes.** Le travail est compté dans le `Work` de `jaspe-text` : un pas par visite, `k` par répartition de `k` enfants ; budget par défaut 65 536 + 256 pas par nœud (`default_work`), plus `TextMeasure::work` pour les textes. Budget épuisé : `Exhausted`, et rien de partiel n'est gardé (une valeur n'entre dans un cache qu'entière ; un nœud n'est propre qu'une fois tout son sous-arbre placé). Le rapport des pas entre n et 4 n nœuds est d'au plus 5 sur trois formes d'arbre (pile plate, grilles, chaînes profondes), mesuré 4,0 à 4,4.

**Fils.** Le calcul est séquentiel : 10 001 nœuds se calculent en quelques millisecondes et ne se recalculent presque jamais entiers. `Tree` est `Send` et `Sync` (un arbre par fenêtre, chaque fenêtre sur son fil) ; la mesure des textes, seule partie coûteuse, est déjà bornée par le budget et gardée.

## 5. Icônes

- **Aujourd'hui** : `jaspe-iconpark` compile à la construction (`build.rs`) l'atlas des SVG IconPark de `assets/icons/iconpark/` par `jaspe-svg-subset` et `jaspe_icons::encode` ; `jaspe-icons` rend les icônes à la demande (vectoriel aligné sur la grille) et garde les images teintées dans un cache borné. Les 73 icônes y sont. Avant l'analyse, `crates/jaspe-iconpark/derive.rs` (partagé par `build.rs` et les tests) applique les retouches de `design/outils/retouches.toml`, puis la règle du cœur (charte, § 5.2) : les boîtes des éléments viennent de `jaspe-svg-subset` lui-même (courbes aplaties), si bien que les plaques sont celles des maquettes à moins de 0,01 unité près. Le rendu trichrome projette les quatre emplacements d'IconPark sur `icone_encre` (A, contour), `icone_1` (B, corps), `icone_2` (C, traits intérieurs) et `icone_3` (D, cœur).
- **Visé, à la construction** (sans dépendance tierce) : `jaspe-svg-subset` lit chaque SVG recopié, applique `retouches.toml` et la règle du cœur, puis `jaspe-raster` (fonction `build` : traits, jointures, bouts) rastérise **un masque de poids par emplacement** (A, B, C, D) aux tailles 16, 24, 32, 48, 64 avec le facteur de trait de la charte ; la somme des poids ≤ 255. Résultat : `resources/icons/iconpark.atlas` (É6 7.7).
- **À l'exécution** : `jaspe-icons` lit l'index (32 octets par icône), décompresse un masque à sa première demande, le garde en LRU ; l'image teintée par la palette courante est gardée jusqu'au prochain `theme_changed`. Forme « trait » : A et C en couleur du texte, B et D ignorés.
- **Aucune rastérisation de SVG à l'exécution** (anti-objectif d'É6 2).

## 6. Thèmes, accessibilité, localisation

**Thèmes.** `jaspe-theme/build.rs` lit `tokens.toml` avec un lecteur TOML réduit écrit par nous (sans dépendance tierce) et génère `enum Token` (fait en 0.20.0, avec `AppPalette::get` et l'échelle typographique `font`) ; `xtask` produira un binaire `resources/themes/<schéma>-<thème>.tokens` : en-tête (signature, version, somme), table plate de couleurs `[u32; N]` dans l'ordre de `Token`, puis les métriques. Changement : Réglages → `session.set_theme` → `compositor.set_theme` → `theme_changed` → la liaison relit la palette, jette les images teintées, redessine la fenêtre entière (les listes d'affichage, en jetons, ne changent pas) (cible < 100 ms, É6 16).

**Accessibilité.** Chaque widget émet un nœud sémantique à côté de sa liste d'affichage :

```rust
pub struct SemNode { id: WidgetId, role: Role, name: MsgRef, value: Option<Value>,
                     states: States /* focused, selected, disabled, expanded, checked, busy */,
                     rect: Rect, actions: Actions, relations: Relations, dir: Dir }
```

Navigation complète au clavier (Tab/Maj+Tab, flèches dans les listes, Espace, Entrée, Échap ; **focus itinérant** des groupes — barre d'outils, et à venir onglets, menus, segments — par `Widget::roving` : un groupe est un seul arrêt de tabulation, son dernier membre focalisé retenu (le premier focalisable s'il ne l'est plus), ses membres parcourus aux flèches de son axe que le membre ne consomme pas, en miroir en droite-à-gauche, Début et Fin aux bouts, bouclage au choix ; Espace et Entrée n'activent rien sous Ctrl, Alt ni la touche système, laissés aux raccourcis de l'application), anneau de focus toujours dessiné au clavier, cibles de 32 px visées au pointeur, 24 au minimum absolu, boutons de fenêtre 32 × 32 (décision Q 6). En build de test, l'arbre est écrit sur la série (`ui-tree: button "Refuser" enabled focused`) : c'est l'oracle des scénarios QEMU et des tests de l'hôte.

**Localisation.** Toute chaîne est une entrée de catalogue avec paramètres nommés (`silex-l10n`) ; aucune largeur n'est calculée pour un texte ; changement de langue → `Ui::set_text` sur chaque texte (seuls leurs propriétaires sont remis en page). La mise en page miroir est dans `jaspe-layout` (ordre des enfants, côté des barres de sélection et de défilement, icônes directionnelles) dès 6.1. Crochets IME réservés (`text_preedit`, `text_commit`, `set_text_input_area`).

## 7. Protocole client ↔ compositeur

### 7.1 Transport

- **Appels** : `Endpoint` du compositeur ; la poignée `SEND` de chaque client porte une **étiquette** posée par la session = numéro de client (N12). Le compositeur n'a jamais à croire ce que dit le client sur son identité.
- **Événements** : anneau `silex-ring` de 64 Kio en `Memory` partagée + `Notification` du client (É6 6). Anneau plein → `overflow`, le client relit l'état par `hello`.
- **Époque** : chaque requête porte l'époque du compositeur ; une époque périmée rend `Restarted`, la liaison refait `hello` et recrée ses fenêtres.

### 7.2 Tampons partagés

- Une surface = une `Memory` **allouée par le client** (payée par son quota), deux tampons de `w × h × 4` octets, pas = `w × 4`, taille vérifiée par `handle_info` (N7) avant projection **en lecture seule** chez le compositeur (N9 : pas de faute si le client la détruit).
- `commit(fenêtre, tampon, zones ≤ 16)` : le compositeur **adopte** le tampon nommé, rend l'autre dans la réponse ; il ne relit jamais l'ancien. Rectangles copiés puis rognés à la surface avant usage.
- **« Scellé »** au sens d'un tampon qu'un client ne peut plus modifier après `commit` : **non requis**. Un client qui écrit dans le tampon adopté ne peut qu'abîmer sa propre image (déchirure de sa fenêtre) ; aucune décision ne dépend de ces octets. On évite ainsi un appel noyau de changement de droits par trame. Si le noyau offre plus tard le retrait de `WRITE` sur une `Memory` projetée, il pourra servir aux surfaces système (`picker`) sans changer le protocole.
- Format : 32 bits par pixel, **opaque** ; l'octet alpha est ignoré et forcé à 0xFF à la composition (Q 14). Le genre de tampon (`shm`, plus tard `gpu`) est un champ de `attach`.
- Bornes : surfaces ≤ taille de l'écran ; au plus 8 surfaces par application (décision Q 4) ; un seul `commit` retenu par fenêtre et par trame (les suivants remplacent : parade au déni de service, É6 15.2).

### 7.3 Ce que personne ne peut voir ni faire

| Menace | Parade |
|---|---|
| Lire la fenêtre d'une autre application | aucune méthode ne rend une surface ; `desktop` reçoit une liste (identité, titre, icône), jamais des pixels ; Alt+Tab sans vignettes |
| Capturer l'écran | ressource `screen-capture` accordée par `permd` (invite) ; la copie rendue exclut la couche système (le repère ne fuit pas) ; indicateur `vif` pendant une capture continue |
| Espionner le presse-papiers | `clipboard_set` copie dans le compositeur ; `clipboard_get(série)` exige la série d'un événement livré à ce client focalisé il y a < 2 s ; sinon ressource `clipboard-read` |
| Voler le focus, injecter des entrées | aucune méthode d'injection ; `activate(série)` exige une série récente ; sans elle, l'entrée du panneau clignote |
| Se placer au-dessus d'une demande | couches `system` > `overlay` > `panel` > `normal` ; une application ne crée que dans `normal` (+ ses menus) |
| Imiter une demande ou une barre de titre | barre de titre, puces, cadre `cadre_systeme`, bande « Silex » et repère dessinés par le compositeur hors de la surface du client ; une imitation n'accorde rien. **Fait en 0.76.0** : l'indicateur de confiance du panneau (qui reçoit le clavier, en négatif pour le système), hors d'atteinte des applications. Limite : ce qu'une application dessine dans sa fenêtre peut ressembler à une demande ; seul l'indicateur les distingue, jusqu'à la bande de confiance réservée visée en 0.77.0 (écrit le 2026-12-25 ; `docs/interface-bureau.md`, « Reconnaître le système ») |
| Recevoir une touche tapée pour une demande | (0.76.0) la touche tenue, sa répétition et la touche morte ne passent pas au destinataire suivant ; aucun lanceur ni sélecteur par-dessus une demande |
| Valider une demande par une frappe préparée | focus initial sur « Refuser », Entrée sans effet, boutons armés après 500 ms **et** un geste postérieur à l'apparition |

### 7.4 Séquences

```
client                        compositeur                          permd
  │ hello(version, notif) ──────▶ │  rend époque, anneau
  │ create_window(titre, min) ──▶ │  ─ configure(1040×720) ▶ (anneau)
  │ attach(fen, Memory, w, h) ──▶ │  handle_info : taille ≥ 2·w·h·4 ?
  │ commit(fen, A, zones) ──────▶ │  adopte A, rend B ; compose ; present
  │ ◀── frame_done(fen, t) ─────── │
  │ request(network, listen 8080)─────────────────────────────────▶ │
  │                               │ ◀── prompt(client, ressource, portée, raison) ─┤
  │   (la fenêtre passe « en      │  dessine la demande (couche system), arme à 500 ms
  │    demande » : aucune entrée) │  ── choix (anneau + notification) ─────────────▶ │
  │ ◀──────────────────────────── poignée réseau marquée (NetPolicy) ou refus ─────┤
```

## 8. Modèle de fils

| Processus | Fils | Partage | Séquentiel par choix |
|---|---|---|---|
| compositeur | 1 d'entrée ; 1 de composition ; réserve de rastérisation (`rt::pool`, taille = masque d'affinité) ; `n` de service du protocole | arbre des surfaces écrit par le seul fil de composition ; `commit` reçus par canal MPSC borné ; le fil d'entrée lit un **instantané immuable** (géométrie, focus) publié par échange atomique de pointeur | focus, couche système, routage des entrées : un seul fil (argument de sécurité) |
| application (boîte à outils) | fil d'interface (événements, `Ui::frame` : mise en page, mise en forme) ; rastérisation en bandes sur la réserve au-delà de 64 Kpixels ; texte > 64 Kio mis en forme par paragraphes sur la réserve | liste d'affichage immuable pendant la rastérisation ; bandes disjointes ; cache de glyphes par fil | `Ui::frame` : séquentiel par nature, < 2 ms |
| Fichiers | + fils de lecture des dossiers et de copie (tâches annulables, blocs de 1 Mio) | résultats par canal vers le fil d'interface, qui reste réactif | — |
| Terminal | + 1 fil de lecture du programme | grille sous `Mutex` court (lecteur → grille → rendu) | analyse VT |

`jaspe_text::Font` est `Sync` (mémoire des classes GDEF en `AtomicU8`, accès relâché : une valeur recalculée est la même) : une liste d'affichage, ses polices et la palette se partagent entre les fils de rastérisation ; chaque fil a son cache de glyphes et d'icônes.

Sur un cœur, tout se replie sur le fil d'interface ou de composition, sans changement de résultat. Preuves : `loom` sur l'instantané du compositeur, le canal des `commit` et le découpage en bandes ; Miri sur toutes les crates pures ; images de référence identiques à 1 et 4 fils.

## 9. Budget de performance

### 9.1 Temps (KVM, cible 60 images/s = 16,7 ms)

| Étape | 1280 × 800 (É6 16) | 1920 × 1080 |
|---|---|---|
| Entrée → événement au client | < 0,5 ms | < 0,5 ms |
| événement + `Ui::frame` (bouton cliqué) | < 1 ms | < 1 ms |
| Rastérisation d'un widget changé | < 1 ms | < 1 ms |
| Rastérisation d'une fenêtre pleine (texte dense) | < 4 ms | < 6 ms sur 1 fil, < 2 ms sur 4 |
| `commit` (appel + copie des zones) | < 0,1 ms | < 0,1 ms |
| Composition plein écran | < 4 ms | < 6 ms sur 1 fil, < 3 ms sur 4 |
| Zone de 100 × 100 | < 0,2 ms | < 0,2 ms |
| Déplacement de fenêtre (par trame) | < 8 ms | < 12 ms sur 1 fil |
| **Total clic → pixel** | **< 2 ms** (É6 16) | **< 3 ms** |

### 9.2 Mémoire

| Poste | Formule | 1280 × 800 | 1920 × 1080 |
|---|---|---|---|
| Tampon de balayage | `W·H·4` | 4,0 Mio | 7,9 Mio |
| Fenêtre (deux tampons) | `2·w·h·4` | 1040 × 720 : 5,7 Mio | plein écran : 15,8 Mio |
| Liste d'affichage + arbre sémantique | ≈ 100 o par élément | 2 000 éléments : 0,2 Mio | idem |
| Cache de glyphes | 1 Mio par fil de rastérisation | 1 à 4 Mio | 1 à 4 Mio |
| Icônes (masques + teintées) | É6 7.7 | < 0,5 Mio par application | idem |
| Fond du bureau (si surface cliente) | `2·W·H·4` | **8 Mio** | **15,8 Mio** |
| Fond peint par le compositeur (retenu, Q 2) | masque 1 bit | 0,12 Mio | 0,25 Mio |

Conséquence : avec un fond en surface cliente, le `desktop` dépasse seul son poste de 5 Mio (É6 16.1). Décision (Q 2) : le compositeur peint le fond lui-même, depuis un masque 1 bit.

## 10. Stratégie de test sur l'hôte

**Unitaires et Miri** pour toute crate pure, en TDD : le test d'abord, nommé par la propriété (`pan_stairs_match_reference`, `rtl_mirrors_row_children`). Sous Miri, chaque test a un plafond de temps de processeur (150 s sur la machine de travail, 300 s en CI, `check.sh`) : un test qui le dépasse s'allège sous `cfg(miri)` en gardant ses chemins (moins de cas, une bande de l'image de référence au lieu de l'image entière, `assert_reference_rows`), et sa version complète reste sur l'hôte. Un test ignoré sous Miri est compté à part par `check.sh`, jamais comme vert, et doit être inscrit dans `outils/miri-ignores.txt` (0.41.1) ; il (`cfg_attr(miri, ignore = …)`) nomme dans sa raison le test plus léger qui y parcourt les mêmes chemins : une empreinte d'échantillon prise sur l'hôte quand la version complète passe (polices variables à 600, crénage), la valeur cherchée sur l'hôte et ses voisins (calques dupliqués), un arbre ou une fenêtre réduits sous `cfg(miri)` (mise en page, bandes), un contre-exemple réduit à son cas, que le retrait de sa correction fait échouer (rendu incrémental).

**Images de référence** (rastériseur, widgets, écrans de `gallery`) :
- format PPM binaire (P6) ou PGM (P5) pour les masques, sans dépendance, lisible par tout outil ; somme FNV-1a 64 dans le nom du test ;
- `--bless` régénère, comme le banc graphique de l'étape 2 ; échec → image de différence écrite dans `target/raster-diff/` ;
- les références sont calculées par **notre** code, pas par un navigateur ; les captures Chromium des maquettes ne sont qu'une cible visuelle.

**Propriétés du rastériseur** (générateur pseudo-aléatoire déterministe à nous, graine affichée en cas d'échec) :
- la somme des couvertures d'un polygone fermé = son aire (± 1/256 par pixel de bord) ;
- translation entière exacte : rendre puis décaler = décaler puis rendre ;
- rendu par tuiles ou par bandes = rendu entier, octet pour octet ;
- aucun pixel écrit hors du rognage ; rognage idempotent ;
- un pan de `p` px donne exactement `p(p+1)/2` pixels retirés par coin ;
- teinte par poids = rendu direct du SVG recoloré (É6 6.3) ;
- aplatissement des courbes : écart ≤ 1/4 px.

**Entrées hostiles**, chacune avec un banc de mutation déterministe (hôte, sans dépendance) et, en local, `cargo fuzz` facultatif :

| Cible | Pourquoi hostile | Propriété |
|---|---|---|
| décodeurs de `silex-proto-*` (côté compositeur, `permd`, `fwd`) | tout client peut écrire n'importe quoi | aucune panique, bornes respectées, refus typé |
| texte non fiable (titres, raisons, notifications, sortie du terminal) | contrôles bidi, combinants empilés, 64 Kio sur une ligne | aucune panique, travail linéaire compté (« Bornes de travail » ci-dessous), contrôles retirés, isolat posé |
| analyse VT (`silex-term`) | sortie d'un programme quelconque | grille toujours valide |
| catalogues `.ftl` des applications | fournis par l'application | aucune panique, arguments inconnus refusés |
| polices (lecteur et mise en forme de `jaspe-text`) | **entrées hostiles** (décision du 9 décembre 2026) : une application pourra fournir ses propres polices | aucune panique ni boucle sur polices mutées ; travail borné par la taille du texte et de la police, compté |
| positions et tailles de mise en page (`Style::size`, `Layout::line_height`, origine du dessin, métriques verticales des polices) | champs publics, 430 000 lignes, ascendante de −32 768 unités, origine en `i32::MIN` | taille ramenée à 0..=512 px et interligne à 0..=4 096 px (`MAX_LINE_HEIGHT`) ; positions saturées aux bornes du 24.8 (8 388 607 px : les lignes au-delà s'empilent à la borne, jamais de valeur enroulée) ; `clippy::arithmetic_side_effects` interdit dans `jaspe-geom`, `jaspe-text` et `jaspe-raster` (voir ci-dessous) ; `tests/overflow.rs` |
| atlas d'icônes, `.tokens` | fichiers de `resources` | en-tête et sommes vérifiés, refus propre |
| `jaspe-svg-subset` (construction) | SVG recopiés | élément inconnu → erreur nommant l'icône |
| images (aperçus, plus tard) | fichiers de l'utilisateur | hors étape 6 (miniatures exclues, É6 2) |

### 10.1 Arithmétique vérifiée

`jaspe-geom`, `jaspe-text`, `jaspe-raster` et `jaspe-layout` interdisent `clippy::arithmetic_side_effects` : toute opération est saturée, vérifiée (`checked_*`, erreur ou `None`), ou porte une exception `#[expect(..., reason = "...")]` dont la raison donne la borne qui exclut le débordement. Exceptions de fonction dans `jaspe-raster` : mélange des couleurs (canaux ≤ 255), aplatissement des courbes, cellules du rastériseur et contours épais (coordonnées ramenées à ±2²⁸ avant tout calcul). Exceptions de module dans `jaspe-text` : lecteurs de tables (`cmap`, `kern`, `otl`, `mark`, `gsub`, `var`, `glyf`, `read`), dont les décalages sont formés de quelques valeurs lues sur 16 ou 32 bits (moins de 2³⁶, une assertion à la compilation exige des adresses de 64 bits), et `bidi` (indices bornés par le texte, niveaux ≤ 126). La mise en page (`paragraph.rs`), la mise en forme (`shape.rs`), la rastérisation des glyphes et leur cache (`glyph.rs`), et l'ouverture des polices (`lib.rs`), qui reçoivent des valeurs d'appelants, n'ont aucune exception.

### 10.2 Bornes de travail

Le texte et les polices sont des entrées hostiles : leur coût doit être prouvé, pas seulement mesuré. La mise en forme et la mise en page comptent leurs pas dans un `jaspe_text::Work` (un appel, un budget) : chaque tour d'une boucle dont la longueur dépend de l'entrée dépense au moins un pas, un contour ou une avance variable calculés en coûtent 64. Le budget par défaut (`Work::for_text`) vaut 65 536 + 256 pas par octet de texte ; s'il s'épuise, `shape` et `Paragraph::new` rendent un résultat dégradé mais cohérent (substitutions et attaches arrêtées), et `shape_with` et `Paragraph::with_work` rendent l'erreur typée `Exhausted`. Les tests de `crates/jaspe-text/tests/bounds.rs` ne lisent pas l'horloge : ils comptent les pas à deux tailles d'entrée (n et 4 n) et exigent un rapport d'au plus 4,5 (un coût quadratique en donnerait 16), et un plafond de pas par octet. Chaque borne a sa mutation tuée (la version quadratique, pas comptés compris, fait échouer le test).

| Entrée | Borne | Test (`tests/bounds.rs`) |
|---|---|---|
| marques empilées, attache GPOS (`mark`, `mkmk`) | une passe avant par recherche : la base est la dernière vue (C1) | `stacked_marks_attach_in_linear_work` |
| glyphes sautés par une recherche GSUB (ligatures, contextes) | liens « suivant non sauté » précalculés par passe : un pas par saut (C2) | `skipped_glyphs_cost_one_step_each` |
| substitution multiple et ligatures | tampon de sortie par passe, pas de déplacement au milieu ; tampon ≤ 4 × l'entrée (au moins 65 536), au-delà budget épuisé (M1) | `multiple_substitution_is_linear_and_bounded` |
| règle en contexte et recherches emboîtées | fenêtre de la règle recopiée, chaque modification payée à sa taille ; emboîtement ≤ 4 | `skipped_glyphs_cost_one_step_each`, `tests/shape.rs` |
| marques sans GPOS (repli) | englobant et avance calculés une fois par glyphe distinct et par appel (M7) | `fallback_marks_measure_each_glyph_once` |
| grappe géante dans une ligne étroite | dernière frontière de grappe tenue à jour : chaque glyphe vu au plus deux fois (I1) | `giant_cluster_wraps_in_linear_work` |
| séparateurs de paragraphe (classe B, U+001C à U+001E compris) | un paragraphe dur par séparateur, niveau du paragraphe lu une fois par ligne (I2, M4) | `paragraph_separators_cost_linear_work` |
| élision d'une ligne longue | largeur tenue à jour à chaque grappe retirée (I3) | `ellipsis_costs_linear_work` |
| `max_lines` sur un long texte | rien n'est mis en page au-delà de `max_lines` + 1 lignes (M7) | `lines_past_max_lines_are_not_laid_out` |
| `HVAR` (avances d'une instance variable) | liste de régions refusée si son nombre d'axes diffère de `fvar`, ligne refusée si elle a plus de références que de régions ; facteurs des régions calculés une fois par instance (`with_variation`, régions × axes, lus dans la police) ; écart d'un élément lu une fois par appel (R + G pas, et non R × G) (C3) | `incoherent_hvar_is_ignored`, `hvar_rows_are_read_once_per_item` |
| texte courant, deux polices de la charte | linéaire, environ 23 pas par octet | `nominal_text_cost` |
| cas nominal : 8 000 caractères de français, Atkinson 14 px, 600 px, graisses 400 et 600 | figé entre 20 et 25 pas par octet (24,4 et 23,4) : une recherche GSUB dont aucune couverture de tête ne touche le texte coûte un pas par glyphe et ne recopie rien ; l'avance d'une instance par défaut coûte un pas | `nominal_french_work_is_pinned` |
| glyphes géants (englobant démesuré, petite taille) | masque ≤ 4 em + 4 px de côté ; échec gardé : une rastérisation par position sous le pixel, aucune au dessin suivant (I5) | `tests/glyph.rs` : `masks_are_bounded_by_the_requested_size`, `failures_are_cached`, `big_entries_do_not_evict_the_cache` |
| interface (`jaspe-ui`) : une image | mise en page comptée comme ci-dessus, puis un pas par widget placé et par élément de liste d'affichage ; budget par défaut (`Ui::default_work`) = celui de la mise en page + 1 024 pas par widget + **256 pas par octet de texte vivant** (un texte courant en coûte une trentaine par octet pour une image entière : une étiquette de 64 Kio, la borne d'un texte, prend 12 % du budget ; avant 0.41.3 le texte n'était pas compté et une étiquette de 4 Kio ne s'affichait jamais) ; `Exhausted` sans rien perdre, l'image d'avant reste. **Dégradation sûre** : chaque image épuisée de suite divise par quatre la longueur des textes mis en forme (64 Kio, 16 Kio… 0 à la neuvième), les textes plus longs sont dessinés tronqués et comptés (`Ui::truncated_texts`), le reste de l'interface en entier ; une fenêtre ne reste donc jamais vide indéfiniment, la suite est déterministe, et un budget plus grand rend tout le texte ; aucune allocation en régime établi (compteurs `Ui::allocations` et `TextStore::shaped` constants sur 50 cycles de survol, focus et rendu) | `crates/jaspe-ui/tests/ui.rs` : `exhausted_budget_resumes_on_the_next_frame`, `steady_state_does_not_allocate` ; `crates/jaspe-widgets/tests/review3.rs` : `n2_default_work_covers_every_bounded_text`, `n2_a_short_budget_truncates_long_texts_and_draws_the_rest`, `n2_a_field_survives_its_truncated_text` |
| interface : entrées hostiles | 65 536 widgets, 256 éléments par widget (au-delà, comptés et perdus), 8 rognages emboîtés, 64 Kio par texte, 256 actions en attente ; événements aléatoires (coordonnées extrêmes, touches, molette saturée) sans panique | `hostile_inputs_never_panic`, `partial_renders_equal_full_renders_under_random_events` |

**`silex-comp-core` sur l'hôte** : scénarios rejoués sur une horloge simulée — une application tente de focaliser pendant une demande, clique avant 500 ms, colle sans geste, empile 100 `commit` dans une trame ; l'automate doit refuser.

## 11. Ce qui peut être développé et testé sur l'hôte dès maintenant

Sans attendre le noyau, les pilotes, `std` ni le compilateur de Silex (toutes `no_std` + `alloc`, testées par `cargo test` et Miri sur l'hôte) :

1. `jaspe-geom` ;
2. `jaspe-raster` (et sa fonction `build`) avec ses images de référence et ses propriétés ;
3. `jaspe-svg-subset`, puis la préparation des icônes et l'écriture de l'atlas (`jaspe-iconpark`) ;
4. la dérivation des jetons dans `xtask` (OKLCH, contrôles de contraste, binaire `.tokens`) et `jaspe-theme` ;
5. `jaspe-icons` ;
6. `jaspe-text` (maison, par paliers : le risque R2 est tranché par D 1) ;
7. `jaspe-layout` ;
8. `jaspe-ui` et `jaspe-widgets`, rendus par `jaspe-ui-headless` en PPM — la `gallery` existe sur l'hôte avant tout compositeur ;
9. `silex-proto-window`, `-notify`, `-netpolicy`, `-perm` (codage, décodage, bancs de mutation) ;
10. `silex-comp-core` ;
11. `silex-l10n` (formateurs, pluriels, pseudo-langues), si l'étape 3 ne l'a pas encore livrée.

Ce qui attend Silex : `jaspe-ui-window`, le binaire `compositor`, `session`, `desktop`, `picker`, les applications, et toute mesure de temps ou de mémoire réelle (scénarios QEMU). L'ordre de la feuille de route reste celui du propriétaire. Les points 1 à 6 sont commencés dans Jaspe (voir `README.md` pour l'état réel).
