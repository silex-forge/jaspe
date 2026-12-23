#!/usr/bin/env bash
# Le découpage de Miri en tranches : le même pour la porte locale (check.sh)
# et la matrice de l'intégration continue (.github/workflows/ci.yml).
#   accord <check.sh> <ci.yml>   le nombre de tranches de check.sh (MIRI_SLICES)
#                                est celui de la matrice, de son nom, de
#                                MIRI_SHARD, et la CI chronomètre ses tranches ;
#   repartir <n> <durées>        lit la liste des tests (paquet, cible, nom,
#                                séparés par des tabulations) et écrit
#                                « tranche, paquet, cible, nom » : chaque test
#                                dans la tranche la moins chargée, les plus
#                                longs d'abord, selon les durées mesurées
#                                (« secondes paquet cible nom » par ligne) ;
#                                un test sans durée connue compte
#                                MIRI_DEFAUT secondes (7, la moyenne mesurée) ;
#   verifier <n> <durées>        comme repartir, et refuse si un test n'est
#                                dans aucune tranche ou dans plusieurs, ou si
#                                la plus chargée dépasse de plus d'un quart la
#                                moyenne (à une durée de test près), si un test
#                                est listé deux fois, ou si un test n'a ni
#                                durée mesurée (outils/miri-durees.txt) ni
#                                inscription dans MIRI_IGNORES (par défaut
#                                outils/miri-ignores.txt) : il serait compté
#                                MIRI_DEFAUT secondes sans que personne le sache.
set -Eeuo pipefail
export LC_ALL=C

accord() {
    local check="$1" ci="$2" n list want
    n="$(sed -n 's/^MIRI_SLICES=\([0-9][0-9]*\)$/\1/p' "$check")"
    [[ -n "$n" ]] || { echo "tranches Miri : MIRI_SLICES introuvable dans $check" >&2; return 1; }
    want="$(seq -s ', ' 1 "$n")"
    list="$(sed -n 's/^ *shard: \[\(.*\)\]$/\1/p' "$ci")"
    if [[ "$list" != "$want" ]]; then
        echo "tranches Miri : check.sh en annonce $n ($want), la matrice de $ci dit « $list »" >&2
        return 1
    fi
    grep -qF "name: Miri (tranche \${{ matrix.shard }}/$n)" "$ci" || {
        echo "tranches Miri : le nom du travail de $ci ne dit pas /$n" >&2
        return 1
    }
    grep -qF "MIRI_SHARD: \"\${{ matrix.shard }}/$n\"" "$ci" || {
        echo "tranches Miri : MIRI_SHARD de $ci ne dit pas /$n" >&2
        return 1
    }
    grep -qE '^ *MIRI_SLICE_SECONDS: "1080"$' "$ci" || {
        echo "tranches Miri : $ci ne chronomètre pas ses tranches (MIRI_SLICE_SECONDS: \"1080\")" >&2
        return 1
    }
    grep -qE '^ *timeout-minutes: 20$' "$ci" || {
        echo "tranches Miri : le délai de 20 minutes du travail Miri a bougé dans $ci" >&2
        return 1
    }
    echo "tranches Miri : $n tranches, d'accord avec $ci"
}

repartir() {
    local n="$1" durations="$2" default="${MIRI_DEFAUT:-7}"
    # Poids de chaque test (durée connue ou défaut), puis les plus lourds
    # d'abord (à poids égal, l'ordre de la liste), chacun dans la tranche
    # la moins chargée (à charge égale, la première).
    awk -F'\t' -v durations="$durations" -v dflt="$default" '
        BEGIN {
            while ((getline line < durations) > 0) {
                split(line, f, " ")
                key = f[2] "\t" f[3] "\t" f[4]
                known[key] = f[1] + 0
            }
        }
        {
            key = $1 "\t" $2 "\t" $3
            w = (key in known) ? known[key] : dflt
            printf "%09d\t%07d\t%s\n", w, NR, key
        }' \
        | sort -t$'\t' -k1,1nr -k2,2n \
        | awk -F'\t' -v n="$n" '
            BEGIN { for (s = 1; s <= n; s++) load[s] = 0 }
            {
                best = 1
                for (s = 2; s <= n; s++) if (load[s] < load[best]) best = s
                load[best] += $1 + 0
                printf "%d\t%s\t%s\t%s\n", best, $3, $4, $5
            }'
}

