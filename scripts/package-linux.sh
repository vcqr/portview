#!/usr/bin/env bash
# Build Linux packages from the native GPUI PortView binary.
# Usage: scripts/package-linux.sh [deb] [rpm] [appimage]   (default: deb)
# Env:
#   CARGO_BUILD_TARGET      Rust target triple (default: host triple)
#   SKIP_BUILD=1            reuse existing release binary
#   APPIMAGETOOL            path to appimagetool (default: appimagetool in PATH)
#   APPIMAGE_EXTRACT_AND_RUN=1  run appimagetool via --appimage-extract-and-run (FUSE-less CI)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
TARGET="${CARGO_BUILD_TARGET:-$(rustc -vV | awk '/^host:/ {print $2}')}"
ARCH="${TARGET%%-*}"
BIN="$ROOT/target/$TARGET/release/portview"

case "$ARCH" in
  x86_64) DEB_ARCH="amd64" ;;
  aarch64) DEB_ARCH="arm64" ;;
  *) DEB_ARCH="$ARCH" ;;
esac

if [ "${SKIP_BUILD:-0}" != "1" ]; then
  cargo build --release --target "$TARGET" --bin portview
fi

if [ ! -f "$BIN" ]; then
  echo "Release binary not found: $BIN" >&2
  exit 1
fi

if [ "$#" -eq 0 ]; then
  set -- deb
fi

PKGS=()
for arg in "$@"; do
  if [ "$arg" = "all" ]; then
    PKGS+=(deb rpm)
  else
    PKGS+=("$arg")
  fi
done

OUT_DIR="$ROOT/target/release/bundle"
mkdir -p "$OUT_DIR"
PKG_ROOT="$ROOT/target/linux-package"
mkdir -p "$PKG_ROOT"

make_stage() {
  local stage="$1"
  rm -rf "$stage"
  mkdir -p \
    "$stage/usr/bin" \
    "$stage/usr/share/applications" \
    "$stage/usr/share/pixmaps" \
    "$stage/usr/share/metainfo" \
    "$stage/usr/share/doc/portview" \
    "$stage/usr/share/icons/hicolor/32x32/apps" \
    "$stage/usr/share/icons/hicolor/64x64/apps" \
    "$stage/usr/share/icons/hicolor/128x128/apps" \
    "$stage/usr/share/icons/hicolor/512x512/apps"

  cp "$BIN" "$stage/usr/bin/portview"
  chmod 755 "$stage/usr/bin/portview"
  cp "$ROOT/packaging/linux/portview.desktop" "$stage/usr/share/applications/portview.desktop"
  cp "$ROOT/packaging/linux/com.vcyang.portview.metainfo.xml" "$stage/usr/share/metainfo/com.vcyang.portview.metainfo.xml"
  cp "$ROOT/LICENSE" "$stage/usr/share/doc/portview/copyright"
  cp "$ROOT/assets/32x32.png" "$stage/usr/share/icons/hicolor/32x32/apps/portview.png"
  cp "$ROOT/assets/64x64.png" "$stage/usr/share/icons/hicolor/64x64/apps/portview.png"
  cp "$ROOT/assets/128x128.png" "$stage/usr/share/icons/hicolor/128x128/apps/portview.png"
  cp "$ROOT/assets/icon.png" "$stage/usr/share/icons/hicolor/512x512/apps/portview.png"
  cp "$ROOT/assets/64x64.png" "$stage/usr/share/pixmaps/portview.png"
}

