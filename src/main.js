// ClipLink UI — ใช้ Tauri global API (withGlobalTauri: true) ไม่ต้องมี bundler
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (s, el = document) => el.querySelector(s);
let state = null;
let settingsDirty = false;
let pairSession = null; // session ที่กล่องยืนยันกำลังแสดงอยู่
let waitingInitiator = false;

// ───────── helpers ─────────
function esc(s) {
  return String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}

function toast(msg, kind = "") {
  const t = $("#toast");
  t.textContent = msg;
  t.className = "toast " + kind;
  t.hidden = false;
  clearTimeout(toast._t);
  toast._t = setTimeout(() => (t.hidden = true), 3200);
}

async function call(cmd, args) {
  try {
    return await invoke(cmd, args);
  } catch (e) {
    toast(String(e), "bad");
    throw e;
  }
}

function prettyHotkey(hk) {
  if (!hk) return "—";
  const map = { Command: "⌘", Super: "⌘", CommandOrControl: "⌘", CmdOrCtrl: "⌘", Control: "⌃", Ctrl: "⌃", Alt: "⌥", Option: "⌥", Shift: "⇧" };
  return hk.split("+").map((p) => map[p] ?? p).join("");
}

const STATUS_TEXT = {
  online: '<span class="st-online">ออนไลน์</span>',
  offline: "ออฟไลน์",
  unpaired: '<span class="st-unpaired">อีกเครื่องลบการจับคู่แล้ว — ต้องจับคู่ใหม่</span>',
  checking: "กำลังตรวจสอบ…",
};

