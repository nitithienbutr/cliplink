// ไม่เปิดหน้าต่าง console บน Windows ตอน release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    cliplink_lib::run()
}
