//! 极简内存日志：真机上看不到串口，所以把日志攒起来，需要时写到 ESP 的 log.txt。

use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

struct Log(RefCell<Vec<String>>);
// SAFETY: UEFI 启动阶段是单线程的。
unsafe impl Sync for Log {}

static LOG: Log = Log(RefCell::new(Vec::new()));

pub fn push(msg: String) {
    if let Ok(mut v) = LOG.0.try_borrow_mut() {
        if v.len() < 2000 {
            v.push(msg);
        }
    }
}

pub fn dump() -> String {
    let mut out = String::new();
    if let Ok(v) = LOG.0.try_borrow() {
        for l in v.iter() {
            out.push_str(l);
            out.push_str("\r\n");
        }
    }
    out
}

#[macro_export]
macro_rules! plog {
    ($($arg:tt)*) => {
        $crate::logbuf::push(alloc::format!($($arg)*))
    };
}
