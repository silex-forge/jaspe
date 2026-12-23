#!/usr/bin/env python3
"""Dérive `design/tokens.toml` de ses sources (charte, 2.3).

Couleurs : `design/outils/sources.toml` (teintes, chromas, clartés des
neutres, états, terminal, schémas), dérivées par la règle 2.3 de la charte,
puis vérifiées sur les 32 couples de contraste de la construction (pour
chaque schéma et chaque thème), sur les couples interdits (qui doivent
rester justifiés) et sur le terminal. Géométrie, typographie,
mouvement et effets : `design/outils/dimensions.toml`, recopié tel quel.

Usage, depuis la racine du dépôt :
  python3 -I design/outils/construire.py              # écrit design/tokens.toml
                                                      # et les tableaux 2.1,
                                                      # 2.2 et 2.6
                                                      # de design/charte.md
  python3 -I design/outils/construire.py --verifier   # échoue si les jetons
                                                      # versés divergent des
                                                      # sources ou si un
                                                      # contraste manque
Aucune dépendance hors de la bibliothèque standard (Python ≥ 3.11).
"""
import itertools
import pathlib
import sys
import tomllib

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from couleur import contraste, delta_e, hex_to_oklch, oklch, simuler  # noqa: E402

ICI = pathlib.Path(__file__).resolve().parent
SOURCES = ICI / "sources.toml"
DIMENSIONS = ICI / "dimensions.toml"
JETONS = ICI.parent / "tokens.toml"

# En-tête du fichier engendré.
ENTETE = """\
# Jetons de conception de Silex — fichier versé, dérivé de outils/sources.toml
# (couleurs) et outils/dimensions.toml (géométrie). Ne pas éditer à la main :
# modifier ces sources, puis relancer la dérivation (aujourd'hui
# outils/construire.py, outil de documentation ; au premier jalon du bureau,
# l'outil de construction du projet, xtask).
# Couleurs : sRGB, hexadécimal #RRGGBB, toujours opaques.
#
# Chargement par la boîte à outils (interface de thème) :
#   palette(schéma, thème) = [theme.<thème>.neutre] + [theme.<thème>.etat]
#                          + [schema.<schéma>.<thème>]
# Les noms de champ des trois tables sont disjoints : on les fusionne en
# une seule table plate de couleurs, indexée par nom de jeton. Le terminal
# lit en plus [theme.<thème>.terminal]. Les tables sans thème ([espace],
# [trait], [pan], [strate], [hauteur], [icone], [police], [texte],
# [mouvement]) valent pour toutes les combinaisons. `cadre_systeme` est
# réservé au compositeur et au courtier d'autorisations : la boîte à outils
# ne l'expose jamais aux applications.
"""

NEUTRES = ["bureau", "surface", "champ", "eleve", "survol", "systeme", "bordure",
           "bordure_forte", "strate", "motif", "texte", "texte_doux", "texte_inactif",
           "cadre_systeme"]
CLES_SCHEMA = ["accent", "accent_survol", "sur_accent", "accent_bord", "encre", "focus",
               "selection", "icone_encre", "icone_1", "icone_2", "icone_3"]

