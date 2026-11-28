//! การตั้งค่าและรายการเครื่องที่จับคู่ไว้ (เก็บเป็น JSON ในโฟลเดอร์ config ของแอป)
//! กุญแจส่วนตัวไม่ได้อยู่ในไฟล์นี้ — ดู identity.rs

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    #[default]
    Both,
    Send,
    Receive,
}

impl Direction {
    pub fn can_send(self) -> bool {
        matches!(self, Direction::Both | Direction::Send)
    }
    pub fn can_receive(self) -> bool {
        matches!(self, Direction::Both | Direction::Receive)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SendMode {
    /// ส่งเมื่อกดปุ่มลัด
    Hotkey,
    /// ส่งอัตโนมัติทุกครั้งที่ copy
    Auto,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Settings {
    pub device_name: String,
    pub port: u16,
    pub hotkey: String,
    pub mode: SendMode,
    /// ล้าง clipboard ที่ได้รับหลังกี่วินาที (0 = ไม่ล้าง)
    pub clear_after_secs: u64,
    /// ทำเครื่องหมายข้อความที่ได้รับว่าเป็นข้อมูลลับ (ไม่เข้าประวัติ clipboard)
    pub conceal: bool,
    /// โหมดอัตโนมัติ: ไม่ส่งสิ่งที่ password manager ทำเครื่องหมายว่าเป็นความลับ
    pub skip_concealed: bool,
    pub master: bool,
    /// ผ่านตัวช่วยตั้งค่าครั้งแรกแล้วหรือยัง
    pub onboarded: bool,
    /// ดาวน์โหลดเวอร์ชันใหม่ไว้เบื้องหลังอัตโนมัติ
    pub auto_update: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            device_name: default_device_name(),
            port: 47800,
            hotkey: "Control+Shift+C".into(),
            mode: SendMode::Hotkey,
            clear_after_secs: 60,
            conceal: true,
            skip_concealed: true,
            master: true,
            onboarded: false,
            auto_update: true,
        }
    }
}

fn default_true() -> bool {
    true
}

/// ฟิลด์ที่เพิ่มใหม่ในอนาคตต้องมี `#[serde(default)]` เสมอ
/// ไม่งั้น config ของผู้ใช้เดิมจะโหลดไม่ได้
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    /// public key (base64) ที่ได้ตอนจับคู่ ใช้ยืนยันตัวตนทุกครั้งที่เชื่อมต่อ
    pub pubkey: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub direction: Direction,
    #[serde(default)]
    pub paired_at: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Store {
    pub settings: Settings,
    pub peers: Vec<Peer>,
}

impl Store {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("config.json")
    }

    /// โหลดการตั้งค่า คืนค่า (store, ข้อความเตือน)
    /// ถ้ามีไฟล์แต่อ่านไม่ได้ จะย้ายไฟล์เดิมไปเป็น config.json.broken-<เวลา> ก่อน
    /// แล้วเริ่มด้วยค่าเริ่มต้น เพื่อไม่ให้การบันทึกครั้งถัดไปเขียนทับรายการเครื่องของผู้ใช้
    pub fn load(dir: &Path) -> (Store, Option<String>) {
        let path = Self::path(dir);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Store::default(), None),
            Err(e) => {
                eprintln!("config read failed: {e}");
                return (Store::default(), Some(Self::set_aside(dir, "อ่านไฟล์การตั้งค่าไม่ได้")));
            }
        };
        match serde_json::from_slice(&bytes) {
            Ok(store) => (store, None),
            Err(e) => {
                eprintln!("config parse failed: {e}");
                (Store::default(), Some(Self::set_aside(dir, "ไฟล์การตั้งค่าเสียหาย")))
            }
        }
    }

    /// ย้ายไฟล์ config ที่ใช้ไม่ได้ไปเก็บสำรอง แล้วคืนข้อความเตือนสำหรับผู้ใช้
    fn set_aside(dir: &Path, what: &str) -> String {
        let path = Self::path(dir);
        let backup = dir.join(format!("config.json.broken-{}", now_secs()));
        match fs::rename(&path, &backup) {
            Ok(()) => format!(
                "{what} จึงเริ่มด้วยค่าเริ่มต้น (อาจต้องจับคู่เครื่องใหม่) ไฟล์เดิมเก็บสำรองไว้ที่ {}",
                backup.display()
            ),
            Err(_) => format!(
                "{what} จึงเริ่มด้วยค่าเริ่มต้น (อาจต้องจับคู่เครื่องใหม่) ให้ตรวจสิทธิ์ของไฟล์ {}",
                path.display()
            ),
        }
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let tmp = dir.join("config.json.tmp");
        let data = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        fs::write(&tmp, data).map_err(|e| e.to_string())?;
        fs::rename(&tmp, Self::path(dir)).map_err(|e| e.to_string())
    }

    pub fn peer(&self, id: &str) -> Option<&Peer> {
        self.peers.iter().find(|p| p.id == id)
    }

    pub fn peer_mut(&mut self, id: &str) -> Option<&mut Peer> {
        self.peers.iter_mut().find(|p| p.id == id)
    }
}

pub fn default_device_name() -> String {
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("scutil")
            .args(["--get", "ComputerName"])
            .output()
        {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    std::process::Command::new("hostname")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "My Computer".into())
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cliplink-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn missing_config_loads_defaults_without_warning() {
        let d = temp_dir("missing");
        let (store, warn) = Store::load(&d);
        assert!(store.peers.is_empty());
        assert!(warn.is_none());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn broken_config_is_kept_aside_not_overwritten() {
        let d = temp_dir("broken");
        fs::write(Store::path(&d), b"{ not json").unwrap();
        let (store, warn) = Store::load(&d);
        assert!(store.peers.is_empty());
        assert!(warn.is_some());
        assert!(!Store::path(&d).exists(), "ไฟล์เสียต้องถูกย้ายออกไป");
        let backups: Vec<_> = fs::read_dir(&d)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("config.json.broken-"))
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read(backups[0].path()).unwrap(), b"{ not json");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn peer_without_optional_fields_still_parses() {
        let json = r#"{"peers":[{"id":"abc","name":"Mac","host":"10.0.0.2","port":47800,"pubkey":"k"}]}"#;
        let store: Store = serde_json::from_str(json).unwrap();
        let p = &store.peers[0];
        assert!(p.enabled);
        assert_eq!(p.direction, Direction::Both);
        assert_eq!(p.paired_at, 0);
    }
}
