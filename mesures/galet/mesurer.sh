#!/usr/bin/env bash
# Taille du sous-ensemble « démarrage » de Jaspe dans un binaire UEFI
# optimisé pour la taille, par variante (docs/design/galet.md).
# Usage : mesures/galet/mesurer.sh   (CARGO_BUILD_JOBS pour borner)
set -euo pipefail
cd "$(dirname "$0")"
T=x86_64-unknown-uefi
size() {
    local name=$1; shift
    cargo build --quiet --release --target "$T" --target-dir target/"$name" "$@"
    local f="target/$name/$T/release/galet-mesure.efi"
    local n; n=$(stat -c %s "$f")
    printf '%-28s %8d o\n' "$name" "$n"
    eval "SIZE_${name//-/_}=$n"
}
size trace-seul
size a-atlas --features a
size b-texte --features b
size b-texte-sans-police --features b,sans-police
size c-interface --features c
size c-interface-sans-police --features c,sans-police
size boot --features boot
out=$(dirname "$(ls target/a-atlas/$T/release/build/galet-mesure-*/out/atlas.bin | head -n 1)")
cat "$out/atlas.txt"
# J-G7 : le code de la variante (a) (tracé, thème, lecteur d'atlas), sans
# les octets de l'atlas, tient en 48 Kio.
code=$((SIZE_a_atlas - $(stat -c %s "$out/atlas.bin")))
printf '%-28s %8d o (plafond 49152)\n' "code de (a)" "$code"
[[ $code -le 49152 ]] || { echo "variante (a) au-delà de 48 Kio" >&2; exit 1; }
# Profil de démarrage retenu (jaspe-boot, atlas pré-rendu, sans moteur de
# polices) : plafonds = mesure du 2026-12-11 (165 376 o en UEFI) + ≈ 3 %,
# relevés en 0.38.0 pour les icônes de tête pré-rendues (« autre système »,
# emplacement du logo de Silex encore vide) : mesure 171 520 o en UEFI
# + 5 120 o, de quoi recevoir le logo redessiné (≈ 3 Kio à 24 px).
# Au-delà, la construction échoue : tout Kio gagné compte (Galet avec Jaspe
# doit tenir sous 320 Kio, Galet seul pèse 86 016 o).
# 0.59.0 : relevé de deux blocs de 512 o. La mesure tenait exactement au
# plafond depuis 0.56.0 ; sans qu'aucune source du profil ne change, le seul
# numéro de version a déplacé la disposition du code de 24 o au-delà d'une
# frontière d'alignement (.text : 92 184 o pour 92 160), soit un bloc de plus
# dans le fichier (177 152 o). Un bloc pour cette mesure, un de marge pour
# la prochaine gigue ; la réserve de 0.38.0 est consommée.
PLAFOND_BOOT=177664
printf '%-28s %8d o (plafond %d)\n' "boot (UEFI)" "$SIZE_boot" "$PLAFOND_BOOT"
[[ $SIZE_boot -le $PLAFOND_BOOT ]] || { echo "profil boot au-delà de son plafond" >&2; exit 1; }
# Le même profil pour x86_64-unknown-none (binaire ELF dépouillé, point
# d'entrée efi_main) : il doit se construire, et son poids est suivi.
RUSTFLAGS="-C link-arg=--entry=efi_main -C relocation-model=static" \
    cargo build --quiet --release --target x86_64-unknown-none --target-dir target/boot-none --features boot
n=$(stat -c %s target/boot-none/x86_64-unknown-none/release/galet-mesure)
# 0.78.0 : 173 000 o avant, 173 512 o après : la mise en page fait céder la
# zone qui défile avant ses voisines (textes superposés dans une petite
# fenêtre). Relevé de 512 o, la marge reste de 80 o. Mesuré en
# 0.78.1 : sans cette seule correction, 173 048 o (elle en coûte 464).
PLAFOND_BOOT_NONE=173592
printf '%-28s %8d o (plafond %d)\n' "boot (nu, ELF)" "$n" "$PLAFOND_BOOT_NONE"
[[ $n -le $PLAFOND_BOOT_NONE ]] || { echo "profil boot (nu) au-delà de son plafond" >&2; exit 1; }
