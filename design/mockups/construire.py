#!/usr/bin/env python3
"""Assemble les maquettes du système de design de Jaspe.

Lit `design/tokens.toml` (lecture seule), écrit dans `design/mockups/` :
`jaspe.css` (variables dérivées des jetons + styles écrits à la
main dans `src/base.css`) et une page autonome par gabarit `src/<page>.html`
(le jeu d'icônes, la barre de bascule et le petit script sont insérés).

Refuse (code de sortie 1) tout effet que le rendu sur processeur de Jaspe
n'offre pas : flou, dégradé, opacité, transformation, rayon, ombre floue,
animation, transition, filtre, couleur translucide, ressource distante.

Usage : python3 -I design/mockups/construire.py [--contrastes]
"""
import pathlib
import re
import sys
import tomllib

ICI = pathlib.Path(__file__).resolve().parent
JETONS = ICI.parent / "tokens.toml"
SRC = ICI / "src"
SORTIE = ICI


# --------------------------------------------------------------- contraste
def luminance(hexa):
    h = hexa.lstrip("#")
    c = [int(h[i:i + 2], 16) / 255 for i in (0, 2, 4)]
    c = [x / 12.92 if x <= 0.04045 else ((x + 0.055) / 1.055) ** 2.4 for x in c]
    return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]


def contraste(a, b):
    la, lb = luminance(a), luminance(b)
    return (max(la, lb) + 0.05) / (min(la, lb) + 0.05)


def palette(t, schema, theme):
    p = {}
    p.update(t["theme"][theme]["neutre"])
    p.update(t["theme"][theme]["etat"])
    p.update(t["schema"][schema][theme])
    return p


# Couples texte/fond (seuil 4,5) et éléments graphiques (seuil 3) employés
# par les maquettes. Chaque couple est vérifié dans les deux thèmes et les six
# schémas ; la construction échoue sous le seuil.
COUPLES = [
    ("texte", "surface", 4.5, "texte courant dans une fenêtre"),
    ("texte", "champ", 4.5, "saisie, listes, terminal"),
    ("texte", "eleve", 4.5, "menus, bulles, demandes"),
    ("texte", "systeme", 4.5, "barre de titre active, panneau"),
    ("texte", "survol", 4.5, "ligne survolée"),
    ("texte", "selection", 4.5, "ligne choisie"),
    ("texte_doux", "surface", 4.5, "texte secondaire"),
    ("texte_doux", "eleve", 4.5, "description dans le lanceur, raccourcis"),
    ("texte_doux", "systeme", 4.5, "titre de fenêtre inactive, date"),
    ("texte_doux", "champ", 4.5, "indice dans un champ, colonnes"),
    ("encre", "surface", 4.5, "lien, valeur choisie"),
    ("encre", "systeme", 4.5, "onglet actif, arête"),
    ("encre", "selection", 3.0, "barre de sélection sur fond choisi"),
    ("sur_accent", "accent", 4.5, "bouton principal"),
    ("sur_danger", "danger", 4.5, "bouton de confirmation destructive"),
    ("danger", "champ", 4.5, "message d'erreur sous un champ"),
    ("danger", "eleve", 4.5, "élément de menu destructif"),
    ("danger", "selection", 4.5, "élément de menu destructif courant"),
    ("texte_doux", "selection", 4.5, "raccourci de l'élément de menu courant"),
    ("encre", "eleve", 3.0, "liseré de l'élément de menu courant"),
    ("focus", "champ", 3.0, "anneau de focus sur un contrôle"),
    ("focus", "systeme", 3.0, "anneau de focus dans le panneau"),
    ("bordure_forte", "champ", 3.0, "contour de contrôle"),
    ("bordure_forte", "eleve", 3.0, "contour d'infobulle"),
    ("cadre_systeme", "eleve", 3.0, "cadre d'une surface système"),
    ("cadre_systeme", "bureau", 3.0, "cadre système sur le bureau"),
]
# Couples terminal (sur `fond` du terminal) : texte 4,5 ; curseur 3.
COUPLES_TERMINAL = ["texte", "rouge", "vert", "jaune", "bleu", "magenta", "cyan", "noir_vif"]


