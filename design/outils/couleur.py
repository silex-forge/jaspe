"""Outils de couleur : OKLCH <-> sRGB, gamut, contraste WCAG, daltonisme.

Aucune dépendance. Les conversions suivent Björn Ottosson (OKLab, 2020) ;
la simulation des déficiences de la vision des couleurs suit Machado,
Oliveira et Fernandes (2009), sévérité 1,0, appliquée en sRGB linéaire.
"""
import math


def _to_lin(c):
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def _to_srgb(c):
    return 12.92 * c if c <= 0.0031308 else 1.055 * c ** (1 / 2.4) - 0.055


def hex_to_rgb(h):
    h = h.lstrip("#")
    return tuple(int(h[i:i + 2], 16) / 255 for i in (0, 2, 4))


def rgb_to_hex(rgb):
    return "#" + "".join(f"{max(0, min(255, round(c * 255))):02X}" for c in rgb)


def lin_to_oklab(r, g, b):
    l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b
    m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b
    s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b
    l, m, s = (math.copysign(abs(x) ** (1 / 3), x) for x in (l, m, s))
    return (0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
            1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
            0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s)


def oklab_to_lin(L, a, b):
    l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3
    m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3
    s = (L - 0.0894841775 * a - 1.2914855480 * b) ** 3
    return (4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
            -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s)


def hex_to_oklch(h):
    L, a, b = lin_to_oklab(*(_to_lin(c) for c in hex_to_rgb(h)))
    return L, math.hypot(a, b), math.degrees(math.atan2(b, a)) % 360


def _in_gamut(lin, eps=1e-6):
    return all(-eps <= c <= 1 + eps for c in lin)


def oklch(L, C, h):
    """oklch(L, C, h) ramené dans le gamut sRGB en réduisant la chroma par
    dichotomie (charte 2.3), puis arrondi en hexadécimal."""
    def lin(c):
        hr = math.radians(h)
        return oklab_to_lin(L, c * math.cos(hr), c * math.sin(hr))
    if not _in_gamut(lin(C)):
        lo, hi = 0.0, C
        for _ in range(40):
            mid = (lo + hi) / 2
            if _in_gamut(lin(mid)):
                lo = mid
            else:
                hi = mid
        C = lo
    return rgb_to_hex(tuple(_to_srgb(max(0.0, min(1.0, c))) for c in lin(C)))


def luminance(h):
    r, g, b = (_to_lin(c) for c in hex_to_rgb(h))
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def contraste(a, b):
    la, lb = luminance(a), luminance(b)
    return (max(la, lb) + 0.05) / (min(la, lb) + 0.05)


def delta_e(a, b):
    """Écart OKLab (ΔE_ok, ×100 pour une lecture proche de ΔE76)."""
    pa = lin_to_oklab(*(_to_lin(c) for c in hex_to_rgb(a)))
    pb = lin_to_oklab(*(_to_lin(c) for c in hex_to_rgb(b)))
    return 100 * math.dist(pa, pb)


# Machado et al. 2009, sévérité 1,0 (matrices en sRGB linéaire).
CVD = {
    "protanopie": ((0.152286, 1.052583, -0.204868),
                   (0.114503, 0.786281, 0.099216),
                   (-0.003882, -0.048116, 1.051998)),
    "deuteranopie": ((0.367322, 0.860646, -0.227968),
                     (0.280085, 0.672501, 0.047413),
                     (-0.011820, 0.042940, 0.968881)),
    "tritanopie": ((1.255528, -0.076749, -0.178779),
                   (-0.078411, 0.930809, 0.147602),
                   (0.004733, 0.691367, 0.303900)),
}


def simuler(h, kind):
    if kind == "normale":
        return h.upper()
    lin = [_to_lin(c) for c in hex_to_rgb(h)]
    m = CVD[kind]
    out = [sum(m[i][j] * lin[j] for j in range(3)) for i in range(3)]
    return rgb_to_hex(tuple(_to_srgb(max(0.0, min(1.0, c))) for c in out))
