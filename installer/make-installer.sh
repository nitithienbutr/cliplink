#!/usr/bin/env bash
# สร้างตัวติดตั้ง ClipLink (.pkg แบบกดถัดไปทีละหน้า และ .dmg แบบลากวาง)
# วิธีใช้ (รันบน Mac):
#   ./installer/make-installer.sh              # build สำหรับชิปของเครื่องที่รัน
#   ./installer/make-installer.sh universal    # build ตัวเดียวใช้ได้ทั้ง Apple Silicon และ Intel
#
# ถ้ามี Apple Developer ID (ไม่บังคับ) ตั้งตัวแปรเหล่านี้ก่อนรัน จะได้ตัวติดตั้งที่ไม่ขึ้นคำเตือน:
#   APPLE_SIGNING_IDENTITY="Developer ID Application: ชื่อ (TEAMID)"   # sign ตัวแอป
#   INSTALLER_SIGN_ID="Developer ID Installer: ชื่อ (TEAMID)"          # sign ไฟล์ .pkg
#   APPLE_ID=you@example.com APPLE_TEAM_ID=TEAMID APPLE_PASSWORD=app-specific-password  # notarize
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$PWD"
VERSION="$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' src-tauri/tauri.conf.json | head -1)"
MODE="${1:-native}"

command -v cargo >/dev/null || { echo "ไม่พบ cargo — ติดตั้ง Rust ก่อน (ดู README.md)"; exit 1; }
cargo tauri --version >/dev/null 2>&1 || { echo "ไม่พบ Tauri CLI — รัน: cargo install tauri-cli --version \"^2\" --locked"; exit 1; }

