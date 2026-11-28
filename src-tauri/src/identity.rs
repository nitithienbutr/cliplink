//! กุญแจประจำเครื่อง (X25519) เก็บใน macOS Keychain
//! ถ้าใช้ Keychain ไม่ได้ จะเก็บเป็นไฟล์ที่อ่านได้เฉพาะเจ้าของ (chmod 600) แทน

use crate::proto::{fingerprint, generate_keypair};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use std::path::Path;

const SERVICE: &str = "com.cliplink.app";
const ACCOUNT: &str = "device-key";

pub struct Identity {
    pub private: Vec<u8>,
    #[allow(dead_code)]
    pub public: Vec<u8>,
    pub id: String,
    /// เก็บกุญแจไว้ที่ไหน (แสดงใน UI)
    pub storage: &'static str,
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
    }
}

pub fn load_or_create(config_dir: &Path) -> Result<Identity, String> {
    // 1) Keychain
    if let Ok(entry) = keyring::Entry::new(SERVICE, ACCOUNT) {
        match entry.get_password() {
            Ok(s) => {
                if let Some((p, q)) = decode(&s) {
                    return Ok(build(p, q, "Keychain"));
                }
            }
            Err(keyring::Error::NoEntry) => {
                let (p, q) = generate_keypair()?;
                if entry.set_password(&encode(&p, &q)).is_ok() {
                    return Ok(build(p, q, "Keychain"));
                }
            }
            Err(_) => {}
        }
    }
    // 2) ไฟล์ fallback
    let file = config_dir.join("identity.key");
    if let Ok(s) = std::fs::read_to_string(&file) {
        if let Some((p, q)) = decode(&s) {
            return Ok(build(p, q, "ไฟล์ (chmod 600)"));
        }
    }
    let (p, q) = generate_keypair()?;
    std::fs::create_dir_all(config_dir).map_err(|e| e.to_string())?;
    std::fs::write(&file, encode(&p, &q)).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600));
    }
    Ok(build(p, q, "ไฟล์ (chmod 600)"))
}
