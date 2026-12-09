# Questions ouvertes : charte, jetons et conception du bureau

Questions relevées pour Jaspe (boîte à outils graphique) et l'étape 6 de Silex (le bureau). **État au 9 décembre 2026** : Q 1 à Q 6 sont tranchées (paragraphes « Décision »), ainsi que les décisions D 1 à D 3 en fin de document ; les autres questions restent des recommandations à trancher par le propriétaire. Les références « É6 » et « CE » désignent des documents du dépôt de Silex.

Brouillon du 9 décembre 2026. Sources : charte (`design/charte.md`), jetons (`design/tokens.toml`), conception de l'étape 6 (« É6 », `docs/design/2026-12-07-silex-etape-6-bureau.md` du dépôt de Silex), conception d'ensemble (« CE », `docs/design/2026-12-07-silex-os-design.md` du dépôt de Silex), étape 3 (« É3 »). Chaque question cite le texte, puis donne une recommandation. Les maquettes suivent déjà ces recommandations. Classées par importance.

---

### Q 1 — Les quotas changent-ils en cours d'exécution ? (contradiction)

- É6 9.4 : « Les réglages prennent effet au prochain lancement pour la mémoire et le disque […], tout de suite pour le budget et l'affinité (N13, N14 : `MANAGE` sur le processus, par la session). » É6 13 : « N12, N13 et N14 (budget et affinité ajustés en cours d'exécution par la session) ».
- CE, décision 16 : « aucun appel pour changer le quota, le budget, la bande ou le masque d'un processus lancé ; le réglage vaut au lancement suivant ». CE, décision 17 : l'affinité se fixe « avant le démarrage, comme le budget ». É3 N13 : `process_set_budget` « (`MANAGE`, avant démarrage) ».

**Recommandation** : aligner É6 sur la conception d'ensemble. Tous les quotas valent au prochain lancement ; Réglages l'écrit et propose « Relancer maintenant » (maquette `autorisations.html`, état « Réglages »). Aucun appel noyau ajouté (É6 13 dit « aucun ajout nouveau »). Corriger É6 9.4 et 13.

**Décision** : retenue. Un quota modifié prend effet **au prochain lancement** de l'application ; Réglages propose « Relancer maintenant ».

### Q 2 — Le fond du bureau ne tient pas dans le budget mémoire

- É6 16.1 : « le fond du bureau est sa surface `background` (5.4) » ; É6 5.2 : une surface contient « **deux** tampons ARGB 8888 » ; budget : « `desktop` (panneau, icônes, catalogues) | 5 ».
- Calcul : 2 × 1280 × 800 × 4 = 8 Mio (15,8 Mio en 1920 × 1080), plus que tout le poste du `desktop`.

**Recommandation** : le **compositeur peint le fond lui-même** (aplat `bureau` + motif conchoïdal en masque 1 bit pré-rastérisé, ≈ 0,25 Mio en 1080p, lu dans `resources`). Le `desktop` ne garde qu'une surface de panneau (56 × H). Le compositeur dessine déjà les décorations ; c'est quelques dizaines de lignes. Gain ≥ 8 Mio sur la cible de 64 Mio.

**Décision** : retenue. Le fond du bureau est **peint par le compositeur** depuis un **masque 1 bit** (aplat `bureau` + motif) ; le `desktop` n'a plus de surface de fond.

### Q 3 — Le curseur du terminal (et la marque du panneau) sont invisibles en clair

