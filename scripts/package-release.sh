#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

VERSION="$(grep -m1 '^version = ' Cargo.toml | sed -E 's/version = "(.*)"/\1/')"
OS="$(uname -s | tr '[:upper:]' '[:lower:]')"
ARCH="$(uname -m)"
PKG_NAME="kod-v${VERSION}-${OS}-${ARCH}"
DIST_DIR="${ROOT_DIR}/dist"
STAGE_DIR="${DIST_DIR}/${PKG_NAME}"

echo "Building release binary for ${PKG_NAME}..."
cargo build --release

rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR"

cp target/release/kod "$STAGE_DIR/kod"
chmod +x "$STAGE_DIR/kod"

if command -v strip >/dev/null 2>&1; then
  # Keep .dynsym intact so dlopen()-loaded N-API .node addons resolve napi_* symbols
  strip --strip-debug "$STAGE_DIR/kod"
fi

cp README.md "$STAGE_DIR/README.md"

TARBALL="${DIST_DIR}/${PKG_NAME}.tar.gz"
tar -C "$DIST_DIR" -czf "$TARBALL" "$PKG_NAME"
(
  cd "$DIST_DIR"
  sha256sum "${PKG_NAME}.tar.gz" > "${PKG_NAME}.tar.gz.sha256"
)

echo "Created release package:"
ls -lh "$STAGE_DIR/kod" "$TARBALL" "${TARBALL}.sha256"
cat "${TARBALL}.sha256"
