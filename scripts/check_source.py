#!/usr/bin/env python3
"""Source-hygiene gate (docs/TESTING.md), Kitab `check_source.py` pattern.

Checks, over crates/*/src/**/*.rs:
  1. Colour literals only in hippo-theme (gpui::rgb/rgba/hsla/white/black,
     Hsla{Rgba{ literals) — tokens live in hippo-theme, views read them.
  2. No source file over 1,500 lines (docs/ARCHITECTURE.md principle 5).
  3. No `unsafe` outside hippo-print (the documented OS-glue exception
     crate; the workspace also denies unsafe_code via lints).

Exit 1 with a file:line list on violations. Run: python3 scripts/check_source.py
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAX_LINES = 1500
COLOUR = re.compile(
    r"gpui::(?:rgb|rgba|hsla)\(|gpui::(?:white|black)\(\)|\b(?:Hsla|Rgba)\s*\{"
)
UNSAFE = re.compile(r"\bunsafe\s*(\{|fn\b|impl\b|trait\b)")

violations = []
for src in sorted((ROOT / "crates").glob("*/src/**/*.rs")):
    crate = src.relative_to(ROOT / "crates").parts[0]
    rel = src.relative_to(ROOT)
    lines = src.read_text(errors="replace").splitlines()
    # Lines whose first non-space chars are // are comments; a literal in a
    # comment is documentation, not paint code.
    for n, line in enumerate(lines, 1):
        if line.lstrip().startswith("//"):
            continue
        if crate != "hippo-theme" and COLOUR.search(line):
            violations.append(f"{rel}:{n}: colour literal outside hippo-theme: {line.strip()}")
        if crate != "hippo-print" and UNSAFE.search(line):
            violations.append(f"{rel}:{n}: unsafe outside hippo-print: {line.strip()}")
    if len(lines) > MAX_LINES:
        violations.append(f"{rel}: {len(lines)} lines exceeds the {MAX_LINES}-line budget")

if violations:
    print("source hygiene violations:")
    for v in violations:
        print(f"  {v}")
    sys.exit(1)
print("source hygiene ok (colours in hippo-theme, files <= 1500 lines, no stray unsafe)")
