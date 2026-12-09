# Journal des versions de la boîte à outils graphique (`ui/`)

## 0.1.0 — 2026-12-09 · « Espace de travail et outils de test »

- Espace de travail Cargo séparé `ui/` (édition 2024, chaîne de `rust-toolchain.toml`), lints stricts communs : `unsafe_code = "forbid"`, documentation obligatoire, conversions numériques signalées ; tests avec vérifications de débordement.
- `ui/check.sh` : `cargo fmt --check`, `cargo clippy --all-targets -D warnings`, `cargo test`, puis `cargo miri test` sur `nightly-2026-12-06` s'il est installé ; compilation bornée à 8 tâches.
- `silex-testkit` : générateur SplitMix64 déterministe (graine rejouable par `SILEX_SEED`, valeurs hostiles), FNV-1a 64, images PGM/PPM en texte (P2/P3) et comparaison aux références de `ui/tests/ref/` (`SILEX_BLESS=1` pour régénérer, image obtenue écrite dans `ui/target/raster-diff/`).
