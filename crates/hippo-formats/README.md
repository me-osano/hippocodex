# hippo-formats

> Placeholder — crate lands in M2/M3.

Guarded ZIP/XML text-extraction parsers ported in *spirit* from Hippocodex v1
`zipguard` (MIT/Apache, may reuse code): central-directory preflight, part
allowlist, size/node caps, ≤8 MiB parts, path-traversal rejection.

Scope: docx/xlsx/pptx/epub → plain text + structure for search/preview;
CSV/TSV tables. Native drawn-slide PPTX rendering and LibreOffice-style
conversions are explicitly out of scope (FEATURES.md).
Fuzz targets: zipguard + each parser entry point.