function timeStr(sec) {
  const d = new Date(sec * 1000);
  return d.toLocaleTimeString("th-TH", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

// ───────── render ─────────
async function refresh() {
  state = await invoke("get_state");
  render();
}

function render() {
  const s = state;
  $("#app-version").textContent = "v" + s.version;
  $("#app-version").title = `เวอร์ชันที่ใช้อยู่ v${s.version} (${s.build})`;
  $("#master").checked = s.settings.master;
  $("#master-label").textContent = s.settings.master ? "เปิดใช้งาน" : "ปิดอยู่";
  $("#me-name").textContent = s.me.name;
  $("#me-addr").textContent = `${s.me.ip}:${s.me.port}`;
  $("#me-id").textContent = s.me.id;
  $("#me-hotkey").textContent = prettyHotkey(s.settings.hotkey);
  $("#me-hotkey").title = s.hotkey_ok ? "ปุ่มลัดพร้อมใช้งาน" : "ปุ่มลัดยังไม่ทำงาน";
  $("#me-hotkey-st").textContent = s.hotkey_ok ? "✓ พร้อมใช้" : "✕ ยังไม่ทำงาน";
  $("#me-hotkey-st").className = s.hotkey_ok ? "st-online" : "st-bad";

  // banners
  const b = [];
  for (const w of s.warnings ?? []) b.push(`<div class="banner bad">${esc(w)}</div>`);
  if (s.listen_error) b.push(`<div class="banner bad">${esc(s.listen_error)} — เครื่องอื่นจะส่งมาที่เครื่องนี้ไม่ได้</div>`);
  if (s.hotkey_error) b.push(`<div class="banner warn">${esc(s.hotkey_error)} — ลองเลือกปุ่มลัดอื่น</div>`);
  if (s.restart_needed) b.push(`<div class="banner warn">เปลี่ยนพอร์ตแล้ว ต้องออกจาก ClipLink แล้วเปิดใหม่จึงจะมีผล</div>`);
  const u = s.update;
  if (u.status === "available")
    b.push(`<div class="banner info"><span class="grow">⬆ มี ClipLink เวอร์ชัน <b>${esc(u.version)}</b> แล้ว</span>
      <button class="btn small ghost" data-upd="details">ดูสิ่งที่เปลี่ยน</button>
      <button class="btn small primary" data-upd="download">ดาวน์โหลด</button></div>`);
  if (u.status === "downloading")
    b.push(`<div class="banner info"><span class="grow">กำลังดาวน์โหลดเวอร์ชัน <b>${esc(u.version)}</b>…</span>
      <span class="progress"><i id="upd-bar" style="width:${u.progress ?? 0}%"></i></span><span id="upd-pct">${u.progress ?? 0}%</span></div>`);
  if (u.status === "ready")
    b.push(`<div class="banner info"><span class="grow">✅ เวอร์ชัน <b>${esc(u.version)}</b> พร้อมติดตั้ง</span>
      <button class="btn small ghost" data-upd="details">ดูสิ่งที่เปลี่ยน</button>
      <button class="btn small primary" data-upd="install">อัปเดตและเปิดใหม่</button></div>`);
  if (u.status === "installing")
    b.push(`<div class="banner info"><span class="grow">กำลังติดตั้งเวอร์ชัน <b>${esc(u.version)}</b>… ถ้าระบบถามรหัสผ่าน ให้ใส่รหัสผ่านของ Mac</span></div>`);
  if (s.peers.some((p) => p.incompatible))
    b.push(`<div class="banner warn">มีเครื่องที่ใช้ ClipLink คนละรุ่นจนอาจคุยกันไม่ได้ ให้อัปเดตทุกเครื่องเป็นเวอร์ชันเดียวกัน</div>`);
  $("#banners").innerHTML = b.join("");
  renderUpdateSettings();

  renderPeers();
  renderActivity();
  renderDiscovered();
  if (!settingsDirty) fillSettings();
  $("#autostart").checked = s.autostart;
  renderWizardPairs();
  $("#btn-send-all").disabled = !s.settings.master || s.peers.length === 0;
}

function renderPeers() {
  const el = $("#peers");
  const s = state;
  if (s.peers.length === 0) {
    el.innerHTML = `<div class="empty"><strong>ยังไม่มีเครื่องที่จับคู่</strong>เปิด ClipLink บนอีกเครื่อง แล้วกด “+ เพิ่มเครื่อง”</div>`;
    return;
  }
  el.innerHTML = s.peers
    .map((p) => {
      const dis = !s.settings.master || !p.enabled;
      return `
      <div class="peer ${dis ? "disabled" : ""}" data-id="${esc(p.id)}">
        <span class="dot ${p.status}" title="${p.status}"></span>
        <div>
          <div class="peer-name">${esc(p.name)}</div>
          <div class="peer-sub">${esc(p.host)}:${p.port} · ${STATUS_TEXT[p.status] ?? ""}${verText(p)}</div>
        </div>
        <select data-act="direction" title="ทิศทาง">
          <option value="both" ${p.direction === "both" ? "selected" : ""}>ส่ง ↔ รับ</option>
          <option value="send" ${p.direction === "send" ? "selected" : ""}>ส่งไปอย่างเดียว →</option>
          <option value="receive" ${p.direction === "receive" ? "selected" : ""}>รับอย่างเดียว ←</option>
        </select>
        <div class="peer-btns">
          <button class="btn small" data-act="send" ${dis || p.direction === "receive" ? "disabled" : ""} title="ส่ง clipboard ไปเครื่องนี้">ส่ง</button>
          <button class="btn small" data-act="rename" title="เปลี่ยนชื่อ">✎</button>
          <button class="btn small danger" data-act="remove" title="ลบการจับคู่">✕</button>
        </div>
        <label class="switch" title="เปิด/ปิดการเชื่อมต่อกับเครื่องนี้">
          <input type="checkbox" data-act="toggle" ${p.enabled ? "checked" : ""} ${s.settings.master ? "" : "disabled"} />
          <span class="slider"></span>
        </label>
      </div>`;
    })
    .join("");
}

function verText(p) {
  if (p.status !== "online") return "";
  if (p.incompatible) return ` · <span class="ver-warn">v${esc(p.version ?? "?")} — คนละรุ่น ต้องอัปเดต</span>`;
  if (p.outdated) return ` · <span class="ver-warn">${p.version ? "v" + esc(p.version) : "รุ่นเก่า"} — ควรอัปเดต</span>`;
  return p.version ? ` · v${esc(p.version)}` : "";
}

const UPDATE_TEXT = {
  disabled: "ยังไม่ได้ตั้งค่าระบบอัปเดต (ผู้พัฒนาต้องรัน installer/setup-updater.sh ก่อน build)",
  idle: "ยังไม่ได้ตรวจหาอัปเดต",
  checking: "กำลังตรวจหาอัปเดต…",
  uptodate: "ใช้เวอร์ชันล่าสุดอยู่แล้ว",
  available: "มีเวอร์ชันใหม่",
  downloading: "กำลังดาวน์โหลด…",
  ready: "ดาวน์โหลดแล้ว พร้อมติดตั้ง",
  installing: "กำลังติดตั้ง…",
  error: "ตรวจหาอัปเดตไม่สำเร็จ",
};

function renderUpdateSettings() {
  const u = state.update;
  $("#cur-version").textContent = `v${u.current} (${state.build})`;
  let t = UPDATE_TEXT[u.status] ?? "";
  if (u.version && ["available", "ready", "downloading"].includes(u.status)) t += ` (v${u.version})`;
  if (u.status === "error" && u.error) t += `: ${u.error}`;
  if (u.last_checked) t += ` · ตรวจล่าสุด ${timeStr(u.last_checked)}`;
  $("#update-status").textContent = t;
  $("#btn-check-update").disabled = u.status === "disabled" || u.status === "checking" || u.status === "downloading" || u.status === "installing";
}

function openUpdateDetails() {
  const u = state.update;
  $("#upd-title").textContent = `ClipLink เวอร์ชัน ${u.version}`;
  $("#upd-sub").textContent = `เวอร์ชันที่ใช้อยู่ ${u.current}${u.date ? " · ออกเมื่อ " + u.date : ""}`;
  $("#upd-notes").textContent = u.notes || "ไม่มีรายละเอียดการเปลี่ยนแปลง";
  const act = $("#upd-action");
  act.textContent = u.status === "ready" ? "อัปเดตและเปิดใหม่" : "ดาวน์โหลด";
  act.dataset.upd = u.status === "ready" ? "install" : "download";
  openModal("#modal-update");
}

async function updateAction(kind) {
  if (kind === "details") return openUpdateDetails();
  closeModal("#modal-update");
  if (kind === "download") return call("update_download");
  if (kind === "install") {
    try {
      await call("update_install");
    } catch {}
  }
}

function renderActivity() {
  const icons = { sent: "↑", received: "↓", error: "!", info: "•" };
  const list = state.activity;
  $("#activity").innerHTML = list.length
    ? list
        .map(
          (a) => `<li><span class="t">${timeStr(a.time)}</span><span class="k-${a.kind}">${icons[a.kind] ?? "•"}</span>
          <span>${a.peer ? `<b>${esc(a.peer)}</b> · ` : ""}${esc(a.text)}</span></li>`
        )
        .join("")
    : `<li><span></span><span></span><span class="hint">ยังไม่มีกิจกรรม</span></li>`;
}

function renderDiscovered() {
  const d = state.discovered;
  $("#discovered").innerHTML = d.length
    ? d
        .map(
          (x) => `<li><div><b>${esc(x.name)}</b><div class="peer-sub">${esc(x.host)}:${x.port}</div></div>
          <button class="btn small primary" data-host="${esc(x.host)}" data-port="${x.port}">จับคู่</button></li>`
        )
        .join("")
    : `<li class="none">กำลังค้นหา… (ถ้าไม่ขึ้น ให้ใส่ IP ด้านล่าง)</li>`;
}

function fillSettings() {
  const f = $("#settings");
  const s = state.settings;
  f.device_name.value = s.device_name;
  f.hotkey.value = s.hotkey;
  f.mode.value = s.mode;
  f.skip_concealed.checked = s.skip_concealed;
  f.conceal.checked = s.conceal;
  f.clear_after_secs.value = s.clear_after_secs;
  f.port.value = s.port;
  f.auto_update.checked = s.auto_update;
  $("#key-storage").textContent = `กุญแจเข้ารหัสของเครื่องนี้เก็บใน: ${state.me.key_storage}`;
}

// ───────── events: main ─────────
$("#master").addEventListener("change", (e) => call("set_master", { on: e.target.checked }));
$("#btn-send-all").addEventListener("click", () => call("send_now", { target: null }));

$("#peers").addEventListener("change", (e) => {
  const row = e.target.closest(".peer");
  if (!row) return;
  const id = row.dataset.id;
  if (e.target.dataset.act === "toggle") call("set_peer_enabled", { id, on: e.target.checked });
  if (e.target.dataset.act === "direction") call("set_peer_direction", { id, direction: e.target.value });
});

$("#peers").addEventListener("click", (e) => {
  const btn = e.target.closest("button[data-act]");
  if (!btn) return;
  const id = btn.closest(".peer").dataset.id;
  const peer = state.peers.find((p) => p.id === id);
  if (btn.dataset.act === "send") call("send_now", { target: id });
  if (btn.dataset.act === "rename")
    openEdit("เปลี่ยนชื่อเครื่อง", "", peer.name, true, (v) => call("rename_peer", { id, name: v }));
  if (btn.dataset.act === "remove")
    openEdit(
      `ลบ “${peer.name}”?`,
      "เครื่องนี้จะส่งหรือรับ clipboard กับคุณไม่ได้อีก ถ้าต้องการใช้ต่อต้องจับคู่ใหม่",
      "",
      false,
      () => call("remove_peer", { id })
    );
});

// ───────── settings ─────────
const settingsForm = $("#settings");
settingsForm.addEventListener("input", () => (settingsDirty = true));
function cancelRecording() {
  if (recording) stopRecording(recording.prev);
}
function validHotkey(v) {
  return /^((Command|Control|Alt|Shift)\+)+([A-Z0-9]|F\d{1,2}|Space)$/.test(v) || /^F\d{1,2}$/.test(v);
}

settingsForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  cancelRecording();
  if (!validHotkey(settingsForm.hotkey.value)) {
    toast("ปุ่มลัดไม่ถูกต้อง กด “ตั้งปุ่มใหม่” แล้วกดปุ่มที่ต้องการ", "bad");
    return;
  }
  const f = settingsForm;
  const settings = {
    ...state.settings,
    device_name: f.device_name.value,
    hotkey: f.hotkey.value,
    mode: f.mode.value,
    skip_concealed: f.skip_concealed.checked,
    conceal: f.conceal.checked,
    clear_after_secs: Math.max(0, parseInt(f.clear_after_secs.value || "0", 10)),
    port: parseInt(f.port.value || "47800", 10),
    auto_update: f.auto_update.checked,
  };
  await call("update_settings", { settings });
  settingsDirty = false;
  await refresh();
  toast(state.hotkey_error ? "บันทึกแล้ว แต่ตั้งปุ่มลัดไม่สำเร็จ" : "บันทึกการตั้งค่าแล้ว", state.hotkey_error ? "bad" : "ok");
});

