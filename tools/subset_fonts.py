#!/usr/bin/env python3
"""Subset bundled statics from ~/Projects/fonts into assets/fonts/.

GPUI's font-kit text system consumes TTF/OTF (not woff2), so we subset the
full static TTFs to Latin + common punctuation/symbols (~80 KB/file) and
rename families to plain names: "Inter" (24pt optical statics), "Geist",
"Google Sans" (base statics, Tauri's 400/500/600/700 + italics set),
"Comic Relief" (Regular/Bold only — no italics ship), and Edu VIC WA NT
Hand renamed to "Handwriting" (Tauri parity). Licence texts copied along.

Usage: python3 tools/subset_fonts.py [fonts_root=~/Projects/fonts] [out=assets/fonts]
Requires: fonttools (+ brotli not needed for TTF output).
"""
import sys, zipfile
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

FONTS_ROOT = Path(sys.argv[1]) if len(sys.argv) > 1 else Path.home() / "Projects/fonts"
OUT = Path(sys.argv[2]) if len(sys.argv) > 2 else Path("assets/fonts")
OUT.mkdir(parents=True, exist_ok=True)

UNICODES = set()
for lo, hi in [
    (0x0020, 0x007E), (0x00A0, 0x00FF), (0x0100, 0x024F), (0x0300, 0x036F),
    (0x2000, 0x206F), (0x2070, 0x209F), (0x20A0, 0x20BF), (0x2190, 0x21FF),
    (0x2200, 0x22FF),
]:
    UNICODES.update(range(lo, hi + 1))

# (source loader, family, [(source_name, weight_label, subfamily, ps_name)])
def rename_family(font: TTFont, family: str, subfamily: str, full: str, ps_name: str):
    name = font["name"]
    entries = [
        (1, family), (2, subfamily), (4, full), (6, ps_name),
        (16, family), (17, subfamily),
    ]
    for nid, value in entries:
        name.setName(value, nid, 3, 1, 0x409)
        name.setName(value, nid, 1, 0, 0)


def subset_one(data: bytes, family: str, style_label: str, subfamily: str, out_name: str):
    import io
    font = TTFont(io.BytesIO(data))
    ps_name = f"{family}-{style_label.replace(' ', '')}"
    rename_family(font, family, subfamily, f"{family} {style_label}", ps_name)
    options = subset.Options(
        layout_features=["kern", "liga", "tnum", "frac", "mark", "mkmk", "ccmp", "locl"],
        name_IDs=["*"],
        notdef_outline=True,
        recommended_glyphs=True,
    )
    ss = subset.Subsetter(options=options)
    ss.populate(unicodes=UNICODES)
    ss.subset(font)
    font.save(OUT / out_name)
    size = (OUT / out_name).stat().st_size
    print(f"{out_name}: {size // 1024} KiB")


def main():
    # Inter (24pt optical statics from Inter.zip), family renamed to "Inter".
    inter_styles = [
        ("Regular", "Regular"), ("Medium", "Medium"), ("SemiBold", "SemiBold"),
        ("Bold", "Bold"), ("Italic", "Italic"), ("BoldItalic", "Bold Italic"),
    ]
    with zipfile.ZipFile(FONTS_ROOT / "Inter.zip") as z:
        (OUT / "Inter-OFL.txt").write_bytes(z.read("OFL.txt"))
        for label, subfamily in inter_styles:
            src = f"static/Inter_24pt-{label}.ttf"
            subset_one(z.read(src), "Inter", label, subfamily, f"Inter-{label}.ttf")

    # Geist statics (extracted tree), family already "Geist".
    geist_styles = [
        ("Regular", "Regular"), ("Medium", "Medium"), ("SemiBold", "SemiBold"),
        ("Bold", "Bold"), ("Italic", "Italic"), ("BoldItalic", "Bold Italic"),
    ]
    (OUT / "Geist-OFL.txt").write_bytes((FONTS_ROOT / "Geist/OFL.txt").read_bytes())
    for label, subfamily in geist_styles:
        src = FONTS_ROOT / "Geist/static" / f"Geist-{label}.ttf"
        subset_one(src.read_bytes(), "Geist", label, subfamily, f"Geist-{label}.ttf")

    # Google Sans base statics (no optical-size variants), Tauri's set:
    # 400/500/600/700 + italic 400/700.
    gs_styles = [
        ("Regular", "Regular"), ("Medium", "Medium"), ("SemiBold", "SemiBold"),
        ("Bold", "Bold"), ("Italic", "Italic"), ("BoldItalic", "Bold Italic"),
    ]
    with zipfile.ZipFile(FONTS_ROOT / "Google_Sans.zip") as z:
        (OUT / "GoogleSans-OFL.txt").write_bytes(z.read("OFL.txt"))
        for label, subfamily in gs_styles:
            subset_one(z.read(f"static/GoogleSans-{label}.ttf"), "Google Sans", label, subfamily, f"GoogleSans-{label}.ttf")

    # Comic Relief statics (Regular/Bold only).
    with zipfile.ZipFile(FONTS_ROOT / "Comic_Relief.zip") as z:
        (OUT / "ComicRelief-OFL.txt").write_bytes(z.read("OFL.txt"))
        for label in ["Regular", "Bold"]:
            subset_one(z.read(f"ComicRelief-{label}.ttf"), "Comic Relief", label, label, f"ComicRelief-{label}.ttf")

    # Edu VIC WA NT Hand statics, renamed "Handwriting" (Tauri parity —
    # notes handwriting choice; app.css registers it the same way).
    with zipfile.ZipFile(FONTS_ROOT / "Edu_VIC_WA_NT_Hand.zip") as z:
        (OUT / "Handwriting-OFL.txt").write_bytes(z.read("OFL.txt"))
        for label in ["Regular", "Medium", "SemiBold", "Bold"]:
            subset_one(z.read(f"static/EduVICWANTHand-{label}.ttf"), "Handwriting", label, label, f"Handwriting-{label}.ttf")


if __name__ == "__main__":
    main()