# Couples des maquettes (copie de design/mockups/construire.py, COUPLES).
COUPLES = [
    ("texte", "surface", 4.5), ("texte", "champ", 4.5), ("texte", "eleve", 4.5),
    ("texte", "systeme", 4.5), ("texte", "survol", 4.5), ("texte", "selection", 4.5),
    ("texte_doux", "surface", 4.5), ("texte_doux", "eleve", 4.5),
    ("texte_doux", "systeme", 4.5), ("texte_doux", "champ", 4.5),
    ("encre", "surface", 4.5), ("encre", "systeme", 4.5), ("encre", "selection", 3.0),
    ("sur_accent", "accent", 4.5), ("sur_danger", "danger", 4.5),
    ("danger", "champ", 4.5), ("danger", "eleve", 4.5), ("danger", "selection", 4.5),
    ("texte_doux", "selection", 4.5), ("encre", "eleve", 3.0),
    ("focus", "champ", 3.0), ("focus", "systeme", 3.0),
    ("bordure_forte", "champ", 3.0), ("bordure_forte", "eleve", 3.0),
    ("cadre_systeme", "eleve", 3.0), ("cadre_systeme", "bureau", 3.0),
    # Couples que la charte affiche (2.6) sans que les maquettes les
    # emploient : vérifiés aussi, pour qu'un tableau ne puisse pas montrer
    # un contraste que la construction laisse tomber (relecture 3).
    ("texte", "bureau", 4.5), ("texte_doux", "survol", 4.5),
    ("bordure_forte", "surface", 3.0), ("bordure_forte", "systeme", 3.0),
    ("danger", "surface", 4.5), ("encre", "bureau", 3.0),
]
# Couples interdits : (devant, fond, seuil qu'ils ne tiennent pas, usage
# interdit, quoi faire). La charte les nomme (2.6) ; la construction échoue
# le jour où l'un d'eux tient son seuil partout, pour que l'interdit soit
# retiré plutôt que gardé sans raison (relecture 3, S2).
INTERDITS = [
    ("bordure_forte", "bureau", 3.0, "contour de contrôle posé à nu sur le bureau",
     "un contrôle ne vit pas sur `bureau` : il est porté par `surface`, `champ`, `eleve` "
     "ou `systeme`, où son contour tient 3:1 ; sur le bureau, seuls `texte`, `encre` et "
     "`cadre_systeme` sont permis"),
]
COUPLES_TERMINAL = ["texte", "rouge", "vert", "jaune", "bleu", "magenta", "cyan", "noir_vif"]


class Echec(Exception):
    pass


def ajuster(depart, pas, borne, fabrique, condition):
    """Déplace L par pas de 0,01 jusqu'à satisfaire la condition (2.3)."""
    L = depart
    while True:
        c = fabrique(L)
        if condition(c):
            return c
        L = round(L + pas, 4)
        if (pas > 0 and L > borne) or (pas < 0 and L < borne):
            raise Echec(f"borne atteinte depuis L {depart}")


def neutres(src, theme):
    n = src["neutre"][theme]
    out = {}
    for k in NEUTRES:
        v = n["clarte"][k]
        if isinstance(v, str):  # alias (ex. motif = surface) ou valeur fixe
            out[k] = out[v] if v in out else v
        else:
            out[k] = oklch(v, n["chroma"], n["teinte"])
    return out


def schema(sch, neu):
    C, h = sch["chroma_accent"], sch["teinte_accent"]
    C1, h1 = sch["chroma_1"], sch["teinte_1"]
    C2, h2 = sch["chroma_2"], sch["teinte_2"]
    C3, h3 = sch["chroma_3"], sch["teinte_3"]
    so, cl = neu["sombre"], neu["clair"]
    r = {"sombre": {}, "clair": {}}
    accent = oklch(0.80, C, h)
    sur = oklch(0.20, min(C, 0.04), h)
    for t in r:
        r[t]["accent"] = accent
        r[t]["sur_accent"] = sur
    r["sombre"]["accent_survol"] = oklch(0.86, 0.9 * C, h)
    r["clair"]["accent_survol"] = oklch(0.74, C, h)
    fonds_so = [so[k] for k in ("surface", "champ", "eleve", "systeme")]
    r["sombre"]["encre"] = ajuster(0.80, 0.01, 0.99, lambda L: oklch(L, C, h),
                                   lambda c: all(contraste(c, f) >= 4.5 for f in fonds_so))
    fonds_cl = [cl[k] for k in ("surface", "champ", "eleve", "systeme", "survol")]
    r["clair"]["encre"] = ajuster(0.50, -0.01, 0.05, lambda L: oklch(L, C, h),
                                  lambda c: all(contraste(c, f) >= 4.5 for f in fonds_cl)
                                  and contraste(c, cl["bureau"]) >= 3)
    for t, depart, pas, borne in (("sombre", 0.34, -0.01, 0.05), ("clair", 0.91, 0.01, 0.99)):
        p = neu[t]
        e = r[t]["encre"]
        r[t]["selection"] = ajuster(depart, pas, borne, lambda L: oklch(L, 0.35 * C, h),
                                    lambda c: contraste(p["texte"], c) >= 4.5
                                    and contraste(e, c) >= 3)
    for t in r:
        r[t]["accent_bord"] = accent if t == "sombre" else r[t]["encre"]
        r[t]["focus"] = r[t]["encre"]
    r["sombre"]["icone_encre"] = oklch(0.94, min(C1, 0.02), h1)
    r["clair"]["icone_encre"] = oklch(sch.get("clarte_icone_encre_clair", 0.28),
                                      min(C1, 0.03), h1)
    i2 = oklch(0.38, C2, h2)
    i1 = ajuster(0.74, 0.01, 0.99, lambda L: oklch(L, C1, h1),
                 lambda c: contraste(c, i2) >= 3 and contraste(c, so["surface"]) >= 3)
    i3 = oklch(0.92, C3, h3)
    for t in r:
        r[t]["icone_1"], r[t]["icone_2"], r[t]["icone_3"] = i1, i2, i3
    return {t: {k: r[t][k] for k in CLES_SCHEMA} for t in r}


