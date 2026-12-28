#!/usr/bin/env bash
set -euo pipefail

APP_PATH="${1:?Usage: sign-macos-app.sh <path/to/DisplayControl.app>}"
IDENTITY="${SIGN_IDENTITY:--}"

if [[ ! -d "$APP_PATH" ]]; then
  echo "App bundle not found: $APP_PATH" >&2
  exit 1
fi

echo "Signing $APP_PATH with identity: $IDENTITY"

if [[ -f "$APP_PATH/Contents/MacOS/displayctl" ]]; then
  codesign --force --options runtime --sign "$IDENTITY" "$APP_PATH/Contents/MacOS/displayctl"
fi

codesign --force --deep --options runtime --sign "$IDENTITY" "$APP_PATH"
codesign --verify --deep --strict --verbose=2 "$APP_PATH"
echo "Signature verified: $APP_PATH"