// บันทึกปุ่มลัดใหม่: กดปุ่ม "ตั้งปุ่มใหม่" แล้วกดคีย์ที่ต้องการ (ใช้ทั้งหน้าการตั้งค่าและตัวช่วยตั้งค่า)
let recording = null; // { input, prev, done }
function recordInto(input, done) {
  recording = { input, prev: input.value, done };
  input.value = "กดปุ่มที่ต้องการ…";
  input.classList.add("recording");
  input.focus();
}
function stopRecording(v) {
  const r = recording;
  recording = null;
  r.input.value = v;
  r.input.classList.remove("recording");
  if (v !== r.prev && r.done) r.done(v);
}
$("#btn-record").addEventListener("click", () => recordInto(settingsForm.hotkey, () => (settingsDirty = true)));
window.addEventListener("keydown", (e) => {
  if (!recording) return;
  e.preventDefault();
  e.stopPropagation();
  if (e.key === "Escape") {
    stopRecording(recording.prev);
    return;
  }
  let key = null;
  if (/^Key[A-Z]$/.test(e.code)) key = e.code.slice(3);
  else if (/^Digit[0-9]$/.test(e.code)) key = e.code.slice(5);
  else if (/^F([1-9]|1[0-9]|2[0-4])$/.test(e.code)) key = e.code;
  else if (e.code === "Space") key = "Space";
  if (!key) return; // ยังกดแค่ modifier
  const mods = [];
  if (e.metaKey) mods.push("Command");
  if (e.ctrlKey) mods.push("Control");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (mods.length === 0 && !key.startsWith("F")) {
    toast("ปุ่มลัดต้องมี ⌘ ⌃ ⌥ หรือ ⇧ อย่างน้อยหนึ่งปุ่ม", "bad");
    return;
  }
  stopRecording([...mods, key].join("+"));
}, true);

