//! ระบบอัปเดตอัตโนมัติ (Tauri Updater)
//!
//! - เช็ก `latest.json` จาก endpoint ใน tauri.conf.json ตอนเปิดแอป และทุก 12 ชั่วโมง
//! - ถ้าเปิด "ดาวน์โหลดอัปเดตอัตโนมัติ" จะโหลดไว้เบื้องหลัง แล้วรอผู้ใช้กด "อัปเดตและเปิดใหม่"
//!   (หรือติดตั้งตอนสั่ง "ออก" จาก menu bar)
//! - ไฟล์อัปเดตต้องมีลายเซ็นตรงกับ public key ที่ฝังในแอป ไม่งั้นจะไม่ติดตั้ง

use crate::{notify, Shared};
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::{Update, UpdaterExt};

const FIRST_CHECK_AFTER: Duration = Duration::from_secs(20);
const CHECK_EVERY: Duration = Duration::from_secs(12 * 60 * 60);

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// ยังไม่ได้ใส่ public key / endpoint ใน tauri.conf.json
    Disabled,
    Idle,
    Checking,
    Uptodate,
    Available,
    Downloading,
    Ready,
    Installing,
    Error,
}

pub struct UpdState {
    status: Status,
    version: Option<String>,
    notes: Option<String>,
    date: Option<String>,
    error: Option<String>,
    last_checked: Option<u64>,
    progress: Option<u8>,
    pending: Option<Update>,
    ready: Option<(Update, Vec<u8>)>,
}

impl Default for UpdState {
    fn default() -> Self {
        UpdState {
            status: Status::Idle,
            version: None,
            notes: None,
            date: None,
            error: None,
            last_checked: None,
            progress: None,
            pending: None,
            ready: None,
        }
    }
}

#[derive(Serialize)]
pub struct UpdView {
    pub status: Status,
    pub current: String,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub date: Option<String>,
    pub error: Option<String>,
    pub last_checked: Option<u64>,
    pub progress: Option<u8>,
}

pub type Cell = Mutex<UpdState>;

pub fn view(h: &AppHandle, cell: &Cell) -> UpdView {
    let s = cell.lock().unwrap();
    UpdView {
        status: if configured(h) { s.status } else { Status::Disabled },
        current: h.package_info().version.to_string(),
        version: s.version.clone(),
        notes: s.notes.clone(),
        date: s.date.clone(),
        error: s.error.clone(),
        last_checked: s.last_checked,
        progress: s.progress,
    }
}

/// เช็กว่าใส่ public key และ endpoint จริงแล้ว (ไม่ใช่ค่าตัวอย่าง)
pub fn configured(h: &AppHandle) -> bool {
    let Some(cfg) = h.config().plugins.0.get("updater") else {
        return false;
    };
    let pubkey = cfg.get("pubkey").and_then(|v| v.as_str()).unwrap_or("");
    let endpoints = cfg.get("endpoints").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    !pubkey.is_empty()
        && !pubkey.contains("REPLACE")
        && !endpoints.is_empty()
        && !endpoints.iter().any(|e| e.as_str().unwrap_or("").contains("OWNER/REPO"))
}

/// ชื่อเวอร์ชันที่พร้อมให้ติดตั้ง/ดาวน์โหลด (ใช้สร้างเมนูใน tray)
pub fn tray_state(cell: &Cell) -> (Status, Option<String>) {
    let s = cell.lock().unwrap();
    (s.status, s.version.clone())
}

fn set(h: &AppHandle, app: &Shared, f: impl FnOnce(&mut UpdState)) {
    {
        let mut s = app.update.lock().unwrap();
        f(&mut s);
    }
    notify(h);
}

