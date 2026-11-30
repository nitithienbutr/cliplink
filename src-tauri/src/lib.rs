//! ClipLink — ส่ง clipboard ระหว่างเครื่องใน LAN แบบเข้ารหัส end-to-end
//!
//! โครงสร้าง
//!   proto.rs    โปรโตคอล Noise + เฟรม + ข้อความ
//!   config.rs   การตั้งค่าและรายการเครื่องที่จับคู่ไว้
//!   identity.rs กุญแจประจำเครื่อง (Keychain)
//!   clip.rs     อ่าน/เขียน clipboard (NSPasteboard)
//!   lib.rs      สถานะแอป, server, การส่ง, จับคู่, ping, mDNS, tray, คำสั่งจาก UI

mod clip;
mod config;
mod identity;
mod proto;
mod update;

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use config::{now_secs, Direction, Peer, SendMode, Settings, Store};
use identity::Identity;
use proto::{Msg, Purpose};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

const SERVICE_TYPE: &str = "_cliplink._tcp.local.";
const PAIR_WAIT: Duration = Duration::from_secs(120);
const PING_EVERY: Duration = Duration::from_secs(4);
const AUTO_POLL: Duration = Duration::from_millis(400);
/// รหัส build (ตั้งใน build.rs) แสดงคู่กับเลขเวอร์ชันเพื่อแยก build ทดสอบออกจากกัน
const BUILD: &str = env!("CLIPLINK_BUILD");

// ───────────────────────────── state ─────────────────────────────

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum PeerStatus {
    Checking,
    Online,
    Offline,
    /// อีกเครื่องลบเราออกจากรายการแล้ว ต้องจับคู่ใหม่
    Unpaired,
}

#[derive(Serialize, Clone)]
struct Discovered {
    id: String,
    name: String,
    host: String,
    port: u16,
    #[serde(skip)]
    fullname: String,
}

#[derive(Serialize, Clone)]
struct Activity {
    time: u64,
    kind: &'static str, // sent | received | error | info
    peer: String,
    text: String,
}

struct Inner {
    store: Store,
    status: HashMap<String, PeerStatus>,
    discovered: HashMap<String, Discovered>,
    activity: VecDeque<Activity>,
    listen_error: Option<String>,
    hotkey_error: Option<String>,
    /// พอร์ตที่ server กำลังฟังอยู่จริง (เปลี่ยนพอร์ตต้องเปิดแอปใหม่)
    listening_port: u16,
    /// เวอร์ชันแอป/โปรโตคอลของแต่ละเครื่อง ที่รู้จากการคุยกันล่าสุด
    peer_versions: HashMap<String, (String, u32)>,
    /// คำเตือนตอนเปิดแอป (กุญแจ/การตั้งค่ามีปัญหา) แสดงเป็นแถบด้านบนของหน้าต่าง
    warnings: Vec<String>,
}

struct App {
    inner: Mutex<Inner>,
    ident: Identity,
    dir: PathBuf,
    pending: Mutex<HashMap<u64, oneshot::Sender<bool>>>,
    next_session: AtomicU64,
    /// changeCount หลังจากที่แอปเขียน clipboard เอง (กันส่งวนกลับ)
    last_written_cc: AtomicI64,
    update: update::Cell,
    version: String,
}

type Shared = Arc<App>;

impl App {
    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        let mut g = self.inner.lock().unwrap();
        f(&mut g)
    }

    fn save(&self) {
        let store = self.with(|i| i.store.clone());
        if let Err(e) = store.save(&self.dir) {
            eprintln!("save config failed: {e}");
        }
    }

    fn settings(&self) -> Settings {
        self.with(|i| i.store.settings.clone())
    }

    fn log(&self, kind: &'static str, peer: &str, text: impl Into<String>) {
        self.with(|i| {
            i.activity.push_front(Activity {
                time: now_secs(),
                kind,
                peer: peer.to_string(),
                text: text.into(),
            });
            i.activity.truncate(30);
        });
    }

    fn hello(&self, purpose: Purpose) -> Msg {
        let (name, port) = self.with(|i| (i.store.settings.device_name.clone(), i.listening_port));
        Msg::Hello {
            id: self.ident.id.clone(),
            name,
            port,
            purpose,
            app: self.version.clone(),
            proto: proto::PROTO_VERSION,
        }
    }
}

/// แจ้ง UI ให้ดึงสถานะใหม่ และสร้างเมนูใน tray ใหม่
fn notify(h: &AppHandle) {
    let _ = h.emit("state-changed", ());
    rebuild_tray(h);
}

fn flash_tray(h: &AppHandle, text: &'static str) {
    if let Some(tray) = h.tray_by_id("main") {
        let _ = tray.set_title(Some(text));
        let h2 = h.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1600)).await;
            if let Some(t) = h2.tray_by_id("main") {
                let _ = t.set_title(None::<&str>);
            }
        });
    }
}

fn local_ip() -> String {
    // ไม่ได้ส่งแพ็กเก็ตจริง แค่ให้ OS เลือก interface ที่ใช้ออกเน็ต
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("8.8.8.8:80")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "-".into())
}

