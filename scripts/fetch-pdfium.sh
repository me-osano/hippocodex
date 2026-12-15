#!/usr/bin/env bash
# Downloads a pinned PDFium binary into third_party/pdfium/ so the
# `pdfium` feature of hippo-document can render pages.
# Source: bblanchon/pdfium-binaries (Chromium PDFium releases).
#
# The release is pinned by tag AND by SHA-256: both the downloaded
# archive and the extracted shared library must match the hashes
# below or the script fails. To upgrade PDFium, bump TAG and the
# four hashes deliberately (hashes are the release assets' published
# sha256 digests, verified against the downloaded archives).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="$ROOT/third_party/pdfium"
mkdir -p "$DEST"

TAG="chromium/8206"        # PDFium 161.0.8206.0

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

case "${PLATFORM}-${ARCH}" in
  linux-x64)
    ASSET="pdfium-linux-x64.tgz"
    ARCHIVE_SHA256="d9a0530e58ba813240eb699ad47c1c699e4dd6f967941b4a76ca1e9e61f38d89"
    LIB_NAME="libpdfium.so"
    LIB_SHA256="155894819b97509b65f52d3577e6bd765dd3126b40540243e8ae2c3c5555f08d"
    ;;
  linux-arm64)
    ASSET="pdfium-linux-arm64.tgz"
    ARCHIVE_SHA256="f45c3e58b3d1a478533ac19fd8a508e19c6bb847a98de6b320c0e51b14628971"
    LIB_NAME="libpdfium.so"
    LIB_SHA256="6399757af9b335e39d5b8ca366535b99313916af12ef86dc0a376ad5536916d8"
    ;;
  macos-x64)
    ASSET="pdfium-mac-x64.tgz"
    ARCHIVE_SHA256="db2e919b147fb3135ee7a8c4ee6266facf0639c29c15f4b057b13d57a0101122"
    LIB_NAME="libpdfium.dylib"
    LIB_SHA256="6c4bc7ab5d0fff37c861e1088c22ed61a74f2c4ac6d290ce78789c4a26bc24f5"
    ;;
  macos-arm64)
    ASSET="pdfium-mac-arm64.tgz"
    ARCHIVE_SHA256="ff8b91a67548f723170700a4b6ca68d4facf40c12996b503f33b7a8b440fbc45"
    LIB_NAME="libpdfium.dylib"
    LIB_SHA256="ab4c61ce931c799d9c53e88ab950c5f324f731a89abb6f65aa38493c56e54447"
    ;;
  *) echo "Unsupported combination: ${PLATFORM}-${ARCH}"; exit 1 ;;
esac

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

LIB="$DEST/$LIB_NAME"
if [ -f "$LIB" ]; then
  ACTUAL="$(sha256_of "$LIB")"
  if [ "$ACTUAL" = "$LIB_SHA256" ]; then
    echo "$LIB_NAME already present in $DEST (sha256 verified, $TAG)"
    exit 0
  fi
  echo "Existing $LIB_NAME has unexpected sha256 ($ACTUAL); re-downloading pinned $TAG."
  rm -f "$LIB"
fi

URL="https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8206/${ASSET}"
echo "Downloading $URL"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
curl -fsSL "$URL" -o "$TMP/pdfium.tgz"

ACTUAL_ARCHIVE="$(sha256_of "$TMP/pdfium.tgz")"
if [ "$ACTUAL_ARCHIVE" != "$ARCHIVE_SHA256" ]; then
  echo "ERROR: archive sha256 mismatch (got $ACTUAL_ARCHIVE, expected $ARCHIVE_SHA256)" >&2
  echo "Refusing to install. If upstream re-published the asset, update the pinned hashes deliberately." >&2
  exit 1
fi

# Reject absolute or parent-escaping entry names before extraction.
if tar -tzf "$TMP/pdfium.tgz" | grep -Eq '(^/|(^|/)\.\.(/|$))'; then
  echo "ERROR: archive contains absolute or parent-escaping paths; refusing to extract." >&2
  exit 1
fi
tar -xzf "$TMP/pdfium.tgz" -C "$TMP"
# Archives contain lib/ and include/ at the top level.
cp -R "$TMP/lib"/* "$DEST"/
cp -R "$TMP/include" "$DEST"/ 2>/dev/null || true
cp "$TMP/VERSION" "$DEST"/ 2>/dev/null || true

if [ ! -f "$LIB" ]; then echo "ERROR: $LIB_NAME not found after download in $DEST"; ls -R "$DEST"; exit 1; fi

ACTUAL_LIB="$(sha256_of "$LIB")"
if [ "$ACTUAL_LIB" != "$LIB_SHA256" ]; then
  echo "ERROR: installed $LIB_NAME sha256 mismatch (got $ACTUAL_LIB, expected $LIB_SHA256)" >&2
  exit 1
fi

echo "Installed: $LIB (sha256 verified, $TAG)"
echo "Build with: PDFIUM_LIB_PATH=$LIB cargo build"
