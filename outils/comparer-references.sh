#!/usr/bin/env bash
# Où diffèrent, au pixel près, les images de référence du bureau entre une
# version et cet arbre. Le bureau est dessiné deux fois par le code d'ici, dans
# un arbre à part (target/comparaison), rien n'est changé dans celui-ci :
#  - tel quel, contre les empreintes de la version d'avant : sortent les images
#    qui ont changé ;
#  - numéroté comme la version d'avant, contre les empreintes d'ici : ressortent
#    les mêmes, comme elles étaient si seul le numéro a changé. Une image encore
#    différente des anciennes empreintes fait échouer.
# Puis, image par image, le nombre de pixels changés et leur rectangle.
# Usage : outils/comparer-references.sh <révision> [largeur hauteur]
# Échoue si un rectangle dépasse largeur × hauteur (25 × 13 par défaut).
set -Eeuo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
from="${1:?révision}" width="${2:-25}" height="${3:-13}"
root="$PWD" tree="$PWD/target/comparaison"
[[ "$root" != / && "$tree" == "$root/target/comparaison" ]]
rm -rf -- "$tree"
mkdir -p "$tree/arbre" "$tree/ici" "$tree/avant" "$tree/refs-ici" "$tree/refs-avant"
git ls-files -co --exclude-standard -z | while IFS= read -r -d '' f; do
    if [[ -e "$f" ]]; then printf '%s\0' "$f"; fi
done | tar c --null -T - | tar x -C "$tree/arbre"
version() { sed -n 's/^version = "\(.*\)"$/\1/p' | head -1; }
here="$(version <Cargo.toml)"
before="$(git show "$from:Cargo.toml" | version)"
mapfile -t changed < <(git diff --name-only --diff-filter=M "$from" -- tests/ref)
echo "$before -> $here : ${#changed[@]} empreintes changées"
for f in "${changed[@]}"; do
    cp "$f" "$tree/refs-ici/"
    git show "$from:$f" >"$tree/refs-avant/${f##*/}"
done
((${#changed[@]})) || exit 0
cd "$tree/arbre"
export CARGO_TARGET_DIR="$tree/cible"
# Un essai s'arrête à sa première image fausse : la corriger, et recommencer.
draw() { # <où mettre les images> <empreintes de départ> <empreintes justes>
    cp "$2"/*.fnv tests/ref/
    local dir="$1" turn image name
    for ((turn = 0; turn <= ${#changed[@]}; turn++)); do
        rm -rf -- "$CARGO_TARGET_DIR/raster-diff" target/raster-diff
        if cargo test -q -p jaspe-bureau --no-fail-fast >"$tree/essais.log" 2>&1; then return 0; fi
        local found=0
        for image in "$CARGO_TARGET_DIR"/raster-diff/*.ppm target/raster-diff/*.ppm; do
            [[ -e "$image" ]] || continue
            name="$(basename "$image" .ppm)"
            [[ -e "$3/$name.fnv" ]] || { echo "$name : inattendue" >&2; return 1; }
            cp "$image" "$dir/"
            cp "$3/$name.fnv" tests/ref/
            found=1
        done
        ((found)) || { tail -20 "$tree/essais.log" >&2; return 1; }
    done
    echo "des images ne correspondent à aucune des deux versions" >&2
    return 1
}
draw "$tree/ici" "$tree/refs-avant" "$tree/refs-ici"
sed -i "s/^version = \"$here\"\$/version = \"$before\"/" Cargo.toml
draw "$tree/avant" "$tree/refs-ici" "$tree/refs-avant"
cd "$root"
bad=0
for f in "${changed[@]}"; do
    name="$(basename "$f" .fnv).ppm"
    a="$tree/avant/$name" b="$tree/ici/$name"
    [[ -s "$a" && -s "$b" ]] || { echo "$name : manque"; bad=1; continue; }
    head -c 64 "$a" | head -2 >"$tree/tete"
    read -r w h < <(sed -n 2p "$tree/tete")
    offset="$(head -3 "$a" | wc -c)"
    cmp -s <(head -3 "$a") <(head -3 "$b") || { echo "$name : autre taille"; bad=1; continue; }
    # `cmp` compte les octets depuis 1.
    { cmp -l "$a" "$b" || true; } | awk -v name="$name" -v w="$w" -v h="$h" -v o="$offset" \
        -v mw="$width" -v mh="$height" '
        { i = int(($1 - 1 - o) / 3); if (i == last && NR > 1) next; last = i; n++
          x = i % w; y = int(i / w)
          if (n == 1 || x < x0) x0 = x; if (n == 1 || x > x1) x1 = x
          if (n == 1 || y < y0) y0 = y; if (n == 1 || y > y1) y1 = y }
        END {
          if (!n) { print name " : identique"; exit 1 }
          printf "%s : %d pixels, %d x %d en (%d, %d) sur %d x %d\n", name, n, x1-x0+1, y1-y0+1, x0, y0, w, h
          exit (x1-x0+1 > mw || y1-y0+1 > mh) }' || bad=1
done
exit "$bad"