// ───────────────────────────── receive / server ─────────────────────────────

fn apply_received(h: &AppHandle, app: &Shared, from: &str, text: String) {
    let s = app.settings();
    let chars = text.chars().count();
    let cc = clip::write_text(&text, s.conceal);
    app.last_written_cc.store(cc, Ordering::SeqCst);
    app.log("received", from, format!("ได้รับข้อความ {chars} ตัวอักษร"));
    flash_tray(h, "↓");
    notify(h);
    if s.clear_after_secs > 0 {
        let (h, app) = (h.clone(), app.clone());
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(s.clear_after_secs)).await;
            // ล้างเฉพาะถ้ายังเป็นข้อความที่เราใส่ไว้ (ผู้ใช้ยังไม่ได้ copy อย่างอื่นทับ)
            if clip::change_count() == cc {
                clip::clear();
                app.last_written_cc.store(clip::change_count(), Ordering::SeqCst);
                app.log("info", "", "ล้าง clipboard อัตโนมัติแล้ว");
                notify(&h);
            }
        });
    }
}

async fn run_server(h: AppHandle, app: Shared, port: u16) {
    let listener = match TcpListener::bind(("0.0.0.0", port)).await {
        Ok(l) => l,
        Err(e) => {
            app.with(|i| i.listen_error = Some(format!("เปิดพอร์ต {port} ไม่ได้: {e}")));
            notify(&h);
            return;
        }
    };
    loop {
        let Ok((stream, addr)) = listener.accept().await else {
            continue;
        };
        let (h, app) = (h.clone(), app.clone());
        tauri::async_runtime::spawn(async move {
            if let Err(e) = handle_conn(h, app, stream, addr.ip().to_string()).await {
                eprintln!("conn from {addr}: {e}");
            }
        });
    }
}

async fn handle_conn(
    h: AppHandle,
    app: Shared,
    stream: tokio::net::TcpStream,
    remote_ip: String,
) -> Result<(), String> {
    let mut ch = proto::handshake_responder(stream, &app.ident.private).await?;
    let Msg::Hello { id, name, port, purpose, app: their_app, proto: their_proto } = ch.recv().await? else {
        return Err("ข้อความแรกต้องเป็น hello".into());
    };
    if id != ch.remote_id() {
        return Err("รหัสเครื่องไม่ตรงกับกุญแจ".into());
    }
    let remote_key = B64.encode(&ch.remote_static);
    let known = app.with(|i| {
        i.store
            .peer(&id)
            .filter(|p| p.pubkey == remote_key)
            .cloned()
    });
    if known.is_some() {
        app.with(|i| i.peer_versions.insert(id.clone(), (their_app, their_proto)));
    }

    match purpose {
        Purpose::Ping => match known {
            Some(p) => {
                // อัปเดต IP/พอร์ตถ้าอีกเครื่องเปลี่ยน
                if p.host != remote_ip || p.port != port {
                    app.with(|i| {
                        if let Some(pm) = i.store.peer_mut(&id) {
                            pm.host = remote_ip.clone();
                            pm.port = port;
                        }
                    });
                    app.save();
                }
                ch.send(&app.hello(Purpose::Ping)).await
            }
            None => {
                ch.send(&Msg::Ack { ok: false, reason: Some("ยังไม่ได้จับคู่".into()) })
                    .await
            }
        },
        Purpose::Clip => {
            let msg = ch.recv().await?;
            let Msg::Clip { text } = msg else {
                return Err("คาดว่าจะได้ clip".into());
            };
            let master = app.settings().master;
            let reason = match &known {
                _ if !master => Some("ปลายทางปิด ClipLink อยู่"),
                None => Some("ปลายทางยังไม่ได้จับคู่กับเครื่องนี้"),
                Some(p) if !p.enabled => Some("ปลายทางปิดการเชื่อมต่อกับเครื่องนี้"),
                Some(p) if !p.direction.can_receive() => Some("ปลายทางไม่ได้ตั้งให้รับจากเครื่องนี้"),
                _ => None,
            };
            if let Some(r) = reason {
                return ch.send(&Msg::Ack { ok: false, reason: Some(r.into()) }).await;
            }
            let from = known.map(|p| p.name).unwrap_or(name);
            apply_received(&h, &app, &from, text);
            ch.send(&Msg::Ack { ok: true, reason: None }).await
        }
        Purpose::Pair => {
            if app.ident.temporary {
                return ch
                    .send(&Msg::Ack { ok: false, reason: Some(TEMP_KEY_PAIR.into()) })
                    .await;
            }
            ch.send(&app.hello(Purpose::Pair)).await?;
            run_pair(h, app, ch, id, name, remote_ip, port, "responder").await;
            Ok(())
        }
    }
}

// ───────────────────────────── pairing ─────────────────────────────

#[derive(Serialize, Clone)]
struct PairEvent {
    session: u64,
    code: String,
    peer_name: String,
    peer_id: String,
    role: &'static str,
}

#[derive(Serialize, Clone)]
struct PairDone {
    session: u64,
    ok: bool,
    message: String,
}

