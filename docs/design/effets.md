# Effets visuels futurs : transparence, flou, élévation, micro-effets 3D

> **Statut : conception et réservations (0.31.0).** Exigence de l'utilisateur : « prévoir transparence, flou et micro-effets 3D pour une version future de Jaspe ». Rien n'est livré : ce document dit comment ces effets entreront **sans rupture d'interface**, ce qui est déjà réservé, ce qu'ils coûteront, et comment ils se replient. Le point de vue du système (compositeur, protocole, sécurité) est dans `drafts/exigences-2026-12-11/04-effets-visuels-jaspe.md` de l'arbre de Silex ; ce document le suit sur tout ce qui touche le système et ne traite que l'interne de Jaspe.

## 1. Principes

1. **Le flou d'arrière-plan est calculé par le compositeur seul.** Une application ne reçoit jamais les pixels d'une autre (anti-objectif d'É6) ; elle **déclare** une région et un matériau du système (`Material::Frost`), le compositeur calcule le flou dans son propre tampon. Jaspe, côté application, ne contient donc **aucun** code de flou d'arrière-plan : seulement la déclaration.
2. **La couche système reste opaque** (invites, sélecteur, cadre de demande, connexion) : un chemin de confiance ne laisse rien voir de ce qui est derrière. `jaspe-ui` refusera d'appliquer opacité et matériau aux surfaces que le compositeur marque système (la palette `system` n'aura pas de jeton de verre).
3. **Rare et fonctionnel** : menus et bulles de la coquille, panneau, lanceur, notifications ; jamais le corps d'une fenêtre ni le texte dense. Les pans à 45° restent la signature : ni dégradés, ni coins arrondis.
4. **Toujours un repli opaque**, le même que le premier thème : quand l'utilisateur demande « Réduire la transparence » ou « Réduire les animations », quand le budget est dépassé, quand le pilote graphique tombe. Le repli est l'état par défaut d'aujourd'hui : ce n'est pas un mode dégradé à maintenir à part.
5. **Zéro coût inutilisé**, prouvé par compteur (§ 4).
6. **Temps constant quant au contenu** : le coût d'un effet ne dépend que de la surface et du rayon, jamais des valeurs des pixels (pas de raccourci sur une zone uniforme), pour ne rien laisser deviner du contenu d'une autre application par la mesure du temps.

## 2. Les effets, un par un