def deriver(src):
    neu = {t: neutres(src, t) for t in ("sombre", "clair")}
    etat = {t: dict(src["etat"][t]) for t in neu}
    term = {}
    for t in neu:
        # Le fond et le texte du terminal suivent les neutres (champ, texte).
        term[t] = {"fond": neu[t]["champ"], "texte": neu[t]["texte"], **src["terminal"][t]}
    sch = {n: schema(src["schema"][n], neu) for n in src["meta"]["schemas"]}
    # Couleurs de données : [L, C, teinte] OKLCH -> hexadécimal, dans l'ordre du fichier.
    don = {t: {k: oklch(*v) for k, v in src["donnees"][t].items()} for t in neu}
    return neu, etat, term, sch, don


def verifier(src, neu, etat, term, sch, don):
    defauts, mesures = [], []
    for a, b, seuil in COUPLES:
        for t in neu:
            vals = []
            for n in sch:
                p = {**neu[t], **etat[t], **sch[n][t]}
                vals.append(contraste(p[a], p[b]))
            mesures.append((a, b, seuil, t, min(vals), max(vals)))
            if min(vals) < seuil:
                defauts.append(f"{a}/{b} {t} : {min(vals):.2f} < {seuil}")
    for a, b, seuil, usage, _ in INTERDITS:
        pire = min(contraste(p[a], p[b]) for t in neu for n in sch
                   for p in [{**neu[t], **etat[t], **sch[n][t]}])
        if pire >= seuil:
            defauts.append(f"interdit {a}/{b} ({usage}) : tient {pire:.2f} ≥ {seuil} partout, "
                           "le retirer des couples interdits")
    for t in neu:
        # Couleurs de données : 3:1 sur la surface et sur les cartes, distinctes
        # deux à deux, aussi sous protanopie et deutéranopie.
        for nom, hexa in don[t].items():
            for fond in ("surface", "champ"):
                r = contraste(hexa, neu[t][fond])
                if r < 3:
                    defauts.append(f"donnees {nom} {t} / {fond} : {r:.2f} < 3")
        for (na, a), (nb, b) in itertools.combinations(don[t].items(), 2):
            for vis, seuil in (("normale", 10), ("protanopie", 5), ("deuteranopie", 5)):
                d = delta_e(simuler(a, vis), simuler(b, vis))
                if d < seuil:
                    defauts.append(f"donnees {na}/{nb} {t} {vis} : ΔE {d:.1f} < {seuil}")
        for nom in COUPLES_TERMINAL:
            r = contraste(term[t][nom], term[t]["fond"])
            if r < 4.5:
                defauts.append(f"terminal {nom} {t} : {r:.2f} < 4.5")
        for n in sch:
            if contraste(sch[n][t]["encre"], term[t]["fond"]) < 3:
                defauts.append(f"curseur encre {n} {t} < 3")
            # 2.2 : l'encre d'un schéma reste loin du danger (ΔE OKLab ≥ 10).
            if delta_e(sch[n][t]["encre"], etat[t]["danger"]) < 10:
                defauts.append(f"encre {n} {t} à moins de ΔE 10 du danger")
    return defauts, mesures


