//! การตั้งค่าและรายการเครื่องที่จับคู่ไว้ (เก็บเป็น JSON ในโฟลเดอร์ config ของแอป)
//! กุญแจส่วนตัวไม่ได้อยู่ในไฟล์นี้ — ดู identity.rs

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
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

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    /// public key (base64) ที่ได้ตอนจับคู่ ใช้ยืนยันตัวตนทุกครั้งที่เชื่อมต่อ
    pub pubkey: String,
    pub enabled: bool,
    pub direction: Direction,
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

    pub fn load(dir: &Path) -> Store {
        fs::read(Self::path(dir))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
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
