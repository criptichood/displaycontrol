#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_DIR="$ROOT_DIR/apps/desktop"
VERSION="$(node -p "require('$APP_DIR/package.json').version")"
ARCH="$(uname -m)"
DIST_DIR="$ROOT_DIR/dist"
STAGE_DIR="$DIST_DIR/dmg-stage"
RW_DMG="$DIST_DIR/DisplayControl-rw.dmg"
DMG_PATH="$DIST_DIR/DisplayControl-${VERSION}-${ARCH}.dmg"
BG_PNG="$ROOT_DIR/scripts/dmg-background.png"
VOL_NAME="DisplayControl"

echo "1/5 Building release displayctl CLI..."
(cd "$ROOT_DIR" && cargo build --release -p displayctl)

echo "2/5 Building Tauri v2 DisplayControl.app bundle..."
(cd "$APP_DIR" && npm run tauri build -- --bundles app)

APP_BUNDLE="$(find "$APP_DIR/src-tauri/target/release/bundle/macos" -maxdepth 1 -name "*.app" | head -n 1)"
if [[ -z "$APP_BUNDLE" || ! -d "$APP_BUNDLE" ]]; then
  echo "Could not locate built .app bundle." >&2
  exit 1
fi

echo "3/5 Bundling displayctl and signing $APP_BUNDLE..."
cp "$ROOT_DIR/target/release/displayctl" "$APP_BUNDLE/Contents/MacOS/displayctl"
chmod +x "$APP_BUNDLE/Contents/MacOS/displayctl"
"$ROOT_DIR/scripts/sign-macos-app.sh" "$APP_BUNDLE"

echo "4/5 Preparing custom styled DMG image..."
# Detach any stale mount with the same name
if [[ -d "/Volumes/$VOL_NAME" ]]; then
  hdiutil detach "/Volumes/$VOL_NAME" -quiet || hdiutil detach "/Volumes/$VOL_NAME" -force -quiet || true
fi

rm -rf "$STAGE_DIR" "$RW_DMG" "$DMG_PATH"
mkdir -p "$STAGE_DIR/.background"
cp -R "$APP_BUNDLE" "$STAGE_DIR/"
ln -s /Applications "$STAGE_DIR/Applications"
if [[ -f "$BG_PNG" ]]; then
  cp "$BG_PNG" "$STAGE_DIR/.background/background.png"
fi

# Create read-write DMG so Finder can store background + icon layout metadata
hdiutil create -volname "$VOL_NAME" -srcfolder "$STAGE_DIR" -ov -format UDRW "$RW_DMG"

echo "5/5 Applying custom Finder installer layout and compressing DMG..."
MOUNT_DIR="$(hdiutil attach -readwrite -noverify -noautoopen "$RW_DMG" | awk -F'\t' '/\/Volumes\//{print $NF; exit}')"
if [[ -n "$MOUNT_DIR" && -d "$MOUNT_DIR" ]]; then
  osascript <<EOF || true
tell application "Finder"
  tell disk "$VOL_NAME"
    open
    set current view of container window to icon view
    set toolbar visible of container window to false
    set statusbar visible of container window to false
    set bounds of container window to {260, 180, 920, 648}
    set viewOptions to the icon view options of container window
    set arrangement of viewOptions to not arranged
    set icon size of viewOptions to 112
    set text size of viewOptions to 12
    set background picture of viewOptions to file ".background:background.png"
    set position of item "Applications" of container window to {165, 222}
    set position of item "DisplayControl.app" of container window to {495, 222}
    close
    open
    update without registering applications
    delay 1
  end tell
end tell
EOF
  sync
  sleep 1
  hdiutil detach "$MOUNT_DIR" -quiet || hdiutil detach "$MOUNT_DIR" -force -quiet || true
fi

hdiutil convert "$RW_DMG" -format UDZO -imagekey zlib-level=9 -o "$DMG_PATH" -ov
rm -rf "$STAGE_DIR" "$RW_DMG"

echo "Done: $DMG_PATH"
