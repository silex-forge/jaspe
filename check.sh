#!/usr/bin/env bash
# Vérification complète de Jaspe : format, lints, tests, Miri.
# Usage : ./check.sh              (tout)
#         ./check.sh --no-miri    (sans Miri, pour itérer vite)
#         ./check.sh --miri-only  (Miri seul)
# REQUIRE_MIRI=1 : échec si la chaîne de Miri manque (au lieu de sauter).
# Compilation bornée à 8 tâches par défaut (CARGO_BUILD_JOBS pour changer).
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

    step "cargo test"
    cargo test --workspace

    # La palette système (`cadre_systeme`) n'existe que sous la fonctionnalité
    # `system` : on la teste à part, sans l'activer pour le reste de l'espace.
    step "cargo test -p jaspe-theme --features system"
    cargo test -p jaspe-theme --features system
fi

if [[ "$MODE" == "--no-miri" ]]; then
    step "Miri sauté (--no-miri)"
elif cargo "+${MIRI_TOOLCHAIN}" miri --version >/dev/null 2>&1; then
    step "cargo +${MIRI_TOOLCHAIN} miri test"
    # Isolation levée : les tests d'images de référence lisent `tests/ref/`.
    MIRIFLAGS="${MIRIFLAGS:-} -Zmiri-disable-isolation" \
        cargo "+${MIRI_TOOLCHAIN}" miri test --workspace
elif [[ "${REQUIRE_MIRI:-0}" == "1" || "$MODE" == "--miri-only" ]]; then
    echo "Miri absent pour ${MIRI_TOOLCHAIN} alors qu'il est exigé" >&2
    exit 1
else
    step "Miri absent pour ${MIRI_TOOLCHAIN} : étape sautée"
fi

step "check.sh : tout est vert"
