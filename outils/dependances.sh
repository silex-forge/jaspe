#!/usr/bin/env bash
# Vérifie dependances.toml contre le dépôt avec l'outil de Grès
# (gres-dependances), construit depuis la révision épinglée dans
# outils/gres.rev (elle-même déclarée dans dependances.toml).
# Un dépôt frère de Grès (../gres) à cette même révision sert d'amont ; sinon
# l'outil est cloné sous target/gres-outil.
set -Eeuo pipefail
cd "$(dirname "$0")/.."
rev="$(tr -d ' \n' <outils/gres.rev)"
[[ "$rev" =~ ^[0-9a-f]{40}$ ]] || { echo "outils/gres.rev : pas un SHA de 40 chiffres" >&2; exit 1; }
src=""
if [[ -d ../gres/.git && "$(git -C ../gres rev-parse HEAD 2>/dev/null)" == "$rev" ]]; then
    src="../gres"
else
    src="target/gres-outil/src"
    if [[ ! -d "$src/.git" ]]; then
        mkdir -p target/gres-outil
        git clone --quiet https://github.com/silex-forge/gres "$src"
    fi
    if [[ "$(git -C "$src" rev-parse HEAD)" != "$rev" ]]; then
        git -C "$src" fetch --quiet origin "$rev" 2>/dev/null || git -C "$src" fetch --quiet origin
        git -C "$src" checkout --quiet "$rev"
    fi
fi
cargo run --quiet --manifest-path "$src/Cargo.toml" --target-dir target/gres-outil/cible \
    -p gres-dependances -- verifier --depot .
