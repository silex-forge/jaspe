#!/usr/bin/env bash
# Vérification complète de Jaspe : format, lints, tests, Miri.
# Usage : ./check.sh              (tout)
#         ./check.sh --no-miri    (sans Miri, pour itérer vite)
#         ./check.sh --miri-only  (Miri seul)
# REQUIRE_MIRI=1 : échec si la chaîne de Miri manque (au lieu de sauter).
# Compilation bornée à 8 tâches par défaut (CARGO_BUILD_JOBS pour changer) ;
# Miri, 8 tests à la fois (MIRI_JOBS pour changer), plafond de 150 s de
# processeur par test (MIRI_MAX_SECS), tranche k sur n (MIRI_SHARD=k/n ; sans
# MIRI_SHARD, toutes les tranches l'une après l'autre). Le découpage en
# MIRI_SLICES tranches est celui de la matrice de la CI (outils/tranches-miri.sh,
# vérifié à chaque passage) ; chaque tranche doit finir en MIRI_SLICE_SECONDS.
# Un test ignoré sous Miri est compté à part, jamais comme vert, et doit être
# inscrit dans outils/miri-ignores.txt.
set -Eeuo pipefail
# Toute commande en échec arrête la porte, et le dit (une étape tronquée ou
# une écriture refusée, disque plein, ne doit jamais finir en « vert »).
trap 'echo "check.sh : échec (code $?) à la ligne $LINENO : $BASH_COMMAND" >&2' ERR

cd "$(dirname "$0")"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-8}"
export RUST_TEST_THREADS="${RUST_TEST_THREADS:-8}"

# Chaîne nocturne figée qui porte Miri (la chaîne stable vient de
# `rust-toolchain.toml`).
MIRI_TOOLCHAIN="${MIRI_TOOLCHAIN:-nightly-2026-12-06}"
# Tranches de Miri : le même nombre que la matrice de la CI
# (`.github/workflows/ci.yml`, un travail de 20 minutes par tranche), vérifié
# par outils/tranches-miri.sh. Les tests y sont répartis selon leurs durées
# mesurées (outils/miri-durees.txt, mises à jour par outils/miri-durees.sh),
# pas dans l'ordre de la liste : en 0.68.0, six tranches par ordre de liste
# allaient de 688 s à 1 149 s en CI. Visée : 600 s par tranche en CI.
# Localement, chaque tranche doit finir en MIRI_SLICE_SECONDS (720 s, 60 %
# du délai de 1 200 s : la CI est plus lente, et irrégulière) ; la CI,
# elle, échoue à 1 080 s avec un message clair plutôt que par annulation.
MIRI_SLICES=20
# Les essais de la porte (outils/essais-porte.sh) jouent la porte sur un faux
# cargo et un seul test par cible : un autre nombre de tranches, pour eux seuls.
MIRI_SLICES="${MIRI_SLICES_ESSAI:-$MIRI_SLICES}"
MIRI_SLICE_SECONDS="${MIRI_SLICE_SECONDS:-720}"

step() { printf '\n== %s\n' "$*"; }

# Un fichier de travail relu par la porte doit être un fichier ordinaire
# (ni lien, ni périphérique : un lien vers /dev/zero se lirait sans fin) et
# de taille bornée (1 Mio). Sinon, la porte échoue.
WORK_MAX_BYTES=1048576
bounded() {
    local f
    for f in "$@"; do
        if [[ -L "$f" || ! -f "$f" ]] || (($(stat -c %s -- "$f") > WORK_MAX_BYTES)); then
            echo "check.sh : fichier de travail refusé (pas un fichier ordinaire de taille bornée) : $f" >&2
            return 1
        fi
    done
}

MODE="${1:-}"
case "$MODE" in
    "" | --no-miri | --miri-only) ;;
    *) echo "usage : $0 [--no-miri | --miri-only]" >&2; exit 2 ;;
esac

# Le découpage de Miri de la porte est celui de la CI, quel que soit le mode.
outils/tranches-miri.sh accord check.sh .github/workflows/ci.yml
# Aucun essai ne se réduit sous Miri sans inscription (on le scinde).
outils/tranches-miri.sh reductions

