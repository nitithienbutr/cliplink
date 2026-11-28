#!/usr/bin/env bash
# สร้างกุญแจสำหรับ sign ไฟล์อัปเดต (ทำครั้งเดียว) แล้วพาไปใส่ใน GitHub
# ต้องมี Node.js (https://nodejs.org) หรือ Rust + Tauri CLI อย่างใดอย่างหนึ่ง
#   ./installer/setup-updater.sh
set -euo pipefail

KEY="$HOME/.tauri/cliplink.key"
mkdir -p "$HOME/.tauri"

if [[ -f "$KEY" ]]; then
  echo "▶ มีกุญแจอยู่แล้วที่ $KEY — จะใช้กุญแจเดิม (ห้ามสร้างใหม่ ถ้าเคยปล่อยเวอร์ชันไปแล้ว)"
else
  echo "▶ กำลังสร้างกุญแจ ระบบจะให้ตั้งรหัสผ่าน 2 ครั้ง — จดรหัสผ่านไว้ให้ดี"
  if command -v cargo >/dev/null && cargo tauri --version >/dev/null 2>&1; then
    cargo tauri signer generate -w "$KEY"
  elif command -v npx >/dev/null; then
    npx --yes @tauri-apps/cli@^2 signer generate -w "$KEY"
  else
    echo "❌ ไม่พบ Node.js — ดาวน์โหลดตัวติดตั้งแบบ LTS จาก https://nodejs.org แล้วรันสคริปต์นี้อีกครั้ง"
    exit 1
  fi
  chmod 600 "$KEY"
fi

echo
echo "════════ ขั้นที่ 1: Public key → GitHub Variable ════════"
echo "ไปที่ repo บน GitHub → Settings → Secrets and variables → Actions → แท็บ Variables → New repository variable"
echo "  Name : UPDATER_PUBKEY"
echo "  Value: (คัดลอกให้แล้ว กด ⌘V วางได้เลย)"
pbcopy < "$KEY.pub"
read -r -p "ใส่เสร็จแล้วกด Enter เพื่อไปขั้นต่อไป…"

echo
echo "════════ ขั้นที่ 2: Private key → GitHub Secret ════════"
echo "แท็บ Secrets → New repository secret"
echo "  Name : TAURI_SIGNING_PRIVATE_KEY"
echo "  Value: (คัดลอกให้แล้ว กด ⌘V วางได้เลย)"
pbcopy < "$KEY"
read -r -p "ใส่เสร็จแล้วกด Enter เพื่อไปขั้นต่อไป…"
echo -n "" | pbcopy   # ล้าง private key ออกจาก clipboard

echo
echo "════════ ขั้นที่ 3: รหัสผ่านของกุญแจ → GitHub Secret ════════"
echo "New repository secret"
echo "  Name : TAURI_SIGNING_PRIVATE_KEY_PASSWORD"
echo "  Value: รหัสผ่านที่ตั้งตอนสร้างกุญแจ"
read -r -p "ใส่เสร็จแล้วกด Enter…"

cat <<MSG

✅ เรียบร้อย
⚠️  สำรองไฟล์ $KEY และรหัสผ่านไว้ใน password manager
   ถ้ากุญแจหาย จะส่งอัปเดตให้เครื่องที่ติดตั้งไปแล้วไม่ได้อีก
   ถ้ากุญแจรั่ว คนอื่นจะส่งโปรแกรมปลอมเข้าเครื่องผู้ใช้ได้
MSG