build_deb() {
  command -v dpkg-deb >/dev/null 2>&1 || { echo "dpkg-deb is required for deb" >&2; exit 1; }
  local stage="$PKG_ROOT/deb-$DEB_ARCH"
  make_stage "$stage"
  mkdir -p "$stage/DEBIAN"
  cat > "$stage/DEBIAN/control" <<EOF
Package: portview
Version: $VERSION
Section: utils
Priority: optional
Architecture: $DEB_ARCH
Maintainer: vcyang <vcyang@users.noreply.github.com>
Homepage: https://github.com/vcqr/portview
Depends: libc6, libfontconfig1, libx11-6, libxkbcommon0, libxkbcommon-x11-0, libvulkan1
Description: Cross-platform TCP/UDP network connection monitor
 PortView displays system TCP/UDP connections in real time, traces ports and
 PIDs to owning processes, and shows process lineage and child processes.
EOF
  local deb_path="$OUT_DIR/portview_${VERSION}_${DEB_ARCH}.deb"
  dpkg-deb --build --root-owner-group "$stage" "$deb_path"
  echo "Built deb: $deb_path"
}

build_rpm() {
  command -v rpmbuild >/dev/null 2>&1 || { echo "rpmbuild is required for rpm" >&2; exit 1; }
  local top="$PKG_ROOT/rpm-$ARCH"
  rm -rf "$top"
  mkdir -p "$top"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
  make_stage "$top/stage"

  cat > "$top/SPECS/portview.spec" <<EOF
Name:           portview
Version:        $VERSION
Release:        1
Summary:        Cross-platform TCP/UDP network connection monitor
License:        MIT
URL:            https://github.com/vcqr/portview
BuildArch:      $ARCH
Requires:       fontconfig, libX11, libxkbcommon, libxkbcommon-x11, vulkan

%description
PortView displays system TCP/UDP connections in real time, traces ports and PIDs
to owning processes, and shows process lineage and child processes.

%install
mkdir -p %{buildroot}
cp -a "$top/stage"/. %{buildroot}/

%files
/usr/bin/portview
/usr/share/applications/portview.desktop
/usr/share/metainfo/com.vcyang.portview.metainfo.xml
/usr/share/pixmaps/portview.png
/usr/share/icons/hicolor/32x32/apps/portview.png
/usr/share/icons/hicolor/64x64/apps/portview.png
/usr/share/icons/hicolor/128x128/apps/portview.png
/usr/share/icons/hicolor/512x512/apps/portview.png
%doc /usr/share/doc/portview/copyright
EOF

  rpmbuild --define "_topdir $top" -bb "$top/SPECS/portview.spec"
  local rpm_file
  rpm_file="$(find "$top/RPMS" -name '*.rpm' -print -quit)"
  cp "$rpm_file" "$OUT_DIR/$(basename "$rpm_file")"
  echo "Built rpm: $OUT_DIR/$(basename "$rpm_file")"
}

build_appimage() {
  local tool="${APPIMAGETOOL:-appimagetool}"
  command -v "$tool" >/dev/null 2>&1 || [ -x "$tool" ] || {
    echo "appimagetool is required for appimage (set APPIMAGETOOL)" >&2
    exit 1
  }

  local appdir="$PKG_ROOT/PortView-$ARCH.AppDir"
  make_stage "$appdir"
  cp "$ROOT/packaging/linux/portview.desktop" "$appdir/portview.desktop"
  cp "$ROOT/assets/128x128.png" "$appdir/portview.png"
  cat > "$appdir/AppRun" <<'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "$0")")"
export LD_LIBRARY_PATH="$HERE/usr/lib:${LD_LIBRARY_PATH:-}"
exec "$HERE/usr/bin/portview" "$@"
EOF
  chmod 755 "$appdir/AppRun"

  local appimage_path="$OUT_DIR/PortView_${VERSION}_${ARCH}.AppImage"
  rm -f "$appimage_path"
  if [ "${APPIMAGE_EXTRACT_AND_RUN:-0}" = "1" ]; then
    ARCH="$ARCH" "$tool" --appimage-extract-and-run "$appdir" "$appimage_path"
  else
    ARCH="$ARCH" "$tool" "$appdir" "$appimage_path"
  fi
  echo "Built AppImage: $appimage_path"
}

for pkg in "${PKGS[@]}"; do
  case "$pkg" in
    deb) build_deb ;;
    rpm) build_rpm ;;
    appimage) build_appimage ;;
    *) echo "Unknown package target: $pkg (expected deb|rpm|appimage)" >&2; exit 1 ;;
  esac
done
