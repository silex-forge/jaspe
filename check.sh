#!/usr/bin/env bash
# Vérification complète de l'espace `ui/` : format, lints, tests, Miri.
# Usage : ui/check.sh            (tout)
#         ui/check.sh --no-miri  (sans Miri, pour itérer vite)
# Compilation bornée à 8 tâches : un autre travail mesure des performances
# sur la même machine.
set -euo pipefail

cd "$(dirname "$0")"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-8}"
export RUST_TEST_THREADS="${RUST_TEST_THREADS:-8}"

# Chaîne nocturne figée qui porte Miri (la chaîne stable vient de
# `rust-toolchain.toml` à la racine du dépôt).
MIRI_TOOLCHAIN="${MIRI_TOOLCHAIN:-nightly-2026-12-06}"

step() { printf '\n== %s\n' "$*"; }

step "cargo fmt --check"
cargo fmt --all -- --check

step "cargo clippy --all-targets -- -D warnings"
cargo clippy --workspace --all-targets -- -D warnings

step "cargo test"
cargo test --workspace

# La palette système (`cadre_systeme`) n'existe que sous la fonctionnalité
# `system` : on la teste à part, sans l'activer pour le reste de l'espace.
step "cargo test -p silex-theme --features system"
cargo test -p silex-theme --features system

if [[ "${1:-}" == "--no-miri" ]]; then
    step "Miri sauté (--no-miri)"
elif cargo "+${MIRI_TOOLCHAIN}" miri --version >/dev/null 2>&1; then
    step "cargo +${MIRI_TOOLCHAIN} miri test"
    # Isolation levée : les tests d'images de référence lisent `tests/ref/`.
    MIRIFLAGS="${MIRIFLAGS:-} -Zmiri-disable-isolation" \
        cargo "+${MIRI_TOOLCHAIN}" miri test --workspace
else
    step "Miri absent pour ${MIRI_TOOLCHAIN} : étape sautée"
fi

step "ui/check.sh : tout est vert"
