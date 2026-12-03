#!/usr/bin/env python3
"""Write the VoyOMSI logo SVGs: the app icons in assets/icons/app (and the launcher's
logo.svg, the website's assets/icon.svg), the bare mark and the wordmarks in assets/logos.
The mark is an orange italic V with three speed lines; the wordmark is the speed lines and
"VoyOMSI" in Inter Black, slanted, as paths (no font needed to draw them). Needs Python 3
with fontTools. Run scripts/make-icons.sh afterwards for the PNG, ICO and ICNS files."""
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

ROOT = Path(__file__).resolve().parent.parent
ORANGE = ("#ff9a3c", "#e8661a")  # top and bottom of the gradient, around the site's #f47f30
BG = ("#2d3138", "#14161a")

# The mark in a 1024 box, centred on (512, 512): the V and three speed lines that end a
# little before its left edge, shorter the lower they are.
V = "M376 242H516L586 602L746 242H886L636 782H506Z"
LINES = [(132, 392, 250), (206, 492, 200), (280, 592, 150)]  # x, y, length; 48 high


def lines_path(lines, h):
    r = h / 2
    return "".join(f"M{x + r} {y}H{x + n - r}A{r} {r} 0 0 1 {x + n - r} {y + h}H{x + r}A{r} {r} 0 0 1 {x + r} {y}Z" for x, y, n in lines)


MARK = V + lines_path(LINES, 48)


def gradient(y1, y2):
    return (f'<linearGradient id="or" x1="0" y1="{y1}" x2="0" y2="{y2}" gradientUnits="userSpaceOnUse">'
            f'<stop offset="0" stop-color="{ORANGE[0]}"/><stop offset="1" stop-color="{ORANGE[1]}"/></linearGradient>')


BGDEF = (f'<linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{BG[0]}"/>'
         f'<stop offset="1" stop-color="{BG[1]}"/></linearGradient>')


def icon(square, mark_scale):
    """`square`: (x, y, size, radius) of the dark rounded square; the mark scaled about the middle."""
    x, y, s, rx = square
    t = f"translate(512 512) scale({mark_scale}) translate(-512 -512)"
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">\n'
            f'<defs>{BGDEF}{gradient(242, 782)}</defs>\n'
            f'<rect x="{x}" y="{y}" width="{s}" height="{s}" rx="{rx}" fill="url(#bg)"/>\n'
            f'<path transform="{t}" d="{MARK}" fill="url(#or)"/>\n</svg>\n')


_font = None


def text_path(s, size, skew=0.2, tracking=-2.0):
    """Path data of `s` in Inter Black, baseline at 0, slanted by `skew`; and its width."""
    global _font
    if _font is None:
        f = TTFont(ROOT / "assets/fonts/InterVariable.ttf")
        axes = {a.axisTag: a.defaultValue for a in f["fvar"].axes}
        axes["wght"] = 900
        if "opsz" in axes:
            axes["opsz"] = 32
        _font = instantiateVariableFont(f, axes)
    upm = _font["head"].unitsPerEm
    k = size / upm
    gs, cmap, hmtx = _font.getGlyphSet(), _font.getBestCmap(), _font["hmtx"]
    pen = SVGPathPen(gs, ntos=lambda v: f"{v:.1f}".rstrip("0").rstrip("."))
    x = 0.0
    for ch in s:
        g = cmap[ord(ch)]
        gs[g].draw(TransformPen(pen, (k, 0, skew * k, -k, x, 0)))
        x += hmtx[g][0] * k + tracking
    return pen.getCommands(), x - tracking


def wordmark(letters, omsi):
    """Speed lines and "VoyOMSI": `letters` the colour of "Voy", `omsi` of "OMSI" and the lines
    (None: the orange gradient)."""
    size, base = 200, 182  # cap height ~145: the letters run from ~37 to 182, the y down to ~224
    voy, w1 = text_path("Voy", size)
    oms, w2 = text_path("OMSI", size)
    lh = 22
    lines = [(0, 56, 118), (34, 96, 100), (68, 136, 82)]  # end before the slanted V
    x0 = 196
    W = round(x0 + w1 + 6 + w2 + 44)  # the slant leans past the last advance
    H = 244
    o = omsi or "url(#or)"
    defs = "" if omsi else f"<defs>{gradient(37, 182)}</defs>\n"
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}">\n{defs}'
            f'<path transform="translate(10 0)" d="{lines_path(lines, lh)}" fill="{o}"/>\n'
            f'<path transform="translate({x0} {base})" d="{voy}" fill="{letters}"/>\n'
            f'<path transform="translate({x0 + w1 + 6:.1f} {base})" d="{oms}" fill="{o}"/>\n</svg>\n'), (W, H)


def main():
    app = ROOT / "assets/icons/app"
    std = icon((24, 24, 976, 200), 1.0)
    (app / "voyomsi.svg").write_text(std, newline="\n")
    (ROOT / "launcher/ui/logo.svg").write_text(std, newline="\n")
    (ROOT / "assets/icon.svg").write_text(std, newline="\n")  # the website's favicon
    (app / "voyomsi-macos.svg").write_text(icon((100, 100, 824, 185), 0.84), newline="\n")
    (app / "voyomsi-ios.svg").write_text(icon((0, 0, 1024, 0), 0.9), newline="\n")
    logos = ROOT / "assets/logos"
    (logos / "voyomsi-mark.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" width="784" height="560" viewBox="122 232 784 560">\n'
        f'<defs>{gradient(242, 782)}</defs>\n<path d="{MARK}" fill="url(#or)"/>\n</svg>\n', newline="\n")
    for name, letters, omsi in [("light", "#ffffff", None), ("dark", "#16181c", None),
                                ("mono-light", "#ffffff", "#ffffff"), ("mono-dark", "#16181c", "#16181c")]:
        svg, size = wordmark(letters, omsi)
        (logos / f"voyomsi-wordmark-{name}.svg").write_text(svg, newline="\n")
    print(f"logos written; wordmark {size[0]}x{size[1]}")


if __name__ == "__main__":
    main()
