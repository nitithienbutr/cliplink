//! อ่าน/เขียน clipboard
//! macOS ใช้ NSPasteboard โดยตรง เพื่อให้:
//!   - รู้ว่า clipboard เปลี่ยนจาก changeCount (ไม่ต้องอ่านเนื้อหาทุกรอบ)
//!   - ใส่ type `org.nspasteboard.ConcealedType` ให้ clipboard manager ไม่บันทึกรหัสผ่าน
//!   - รู้ว่าข้อความที่ copy มาจาก password manager (มี Concealed/Transient type)
//! OS อื่นใช้ arboard เป็น fallback (ไว้สำหรับทดสอบ/ขยายในอนาคต)

#[cfg(target_os = "macos")]
mod imp {
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    use objc2_foundation::NSString;

    const CONCEALED: &str = "org.nspasteboard.ConcealedType";
    const TRANSIENT: &str = "org.nspasteboard.TransientType";

    pub fn change_count() -> i64 {
        autoreleasepool(|_| NSPasteboard::generalPasteboard().changeCount() as i64)
    }

    pub fn read_text() -> Option<String> {
        autoreleasepool(|_| {
            let pb = NSPasteboard::generalPasteboard();
            let ty = unsafe { NSPasteboardTypeString };
            pb.stringForType(ty).map(|s| s.to_string())
        })
    }

    pub fn is_concealed() -> bool {
        autoreleasepool(|_| {
            let pb = NSPasteboard::generalPasteboard();
            match pb.types() {
                Some(types) => types.iter().any(|t| {
                    let s = t.to_string();
                    s == CONCEALED || s == TRANSIENT
                }),
                None => false,
            }
        })
    }

    /// เขียนข้อความ แล้วคืน changeCount หลังเขียน
    pub fn write_text(text: &str, conceal: bool) -> i64 {
        autoreleasepool(|_| {
            let pb = NSPasteboard::generalPasteboard();
            pb.clearContents();
            let ty = unsafe { NSPasteboardTypeString };
            pb.setString_forType(&NSString::from_str(text), ty);
            if conceal {
                pb.setString_forType(&NSString::from_str(""), &NSString::from_str(CONCEALED));
            }
            pb.changeCount() as i64
        })
    }

    pub fn clear() {
        autoreleasepool(|_| {
            NSPasteboard::generalPasteboard().clearContents();
        })
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    fn cb() -> Option<arboard::Clipboard> {
        arboard::Clipboard::new().ok()
    }

    pub fn read_text() -> Option<String> {
        cb()?.get_text().ok()
    }

    /// OS อื่นไม่มี changeCount จึงใช้ hash ของเนื้อหาแทน
    pub fn change_count() -> i64 {
        let mut h = DefaultHasher::new();
        read_text().unwrap_or_default().hash(&mut h);
        h.finish() as i64
    }

    pub fn is_concealed() -> bool {
        false
    }

    pub fn write_text(text: &str, _conceal: bool) -> i64 {
        if let Some(mut c) = cb() {
            let _ = c.set_text(text.to_string());
        }
        change_count()
    }

    pub fn clear() {
        if let Some(mut c) = cb() {
            let _ = c.clear();
        }
    }
}

pub use imp::*;
