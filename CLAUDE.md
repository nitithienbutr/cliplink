# CLAUDE.md — ClipLink

คู่มือสำหรับ Claude Code ในการทำงานกับ repo นี้ อ่านให้ครบก่อนแก้โค้ด

## โปรเจกต์นี้คืออะไร

ClipLink คือแอป menu bar บน macOS (Tauri v2 + Rust + HTML/JS ล้วน) สำหรับส่ง clipboard
ระหว่างเครื่องใน LAN แบบเข้ารหัส end-to-end ข้อมูลไม่ผ่าน cloud ผู้ใช้จับคู่เครื่องครั้งเดียว
แล้วกดปุ่มลัด (ค่าเริ่มต้น ⌃⇧C) เพื่อส่ง หรือตั้งให้ส่งอัตโนมัติทุกครั้งที่ copy

- ตอนนี้รองรับ **Mac ↔ Mac** เท่านั้น (macOS 11+) ส่วน Windows/Linux อยู่ในแผน
- ผู้ใช้ส่วนใหญ่ส่ง **รหัสผ่าน** ผ่านแอปนี้ ความปลอดภัยต้องมาก่อนความสะดวกเสมอ
- UI และข้อความทั้งหมดที่ผู้ใช้เห็นเป็น **ภาษาไทย**

## สภาพแวดล้อมการ build (สำคัญ)

- **เจ้าของ repo ไม่ได้ติดตั้ง Rust บนเครื่อง** การ build ทั้งหมดเกิดบน GitHub Actions
  (`.github/workflows/release.yml`) อย่าสั่งให้ผู้ใช้ติดตั้ง Rust, Python หรือ Xcode
  เว้นแต่ผู้ใช้ขอเอง
- ถ้าเครื่องนี้ไม่มี `cargo` ให้ตรวจความถูกต้องของโค้ดด้วยการอ่านอย่างละเอียด แล้วสั่ง build ทดสอบบน GitHub:
  ```bash
  gh workflow run "Build & Release" -f mode=build-only
  gh run watch                    # รอจนเสร็จ
  gh run view --log-failed        # ถ้าพัง อ่าน error แล้วแก้
  ```
  ไฟล์ .pkg ที่ build ได้อยู่ใน Artifacts ของ run นั้น (`gh run download`)
- ถ้าเครื่องนี้มี `cargo`:
  ```bash
  cd src-tauri && cargo check && cargo test --lib   # ต้องผ่านก่อน commit
  cargo tauri dev                                   # รันจากโฟลเดอร์ root ของ repo
  ```
- ตรวจไฟล์ JS ด้วย `node --check src/main.js` และสคริปต์ shell ด้วย `shellcheck -S warning`
  (ถ้ามี) ก่อน commit

## การปล่อยเวอร์ชัน

- ปล่อยผ่าน workflow เท่านั้น:
  `gh workflow run "Build & Release" -f mode=release -f version=X.Y.Z -f notes="ข้อ 1 | ข้อ 2"`
  workflow จะแก้เลขเวอร์ชันใน `tauri.conf.json` + `Cargo.toml` สร้าง tag build sign
  แล้วอัปโหลดขึ้น Releases พร้อม `latest.json` ให้เอง **อย่าแก้เลขเวอร์ชันหรือสร้าง tag ด้วยมือ**
- เลขเวอร์ชันใช้ semver: แก้บั๊ก = patch, เพิ่มฟีเจอร์ = minor
- notes เขียนเป็นภาษาไทย สั้น ๆ ในมุมมองผู้ใช้ เพราะข้อความนี้จะแสดงในหน้าต่างอัปเดตของผู้ใช้
- **ห้ามปล่อยโหมด release โดยที่ผู้ใช้ไม่ได้สั่ง** ให้ใช้ build-only สำหรับทดสอบ

## ห้ามทำ

- ห้ามสร้าง แก้ แสดง หรือ commit กุญแจอัปเดต (`~/.tauri/cliplink.key`) และห้ามรัน
  `installer/setup-updater.sh` เพื่อสร้างกุญแจใหม่ ถ้ากุญแจเปลี่ยน เครื่องที่ติดตั้งไปแล้วจะอัปเดตไม่ได้อีก