def toml_tokens(src, neu, etat, term, sch, don):
    entete = ENTETE
    geo = DIMENSIONS.read_text(encoding="utf-8")
    m = src["meta"]
    o = [entete.rstrip("\n"), "", "[meta]", f'version = "{m["version"]}"',
         f'schema_par_defaut = "{m["schema_par_defaut"]}"',
         f'theme_par_defaut = "{m["theme_par_defaut"]}"',
         "schemas = [" + ", ".join(f'"{s}"' for s in m["schemas"]) + "]",
         'themes = ["sombre", "clair"]', ""]
    for t in ("sombre", "clair"):
        o.append(f"[theme.{t}.neutre]")
        o += [f'{k} = "{neu[t][k]}"' for k in NEUTRES]
        o += ["", f"[theme.{t}.etat]"]
        o += [f'{k} = "{v}"' for k, v in etat[t].items()]
        o += ["", f"[theme.{t}.terminal]"]
        o += [f'{k} = "{v}"' for k, v in term[t].items()]
        o += ["", f"[theme.{t}.donnees]"]
        o += [f'{k} = "{v}"' for k, v in don[t].items()]
        o.append("")
    for n in m["schemas"]:
        s = src["schema"][n]
        o += [f"[schema.{n}]", f'nom = "{s["nom"]}"', f'note = "{s["note"]}"',
              "# sources OKLCH (teinte en degrés, chroma)"]
        for k in ("teinte_accent", "chroma_accent", "teinte_1", "chroma_1",
                  "teinte_2", "chroma_2", "teinte_3", "chroma_3"):
            o.append(f"{k} = {s[k]}")
        for t in ("sombre", "clair"):
            o += ["", f"[schema.{n}.{t}]"]
            o += [f'{k} = "{sch[n][t][k]}"' for k in CLES_SCHEMA]
        o.append("")
    return "\n".join(o) + "\n" + geo


# Tableaux de la charte 2.6 (entre les marqueurs `contrastes:`), régénérés.
CHARTE = ICI.parent / "charte.md"
DEBUT, FIN = "<!-- contrastes:début -->\n", "<!-- contrastes:fin -->"
BASE = [
    ("texte", "bureau", "texte sur le bureau", "4.5:1"),
    ("texte", "surface", "texte courant", "4.5:1"),
    ("texte", "champ", "saisie, terminal", "4.5:1"),
    ("texte", "eleve", "menus, infobulles", "4.5:1"),
    ("texte", "survol", "ligne survolée", "4.5:1"),
    ("texte", "systeme", "barre de titre, panneau", "4.5:1"),
    ("texte_doux", "surface", "texte secondaire", "4.5:1"),
    ("texte_doux", "champ", "texte d'aide dans un champ", "4.5:1"),
    ("texte_doux", "systeme", "titre de fenêtre inactive", "4.5:1"),
    ("texte_doux", "survol", "texte secondaire survolé", "4.5:1"),
    ("bordure_forte", "surface", "contour de contrôle", "3:1"),
    ("bordure_forte", "champ", "contour de champ", "3:1"),
    ("bordure_forte", "systeme", "contour de puce", "3:1"),
    ("texte_inactif", "surface", "texte inactif (exempté WCAG)", "—"),
    ("danger", "surface", "texte d'erreur", "4.5:1"),
    ("danger", "champ", "erreur sous un champ", "4.5:1"),
    ("sur_danger", "danger", "bouton destructif", "4.5:1"),
]
PAR_SCHEMA = [("sur_accent", "accent"), ("encre", "surface"), ("encre", "systeme"),
              ("encre", "bureau"), ("texte", "selection"), ("encre", "selection")]
