#!/usr/bin/env bash
# Essais de la porte de qualité : chaque garde est mise devant le défaut
# qu'elle doit arrêter, et l'essai échoue si elle le laisse passer.
#   1. « aucun C » (outils/aucun_c.py) : crate -sys, crate cc, script de
#      construction qui lance un compilateur, source C locale, `links`,
#      cargo tree en échec ou muet ;
#   2. Miri (check.sh --miri-only) : un test ignoré est compté à part, jamais
#      comme vert, et refusé s'il n'est pas inscrit ; un test que le filtre
#      ne trouve pas est un échec ;
#   3. mutations (outils/muter.sh, outils/bilan-mutations.sh) : un mutant qui
#      ne compile pas n'est jamais compté comme tué.
# Tout se passe sous target/essais-porte/ (rien sous /tmp), avec de petits
# espaces de travail sans dépendance distante et un faux cargo pour 2 et 3.
set -Eeuo pipefail
trap 'echo "essais-porte : échec (code $?) à la ligne $LINENO : $BASH_COMMAND" >&2' ERR
cd "$(dirname "$0")/.."
root="$PWD"
work="$root/target/essais-porte"
rm -rf "$work"
mkdir -p "$work"
tests=0

# expect <code attendu> <motif attendu dans la sortie> <nom> -- commande…
expect() {
    local want="$1" pattern="$2" name="$3" got=0 out
    shift 4
    out="$("$@" 2>&1)" || got=$?
    tests=$((tests + 1))
    if ((got != want)) || ! grep -qE -- "$pattern" <<<"$out"; then
        echo "essais-porte : « $name » : code $got (attendu $want), motif attendu : $pattern" >&2
        tail -n 15 <<<"$out" >&2
        return 1
    fi
}

# ---- 1. Aucun C ---------------------------------------------------------
# crate <dossier> <nom> <lignes de Cargo.toml en plus…>
crate() {
    local dir="$1" name="$2"
    shift 2
    mkdir -p "$dir/src"
    {
        printf '[package]\nname = "%s"\nversion = "0.0.0"\nedition = "2024"\n' "$name"
        printf '%s\n' "$@"
    } >"$dir/Cargo.toml"
    echo "" >"$dir/src/lib.rs"
}
space() { printf '[workspace]\nresolver = "3"\nmembers = ["app"]\n' >"$1/Cargo.toml"; }
none_c() { python3 -I "$root/outils/aucun_c.py" --manifest-path "$1/Cargo.toml"; }

w="$work/propre"
mkdir -p "$w"
space "$w"
crate "$w/app" app
echo 'fn main() { println!("cargo::rerun-if-changed=build.rs"); }' >"$w/app/build.rs"
expect 0 'aucun-c : vert' "espace en Rust seul" -- none_c "$w"

w="$work/sys"
mkdir -p "$w"
space "$w"
crate "$w/app" app '[dependencies]' 'zlib-sys = { path = "../zlib-sys" }'
crate "$w/zlib-sys" zlib-sys
expect 1 'crate interdite dans l.arbre : zlib-sys' "crate -sys" -- none_c "$w"

w="$work/cc"
mkdir -p "$w"
space "$w"
crate "$w/app" app '[build-dependencies]' 'cc = { path = "../cc" }'
echo 'fn main() {}' >"$w/app/build.rs"
crate "$w/cc" cc
expect 1 'crate interdite dans l.arbre : cc' "crate cc en dépendance de construction" -- none_c "$w"

w="$work/uefi"
mkdir -p "$w"
space "$w"
crate "$w/app" app "[target.'cfg(target_os = \"uefi\")'.dependencies]" 'cmake = { path = "../cmake" }'
crate "$w/cmake" cmake
expect 1 '\[x86_64-unknown-uefi\] crate interdite dans l.arbre : cmake' "crate du C pour la seule cible UEFI" -- none_c "$w"

