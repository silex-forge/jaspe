# Système de design de Jaspe

Ce dossier contient la direction artistique, « pierre taillée », et la charte graphique du bureau de Silex. Jaspe, la boîte à outils graphique, en est l'implémentation. On y trouve aussi les jetons de conception, que Jaspe lit à la compilation, et des maquettes HTML statiques.

## Contenu

| Chemin | Ce que c'est |
|---|---|
| `charte.md` | La charte, en français. Elle couvre l'intention, les principes, les couleurs et les schémas, la typographie, la grille et les icônes. Elle décrit ensuite les composants et leurs états, puis la sécurité visible : demandes, indicateurs, sélecteur, pare-feu, stockage. Viennent ensuite les applications, les réglages, le mouvement, la localisation et la rédaction. Elle se termine par les besoins de la boîte à outils, les exclusions et les choix à confirmer. |
| `outils/sources.toml`, `outils/dimensions.toml`, `outils/construire.py` | Les sources des jetons : teintes, chromas et clartés (couleurs), puis géométrie, typographie, mouvement. `construire.py` (avec `outils/couleur.py`) en dérive `tokens.toml` par la règle 2.3 de la charte et écrit les tableaux de valeurs et de contrastes de la charte (2.1, 2.2, 2.6) ; il échoue si un contraste manque. `--verifier` (lancé par `check.sh`) échoue si `tokens.toml` ou la charte divergent des sources. |
| `outils/regenerer-references.sh` | Une commande après un changement de sources ou de logo : jetons, charte, maquettes, toutes les images et empreintes de référence, captures, planches des logos ; puis tout revérifié. Les images se relisent ensuite à l'œil. |
| `tokens.toml` | Les jetons de conception, **dérivés, à ne pas éditer à la main** : couleurs des deux thèmes et des six schémas (un par pierre, Galet par défaut), dimensions, polices, icônes, règles de longueur, mouvement. **C'est ce que lit `jaspe-theme`** à la compilation. Le chemin se change par la variable `JASPE_TOKENS`. |
| `mockups/src/` | Les sources des maquettes : gabarits HTML, `base.css` (styles écrits à la main), `_icones.svg` et `_bascule.js`. Ne pas ouvrir directement. |
| `mockups/construire.py` | Il assemble les maquettes : `jaspe.css` (variables tirées de `tokens.toml` + `base.css`) et une page autonome par gabarit. Il vérifie aussi les contrastes WCAG de chaque couple employé, dans les deux thèmes et les six schémas. Il refuse tout effet que le rendu sur processeur ne sait pas faire : flou, dégradé, opacité, transformation, rayon, ombre floue, animation, transition, filtre, couleur translucide, ressource distante. Python 3.11 ou plus récent, bibliothèque standard seulement. |
| `mockups/*.html`, `mockups/jaspe.css` | Les pages produites, versées pour être ouvertes telles quelles : `index.html`, `bureau.html`, `composants.html`, `fichiers.html`, `terminal.html`, `autorisations.html`. |
| `mockups/captures/` | Des captures JPEG des maquettes, faites avec Chromium. Elles servent de cible visuelle, pas de référence au pixel près. |

Les polices et les icônes sont dans `../assets/`. On y trouve `assets/fonts/` (Atkinson Hyperlegible Next et JetBrains Mono, SIL OFL 1.1) et `assets/icons/iconpark/` (IconPark, Apache-2.0), chacun avec son `NOTICE`. Les maquettes chargent les polices par un chemin relatif.

Les icônes des maquettes sont des dessins simples faits pour elles « dans l'esprit d'IconPark » (`mockups/src/_icones.svg`). Ce ne sont pas les SVG IconPark : ces derniers sont compilés en atlas par la crate `jaspe-iconpark`.

## Reconstruire et voir

```sh
python3 -I design/mockups/construire.py               # depuis la racine du dépôt
python3 -I design/mockups/construire.py --contrastes  # affiche aussi les contrastes
```

Ouvrir ensuite `design/mockups/index.html` dans un navigateur. Les pages n'ont aucune ressource distante.

La construction s'arrête en erreur (« DÉFAUT », code de sortie 1) dans trois cas : un contraste sous son seuil, le curseur du terminal (couleur `encre`) sous 3:1, ou un effet interdit dans une maquette.

## Ce qui reste dans le dépôt de Silex

La charte cite des outils qui ne sont pas recopiés ici. Ils restent pour l'instant dans l'arbre de Silex qui a produit `tokens.toml` :

- l'outil de dérivation des couleurs (OKLCH, contrastes garantis) ;
- ses sources (`sources.toml`, `dimensions.toml`) ;
- les retouches déclarées des icônes (`retouches.toml`) ;
- le script de capture ;
- les maquettes `schemas.html` et `parametres.html`.

Dans Jaspe, `tokens.toml` est versé tel quel et fait foi. Le reporter dans Rust, ou le recopier ici, est un travail à venir.

## Licences

La charte, les jetons et les maquettes suivent la licence de Jaspe (MIT ou Apache-2.0). Les polices (SIL OFL 1.1) et les icônes IconPark (Apache-2.0) gardent leur licence : voir `../NOTICE`.