if [[ "$MODE" != "--miri-only" ]]; then
    # Jetons dérivés de leurs sources (charte 2.3) : divergence ou contraste
    # manquant (26 couples × 2 thèmes × chaque schéma) font échouer.
    step "design/outils/construire.py --verifier"
    python3 -I design/outils/construire.py --verifier

    # Les dépendances git (copies, frères, outils) : dependances.toml et le
    # dépôt disent la même chose (outil de Grès, révision épinglée).
    step "gres-dependances verifier"
    outils/dependances.sh

    # La porte se contrôle elle-même : chaque garde échoue sur un essai fait
    # pour elle (dépendance au C, test Miri ignoré, mutant qui ne compile pas).
    step "outils/essais-porte.sh"
    outils/essais-porte.sh

    # Rust seul : aucune crate du C, aucun script de construction qui en
    # compile, pour l'hôte et pour la cible UEFI (espace de travail, banc de
    # mesure du profil de démarrage et essai de l'allocation refusée).
    step "outils/aucun_c.py"
    python3 -I outils/aucun_c.py
    python3 -I outils/aucun_c.py --manifest-path mesures/galet/Cargo.toml
    python3 -I outils/aucun_c.py --manifest-path essais/memoire-boot/Cargo.toml
    python3 -I outils/aucun_c.py --manifest-path essais/memoire-bureau/Cargo.toml

    # Scripts de construction : toute lecture passe par
    # `outils/lecture_bornee.rs` (fichier ordinaire, taille bornée avant la
    # lecture, nombre d'entrées borné) ; aucune lecture directe.
    step "scripts de construction : lectures bornées"
    if grep -nE 'fs::(read|read_to_string|read_dir)\(|File::open|read_to_end' \
        crates/*/build.rs mesures/galet/build.rs; then
        echo "check.sh : lecture sans borne dans un script de construction" >&2
        exit 1
    fi

    step "cargo fmt --check"
    cargo fmt --all -- --check

    step "cargo clippy --all-targets -- -D warnings"
    cargo clippy --workspace --all-targets -- -D warnings

    # Source « atlas » du texte (profil de démarrage, sans moteur de
    # polices) : jamais active dans l'espace de travail (le moteur l'y
    # emporte), vérifiée à part.
    ATLAS=(-p jaspe-ui -p jaspe-widgets -p jaspe-boot --no-default-features
        --features jaspe-ui/atlas,jaspe-widgets/atlas,jaspe-boot/atlas)
    step "cargo clippy (source atlas)"
    cargo clippy "${ATLAS[@]}" --all-targets -- -D warnings

    # Le témoin d'effacement (essais) garde les secrets en mémoire : une
    # construction sans assertions de débogage qui l'unifie (dev-dependencies
    # de `--all-targets`) doit échouer, et pour cette raison.
    step "jaspe-wipe : témoin refusé hors essais (--release --all-targets)"
    if witness_out=$(cargo build --release -p jaspe-wipe --all-targets 2>&1); then
        echo "check.sh : witness compilé dans une construction livrée" >&2
        exit 1
    fi
    if ! grep -q 'fonctionnalité `witness`' <<<"$witness_out"; then
        echo "check.sh : l'échec n'est pas celui du témoin :" >&2
        echo "$witness_out" | tail -20 >&2
        exit 1
    fi

    # Fichiers de conformité du bidirectionnel (15 Mo, non versés) :
    # récupérés s'ils manquent, sommes SHA-256 vérifiées.
    step "third_party/unicode/recuperer-tests-bidi.sh"
    third_party/unicode/recuperer-tests-bidi.sh

    step "cargo test"
    cargo test --workspace

    # Des rapports de durées, qui n'ont de sens qu'en optimisé.
    step "cargo test --release -p jaspe-mesure-peinture (recul de la peinture)"
    cargo test --release -p jaspe-mesure-peinture

    # La palette système (`cadre_systeme`) n'existe que sous la fonctionnalité
    # `system` : on la teste à part, sans l'activer pour le reste de l'espace.
    step "cargo test -p jaspe-theme --features system"
    cargo test -p jaspe-theme --features system

    # Le menu de démarrage et le magasin de textes avec l'atlas : mêmes
    # images hors du texte que le moteur, encre à 0,5 % (docs/design/galet.md).
    step "cargo test (source atlas)"
    cargo test "${ATLAS[@]}"

    # Allocation refusée : le menu de démarrage rend `BootError::Memory`
    # au lieu d'arrêter le chargeur. Essai à part, hors de l'espace de
    # travail : il lui faut son propre allocateur global (du code `unsafe`,
    # interdit ici).
    step "cargo test (essais/memoire-boot : allocateur qui refuse)"
    cargo test --manifest-path essais/memoire-boot/Cargo.toml \
        --target-dir target/essai-memoire-boot
    # De même pour le bureau : `jaspe_bureau::session` rend
    # `CanvasError::Memory` quand l'image de l'écran est refusée.
    step "cargo test (essais/memoire-bureau : allocateur qui refuse)"
    cargo test --manifest-path essais/memoire-bureau/Cargo.toml \
        --target-dir target/essai-memoire-bureau

    # Galet (chargeur UEFI) et les cibles nues : le sous-ensemble qu'un
    # chargeur embarquerait se construit sans `std`, avec `alloc` seul
    # (docs/design/galet.md, exigence J-G1).
    for target in x86_64-unknown-uefi x86_64-unknown-none; do
        step "cargo build --target $target (sous-ensemble de démarrage)"
        cargo build --release --target "$target" \
            -p jaspe-geom -p jaspe-raster -p jaspe-theme -p jaspe-display -p jaspe-atlas -p jaspe-text \
            -p jaspe-icons -p jaspe-iconpark -p jaspe-layout -p jaspe-ui -p jaspe-widgets -p jaspe-vt
        # Le bureau tourne comme processus de Silex : sans `std` lui aussi
        # (docs/interface-bureau.md).
        step "cargo build --target $target (bureau)"
        cargo build --release --target "$target" -p jaspe-desktop -p jaspe-bureau -p jaspe-wire -p jaspe-reglages -p jaspe-reseau -p jaspe-charts
        step "cargo build --target $target (profil de démarrage, atlas)"
        cargo build --release --target "$target" -p jaspe-boot --no-default-features --features atlas
    done

    # Taille de chaque variante dans un binaire UEFI optimisé pour la
    # taille, plafond du code de la variante (a) (exigence J-G7) et
    # plafonds du profil de démarrage retenu (UEFI et nu).
    step "mesures/galet/mesurer.sh"
    mesures/galet/mesurer.sh
fi

# Miri interprète sur un seul fil : chaque test passe dans son propre
# processus, MIRI_JOBS à la fois (8 par défaut), après une compilation
# commune. MIRI_SHARD=k/n ne garde que la k-ième tranche sur n (tests
# distribués tour à tour dans l'ordre de la liste : les tests lourds d'un
# même fichier, voisins, tombent dans des tranches différentes) ; la CI
# lance les n tranches en parallèle. Un test qui dépasse MIRI_MAX_SECS
# secondes de processeur (150 par défaut) fait échouer le passage même s'il est vert :
# la dérive se voit avant de pousser. Les plus lents sont affichés à la fin.
miri() {
    export MIRIFLAGS="${MIRIFLAGS:-} -Zmiri-disable-isolation"
    local cargo=(cargo "+${MIRI_TOOLCHAIN}" miri test --quiet)
    local jobs="${MIRI_JOBS:-8}" max="${MIRI_MAX_SECS:-150}" shard="${MIRI_SHARD:-1/$MIRI_SLICES}"
    local k="${shard%/*}" n="${shard#*/}" dir pkg t name target
    if ! [[ "$k" =~ ^[0-9]+$ && "$n" =~ ^[0-9]+$ ]] || ((n < 1 || k < 1 || k > n)); then
        echo "MIRI_SHARD invalide : $shard (attendu k/n, 1 ≤ k ≤ n)" >&2
        return 2
    fi
    if ((n != MIRI_SLICES)); then
        echo "MIRI_SHARD $shard : la porte et la CI découpent en $MIRI_SLICES tranches" >&2
        return 2
    fi
    # Journaux sous target/ (et non sous /tmp) : ils restent lisibles après
    # la fin, jusqu'au passage suivant, même après un redémarrage.
    local work="${MIRI_WORK:-target/miri-check}" ignores="${MIRI_IGNORES:-outils/miri-ignores.txt}"
    rm -rf "$work"
    mkdir -p "$work"
    : >"$work/times"
    "${cargo[@]}" --workspace --no-run
    # Liste des tests : paquet, cible, nom (vide pour les tests de doc).
    for dir in crates/*/; do
        pkg="$(basename "$dir")"
        # Seulement les membres de l'espace (un dossier en préparation,
        # hors de `members`, n'est pas un paquet que cargo connaisse).
        grep -q "\"crates/$pkg\"" Cargo.toml || continue
        local targets=()
        [[ -f "${dir}src/lib.rs" ]] && targets+=("--lib")
        for t in "${dir}"tests/*.rs; do
            [[ -f "$t" ]] && targets+=("--test=$(basename "$t" .rs)")
        done
        for target in "${targets[@]}"; do
            "${cargo[@]}" -p "$pkg" "$target" -- --list --format terse 2>/dev/null \
                | sed -n 's/: test$//p' \
                | while IFS= read -r name; do
                    printf '%s\t%s\t%s\n' "$pkg" "$target" "$name"
                done >>"$work/all"
        done
        [[ -f "${dir}src/lib.rs" ]] && printf '%s\t--doc\t\n' "$pkg" >>"$work/all"
    done
    bounded "$work/all"
    # Répartition par durées mesurées, vérifiée (tout test dans une seule
    # tranche, aucune vide, charges équilibrées) avant d'en prendre une.
    local durations="${MIRI_DURATIONS:-outils/miri-durees.txt}"
    bounded "$durations"
    # `|| return 1` : dans une fonction appelée sous `if` ou `||`, `set -e`
    # est suspendu, et un découpage refusé ne doit jamais n'être que dit.
    outils/tranches-miri.sh verifier "$n" "$durations" "$work/all" || return 1
    outils/tranches-miri.sh repartir "$n" "$durations" <"$work/all" >"$work/assigned" || return 1
    awk -F'\t' -v k="$k" '$1 == k { print $2 "\t" $3 "\t" $4 }' "$work/assigned" >"$work/list"
    bounded "$work/list"
    # Durée comptée en temps de processeur (utilisateur + système, enfants
    # compris) : elle ne dépend pas de la charge de la machine, le
    # plafond ne bat donc pas au rythme des autres travaux.
    run_one() {
        # LC_ALL=C : un point décimal, que awk lit (et non « 0,5 »).
        local log cpu spent LC_ALL=C TIMEFORMAT='%U %S'
        log="$work/$(printf '%s' "$1$2$3" | tr -c 'A-Za-z0-9_' '_').log"
        local args=("$2")
        [[ -n "$3" ]] && args+=(-- --exact "$3")
        if ! { time "${cargo[@]}" -p "$1" "${args[@]}" >"$log" 2>&1; } 2>"$log.cpu"; then
            echo "$1 $2 $3" >>"$work/failed"
            return
        fi
        bounded "$log" "$log.cpu" || return 1
        # Vert seulement si le test a tourné et réussi : un test ignoré est
        # inscrit à part, un test que le filtre n'a pas trouvé est un échec.
        if [[ -n "$3" ]]; then
            local verdict
            verdict="$(sed -n 's/^test result: ok\. \([0-9]*\) passed; 0 failed; \([0-9]*\) ignored;.*/\1 \2/p' "$log" | tail -n 1)"
            case "$verdict" in
                "1 0") ;;
                "0 1")
                    echo "$1 $2 $3" >>"$work/ignored"
                    return
                    ;;
                *)
                    echo "$1 $2 $3" >>"$work/failed"
                    return
                    ;;
            esac
        elif ! grep -q '^test result: ok\.' "$log"; then
            echo "$1 $2 $3" >>"$work/failed"
            return
        fi
        cpu="$(tail -n 1 "$log.cpu")"
        spent="$(awk '{ printf "%d", $1 + $2 + 0.5 }' <<<"$cpu")"
        echo "$spent s  $1 $2 $3" >>"$work/times"
        # Plafond propre d'un essai insécable (outils/miri-plafonds.txt,
        # vérifié par tranches-miri.sh) ; le plafond général reste un
        # plancher (la CI, plus lente, en a un plus haut).
        local own cap="$max"
        own="$(awk -v k="$1 $2 $3" '!/^#/ && NF >= 4 && ($2 " " $3 " " $4) == k { print $1 }' "${MIRI_PLAFONDS:-outils/miri-plafonds.txt}" 2>/dev/null || true)"
        if [[ "$own" =~ ^[0-9]+$ ]] && ((own > cap)); then cap="$own"; fi
        if ((spent > cap)); then
            echo "$spent s  $1 $2 $3" >>"$work/slow"
        fi
    }
    echo "$(wc -l <"$work/list") tests sous Miri (tranche $k/$n sur $(wc -l <"$work/all")), $jobs à la fois, plafond $max s par test"
    # Nombre de tâches en cours tenu à la main : pas de `jobs | wc -l` (sous
    # `set -E` et `pipefail`, ce tuyau a fini en SIGPIPE, code 141). Le
    # statut rendu par `wait -n` n'a pas à être lu : chaque test inscrit
    # son résultat, et le comptage plus bas échoue s'il en manque un.
    local running=0
    while IFS=$'\t' read -r pkg target name; do
        if ((running >= jobs)); then
            wait -n || :
            running=$((running - 1))
        fi
        run_one "$pkg" "$target" "$name" &
        running=$((running + 1))
    done <"$work/list"
    wait
    # Comptage explicite : chaque test de la tranche doit avoir laissé un
    # résultat (durée ou échec). Une écriture perdue (disque plein, journal
    # tronqué) ou un test qui n'a pas tourné fait échouer le passage, au
    # lieu d'un « vert » sur une partie seulement des tests.
    local expected got green ignored=0 failed=0 f
    bounded "$work/list" "$work/times"
    for f in failed slow ignored; do
        if [[ -e "$work/$f" ]]; then bounded "$work/$f"; fi
    done
    expected="$(wc -l <"$work/list")"
    green="$(wc -l <"$work/times")"
    if [[ -f "$work/failed" ]]; then failed="$(wc -l <"$work/failed")"; fi
    if [[ -f "$work/ignored" ]]; then ignored="$(wc -l <"$work/ignored")"; fi
    got=$((green + failed + ignored))
    if ((expected == 0 || got != expected)); then
        echo "Miri : $got résultats sur $expected tests attendus (écriture perdue ou test non lancé)" >&2
        return 1
    fi
    echo "Miri : $green verts, $ignored ignorés (comptés à part, jamais verts), $failed en échec, sur $expected"
    echo "Les plus lents :"
    # sed lit toute l'entrée : avec head, sort peut mourir de SIGPIPE et
    # pipefail ferait échouer le script alors que tout est vert.
    sort -rn "$work/times" | sed -n 1,8p
    # Les durées de la tranche, gardées pour outils/miri-durees.sh.
    local times_dir="${MIRI_TIMES:-target/miri-times}"
    mkdir -p "$times_dir"
    cp "$work/times" "$times_dir/$k-$n.txt"
    local status=0
    if ((green == 0)); then
        echo "Miri : aucun test vert" >&2
        status=1
    fi
    # Un test ignoré n'a rien prouvé : il est nommé, et il doit avoir été
    # inscrit (avec sa raison) dans la liste relue des tests ignorés.
    if ((ignored > 0)); then
        bounded "$ignores"
        echo "Ignorés sous Miri (non vérifiés par Miri) :"
        while IFS= read -r f; do
            echo "  $f"
            if ! grep -qxF -- "$f" "$ignores"; then
                echo "Miri : test ignoré sans être inscrit dans $ignores : $f" >&2
                status=1
            fi
        done <"$work/ignored"
    fi
    if [[ -s "$work/failed" ]]; then
        echo "Échecs sous Miri :" >&2
        while IFS= read -r f; do
            echo "--- $f" >&2
            local log="$work/$(printf '%s' "${f// /}" | tr -c 'A-Za-z0-9_' '_').log"
            bounded "$log"
            tail -n 40 "$log" >&2
        done <"$work/failed"
        status=1
    fi
    if [[ -s "$work/slow" ]]; then
        echo "Tests sous Miri au-delà du plafond de $max s (à alléger sous cfg(miri)) :" >&2
        sort -rn "$work/slow" >&2
        status=1
    fi
    return "$status"
}