w="$work/script"
mkdir -p "$w"
space "$w"
crate "$w/app" app
cat >"$w/app/build.rs" <<'EOF'
// Compile du C sans la crate `cc` : le compilateur est lancé à la main.
fn main() {
    let out = std::env::var("OUT_DIR").unwrap();
    std::fs::write(format!("{out}/x.txt"), "int x(void) { return 1; }").unwrap();
    let _ = std::process::Command::new("cc").arg("-c").arg(format!("{out}/x.txt")).status();
}
EOF
expect 1 'build.rs:[0-9]+ lance un processus' "script de construction qui compile du C" -- none_c "$w"

w="$work/source"
mkdir -p "$w"
space "$w"
crate "$w/app" app
echo 'int x(void) { return 1; }' >"$w/app/src/x.c"
expect 1 'source ou objet natif : .*x\.c' "source C dans une crate locale" -- none_c "$w"

w="$work/links"
mkdir -p "$w"
space "$w"
crate "$w/app" app 'links = "z"'
echo 'fn main() {}' >"$w/app/build.rs"
expect 1 'déclare links = "z"' "liaison native déclarée" -- none_c "$w"

# Faux cargo : `tree` en échec, puis `tree` muet.
fake="$work/faux"
mkdir -p "$fake/echec" "$fake/muet"
printf '#!/usr/bin/env bash\necho "error: failed to load manifest" >&2\nexit 101\n' >"$fake/echec/cargo"
printf '#!/usr/bin/env bash\n[[ "$1" == metadata ]] && echo "{\\"packages\\":[]}"\nexit 0\n' >"$fake/muet/cargo"
chmod +x "$fake/echec/cargo" "$fake/muet/cargo"
with_path() {
    local dir="$1"
    shift
    PATH="$dir:$PATH" "$@"
}
expect 1 'cargo tree a échoué : rien n.a été contrôlé' "cargo tree en échec" -- with_path "$fake/echec" none_c "$work/propre"
expect 1 'cargo tree ne rend aucun paquet' "cargo tree muet" -- with_path "$fake/muet" none_c "$work/propre"

# ---- 2. Miri : test ignoré, test introuvable ------------------------------
# Faux cargo : deux tests par cible ; le test « deux » de la bibliothèque de
# jaspe-geom est ignoré (ESSAI_MIRI=ignore) ou filtré (ESSAI_MIRI=filtre).
mkdir -p "$fake/miri"
cat >"$fake/miri/cargo" <<'EOF'
#!/usr/bin/env bash
args=" $* "
if [[ "$args" == *" --list "* ]]; then printf 'un: test\ndeux: test\n'; exit 0; fi
if [[ "$args" == *" -p jaspe-geom --lib -- --exact deux "* ]]; then
    case "${ESSAI_MIRI:-}" in
        ignore) printf 'running 1 test\ntest deux ... ignored\n\ntest result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 1 filtered out; finished in 0.00s\n'; exit 0 ;;
        filtre) printf 'running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 2 filtered out; finished in 0.00s\n'; exit 0 ;;
    esac
fi
if [[ "$args" == *" --exact "* ]]; then
    printf 'running 1 test\ntest x ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out; finished in 0.00s\n'
elif [[ "$args" == *" --doc "* ]]; then
    printf 'running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n'
fi
exit 0
EOF
chmod +x "$fake/miri/cargo"
: >"$work/aucun-ignore.txt"
echo "jaspe-geom --lib deux" >"$work/inscrit.txt"
miri_gate() {
    local mode="$1" list="$2"
    ESSAI_MIRI="$mode" MIRI_IGNORES="$list" MIRI_WORK="$work/miri-$mode" MIRI_JOBS=8 MIRI_SHARD=1/1 MIRI_SLICES_ESSAI=1 MIRI_TIMES="$work/miri-times" MIRI_SANS_DUREE=1 MIRI_PLAFONDS=/dev/null \
        PATH="$fake/miri:$PATH" "$root/check.sh" --miri-only
}
expect 0 ' verts, 0 ignorés .*, 0 en échec' "Miri tout vert" -- miri_gate vert "$work/aucun-ignore.txt"
all="$(wc -l <"$work/miri-vert/list")"
expect 1 'test ignoré sans être inscrit .* jaspe-geom --lib deux' "Miri : test ignoré non inscrit" -- miri_gate ignore "$work/aucun-ignore.txt"
expect 0 "Miri : $((all - 1)) verts, 1 ignorés \(comptés à part, jamais verts\), 0 en échec, sur $all" \
    "Miri : test ignoré inscrit, compté à part" -- miri_gate ignore "$work/inscrit.txt"
