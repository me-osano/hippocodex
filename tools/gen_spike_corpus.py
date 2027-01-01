#!/usr/bin/env python3
"""Generate the M0 spike corpus v0 (tests/fixtures/pdf/spike/).

Fresh fixtures (never copied from Kitab/AGPL). Deps: reportlab, pypdf, Pillow.
Usage: python3 tools/gen_spike_corpus.py [outdir]
"""
import io, sys, zlib
from pathlib import Path

OUT = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("tests/fixtures/pdf/spike")
OUT.mkdir(parents=True, exist_ok=True)

# --- 01 text + outline + needle (reportlab) ---
from reportlab.pdfgen import canvas
from reportlab.lib.pagesizes import LETTER

p = OUT / "01-text-outline.pdf"
c = canvas.Canvas(str(p), pagesize=LETTER)
c.setTitle("Spike text outline")
for i in range(3):
    c.setFont("Helvetica", 12)
    c.drawString(72, 720, f"Spike page {i + 1}")
    c.drawString(72, 690, "needle-spike-42 " * 4)
    key = f"p{i}"
    c.bookmarkPage(key)
    c.addOutlineEntry(f"Chapter {i + 1}", key, level=0)
    c.showPage()
c.save()

# --- 02 rotated: first page of 01 with /Rotate 90 (pypdf) ---
from pypdf import PdfReader, PdfWriter

r = PdfReader(str(OUT / "01-text-outline.pdf"))
w = PdfWriter()
w.add_page(r.pages[0])
w.pages[0].rotate(90)
with open(OUT / "02-rotated.pdf", "wb") as f:
    w.write(f)

# --- 04 encrypted copy of 01 (user password: spike) ---
w = PdfWriter()
for page in PdfReader(str(OUT / "01-text-outline.pdf")).pages:
    w.add_page(page)
try:
    w.encrypt(user_password="spike", owner_password="spike-owner", algorithm="AES-256-R6")
    algo = "AES-256-R6"
except Exception:
    w.encrypt(user_password="spike", owner_password="spike-owner", algorithm="AES-128")
    algo = "AES-128"
with open(OUT / "04-encrypted.pdf", "wb") as f:
    w.write(f)
print("encrypted algorithm:", algo)

# --- 03 scanned: image-only page, no text layer (Pillow + reportlab) ---
from PIL import Image, ImageDraw
from reportlab.lib.utils import ImageReader
img = Image.new("RGB", (1240, 1754), "white")
d = ImageDraw.Draw(img)
d.text((80, 80), "Scanned page (image only, no text layer)", fill="black")
d.rectangle([80, 140, 900, 300], outline="black", width=4)
buf = io.BytesIO(); img.save(buf, format="PNG")
c = canvas.Canvas(str(OUT / "03-scanned.pdf"), pagesize=LETTER)
c.drawImage(ImageReader(io.BytesIO(buf.getvalue())), 0, 0, width=LETTER[0], height=LETTER[1])
c.showPage(); c.save()

# --- 06 large-format: 40x30in map-like page (2880x2160pt) + normal page ---
c = canvas.Canvas(str(OUT / "06-large-format.pdf"), pagesize=(2880, 2160))
c.setFont("Helvetica", 48)
c.drawString(120, 2000, "Large format spike map")
c.setLineWidth(2)
for x in range(0, 2881, 180):
    c.line(x, 0, x, 2160)
for y in range(0, 2161, 180):
    c.line(0, y, 2880, y)
c.setFont("Helvetica", 28)
for i in range(12):
    c.drawString(140 + i * 220, 1800 - i * 120, f"grid-{i} needle-spike-42")
c.showPage()
c.setPageSize(LETTER)
c.setFont("Helvetica", 12)
c.drawString(72, 720, "normal page after large-format")
c.showPage(); c.save()

# --- 05 AcroForm: text field (pre-filled, /AP) + checkbox state-dict /AP ---
def stream(data: bytes, bbox: bytes) -> bytes:
    c = zlib.compress(data)
    return (b"<< /Type /XObject /Subtype /Form /BBox %s /Length %d /Filter /FlateDecode >>"
            b"\nstream\n%s\nendstream" % (bbox, len(c), c))

objs = []
objs.append(b"<< /Type /Catalog /Pages 2 0 R /AcroForm 6 0 R >>")                       # 1
objs.append(b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>")                               # 2
objs.append(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
            b"/Resources << /Font << /Helv 7 0 R >> >> /Annots [4 0 R 5 0 R] "
            b"/Contents 8 0 R >>")                                                       # 3
objs.append(b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V (preset-value) "
            b"/Rect [100 700 320 722] /F 4 /DA (/Helv 12 Tf 0 g) /AP << /N 9 0 R >> >>")  # 4 text widget
objs.append(b"<< /Type /Annot /Subtype /Widget /FT /Btn /T (agree) /V /Yes /AS /Yes "
            b"/Rect [100 660 120 680] /F 4 /AP << /N << /Yes 10 0 R /Off 11 0 R >> >> >>")# 5 checkbox (state dict)
objs.append(b"<< /Fields [4 0 R 5 0 R] /DA (/Helv 0 Tf 0 g) /NeedAppearances true >>")   # 6 AcroForm
objs.append(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>")  # 7
content = b"BT /Helv 14 Tf 72 750 Td (Spike form 05) Tj ET"
objs.append(b"<< /Length %d >>\nstream\n%s\nendstream" % (len(content), content))       # 8
objs.append(stream(b"0 0 220 22 re S BT /Helv 12 Tf 4 6 Td (preset-value) Tj ET", b"[0 0 220 22]"))  # 9 text AP
objs.append(stream(b"2 2 16 16 re f", b"[0 0 20 20]"))                                                   # 10 /Yes AP
objs.append(stream(b"2 2 16 16 re S", b"[0 0 20 20]"))                                                   # 11 /Off AP

pdf = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
offsets = []
for i, body in enumerate(objs, start=1):
    offsets.append(len(pdf))
    pdf += b"%d 0 obj\n%s\nendobj\n" % (i, body)
xref = len(pdf)
pdf += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1)
for off in offsets:
    pdf += b"%010d 00000 n \n" % off
pdf += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objs) + 1, xref)
(OUT / "05-form.pdf").write_bytes(bytes(pdf))

