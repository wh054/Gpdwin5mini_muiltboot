//! PocketBoot —— 掌机友好的 UEFI 启动器。
//!
//! 固件 → PocketBoot（本程序）→ Windows / SteamOS(Bazzite) / Android。
//! 不修改固件，只是 ESP 上的一个 EFI 应用。

#![no_std]
#![no_main]

extern crate alloc;

mod app;
mod bootload;
mod config;
mod gfx;
mod input;
mod logbuf;
mod state;
mod text;
mod ui;
mod volumes;

use uefi::prelude::*;

#[entry]
fn main() -> Status {
    let _ = uefi::helpers::init();
    // 固件在启动 Boot#### 时会开 5 分钟看门狗，停在菜单里太久会被强制重启，先关掉。
    let _ = boot::set_watchdog_timer(0, 0x10000, None);
    app::run()
}