expect 1 "Miri : $((all - 1)) verts, 0 ignorés .*, 1 en échec, sur $all" "Miri : test que le filtre ne trouve pas" -- miri_gate filtre "$work/aucun-ignore.txt"

# ---- 3. Mutations : « ne compile pas » n'est pas « tuée » -----------------
mkdir -p "$fake/mut" "$work/mut"
cat >"$fake/mut/cargo" <<'EOF'
#!/usr/bin/env bash
args=" $* "
case "${ESSAI_MUT:-}" in
    compile) printf 'error[E0308]: mismatched types\nerror: could not compile `x` (lib) due to 1 previous error\n' >&2; exit 101 ;;
    tue) [[ "$args" == *" --no-run "* ]] && exit 0
        printf 'running 1 test\ntest borne ... FAILED\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored\nerror: test failed, to rerun pass `--lib`\n'; exit 101 ;;
    survit) [[ "$args" == *" --no-run "* ]] && exit 0
        printf 'running 1 test\ntest borne ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored\n'; exit 0 ;;
    muet) [[ "$args" == *" --no-run "* ]] && exit 0
        exit 101 ;;
esac
exit 0
EOF
chmod +x "$fake/mut/cargo"
target="target/essais-porte/mut/cible.txt"
echo "borne = 4" >"$target"
journal="$work/mut/journal"
mutate() {
    local mode="$1" name="$2" expr="${3:-s/4/5/}"
    ESSAI_MUT="$mode" MUTER_JOURNAL="$journal" MUTER_PREFIXE="" PATH="$fake/mut:$PATH" \
        "$root/outils/muter.sh" "$name" "$target" "$expr" -p x
}
expect 3 'MUTANT casse : NE COMPILE PAS' "mutant qui ne compile pas" -- mutate compile casse
expect 0 'MUTANT prise : TUÉE' "mutant tué par un test" -- mutate tue prise
expect 1 'MUTANT libre : SURVIT' "mutant qui survit" -- mutate survit libre
expect 4 'MUTANT flou : INDÉTERMINÉE' "tests sans bilan" -- mutate muet flou
expect 2 'MUTANT rien : NON APPLIQUÉE' "substitution sans effet" -- mutate tue rien 's/absent/x/'
[[ "$(cat "$target")" == "borne = 4" ]] || { echo "essais-porte : fichier muté non restauré" >&2; exit 1; }
expect 1 '5 essayées, 1 tuées, 1 survivantes, 1 qui ne compilent pas, 1 indéterminées, 1 non appliquées' \
    "bilan : chaque verdict dans sa classe" -- "$root/outils/bilan-mutations.sh" "$journal"
echo "MUTANT seule : TUÉE (test borne FAILED)" >"$work/mut/tuees"
expect 0 '1 essayées, 1 tuées, 0 survivantes, 0 qui ne compilent pas' "bilan tout tué" -- "$root/outils/bilan-mutations.sh" "$work/mut/tuees"
echo "MUTANT casse : NE COMPILE PAS" >"$work/mut/casse"
expect 1 '1 essayées, 0 tuées, .* 1 qui ne compilent pas' "bilan : seul mutant non construit, jamais vert" -- "$root/outils/bilan-mutations.sh" "$work/mut/casse"

