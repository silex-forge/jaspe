#!/usr/bin/env python3
"""Porte « aucun C » : Jaspe et tout ce dont il dépend sont en Rust seul.

Échoue (code 1) si, pour l'hôte ou pour la cible UEFI :
  - `cargo tree` ou `cargo metadata` échoue, ou ne rend aucun paquet (un
    contrôle qui n'a rien regardé n'est jamais vert) ;
  - l'arbre des dépendances (normales, de construction et de test) contient
    une crate `*-sys`, `cc`, `cmake`, `bindgen` ou `pkg-config` ;
  - un paquet déclare `links` (liaison à une bibliothèque native) ;
  - un script de construction (`build.rs`) lance un processus, appelle un
    compilateur C ou demande une liaison native ;
  - un paquet local contient une source C, C++ ou assembleur, ou un objet.

Usage : aucun_c.py [--manifest-path Cargo.toml] [--target TRIPLET]…
Sans `--target` : l'hôte et x86_64-unknown-uefi.
"""

import json
import os
import re
import subprocess
import sys

FORBIDDEN = {"cc", "cmake", "bindgen", "pkg-config"}
UEFI = "x86_64-unknown-uefi"
# Ce qu'un script de construction en Rust seul n'a pas à faire.
SCRIPT_PATTERNS = [
    (re.compile(r"\bCommand\s*::\s*new\b"), "lance un processus"),
    (re.compile(r"\b(cc|cmake|bindgen|pkg_config)\s*::"), "appelle un outil du C"),
    (re.compile(r"rustc-link-(lib|search)"), "demande une liaison native"),
    (re.compile(r"\brustc-link-arg"), "passe un argument à l'éditeur de liens"),
]
NATIVE_SUFFIXES = (
    ".c", ".h", ".cc", ".cpp", ".cxx", ".hpp", ".hh", ".s", ".S", ".asm",
    ".o", ".a", ".so", ".obj", ".lib", ".dll",
)
SKIP_DIRS = {"target", ".git", "__pycache__"}
MAX_SCRIPT_BYTES = 1 << 20
MAX_ENTRIES = 200_000


def run(cmd):
    """Sortie standard de `cmd`, ou None s'il échoue (erreur affichée)."""
    try:
        done = subprocess.run(cmd, capture_output=True, text=True, timeout=300, check=False)
    except (OSError, subprocess.TimeoutExpired) as e:
        print(f"aucun-c : {' '.join(cmd)} : {e}", file=sys.stderr)
        return None
    if done.returncode != 0:
        tail = "\n".join(done.stderr.splitlines()[-5:])
        print(f"aucun-c : {' '.join(cmd)} a échoué (code {done.returncode})\n{tail}", file=sys.stderr)
        return None
    return done.stdout


def tree(manifest, target, errors):
    """Paquets de l'arbre pour `target` (None : l'hôte)."""
    cmd = ["cargo", "tree", "--manifest-path", manifest, "--workspace",
           "-e", "all", "--prefix", "none", "--format", "{p}"]
    label = "hôte"
    if target:
        cmd += ["--target", target]
        label = target
    out = run(cmd)
    if out is None:
        errors.append(f"[{label}] cargo tree a échoué : rien n'a été contrôlé")
        return
    names = set()
    for line in out.splitlines():
        fields = line.split()
        if fields:
            names.add(fields[0])
    if not names:
        errors.append(f"[{label}] cargo tree ne rend aucun paquet : rien n'a été contrôlé")
        return
    for name in sorted(names):
        if name in FORBIDDEN or name.endswith("-sys"):
            errors.append(f"[{label}] crate interdite dans l'arbre : {name}")
    print(f"aucun-c : [{label}] {len(names)} paquets, aucune crate du C")


def scripts_and_sources(manifest, errors):
    """`links`, scripts de construction de tous les paquets, sources natives des paquets locaux."""
    out = run(["cargo", "metadata", "--manifest-path", manifest, "--format-version", "1"])
    if out is None:
        errors.append("cargo metadata a échoué : rien n'a été contrôlé")
        return
    try:
        packages = json.loads(out)["packages"]
    except (ValueError, KeyError, TypeError) as e:
        errors.append(f"cargo metadata illisible : {e}")
        return
    if not packages:
        errors.append("cargo metadata ne rend aucun paquet : rien n'a été contrôlé")
        return
    scripts = 0
    entries = 0
    for p in packages:
        name = p.get("name", "?")
        if p.get("links"):
            errors.append(f"{name} déclare links = \"{p['links']}\" (bibliothèque native)")
        for t in p.get("targets", []):
            if "custom-build" not in t.get("kind", []):
                continue
            scripts += 1
            path = t.get("src_path", "")
            if os.path.islink(path) or not os.path.isfile(path) or os.path.getsize(path) > MAX_SCRIPT_BYTES:
                errors.append(f"{name} : script de construction illisible ou trop gros : {path}")
                continue
            with open(path, encoding="utf-8", errors="replace") as f:
                for n, line in enumerate(f, 1):
                    for pattern, what in SCRIPT_PATTERNS:
                        if pattern.search(line):
                            errors.append(f"{name} : {path}:{n} {what} : {line.strip()[:120]}")
        if p.get("source") is not None:
            continue
        root = os.path.dirname(p.get("manifest_path", ""))
        for base, dirs, files in os.walk(root):
            dirs[:] = [d for d in dirs if d not in SKIP_DIRS]
            for f in files:
                entries += 1
                if entries > MAX_ENTRIES:
                    errors.append(f"plus de {MAX_ENTRIES} fichiers à regarder : contrôle abandonné")
                    return
                if f.endswith(NATIVE_SUFFIXES):
                    errors.append(f"{name} : source ou objet natif : {os.path.join(base, f)}")
    print(f"aucun-c : {len(packages)} paquets, {scripts} scripts de construction, {entries} fichiers locaux regardés")


def main(argv):
    manifest = "Cargo.toml"
    targets = []
    i = 0
    while i < len(argv):
        if argv[i] == "--manifest-path" and i + 1 < len(argv):
            manifest = argv[i + 1]
            i += 2
        elif argv[i] == "--target" and i + 1 < len(argv):
            targets.append(argv[i + 1])
            i += 2
        else:
            print(__doc__, file=sys.stderr)
            return 2
    errors = []
    for target in targets or [None, UEFI]:
        tree(manifest, target, errors)
    scripts_and_sources(manifest, errors)
    if errors:
        for e in errors:
            print(f"aucun-c : ÉCHEC : {e}", file=sys.stderr)
        return 1
    print("aucun-c : vert")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
