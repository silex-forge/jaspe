#!/usr/bin/env python3
"""Empreintes de référence des polices variables de la charte, calculées
indépendamment de jaspe-text par fontTools (constat I6 de la relecture n° 1).

Pour chaque police et chaque graisse (400, l'instance par défaut, qui
contrôle l'émulation elle-même ; 600, la graisse de la charte), une instance
statique est construite par `fontTools.varLib.instancer`, enregistrée puis
relue (coordonnées entières, comme dans le fichier), puis :

- empreinte des contours et avances : FNV-1a 64 sur, pour chaque glyphe,
  l'avance (« A ») puis le contour émis comme `glyf::contour` de jaspe-text
  (« M », « L », « Q », « Z ») ; c'est `fingerprint` de
  `crates/jaspe-text/tests/variation.rs` ;
- empreinte du crénage : FNV-1a 64 sur (gauche, droite, crénage) de toutes
  les paires de glyphes des caractères ASCII imprimables, le crénage étant
  lu comme `Kerning::get` (recherches de la fonction `kern` triées sans
  doublon, première sous-table de paires qui s'applique, somme) ; c'est
  `kerning_fingerprint` de `crates/jaspe-text/tests/variation.rs`.

Usage (fontTools 4.69.1 dans un environnement virtuel) :

    python3 design/outils/references_fonttools.py assets/fonts/*.ttf

Affiche les constantes Rust à recopier dans `tests/variation.rs`.
"""

import io
import sys

from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

FNV_OFFSET = 0xCBF29CE484222325
FNV_PRIME = 0x100000001B3
MASK = (1 << 64) - 1


class Fnv:
    def __init__(self):
        self.h = FNV_OFFSET

    def bytes(self, data):
        for b in data:
            self.h = ((self.h ^ b) * FNV_PRIME) & MASK

    def tok(self, t, values):
        self.bytes(t.encode())
        for v in values:
            self.bytes(int(v).to_bytes(4, "little", signed=True))


def contour(points, fnv):
    """Comme `glyf::contour` : points (x, y, sur la courbe)."""
    if not points:
        return

    def mid(p, q):
        return ((p[0] + q[0]) // 2, (p[1] + q[1]) // 2)

    first, last = points[0], points[-1]
    if first[2]:
        start, rest = first[:2], points[1:]
    elif last[2]:
        start, rest = last[:2], points[:-1]
    else:
        start, rest = mid(last, first), points
    fnv.tok("M", start)
    cur, ctrl = start, None
    for q in rest:
        pt = q[:2]
        if q[2] and ctrl is not None:
            fnv.tok("Q", [*ctrl, *pt])
            ctrl, cur = None, pt
        elif q[2]:
            fnv.tok("L", pt)
            cur = pt
        elif ctrl is not None:
            m = mid(ctrl, pt)
            fnv.tok("Q", [*ctrl, *m])
            ctrl, cur = pt, m
        else:
            ctrl = pt
    if ctrl is not None:
        fnv.tok("Q", [*ctrl, *start])
    elif cur != start:
        fnv.tok("L", start)
    fnv.tok("Z", [])


def outline_fingerprint(font):
    glyf, hmtx = font["glyf"], font["hmtx"]
    fnv = Fnv()
    for name in font.getGlyphOrder():
        fnv.tok("A", [hmtx[name][0]])
        g = glyf[name]
        if g.numberOfContours == 0:
            continue
        coords, ends, flags = g.getCoordinates(glyf)
        start = 0
        for end in ends:
            pts = [
                (int(coords[i][0]), int(coords[i][1]), bool(flags[i] & 1))
                for i in range(start, end + 1)
            ]
            contour(pts, fnv)
            start = end + 1
    return fnv.h


def kern_lookups(font):
    gpos = font["GPOS"].table
    indices = set()
    for rec in gpos.FeatureList.FeatureRecord:
        if rec.FeatureTag == "kern":
            indices.update(rec.Feature.LookupListIndex)
    out = []
    for i in sorted(indices):
        lookup = gpos.LookupList.Lookup[i]
        subs = []
        for st in lookup.SubTable:
            if lookup.LookupType == 9:
                if st.ExtensionLookupType != 2:
                    continue
                st = st.ExtSubTable
            elif lookup.LookupType != 2:
                continue
            subs.append(st)
        out.append(subs)
    return out


def x_adv(value):
    return getattr(value, "XAdvance", 0) or 0 if value is not None else 0


def pair_pos(st, left, right):
    if left not in st.Coverage.glyphs:
        return None
    idx = st.Coverage.glyphs.index(left)
    if st.Format == 1:
        if idx >= len(st.PairSet):
            return None
        for rec in st.PairSet[idx].PairValueRecord:
            if rec.SecondGlyph == right:
                return x_adv(rec.Value1)
        return None
    c1 = st.ClassDef1.classDefs.get(left, 0)
    c2 = st.ClassDef2.classDefs.get(right, 0)
    if c1 >= st.Class1Count or c2 >= st.Class2Count:
        return None
    return x_adv(st.Class1Record[c1].Class2Record[c2].Value1)


def kerning_fingerprint(font):
    cmap = font.getBestCmap()
    order = {n: i for i, n in enumerate(font.getGlyphOrder())}
    glyphs = sorted({cmap[c] for c in range(0x20, 0x7F) if c in cmap}, key=order.get)
    lookups = kern_lookups(font) if "GPOS" in font else []
    fnv = Fnv()
    for left in glyphs:
        for right in glyphs:
            total = 0
            for subs in lookups:
                for st in subs:
                    v = pair_pos(st, left, right)
                    if v is not None:
                        total += v
                        break
            fnv.tok("K", [order[left], order[right], total])
    return fnv.h


def static(path, weight):
    font = TTFont(path)
    inst = instancer.instantiateVariableFont(font, {"wght": weight})
    buf = io.BytesIO()
    inst.save(buf)
    buf.seek(0)
    return TTFont(buf)


def main():
    for path in sys.argv[1:]:
        stem = path.rsplit("/", 1)[-1].split("[")[0]
        for weight in (400, 600):
            f = static(path, weight)
            print(f"// {stem} {weight}")
            print(f"contours : 0x{outline_fingerprint(f):016x}")
            print(f"crénage  : 0x{kerning_fingerprint(f):016x}")


if __name__ == "__main__":
    main()