$("#autostart").addEventListener("change", async (e) => {
  try {
    await call("set_autostart", { on: e.target.checked });
    toast(e.target.checked ? "จะเปิด ClipLink อัตโนมัติเมื่อเข้าสู่ระบบ" : "ปิดการเปิดอัตโนมัติแล้ว", "ok");
  } catch {
    e.target.checked = !e.target.checked;
  }
});
$("#btn-wizard").addEventListener("click", () => openWizard());

// ───────── ตัวช่วยตั้งค่าครั้งแรก ─────────
const wz = { step: 0, draft: null, autostart: true };
const wzPages = [...document.querySelectorAll(".wz-page")];

function openWizard() {
  wz.step = 0;
  wz.draft = { ...state.settings };
  wz.autostart = state.settings.onboarded ? state.autostart : true;
  $("#wz-name").value = wz.draft.device_name;
  document.querySelectorAll('input[name="wz-mode"]').forEach((r) => (r.checked = r.value === wz.draft.mode));
  $("#wz-hotkey").value = wz.draft.hotkey;
  $("#wz-conceal").checked = wz.draft.conceal;
  const sel = $("#wz-clear");
  const v = String(wz.draft.clear_after_secs);
  if (![...sel.options].some((o) => o.value === v)) sel.add(new Option(`${v} วินาที`, v));
  sel.value = v;
  $("#wz-autostart").checked = wz.autostart;
  $("#wizard").hidden = false;
  showWizardStep();
}

