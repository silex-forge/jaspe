#!/usr/bin/env bash
# Récupère les fichiers de conformité du bidirectionnel d'Unicode 18.0.0
# (BidiTest.txt, BidiCharacterTest.txt : 15 Mo à eux deux, trop gros pour
# être versés) dans third_party/unicode/tests/, et vérifie leurs sommes
# SHA-256. Licence Unicode V3, comme le reste de third_party/unicode/.
#
# Sans argument : ne télécharge que les fichiers absents ou altérés.
set -euo pipefail

cd "$(dirname "$0")"
mkdir -p tests
BASE="https://www.unicode.org/Public/18.0.0/ucd"
SUMS=(
    "9af2f882a4ab50912e388f069a673b94eacd82fa6d07d20a3ff7f3c759e905aa  tests/BidiTest.txt"
    "045b24d2c8ab066951bd32fe8c6b4de34647f72b5b1c7df0265f24ab53573e01  tests/BidiCharacterTest.txt"
)

for entry in "${SUMS[@]}"; do
    file="${entry#*  }"
    if ! echo "$entry" | sha256sum --check --status 2>/dev/null; then
        echo "récupération de $file"
        curl --fail --silent --show-error --location --output "$file.part" "$BASE/${file#tests/}"
        mv "$file.part" "$file"
        echo "$entry" | sha256sum --check
    fi
done