verifier() {
    local n="$1" durations="$2" list="$3" out got want
    out="$(mktemp)"
    trap 'rm -f "$out"' RETURN
    # Un test listé deux fois, ou sans durée ni inscription : la porte
    # s'arrête (elle ne se contente pas de le dire).
    local twice
    twice="$(sort "$list" | uniq -d | sed -n 1,5p | tr '\t' ' ')"
    if [[ -n "$twice" ]]; then
        echo "tranches Miri : essai listé deux fois :" >&2
        echo "$twice" >&2
        return 1
    fi
    local ignores="${MIRI_IGNORES:-outils/miri-ignores.txt}" unknown
    unknown="$(awk -F'\t' -v durations="$durations" -v ignores="$ignores" '
        BEGIN {
            while ((getline line < durations) > 0) { split(line, f, " "); known[f[2] "\t" f[3] "\t" f[4]] = 1 }
            while ((getline line < ignores) > 0) {
                if (line ~ /^#/ || line == "") continue
                split(line, f, " "); known[f[1] "\t" f[2] "\t" f[3]] = 1
            }
        }
        !(($1 "\t" $2 "\t" $3) in known) { print $1, $2, $3 }' "$list" | sed -n 1,20p)"
    # MIRI_SANS_DUREE=1 : réservé à outils/essais-porte.sh, dont le faux cargo
    # liste des essais qui n'ont, par construction, aucune durée mesurée.
    if [[ -n "$unknown" && -z "${MIRI_SANS_DUREE:-}" ]]; then
        echo "tranches Miri : essais sans durée mesurée ni inscription aux ignorés (outils/miri-durees.sh, après une porte) :" >&2
        echo "$unknown" >&2
        return 1
    fi
    repartir "$n" "$durations" <"$list" >"$out"
    want="$(wc -l <"$list")"
    got="$(wc -l <"$out")"
    if ((got != want)); then
        echo "tranches Miri : $got tests répartis sur $want" >&2
        return 1
    fi
    if [[ "$(cut -f2- "$out" | sort | uniq -d | wc -l)" != 0 ]]; then
        echo "tranches Miri : un test est dans plusieurs tranches" >&2
        return 1
    fi
    if [[ "$(sort -u "$list" | wc -l)" != "$(cut -f2- "$out" | sort -u | wc -l)" ]]; then
        echo "tranches Miri : un test n'est dans aucune tranche" >&2
        return 1
    fi
    local s
    for ((s = 1; s <= n; s++)); do
        # awk seul : `grep -q` fermerait le tuyau avant la fin, et pipefail
        # y verrait une tranche vide.
        awk -F'\t' -v s="$s" '$1 == s { found = 1 } END { exit !found }' "$out" || {
            echo "tranches Miri : la tranche $s est vide" >&2
            return 1
        }
    done
    # Équilibre sur les durées connues ou par défaut.
    awk -F'\t' -v n="$n" -v durations="$durations" -v dflt="${MIRI_DEFAUT:-7}" '
        BEGIN {
            while ((getline line < durations) > 0) {
                split(line, f, " ")
                known[f[2] "\t" f[3] "\t" f[4]] = f[1] + 0
            }
        }
        {
            key = $2 "\t" $3 "\t" $4
            w = (key in known) ? known[key] : dflt
            load[$1] += w; total += w
            if (w > longest) longest = w
        }
        END {
            for (s = 1; s <= n; s++) if (load[s] > max) max = load[s]
            mean = total / n
            if (max > mean * 1.25 + longest) {
                printf "tranches Miri : la plus chargée (%d s) dépasse la moyenne (%d s) de plus d un quart et d un test\n", max, mean > "/dev/stderr"
                exit 1
            }
            printf "tranches Miri : %d tests en %d tranches, charge prévue de %d à %d s (moyenne %d)\n", NR, n, min_load(load, n), max, mean
        }
        function min_load(l, k,   s, m) { m = l[1]; for (s = 2; s <= k; s++) if (l[s] < m) m = l[s]; return m }' "$out"
}

case "${1:-}" in
    accord) accord "$2" "$3" ;;
    repartir) repartir "$2" "$3" ;;
    verifier) verifier "$2" "$3" "${4:-/dev/stdin}" ;;
    *) echo "usage : $0 accord <check.sh> <ci.yml> | repartir <n> <durées> | verifier <n> <durées> <liste>" >&2; exit 2 ;;
esac