def verifier_contrastes(t, afficher=False):
    defauts = []
    lignes = []
    for a, b, seuil, usage in COUPLES:
        valeurs = {}
        for theme in t["meta"]["themes"]:
            mini = min(contraste(palette(t, s, theme)[a], palette(t, s, theme)[b])
                       for s in t["meta"]["schemas"])
            maxi = max(contraste(palette(t, s, theme)[a], palette(t, s, theme)[b])
                       for s in t["meta"]["schemas"])
            valeurs[theme] = (mini, maxi)
            if mini < seuil:
                defauts.append(f"{a}/{b} {theme} : {mini:.2f} < {seuil}")
        lignes.append((a, b, seuil, usage, valeurs))
    term = []
    for theme in t["meta"]["themes"]:
        fond = t["theme"][theme]["terminal"]["fond"]
        for nom in COUPLES_TERMINAL:
            r = contraste(t["theme"][theme]["terminal"][nom], fond)
            term.append((theme, nom, r))
            if r < 4.5:
                defauts.append(f"terminal {nom} {theme} : {r:.2f} < 4.5")
        # Curseur : l'encre du schéma (décision, docs/questions-ouvertes.md Q 3).
        for s in t["meta"]["schemas"]:
            r = contraste(t["schema"][s][theme]["encre"], fond)
            if r < 3:
                defauts.append(f"curseur encre {s} {theme} : {r:.2f} < 3")
    if afficher:
        for a, b, seuil, usage, v in lignes:
            print(f"{a:14} / {b:10} seuil {seuil}  sombre {v['sombre'][0]:5.2f}–{v['sombre'][1]:5.2f}"
                  f"  clair {v['clair'][0]:5.2f}–{v['clair'][1]:5.2f}  {usage}")
    return defauts, lignes, term


def table_contrastes_html(lignes, term):
    def fmt(mini, maxi):
        if abs(mini - maxi) < 0.005:
            return f"{mini:.2f}".replace(".", ",")
        return f"{mini:.2f} – {maxi:.2f}".replace(".", ",")
    out = ['<table class="tableau"><thead><tr><th>Texte ou trait</th><th>Fond</th>'
           '<th>Usage</th><th class="nb">Seuil</th><th class="nb">Sombre</th>'
           '<th class="nb">Clair</th></tr></thead><tbody>']
    for a, b, seuil, usage, v in lignes:
        out.append(
            f'<tr><td><code>{a}</code></td><td><code>{b}</code></td><td>{usage}</td>'
            f'<td class="nb">{str(seuil).replace(".", ",")}:1</td>'
            f'<td class="nb">{fmt(*v["sombre"])}</td><td class="nb">{fmt(*v["clair"])}</td></tr>')
    out.append("</tbody></table>")
    out.append('<p class="legende doux">Intervalle = pire et meilleur des six schémas. '
               'Terminal, sur son fond : ')
    out.append(", ".join(f"{n} {th} {r:.2f}".replace(".", ",") for th, n, r in term))
    out.append(".</p>")
    return "\n".join(out)


# ---------------------------------------------------------------- CSS
def nom_css(nom):
    return nom.replace("_", "-")


def css_jetons(t):
    out = ["/* ---- Variables dérivées de tokens.toml (ne pas éditer : construire.py) ---- */"]
    for theme in t["meta"]["themes"]:
        decl = []
        for k, v in {**t["theme"][theme]["neutre"], **t["theme"][theme]["etat"]}.items():
            decl.append(f"--{nom_css(k)}: {v};")
        for k, v in t["theme"][theme]["terminal"].items():
            decl.append(f"--t-{nom_css(k)}: {v};")
        out.append(f'[data-theme="{theme}"] {{ ' + " ".join(decl) + " }")
        for s in t["meta"]["schemas"]:
            d = " ".join(f"--{nom_css(k)}: {v};" for k, v in t["schema"][s][theme].items())
            sel = (f'[data-theme="{theme}"][data-schema="{s}"], '
                   f'[data-schema="{s}"] [data-theme="{theme}"], '
                   f'[data-theme="{theme}"] [data-schema="{s}"]')
            out.append(f"{sel} {{ {d} }}")
    g = []
    for k, v in t["espace"].items():
        g.append(f"--e-{k}: {v}px;")
    for k, v in t["pan"].items():
        g.append(f"--pan-{nom_css(k)}: {v}px;")
    for k, v in t["strate"].items():
        g.append(f"--strate-{nom_css(k)}: {v}px;")
    for k, v in t["hauteur"].items():
        g.append(f"--h-{nom_css(k)}: {v}px;")
    out.append(":root { " + " ".join(g) + " }")
    return "\n".join(out)


