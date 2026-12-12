#!/usr/bin/env bash
# Essai d'une mutation : applique une substitution Perl à un fichier, construit
# puis lance les tests donnés, restaure le fichier, et rend UN verdict.
#
# Usage : outils/muter.sh <nom> <fichier> <expression perl> <arguments de cargo test…>
#   ex. : outils/muter.sh borne crates/jaspe-ui/src/ui.rs 's/>= MAX/> MAX/' -p jaspe-ui --test ui
#
# Verdict, sur une ligne « MUTANT <nom> : <VERDICT> » ajoutée au journal
# MUTER_JOURNAL s'il est donné, et code de sortie :
#   TUÉE            0  un test nommé échoue sur le mutant construit
#   SURVIT          1  le mutant se construit et tous les tests passent
#   NON APPLIQUÉE   2  la substitution ne change rien
#   NE COMPILE PAS  3  le mutant ne se construit pas : rien n'a été testé
#   INDÉTERMINÉE    4  disque plein, mémoire, délai, sortie sans bilan
# Un mutant qui ne compile pas n'est JAMAIS compté comme tué : la
# construction (cargo test --no-run) et les tests sont deux étapes, et seul
# un test en échec sur un mutant construit donne « TUÉE ».
#
# MUTER_PREFIXE : commande qui borne la mémoire et les cœurs (sur la machine
# de travail : « lourd 8-11 6G 10 -- »). MUTER_DELAI : secondes par étape
# (900). Dans tous les cas, mémoire virtuelle bornée à 8 Gio : un mutant qui
# retire une borne échoue vite au lieu d'épuiser la machine.
set -u
if (($# < 4)); then
    sed -n '2,22p' "$0" >&2
    exit 64
fi
name="$1" file="$2" expr="$3"
shift 3
cd "$(dirname "$0")/.."
delay="${MUTER_DELAI:-900}"
read -r -a prefix <<<"${MUTER_PREFIXE:-}"

verdict() {
    local line="MUTANT $name : $1"
    echo "$line"
    if [[ -n "${MUTER_JOURNAL:-}" ]]; then echo "$line" >>"$MUTER_JOURNAL"; fi
}

step() {
    timeout "$delay" "${prefix[@]}" bash -c 'ulimit -v 8000000; exec cargo test "$@"' _ "$@" 2>&1
}

# Environnement en défaut : aucun verdict possible sur le mutant.
environment() {
    grep -qiE 'No space left on device|Killed|signal: 9|out of memory|memory allocation of' <<<"$1"
}

cp -- "$file" "$file.orig" || exit 4
restore() { mv -- "$file.orig" "$file" && touch -- "$file"; }
perl -0pi -e "$expr" "$file"
if cmp -s -- "$file" "$file.orig"; then
    restore
    verdict "NON APPLIQUÉE"
    exit 2
fi

built="$(step --no-run "$@")"
code=$?
if ((code != 0)); then
    restore
    if ((code == 124 || code == 137)) || environment "$built"; then
        verdict "INDÉTERMINÉE (construction : délai, mémoire ou disque)"
        exit 4
    fi
    verdict "NE COMPILE PAS"
    tail -n 5 <<<"$built"
    exit 3
fi

out="$(step "$@")"
code=$?
# Plus récent que le mutant compilé : cargo recompile l'original.
restore
if ((code == 124 || code == 137)) || environment "$out"; then
    verdict "INDÉTERMINÉE (tests : délai, mémoire ou disque)"
    exit 4
fi
# Tuée seulement si un test nommé échoue ; survit seulement sur un bilan
# complet et vert.
if grep -qE '^test .* \.\.\. FAILED|^test .* FAILED' <<<"$out"; then
    verdict "TUÉE ($(grep -E '^test .* FAILED' <<<"$out" | head -n 3 | tr '\n' ' '))"
    exit 0
fi
if ((code == 0)) && grep -qE '^test result: ok\.' <<<"$out" && ! grep -qE 'error: test failed|panicked' <<<"$out"; then
    verdict "SURVIT"
    exit 1
fi
verdict "INDÉTERMINÉE (sortie sans bilan)"
tail -n 5 <<<"$out"
exit 4
