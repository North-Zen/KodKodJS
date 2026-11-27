#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

TARGET="linux"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --target)
      if [[ $# -lt 2 ]]; then
        echo "Error: --target requires an argument (linux|windows|all)" >&2
        exit 1
      fi
      TARGET="$2"
      shift 2
      ;;
    --target=*)
      TARGET="${1#*=}"
      shift
      ;;
    --all)
      TARGET="all"
      shift
      ;;
    -h|--help)
      echo "Usage: $0 [--target linux|windows|all] [--all]"
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      echo "Usage: $0 [--target linux|windows|all] [--all]" >&2
      exit 1
      ;;
  esac
done

case "$TARGET" in
  linux|windows|all) ;;
  *)
    echo "Invalid target: $TARGET (expected linux, windows, or all)" >&2
    exit 1
    ;;
esac

VERSION="$(grep -m1 '^version = ' Cargo.toml | sed -E 's/version = "(.*)"/\1/')"
DIST_DIR="${ROOT_DIR}/dist"
mkdir -p "$DIST_DIR"

package_linux() {
  local os arch pkg_name stage_dir tarball
  os="$(uname -s | tr '[:upper:]' '[:lower:]')"
  arch="$(uname -m)"
  pkg_name="kod-v${VERSION}-${os}-${arch}"
  stage_dir="${DIST_DIR}/${pkg_name}"

  echo "Building Linux release binary for ${pkg_name}..."
  cargo build --release

  rm -rf "$stage_dir"
  mkdir -p "$stage_dir"

  cp target/release/kod "$stage_dir/kod"
  chmod +x "$stage_dir/kod"

  if command -v strip >/dev/null 2>&1; then
    # Keep .dynsym intact so dlopen()-loaded N-API .node addons resolve napi_* symbols
    strip --strip-debug "$stage_dir/kod"
  fi

  cp README.md "$stage_dir/README.md"

  tarball="${DIST_DIR}/${pkg_name}.tar.gz"
  tar -C "$DIST_DIR" -czf "$tarball" "$pkg_name"
  (
    cd "$DIST_DIR"
    sha256sum "${pkg_name}.tar.gz" > "${pkg_name}.tar.gz.sha256"
  )

  echo "Created Linux release package:"
  ls -lh "$stage_dir/kod" "$tarball" "${tarball}.sha256"
  cat "${tarball}.sha256"
}

package_windows() {
  local pkg_name stage_dir zipfile xwin_dir
  pkg_name="kod-v${VERSION}-windows-x86_64"
  stage_dir="${DIST_DIR}/${pkg_name}"
  xwin_dir="${XWIN_DIR:-$HOME/.cache/cargo-xwin/xwin}"

  if [[ ! -d "$xwin_dir" ]]; then
    echo "Error: xwin cache not found at $xwin_dir" >&2
    exit 1
  fi

  echo "Building Windows release binary for ${pkg_name}..."
  local xwin_includes="--target=x86_64-pc-windows-msvc -isystem ${xwin_dir}/crt/include -isystem ${xwin_dir}/sdk/include/ucrt -isystem ${xwin_dir}/sdk/include/um -isystem ${xwin_dir}/sdk/include/shared"
  CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER="lld-link" \
  CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-Lnative=${xwin_dir}/crt/lib/x86_64 -Lnative=${xwin_dir}/sdk/lib/um/x86_64 -Lnative=${xwin_dir}/sdk/lib/ucrt/x86_64" \
  CC_x86_64_pc_windows_msvc="clang" \
  CXX_x86_64_pc_windows_msvc="clang++" \
  AR_x86_64_pc_windows_msvc="llvm-lib" \
  CFLAGS_x86_64_pc_windows_msvc="$xwin_includes" \
  CXXFLAGS_x86_64_pc_windows_msvc="$xwin_includes" \
  BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_msvc="$xwin_includes" \
  cargo build --release --target x86_64-pc-windows-msvc

  rm -rf "$stage_dir"
  mkdir -p "$stage_dir"

  cp target/x86_64-pc-windows-msvc/release/kod.exe "$stage_dir/kod.exe"
  cp README.md "$stage_dir/README.md"

  zipfile="${DIST_DIR}/${pkg_name}.zip"
  rm -f "$zipfile"
  if command -v zip >/dev/null 2>&1; then
    (
      cd "$DIST_DIR"
      zip -rq "${pkg_name}.zip" "$pkg_name"
    )
  else
    python3 - "$DIST_DIR" "$pkg_name" "$zipfile" <<'PY'
import os, sys, zipfile
dist_dir, pkg_name, zipfile_path = sys.argv[1:4]
stage_dir = os.path.join(dist_dir, pkg_name)
with zipfile.ZipFile(zipfile_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
    for root, _, files in os.walk(stage_dir):
        for f in sorted(files):
            full = os.path.join(root, f)
            arc = os.path.relpath(full, dist_dir)
            zf.write(full, arc)
PY
  fi

  (
    cd "$DIST_DIR"
    sha256sum "${pkg_name}.zip" > "${pkg_name}.zip.sha256"
  )

  echo "Created Windows release package:"
  ls -lh "$stage_dir/kod.exe" "$zipfile" "${zipfile}.sha256"
  cat "${zipfile}.sha256"
}

if [[ "$TARGET" == "linux" || "$TARGET" == "all" ]]; then
  package_linux
fi

if [[ "$TARGET" == "windows" || "$TARGET" == "all" ]]; then
  package_windows
fi