function readWizard() {
  cancelRecording();
  const d = wz.draft;
  d.device_name = $("#wz-name").value.trim();
  d.mode = document.querySelector('input[name="wz-mode"]:checked')?.value ?? "hotkey";
  if (validHotkey($("#wz-hotkey").value)) d.hotkey = $("#wz-hotkey").value;
  else $("#wz-hotkey").value = d.hotkey;
  d.conceal = $("#wz-conceal").checked;
  d.clear_after_secs = parseInt($("#wz-clear").value, 10);
  wz.autostart = $("#wz-autostart").checked;
}

function showWizardStep() {
  wzPages.forEach((p, i) => p.classList.toggle("active", i === wz.step));
  $("#wz-steps").innerHTML = wzPages
    .map((p, i) => `<li class="${i < wz.step ? "done" : i === wz.step ? "active" : ""}"><span class="n">${i < wz.step ? "✓" : i + 1}</span>${esc(p.dataset.title)}</li>`)
    .join("");
  const last = wz.step === wzPages.length - 1;
  const pairStep = wzPages[wz.step].dataset.title === "จับคู่เครื่อง";
  $("#wz-back").style.visibility = wz.step === 0 || last ? "hidden" : "visible";
  $("#wz-next").textContent = last ? "เริ่มใช้งาน" : pairStep && state.peers.length === 0 ? "ข้ามไปก่อน" : wz.step === 0 ? "เริ่มตั้งค่า" : "ถัดไป";
  $("#wz-count").textContent = `ขั้นตอน ${wz.step + 1} จาก ${wzPages.length}`;
  $("#wz-hk-done").textContent = prettyHotkey(wz.draft.hotkey);
  if (pairStep) renderWizardPairs();
  if (wzPages[wz.step].querySelector("#wz-name")) setTimeout(() => $("#wz-name").focus(), 50);
}