FONDS_ICONE = ("surface", "champ", "eleve", "systeme", "survol", "selection")
VISIONS = ("normale", "protanopie", "deuteranopie", "tritanopie")
TERMINAL = ["texte", "noir", "blanc", "noir_vif", "blanc_vif", "rouge", "rouge_vif", "vert",
            "vert_vif", "jaune", "jaune_vif", "bleu", "bleu_vif", "magenta", "magenta_vif",
            "cyan", "cyan_vif"]


def tableaux(src, neu, etat, term, sch, don):
    """Le bloc de la charte 2.6, de `DEBUT` (exclu) à `FIN` (exclu)."""
    pal = {n: {t: {**neu[t], **etat[t], **sch[n][t]} for t in neu} for n in sch}
    base = {t: {**neu[t], **etat[t]} for t in neu}
    nom = {n: src["schema"][n]["nom"] for n in sch}
    f = "{:.2f}".format
    o = ["#### Base neutre", "", "| Paire | Usage | Seuil | Sombre | Clair |",
         "|---|---|---|---|---|"]
    for a, b, usage, seuil in BASE:
        so, cl = (contraste(base[t][a], base[t][b]) for t in ("sombre", "clair"))
        o.append(f"| `{a}` / `{b}` | {usage} | {seuil} | {f(so)} | {f(cl)} |")
    o += ["", "#### Couples interdits", "",
          "Ces couples ne tiennent pas leur seuil dans au moins un thème : ils ne sont employés "
          "nulle part. La construction échoue si l'un d'eux se met à le tenir partout (l'interdit "
          "est alors retiré), et `forbidden_pairs_stay_forbidden_for_a_reason` (`jaspe-theme`) "
          "les revérifie sur les douze palettes.", "",
          "| Paire | Usage interdit | Seuil | Sombre | Clair | À la place |",
          "|---|---|---|---|---|---|"]
    for a, b, seuil, usage, place in INTERDITS:
        so, cl = (contraste(base[t][a], base[t][b]) for t in ("sombre", "clair"))
        o.append(f"| `{a}` / `{b}` | {usage} | {seuil:g}:1 | {f(so)} | {f(cl)} | {place} |")
    o += ["", "#### Schémas (sombre / clair)", "",
          "| Schéma | `sur_accent`/`accent` (4,5) | `encre`/`surface` (4,5) | "
          "`encre`/`systeme` (4,5) | `encre`/`bureau` (3) | `texte`/`selection` (4,5) | "
          "`encre`/`selection` (3) |",
          "|---|---|---|---|---|---|---|"]
    for n in sch:
        cells = [f"{f(contraste(pal[n]['sombre'][a], pal[n]['sombre'][b]))} / "
                 f"{f(contraste(pal[n]['clair'][a], pal[n]['clair'][b]))}" for a, b in PAR_SCHEMA]
        o.append(f"| {nom[n]} | " + " | ".join(cells) + " |")
    o += ["", "#### Icônes trichromes : contrastes (sombre / clair)", "",
          "Seuil 3:1 (WCAG 1.4.11, éléments graphiques). « min. fonds » = pire cas de "
          "`icone_encre` sur `surface`, `champ`, `eleve`, `systeme`, `survol`, `selection`.", "",
          "| Schéma | `icone_encre` / min. fonds | `icone_2` / `icone_1` | `icone_3` / `icone_2` "
          "| `icone_1` / `surface` (3 en sombre) |",
          "|---|---|---|---|---|"]
    for n in sch:
        def deux(fn):
            return f"{f(fn(pal[n]['sombre']))} / {f(fn(pal[n]['clair']))}"
        o.append(f"| {nom[n]} | "
                 + " | ".join([
                     deux(lambda p: min(contraste(p["icone_encre"], p[k]) for k in FONDS_ICONE)),
                     deux(lambda p: contraste(p["icone_2"], p["icone_1"])),
                     deux(lambda p: contraste(p["icone_3"], p["icone_2"])),
                     deux(lambda p: contraste(p["icone_1"], p["surface"]))]) + " |")
    o += ["", "#### Icônes trichromes : écart visible entre `icone_1` (corps) et `icone_3` "
          "(cœur)", "",
          "ΔE OK × 100 (distance dans l'espace OKLab), en vision normale et sous simulation "
          "de daltonisme complet (Machado 2009). Seuil retenu : 10 ; ΔL = écart de clarté, que "
          "le daltonisme ne change pas.", "",
          "| Schéma | Thème | ΔL | normale | protanopie | deutéranopie | tritanopie |",
          "|---|---|---|---|---|---|---|"]
    for n in sch:
        for t in ("sombre", "clair"):
            i1, i3 = pal[n][t]["icone_1"], pal[n][t]["icone_3"]
            dl = abs(hex_to_oklch(i1)[0] - hex_to_oklch(i3)[0]) * 100
            de = [delta_e(simuler(i1, v), simuler(i3, v)) for v in VISIONS]
            o.append(f"| {nom[n]} | {t} | {dl:.0f} | " + " | ".join(f"{d:.0f}" for d in de) + " |")
    o += ["", "#### Terminal (sur `champ`)", "", "| Couleur | Sombre | Clair |", "|---|---|---|"]
    for k in TERMINAL:
        so, cl = (contraste(term[t][k], term[t]["fond"]) for t in ("sombre", "clair"))
        o.append(f"| `{k}` | {f(so)} | {f(cl)} |")
    o += ["", "#### Couleurs de données (sur `surface` et `champ`)", "",
          "Seuil 3:1 (éléments graphiques). ΔE min. : le plus petit écart OKLab (×100) entre deux "
          "couleurs de la palette, en vision normale, sous protanopie et sous deutéranopie "
          "(seuils 10, 5, 5).", "",
          "| Couleur | `surface` sombre | `champ` sombre | `surface` clair | `champ` clair |",
          "|---|---|---|---|---|"]
    for k in don["sombre"]:
        cells = [f(contraste(don[t][k], neu[t][fond])) for t in ("sombre", "clair")
                 for fond in ("surface", "champ")]
        o.append(f"| `{k}` | " + " | ".join(cells) + " |")
    o += ["", "| Vision | ΔE min. sombre | ΔE min. clair |", "|---|---|---|"]
    for vis in ("normale", "protanopie", "deuteranopie", "tritanopie"):
        mins = [min(delta_e(simuler(a, vis), simuler(b, vis))
                    for a, b in itertools.combinations(don[t].values(), 2))
                for t in ("sombre", "clair")]
        o.append(f"| {vis} | {mins[0]:.1f} | {mins[1]:.1f} |")
    return "\n".join(o) + "\n"