- ห้ามสร้าง แก้ แสดง หรือ commit ใบรับรองสำหรับ sign แอป (`~/.tauri/cliplink-codesign.p12` และไฟล์ `.password`)
  และห้ามรัน `installer/make-signing-cert.sh` แทนผู้ใช้ เว้นแต่ผู้ใช้สั่งเอง (สร้างแล้วเมื่อ 2026-11-30) ถ้าใบรับรองเปลี่ยน ผู้ใช้ทุกคนจะถูกถามรหัสผ่าน Keychain อีกครั้ง
- ห้ามแก้ keychain search list ของผู้ใช้ (`security list-keychains -s`) ระหว่างทดสอบบนเครื่อง
- ห้ามแก้ค่า `plugins.updater` ใน `src-tauri/tauri.conf.json` เพราะ workflow ใส่ pubkey/endpoint ให้ตอน build
  (ค่าในไฟล์เป็น placeholder โดยตั้งใจ)
- ห้ามเปลี่ยน `identifier` (`com.cliplink.app`) เพราะจะทำให้การตั้งค่า Keychain และการอัปเดตของผู้ใช้เดิมหาย
- ห้ามบันทึกเนื้อหา clipboard ลง log, ไฟล์, console หรือ activity ใด ๆ ให้บันทึกได้แค่จำนวนตัวอักษร
- ห้ามลดความปลอดภัยของโปรโตคอล เช่น ข้ามการตรวจ public key ของปลายทาง, รับข้อความจากเครื่องที่ไม่ได้จับคู่
  หรือส่งข้อมูลแบบไม่เข้ารหัส
- ห้ามเพิ่ม dependency ที่ส่งข้อมูลออกนอกเครื่อง (analytics, telemetry, crash reporting)
- ห้าม `git push --force` และห้ามลบ tag/release ที่ปล่อยไปแล้ว

## โครงสร้างโค้ด

```
src/                      หน้า UI: index.html, styles.css, main.js (ไม่มี bundler/npm)
                          เรียก backend ผ่าน window.__TAURI__.core.invoke
src-tauri/src/
  lib.rs                  สถานะแอป, TCP server, ส่ง/รับ, จับคู่, ping loop, auto-send loop,
                          mDNS, ปุ่มลัด, เมนู tray, คำสั่ง #[tauri::command] ทั้งหมด
  proto.rs                โปรโตคอล: Noise_XX_25519_ChaChaPoly_SHA256, เฟรม, Msg, รหัสยืนยัน 6 หลัก (มี unit test)
  update.rs               Tauri Updater: ตรวจ/ดาวน์โหลด/ติดตั้ง, เทียบเวอร์ชัน
  clip.rs                 clipboard: macOS ใช้ NSPasteboard (objc2), OS อื่นใช้ arboard
  identity.rs             กุญแจประจำเครื่อง X25519 ใน Keychain (fallback ไฟล์ chmod 600)
  config.rs               Settings + รายการ Peer → ~/Library/Application Support/com.cliplink.app/config.json
src-tauri/tauri.conf.json, Info.plist, capabilities/, icons/, dmg/
installer/                สร้าง .pkg/.dmg, pre/postinstall, ตัวถอนการติดตั้ง, สคริปต์เวอร์ชัน/latest.json
release-notes/vX.Y.Z.md   สิ่งที่เปลี่ยนในแต่ละเวอร์ชัน
.github/workflows/release.yml   build/ปล่อยเวอร์ชัน
```

## กติกาของโค้ด

### โปรโตคอลและความเข้ากันได้
- เครื่องผู้ใช้อัปเดตไม่พร้อมกัน เวอร์ชันใหม่**ต้องคุยกับเวอร์ชันเก่าได้เสมอ**
- เพิ่มฟิลด์ใน `Msg` ได้ แต่ต้องใส่ `#[serde(default)]` และห้ามลบหรือเปลี่ยนชื่อฟิลด์เดิม
- ถ้าเปลี่ยนจนเวอร์ชันเก่าคุยด้วยไม่ได้ ให้เพิ่ม `PROTO_VERSION` ใน `proto.rs`
  และเพิ่ม test แบบ `hello_from_old_version_still_parses`
- พอร์ตเริ่มต้น 47800/TCP, mDNS `_cliplink._tcp` ห้ามเปลี่ยน

