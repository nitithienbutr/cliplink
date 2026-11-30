fn main() {
    // รหัส build ที่แสดงคู่กับเลขเวอร์ชัน เช่น "v0.3.0 (build 12 · a1b2c3d)"
    // ใช้แยก build ทดสอบที่เลขเวอร์ชันเดียวกันออกจากกัน
    // - บน GitHub Actions: workflow ตั้ง CLIPLINK_BUILD ให้
    // - บนเครื่อง: ใช้ commit ล่าสุดจาก git (ถ้ามี) ไม่งั้นเป็น "dev"
    println!("cargo:rerun-if-env-changed=CLIPLINK_BUILD");
    let build = std::env::var("CLIPLINK_BUILD")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::process::Command::new("git")
                .args(["rev-parse", "--short=7", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| format!("dev · {}", String::from_utf8_lossy(&o.stdout).trim()))
        })
        .unwrap_or_else(|| "dev".into());
    println!("cargo:rustc-env=CLIPLINK_BUILD={build}");
    tauri_build::build()
}
