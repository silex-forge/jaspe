#!/usr/bin/env bash
# Bilan d'une campagne de mutations, depuis le journal écrit par
# outils/muter.sh (MUTER_JOURNAL) : chaque verdict compté dans sa classe.
# Un mutant qui ne compile pas, non appliqué ou indéterminé n'entre jamais
# dans les « tuées ». Code 0 seulement si tous les mutants sont tués.
# Usage : outils/bilan-mutations.sh <journal>
set -Eeuo pipefail
journal="${1:?usage : $0 <journal>}"
# Fichier ordinaire de taille bornée (1 Mio), comme les fichiers relus par
# check.sh.
if [[ -L "$journal" || ! -f "$journal" ]] || (($(stat -c %s -- "$journal") > 1048576)); then
    echo "bilan : journal refusé (pas un fichier ordinaire de taille bornée) : $journal" >&2
    exit 2
fi
count() { grep -cE "^MUTANT .* : $1" "$journal" || true; }
total="$(grep -cE '^MUTANT ' "$journal" || true)"
killed="$(count 'TUÉE')"
alive="$(count 'SURVIT')"
unbuilt="$(count 'NE COMPILE PAS')"
unknown="$(count 'INDÉTERMINÉE')"
unapplied="$(count 'NON APPLIQUÉE')"
echo "Mutations : $total essayées, $killed tuées, $alive survivantes, $unbuilt qui ne compilent pas, $unknown indéterminées, $unapplied non appliquées"
if ((killed + alive + unbuilt + unknown + unapplied != total)); then
    echo "bilan : verdict inconnu dans le journal" >&2
    exit 2
fi
if ((total == 0 || killed != total)); then
    grep -E '^MUTANT ' "$journal" | grep -vE ' : TUÉE' >&2 || true
    exit 1
fi
