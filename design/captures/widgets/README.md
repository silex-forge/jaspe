# Planches des widgets

Rendues par Jaspe lui-même (`jaspe-ui` et `jaspe-widgets`, rastérisation sur le processeur), schéma par défaut Galet, dans les deux thèmes. Chaque widget est dessiné seul dans une fenêtre, dans l'état indiqué, puis découpé avec 4 px de marge et posé sur `surface`. Les empreintes de ces images sont vérifiées par les tests (`tests/ref/widgets_*.fnv`) ; pour les refaire : `JASPE_BLESS=1 cargo test -p jaspe-widgets`, puis `design/outils/ppm_vers_png.py` sur les PPM de `target/raster-diff/`.

| Planche | Contenu, rangée par rangée |
|---|---|
| `boutons-cases-segments-*.png` | bouton au repos, survolé, pressé, focus au clavier, inactif, compact ; principal (repos, survol, focus), danger, destructif ; avec icône, destructif avec icône, icône seule, icône seule compacte au focus, élidé à 320 px ; barre d'outils (repos, survol, focus, inactif), bouton large ; case au repos, cochée, au focus, inactive ; interrupteur (segment) arrêté, en marche au focus, survol de l'autre option |
| `champs-*.png` | champ vide avec indice, rempli, au focus avec curseur, sélection complète, en erreur, inactif |
| `barre-outils-*.png` | barre d'outils de `fichiers.html` (Précédent, Suivant inactif, Dossier parent, séparateur, place, « Nouveau dossier », Plus d'actions) : au repos, outil survolé, outil appuyé, focus au clavier sur le dernier membre, barre inactive, focus en droite-à-gauche (flèches de sens inversées) |
| `listes-*.png` | liste au repos, rangée survolée, rangée choisie au focus du clavier avec poignée survolée, liste dense avec rangée choisie et poignée saisie |
| `menus-*.png` | menu contextuel de `fichiers.html` sous un bouton (Ouvrir, Ouvrir avec, séparateur, Couper, Copier, Coller inactif, séparateur, Supprimer destructif) : ouvert au clavier (premier élément courant), Couper survolé ; avec le sous-menu « Ouvrir avec » ouvert au clavier, en gauche-à-droite et de droite à gauche |
| `defilement-*.png` | zone de défilement sur dix étiquettes (`zone_defilement_planche_*`) : au repos (poignée `bordure_forte` de 6 px), poignée survolée (`texte_doux`, 8 px), saisie et glissée (`encre`), focus au clavier au bout du contenu, droite-à-gauche (barre et gouttière à gauche) ; contenu virtuel d'un milliard de lignes de 20 px, au milieu (poignée à sa longueur minimale) |

## Comparaison à `design/mockups/composants.html`

Comparées côte à côte à la planche des composants (capture `design/mockups/captures/composants-clair.jpg` et les règles de `design/mockups/jaspe.css`). Mesures, jetons et états sont ceux des maquettes ; écarts restants :

1. **Rendu du texte** : glyphes d'Atkinson Hyperlegible Next rastérisés par `jaspe-text` (sans ajustement à la grille des pixels, mélange en sRGB encodé, tranché le 9 décembre 2026) ; le navigateur des maquettes lisse autrement. Les jambages sont un peu plus nets, les chasses identiques à l'arrondi près. Voulu : c'est le rendu du système.
2. **Curseur du champ** : fixe, sans clignotement. Le clignotement demande une horloge (celle du compositeur, pas encore là) ; et un curseur fixe respecte WCAG 2.2.2 sans réglage.
3. **Interrupteur** : c'est le segment à deux options de la charte (14) — « Arrêté » et « En marche » — comme dans la maquette ; pas d'interrupteur à glissière. Chaque option est large de son libellé en 600 : choisir ne déplace rien (la maquette, en CSS, bouge d'un pixel quand la graisse change).
4. **Barre de défilement** : poignée à pans de 2 px (la charte n'arrondit rien) ; la maquette ne la montre que sur la planche des fichiers.
5. **Icônes** : IconPark au trait, 16 px, couleur du texte, comme la maquette ; la loupe (`search`) à 16 px perd un peu de son manche, défaut de l'icône source à cette taille (même rendu dans `design/captures/icones`).
6. **Textes de démonstration** : « Ouvrir » au lieu de « Exporter… » pour les états du bouton (largeur au minimum de 64 px, ce qui montre la borne).
7. **Anneau de focus du bouton danger** : `sur_danger`, comme le bouton principal prend `sur_accent`. La maquette laissait `focus` sur le fond `danger` : 1,03:1 à 1,49:1 selon le schéma et le thème, un anneau invisible (WCAG 1.4.11 demande 3:1). La maquette est corrigée (`design/mockups/src/base.css`) ; le test `focus_ring_is_visible_on_every_button_kind_and_palette` exige 3:1 pour chaque sorte de bouton dans les douze palettes (relecture 2, M5).
8. **Bouton d'outil** : survol et focus suivent les pans de 2 px des contrôles, là où `.btn-ic` de la maquette est carré ; l'appui, que la maquette ne montre pas, ajoute le contour `texte_doux` du bouton ordinaire appuyé (3:1 au moins sur `survol` dans les douze palettes, vérifié par le calcul).
9. **Séparateur de barre** : boîte de 9 px (le filet de 1 px et ses deux marges de 4 px de `.sep-v`), la mise en page n'ayant pas de marges propres.
10. **Menus** : le sous-menu s'aligne sur le haut de son élément (son premier élément tombe donc 4 px plus bas que lui) ; l'élément parent d'un sous-menu ouvert n'est plus courant (un seul élément courant à l'écran, celui du focus). `danger` sombre éclairci (`#F5827B`) pour que le destructif garde 4,5:1 sur l'élément courant.
11. **Zone de défilement** : la gouttière de 12 px est toujours réservée (comme `scrollbar-gutter: stable`) ; elle reste vide tant que le contenu tient. Rien n'apparaît ni ne remet en page au premier débordement. L'anneau de focus de la zone est dessiné sous ses enfants : un enfant opaque en couvre la part qui le touche.
