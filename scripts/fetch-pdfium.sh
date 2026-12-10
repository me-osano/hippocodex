#!/usr/bin/env bash
# Downloads a prebuilt PDFium binary into third_party/pdfium/ so the
# `pdfium` feature of hippo-pdf-engine can render pages.
# Source: bblanchon/pdfium-binaries (Chromium PDFium releases).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="$ROOT/third_party/pdfium"
mkdir -p "$DEST"

case "$(uname -s)" in
  Linux*)  PLATFORM="linux" ;;
  Darwin*) PLATFORM="macos" ;;
  *) echo "Unsupported OS: $(uname -s) (Windows: download from bblanchon/pdfium-binaries releases)"; exit 1 ;;
esac
case "$(uname -m)" in
  x86_64|amd64) ARCH="x64" ;;
  aarch64|arm64) ARCH="arm64" ;;
  *) echo "Unsupported arch: $(uname -m)"; exit 1 ;;
esac

if [ -f "$DEST/libpdfium.so" ] || [ -f "$DEST/libpdfium.dylib" ]; then
  echo "PDFium already present in $DEST"
  exit 0
fi

# Latest release tag, then pick the matching asset.
TAG_JSON="$(mktemp)"
curl -fsSL https://api.github.com/repos/bblanchon/pdfium-binaries/releases/latest -o "$TAG_JSON"
TAG="$(grep -m1 '"tag_name"' "$TAG_JSON" | cut -d'"' -f4 || true)"
rm -f "$TAG_JSON"
if [ -z "$TAG" ]; then echo "Could not determine latest PDFium release"; exit 1; fi

ASSET="pdfium-${PLATFORM}-${ARCH}.tgz"
URL="https://github.com/bblanchon/pdfium-binaries/releases/download/${TAG}/${ASSET}"
echo "Downloading $URL"
TMP="$(mktemp -d)"
curl -fsSL "$URL" -o "$TMP/pdfium.tgz"
tar -xzf "$TMP/pdfium.tgz" -C "$TMP"
# Archives contain lib/ and include/ at the top level.
cp -R "$TMP/lib"/* "$DEST"/ 2>/dev/null || cp "$TMP"/libpdfium.* "$DEST"/ 2>/dev/null || true
cp -R "$TMP/include" "$DEST"/ 2>/dev/null || true
rm -rf "$TMP"

LIB="$(ls "$DEST"/libpdfium.* 2>/dev/null | head -1 || true)"
if [ -z "$LIB" ]; then echo "ERROR: libpdfium not found after download in $DEST"; ls -R "$DEST"; exit 1; fi
echo "Installed: $LIB"
echo "Build with: PDFIUM_LIB_PATH=$LIB cargo build"
