#!/usr/bin/env python3
"""Convertit une image PPM binaire (P6) ou PGM (P5) en PNG, sans dépendance.

Les tests de Jaspe écrivent leurs planches en P5/P6 dans
`target/raster-diff/` (sous `JASPE_BLESS=1`, voir
`jaspe_testkit::assert_digest`) ; ce script en fait les captures PNG
versées dans `design/captures/`.

Usage : python3 -I design/outils/ppm_vers_png.py <entrée.ppm> <sortie.png>
"""

import struct
import sys
import zlib


def lire_pnm(octets: bytes) -> tuple[int, int, int, bytes]:
    """(largeur, hauteur, canaux, pixels) d'un P5/P6 sans commentaire."""
    champs = octets.split(maxsplit=4)
    magie, largeur, hauteur, maxval, pixels = champs
    canaux = {b"P5": 1, b"P6": 3}.get(magie)
    if canaux is None or maxval != b"255":
        raise SystemExit("P5/P6 de valeur maximale 255 attendu")
    l, h = int(largeur), int(hauteur)
    if len(pixels) != l * h * canaux:
        raise SystemExit("taille des pixels incohérente")
    return l, h, canaux, pixels


def png(l: int, h: int, canaux: int, pixels: bytes) -> bytes:
    def bloc(nature: bytes, donnees: bytes) -> bytes:
        crc = zlib.crc32(nature + donnees) & 0xFFFFFFFF
        return struct.pack(">I", len(donnees)) + nature + donnees + struct.pack(">I", crc)

    ligne = l * canaux
    brut = b"".join(b"\x00" + pixels[y * ligne:(y + 1) * ligne] for y in range(h))
    entete = struct.pack(">IIBBBBB", l, h, 8, 0 if canaux == 1 else 2, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + bloc(b"IHDR", entete)
            + bloc(b"IDAT", zlib.compress(brut, 9)) + bloc(b"IEND", b""))


def main() -> int:
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    with open(sys.argv[1], "rb") as f:
        image = lire_pnm(f.read())
    with open(sys.argv[2], "wb") as f:
        f.write(png(*image))
    return 0


if __name__ == "__main__":
    sys.exit(main())
