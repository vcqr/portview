#!/usr/bin/env bash
# Build PortView.app and a drag-and-drop DMG from the native GPUI binary.
# Env:
#   CARGO_BUILD_TARGET   optional Rust target triple (default: rustc host triple)
#   CODESIGN_IDENTITY    signing identity ("-" ad-hoc by default, "none" to skip)
#   SKIP_BUILD=1         reuse already-built release binary
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
TARGET="${CARGO_BUILD_TARGET:-$(rustc -vV | awk '/^host:/ {print $2}')}"

case "$TARGET" in
  aarch64-*) ARCH_LABEL="aarch64" ;;
  x86_64-*) ARCH_LABEL="x64" ;;
  *) ARCH_LABEL="$TARGET" ;;
esac

BIN_DIR="$ROOT/target/$TARGET/release"
BIN="$BIN_DIR/portview"

if [ "${SKIP_BUILD:-0}" != "1" ]; then
  cargo build --release --target "$TARGET" --bin portview
fi

if [ ! -f "$BIN" ]; then
  echo "Release binary not found: $BIN" >&2
  exit 1
fi

OUT_DIR="$ROOT/target/release/bundle"
mkdir -p "$OUT_DIR"

APP_PATH="$OUT_DIR/PortView.app"
rm -rf "$APP_PATH"
mkdir -p "$APP_PATH/Contents/MacOS" "$APP_PATH/Contents/Resources"

cp "$BIN" "$APP_PATH/Contents/MacOS/portview"
chmod 755 "$APP_PATH/Contents/MacOS/portview"
cp "$ROOT/packaging/macos/Info.plist" "$APP_PATH/Contents/Info.plist"
cp "$ROOT/assets/icon.icns" "$APP_PATH/Contents/Resources/icon.icns"
printf 'APPL????' > "$APP_PATH/Contents/PkgInfo"

/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$APP_PATH/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $VERSION" "$APP_PATH/Contents/Info.plist"

IDENTITY="${CODESIGN_IDENTITY:--}"
if [ "$IDENTITY" != "none" ]; then
  codesign --force --sign "$IDENTITY" "$APP_PATH"
  codesign --verify --verbose=1 "$APP_PATH"
fi

STAGE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/portview-dmg.XXXXXX")"
cleanup() {
  rm -rf "$STAGE_DIR"
}
trap cleanup EXIT

cp -R "$APP_PATH" "$STAGE_DIR/PortView.app"
ln -s /Applications "$STAGE_DIR/Applications"

DMG_PATH="$OUT_DIR/PortView_${VERSION}_${ARCH_LABEL}.dmg"
rm -f "$DMG_PATH"
hdiutil create -volname "PortView" -srcfolder "$STAGE_DIR" -ov -format UDZO "$DMG_PATH" >/dev/null

echo "Built app bundle: $APP_PATH"
echo "Built DMG:        $DMG_PATH"