### Rust
- เก็บ lock (`App::with`, `Mutex`) ให้สั้นที่สุด และห้ามถือ lock ข้าม `.await`
- งาน async ใช้ `tauri::async_runtime::spawn`
- ทุกครั้งที่สถานะเปลี่ยน เรียก `notify(&h)` (แจ้ง UI ด้วย event `state-changed` + สร้างเมนู tray ใหม่)
- ใช้ `app.log(kind, peer, text)` สำหรับกิจกรรมที่ผู้ใช้เห็น (kind: sent / received / error / info)
- error ที่ผู้ใช้เห็นต้องเป็นภาษาไทยที่บอกสาเหตุและทางแก้ ไม่ใช่ข้อความดิบจากไลบรารีอย่างเดียว
- โค้ดเฉพาะ macOS ใส่ `#[cfg(target_os = "macos")]` และต้องมี fallback ให้ OS อื่นคอมไพล์ผ่าน
  (CI และ `cargo check` บน Linux ต้องผ่าน)
- คำสั่งใหม่ต้องเพิ่มใน `tauri::generate_handler![...]` ใน `run()`

### UI (src/)
- JS ล้วน ไม่ใช้ framework ไม่ใช้ npm ไม่ใช้ inline event handler (ติด CSP) ให้ใช้ `addEventListener`
- ข้อความจาก backend ต้องผ่าน `esc()` ก่อนใส่ `innerHTML` ทุกครั้ง
- ห้ามใช้ `alert/confirm/prompt` (WKWebView ไม่รองรับ) ให้ใช้ modal ใน index.html
- รองรับ dark mode ผ่าน CSS variables ใน `:root` ห้ามใส่สีตรง ๆ
- ภาษาไทย: สุภาพ กระชับ ใช้ศัพท์เดิมให้สม่ำเสมอ (จับคู่, เครื่อง, ปุ่มลัด, ส่ง, รับ, clipboard, menu bar)

### การตั้งค่า (config.rs)
- ฟิลด์ใหม่ใน `Settings` ต้องมีค่าเริ่มต้นใน `impl Default` (struct ใช้ `#[serde(default)]` อยู่แล้ว)
  เพื่อให้ config ของผู้ใช้เดิมยังโหลดได้
- ถ้าเพิ่มตัวเลือกที่ผู้ใช้ควรตั้งตั้งแต่แรก ให้พิจารณาเพิ่มในตัวช่วยตั้งค่า (wizard ใน index.html + main.js) ด้วย

## รูปแบบการทำงานที่ต้องการ

1. อ่านโค้ดส่วนที่เกี่ยวข้องก่อนแก้ และแก้เฉพาะส่วนที่จำเป็น
2. แก้เสร็จ: รัน `cargo check` + `cargo test --lib` (ถ้ามี cargo), `node --check src/main.js`
3. ถ้าแก้ Rust แต่เครื่องไม่มี cargo ให้ commit ไว้ใน branch แล้วสั่ง build-only บน GitHub เพื่อตรวจ
   ก่อน merge เข้า main
4. commit message สั้น ๆ ภาษาไทยหรืออังกฤษ บอกว่าเปลี่ยนอะไร
5. สรุปให้ผู้ใช้เป็นภาษาไทยว่าแก้อะไร ทดสอบอะไรไปแล้ว และอะไรที่ยังต้องลองบน Mac จริง
   (เช่น clipboard, ปุ่มลัด, สิทธิ์ของ macOS ที่ทดสอบใน CI ไม่ได้)
6. ถ้าเปลี่ยนพฤติกรรมที่ผู้ใช้เห็น ให้อัปเดต README.md ด้วย

## ปัญหาที่เคยเจอ

- ปุ่มลัดไม่ทำงานเพราะข้อความ "กดปุ่มที่ต้องการ…" ถูกบันทึกเป็นปุ่มลัด แก้แล้วใน v0.2.1
  (`validHotkey()` + `cancelRecording()` ใน main.js, revert ปุ่มเดิมใน `update_settings`)
- Finder ซ่อน `.github` และ `.gitignore` ถ้าผู้ใช้ copy ไฟล์ด้วย Finder ให้เตือนเรื่อง ⌘⇧.
- ตัวติดตั้ง .pkg ต้อง `chown` แอปให้ผู้ใช้ (ทำใน postinstall) ไม่งั้น updater ต้องขอรหัสผ่านผู้ดูแล
