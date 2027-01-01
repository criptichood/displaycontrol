#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_DIR="$ROOT_DIR/apps/desktop"
OUT_DIR="${OUT_DIR:-$ROOT_DIR/dist}"
TARGET="${1:-}"
VERSION="$(node -p "JSON.parse(require('fs').readFileSync('$APP_DIR/package.json', 'utf8')).version")"

if [[ -n "$TARGET" ]]; then
  case "$TARGET" in
    universal-apple-darwin)
      ARCH_LABEL="universal"
      BUNDLE_DIR="$APP_DIR/src-tauri/target/universal-apple-darwin/release/bundle/macos"
      ;;
    aarch64-apple-darwin)
      ARCH_LABEL="arm64"
      BUNDLE_DIR="$APP_DIR/src-tauri/target/$TARGET/release/bundle/macos"
      ;;
    x86_64-apple-darwin)
      ARCH_LABEL="x64"
      BUNDLE_DIR="$APP_DIR/src-tauri/target/$TARGET/release/bundle/macos"
      ;;
    *)
      echo "Unsupported macOS target: $TARGET" >&2
      exit 1
      ;;
  esac
else
  case "$(uname -m)" in
    arm64) ARCH_LABEL="arm64" ;;
    x86_64) ARCH_LABEL="x64" ;;
    *) ARCH_LABEL="$(uname -m)" ;;
  esac
  BUNDLE_DIR="$APP_DIR/src-tauri/target/release/bundle/macos"
fi

require_target() {
  if ! rustup target list --installed | grep -qx "$1"; then
    echo "Missing Rust target $1. Install it with: rustup target add $1" >&2
    exit 1
  fi
}

echo "1/5 Building release displayctl CLI..."
if [[ "$TARGET" == "universal-apple-darwin" ]]; then
  require_target x86_64-apple-darwin
  require_target aarch64-apple-darwin
  (cd "$ROOT_DIR" && cargo build --release -p displayctl --target x86_64-apple-darwin)
  (cd "$ROOT_DIR" && cargo build --release -p displayctl --target aarch64-apple-darwin)
  mkdir -p "$ROOT_DIR/target/universal-apple-darwin/release"
  CLI_BIN="$ROOT_DIR/target/universal-apple-darwin/release/displayctl"
  lipo -create \
    "$ROOT_DIR/target/x86_64-apple-darwin/release/displayctl" \
    "$ROOT_DIR/target/aarch64-apple-darwin/release/displayctl" \
    -output "$CLI_BIN"
elif [[ -n "$TARGET" ]]; then
  require_target "$TARGET"
  (cd "$ROOT_DIR" && cargo build --release -p displayctl --target "$TARGET")
  CLI_BIN="$ROOT_DIR/target/$TARGET/release/displayctl"
else
  (cd "$ROOT_DIR" && cargo build --release -p displayctl)
  CLI_BIN="$ROOT_DIR/target/release/displayctl"
fi

echo "2/5 Building Tauri v2 DisplayControl.app bundle (${TARGET:-host})..."
if [[ -n "$TARGET" ]]; then
  (cd "$APP_DIR" && CI=true npx tauri build --target "$TARGET" --bundles app)
else
  (cd "$APP_DIR" && CI=true npx tauri build --bundles app)
fi

APP_BUNDLE="$BUNDLE_DIR/DisplayControl.app"
if [[ ! -d "$APP_BUNDLE" ]]; then
  echo "Could not locate built .app bundle at $APP_BUNDLE" >&2
  exit 1
fi

echo "3/5 Bundling displayctl, verifying architectures, and signing $APP_BUNDLE..."
cp "$CLI_BIN" "$APP_BUNDLE/Contents/MacOS/displayctl"
chmod +x "$APP_BUNDLE/Contents/MacOS/displayctl"

APP_EXE="$APP_BUNDLE/Contents/MacOS/displaycontrol-app"
if [[ "$TARGET" == "universal-apple-darwin" ]]; then
  for binary in "$APP_EXE" "$APP_BUNDLE/Contents/MacOS/displayctl"; do
    archs="$(lipo -archs "$binary")"
    echo "$(basename "$binary") architectures: $archs"
    if [[ "$archs" != *"x86_64"* || "$archs" != *"arm64"* ]]; then
      echo "Expected universal binary at $binary (got: $archs)" >&2
      exit 1
    fi
  done
fi

SIGN_IDENTITY="${SIGN_IDENTITY:--}" "$ROOT_DIR/scripts/sign-macos-app.sh" "$APP_BUNDLE"

echo "4/5 Preparing DMG staging..."
STAGING="$(mktemp -d)"
trap 'rm -rf "$STAGING"' EXIT
cp -R "$APP_BUNDLE" "$STAGING/DisplayControl.app"
ln -s /Applications "$STAGING/Applications"

echo "5/5 Creating compressed DMG..."
mkdir -p "$OUT_DIR"
DMG_PATH="$OUT_DIR/DisplayControl-${VERSION}-${ARCH_LABEL}.dmg"
rm -f "$DMG_PATH"
hdiutil create \
  -volname "DisplayControl" \
  -srcfolder "$STAGING" \
  -ov -format UDZO \
  "$DMG_PATH"
hdiutil verify "$DMG_PATH"

echo "Done: $DMG_PATH"