# ---- 4. Tranches de Miri : la porte découpe comme la CI -------------------
t="$root/outils/tranches-miri.sh"
expect 0 'tranches Miri : 20 tranches, d.accord' "tranches : check.sh et ci.yml d'accord" -- \
    "$t" accord "$root/check.sh" "$root/.github/workflows/ci.yml"
mkdir -p "$work/tranches"
sed 's/shard: \[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20\]/shard: [1, 2, 3, 4, 5, 6]/' "$root/.github/workflows/ci.yml" >"$work/tranches/ci-six.yml"
expect 1 'check.sh en annonce 20 .*la matrice .* dit « 1, 2, 3, 4, 5, 6 »' "tranches : matrice de la CI à six" -- \
    "$t" accord "$root/check.sh" "$work/tranches/ci-six.yml"
sed 's|MIRI_SHARD: "${{ matrix.shard }}/20"|MIRI_SHARD: "${{ matrix.shard }}/6"|' "$root/.github/workflows/ci.yml" >"$work/tranches/ci-shard.yml"
expect 1 'MIRI_SHARD de .* ne dit pas /20' "tranches : MIRI_SHARD de la CI à six" -- \
    "$t" accord "$root/check.sh" "$work/tranches/ci-shard.yml"
grep -v 'MIRI_SLICE_SECONDS' "$root/.github/workflows/ci.yml" >"$work/tranches/ci-libre.yml"
expect 1 'ne chronomètre pas ses tranches' "tranches : la CI sans chronomètre" -- \
    "$t" accord "$root/check.sh" "$work/tranches/ci-libre.yml"
sed 's/^MIRI_SLICES=20$/MIRI_SLICES=7/' "$root/check.sh" >"$work/tranches/check-sept.sh"
expect 1 'check.sh en annonce 7' "tranches : check.sh à sept" -- \
    "$t" accord "$work/tranches/check-sept.sh" "$root/.github/workflows/ci.yml"
sed 's/timeout-minutes: 20/timeout-minutes: 40/' "$root/.github/workflows/ci.yml" >"$work/tranches/ci-delai.yml"
expect 1 'délai de 20 minutes .* a bougé' "tranches : délai du travail relevé" -- \
    "$t" accord "$root/check.sh" "$work/tranches/ci-delai.yml"
# Réductions sous Miri : tous les cfg(miri) sont inscrits ; une inscription
# absente (ou en trop) fait échouer.
expect 0 'réductions sous Miri : [0-9]+ fichiers, tous inscrits' "réductions : toutes inscrites" -- \
    "$t" reductions
: >"$work/tranches/aucune-inscription"
expect 1 'réductions sous Miri : écart' "réductions : aucune inscription" -- \
    env MIRI_REDUCTIONS="$work/tranches/aucune-inscription" "$t" reductions
grep -v '^réduit crates/jaspe-vt/tests/fuzz.rs ' "$root/outils/miri-ignores.txt" >"$work/tranches/sans-vt"
expect 1 'jaspe-vt/tests/fuzz.rs' "réductions : un fichier non inscrit" -- \
    env MIRI_REDUCTIONS="$work/tranches/sans-vt" "$t" reductions
