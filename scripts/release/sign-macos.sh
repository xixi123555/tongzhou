#!/usr/bin/env bash
# macOS 签名 + 公证 + 装订脚本（P10-3）。
# 需要：MACOS_SIGNING_IDENTITY（Developer ID Application: ...）、APPLE_ID、APPLE_TEAM_ID、APPLE_APP_PASSWORD。
# 用法：scripts/release/sign-macos.sh <remoteFuture.app|remoteFuture.dmg>
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "用法：$0 <remoteFuture.app|remoteFuture.dmg>" >&2
  exit 2
fi
TARGET="$1"
if [[ ! -e "$TARGET" ]]; then
  echo "目标不存在：$TARGET" >&2
  exit 2
fi
: "${MACOS_SIGNING_IDENTITY:?缺少 MACOS_SIGNING_IDENTITY（Developer ID Application 证书）}"
: "${APPLE_ID:?缺少 APPLE_ID}"
: "${APPLE_TEAM_ID:?缺少 APPLE_TEAM_ID}"
: "${APPLE_APP_PASSWORD:?缺少 APPLE_APP_PASSWORD（app-specific password）}"

if [[ "$TARGET" == *.app ]]; then
  ENTITLEMENTS="${ENTITLEMENTS:-apps/client/src-tauri/entitlements.plist}"
  echo "签名应用：$TARGET"
  codesign --force --deep --options runtime --entitlements "$ENTITLEMENTS" --sign "$MACOS_SIGNING_IDENTITY" "$TARGET"
  codesign --verify --deep --strict --verbose=2 "$TARGET"
  ARCHIVE="$TARGET.zip"
else
  ARCHIVE="$TARGET"
fi

echo "提交公证：$ARCHIVE"
xcrun notarytool submit "$ARCHIVE" \
  --apple-id "$APPLE_ID" \
  --team-id "$APPLE_TEAM_ID" \
  --password "$APPLE_APP_PASSWORD" \
  --wait
xcrun stapler staple "$TARGET"
spctl --assess --type execute --verbose=4 "$TARGET" || true
echo "macOS 签名/公证流程完成（需要真实 Developer ID 凭据与 Apple 公证服务）。"
