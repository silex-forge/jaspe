# Captures du bureau

Rendues par Jaspe lui-même (`jaspe-desktop`, rastérisation sur le processeur), schéma par défaut Galet, écran de 1 280 × 720. C'est la scène de l'exemple `bureau` et du test `desktop_scenes_match_their_digest` (`crates/jaspe-desktop/tests/desktop.rs`), dont les empreintes sont dans `tests/ref/bureau_*.fnv`.

| Capture | Contenu |
|---|---|
| `bureau-clair.png`, `bureau-sombre.png` | le panneau (bouton-logo, Ardoise ouverte, Terminal au premier plan) et deux fenêtres décorées par le compositeur : Ardoise derrière, Terminal devant avec l'arête de la fenêtre active ; le fond `bureau` et ses anneaux en `motif` |
| `bureau-selecteur-clair.png`, `bureau-selecteur-sombre.png` | Alt-Tab tenu : le bandeau du sélecteur posé sur le bureau, opaque, avec l'aperçu en image fixe de chaque fenêtre, le curseur sur la fenêtre précédente (Ardoise) et son titre dessous |
| `bureau-lanceur-clair.png`, `bureau-lanceur-sombre.png` | touche Silex : le lanceur plein écran, opaque, sur toute la zone des fenêtres ; les onze pierres et leur rôle, le curseur sur la première, le bouton-logo marqué « ouvert » |
| `bureau-complet-clair.png`, `bureau-complet-sombre.png` | le bureau complet de `jaspe-bureau` (exemple `bureau-complet`, empreintes `bureau_complet_*.fnv`), obtenu depuis des événements bruts d'un clavier français et d'une souris : « À propos » lancé par la touche Silex et rangé à la souris, « Notes » lancé, deux notes écrites ; le curseur du pointeur |
| `bureau-rtl-clair.png` | la première scène de droite à gauche : panneau à droite, boutons des fenêtres côté gauche, anneaux en miroir |

Le lanceur couvre les fenêtres (charte 6.3) : une seule image ne peut pas montrer à la fois les deux fenêtres et le lanceur ouvert, d'où deux captures.

## Bas du panneau (0.52.0)

`panneau-etats-{clair,sombre}.png` : en 800 × 600, « Sans clavier », « Sans souris », l'horloge (09 h 05) et le bouton d'arrêt. Toutes les autres captures ont été refaites : elles ne diffèrent des précédentes que par l'icône du bouton d'arrêt (22 × 22 px en bas du rail, vérifié image par image).

## Petits écrans (0.51.0)

`ecran-800x600-{bureau,lanceur,apropos}-clair.png` : le bureau de `jaspe-bureau`, ses deux applications ouvertes au démarrage, sur le plus petit mode rencontré sur une machine d'essai. `ecran-800x600-charge-clair.png` : quatorze fenêtres agrandies de force, le panneau en montre onze et compte les autres (« +3 »). Les mêmes scènes en 1024 × 768 et 1920 × 1080, en clair et en sombre, sont des images de référence (`tests/ref/ecran_*.fnv`), toutes regardées.

```sh
cargo run --release -p jaspe-bureau --example bureau-complet -- ecran.ppm --taille 800x600 --vue lanceur [--sombre]
```

## Refaire les captures

```sh
cargo run --release -p jaspe-desktop --example bureau -- target/bureau
cargo run --release -p jaspe-desktop --example bureau -- target/bureau-sombre --sombre
cargo run --release -p jaspe-desktop --example bureau -- target/bureau-rtl --rtl
python3 -I design/outils/ppm_vers_png.py target/bureau/bureau.ppm design/captures/bureau/bureau-clair.png
```

## Comparaison à la maquette

Comparées à `design/mockups/captures/bureau-sombre.jpg` et aux règles de `design/mockups/jaspe.css` : barre de titre de 36 px (marge de 10 px, écarts de 8 px, boutons de 32 × 28 px), panneau de 56 px (marge de 8 px, écart de 4 px, boutons de 40 px), anneaux de `design/mockups/src/_motif.html`. Écarts connus : le panneau n'a ni lanceurs épinglés, ni groupe « en cours d'utilisation », ni horloge ; aucune notification ; la marque « ouvert » du bouton-logo est au bord de son puits, celle des applications au bord du panneau comme dans la maquette.
