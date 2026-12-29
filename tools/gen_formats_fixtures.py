#!/usr/bin/env python3
"""Generate minimal EPUB/DOCX/XLSX fixtures for hippo-formats tests.
Stdlib zipfile only. Usage: python3 tools/gen_formats_fixtures.py [outdir]"""
import sys, zipfile
from pathlib import Path

OUT = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("tests/fixtures/formats")
OUT.mkdir(parents=True, exist_ok=True)

# --- EPUB ---
with zipfile.ZipFile(OUT / "sample.epub", "w") as z:
    z.writestr(zipfile.ZipInfo("mimetype"), "application/epub+zip", compress_type=zipfile.ZIP_STORED)
    z.writestr("META-INF/container.xml", """<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>""")
    z.writestr("OEBPS/content.opf", """<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <manifest>
    <item id="c1" href="chap1.xhtml" media-type="application/xhtml+xml"/>
    <item id="c2" href="sub/chap2.xhtml" media-type="application/xhtml+xml"/>
    <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
  </manifest>
  <spine><itemref idref="c1"/><itemref idref="c2"/></spine>
</package>""")
    z.writestr("OEBPS/chap1.xhtml", """<html xmlns="http://www.w3.org/1999/xhtml"><body><h1>Chapter One</h1><p>Hello &amp; welcome needle-42.</p></body></html>""")
    z.writestr("OEBPS/sub/chap2.xhtml", """<html xmlns="http://www.w3.org/1999/xhtml"><body><h2>Second</h2><p>More text here.</p></body></html>""")

# --- DOCX ---
with zipfile.ZipFile(OUT / "sample.docx", "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("[Content_Types].xml", "<Types/>")
    z.writestr("word/document.xml", """<?xml version="1.0"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:r><w:t>Hello </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>bold</w:t></w:r><w:r><w:t> world.</w:t></w:r></w:p>
<w:p><w:r><w:t>Second paragraph needle-42.</w:t></w:r></w:p>
</w:body></w:document>""")

# --- XLSX ---
with zipfile.ZipFile(OUT / "sample.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("[Content_Types].xml", "<Types/>")
    z.writestr("xl/sharedStrings.xml", """<?xml version="1.0"?>
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>alpha</t></si><si><t>beta needle</t></si></sst>""")
    z.writestr("xl/workbook.xml", """<?xml version="1.0"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>""")
    z.writestr("xl/_rels/workbook.xml.rels", """<?xml version="1.0"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>""")
    z.writestr("xl/worksheets/sheet1.xml", """<?xml version="1.0"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
<row r="1"><c t="s"><v>0</v></c><c t="s"><v>1</v></c></row>
<row r="2"><c><v>42</v></c><c t="inlineStr"><is><t>inline</t></is></c></row>
</sheetData></worksheet>""")

print("wrote fixtures to", OUT)