- Charte 8.3 : « Curseur bloc en `accent` » ; charte 2.5 : le terminal n'applique l'accent « qu'au curseur (`accent`) ».
- Mesuré : `accent` sur le fond du terminal clair (`#FFFFFF`) = 1,77 à 1,95:1 selon le schéma ; sur `systeme` clair 1,40 à 1,54:1. WCAG 1.4.11 demande 3:1 pour un élément graphique nécessaire (le curseur l'est).

**Recommandation** : curseur en **`encre`** (= `accent` en sombre, donc rien ne change en sombre ; 5,36 à 6,18:1 en clair). Même règle pour la marque Silex du panneau. `construire.py` des maquettes vérifie désormais `encre`/fond du terminal ≥ 3:1. Corriger charte 2.5 et 8.3.

**Décision** : retenue. Le curseur du terminal est en couleur **`encre`** (contrôle ≥ 3:1 dans `design/mockups/construire.py`).

### Q 4 — « Au plus 3 surfaces par client » est trop juste

- É6 5.2 : « Au plus 3 surfaces par client (une fenêtre, un menu, une bulle) ».
- Charte 6.8 : « Sous-menu : chevron […] » (menu + sous-menu = 2 surfaces) ; charte 6.9 infobulle au focus pendant qu'un menu est ouvert ; É6 10 : un gestionnaire de fichiers avec « propriétés » ; rien n'interdit deux fenêtres de Fichiers (É6 11 dit seulement que le terminal multiplie les processus).

**Recommandation** : **8 surfaces par client** (fenêtres et surfaces attachées confondues), la mémoire étant de toute façon payée par le quota du client ; profondeur de menus attachés ≤ 2. La borne ne sert qu'à dimensionner la table du compositeur.

**Décision** : retenue. **8 surfaces par application**.

### Q 5 — Le cache de glyphes : par fil ou par processus ?

- É6 3.4 : « cache de glyphes **par fil** (pas de verrou ; une copie de plus en mémoire, 1 Mio par fil au plus) ».
- É6 7.6 : « cache de glyphes de 1 Mio par processus (LRU) ».

**Recommandation** : **par fil de rastérisation, 1 Mio chacun**, la réserve étant bornée par l'affinité (2 fils par défaut, charte 7.6) ; corriger É6 7.6 et compter 1 à 4 Mio par application dans É6 16.1.

**Décision** : retenue. Cache de glyphes **par fil, 1 Mio** (`jaspe_text::GlyphCache`, éviction du moins récemment servi, déjà livré).

### Q 6 — Taille des cibles : 32 px demandé, 24 et 28 dans la charte

- Exigence de cette commande : « cibles ≥ 32 px au pointeur ».
- Charte 4.5 : « Aucune cible de pointeur sous 24 × 24 px » ; charte 6.1 : boutons de fenêtre « de 32 × 28 » ; charte 6.13 : puce de barre de titre 24 × 24 ; charte 6.11 : case à cocher « dans une cible de 24 » ; jeton `hauteur.cible_min = 24`.

**Recommandation** : garder 24 comme **minimum absolu** (WCAG 2.2 2.5.8), viser **32** partout où la place le permet : boutons de fenêtre 32 × 32 (la barre de 36 les contient avec l'arête de 2 px), zone sensible de 32 autour des puces de barre de titre et du bouton fermer des onglets, case à cocher cliquable par son libellé. Ajouter dans `dimensions.toml` : `cible = 32` est la règle, `cible_min = 24` l'exception justifiée.

**Décision** : retenue. Cibles de **24 px minimum, 32 visé** ; boutons de fenêtre **32 × 32**.

### Q 7 — Les cibles de performance sont à 1280 × 800, l'exigence est 60 i/s en 1080p

- É6 16 : « Sous QEMU + KVM, 1280 × 800 » ; É6 16.1 : « Arène DMA (dont tampon d'écran 4 Mio) ».
- En 1920 × 1080 : tampon de balayage 7,9 Mio, une fenêtre plein écran 15,8 Mio en double tampon.

**Recommandation** : mesurer aux **deux** définitions dès 6.2 ; garder < 64 Mio au repos à 1280 × 800 (cible de la feuille de route) et publier le chiffre 1080p à côté ; ajouter « déplacement d'une fenêtre à 60 i/s en 1080p sur 4 fils » aux cibles (budget détaillé dans `architecture.md` § 9).

### Q 8 — L'indicateur « application ralentie » n'est pas dessiné

- É6 9.7 : « une application ralentie par son budget porte, dans son entrée du panneau, un indicateur discret ». La charte (6.2) ne le définit pas.

**Recommandation** : pastille `systeme` de 18 px au coin de fin du lanceur, horloge de 16 au trait, contour `bordure_forte`, infobulle « Atelier web — ralentie par sa part de processeur » (maquette : panneau, entrée « Atelier web »). Forme, pas couleur.

### Q 9 — Le sélecteur de fenêtres (Alt+Tab) n'a pas de dessin

- É6 8.2 : « Sélecteur de fenêtres (`Alt+Tab`) : vignettes **non** — liste d'identités et de titres ». La charte n'en parle pas.

**Recommandation** : surface flottante `eleve` centrée, lignes de 40 px comme le lanceur (icône 32, nom vérifié, titre en `texte_doux`), choisie = `selection` + barre `encre` + anneau de focus (maquette `bureau.html`, état « Alt+Tab »). L'ajouter à la charte 6.3.

### Q 10 — Courbes à l'exécution : exclues par la charte, nécessaires aux glyphes

- Charte 13.2 exclut « courbes et arcs à l'exécution (hors pré-rastérisation des icônes et du motif) ».
- É6 7.2 : `jaspe-raster` dessine « chemins (droites, quadratiques, cubiques) […], traits (épaisseur, jointures, bouts) » ; É6 7.6 : les glyphes sont rastérisés à l'exécution dans un cache.

**Recommandation** : charte 13.2 : « hors pré-rastérisation des icônes, du motif **et des glyphes (cache)** ». Dans `jaspe-raster`, les traits (jointures, bouts) passent derrière une fonction `build` que seul `xtask` active : le code d'exécution ne garde que le remplissage de chemins pour les glyphes.

### Q 11 — Le jalon 6.3 est trop gros

- É6 17, 6.3 : « Décorations, déplacement, redimensionnement, agrandir, fermer, raccourcis réservés, répétition des touches ; jetons, schémas de couleur, atlas IconPark, `theme_changed` ; **tous les widgets de 7.5** ; application `gallery` ».

**Recommandation** : couper en 6.3 (décorations et gestion des fenêtres) et 6.4 (thèmes, icônes, widgets, `gallery`), ce qui décale les versions (6.N → 0.(33+N).0 jusqu'à 6.9 = 0.42.0). À défaut, déplacer l'atlas et les jetons dans une piste hôte préalable (Q 18).

### Q 12 — Curseur clignotant contre « zéro réveil au repos »

- É6 5.3 : « Au repos : zéro réveil » ; É6 16.2 : réveils du `desktop` ≤ 1 par minute. Charte 8.3 : « clignotement désactivable » (activé par défaut implicitement) ; charte 10 : « rien qui bouge en permanence, sauf le curseur du terminal ».

**Recommandation** : clignotement **désactivé par défaut** (cohérent avec charte 10 : « À l'étape 6, aucune animation n'est réalisée ») ; s'il est activé, il s'arrête après 10 s sans frappe.

### Q 13 — Les fenêtres se détachent mal du fond

- Charte 6.1 : fenêtre « contour 1 px `bordure` ». Mesuré : `bordure`/`bureau` = 1,74:1 en sombre, **1,03:1 en clair** ; `surface`/`bureau` = 1,08 en sombre, 1,44 en clair ; seule la strate (1,14 sombre, 1,72 clair) marque le bord.

**Recommandation** : un jeton `contour_fenetre` = `bordure_forte` en clair, `bordure` en sombre (dérivé dans `sources.toml`, ≥ 3:1 contre `bureau` en clair). Faible coût, gain net de lisibilité des fenêtres superposées inactives. Non appliqué dans les maquettes, pour rester fidèle à la charte actuelle.

### Q 14 — ARGB prémultiplié pour des surfaces toutes opaques

- É6 5.2 : « deux tampons ARGB 8888 prémultipliés » et « Toute surface est **opaque** » ; É6 5.2 encore : le compositeur « ne fait que copier ou mélanger des pixels ».

**Recommandation** : format **XRGB 8888** en 1.0 (alpha ignoré, forcé à 0xFF), copie de lignes pure, aucun mélange de surfaces ; « mélanger » ne vaut que pour les glyphes et icônes du compositeur. Le champ de format reste dans `attach` pour plus tard.

### Q 15 — Qui signe les notifications du système ?

- Charte 6.12 : les notifications « montrent toujours, en tête et dessiné par le système, le nom vérifié de l'application qui notifie ». É6 4.3 en émet sans application (« L'affichage a redémarré », « a atteint sa limite de mémoire »).

**Recommandation** : en-tête « Silex » précédé du bouclier, comme la bande système, mais sans repère (une notification n'accorde rien) ; maquette `terminal.html`.

### Q 16 — Chiffres et phrases périmés dans É6

| Où | Texte | Correction |
|---|---|---|
| É6 7.7 | « vérifié sur les **74** SVG recopiés par la charte » | charte 5.1 : **73** fichiers |
| É6 7.7 | « environ 2 680 SVG — nombre à vérifier » | charte 5.1 : « 2 658 dessins sous `source/` (vérifié) » |
| É6 9.2 | « la charte, 7.2, est à aligner » | la charte 7.2 l'est déjà (focus sur « Refuser ») : retirer |
| É6 7.11 | les crates de logique « servent aussi à la console de l'étape 3 » | É3 10 : la console emploie « Police bitmap Spleen […] PSF2 (lecteur `silex-psf`) » : retirer ou écrire « pourront servir » |
| É6 7.5 | l'en-tête « \| Widget \| Utilisé par \| » apparaît deux fois | supprimer la première table vide |
| É3 10 | glyphe absent : « `?` encadré » | charte 3.3 : « Jamais un « ? » » — acceptable pour la console texte, à dire explicitement |

### Q 17 — Deux crates de plus : `jaspe-geom` et `silex-comp-core`

- É6 7.2 liste huit crates ; la géométrie y est implicite dans `jaspe-raster`, et toute la logique du compositeur dans son binaire.

**Recommandation** : ajouter `jaspe-geom` (types partagés par rastériseur, mise en page, protocole ; évite que `jaspe-layout` dépende de `jaspe-raster`) et `silex-comp-core` (focus, couches, demandes, presse-papiers, dégâts en logique pure) : la logique de sécurité du compositeur devient testable sur l'hôte et sous Miri, le binaire reste sous 6 000 lignes.

### Q 18 — Peut-on commencer les crates pures sur l'hôte avant la fin de l'étape 5 ?

- Ordre du propriétaire : noyau, pilotes, fichiers, `std`, compilateur, **puis** bureau ; É6 7.11 : « développé sur Silex même ».
- Mais : les crates de logique sont `no_std` + `alloc` (É6 7.11), testées « sur l'hôte et sous Miri » (É6 7.12), et le risque R2 (pile de texte) se tranche mieux tôt.

**Recommandation** : ouvrir une **piste hôte 6.0** limitée aux crates pures (liste dans `architecture.md` § 11), sans version ni jalon, jamais au détriment du jalon noyau en cours, avec ses tests. Le développement « sur Silex » commence en 6.1 comme prévu. À trancher par le propriétaire.

**Suite donnée** : ces crates pures forment désormais le projet Jaspe, développé et vérifié sur l'hôte (`./check.sh`, Miri compris).

### Q 19 — « Interrupteurs » demandés, exclus par la charte

- Cette commande demande des « interrupteurs » dans la planche ; charte 14 : « Interrupteur (switch) : remplacé par le segment à deux options, qui nomme les deux états ».

**Recommandation** : suivre la charte ; la planche montre le segment « Arrêté / En marche » à la place de l'interrupteur, avec la raison.

### Q 20 — La demande d'autorisation en 1280 × 720

- Charte 7.2 : largeur fixe 400 px, « hauteur libre ». Mesuré dans la maquette : ≈ 650 px pour la demande du pare-feu avec ses détails ; il reste 720 px d'écran.

**Recommandation** : sous 800 px de haut, la phrase d'explication et « Détails techniques » se replient (la maquette le fait) ; au-delà, la demande défile dans sa propre zone, boutons toujours visibles. L'écrire dans la charte 7.2.

---

## Décisions ajoutées

### D 1 — Mise en forme du texte : maison, par paliers

`jaspe-text` met le texte en forme avec son propre code, par paliers : **(1)** latin, grec, cyrillique (fait : GSUB, marques GPOS, crénage, repli) ; **(2)** bidirectionnel selon **UAX #9** ; **(3)** arabe (formes contextuelles, ligatures obligatoires). Les **écritures indiennes** sont **hors périmètre**. Aucun `harfrust`, `rustybuzz`, `skrifa` ni `unicode-bidi` n'est embarqué : la boîte à outils reste sans dépendance tierce (le risque R2 de l'étape 6 est tranché ainsi).

### D 2 — Virgule fixe 24.8

Coordonnées et métriques en **virgule fixe 24.8** (`jaspe_geom::Fixed`) : 1/256 px de résolution, ±8 388 607 px de portée, sans flottant (résultats identiques sous Miri et en `no_std`).

### D 3 — Noms des crates

Les crates de la boîte à outils s'appellent **`jaspe-*`** (`jaspe-geom`, `jaspe-raster`, `jaspe-svg-subset`, `jaspe-theme`, `jaspe-icons`, `jaspe-iconpark`, `jaspe-text`, puis `jaspe-layout`, `jaspe-ui`, `jaspe-widgets`…). Les crates propres au système gardent le préfixe `silex-` (`silex-proto-*`, `silex-comp-core`, `silex-term`, `silex-l10n`).
