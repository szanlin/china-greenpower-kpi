#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
DIST_DIR="${DIST_DIR:-$REPO_ROOT/dist}"
VERSION="${VERSION:-$(awk -F'"' '/^version = / {print $2; exit}' "$REPO_ROOT/Cargo.toml")}"
DB_SOURCE="${WSP_DB_PATH:-$REPO_ROOT/rules.db}"
SKIP_WINDOWS="${SKIP_WINDOWS:-0}"
SKIP_LINUX="${SKIP_LINUX:-0}"

die() {
  printf 'build-all: %s\n' "$*" >&2
  exit 1
}

need_file() {
  [ -f "$1" ] || die "missing $2: $1"
}

for tool in python3 sha256sum; do
  command -v "$tool" >/dev/null 2>&1 || die "required tool not found: $tool"
done

if [ "$SKIP_LINUX" != "1" ]; then
  for tool in dpkg-deb dpkg-shlibdeps objdump; do
    command -v "$tool" >/dev/null 2>&1 || die "required Linux packaging tool not found: $tool"
  done
fi

if [ "$SKIP_WINDOWS" != "1" ]; then
  for tool in makensis x86_64-w64-mingw32-strip upx; do
    command -v "$tool" >/dev/null 2>&1 || die "required Windows packaging tool not found: $tool"
  done
fi

[ -n "$VERSION" ] || die "unable to determine version from $REPO_ROOT/Cargo.toml"
need_file "$DB_SOURCE" "rules.db (set WSP_DB_PATH or place rules.db at repo root)"
need_file "$REPO_ROOT/packaging/validate-db.py" "database validator"
python3 "$REPO_ROOT/packaging/validate-db.py" "$DB_SOURCE"

mkdir -p "$DIST_DIR"
DB_TARGET="$DIST_DIR/rules.db"
if [ "$DB_SOURCE" != "$DB_TARGET" ]; then
  cp "$DB_SOURCE" "$DB_TARGET"
fi

if [ "$SKIP_LINUX" != "1" ]; then
  bash "$REPO_ROOT/packaging/linux/build-deb.sh"
fi

if [ "$SKIP_WINDOWS" != "1" ]; then
  WIN_BIN="${WSP_WINDOWS_BIN:-$REPO_ROOT/target/x86_64-pc-windows-gnu/release/WSPViewer.exe}"
  need_file "$WIN_BIN" "Windows release binary (set WSP_WINDOWS_BIN or build with cargo build --release --target x86_64-pc-windows-gnu --offline --locked -p viewer)"
  DIST_EXE="$DIST_DIR/WSPViewer.exe"
  x86_64-w64-mingw32-strip "$WIN_BIN" -o "$DIST_EXE"
  upx --best --lzma -q "$DIST_EXE"
  upx -t "$DIST_EXE" >/dev/null

  SIZE="$(stat -c %s "$DIST_EXE")"
  if [ "$SIZE" -gt 10485760 ]; then
    die "Windows executable is $SIZE bytes; must stay at or below 10 MiB"
  fi

  OUTFILE="${OUTFILE:-$DIST_DIR/WSPViewer_${VERSION}_setup.exe}"
  (cd "$REPO_ROOT/packaging" && makensis -INPUTCHARSET UTF8 \
    -DVERSION="$VERSION" \
    -DAPP_EXE="$DIST_EXE" \
    -DDB_FILE="$DB_TARGET" \
    -DOUTFILE="$OUTFILE" \
    nsis.nsi)
fi

(
  cd "$DIST_DIR"
  rm -f SHA256SUMS
  for artifact in wspviewer_*.deb WSPViewer.exe WSPViewer_*_setup.exe rules.db; do
    [ -f "$artifact" ] || continue
    sha256sum "$artifact" >> SHA256SUMS
  done
)

printf 'Artifacts in %s:\n' "$DIST_DIR"
cat "$DIST_DIR/SHA256SUMS"