INTERDITS = [
    (r"blur\(", "flou"),
    (r"gradient\(", "dégradé"),
    (r"(?<![-\w])opacity\s*:", "opacité"),
    (r"transform\s*:", "transformation"),
    (r"border-radius", "rayon"),
    (r"(?<![-\w])filter\s*:", "filtre"),
    (r"backdrop", "flou d'arrière-plan"),
    (r"animation\s*:", "animation"),
    (r"transition\s*:", "transition"),
    (r"@keyframes", "animation"),
    (r"rgba\(|hsla\(|#[0-9a-fA-F]{8}\b", "couleur translucide"),
    (r"https?://", "ressource distante"),
    (r"box-shadow\s*:[^;]*\d+px\s+\d+px\s+[1-9]", "ombre floue"),
]


def verifier_effets(nom, texte):
    defauts = []
    # Les commentaires et les liens de documentation (balise <a>) ne comptent pas.
    sans_comm = re.sub(r"/\*.*?\*/", "", texte, flags=re.S)
    sans_comm = re.sub(r"<!--.*?-->", "", sans_comm, flags=re.S)
    sans_comm = re.sub(r'<a [^>]*href="https?://[^"]*"', "", sans_comm)
    sans_comm = re.sub(r'xmlns="http://www\.w3\.org/2000/svg"', "", sans_comm)
    for motif, nom_effet in INTERDITS:
        for m in re.finditer(motif, sans_comm):
            ligne = sans_comm[: m.start()].count("\n") + 1
            defauts.append(f"{nom}:{ligne} : {nom_effet} ({m.group(0)!r})")
    return defauts


def main():
    afficher = "--contrastes" in sys.argv
    t = tomllib.loads(JETONS.read_text(encoding="utf-8"))
    defauts, lignes, term = verifier_contrastes(t, afficher)

    base = (SRC / "base.css").read_text(encoding="utf-8")
    defauts += verifier_effets("base.css", base)
    css = ("/* jaspe.css — maquettes de Jaspe. Généré par construire.py. */\n"
           + css_jetons(t) + "\n\n" + base)
    (SORTIE / "jaspe.css").write_text(css, encoding="utf-8")

    script = (SRC / "_bascule.js").read_text(encoding="utf-8")
    speciaux = {
        "contrastes": table_contrastes_html(lignes, term),
        "script": "<script>\n" + script + "\n</script>",
    }

    def inclure(m):
        nom = m.group(1)
        if nom in speciaux:
            return speciaux[nom]
        for ext in (".html", ".svg"):
            f = SRC / f"_{nom}{ext}"
            if f.exists():
                return f.read_text(encoding="utf-8")
        raise SystemExit(f"DÉFAUT : inclusion inconnue {nom}")

    pages = sorted(p for p in SRC.glob("*.html") if not p.name.startswith("_"))
    for p in pages:
        texte = p.read_text(encoding="utf-8")
        for _ in range(3):  # inclusions imbriquées
            texte = re.sub(r"<!--@([\w-]+)-->", inclure, texte)
        defauts += verifier_effets(p.name, texte.replace(script, ""))
        (SORTIE / p.name).write_text(texte, encoding="utf-8")
        print(f"écrit design/mockups/{p.name} ({len(texte) // 1024} Kio)")
    if defauts:
        print("DÉFAUT :")
        for d in defauts:
            print("  " + d)
        sys.exit(1)
    print(f"{len(pages)} pages, {len(COUPLES)} couples de contraste vérifiés × 2 thèmes × 6 schémas.")


if __name__ == "__main__":
    main()