# Une tranche, chronométrée : au-delà de MIRI_SLICE_SECONDS, échec (la CI
# l'annulerait au délai de son travail, 1 200 s).
miri_timed() {
    local start=$SECONDS took status=0
    miri || status=$?
    took=$((SECONDS - start))
    echo "Miri : tranche ${MIRI_SHARD:-} en $took s (au plus $MIRI_SLICE_SECONDS s)"
    if ((took > MIRI_SLICE_SECONDS)); then
        echo "Miri : tranche ${MIRI_SHARD:-} trop longue ($took s > $MIRI_SLICE_SECONDS s) : à répartir autrement ou à alléger" >&2
        status=1
    fi
    return "$status"
}

# Toutes les tranches, l'une après l'autre, ou la seule demandée (MIRI_SHARD).
miri_all() {
    local k
    if [[ -n "${MIRI_SHARD:-}" ]]; then
        miri_timed
        return
    fi
    for ((k = 1; k <= MIRI_SLICES; k++)); do
        (
            export MIRI_SHARD="$k/$MIRI_SLICES"
            MIRI_WORK="target/miri-check/$k-$MIRI_SLICES"
            miri_timed
        ) || return 1
    done
}

if [[ "$MODE" == "--no-miri" ]]; then
    step "Miri sauté (--no-miri)"
elif cargo "+${MIRI_TOOLCHAIN}" miri --version >/dev/null 2>&1; then
    step "cargo +${MIRI_TOOLCHAIN} miri test (un processus par test)"
    # Isolation levée : les tests d'images de référence lisent `tests/ref/`.
    miri_all
elif [[ "${REQUIRE_MIRI:-0}" == "1" || "$MODE" == "--miri-only" ]]; then
    echo "Miri absent pour ${MIRI_TOOLCHAIN} alors qu'il est exigé" >&2
    exit 1
else
    step "Miri absent pour ${MIRI_TOOLCHAIN} : étape sautée"
fi

step "check.sh : tout est vert"
