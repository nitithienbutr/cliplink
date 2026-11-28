#!/usr/bin/env bash
# สร้าง latest.json สำหรับ Tauri Updater จากไฟล์ใน dist/
#   BASE_URL=https://…/download/v0.3.0 ./installer/make-latest-json.sh
# BASE_URL = ที่อยู่โฟลเดอร์ที่จะอัปโหลดไฟล์ .app.tar.gz ไปไว้
set -euo pipefail
cd "$(dirname "$0")/.."
: "${BASE_URL:?ต้องกำหนด BASE_URL}"
VERSION="$(python3 -c 'import json;print(json.load(open("src-tauri/tauri.conf.json"))["version"])')"
NOTES_FILE="${NOTES_FILE:-release-notes/v$VERSION.md}"

shopt -s nullglob
TARS=(dist/ClipLink-"$VERSION"-*.app.tar.gz)
[[ ${#TARS[@]} -gt 0 ]] || { echo "ไม่พบไฟล์อัปเดต dist/ClipLink-$VERSION-*.app.tar.gz (build พร้อม signing key แล้วหรือยัง?)"; exit 1; }

python3 - "$VERSION" "$BASE_URL" "$NOTES_FILE" "${TARS[@]}" <<'PY'
import json, os, sys, datetime
version, base, notes_file, *tars = sys.argv[1:]
notes = open(notes_file, encoding="utf-8").read().strip() if os.path.exists(notes_file) else ""
platforms = {}
for t in tars:
    arch = t.rsplit("-", 1)[1].removesuffix(".app.tar.gz")
    sig = open(t + ".sig").read().strip()
    entry = {"signature": sig, "url": f"{base.rstrip('/')}/{os.path.basename(t)}"}
    keys = {"universal": ["darwin-aarch64", "darwin-x86_64"], "arm64": ["darwin-aarch64"], "x86_64": ["darwin-x86_64"]}.get(arch, [])
    for k in keys:
        platforms[k] = entry
data = {
    "version": version,
    "notes": notes,
    "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "platforms": platforms,
}
json.dump(data, open("dist/latest.json", "w", encoding="utf-8"), ensure_ascii=False, indent=2)
print("✅ dist/latest.json:", ", ".join(platforms))
PY