# กุญแจสำหรับ sign ไฟล์อัปเดต (ดู installer/setup-updater.sh)
UPDATER=1
if [[ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" && -f "$HOME/.tauri/cliplink.key" ]]; then
  TAURI_SIGNING_PRIVATE_KEY="$(cat "$HOME/.tauri/cliplink.key")"
  export TAURI_SIGNING_PRIVATE_KEY
  if [[ -z "${TAURI_SIGNING_PRIVATE_KEY_PASSWORD+x}" ]]; then
    read -r -s -p "รหัสผ่านของกุญแจอัปเดต (~/.tauri/cliplink.key): " TAURI_SIGNING_PRIVATE_KEY_PASSWORD; echo
    export TAURI_SIGNING_PRIVATE_KEY_PASSWORD
  fi
fi
BUILD_ARGS=()
if [[ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]]; then
  UPDATER=0
  BUILD_ARGS=(--config '{"bundle":{"createUpdaterArtifacts":false}}')
  echo "⚠️  ไม่พบกุญแจอัปเดต — จะ build โดยไม่มีไฟล์สำหรับอัปเดตอัตโนมัติ (รัน installer/setup-updater.sh ก่อนถ้าต้องการ)"
fi

if [[ "$MODE" == "universal" ]]; then
  BUNDLE="src-tauri/target/universal-apple-darwin/release/bundle"
  ARCH="universal"; HOST_ARCHS="arm64,x86_64"
  TARGET_ARGS=(--target universal-apple-darwin)
else
  BUNDLE="src-tauri/target/release/bundle"
  ARCH="$(uname -m)"; HOST_ARCHS="$ARCH"
  TARGET_ARGS=()
fi
if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
  echo "▶ กำลัง build ClipLink $VERSION ($MODE)…"
  [[ "$MODE" == "universal" ]] && rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
  cargo tauri build ${TARGET_ARGS[@]+"${TARGET_ARGS[@]}"} ${BUILD_ARGS[@]+"${BUILD_ARGS[@]}"}
fi

APP="$BUNDLE/macos/ClipLink.app"
[[ -d "$APP" ]] || { echo "ไม่พบ $APP — build ไม่สำเร็จ"; exit 1; }

# ตรวจลายเซ็นของแอป (ad-hoc หรือใบรับรองที่ตั้งไว้ใน APPLE_SIGNING_IDENTITY)
codesign --verify --deep --strict "$APP"
echo "▶ ลายเซ็นของแอป:"
codesign -dvv "$APP" 2>&1 | grep -E '^(Authority|Signature|TeamIdentifier)=' | sed 's/^/   /' || true
codesign -d -r- "$APP" 2>&1 | sed -n 's/^designated => /   designated: /p' || true

OUT="$ROOT/dist"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$OUT"

echo "▶ กำลังสร้าง .pkg…"
# payload: ClipLink.app → /Applications
mkdir -p "$WORK/root/Applications"
ditto "$APP" "$WORK/root/Applications/ClipLink.app"
xattr -cr "$WORK/root/Applications/ClipLink.app"
pkgbuild --analyze --root "$WORK/root" "$WORK/component.plist" >/dev/null
# ติดตั้งที่ /Applications เสมอ ไม่ไปทับสำเนาอื่นที่ macOS เจอ (เช่นในโฟลเดอร์ build)
/usr/libexec/PlistBuddy -c "Set :0:BundleIsRelocatable false" "$WORK/component.plist"
/usr/libexec/PlistBuddy -c "Set :0:BundleIsVersionChecked false" "$WORK/component.plist"
chmod +x installer/scripts/preinstall installer/scripts/postinstall
pkgbuild --root "$WORK/root" \
  --component-plist "$WORK/component.plist" \
  --scripts installer/scripts \
  --identifier com.cliplink.app \
  --version "$VERSION" \
  --install-location / \
  "$WORK/ClipLink-component.pkg" >/dev/null

sed -e "s/__VERSION__/$VERSION/g" -e "s/__ARCHS__/$HOST_ARCHS/g" \
  installer/distribution.xml > "$WORK/distribution.xml"

SIGN_ARGS=()
if [[ -n "${INSTALLER_SIGN_ID:-}" ]]; then SIGN_ARGS=(--sign "$INSTALLER_SIGN_ID"); fi

PKG="$OUT/ClipLink-$VERSION-$ARCH.pkg"
productbuild --distribution "$WORK/distribution.xml" \
  --resources installer/resources \
  --package-path "$WORK" \
  ${SIGN_ARGS[@]+"${SIGN_ARGS[@]}"} \
  "$PKG" >/dev/null

if [[ -n "${INSTALLER_SIGN_ID:-}" && -n "${APPLE_ID:-}" && -n "${APPLE_TEAM_ID:-}" && -n "${APPLE_PASSWORD:-}" ]]; then
  echo "▶ กำลัง notarize กับ Apple (ใช้เวลาไม่กี่นาที)…"
  xcrun notarytool submit "$PKG" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_PASSWORD" --wait
  xcrun stapler staple "$PKG"
fi

# .dmg ที่ Tauri สร้าง (หน้าต่างลากวางพร้อมพื้นหลัง)
for d in "$BUNDLE"/dmg/*.dmg; do
  [[ -e "$d" ]] && cp "$d" "$OUT/ClipLink-$VERSION-$ARCH.dmg"
done

# ไฟล์สำหรับ Tauri Updater
if [[ "$UPDATER" == "1" ]]; then
  for t in "$BUNDLE"/macos/*.app.tar.gz; do
    [[ -e "$t" ]] || continue
    cp "$t" "$OUT/ClipLink-$VERSION-$ARCH.app.tar.gz"
    cp "$t.sig" "$OUT/ClipLink-$VERSION-$ARCH.app.tar.gz.sig"
  done
fi

cp installer/uninstall.command "$OUT/ถอนการติดตั้ง ClipLink.command"
chmod +x "$OUT/ถอนการติดตั้ง ClipLink.command"

echo
echo "✅ เสร็จแล้ว ไฟล์อยู่ในโฟลเดอร์ dist/"
[[ "$UPDATER" == "1" ]] && echo "   (ถ้าปล่อยเองโดยไม่ใช้ GitHub Actions: รัน BASE_URL=… ./installer/make-latest-json.sh เพื่อสร้าง latest.json)"
ls -lh "$OUT"
if [[ -z "${INSTALLER_SIGN_ID:-}" ]]; then
  echo
  echo "หมายเหตุ: ตัวติดตั้งนี้ยังไม่ได้ sign ด้วย Developer ID"
  echo "เครื่องอื่นต้องคลิกขวาที่ไฟล์ .pkg → Open → Open ในครั้งแรก"
fi
