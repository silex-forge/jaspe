# Journal des versions de la boîte à outils graphique (`ui/`)

## 0.2.0 — 2026-12-09 · « Géométrie »

- `silex-geom` (`no_std`, sans `unsafe`, sans allocation) : `Point`, `Size`, `Rect` demi-ouvert dont tout résultat vide est `Rect::EMPTY` (intersection, union, inclusion, décalage et retrait saturés, miroir horizontal involutif dans un conteneur).
- Virgule fixe 24.8 (`Fixed`, `PointF`) : 1/256 px, la résolution de la couverture sur 8 bits ; partie entière par défaut et par excès, produit et quotient arrondis vers −∞ et saturés.
- `Span` (plage de rangée, différence en deux morceaux) et `PanRect` : rectangle aux coins coupés à 45° en escalier exact (charte 4.2), `p(p+1)/2` pixels retirés par coin, pan borné à la moitié du petit côté, forme intérieure d'un contour (pan `p − w`).
- `Region` : dégâts bornés à 16 rectangles ; rectangles couverts ignorés ou retirés, fusion gratuite des voisins, fusion la moins coûteuse quand elle est pleine ; englobant exact, aucun pixel perdu.
- `Scale` : facteur entier 1 à 8 seulement (la charte interdit les échelles fractionnaires).
- Aucune arithmétique non vérifiée (`clippy::arithmetic_side_effects` refusé dans la crate) ; 24 tests dont des propriétés sur entrées aléatoires et hostiles, sous Miri aussi.

## 0.1.0 — 2026-12-09 · « Espace de travail et outils de test »

- Espace de travail Cargo séparé `ui/` (édition 2024, chaîne de `rust-toolchain.toml`), lints stricts communs : `unsafe_code = "forbid"`, documentation obligatoire, conversions numériques signalées ; tests avec vérifications de débordement.
- `ui/check.sh` : `cargo fmt --check`, `cargo clippy --all-targets -D warnings`, `cargo test`, puis `cargo miri test` sur `nightly-2026-12-06` s'il est installé ; compilation bornée à 8 tâches.
- `silex-testkit` : générateur SplitMix64 déterministe (graine rejouable par `SILEX_SEED`, valeurs hostiles), FNV-1a 64, images PGM/PPM en texte (P2/P3) et comparaison aux références de `ui/tests/ref/` (`SILEX_BLESS=1` pour régénérer, image obtenue écrite dans `ui/target/raster-diff/`).
