//! กุญแจประจำเครื่อง (X25519) เก็บใน macOS Keychain
//! ถ้าใช้ Keychain ไม่ได้ จะเก็บเป็นไฟล์ที่อ่านได้เฉพาะเจ้าของ (chmod 600) แทน
//!
//! กติกาสำคัญ: ห้ามสร้างกุญแจใหม่ทับของเดิมโดยไม่ตั้งใจ เพราะรหัสเครื่องจะเปลี่ยน
//! และทุกเครื่องที่จับคู่ไว้จะต้องจับคู่ใหม่หมด จึงหาตามลำดับ Keychain → ไฟล์ → สร้างใหม่
//! และสร้างใหม่ได้เฉพาะเมื่อแน่ใจว่ายังไม่เคยมีกุญแจ (Keychain ตอบว่าไม่มีรายการ และไม่มีไฟล์)

use crate::proto::{fingerprint, generate_keypair};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use std::path::Path;

const SERVICE: &str = "com.cliplink.app";
const ACCOUNT: &str = "device-key";
const FILE_NAME: &str = "identity.key";

pub struct Identity {
    pub private: Vec<u8>,
    #[allow(dead_code)]
    pub public: Vec<u8>,
    pub id: String,
    /// เก็บกุญแจไว้ที่ไหน (แสดงใน UI)
    pub storage: &'static str,
    /// กุญแจชั่วคราวในหน่วยความจำ ใช้เมื่ออ่านกุญแจเดิมไม่ได้ ไม่ได้บันทึกที่ไหน
    /// ระหว่างนี้ห้ามจับคู่ (ไม่งั้นการจับคู่จะใช้ไม่ได้หลังเปิดแอปใหม่)
    pub temporary: bool,
    /// ข้อความเตือนให้ผู้ใช้เห็น (ภาษาไทย)
    pub warning: Option<String>,
}

fn encode(private: &[u8], public: &[u8]) -> String {
    format!("{}:{}", B64.encode(private), B64.encode(public))
}

fn decode(s: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    let (a, b) = s.trim().split_once(':')?;
    let private = B64.decode(a).ok()?;
    let public = B64.decode(b).ok()?;
    (private.len() == 32 && public.len() == 32).then_some((private, public))
}

fn build(private: Vec<u8>, public: Vec<u8>, storage: &'static str) -> Identity {
    let id = fingerprint(&public);
    Identity {
        private,
        public,
        id,
        storage,
        temporary: false,
        warning: None,
    }
}

enum Keychain {
    Found(Vec<u8>, Vec<u8>),
    /// Keychain ตอบชัดเจนว่ายังไม่มีรายการนี้
    Missing,
    /// อ่านไม่ได้ (ผู้ใช้กด Deny, สิทธิ์ไม่ตรงหลังอัปเดต, ข้อมูลเสีย ฯลฯ) — ไม่รู้ว่ามีกุญแจเดิมหรือไม่
    Failed(String),
}

fn read_keychain() -> Keychain {
    let entry = match keyring::Entry::new(SERVICE, ACCOUNT) {
        Ok(e) => e,
        Err(e) => return Keychain::Failed(e.to_string()),
    };
    match entry.get_password() {
        Ok(s) => match decode(&s) {
            Some((p, q)) => Keychain::Found(p, q),
            None => Keychain::Failed("ข้อมูลกุญแจใน Keychain ไม่ถูกต้อง".into()),
        },
        Err(keyring::Error::NoEntry) => Keychain::Missing,
        Err(e) => Keychain::Failed(e.to_string()),
    }
}

fn write_keychain(private: &[u8], public: &[u8]) -> bool {
    keyring::Entry::new(SERVICE, ACCOUNT)
        .and_then(|e| e.set_password(&encode(private, public)))
        .is_ok()
}

/// เขียนไฟล์กุญแจแบบให้สิทธิ์ 600 ตั้งแต่ตอนสร้าง (ไม่มีช่วงที่คนอื่นอ่านได้)
fn write_file(file: &Path, private: &[u8], public: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(file).map_err(|e| e.to_string())?;
    f.write_all(encode(private, public).as_bytes())
        .map_err(|e| e.to_string())
}

pub fn load_or_create(config_dir: &Path) -> Result<Identity, String> {
    let file = config_dir.join(FILE_NAME);

    // 1) Keychain
    let keychain_err = match read_keychain() {
        Keychain::Found(p, q) => return Ok(build(p, q, "Keychain")),
        Keychain::Missing => None,
        Keychain::Failed(e) => Some(e),
    };

    // 2) ไฟล์ (กรณีเคยใช้ Keychain ไม่ได้ แล้วเก็บไว้ในไฟล์แทน)
    match std::fs::read_to_string(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return temporary(format!(
                "อ่านไฟล์กุญแจของเครื่องนี้ไม่ได้ ({}: {e}) ตอนนี้ใช้กุญแจชั่วคราว \
                 เครื่องที่จับคู่ไว้จะเชื่อมต่อไม่ได้ ให้ตรวจสิทธิ์ของไฟล์แล้วเปิด ClipLink ใหม่",
                file.display()
            ))
        }
        Ok(s) => match decode(&s) {
            Some((p, q)) => return Ok(build(p, q, "ไฟล์ (chmod 600)")),
            None => return temporary(format!(
                "ไฟล์กุญแจของเครื่องนี้เสียหาย ({}) ตอนนี้ใช้กุญแจชั่วคราว เครื่องที่จับคู่ไว้จะเชื่อมต่อไม่ได้ \
                 ถ้าต้องการเริ่มใหม่ ให้ลบไฟล์นั้นแล้วเปิด ClipLink ใหม่ จากนั้นจับคู่ทุกเครื่องอีกครั้ง",
                file.display()
            )),
        },
    }

    // 3) อ่าน Keychain ไม่ได้ และไม่มีไฟล์ → อาจมีกุญแจเดิมอยู่ใน Keychain ห้ามสร้างใหม่ทับ
    if let Some(e) = keychain_err {
        eprintln!("keychain read failed: {e}");
        return temporary(
            "เข้าถึงกุญแจเข้ารหัสใน Keychain ไม่ได้ (อาจกด “Deny” ไว้) ตอนนี้ใช้กุญแจชั่วคราว \
             เครื่องที่จับคู่ไว้จะเชื่อมต่อไม่ได้ ให้ออกจาก ClipLink แล้วเปิดใหม่ \
             เมื่อระบบถามให้ใส่รหัสผ่านของ Mac แล้วกด “Always Allow”"
                .to_string(),
        );
    }

    // 4) ยังไม่เคยมีกุญแจเลย → สร้างใหม่ เก็บใน Keychain ถ้าไม่ได้ค่อยเก็บเป็นไฟล์
    let (p, q) = generate_keypair()?;
    if write_keychain(&p, &q) {
        return Ok(build(p, q, "Keychain"));
    }
    std::fs::create_dir_all(config_dir).map_err(|e| e.to_string())?;
    write_file(&file, &p, &q).map_err(|e| format!("บันทึกกุญแจเข้ารหัสไม่สำเร็จ: {e}"))?;
    Ok(build(p, q, "ไฟล์ (chmod 600)"))
}

fn temporary(warning: String) -> Result<Identity, String> {
    let (p, q) = generate_keypair()?;
    Ok(Identity {
        temporary: true,
        warning: Some(warning),
        ..build(p, q, "ชั่วคราว (ยังไม่ได้บันทึก)")
    })
}