# --- 07 many-pages: 800 pages (virtualisation / extract-all timing) ---
c = canvas.Canvas(str(OUT / "07-many-pages.pdf"), pagesize=LETTER)
for i in range(800):
    c.setFont("Helvetica", 11)
    c.drawString(72, 720, f"Page {i + 1} of 800 needle-spike-42")
    c.showPage()
c.save()

# --- 08 RTL: Arabic text page (Noto Naskh) + ascii needle line ---
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont
pdfmetrics.registerFont(TTFont("Naskh", "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf"))
c = canvas.Canvas(str(OUT / "08-rtl-arabic.pdf"), pagesize=LETTER)
c.setFont("Naskh", 20)
c.drawString(72, 700, "مرحبا بالعالم")
c.setFont("Helvetica", 12)
c.drawString(72, 660, "needle-spike-42 rtl-fixture")
c.showPage(); c.save()

# --- 09 malformed: truncated 01 + garbage bytes ---
data = (OUT / "01-text-outline.pdf").read_bytes()
(OUT / "09-malformed-truncated.pdf").write_bytes(data[: int(len(data) * 0.4)])
(OUT / "09-garbage.pdf").write_bytes(b"this is not a pdf at all\n" * 20)

# --- 10 encryption variants of 01 (password: spike) ---
for name, algo in [("10-encrypted-aes256.pdf", "AES-256-R5"), ("10-encrypted-rc4.pdf", "RC4-128")]:
    w = PdfWriter()
    for page in PdfReader(str(OUT / "01-text-outline.pdf")).pages:
        w.add_page(page)
    w.encrypt(user_password="spike", owner_password="spike-owner", algorithm=algo)
    with open(OUT / name, "wb") as f:
        w.write(f)

# --- 11 NeedAppearances-only form: text widget, /V set, NO /AP stream ---
objs2 = []
objs2.append(b"<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>")
objs2.append(b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
objs2.append(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
             b"/Resources << /Font << /Helv 6 0 R >> >> /Annots [4 0 R] /Contents 7 0 R >>")
objs2.append(b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V (preset-value) "
             b"/Rect [100 700 320 722] /F 4 /DA (/Helv 12 Tf 0 g) >>")  # <-- no /AP
objs2.append(b"<< /Fields [4 0 R] /NeedAppearances true >>")
objs2.append(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>")
content2 = b"BT /Helv 14 Tf 72 750 Td (Spike form 11 NeedAppearances) Tj ET"
objs2.append(b"<< /Length %d >>\nstream\n%s\nendstream" % (len(content2), content2))
pdf = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
offsets = []
for i, body in enumerate(objs2, start=1):
    offsets.append(len(pdf))
    pdf += b"%d 0 obj\n%s\nendobj\n" % (i, body)
xref = len(pdf)
pdf += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs2) + 1)
for off in offsets:
    pdf += b"%010d 00000 n \n" % off
pdf += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objs2) + 1, xref)
(OUT / "11-form-needappearances.pdf").write_bytes(bytes(pdf))

# --- 12 CMYK colour: filled rects + text in DeviceCMYK (Hayro colour-path probe) ---
c = canvas.Canvas(str(OUT / "12-cmyk.pdf"), pagesize=LETTER)
c.setTitle("Spike CMYK")
for (cm, yy, label) in [
    ((1, 0.5, 0, 0.2), 620, "CMYK rich blue needle-spike-42"),
    ((0, 1, 0.9, 0.1), 520, "CMYK magenta-red"),
    ((0.2, 0.3, 1, 0), 420, "CMYK yellow"),
    ((0, 0, 0, 1), 320, "CMYK black text"),
]:
    c.setFillColorCMYK(*cm)
    c.rect(72, yy, 468, 60, stroke=0, fill=1)
    c.setFont("Helvetica", 14)
    c.drawString(84, yy + 24, label)
c.showPage()
c.save()

# --- 15 text-dense: 6 pages x 48 lines (glyph-cache / scroll stress) ---
c = canvas.Canvas(str(OUT / "15-text-dense.pdf"), pagesize=LETTER)
c.setTitle("Spike text dense")
words = "alpha bravo charlie delta echo foxtrot golf hotel needle-spike-42".split()
for page in range(6):
    c.setFont("Helvetica", 8)
    for line in range(48):
        text = " ".join(words[(line + i) % len(words)] for i in range(11))
        c.drawString(48, 740 - line * 15, f"p{page + 1}l{line:02d} {text}")
    c.showPage()
c.save()

print("wrote:", sorted(p.name for p in OUT.glob("*.pdf")))