# Plafonds propres : un essai insécable a son plafond, inscrit avec sa raison
# (outils/miri-plafonds.txt) ; `verifier` refuse une entrée sans raison, au-delà
# de 400 s, ou dont l'essai n'existe plus ; check.sh l'applique à cet essai
# seul.
mkdir -p "$work/plafonds"
printf 'p\t--lib\tt01\np\t--lib\tt02\n' >"$work/plafonds/liste"
printf '5 p --lib t01\n5 p --lib t02\n' >"$work/plafonds/durees"
verif() { MIRI_IGNORES=/dev/null MIRI_PLAFONDS="$1" "$t" verifier 2 "$work/plafonds/durees" "$work/plafonds/liste"; }
printf '# Plafond propre — un seul rendu entier, rien à couper\n300 p --lib t01\n' >"$work/plafonds/bon"
expect 0 'tranches Miri : 2 tests en 2 tranches' "plafonds : une entrée justifiée" -- verif "$work/plafonds/bon"
printf '300 p --lib t01\n' >"$work/plafonds/sans-raison"
expect 1 'plafond sans raison' "plafonds : sans raison" -- verif "$work/plafonds/sans-raison"
printf '# Plafond propre —\n300 p --lib t01\n' >"$work/plafonds/raison-vide"
expect 1 'plafond sans raison' "plafonds : raison vide" -- verif "$work/plafonds/raison-vide"
printf '# Plafond propre — trop haut\n401 p --lib t01\n' >"$work/plafonds/haut"
expect 1 'plafond au-dessus de 400' "plafonds : au-dessus de 400 s" -- verif "$work/plafonds/haut"
printf '# Plafond propre — disparu\n300 p --lib t99\n' >"$work/plafonds/disparu"
expect 1 "l'essai n'existe plus" "plafonds : essai disparu" -- verif "$work/plafonds/disparu"
printf '# Plafond propre — pas un nombre\nabc p --lib t01\n' >"$work/plafonds/nan"
expect 1 'plafond illisible' "plafonds : valeur illisible" -- verif "$work/plafonds/nan"
# Répartition : 60 tests, dont quelques longs ; chacun dans une seule tranche.
: >"$work/tranches/liste"
: >"$work/tranches/durees"
for i in $(seq 1 60); do
    printf 'p\t--lib\tt%02d\n' "$i" >>"$work/tranches/liste"
    printf '%d p --lib t%02d\n' "$(((i * 37) % 53 + 3))" "$i" >>"$work/tranches/durees"
done
: >"$work/tranches/aucun-ignore"
export MIRI_IGNORES="$work/tranches/aucun-ignore" MIRI_PLAFONDS=/dev/null
expect 0 'tranches Miri : 60 tests en 12 tranches' "tranches : partition exacte et équilibrée" -- \
    "$t" verifier 12 "$work/tranches/durees" "$work/tranches/liste"
# Un test plus lourd que la moyenne de tranche, seul : refusé d'équilibre.
sed 's/^[0-9]* p --lib t01$/999 p --lib t01/' "$work/tranches/durees" >"$work/tranches/lourd"
expect 0 'tranches Miri : 60 tests' "tranches : un test long reste seul" -- \
    "$t" verifier 12 "$work/tranches/lourd" "$work/tranches/liste"
# Moins de tests que de tranches : une tranche vide est refusée.
head -n 5 "$work/tranches/liste" >"$work/tranches/court"
expect 1 'la tranche .* est vide' "tranches : tranche vide" -- \
    "$t" verifier 12 "$work/tranches/durees" "$work/tranches/court"

# Un test listé deux fois : refusé, nommé.
{ cat "$work/tranches/liste"; sed -n 3p "$work/tranches/liste"; } >"$work/tranches/double"
expect 1 'essai listé deux fois' "tranches : un essai en double" -- \
    "$t" verifier 12 "$work/tranches/durees" "$work/tranches/double"
# Un test sans durée mesurée ni inscription aux ignorés : refusé, nommé ;
# inscrit aux ignorés, il passe.
{ cat "$work/tranches/liste"; printf 'p\t--lib\tneuf\n'; } >"$work/tranches/nouveau"
expect 1 '^p --lib neuf$' "tranches : un essai sans durée" -- \
    "$t" verifier 12 "$work/tranches/durees" "$work/tranches/nouveau"
printf 'p --lib neuf\n' >"$work/tranches/ignore-neuf"
MIRI_IGNORES="$work/tranches/ignore-neuf" expect 0 'tranches Miri : 61 tests' "tranches : un essai ignoré n'a pas besoin de durée" -- \
    "$t" verifier 12 "$work/tranches/durees" "$work/tranches/nouveau"
unset MIRI_IGNORES

echo "essais-porte : $tests essais verts"
