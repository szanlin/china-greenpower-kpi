#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
DIST_DIR="${DIST_DIR:-$REPO_ROOT/dist}"
DB_SOURCE="${WSP_DB_PATH:-$REPO_ROOT/rules.db}"
VERSION="${VERSION:-$(awk -F'"' '/^version = / {print $2; exit}' "$REPO_ROOT/Cargo.toml")}"
# Keep the package tree off 9p/drvfs mounts when possible: dpkg-deb rejects
# control directories whose permissions resolve to 777 on those filesystems.
if [ -z "${STAGE_ROOT:-}" ]; then
  STAGE_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/wspviewer-deb.XXXXXX")"
  CLEAN_STAGE=1
else
  CLEAN_STAGE=0
fi
PKG_ROOT="$STAGE_ROOT/wspviewer_${VERSION}_amd64"

die() {
  printf 'build-deb: %s\n' "$*" >&2
  exit 1
}

need_file() {
  [ -f "$1" ] || die "missing $2: $1"
}

for tool in dpkg-deb dpkg-shlibdeps objdump; do
  command -v "$tool" >/dev/null 2>&1 || die "required tool not found: $tool"
done

[ -n "$VERSION" ] || die "unable to determine version from $REPO_ROOT/Cargo.toml"
need_file "$DB_SOURCE" "rules.db (set WSP_DB_PATH or place rules.db at repo root)"

if [ -n "${WSP_LINUX_BIN:-}" ]; then
  BIN="$WSP_LINUX_BIN"
elif [ -f "$DIST_DIR/WSPViewer" ]; then
  BIN="$DIST_DIR/WSPViewer"
else
  BIN="$REPO_ROOT/target/release/WSPViewer"
fi
need_file "$BIN" "Linux binary (build with cargo build --release --offline --locked -p viewer, or set WSP_LINUX_BIN)"
[ -x "$BIN" ] || die "Linux binary is not executable: $BIN"

case "$(uname -m)" in
  x86_64) ARCH=amd64 ;;
  *) die "only amd64 Linux packages are supported (host is $(uname -m))" ;;
esac

rm -rf "$PKG_ROOT"
mkdir -p "$PKG_ROOT/DEBIAN" \
  "$PKG_ROOT/usr/bin" \
  "$PKG_ROOT/usr/share/applications" \
  "$PKG_ROOT/usr/share/doc/wspviewer" \
  "$PKG_ROOT/usr/share/wspviewer" \
  "$PKG_ROOT/usr/share/icons/hicolor"

install -Dm755 "$BIN" "$PKG_ROOT/usr/bin/WSPViewer"
install -Dm644 "$DB_SOURCE" "$PKG_ROOT/usr/share/wspviewer/rules.db"
install -Dm644 "$REPO_ROOT/packaging/linux/wspviewer.desktop" \
  "$PKG_ROOT/usr/share/applications/wspviewer.desktop"
install -Dm644 "$REPO_ROOT/LICENSE" \
  "$PKG_ROOT/usr/share/doc/wspviewer/copyright"
install -Dm644 "$REPO_ROOT/README.md" \
  "$PKG_ROOT/usr/share/doc/wspviewer/README.md"

for size in 16 24 32 48 64 128 256; do
  icon="$REPO_ROOT/viewer/assets/icon-${size}.png"
  need_file "$icon" "Linux icon ${size}px"
  install -Dm644 "$icon" \
    "$PKG_ROOT/usr/share/icons/hicolor/${size}x${size}/apps/wspviewer.png"
done

# dpkg-shlibdeps derives the hard ABI floor from the built binary. It reports
# GLIBC_2.39 on Ubuntu 24.04 (even though the strongest strong symbol is
# GLIBC_2.35); the package therefore honestly targets Ubuntu 24.04+ until a
# build on an older glibc is produced and smoke-tested.
SHLIBS_DIR="$STAGE_ROOT/shlibdeps"
rm -rf "$SHLIBS_DIR"
mkdir -p "$SHLIBS_DIR/debian"
cat > "$SHLIBS_DIR/debian/control" <<'EOF'
Source: wspviewer
Section: utils
Priority: optional
Maintainer: Allen Chen <szanlin@gmail.com>
Standards-Version: 4.6.2

Package: wspviewer
Architecture: amd64
Depends: libc6 (>= 2.35)
Description: build-time shlibs probe
EOF
SHLIBS_OUTPUT="$(cd "$SHLIBS_DIR" && LANG=C dpkg-shlibdeps -O "$PKG_ROOT/usr/bin/WSPViewer" 2>/dev/null)" || die "dpkg-shlibdeps failed"
SHLIBS_DEPENDS="${SHLIBS_OUTPUT#shlibs:Depends=}"
[ -n "$SHLIBS_DEPENDS" ] || die "dpkg-shlibdeps produced no dependency list"
DEPENDS="$SHLIBS_DEPENDS, libegl1, libgl1, libvulkan1, libgl1-mesa-dri"

cat > "$PKG_ROOT/DEBIAN/control" <<EOF
Package: wspviewer
Version: $VERSION
Section: utils
Priority: optional
Architecture: $ARCH
Depends: $DEPENDS
Recommends: fonts-noto-cjk
Maintainer: Allen Chen <szanlin@gmail.com>
Homepage: https://github.com/szanlin/china-greenpower-kpi
Description: 各地区双细则考核指标桌面查看器（光伏 + 风电）
 WSPViewer 是面向新能源场站考核资料的离线桌面查看器，
 以只读 SQLite 数据库展示省级区域、场景、指标、考核阈值、
 免考条件及原文引用。
EOF

(cd "$PKG_ROOT" && find usr -type f -print0 | xargs -0 md5sum > DEBIAN/md5sums)
chmod 0755 "$PKG_ROOT/DEBIAN"
find "$PKG_ROOT/DEBIAN" -type f -exec chmod 0644 {} +

OUTPUT="${OUTPUT:-$DIST_DIR/wspviewer_${VERSION}_amd64.deb}"
mkdir -p "$(dirname "$OUTPUT")"
dpkg-deb --root-owner-group --build "$PKG_ROOT" "$OUTPUT" >/dev/null
if [ "$CLEAN_STAGE" = "1" ]; then
  rm -rf "$STAGE_ROOT"
fi
printf '%s\n' "$OUTPUT"
