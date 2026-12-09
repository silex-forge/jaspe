# Journal des versions de la boîte à outils graphique (`ui/`)

## 0.7.0 — 2026-12-09 · « Traits, jointures et bouts »

- `silex-raster` : `Rasterizer::stroke_polyline(points, closed, &StrokeStyle)` ; `StrokeStyle { width, join, cap, miter_limit }`, `LineJoin` (`Miter`, `Round`, `Bevel`), `LineCap` (`Butt`, `Round`, `Square`), sémantique de SVG (limite de pointe, point isolé dessiné seulement avec des bouts ronds ou carrés).
- Méthode : le trait est l'union de pièces toutes orientées dans le sens positif (un rectangle par segment, une pièce par jointure du côté extérieur du virage, une par bout, disques en quatre cubiques aplaties), rendue en non nul ; aucune intersection ni contour décalé à calculer, couverture exacte. Coût accepté : plus d'arêtes qu'un contour décalé, sans importance pour des icônes rastérisées une fois par taille.
- Entiers seulement : normales par racine entière, arrondies symétriquement (trait inversé ou en miroir = mêmes pièces) ; pointe et test de limite en `i128` ; coordonnées ramenées dans ±2²⁸, limite de pointe dans `1..=1 000`.
- Tests : trait plat = rectangle exact, bout carré (+ w/2 de chaque côté), bout rond (+ πr²), point isolé (disque, carré, rien), anneau carré en pointe exact (24² − 16²), biseau (− 2 px² par coin), coins ronds entre les deux, retour au biseau au-delà de la limite, points alignés ou confondus sans effet (y compris en pair-impair : aucune pièce superflue), traits inversés et en miroir égaux à ±2, fuzzing structuré (épaisseurs, limites et points hostiles) sans panique ni écriture hors du rognage ; référence relue `tests/ref/aa_strokes.pgm`.
- Mutations tuées : côté extérieur inversé, limite de pointe ignorée, pointe remplacée par un biseau, jointure ajoutée entre segments alignés, bout carré tourné, points confondus gardés, jointure de fermeture oubliée, orientation non corrigée, arrondi symétrique → par défaut, constante du cercle faussée, bout de départ oublié. Deux gardes sans effet observable retirées du code plutôt que testées (aire nulle, plafond d'épaisseur : les produits tiennent en `i128`).

## 0.6.0 — 2026-12-09 · « Courbes de Bézier »

- `silex-raster` : `Rasterizer::quad_to` et `cubic_to` (et leurs variantes `_within` à tolérance choisie), fonctions libres `flatten_quad` et `flatten_cubic` réutilisables hors du rastériseur (préparation des icônes).
- Aplatissement adaptatif en entiers : nombre de segments tiré des différences secondes des contrôles (`n = ⌈√(|d| / 4τ)⌉`, `⌈√(3|d| / 4τ)⌉` pour une cubique, norme `|dx| + |dy|` qui majore l'euclidienne), tolérance `τ` en 1/256 px (1/16 px par défaut, ramenée dans `1..=2²⁰`), au plus 256 segments par courbe ; chaque point évalué directement par la forme de Bernstein en `i64`, arrondi au plus proche : aucun flottant, dernier point exactement sur l'extrémité, courbe inversée = mêmes points.
- Tests : droites dégénérées en un segment, écart à la courbe ≤ tolérance + 1/256 px (courbes aléatoires, comparaison en flottant de test), nombre de segments qui double quand l'arc quadruple, borne de 256 segments sur courbes hostiles, aire d'un disque (cubiques et quadratiques, quatre rayons) = πr² à la corde près, symétries du disque (deux miroirs et transposition, ±1), courbes inversées = même masque octet pour octet, tuiles = rendu entier, courbe sans point courant = départ de contour, fuzzing structuré qui ne panique ni n'écrit hors du rognage ; référence relue `tests/ref/aa_curves.pgm`.
- Mutations tuées : diviseur de tolérance ×4, facteur 3 de la cubique retiré, `max` → `min` des différences secondes, plafond de la racine retiré, arrondi au plus proche → par défaut, borne de segments retirée, poids de Bernstein faussé, dernier point oublié, courbe sans point courant ignorée (quadratique et cubique), tolérance par défaut changée.

## 0.5.0 — 2026-12-09 · « Jetons de thème typés »

- `silex-theme` (`no_std`, sans `unsafe`, sans dépendance) : `build.rs` lit `docs/design/desktop/tokens.toml` (lecteur TOML réduit : tables, chaînes, entiers, listes d'une ligne ; `SILEX_TOKENS` pour un autre fichier) et génère des constantes typées ; toute incohérence (couleur mal formée, clés différentes d'un thème ou d'un schéma à l'autre, nom en double) fait échouer la compilation.
- `Scheme` (six schémas, nom affiché), `Theme` (sombre, clair), `AppPalette` (base neutre, états, schéma) par `app_palette(schéma, thème)` ; couleurs `Rgb` opaques, converties en mot du rastériseur par `argb()`.
- Mesures entières en px à 1× : `space`, `stroke`, `pan`, `strate`, `height`, `text`.
- Séparation vérifiée par le compilateur : `AppPalette` n'a pas `cadre_systeme` (test `compile_fail`) ; `SystemPalette` et `system_palette` n'existent qu'avec la fonctionnalité `system`, testée à part par `ui/check.sh`.
- Tests : valeurs lues conformes au fichier, formule de contraste WCAG recoupée avec les mesures de la charte (14,63 et 10,91), 22 couples de la charte 2.6 au-dessus de leur seuil AA (4,5:1 ou 3:1) pour les 6 schémas × 2 thèmes.

## 0.4.0 — 2026-12-09 · « Polygones anticrénelés par couverture exacte »

- `Rasterizer` : contours polygonaux quelconques (`move_to`, `line_to`, `close`, `polygon`) en virgule fixe 24.8, rendus par accumulation de couverture signée par rangée (cellules `cover`/`area`, en entiers) ; règles non nulle et pair-impair (`FillRule`) ; couverture arrondie sur 8 bits.
- Intersections calculées toujours par la même formule, arrondie vers −∞ : le rendu par tuiles ou par bandes est identique octet pour octet au rendu entier, et les arêtes partagées d'un pavage s'annulent exactement.
- Entrées hostiles : sommets ramenés dans ±2²⁸ (1/256 px), produits en `i64`, travail borné par le rognage (ce qui est à gauche est replié sur la première colonne), accumulateurs qui s'enroulent au lieu de déborder ; tampons réutilisés, aucune allocation après le premier rendu d'une taille donnée.
- `Canvas::fill_path` (mélange par couverture, rognage rectangle et pans) et `Mask::fill_path` (pré-rastérisation de masques).
- Tests : cas exacts (carré aligné, bords à mi-pixel = 128), indépendance de l'orientation, somme des couvertures = aire, pavage = 255 partout, translation entière exacte, symétrie miroir, monotonie, tuiles = rendu entier, rognage à pans respecté, fuzzing structuré sur polygones hostiles (coordonnées extrêmes, sommets confondus, auto-intersections, contours ouverts) ; références relues `tests/ref/aa_triangle.pgm`, `aa_star_nonzero.pgm`, `aa_star_evenodd.pgm`.
- Banc chronométré ignoré par défaut (`tests/bench.rs`) : aplat plein écran 1920 × 1080 en 0,18 ms, fenêtre type en 0,21 ms, 8 000 glyphes teintés en 2,3 ms, sur un fil.

## 0.3.0 — 2026-12-09 · « Surface, aplats et formes de la charte »

- `silex-raster` (`no_std` + `alloc`, sans `unsafe`) : `Canvas` sur un tampon de pixels emprunté `0xAARRGGBB` (BGRA/BGRX en mémoire, celui du tampon de trame), largeur, hauteur et pas vérifiés (`CanvasError`), au plus 16 384 px de côté ; le remplissage de fin de rangée n'est jamais écrit.
- Rognage par `PanRect` : rectangle ou forme à pans de la surface parente.
- Aplats rectangulaires et à pans en escalier exact, contour d'épaisseur entière (forme privée de sa forme intérieure, chaque pixel écrit une fois), strate dont seule la bande que la surface laisse visible est écrite (identique au peintre complet, vérifié).
- Mélange par couverture `blend` exactement arrondi, deux canaux à la fois, dans l'espace sRGB encodé (choix justifié dans le module `color`) ; `blend_span`, masques A8 teintés (`Mask`, `MaskView`, `blend_mask`) ; copie de bloc rognée (`blit`, `Pixels`).
- Toutes les boucles bornées par la surface ; aucune allocation pendant le dessin.
- Tests : modèles naïfs pixel par pixel sous rognages aléatoires, mélange comparé à la formule exacte, entrées hostiles (aucune panique, rien hors du rognage), images de référence relues `tests/ref/pan_stairs.ppm` (pans de 2, 4, 6) et `tests/ref/charter_shapes.ppm` (fenêtre, bouton, menu de la charte).

## 0.2.0 — 2026-12-09 · « Géométrie »

- `silex-geom` (`no_std`, sans `unsafe`, sans allocation) : `Point`, `Size`, `Rect` demi-ouvert dont tout résultat vide est `Rect::EMPTY` (intersection, union, inclusion, décalage et retrait saturés, miroir horizontal involutif dans un conteneur).
- Virgule fixe 24.8 (`Fixed`, `PointF`) : 1/256 px, la résolution de la couverture sur 8 bits ; partie entière par défaut et par excès, produit et quotient arrondis vers −∞ et saturés.
- `Span` (plage de rangée, différence en deux morceaux) et `PanRect` : rectangle aux coins coupés à 45° en escalier exact (charte 4.2), `p(p+1)/2` pixels retirés par coin, pan borné à la moitié du petit côté, forme intérieure d'un contour (pan `p − w`).
- `Region` : dégâts bornés à 16 rectangles ; rectangles couverts ignorés ou retirés, fusion gratuite des voisins, fusion la moins coûteuse quand elle est pleine ; englobant exact, aucun pixel perdu.
- `Scale` : facteur entier 1 à 8 seulement (la charte interdit les échelles fractionnaires).
- Aucune arithmétique non vérifiée (`clippy::arithmetic_side_effects` refusé dans la crate) ; 24 tests dont des propriétés sur entrées aléatoires et hostiles, sous Miri aussi.

## 0.1.0 — 2026-12-09 · « Espace de travail et outils de test »

- Espace de travail Cargo séparé `ui/` (édition 2024, chaîne de `rust-toolchain.toml`), lints stricts communs : `unsafe_code = "forbid"`, documentation obligatoire, conversions numériques signalées ; tests avec vérifications de débordement.
- `ui/check.sh` : `cargo fmt --check`, `cargo clippy --all-targets -D warnings`, `cargo test`, puis `cargo miri test` sur `nightly-2026-12-06` s'il est installé ; compilation bornée à 8 tâches.
- `silex-testkit` : générateur SplitMix64 déterministe (graine rejouable par `SILEX_SEED`, valeurs hostiles), FNV-1a 64, images PGM/PPM en texte (P2/P3) et comparaison aux références de `ui/tests/ref/` (`SILEX_BLESS=1` pour régénérer, image obtenue écrite dans `ui/target/raster-diff/`).
