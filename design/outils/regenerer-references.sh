#!/usr/bin/env bash
# Régénère d'une seule commande tout ce qui dérive des jetons et des logos,
# après un changement de `design/outils/sources.toml` (couleurs), de
# `design/outils/dimensions.toml` ou d'un logo :
#   1. `design/tokens.toml` et les tableaux de la charte (2.1, 2.2, 2.6),
#      par `design/outils/construire.py` (échoue si un contraste manque) ;
#   2. les maquettes HTML (`design/mockups/construire.py`) ;
#   3. toutes les images et empreintes de référence (`tests/ref/`), par
#      `JASPE_BLESS=1` sur l'espace de travail, la palette système et la
#      source « atlas » du texte ;
#   4. les captures (`design/captures/`) et les planches des logos.
# Puis tout est revérifié sans bénédiction.
#
# Usage, depuis la racine du dépôt : design/outils/regenerer-references.sh
# Relire ensuite chaque image avant de valider (`git status`, `git diff --stat`) :
# une référence régénérée n'est juste que si on l'a regardée.
set -euo pipefail
cd "$(dirname "$0")/../.."

python3 -I design/outils/construire.py
python3 -I design/mockups/construire.py >/dev/null

ATLAS=(-p jaspe-ui -p jaspe-widgets -p jaspe-boot --no-default-features
    --features jaspe-ui/atlas,jaspe-widgets/atlas,jaspe-boot/atlas)
export JASPE_BLESS=1
cargo test -q --workspace >/dev/null
cargo test -q -p jaspe-theme --features system >/dev/null
cargo test -q "${ATLAS[@]}" >/dev/null
unset JASPE_BLESS

# Planches bénies (target/raster-diff/<empreinte>.ppm) → captures.
diff=target/raster-diff
png() { python3 -I design/outils/ppm_vers_png.py "$diff/$1.ppm" "$2"; }
for t in clair sombre; do
    png "widgets_planche_galet_$t" "design/captures/widgets/boutons-cases-segments-$t.png"
    png "widgets_champs_galet_$t" "design/captures/widgets/champs-$t.png"
    png "widgets_listes_galet_$t" "design/captures/widgets/listes-$t.png"
    png "toolbar_planche_$t" "design/captures/widgets/barre-outils-$t.png"
    png "menu_planche_$t" "design/captures/widgets/menus-$t.png"
    png "zone_defilement_planche_$t" "design/captures/widgets/defilement-$t.png"
    png "iconpark_planche_galet_$t" "design/captures/icones/iconpark-planche-galet-$t.png"
    png "logos_$t" "design/logo/rendus-$t.png"
done
png text_caret_walk design/captures/texte/curseur-visuel-bidi.png
png gamma_texte_comparaison design/captures/texte/gamma-srgb-lineaire.png

# Captures des exemples.
run() { cargo run -q --release "$@"; }
run -p jaspe-widgets --example vitrine -- "$diff/vitrine-clair.ppm"
png vitrine-clair design/captures/vitrine/vitrine-clair.png
run -p jaspe-widgets --example vitrine -- "$diff/vitrine-sombre-rtl.ppm" --sombre --rtl
png vitrine-sombre-rtl design/captures/vitrine/vitrine-sombre-rtl.png
BOOT=(-p jaspe-boot --no-default-features --features atlas --example menu-demarrage --)
run "${BOOT[@]}" "$diff/menu-sombre.ppm" --sombre
png menu-sombre design/captures/galet/menu-demarrage-sombre.png
run "${BOOT[@]}" "$diff/menu-touche-clair.ppm" --touche
png menu-touche-clair design/captures/galet/menu-demarrage-touche-clair.png
for t in clair sombre; do
    flag=()
    [[ $t == sombre ]] && flag=(--sombre)
    run "${BOOT[@]}" "$diff/menu-icones-$t.ppm" --icones --touche "${flag[@]}"
    png "menu-icones-$t" "design/captures/galet/menu-demarrage-icones-$t.png"
done

# Vérification sans bénédiction : tout doit passer tel quel.
python3 -I design/outils/construire.py --verifier
cargo test -q --workspace >/dev/null
cargo test -q "${ATLAS[@]}" >/dev/null
echo "références régénérées et revérifiées ; relire chaque image avant de valider"