fn pair_done(h: &AppHandle, session: u64, ok: bool, message: impl Into<String>) {
    let _ = h.emit("pair-done", PairDone { session, ok, message: message.into() });
}

#[allow(clippy::too_many_arguments)]
async fn run_pair(
    h: AppHandle,
    app: Shared,
    mut ch: proto::Channel,
    peer_id: String,
    peer_name: String,
    host: String,
    port: u16,
    role: &'static str,
) {
    let code = proto::sas_code(&ch.handshake_hash);
    let session = app.next_session.fetch_add(1, Ordering::SeqCst);
    let (tx, rx) = oneshot::channel::<bool>();
    app.pending.lock().unwrap().insert(session, tx);
    let _ = h.emit(
        "pair-request",
        PairEvent {
            session,
            code,
            peer_name: peer_name.clone(),
            peer_id: peer_id.clone(),
            role,
        },
    );
    // อาจเปิดหน้าต่างให้เห็นกล่องยืนยัน
    show_main(&h);

    let user = async {
        tokio::time::timeout(PAIR_WAIT, rx)
            .await
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or(false)
    };
    tokio::pin!(user);

    // รอผู้ใช้ฝั่งเรา พร้อมกับฟังว่าอีกฝั่งยกเลิกก่อนหรือไม่
    let mut theirs: Option<bool> = None;
    let mine = tokio::select! {
        m = &mut user => m,
        r = ch.recv_within(PAIR_WAIT) => {
            let t = matches!(r, Ok(Msg::Decision { accept: true }));
            if !t {
                app.pending.lock().unwrap().remove(&session);
                pair_done(&h, session, false, format!("{peer_name} ยกเลิกการจับคู่"));
                return;
            }
            theirs = Some(true);
            (&mut user).await
        }
    };
    app.pending.lock().unwrap().remove(&session);
    let _ = ch.send(&Msg::Decision { accept: mine }).await;
    if !mine {
        pair_done(&h, session, false, "ยกเลิกการจับคู่แล้ว");
        return;
    }
    let theirs = match theirs {
        Some(t) => t,
        None => matches!(ch.recv_within(PAIR_WAIT).await, Ok(Msg::Decision { accept: true })),
    };
    if !theirs {
        pair_done(&h, session, false, format!("{peer_name} ปฏิเสธหรือไม่ได้ยืนยันทันเวลา"));
        return;
    }

    let pubkey = B64.encode(&ch.remote_static);
    app.with(|i| {
        let direction = i.store.peer(&peer_id).map(|p| p.direction).unwrap_or(Direction::Both);
        i.store.peers.retain(|p| p.id != peer_id);
        i.store.peers.push(Peer {
            id: peer_id.clone(),
            name: peer_name.clone(),
            host,
            port,
            pubkey,
            enabled: true,
            direction,
            paired_at: now_secs(),
        });
        i.status.insert(peer_id.clone(), PeerStatus::Online);
    });
    app.save();
    app.log("info", &peer_name, "จับคู่สำเร็จ");
    pair_done(&h, session, true, format!("จับคู่กับ {peer_name} สำเร็จ"));
    notify(&h);
}

/// ข้อความเมื่อจับคู่ไม่ได้เพราะยังใช้กุญแจชั่วคราว (ดู identity.rs)
const TEMP_KEY_PAIR: &str =
    "ปลายทางยังเข้าถึงกุญแจใน Keychain ไม่ได้ ให้เปิด ClipLink เครื่องนั้นใหม่แล้วกด “Always Allow” ก่อนจับคู่";

async fn pair_initiate(h: AppHandle, app: Shared, host: String, port: u16) -> Result<(), String> {
    if app.ident.temporary {
        return Err("เครื่องนี้ยังเข้าถึงกุญแจใน Keychain ไม่ได้ ให้ออกจาก ClipLink แล้วเปิดใหม่ \
                    แล้วกด “Always Allow” ก่อนจับคู่"
            .into());
    }
    let mut ch = proto::connect(&host, port, &app.ident.private).await?;
    if ch.remote_id() == app.ident.id {
        return Err("นี่คือเครื่องของคุณเอง".into());
    }
    ch.send(&app.hello(Purpose::Pair)).await?;
    let (id, name, their_port) = match ch.recv().await? {
        Msg::Hello { id, name, port, purpose: Purpose::Pair, .. } => (id, name, port),
        Msg::Ack { reason: Some(r), .. } => return Err(r),
        _ => return Err("อีกเครื่องตอบกลับไม่ถูกต้อง".into()),
    };
    if id != ch.remote_id() {
        return Err("รหัสเครื่องไม่ตรงกับกุญแจ".into());
    }
    run_pair(h, app, ch, id, name, host, their_port, "initiator").await;
    Ok(())
}

// ───────────────────────────── send ─────────────────────────────

fn key_matches(ch: &proto::Channel, peer: &Peer) -> bool {
    B64.decode(&peer.pubkey).map(|k| k == ch.remote_static).unwrap_or(false)
}