function renderWizardPairs() {
  if ($("#wizard").hidden) return;
  $("#wz-myip").textContent = `${state.me.ip}:${state.me.port}`;
  $("#wz-paired").innerHTML = state.peers.length
    ? state.peers.map((p) => `<li><div><b>${esc(p.name)}</b><div class="peer-sub">${esc(p.host)}</div></div><span class="st-online">✓ จับคู่แล้ว</span></li>`).join("")
    : `<li class="none">ยังไม่มี</li>`;
  $("#wz-discovered").innerHTML = state.discovered.length
    ? state.discovered
        .map((x) => `<li><div><b>${esc(x.name)}</b><div class="peer-sub">${esc(x.host)}:${x.port}</div></div>
          <button class="btn small primary" data-host="${esc(x.host)}" data-port="${x.port}">จับคู่</button></li>`)
        .join("")
    : `<li class="none">กำลังค้นหา… (ถ้าไม่ขึ้น ให้ใส่ IP ด้านล่าง)</li>`;
  if (wzPages[wz.step].dataset.title === "จับคู่เครื่อง")
    $("#wz-next").textContent = state.peers.length ? "ถัดไป" : "ข้ามไปก่อน";
}

async function finishWizard() {
  readWizard();
  try {
    await call("update_settings", { settings: { ...wz.draft, onboarded: true } });
    await call("set_autostart", { on: wz.autostart }).catch(() => {});
  } catch {
    return;
  }
  $("#wizard").hidden = true;
  settingsDirty = false;
  await refresh();
  toast("ตั้งค่าเสร็จแล้ว ClipLink พร้อมใช้งาน", "ok");
}

$("#wz-next").addEventListener("click", async () => {
  readWizard();
  const page = wzPages[wz.step];
  if (page.querySelector("#wz-name") && !wz.draft.device_name) {
    toast("กรุณาตั้งชื่อเครื่อง", "bad");
    return;
  }
  if (wz.step === wzPages.length - 1) return finishWizard();
  // บันทึกการตั้งค่าก่อนถึงขั้นจับคู่ เพื่อให้อีกเครื่องเห็นชื่อใหม่
  if (wzPages[wz.step + 1].dataset.title === "จับคู่เครื่อง") {
    await call("update_settings", { settings: { ...wz.draft } }).catch(() => {});
  }
  wz.step++;
  showWizardStep();
});
$("#wz-back").addEventListener("click", () => {
  readWizard();
  if (wz.step > 0) wz.step--;
  showWizardStep();
});
$("#wz-record").addEventListener("click", () => recordInto($("#wz-hotkey")));
document.querySelectorAll("[data-settings]").forEach((b) =>
  b.addEventListener("click", () => call("open_system_settings", { kind: b.dataset.settings }))
);
$("#wz-discovered").addEventListener("click", (e) => {
  const b = e.target.closest("button[data-host]");
  if (b) startPair(b.dataset.host, parseInt(b.dataset.port, 10));
});
$("#wz-manual").addEventListener("submit", (e) => {
  e.preventDefault();
  startPair(e.target.host.value.trim(), parseInt(e.target.port.value, 10));
});

// ───────── modals ─────────
function openModal(id) { $(id).hidden = false; }
function closeModal(id) { $(id).hidden = true; }
document.querySelectorAll("[data-close]").forEach((b) => b.addEventListener("click", () => closeModal("#" + b.closest(".modal").id)));

