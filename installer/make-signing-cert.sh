#!/usr/bin/env bash
# สร้างใบรับรอง self-signed สำหรับ sign แอป ClipLink (ทำครั้งเดียว)
#
# ทำไมต้องมี: ถ้า sign แบบ ad-hoc ลายเซ็นจะเปลี่ยนทุกครั้งที่ build ทำให้ macOS ถามรหัสผ่าน
# Keychain (และ Firewall) ใหม่ทุกครั้งที่อัปเดต ถ้า sign ด้วยใบรับรองเดิมตลอด macOS จะจำได้ว่าเป็นแอปเดิม
# (Gatekeeper ยังเตือนตอนติดตั้งครั้งแรกเหมือนเดิม ถ้าไม่อยากให้เตือนต้องใช้ Apple Developer ID)
#
# วิธีใช้ (บน Mac ที่ล็อกอิน gh ด้วยบัญชีที่มีสิทธิ์ใน repo แล้ว):
#   ./installer/make-signing-cert.sh
#
# ผลลัพธ์:
#   ~/.tauri/cliplink-codesign.p12        ใบรับรอง + กุญแจลับ
#   ~/.tauri/cliplink-codesign.password   รหัสผ่านของไฟล์ .p12
#   และ (ถ้าตอบ y) ตั้ง GitHub Secrets ให้: APPLE_CERTIFICATE, APPLE_CERTIFICATE_PASSWORD, APPLE_SIGNING_IDENTITY
#
# สำรองทั้งสองไฟล์ไว้ใน password manager — ถ้าหาย ต้องสร้างใหม่ และผู้ใช้ทุกคนจะถูกถามรหัสผ่าน Keychain อีกหนึ่งครั้ง
set -euo pipefail

NAME="ClipLink Self-Signed"
DIR="$HOME/.tauri"
P12="$DIR/cliplink-codesign.p12"
PWFILE="$DIR/cliplink-codesign.password"
OPENSSL=/usr/bin/openssl   # LibreSSL ของ macOS: ได้ไฟล์ .p12 แบบที่ `security import` อ่านได้แน่นอน

if [[ -e "$P12" || -e "$PWFILE" ]]; then
  echo "มีใบรับรองอยู่แล้วที่ $P12"
  echo "ไม่สร้างใหม่ทับ เพราะถ้าใบรับรองเปลี่ยน ผู้ใช้ทุกคนจะถูกถามรหัสผ่าน Keychain อีกครั้ง"
  echo "ถ้าต้องการสร้างใหม่จริง ๆ ให้ย้ายสองไฟล์นั้นออกไปก่อน"
  exit 1
fi

WORK="$(mktemp -d)"
TEST_KC="$WORK/test.keychain-db"
cleanup() {
  security delete-keychain "$TEST_KC" >/dev/null 2>&1 || true
  rm -rf "$WORK"
}
trap cleanup EXIT

mkdir -p "$DIR"
chmod 700 "$DIR"

echo "▶ กำลังสร้างใบรับรอง \"$NAME\" (อายุ 20 ปี)…"
cat > "$WORK/cert.cnf" <<EOF
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = $NAME
[ext]
basicConstraints = critical, CA:false
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
subjectKeyIdentifier = hash
EOF
"$OPENSSL" req -x509 -newkey rsa:2048 -nodes -sha256 -days 7300 \
  -config "$WORK/cert.cnf" -keyout "$WORK/key.pem" -out "$WORK/cert.pem" 2>/dev/null

PW="$("$OPENSSL" rand -base64 24)"
(umask 077
 "$OPENSSL" pkcs12 -export -inkey "$WORK/key.pem" -in "$WORK/cert.pem" \
   -name "$NAME" -out "$P12" -passout "pass:$PW"
 printf '%s' "$PW" > "$PWFILE")   # ไม่มีขึ้นบรรทัดใหม่ท้ายไฟล์ จะได้ copy ไปวางเป็น secret ได้ตรง ๆ

echo "▶ กำลังตรวจว่า macOS อ่านใบรับรองนี้ได้ (ใน keychain ชั่วคราว ไม่แตะ keychain ของคุณ)…"
KC_PW="$(uuidgen)"
security create-keychain -p "$KC_PW" "$TEST_KC"
security unlock-keychain -p "$KC_PW" "$TEST_KC"
security import "$P12" -k "$TEST_KC" -P "$PW" -T /usr/bin/codesign >/dev/null
if ! security find-identity -p codesigning "$TEST_KC" | grep -q "\"$NAME\""; then
  echo "❌ ไม่พบใบรับรองสำหรับ sign โค้ดในไฟล์ที่สร้าง — ลบ $P12 กับ $PWFILE แล้วลองใหม่"
  exit 1
fi
echo "  ✓ ใช้ sign โค้ดได้ (macOS จะขึ้นว่า not trusted ซึ่งเป็นปกติของใบรับรอง self-signed)"

echo
echo "✅ สร้างเสร็จแล้ว"
echo "   $P12"
echo "   $PWFILE"
echo "   → สำรองทั้งสองไฟล์ไว้ใน password manager"
echo

if command -v gh >/dev/null && gh auth status >/dev/null 2>&1; then
  read -r -p "ตั้ง GitHub Secrets ใน repo นี้ให้เลยไหม? (y/N) " ans
  if [[ "$ans" =~ ^[Yy]$ ]]; then
    cd "$(dirname "$0")/.."
    base64 -i "$P12" | gh secret set APPLE_CERTIFICATE
    gh secret set APPLE_CERTIFICATE_PASSWORD < "$PWFILE"
    printf '%s' "$NAME" | gh secret set APPLE_SIGNING_IDENTITY
    echo "✅ ตั้ง APPLE_CERTIFICATE, APPLE_CERTIFICATE_PASSWORD, APPLE_SIGNING_IDENTITY แล้ว"
    exit 0
  fi
fi
echo "ตั้งเองได้ที่ repo → Settings → Secrets and variables → Actions → New repository secret"
echo "  APPLE_CERTIFICATE          = ผลของคำสั่ง: base64 -i \"$P12\" | pbcopy   (แล้ววาง)"
echo "  APPLE_CERTIFICATE_PASSWORD = เนื้อหาในไฟล์ $PWFILE"
echo "  APPLE_SIGNING_IDENTITY     = $NAME"