def charte_avec(texte, bloc):
    i = texte.index(DEBUT) + len(DEBUT)
    return texte[:i] + bloc + texte[texte.index(FIN):]


ROLES_NEUTRES = {
    "bureau": "fond du bureau, derrière les fenêtres",
    "motif": "anneaux conchoïdaux du fond (statiques)",
    "surface": "fond des fenêtres, barres latérales, cartes",
    "champ": "intérieur des champs, listes, terminal",
    "eleve": "menus, infobulles, notifications, dialogues",
    "survol": "ligne ou bouton survolé",
    "systeme": "barres de titre, panneau, bandes système",
    "bordure": "séparateurs, contour des surfaces",
    "bordure_forte": "contour des contrôles (≥ 3:1)",
    "strate": "l'ombre unique",
    "texte": "texte courant",
    "texte_doux": "texte secondaire, légendes",
    "texte_inactif": "contrôle inactif (exempté WCAG, voir 2.6)",
    "cadre_systeme": "**réservé** : cadre des surfaces système",
}
ROLES_ETATS = {"danger": "erreur, action destructive, limite atteinte",
               "sur_danger": "texte sur `danger`"}
DERIVES = ["accent", "encre", "selection", "sur_accent", "icone_encre", "icone_1", "icone_2",
           "icone_3"]


def nombre(x):
    """Nombre à la française (virgule décimale)."""
    return f"{x:g}".replace(".", ",")


