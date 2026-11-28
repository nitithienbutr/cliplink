#!/usr/bin/env bash
# เปลี่ยนเลขเวอร์ชันใน tauri.conf.json และ Cargo.toml พร้อมกัน
#   ./installer/bump-version.sh 0.3.1
set -euo pipefail
cd "$(dirname "$0")/.."
V="${1:-}"
[[ "$V" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "วิธีใช้: $0 X.Y.Z"; exit 1; }
python3 - "$V" <<'PY'
import json, re, sys
v = sys.argv[1]
p = "src-tauri/tauri.conf.json"
c = json.load(open(p, encoding="utf-8")); c["version"] = v
json.dump(c, open(p, "w", encoding="utf-8"), ensure_ascii=False, indent=2); open(p, "a").write("\n")
p = "src-tauri/Cargo.toml"
s = open(p, encoding="utf-8").read()
s = re.sub(r'(?m)^version = "[^"]+"', f'version = "{v}"', s, count=1)
open(p, "w", encoding="utf-8").write(s)
PY
mkdir -p release-notes
[[ -f "release-notes/v$V.md" ]] || printf -- "- \n" > "release-notes/v$V.md"
echo "✅ เวอร์ชัน $V — เขียนสิ่งที่เปลี่ยนใน release-notes/v$V.md แล้วรัน:"
echo "   git commit -am \"v$V\" && git tag v$V && git push && git push --tags"