async fn send_to_peer(app: &Shared, peer: &Peer, text: &str) -> Result<(), String> {
    let mut ch = proto::connect(&peer.host, peer.port, &app.ident.private).await?;
    if !key_matches(&ch, peer) {
        return Err("กุญแจของปลายทางไม่ตรงกับที่จับคู่ไว้ — ไม่ส่งข้อมูล".into());
    }
    ch.send(&app.hello(Purpose::Clip)).await?;
    ch.send(&Msg::Clip { text: text.to_string() }).await?;
    match ch.recv().await? {
        Msg::Ack { ok: true, .. } => Ok(()),
        Msg::Ack { reason, .. } => Err(reason.unwrap_or_else(|| "ปลายทางปฏิเสธ".into())),
        _ => Err("ปลายทางตอบกลับไม่ถูกต้อง".into()),
    }
}

/// ส่ง clipboard ปัจจุบัน ไปยังเครื่องที่ระบุ (None = ทุกเครื่องที่เปิดและอนุญาตให้ส่ง)
async fn send_clipboard(h: AppHandle, app: Shared, target: Option<String>, auto: bool) {
    let s = app.settings();
    if !s.master {
        if !auto {
            app.log("error", "", "ClipLink ปิดอยู่ — เปิดสวิตช์หลักก่อน");
            flash_tray(&h, "✕");
            notify(&h);
        }
        return;
    }
    let text = match clip::read_text() {
        Some(t) if !t.is_empty() => t,
        _ => {
            if !auto {
                app.log("error", "", "clipboard ไม่มีข้อความ");
                flash_tray(&h, "✕");
                notify(&h);
            }
            return;
        }
    };
    let peers: Vec<Peer> = app.with(|i| {
        i.store
            .peers
            .iter()
            .filter(|p| match &target {
                Some(id) => &p.id == id,
                None => p.enabled && p.direction.can_send(),
            })
            .cloned()
            .collect()
    });
    if peers.is_empty() {
        if !auto {
            app.log("error", "", "ไม่มีเครื่องที่เปิดส่งอยู่");
            flash_tray(&h, "✕");
            notify(&h);
        }
        return;
    }
    let chars = text.chars().count();
    let tasks: Vec<_> = peers
        .into_iter()
        .map(|p| {
            let (app, text) = (app.clone(), text.clone());
            tauri::async_runtime::spawn(async move {
                let r = send_to_peer(&app, &p, &text).await;
                (p, r)
            })
        })
        .collect();
    let mut any_ok = false;
    for t in tasks {
        if let Ok((p, r)) = t.await {
            match r {
                Ok(()) => {
                    any_ok = true;
                    app.log("sent", &p.name, format!("ส่งข้อความ {chars} ตัวอักษร"));
                    app.with(|i| i.status.insert(p.id.clone(), PeerStatus::Online));
                }
                Err(e) => app.log("error", &p.name, format!("ส่งไม่สำเร็จ: {e}")),
            }
        }
    }
    flash_tray(&h, if any_ok { "✓" } else { "✕" });
    notify(&h);
}

// ───────────────────────────── background loops ─────────────────────────────

async fn ping_peer(app: &Shared, peer: &Peer) -> PeerStatus {
    let Ok(mut ch) = proto::connect(&peer.host, peer.port, &app.ident.private).await else {
        return PeerStatus::Offline;
    };
    if !key_matches(&ch, peer) {
        return PeerStatus::Unpaired;
    }
    if ch.send(&app.hello(Purpose::Ping)).await.is_err() {
        return PeerStatus::Offline;
    }
    match ch.recv().await {
        Ok(Msg::Hello { app: v, proto: pv, .. }) => {
            app.with(|i| i.peer_versions.insert(peer.id.clone(), (v, pv)));
            PeerStatus::Online
        }
        Ok(Msg::Ack { .. }) => PeerStatus::Unpaired,
        _ => PeerStatus::Offline,
    }
}

async fn ping_loop(h: AppHandle, app: Shared) {
    loop {
        // ใช้ IP ล่าสุดจาก mDNS ถ้าเครื่องปลายทางเปลี่ยน IP
        let changed = app.with(|i| {
            let mut changed = false;
            let disc = i.discovered.clone();
            for p in i.store.peers.iter_mut() {
                if let Some(d) = disc.get(&p.id) {
                    if p.host != d.host || p.port != d.port {
                        p.host = d.host.clone();
                        p.port = d.port;
                        changed = true;
                    }
                }
            }
            changed
        });
        if changed {
            app.save();
        }
        let peers = app.with(|i| i.store.peers.clone());
        let tasks: Vec<_> = peers
            .into_iter()
            .map(|p| {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let s = ping_peer(&app, &p).await;
                    (p.id, s)
                })
            })
            .collect();
        let mut dirty = false;
        for t in tasks {
            if let Ok((id, s)) = t.await {
                app.with(|i| {
                    if i.status.insert(id, s) != Some(s) {
                        dirty = true;
                    }
                });
            }
        }
        if dirty {
            notify(&h);
        }
        tokio::time::sleep(PING_EVERY).await;
    }
}

