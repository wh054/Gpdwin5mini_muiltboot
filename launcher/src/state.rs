//! 持久状态：保存在 UEFI 变量里（自定义厂商 GUID，不碰任何固件已有变量）。
//!
//! * `PocketBootLast`    —— 上次启动的条目 id（非易失）
//! * `PocketBootOneShot` —— 一次性启动请求，读到后立即删除；
//!   由系统里的小工具写入，实现“重启到 Android”之类的功能。

use alloc::string::String;
use uefi::runtime::{self, VariableAttributes, VariableVendor};
use uefi::{cstr16, guid, CStr16};

pub const VENDOR: VariableVendor = VariableVendor(guid!("8c1e0a6d-3b5f-4d2e-9a47-5f0b6c2d9e11"));

pub const LAST: &CStr16 = cstr16!("PocketBootLast");
pub const ONESHOT: &CStr16 = cstr16!("PocketBootOneShot");

pub fn get(name: &CStr16) -> Option<String> {
    let (data, _) = runtime::get_variable_boxed(name, &VENDOR).ok()?;
    let s = core::str::from_utf8(&data).ok()?;
    let s = s.trim_end_matches('\0').trim();
    if s.is_empty() {
        None
    } else {
        Some(String::from(s))
    }
}

pub fn set(name: &CStr16, value: &str) -> bool {
    // 值没变就不写，减少 NVRAM 磨损。
    if get(name).as_deref() == Some(value) {
        return true;
    }
    let attrs = VariableAttributes::NON_VOLATILE
        | VariableAttributes::BOOTSERVICE_ACCESS
        | VariableAttributes::RUNTIME_ACCESS;
    runtime::set_variable(name, &VENDOR, attrs, value.as_bytes()).is_ok()
}

pub fn delete(name: &CStr16) {
    let _ = runtime::delete_variable(name, &VENDOR);
}
