#!/usr/bin/env bash
# Régénère d'une seule commande tout ce qui dérive des logos de
# `design/logo/*.svg` (charte § 5.7), après l'ajout ou la retouche d'un
# fichier : les tables pré-rendues de `jaspe-boot` (refaites par son
# `build.rs` à la construction), l'empreinte de leurs sources et les images
# de référence du menu de démarrage (deux sources de texte), les captures
# du menu (`design/captures/galet/menu-demarrage-icones-*.png`) et les
# planches des logos (`design/logo/rendus-{clair,sombre}.png`).
#
# Usage, depuis la racine du dépôt : design/outils/regenerer-logos.sh
# Relire ensuite les images avant de valider (`git diff --stat`).
set -euo pipefail
cd "$(dirname "$0")/../.."
export JASPE_BLESS=1
cargo test -q -p jaspe-svg-subset --test literal every_stone_logo_is_accepted
cargo test -q -p jaspe-boot --test icons
cargo test -q -p jaspe-boot --no-default-features --features atlas --test icons icon_menu_images
cargo test -q -p jaspe-icons --test planes every_logo_renders_at_every_size
for t in clair sombre; do
    python3 -I design/outils/ppm_vers_png.py "target/raster-diff/logos_$t.ppm" "design/logo/rendus-$t.png"
done
tmp=target/raster-diff
for t in clair sombre; do
    flag=""
    [[ $t == sombre ]] && flag="--sombre"
    cargo run -q --release -p jaspe-boot --no-default-features --features atlas \
        --example menu-demarrage -- "$tmp/menu-icones-$t.ppm" --icones --touche $flag
    python3 -I design/outils/ppm_vers_png.py "$tmp/menu-icones-$t.ppm" \
        "design/captures/galet/menu-demarrage-icones-$t.png"
done
unset JASPE_BLESS
# Vérification sans bénédiction : tout doit passer tel quel.
cargo test -q -p jaspe-boot --test icons
cargo test -q -p jaspe-boot --no-default-features --features atlas --test icons
echo "logos régénérés ; relire les images, puis la charte (§ 5.7 : sommes SHA-256)"