Coûts **mesurés** par `docs/design/effets-banc.rs` (code scalaire naïf, sans SIMD, une division par composante : une borne haute), sur un cœur de la machine de travail (Intel Core Ultra 9 285H, cœur 11, profil d'énergie « performance », meilleur de 31) ; les autres sont **estimés** et la méthode est dite.

| Effet | Modèle dans la liste d'affichage | Coût sur processeur | Budget de travail et de mémoire | Repli |
|---|---|---|---|---|
| **Opacité de groupe** (fondu d'apparition d'un menu, 80 ms) | `Item::Effect { opacity }` en tête de la liste de la racine de couche ; le sous-arbre se dessine dans un tampon hors écran de la taille de la couche, posé avec l'opacité | mesuré : pose de 300 × 260 à 0,9 = **0,13 ms** ; 1 280 × 800 = 2,0 ms. Plus le dessin du sous-arbre dans le tampon (celui d'aujourd'hui) | un tampon BGRA de la couche (300 × 260 : 304 Kio), pris à l'ouverture et rendu à la fin du fondu ; au plus `MAX_LAYERS` | opaque (aujourd'hui) ; sous « Réduire les animations », pas de fondu du tout |
| **Verre givré** (flou d'arrière-plan + teinte) | `Item::Effect { material: Some(Material::Frost) }` : **déclaration** traduite par `jaspe-ui-window` en `set_material(région, matériau)` ; la surface elle-même peint sa teinte `eleve` à l'opacité `effets.givre_opacite_*` | **par le compositeur.** Mesuré, flou de trois boîtes séparables (≈ gaussienne), somme glissante : coût **indépendant du rayon** (r = 4, 8, 16 : 3,6 à 3,7 ms pour 300 × 260 en pleine résolution). À **demi-résolution** (`effets.flou_reduction = 2`) : **1,05 ms** pour un menu, 2,0 ms pour un dialogue de 480 × 320, 16 ms pour 1 280 × 800. Estimé à quart de résolution : ≈ 0,3 ms pour un menu (surface ÷ 4) ; avec des voies SIMD de 16 bits (somme glissante sur 8 composantes à la fois) : encore ÷ 4 à ÷ 8 | **3 ms par image pour tous les effets** (budget du système) ; un tampon de composition en mémoire vive (+ L × H × 4, pris seulement quand un effet est visible) ; **cache** : le flou n'est refait que si la région dessous, étendue du rayon, est abîmée — au repos, zéro calcul ; tuiles de 64 × 64 avec une marge égale au rayon, un pixel écrit par un seul fil | teinte opaque `eleve` (le menu d'aujourd'hui) ; trois images de suite au-delà du budget → opaque jusqu'à la fin, compté |
| **Ombre douce** (élévation) | `Item::Effect { elevation }` : l'élévation 1 à 3 choisit rayon, décalage et opacité (`effets.ombre_*`) ; la strate reste dessinée dessous | mesuré : masque A8 d'un menu flouté (r = 8) **1,0 ms**. Mais la forme ne change pas d'une image à l'autre : l'ombre d'une boîte à pans se construit **une fois** par (rayon, pan) en quatre coins et deux bandes (neuf morceaux), puis se pose en O(périmètre) — estimé < 0,05 ms par pose | quelques Kio par (rayon, pan) ; cache borné en octets comme celui des icônes | la strate seule (aujourd'hui) |
| **Élévation et enfoncement** (bouton pressé : 1 px et ombre réduite) | état du widget, déjà connu (`pressed`) : un décalage de 1 px des éléments du bouton | rien de plus qu'un redessin (aujourd'hui, l'appui redessine déjà le bouton) | aucun | sous « Réduire les animations » : pas de décalage (`Effects::press_depth = 0`) |
| **Reflets et inclinaison légère** (tuile du lanceur au survol, ≤ 3°) | réservé : une transformation **pendant l'animation seulement**, jamais permanente (le texte reste sur la grille des pixels) ; au repos, la tuile est dessinée droite | estimé : échantillonnage bilinéaire de la tuile (96 × 96) ≈ 0,05 ms par image (≈ 2 × le coût de l'opacité par pixel) | un tampon de la tuile pendant l'animation | aucune inclinaison |
| **Transitions** (ouverture d'une fenêtre 0,98 → 1 en 120 ms, fondus) | par le compositeur (fenêtres) ou par la couche (menus) ; courbe « sortie » `effets.courbe_*` (cubique de Bézier, en millièmes), jamais de rebond | estimé : mise à l'échelle bilinéaire d'une fenêtre de 1 040 × 720 ≈ 1 ms par image | aucune animation de fond : seulement sur un geste ; zéro réveil au repos | changement instantané |

**Contraste garanti sur fond flou.** Le texte posé sur le verre doit garder 4,5:1 quel que soit ce qui est derrière. Plutôt que de mesurer le fond à chaque image, la teinte du verre a une opacité minimale choisie pour le pire cas : `eleve` à l'opacité `effets.givre_opacite_*` sur un fond **noir** et sur un fond **blanc**. Le test `text_on_frost_keeps_its_contrast_over_any_background` (`jaspe-theme`) le vérifie pour `texte` et `texte_doux` dans les douze palettes ; 230/255 (≈ 0,90) passe. Une région d'opacité effective inférieure à `effets.entree_opacite_min` (0,8) laisse passer les clics (contre le détournement de clic) ; le verre est au-dessus de ce seuil (vérifié par `effects_come_from_the_effect_tokens`).

## 3. Ce que le compositeur devra fournir

- Le calcul du flou d'arrière-plan, dans son tampon, à partir des régions déclarées (`set_material`), avec cache par région et rayon d'extension des dégâts.
- Un tampon de composition en mémoire vive quand un effet est visible (relire le tampon de balayage est trop lent), rendu après 2 s sans effet.
- La mesure du budget des effets (3 ms par image) et la bascule au repli, comptée.
- La transmission des préférences (`EffectPrefs` : « Réduire la transparence », « Réduire les animations ») avec le thème ; une application ne les lit pas elle-même : `jaspe-ui` ne produit plus d'effets quand elles sont actives.
- Pour les fenêtres : opacité et transformation dans la scène (`opacity`, `transform`), réservées dans `silex-comp-core`.

## 4. Ce qui est réservé dès 0.31.0 (sans coût)

| Réservation | Où | Preuve que rien ne coûte |
|---|---|---|
| `Item::Effect { rect, opacity, elevation, material }` et `Material::Frost` | `jaspe_ui::display` | le rendu l'ignore (repli opaque) : `reserved_effects_leave_the_menu_pixels_unchanged` compare au pixel un menu avec et sans effets ; emprise vide |
| `LayerEffects { opacity, elevation, material }` (défaut : 255, 0, aucun) sur chaque couche flottante ; `Ui::set_layer_effects`, `Ui::layer_effects` | `jaspe_ui` | `FrameStats::effects` compte les listes redessinées qui portent un effet : **0** image après image tant qu'aucune couche n'en a (`layer_effects_cost_nothing_until_used`) ; la liste d'une racine sans effets est identique à celle d'avant |
| Jetons `effets.*` (rayons de flou, réduction, opacités du givre et des ombres, seuil des entrées, élévation, inclinaison, enfoncement, durées, échelle d'ouverture, courbe) | `design/tokens.toml` → `jaspe_theme::effects` | constantes de compilation, aucune lecture à l'exécution |
| `Effects::derive(thème, EffectPrefs)` : valeurs d'un thème ; tout à zéro ou opaque sous les préférences réduites | `jaspe_theme` | `reduced_preferences_turn_the_effects_off` |

Ce qui viendra sans changer ces interfaces : le dessin hors écran d'une couche à opacité < 255 (dans `Ui::render`, à la rencontre de l'`Item::Effect`, borné par `MAX_LAYERS` tampons), les ombres douces en neuf morceaux, l'enfoncement des boutons, et la traduction de `Material` en `set_material` par `jaspe-ui-window`.

## 5. Plus tard, sur carte graphique

La liste d'affichage est déjà l'interface du futur rendu GPU (É6 7.10) : `Item::Effect` y devient un groupe rendu dans une cible intermédiaire, et le flou, l'opacité et les transformations sont les opérations qui y gagnent le plus. Seul le compositeur soumet du travail à la carte et ses shaders sont les siens, compilés à sa construction ; une application ne fournit jamais de shader. Si le pilote accéléré tombe, le compositeur revient au rendu processeur avec « Réduire la transparence » forcé.

## 6. Questions laissées au système

V1 à V6 de `04-effets-visuels-jaspe.md` (révision de la charte, effets par défaut selon la mesure au premier démarrage, verre dans les barres latérales des applications, jalon) ; la charte (14) dit désormais que ces effets sont **prévus**, et non exclus.