async fn auto_loop(h: AppHandle, app: Shared) {
    let mut last = clip::change_count();
    loop {
        tokio::time::sleep(AUTO_POLL).await;
        let s = app.settings();
        let cc = clip::change_count();
        if cc == last {
            continue;
        }
        last = cc;
        if !s.master || s.mode != SendMode::Auto {
            continue;
        }
        if cc == app.last_written_cc.load(Ordering::SeqCst) {
            continue; // เป็นข้อความที่เพิ่งได้รับมา ไม่ส่งวนกลับ
        }
        if s.skip_concealed && clip::is_concealed() {
            continue;
        }
        send_clipboard(h.clone(), app.clone(), None, true).await;
    }
}

fn start_mdns(h: AppHandle, app: Shared) {
    std::thread::spawn(move || {
        let Ok(daemon) = mdns_sd::ServiceDaemon::new() else {
            return;
        };
        let (id, name, port) = app.with(|i| {
            (app.ident.id.clone(), i.store.settings.device_name.clone(), i.listening_port)
        });
        let mut props = HashMap::new();
        props.insert("id".to_string(), id.clone());
        props.insert("name".to_string(), name);
        if let Ok(info) = mdns_sd::ServiceInfo::new(
            SERVICE_TYPE,
            &id,
            &format!("cliplink-{id}.local."),
            "",
            port,
            props,
        ) {
            let _ = daemon.register(info.enable_addr_auto());
        }
        let Ok(rx) = daemon.browse(SERVICE_TYPE) else {
            return;
        };
        while let Ok(ev) = rx.recv() {
            match ev {
                mdns_sd::ServiceEvent::ServiceResolved(info) => {
                    let Some(pid) = info.get_property_val_str("id").map(str::to_string) else {
                        continue;
                    };
                    if pid == id {
                        continue;
                    }
                    let Some(ip) = info.get_addresses_v4().into_iter().next().map(|a| a.to_string())
                    else {
                        continue;
                    };
                    let d = Discovered {
                        id: pid.clone(),
                        name: info.get_property_val_str("name").unwrap_or("?").to_string(),
                        host: ip,
                        port: info.get_port(),
                        fullname: info.get_fullname().to_string(),
                    };
                    app.with(|i| i.discovered.insert(pid, d));
                    let _ = h.emit("state-changed", ());
                }
                mdns_sd::ServiceEvent::ServiceRemoved(_, fullname) => {
                    app.with(|i| i.discovered.retain(|_, d| d.fullname != fullname));
                    let _ = h.emit("state-changed", ());
                }
                _ => {}
            }
        }
    });
}

// ───────────────────────────── hotkey ─────────────────────────────

fn apply_hotkey(h: &AppHandle, app: &Shared) -> Result<(), String> {
    let hk = app.settings().hotkey;
    let gs = h.global_shortcut();
    let _ = gs.unregister_all();
    let err = if hk.trim().is_empty() {
        None
    } else {
        gs.register(hk.as_str())
            .err()
            .map(|e| format!("ตั้งปุ่มลัด \"{hk}\" ไม่ได้: {e}"))
    };
    app.with(|i| i.hotkey_error = err.clone());
    match err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

fn hotkey_registered(h: &AppHandle, app: &Shared) -> bool {
    let hk = app.settings().hotkey;
    !hk.trim().is_empty() && h.global_shortcut().is_registered(hk.as_str())
}

// ───────────────────────────── tray ─────────────────────────────

fn status_dot(s: Option<&PeerStatus>) -> &'static str {
    match s {
        Some(PeerStatus::Online) => "🟢",
        Some(PeerStatus::Unpaired) => "🟠",
        Some(PeerStatus::Checking) | None => "⚪",
        Some(PeerStatus::Offline) => "⚫",
    }
}