def blocs_jetons(src, neu, etat, sch):
    """Tableaux de valeurs de la charte (2.1 et 2.2), par marqueur."""
    o = {}
    t = ["| Jeton | Rôle | Sombre | Clair |", "|---|---|---|---|"]
    t += [f"| `{k}` | {r} | `{neu['sombre'][k]}` | `{neu['clair'][k]}` |"
          for k, r in ROLES_NEUTRES.items()]
    o["neutres"] = t
    t = ["| Jeton | Rôle | Sombre | Clair |", "|---|---|---|---|"]
    t += [f"| `{k}` | {r} | `{etat['sombre'][k]}` | `{etat['clair'][k]}` |"
          for k, r in ROLES_ETATS.items()]
    o["etats"] = t
    t = ["| Schéma (id) | Pierre | Accent h / C | Corps h / C | Traits h / C | Cœur h / C |",
         "|---|---|---|---|---|---|"]
    for n in sch:
        d = src["schema"][n]
        nom = f"**{d['nom']}** (`{n}`, par défaut)" if n == src["meta"]["schema_par_defaut"] \
            else f"{d['nom']} (`{n}`)"
        hc = [f"{nombre(d['teinte_' + k])} / {nombre(d['chroma_' + k])}"
              for k in ("accent", "1", "2", "3")]
        t.append(f"| {nom} | {d['note']} | " + " | ".join(hc) + " |")
    o["schemas"] = t
    t = ["| Schéma | Thème | `accent` | `encre` = `focus` | `selection` | `sur_accent` | "
         "`icone_encre` | `icone_1` | `icone_2` | `icone_3` |",
         "|---|---|---|---|---|---|---|---|---|---|"]
    for n in sch:
        for th in ("sombre", "clair"):
            t.append(f"| {src['schema'][n]['nom']} | {th} | "
                     + " | ".join(f"`{sch[n][th][k]}`" for k in DERIVES) + " |")
    o["derives"] = t
    return {k: "\n".join(v) + "\n" for k, v in o.items()}


def charte_jetons(texte, blocs):
    for k, bloc in blocs.items():
        d, f = f"<!-- jetons:{k}:début -->\n", f"<!-- jetons:{k}:fin -->"
        i = texte.index(d) + len(d)
        texte = texte[:i] + bloc + texte[texte.index(f):]
    return texte


def main():
    args = sys.argv[1:]
    if args not in ([], ["--verifier"]):
        print(__doc__)
        sys.exit(2)
    src = tomllib.loads(SOURCES.read_text(encoding="utf-8"))
    neu, etat, term, sch, don = deriver(src)
    defauts, _ = verifier(src, neu, etat, term, sch, don)
    texte = toml_tokens(src, neu, etat, term, sch, don)
    if defauts:
        print("DÉFAUT :\n  " + "\n  ".join(defauts))
        sys.exit(1)
    bilan = f"{len(COUPLES)} couples x 2 thèmes x {len(sch)} schémas tenus"
    charte = CHARTE.read_text(encoding="utf-8")
    charte_neuve = charte_jetons(charte_avec(charte, tableaux(src, neu, etat, term, sch, don)),
                                 blocs_jetons(src, neu, etat, sch))
    if args == ["--verifier"]:
        ecarts = [nom for nom, ok in (("design/tokens.toml", JETONS.read_text(encoding="utf-8")
                                       == texte),
                                      ("design/charte.md (2.1, 2.2, 2.6)", charte == charte_neuve))
                  if not ok]
        if ecarts:
            print(", ".join(ecarts) + " diverge de ses sources : "
                  "python3 -I design/outils/construire.py")
            sys.exit(1)
        print(f"jetons et charte (2.1, 2.2, 2.6) conformes aux sources ; {bilan}")
        return
    JETONS.write_text(texte, encoding="utf-8")
    CHARTE.write_text(charte_neuve, encoding="utf-8")
    print(f"écrit design/tokens.toml et les tableaux de design/charte.md (2.1, 2.2, 2.6) : {bilan}")


if __name__ == "__main__":
    main()
