#!/bin/bash
# ถอนการติดตั้ง ClipLink — ดับเบิลคลิกไฟล์นี้ใน Finder
APP="/Applications/ClipLink.app"
echo "════════════════════════════════════"
echo "  ถอนการติดตั้ง ClipLink"
echo "════════════════════════════════════"
read -r -p "ต้องการถอนการติดตั้ง ClipLink ใช่ไหม? (y/N) " ans
[[ "$ans" =~ ^[Yy]$ ]] || { echo "ยกเลิกแล้ว"; exit 0; }

pkill -f "$APP/Contents/MacOS/" 2>/dev/null && sleep 1

# เลิกเปิดอัตโนมัติตอน login
for f in "$HOME/Library/LaunchAgents/ClipLink.plist" "$HOME"/Library/LaunchAgents/*cliplink*.plist; do
  [[ -e "$f" ]] || continue
  launchctl bootout "gui/$(id -u)" "$f" 2>/dev/null
  rm -f "$f"
done

if [[ -d "$APP" ]]; then
  rm -rf "$APP" 2>/dev/null || { echo "ต้องใช้รหัสผ่านของ Mac เพื่อลบแอป"; sudo rm -rf "$APP"; }
fi
if pkgutil --pkgs | grep -qx com.cliplink.app; then
  sudo pkgutil --forget com.cliplink.app >/dev/null 2>&1
fi

read -r -p "ลบการตั้งค่า รายการเครื่องที่จับคู่ และกุญแจเข้ารหัสด้วยไหม? (y/N) " ans2
if [[ "$ans2" =~ ^[Yy]$ ]]; then
  rm -rf "$HOME/Library/Application Support/com.cliplink.app" \
         "$HOME/Library/Caches/com.cliplink.app" \
         "$HOME/Library/WebKit/com.cliplink.app" \
         "$HOME/Library/Preferences/com.cliplink.app.plist"
  security delete-generic-password -s com.cliplink.app -a device-key >/dev/null 2>&1
  echo "ลบการตั้งค่าแล้ว"
fi
echo "✅ ถอนการติดตั้ง ClipLink เรียบร้อย"