$("#btn-add").addEventListener("click", () => {
  renderDiscovered();
  openModal("#modal-add");
});

function startPair(host, port) {
  closeModal("#modal-add");
  waitingInitiator = true;
  pairSession = null;
  $("#pair-title").textContent = "กำลังเชื่อมต่อ…";
  $("#pair-text").textContent = `${host}:${port}`;
  $("#pair-code").innerHTML = '<div class="spinner"></div>';
  $("#pair-buttons").hidden = true;
  openModal("#modal-pair");
  call("pair_start", { host, port });
}

$("#discovered").addEventListener("click", (e) => {
  const b = e.target.closest("button[data-host]");
  if (b) startPair(b.dataset.host, parseInt(b.dataset.port, 10));
});
$("#manual").addEventListener("submit", (e) => {
  e.preventDefault();
  startPair(e.target.host.value.trim(), parseInt(e.target.port.value, 10));
});

function respondPair(accept) {
  if (pairSession == null) {
    closeModal("#modal-pair");
    return;
  }
  call("pair_respond", { session: pairSession, accept });
  if (accept) {
    $("#pair-title").textContent = "รออีกเครื่องยืนยัน…";
    $("#pair-buttons").hidden = true;
  } else {
    closeModal("#modal-pair");
  }
}
$("#pair-yes").addEventListener("click", () => respondPair(true));
$("#pair-no").addEventListener("click", () => respondPair(false));

let editCb = null;
function openEdit(title, text, value, withInput, cb) {
  $("#edit-title").textContent = title;
  $("#edit-text").textContent = text;
  const inp = $("#edit-input");
  inp.hidden = !withInput;
  inp.value = value;
  editCb = cb;
  openModal("#modal-edit");
  if (withInput) setTimeout(() => inp.select(), 30);
}
$("#edit-ok").addEventListener("click", async () => {
  const v = $("#edit-input").value;
  closeModal("#modal-edit");
  if (editCb) await editCb(v);
});
$("#edit-input").addEventListener("keydown", (e) => e.key === "Enter" && $("#edit-ok").click());

// ───────── update ─────────
$("#banners").addEventListener("click", (e) => {
  const b = e.target.closest("[data-upd]");
  if (b) updateAction(b.dataset.upd);
});
$("#upd-action").addEventListener("click", (e) => updateAction(e.target.dataset.upd));
$("#btn-check-update").addEventListener("click", () => call("update_check"));
listen("update-progress", ({ payload: pct }) => {
  const bar = $("#upd-bar");
  if (bar) bar.style.width = pct + "%";
  const t = $("#upd-pct");
  if (t) t.textContent = pct + "%";
});

// ───────── backend events ─────────
listen("state-changed", () => refresh());

listen("pair-request", ({ payload: p }) => {
  pairSession = p.session;
  waitingInitiator = false;
  $("#pair-title").textContent = p.role === "initiator" ? `จับคู่กับ “${p.peer_name}”` : `“${p.peer_name}” ขอจับคู่กับเครื่องนี้`;
  $("#pair-text").textContent = "ตรวจว่าอีกเครื่องแสดงรหัสเดียวกันนี้ แล้วกดยืนยันทั้งสองเครื่อง";
  $("#pair-code").textContent = p.code;
  $("#pair-buttons").hidden = false;
  openModal("#modal-pair");
});

listen("pair-done", ({ payload: d }) => {
  const mine = d.session === pairSession || (d.session === 0 && waitingInitiator);
  if (mine) {
    closeModal("#modal-pair");
    pairSession = null;
    waitingInitiator = false;
  }
  toast(d.message, d.ok ? "ok" : "bad");
  refresh();
});

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && !recording) {
    ["#modal-add", "#modal-edit", "#modal-update"].forEach(closeModal);
  }
});

refresh().then(() => {
  if (!state.settings.onboarded) openWizard();
});