pub async fn check(h: AppHandle, app: Shared, manual: bool) {
    if !configured(&h) {
        if manual {
            app.log("error", "", "ยังไม่ได้ตั้งค่าระบบอัปเดต (ดู README หัวข้ออัปเดต)");
            notify(&h);
        }
        return;
    }
    {
        let s = app.update.lock().unwrap();
        if matches!(s.status, Status::Checking | Status::Downloading | Status::Installing) {
            return;
        }
        // โหลดเสร็จรออยู่แล้ว ไม่ต้องเช็กซ้ำตอนเช็กอัตโนมัติ
        if !manual && s.status == Status::Ready {
            return;
        }
    }
    set(&h, &app, |s| {
        s.status = Status::Checking;
        s.error = None;
    });
    let result = match h.updater() {
        Ok(u) => u.check().await.map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    let now = crate::config::now_secs();
    match result {
        Ok(Some(update)) => {
            let version = update.version.clone();
            let already_ready = app
                .update
                .lock()
                .unwrap()
                .ready
                .as_ref()
                .is_some_and(|(u, _)| u.version == version);
            set(&h, &app, |s| {
                s.last_checked = Some(now);
                s.version = Some(version.clone());
                s.notes = update.body.clone().filter(|b| !b.trim().is_empty());
                s.date = update.date.map(|d| d.date().to_string());
                if already_ready {
                    s.status = Status::Ready;
                } else {
                    s.status = Status::Available;
                    s.ready = None;
                    s.pending = Some(update.clone());
                }
            });
            if !already_ready {
                app.log("info", "", format!("มี ClipLink เวอร์ชัน {version} แล้ว"));
                notify(&h);
                if app.settings().auto_update {
                    download(h, app).await;
                }
            }
        }
        Ok(None) => {
            set(&h, &app, |s| {
                s.last_checked = Some(now);
                s.status = Status::Uptodate;
                s.version = None;
                s.notes = None;
                s.pending = None;
                s.ready = None;
            });
            if manual {
                app.log("info", "", "ใช้เวอร์ชันล่าสุดอยู่แล้ว");
                notify(&h);
            }
        }
        Err(e) => {
            set(&h, &app, |s| {
                s.last_checked = Some(now);
                s.status = Status::Error;
                s.error = Some(e.clone());
            });
            if manual {
                app.log("error", "", format!("ตรวจหาอัปเดตไม่สำเร็จ: {e}"));
                notify(&h);
            }
        }
    }
}

pub async fn download(h: AppHandle, app: Shared) {
    let update = {
        let s = app.update.lock().unwrap();
        if s.status == Status::Downloading {
            return;
        }
        s.pending.clone()
    };
    let Some(update) = update else {
        return;
    };
    set(&h, &app, |s| {
        s.status = Status::Downloading;
        s.progress = Some(0);
    });

    let mut got: u64 = 0;
    let mut last_pct: u8 = 0;
    let mut last_emit = Instant::now();
    let h2 = h.clone();
    let app2 = app.clone();
    let res = update
        .download(
            |chunk, total| {
                got += chunk as u64;
                if let Some(t) = total.filter(|t| *t > 0) {
                    let pct = ((got * 100) / t).min(100) as u8;
                    if pct != last_pct && last_emit.elapsed() > Duration::from_millis(250) {
                        last_pct = pct;
                        last_emit = Instant::now();
                        app2.update.lock().unwrap().progress = Some(pct);
                        let _ = h2.emit("update-progress", pct);
                    }
                }
            },
            || {},
        )
        .await;

    match res {
        Ok(bytes) => {
            let v = update.version.clone();
            set(&h, &app, |s| {
                s.status = Status::Ready;
                s.progress = Some(100);
                s.ready = Some((update, bytes));
                s.pending = None;
            });
            app.log("info", "", format!("ดาวน์โหลดเวอร์ชัน {v} แล้ว — กด “อัปเดตและเปิดใหม่” เพื่อติดตั้ง"));
            notify(&h);
        }
        Err(e) => {
            set(&h, &app, |s| {
                s.status = Status::Error;
                s.progress = None;
                s.error = Some(e.to_string());
            });
            app.log("error", "", format!("ดาวน์โหลดอัปเดตไม่สำเร็จ: {e}"));
            notify(&h);
        }
    }
}

/// ติดตั้งเวอร์ชันที่โหลดไว้ แล้วเปิดแอปใหม่ (restart = false ใช้ตอนผู้ใช้สั่งออก)
pub async fn install(h: AppHandle, app: Shared, restart: bool) -> Result<(), String> {
    let need_download = app.update.lock().unwrap().ready.is_none();
    if need_download {
        download(h.clone(), app.clone()).await;
    }
    let ready = app.update.lock().unwrap().ready.take();
    let Some((update, bytes)) = ready else {
        return Err("ยังไม่มีอัปเดตที่พร้อมติดตั้ง".into());
    };
    set(&h, &app, |s| s.status = Status::Installing);
    // บน macOS ถ้าแอปเขียนทับตัวเองไม่ได้ ระบบจะถามรหัสผ่านผู้ดูแล
    let res = tauri::async_runtime::spawn_blocking(move || update.install(bytes).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
    match res {
        Ok(()) => {
            if restart {
                h.restart();
            }
            Ok(())
        }
        Err(e) => {
            set(&h, &app, |s| {
                s.status = Status::Error;
                s.error = Some(e.clone());
            });
            app.log("error", "", format!("ติดตั้งอัปเดตไม่สำเร็จ: {e}"));
            notify(&h);
            Err(e)
        }
    }
}

pub async fn run_loop(h: AppHandle, app: Shared) {
    tokio::time::sleep(FIRST_CHECK_AFTER).await;
    loop {
        check(h.clone(), app.clone(), false).await;
        tokio::time::sleep(CHECK_EVERY).await;
    }
}

/// เทียบเลขเวอร์ชันแบบ x.y.z (ไม่สนใจส่วน -beta ฯลฯ)
pub fn older(a: &str, b: &str) -> bool {
    fn parse(v: &str) -> (u64, u64, u64) {
        let core = v.trim_start_matches('v').split(['-', '+']).next().unwrap_or("");
        let mut it = core.split('.').map(|x| x.parse::<u64>().unwrap_or(0));
        (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
    }
    parse(a) < parse(b)
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_compare() {
        assert!(super::older("0.2.1", "0.3.0"));
        assert!(super::older("0.9.9", "0.10.0"));
        assert!(!super::older("1.0.0", "1.0.0"));
        assert!(!super::older("1.2.0", "1.1.9"));
        assert!(super::older("v1.0.0-beta", "1.0.1"));
    }
}
