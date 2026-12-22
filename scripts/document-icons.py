#!/usr/bin/env python3
"""Draws the desktop app's document icons, one per file type it registers: a page with a folded
corner, the app's mark on it and the file extension below. Writes, for each type, into
crates/numera-app/icons/documents/:

  <ext>.icns   macOS (CFBundleTypeIconFile / UTTypeIconFile; made with iconutil)
  <ext>.ico    Windows (DefaultIcon of the file type, set by the NSIS hook)
  <ext>.png    Linux, 256 px (hicolor mimetypes icon of the shared-mime-info type)

The results are committed; run this again only to change them:

  python3 scripts/document-icons.py

Needs Pillow and, for .icns, macOS's iconutil.
"""

import os
import shutil
import subprocess
import sys
import tempfile

from PIL import Image, ImageDraw, ImageFont

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ICONS = os.path.join(ROOT, "crates", "numera-app", "icons")
OUT = os.path.join(ICONS, "documents")

# extension, label colour: Numera's own documents in the app's blue and violet, other tools'
# formats in neutral colours
TYPES = [
    ("nmd", (52, 92, 230)),
    ("nm", (52, 92, 230)),
    ("nsim", (98, 70, 222)),
    ("nblock", (98, 70, 222)),
    ("mo", (60, 120, 90)),
    ("fmu", (190, 110, 30)),
]

FONTS = [
    "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    "C:\\Windows\\Fonts\\arialbd.ttf",
]


def font(size):
    for f in FONTS:
        if os.path.exists(f):
            return ImageFont.truetype(f, size)
    sys.exit("no bold TrueType font found (see FONTS)")


def draw(ext, colour, mark):
    S = 1024
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    left, right, top, bottom, fold = 176, 848, 56, 968, 176
    page = [(left, top), (right - fold, top), (right, top + fold), (right, bottom), (left, bottom)]
    # a soft shadow, the page, its edge and the folded corner
    shadow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).polygon([(x + 6, y + 12) for x, y in page], fill=(0, 0, 0, 60))
    img = Image.alpha_composite(img, shadow)
    d = ImageDraw.Draw(img)
    d.polygon(page, fill=(255, 255, 255, 255), outline=(190, 196, 210, 255), width=10)
    d.polygon([(right - fold, top), (right - fold, top + fold), (right, top + fold)], fill=(222, 227, 238, 255), outline=(190, 196, 210, 255), width=10)
    # the app's mark
    m = mark.resize((440, 440), Image.LANCZOS)
    img.alpha_composite(m, ((S - 440) // 2 - 10, 250))
    # the extension on a coloured band
    band = (left + 50, 740, right - 50, 900)
    d.rounded_rectangle(band, radius=36, fill=colour + (255,))
    label = "." + ext.upper() if len(ext) <= 4 else ext.upper()
    size = 132 if len(label) <= 5 else 104
    f = font(size)
    w = d.textlength(label, font=f)
    asc, desc = f.getmetrics()
    d.text(((S - w) / 2, (band[1] + band[3]) / 2 - (asc + desc) / 2 + 6), label, font=f, fill=(255, 255, 255, 255))
    return img


def icns(img, path):
    tmp = tempfile.mkdtemp()
    try:
        iconset = os.path.join(tmp, "doc.iconset")
        os.mkdir(iconset)
        for size in (16, 32, 128, 256, 512):
            img.resize((size, size), Image.LANCZOS).save(os.path.join(iconset, f"icon_{size}x{size}.png"))
            img.resize((2 * size, 2 * size), Image.LANCZOS).save(os.path.join(iconset, f"icon_{size}x{size}@2x.png"))
        subprocess.run(["iconutil", "-c", "icns", iconset, "-o", path], check=True)
    finally:
        shutil.rmtree(tmp)


def main():
    os.makedirs(OUT, exist_ok=True)
    mark = Image.open(os.path.join(ICONS, "source.png")).convert("RGBA")
    for ext, colour in TYPES:
        img = draw(ext, colour, mark)
        img.resize((256, 256), Image.LANCZOS).save(os.path.join(OUT, f"{ext}.png"))
        img.save(os.path.join(OUT, f"{ext}.ico"), sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
        if shutil.which("iconutil"):
            icns(img, os.path.join(OUT, f"{ext}.icns"))
        else:
            print(f"{ext}: no iconutil, .icns not made", file=sys.stderr)
        print(f"{ext}: done")


if __name__ == "__main__":
    main()
