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
out=$(dirname "$(ls target/a-atlas/$T/release/build/galet-mesure-*/out/atlas.bin | head -n 1)")
cat "$out/atlas.txt"
# J-G7 : le code de la variante (a) (tracé, thème, lecteur d'atlas), sans
# les octets de l'atlas, tient en 48 Kio.
code=$((SIZE_a_atlas - $(stat -c %s "$out/atlas.bin")))
printf '%-28s %8d o (plafond 49152)\n' "code de (a)" "$code"
[[ $code -le 49152 ]] || { echo "variante (a) au-delà de 48 Kio" >&2; exit 1; }
