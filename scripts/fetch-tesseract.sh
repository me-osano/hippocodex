#!/usr/bin/env bash
# Downloads the English Tesseract language data (tessdata_fast, the
# small/fast data set) into third_party/tessdata/ for native OCR
# (`--features ocr`). The native engine itself is statically linked
# from hash-pinned prebuilt archives by tesseract-ocr-static's build
# script — nothing to fetch for the library, but its bindgen step
# needs libclang at build time (checked below).
#
# Runtime resolution: HIPPO_TESSDATA_DIR env → bundle resource dir
# (tauri.*.conf.json) → third_party/tessdata (dev trees).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="$ROOT/third_party/tessdata"
mkdir -p "$DEST"

ENG_SHA256="7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2"
URL="https://github.com/tesseract-ocr/tessdata_fast/raw/main/eng.traineddata"

if [ -f "$DEST/eng.traineddata" ]; then
  ACTUAL="$(sha256sum "$DEST/eng.traineddata" | cut -d' ' -f1)"
  if [ "$ACTUAL" = "$ENG_SHA256" ]; then
    echo "eng.traineddata already present in $DEST (sha256 verified)"
  else
    echo "Existing eng.traineddata has unexpected sha256 ($ACTUAL); re-downloading."
    rm -f "$DEST/eng.traineddata"
  fi
fi

if [ ! -f "$DEST/eng.traineddata" ]; then
  echo "Downloading $URL"
  TMP="$(mktemp)"
  curl -fsSL "$URL" -o "$TMP"
  ACTUAL="$(sha256sum "$TMP" | cut -d' ' -f1)"
  if [ "$ACTUAL" != "$ENG_SHA256" ]; then
    echo "ERROR: sha256 mismatch (got $ACTUAL, expected $ENG_SHA256)" >&2
    echo "Upstream may have updated tessdata_fast; update ENG_SHA256 in this script deliberately." >&2
    rm -f "$TMP"
    exit 1
  fi
  mv "$TMP" "$DEST/eng.traineddata"
  echo "Installed: $DEST/eng.traineddata"
fi

# libclang is needed at *build* time by bindgen (the static crate
# generates bindings against the prebuilt headers).
if ldconfig -p 2>/dev/null | grep -q "libclang\.so" \
   || ls /usr/lib/llvm*/lib/libclang.so* /usr/lib/libclang.so* /usr/local/lib/libclang.so* >/dev/null 2>&1; then
  echo "libclang found (bindgen OK)."
else
  echo "WARNING: libclang not found — building with --features ocr will fail in bindgen."
  echo "Install it (Debian/Ubuntu: apt install libclang-dev; Arch: pacman -S clang; macOS: brew install llvm)."
  echo "Or point LIBCLANG_PATH at a directory containing libclang.so."
fi

echo "Build with: cargo tauri dev --features ocr   (tessdata auto-detected in dev trees)"
echo "Override the data dir at runtime with HIPPO_TESSDATA_DIR=/path/to/tessdata"