fn build_menu(h: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let app = h.state::<Shared>().inner().clone();
    let (master, peers, status) =
        app.with(|i| (i.store.settings.master, i.store.peers.clone(), i.status.clone()));

    let menu = Menu::new(h)?;
    menu.append(&MenuItem::with_id(
        h,
        "version",
        format!("ClipLink v{} ({BUILD})", app.version),
        false,
        None::<&str>,
    )?)?;
    menu.append(&PredefinedMenuItem::separator(h)?)?;
    menu.append(&CheckMenuItem::with_id(h, "master", "เปิดใช้งาน ClipLink", true, master, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(h)?)?;
    if peers.is_empty() {
        menu.append(&MenuItem::with_id(h, "none", "ยังไม่มีเครื่องที่จับคู่", false, None::<&str>)?)?;
    }
    for p in &peers {
        let label = format!("{} {}", status_dot(status.get(&p.id)), p.name);
        menu.append(&CheckMenuItem::with_id(
            h,
            format!("peer:{}", p.id),
            label,
            master,
            p.enabled,
            None::<&str>,
        )?)?;
    }
    menu.append(&PredefinedMenuItem::separator(h)?)?;
    let sub = Submenu::with_id(h, "sendto", "ส่ง clipboard ไปยัง", master && !peers.is_empty())?;
    sub.append(&MenuItem::with_id(h, "send:all", "ทุกเครื่องที่เปิดอยู่", true, None::<&str>)?)?;
    for p in &peers {
        let ok = p.direction.can_send() && status.get(&p.id) == Some(&PeerStatus::Online);
        sub.append(&MenuItem::with_id(h, format!("send:{}", p.id), &p.name, ok, None::<&str>)?)?;
    }
    menu.append(&sub)?;
    menu.append(&PredefinedMenuItem::separator(h)?)?;
    match update::tray_state(&app.update) {
        (update::Status::Ready, Some(v)) => {
            menu.append(&MenuItem::with_id(h, "update:install", format!("⬆ อัปเดตเป็น {v} แล้วเปิดใหม่"), true, None::<&str>)?)?;
        }
        (update::Status::Available, Some(v)) => {
            menu.append(&MenuItem::with_id(h, "update:download", format!("⬆ ดาวน์โหลดเวอร์ชัน {v}"), true, None::<&str>)?)?;
        }
        (update::Status::Downloading, Some(v)) => {
            menu.append(&MenuItem::with_id(h, "none", format!("กำลังดาวน์โหลดเวอร์ชัน {v}…"), false, None::<&str>)?)?;
        }
        _ => {}
    }
    menu.append(&MenuItem::with_id(h, "update:check", "ตรวจหาอัปเดต…", update::configured(h), None::<&str>)?)?;
    menu.append(&MenuItem::with_id(h, "show", "เปิดหน้าต่าง ClipLink…", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(h, "quit", "ออกจาก ClipLink", true, None::<&str>)?)?;
    Ok(menu)
}

fn rebuild_tray(h: &AppHandle) {
    if let (Some(tray), Ok(menu)) = (h.tray_by_id("main"), build_menu(h)) {
        let _ = tray.set_menu(Some(menu));
    }
}

fn show_main(h: &AppHandle) {
    if let Some(w) = h.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn on_menu(h: &AppHandle, id: &str) {
    let app = h.state::<Shared>().inner().clone();
    match id {
        "master" => {
            app.with(|i| i.store.settings.master = !i.store.settings.master);
            app.save();
            notify(h);
        }
        "show" => show_main(h),
        "update:check" => {
            tauri::async_runtime::spawn(update::check(h.clone(), app, true));
        }
        "update:download" => {
            tauri::async_runtime::spawn(update::download(h.clone(), app));
        }
        "update:install" => {
            let h = h.clone();
            tauri::async_runtime::spawn(async move {
                let _ = update::install(h, app, true).await;
            });
        }
        "quit" => {
            // ถ้ามีอัปเดตที่โหลดไว้แล้ว ติดตั้งก่อนออก
            let ready = update::tray_state(&app.update).0 == update::Status::Ready;
            if ready {
                let h = h.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = update::install(h.clone(), app, false).await;
                    h.exit(0);
                });
            } else {
                h.exit(0);
            }
        }
        _ => {
            if let Some(pid) = id.strip_prefix("peer:") {
                app.with(|i| {
                    if let Some(p) = i.store.peer_mut(pid) {
                        p.enabled = !p.enabled;
                    }
                });
                app.save();
                notify(h);
            } else if let Some(t) = id.strip_prefix("send:") {
                let target = (t != "all").then(|| t.to_string());
                tauri::async_runtime::spawn(send_clipboard(h.clone(), app, target, false));
            }
        }
    }
}

// ───────────────────────────── commands (UI) ─────────────────────────────

#[derive(Serialize)]
struct Me {
    id: String,
    name: String,
    ip: String,
    port: u16,
    key_storage: &'static str,
}

#[derive(Serialize)]
struct PeerView {
    #[serde(flatten)]
    peer: Peer,
    status: PeerStatus,
    version: Option<String>,
    /// อีกเครื่องใช้เวอร์ชันเก่ากว่าเครื่องนี้
    outdated: bool,
    /// เวอร์ชันโปรโตคอลไม่ตรงกัน อาจคุยกันไม่ได้
    incompatible: bool,
}

#[derive(Serialize)]
struct UiState {
    me: Me,
    version: String,
    build: &'static str,
    update: update::UpdView,
    autostart: bool,
    hotkey_ok: bool,
    settings: Settings,
    listen_error: Option<String>,
    hotkey_error: Option<String>,
    restart_needed: bool,
    peers: Vec<PeerView>,
    discovered: Vec<Discovered>,
    activity: Vec<Activity>,
    warnings: Vec<String>,
}

#[tauri::command]
fn get_state(h: AppHandle, app: State<'_, Shared>) -> UiState {
    let autostart = h.autolaunch().is_enabled().unwrap_or(false);
    let hotkey_ok = hotkey_registered(&h, app.inner());
    let upd = update::view(&h, &app.update);
    app.with(|i| {
        let paired: Vec<&str> = i.store.peers.iter().map(|p| p.id.as_str()).collect();
        let mut discovered: Vec<Discovered> = i
            .discovered
            .values()
            .filter(|d| !paired.contains(&d.id.as_str()))
            .cloned()
            .collect();
        discovered.sort_by(|a, b| a.name.cmp(&b.name));
        UiState {
            version: app.version.clone(),
            build: BUILD,
            update: upd,
            autostart,
            hotkey_ok,
            me: Me {
                id: app.ident.id.clone(),
                name: i.store.settings.device_name.clone(),
                ip: local_ip(),
                port: i.listening_port,
                key_storage: app.ident.storage,
            },
            settings: i.store.settings.clone(),
            listen_error: i.listen_error.clone(),
            hotkey_error: i.hotkey_error.clone(),
            restart_needed: i.store.settings.port != i.listening_port,
            peers: i
                .store
                .peers
                .iter()
                .map(|p| {
                    let v = i.peer_versions.get(&p.id);
                    PeerView {
                        peer: p.clone(),
                        status: *i.status.get(&p.id).unwrap_or(&PeerStatus::Checking),
                        version: v.map(|(a, _)| a.clone()).filter(|a| !a.is_empty()),
                        outdated: v.is_some_and(|(a, _)| a.is_empty() || update::older(a, &app.version)),
                        incompatible: v.is_some_and(|(_, pv)| {
                            *pv > 0 && *pv != proto::PROTO_VERSION
                        }),
                    }
                })
                .collect(),
            discovered,
            activity: i.activity.iter().cloned().collect(),
            warnings: i.warnings.clone(),
        }
    })
}

#[tauri::command]
fn set_master(h: AppHandle, app: State<'_, Shared>, on: bool) {
    app.with(|i| i.store.settings.master = on);
    app.save();
    notify(&h);
}

#[tauri::command]
fn set_peer_enabled(h: AppHandle, app: State<'_, Shared>, id: String, on: bool) -> Result<(), String> {
    app.with(|i| i.store.peer_mut(&id).map(|p| p.enabled = on))
        .ok_or("ไม่พบเครื่องนี้")?;
    app.save();
    notify(&h);
    Ok(())
}

#[tauri::command]
fn set_peer_direction(
    h: AppHandle,
    app: State<'_, Shared>,
    id: String,
    direction: Direction,
) -> Result<(), String> {
    app.with(|i| i.store.peer_mut(&id).map(|p| p.direction = direction))
        .ok_or("ไม่พบเครื่องนี้")?;
    app.save();
    notify(&h);
    Ok(())
}

#[tauri::command]
fn rename_peer(h: AppHandle, app: State<'_, Shared>, id: String, name: String) -> Result<(), String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("ชื่อว่างไม่ได้".into());
    }
    app.with(|i| i.store.peer_mut(&id).map(|p| p.name = name))
        .ok_or("ไม่พบเครื่องนี้")?;
    app.save();
    notify(&h);
    Ok(())
}

