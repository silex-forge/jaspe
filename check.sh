#!/usr/bin/env bash
# Vérification complète de Jaspe : format, lints, tests, Miri.
# Usage : ./check.sh              (tout)
#         ./check.sh --no-miri    (sans Miri, pour itérer vite)
#         ./check.sh --miri-only  (Miri seul)
# REQUIRE_MIRI=1 : échec si la chaîne de Miri manque (au lieu de sauter).
# Compilation bornée à 8 tâches par défaut (CARGO_BUILD_JOBS pour changer) ;
# Miri, 8 tests à la fois (MIRI_JOBS pour changer).
set -euo pipefail

cd "$(dirname "$0")"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-8}"
export RUST_TEST_THREADS="${RUST_TEST_THREADS:-8}"

# Chaîne nocturne figée qui porte Miri (la chaîne stable vient de
# `rust-toolchain.toml`).
MIRI_TOOLCHAIN="${MIRI_TOOLCHAIN:-nightly-2026-12-06}"

step() { printf '\n== %s\n' "$*"; }

MODE="${1:-}"
case "$MODE" in
    "" | --no-miri | --miri-only) ;;
    *) echo "usage : $0 [--no-miri | --miri-only]" >&2; exit 2 ;;
esac

if [[ "$MODE" != "--miri-only" ]]; then
    step "cargo fmt --check"
    cargo fmt --all -- --check

    step "cargo clippy --all-targets -- -D warnings"
    cargo clippy --workspace --all-targets -- -D warnings

    # Fichiers de conformité du bidirectionnel (15 Mo, non versés) :
    # récupérés s'ils manquent, sommes SHA-256 vérifiées.
    step "third_party/unicode/recuperer-tests-bidi.sh"
    third_party/unicode/recuperer-tests-bidi.sh

    step "cargo test"
    cargo test --workspace

    # La palette système (`cadre_systeme`) n'existe que sous la fonctionnalité
    # `system` : on la teste à part, sans l'activer pour le reste de l'espace.
    step "cargo test -p jaspe-theme --features system"
    cargo test -p jaspe-theme --features system
fi

# Miri interprète sur un seul fil : chaque test passe dans son propre
# processus, MIRI_JOBS à la fois (8 par défaut), après une compilation
# commune. Les durées des tests les plus lents sont affichées à la fin.
miri() {
    export MIRIFLAGS="${MIRIFLAGS:-} -Zmiri-disable-isolation"
    local cargo=(cargo "+${MIRI_TOOLCHAIN}" miri test --quiet)
    local jobs="${MIRI_JOBS:-8}" dir pkg t name target
    # Journaux sous target/ (et non sous /tmp) : ils restent lisibles après
    # la fin, jusqu'au passage suivant, même après un redémarrage.
    local work="target/miri-check"
    rm -rf "$work"
    mkdir -p "$work"
    "${cargo[@]}" --workspace --no-run
    # Liste des tests : paquet, cible, nom (vide pour les tests de doc).
    for dir in crates/*/; do
        pkg="$(basename "$dir")"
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
                done >>"$work/list"
        done
        [[ -f "${dir}src/lib.rs" ]] && printf '%s\t--doc\t\n' "$pkg" >>"$work/list"
    done
    run_one() {
        local start=$SECONDS log
        log="$work/$(printf '%s' "$1$2$3" | tr -c 'A-Za-z0-9_' '_').log"
        if [[ -n "$3" ]]; then
            "${cargo[@]}" -p "$1" "$2" -- --exact "$3" >"$log" 2>&1 || {
                echo "$1 $2 $3" >>"$work/failed"
                return
            }
        else
            "${cargo[@]}" -p "$1" "$2" >"$log" 2>&1 || {
                echo "$1 $2" >>"$work/failed"
                return
            }
        fi
        echo "$((SECONDS - start)) s  $1 $2 $3" >>"$work/times"
    }
    echo "$(wc -l <"$work/list") tests sous Miri, $jobs à la fois"
    while IFS=$'\t' read -r pkg target name; do
        while (($(jobs -rp | wc -l) >= jobs)); do
            wait -n || true
        done
        run_one "$pkg" "$target" "$name" &
    done <"$work/list"
    wait
    echo "Les plus lents :"
    # sed lit toute l'entrée : avec head, sort peut mourir de SIGPIPE et
    # pipefail ferait échouer le script alors que tout est vert.
    sort -rn "$work/times" | sed -n 1,8p
    if [[ -s "$work/failed" ]]; then
        echo "Échecs sous Miri :" >&2
        while IFS= read -r f; do
            echo "--- $f" >&2
            tail -n 40 "$work/$(printf '%s' "${f// /}" | tr -c 'A-Za-z0-9_' '_').log" >&2 || true
        done <"$work/failed"
        return 1
    fi
}

if [[ "$MODE" == "--no-miri" ]]; then
    step "Miri sauté (--no-miri)"
elif cargo "+${MIRI_TOOLCHAIN}" miri --version >/dev/null 2>&1; then
    step "cargo +${MIRI_TOOLCHAIN} miri test (un processus par test)"
    # Isolation levée : les tests d'images de référence lisent `tests/ref/`.
    miri
elif [[ "${REQUIRE_MIRI:-0}" == "1" || "$MODE" == "--miri-only" ]]; then
    echo "Miri absent pour ${MIRI_TOOLCHAIN} alors qu'il est exigé" >&2
    exit 1
else
    step "Miri absent pour ${MIRI_TOOLCHAIN} : étape sautée"
fi

step "check.sh : tout est vert"
