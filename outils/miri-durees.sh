#!/usr/bin/env bash
# Met à jour outils/miri-durees.txt (« secondes paquet cible nom », une ligne
# par test) d'après les durées des tranches de Miri (target/miri-times/*.txt,
# écrites par check.sh) ou de fichiers donnés. Un test déjà connu et absent
# des nouvelles durées garde sa ligne ; un test mesuré remplace l'ancienne.
# Usage : outils/miri-durees.sh [fichier de durées…]
set -Eeuo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
out=outils/miri-durees.txt
files=("$@")
if ((${#files[@]} == 0)); then files=(target/miri-times/*.txt); fi
tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT
# Anciennes durées d'abord, puis les nouvelles : la dernière ligne d'un test
# l'emporte. Une ligne de durées de check.sh : « 53 s  paquet cible nom ».
{
    [[ -f "$out" ]] && cat "$out"
    cat "${files[@]}" | awk 'NF >= 4 && $2 == "s" { printf "%d %s %s %s\n", $1, $3, $4, $5 }'
} | awk '{ key = $2 " " $3 " " $4; last[key] = $1 } END { for (k in last) print last[k], k }' \
    | sort -k2,2 -k3,3 -k4,4 >"$tmp"
mv "$tmp" "$out"
trap - EXIT
echo "$(wc -l <"$out") durées dans $out"