#[tauri::command]
fn remove_peer(h: AppHandle, app: State<'_, Shared>, id: String) {
    app.with(|i| {
        i.store.peers.retain(|p| p.id != id);
        i.status.remove(&id);
    });
    app.save();
    notify(&h);
}

#[tauri::command]
fn update_settings(h: AppHandle, app: State<'_, Shared>, settings: Settings) -> Result<(), String> {
    let mut s = settings;
    s.device_name = s.device_name.trim().to_string();
    if s.device_name.is_empty() {
        return Err("ชื่อเครื่องว่างไม่ได้".into());
    }
    if s.port < 1024 {
        return Err("พอร์ตต้องอยู่ระหว่าง 1024–65535".into());
    }
    s.clear_after_secs = s.clear_after_secs.min(3600);
    let old_hotkey = app.with(|i| std::mem::replace(&mut i.store.settings, s).hotkey);
    // ถ้าปุ่มลัดใหม่ใช้ไม่ได้ ให้กลับไปใช้ปุ่มเดิม และแจ้งผู้ใช้
    let hk_result = apply_hotkey(&h, app.inner());
    if let Err(e) = &hk_result {
        app.with(|i| i.store.settings.hotkey = old_hotkey);
        let _ = apply_hotkey(&h, app.inner());
        app.save();
        notify(&h);
        return Err(format!("{e} — ยังใช้ปุ่มลัดเดิมอยู่"));
    }
    app.save();
    notify(&h);
    Ok(())
}

#[tauri::command]
fn update_check(h: AppHandle, app: State<'_, Shared>) {
    tauri::async_runtime::spawn(update::check(h, app.inner().clone(), true));
}

#[tauri::command]
fn update_download(h: AppHandle, app: State<'_, Shared>) {
    tauri::async_runtime::spawn(update::download(h, app.inner().clone()));
}

#[tauri::command]
async fn update_install(h: AppHandle, app: State<'_, Shared>) -> Result<(), String> {
    update::install(h, app.inner().clone(), true).await
}

#[tauri::command]
fn set_autostart(h: AppHandle, on: bool) -> Result<(), String> {
    let al = h.autolaunch();
    let r = if on { al.enable() } else { al.disable() };
    r.map_err(|e| format!("ตั้งค่าเปิดอัตโนมัติไม่สำเร็จ: {e}"))
}

/// เปิดหน้า System Settings ที่เกี่ยวข้อง (รับเฉพาะค่าที่กำหนดไว้)
#[tauri::command]
fn open_system_settings(kind: String) -> Result<(), String> {
    let url = match kind.as_str() {
        "localnetwork" => "x-apple.systempreferences:com.apple.preference.security?Privacy_LocalNetwork",
        "privacy" => "x-apple.systempreferences:com.apple.preference.security?Privacy",
        "loginitems" => "x-apple.systempreferences:com.apple.LoginItems-Settings.extension",
        "firewall" => "x-apple.systempreferences:com.apple.preference.security?Firewall",
        _ => return Err("ไม่รู้จักหน้าการตั้งค่านี้".into()),
    };
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = url;
        Err("ใช้ได้เฉพาะบน macOS".into())
    }
}

#[tauri::command]
fn pair_start(h: AppHandle, app: State<'_, Shared>, host: String, port: u16) {
    let app = app.inner().clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = pair_initiate(h.clone(), app, host.trim().to_string(), port).await {
            pair_done(&h, 0, false, e);
        }
    });
}

#[tauri::command]
fn pair_respond(app: State<'_, Shared>, session: u64, accept: bool) {
    if let Some(tx) = app.pending.lock().unwrap().remove(&session) {
        let _ = tx.send(accept);
    }
}

#[tauri::command]
fn send_now(h: AppHandle, app: State<'_, Shared>, target: Option<String>) {
    tauri::async_runtime::spawn(send_clipboard(h, app.inner().clone(), target, false));
}

// ───────────────────────────── run ─────────────────────────────

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg("--autostart")
                .app_name("ClipLink")
                .build(),
        )
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|h, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        let app = h.state::<Shared>().inner().clone();
                        app.log("info", "", "กดปุ่มลัดแล้ว กำลังส่ง…");
                        tauri::async_runtime::spawn(send_clipboard(h.clone(), app, None, false));
                    }
                })
                .build(),
        )
        .setup(|app| {
            let h = app.handle().clone();
            let dir = app.path().app_config_dir()?;
            let (store, config_warning) = Store::load(&dir);
            let ident = identity::load_or_create(&dir).map_err(|e| e.to_string())?;
            let warnings: Vec<String> =
                config_warning.into_iter().chain(ident.warning.clone()).collect();
            let port = store.settings.port;
            let shared: Shared = Arc::new(App {
                inner: Mutex::new(Inner {
                    store,
                    status: HashMap::new(),
                    discovered: HashMap::new(),
                    activity: VecDeque::new(),
                    listen_error: None,
                    hotkey_error: None,
                    listening_port: port,
                    peer_versions: HashMap::new(),
                    warnings: warnings.clone(),
                }),
                ident,
                dir,
                pending: Mutex::new(HashMap::new()),
                next_session: AtomicU64::new(1),
                last_written_cc: AtomicI64::new(i64::MIN),
                update: Mutex::new(Default::default()),
                version: app.package_info().version.to_string(),
            });
            shared.save();
            for w in &warnings {
                shared.log("error", "", w.clone());
            }
            app.manage(shared.clone());

            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_title(&format!("ClipLink v{}", shared.version));
            }

            TrayIconBuilder::with_id("main")
                .icon(tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?)
                .icon_as_template(true)
                .tooltip(format!("ClipLink v{}", shared.version))
                .menu(&build_menu(&h)?)
                .show_menu_on_left_click(true)
                .on_menu_event(|h, ev| on_menu(h, ev.id().as_ref()))
                .build(app)?;

            let _ = apply_hotkey(&h, &shared);
            tauri::async_runtime::spawn(run_server(h.clone(), shared.clone(), port));
            tauri::async_runtime::spawn(ping_loop(h.clone(), shared.clone()));
            tauri::async_runtime::spawn(auto_loop(h.clone(), shared.clone()));
            start_mdns(h.clone(), shared.clone());
            tauri::async_runtime::spawn(update::run_loop(h.clone(), shared.clone()));
            // เปิดตอน login → อยู่เงียบ ๆ ใน menu bar; เปิดเอง/ยังไม่ได้ตั้งค่า → แสดงหน้าต่าง
            let from_login = std::env::args().any(|a| a == "--autostart");
            if !from_login || !shared.settings().onboarded {
                show_main(&h);
            }
            Ok(())
        })
        .on_window_event(|w, ev| {
            // ปิดหน้าต่าง = ซ่อนไว้ แอปยังทำงานอยู่ใน menu bar
            if let WindowEvent::CloseRequested { api, .. } = ev {
                api.prevent_close();
                let _ = w.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            set_master,
            set_peer_enabled,
            set_peer_direction,
            rename_peer,
            remove_peer,
            update_settings,
            pair_start,
            pair_respond,
            send_now,
            set_autostart,
            open_system_settings,
            update_check,
            update_download,
            update_install
        ])
        .build(tauri::generate_context!())
        .expect("error while building ClipLink")
        .run(|_h, ev| {
            if let tauri::RunEvent::ExitRequested { api, code, .. } = ev {
                if code.is_none() {
                    api.prevent_exit();
                }
            }
        });
}
