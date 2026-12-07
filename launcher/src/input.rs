//! 统一输入层：读取标准 ConIn 以及所有已挂载的 SimpleTextInput 句柄（确保启动后动态加载的
//! UsbXbox360Dxe.efi 手柄按键无需 ConSplitter 重连也能被直接读取），并兼容指针输入。

use alloc::vec::Vec;
use uefi::Handle;
use uefi::boot::{self, OpenProtocolAttributes, OpenProtocolParams};
use uefi::proto::console::pointer::Pointer;
use uefi::proto::console::text::{Input, Key, ScanCode};
use uefi::system;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    None,
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    ToggleLang,
    Rescue,
}

pub struct InputState {
    text_handles: Vec<Handle>,
    pointer_handles: Vec<Handle>,
    prev_left_btn: bool,
    acc_dy: i32,
}

impl InputState {
    pub fn init() -> Self {
        // 枚举所有 SimpleTextInput 与 SimplePointer 句柄，但不独占打开（避免阻塞子引导程序如 winload.efi）
        let text_handles = boot::find_handles::<Input>().unwrap_or_default();
        let pointer_handles = boot::find_handles::<Pointer>().unwrap_or_default();
        Self {
            text_handles,
            pointer_handles,
            prev_left_btn: false,
            acc_dy: 0,
        }
    }

    /// 重新扫描 SimpleTextInput 与 SimplePointer 句柄，使热插拔或延迟枚举的 USB 手柄/键盘即时生效。
    pub fn refresh_handles(&mut self) {
        self.text_handles = boot::find_handles::<Input>().unwrap_or_default();
        self.pointer_handles = boot::find_handles::<Pointer>().unwrap_or_default();
    }

    pub fn poll(&mut self) -> Event {
        // 1. 先查固件标准 ConIn
        let mut key_ev = system::with_stdin(|stdin| match stdin.read_key() {
            Ok(Some(k)) => Some(k),
            _ => None,
        });

        // 2. 若 ConIn 无按键，轮询所有已注册的 SimpleTextInput 设备（包括 UsbXbox360Dxe 暴露的手柄键盘）
        if key_ev.is_none() {
            for &h in &self.text_handles {
                let res = unsafe {
                    boot::open_protocol::<Input>(
                        OpenProtocolParams {
                            handle: h,
                            agent: boot::image_handle(),
                            controller: None,
                        },
                        OpenProtocolAttributes::GetProtocol,
                    )
                };
                if let Ok(mut inp) = res {
                    if let Ok(Some(k)) = inp.read_key() {
                        key_ev = Some(k);
                        break;
                    }
                }
            }
        }

        if let Some(key) = key_ev {
            return map_key(key);
        }

        // 3. 轮询指针设备（鼠标/摇杆鼠标模式）
        for &h in &self.pointer_handles {
            let res = unsafe {
                boot::open_protocol::<Pointer>(
                    OpenProtocolParams {
                        handle: h,
                        agent: boot::image_handle(),
                        controller: None,
                    },
                    OpenProtocolAttributes::GetProtocol,
                )
            };
            if let Ok(mut ptr) = res {
                if let Ok(Some(st)) = ptr.read_state() {
                    let left: bool = st.left_button.into();
                    let right: bool = st.right_button.into();
                    let clicked = left && !self.prev_left_btn;
                    self.prev_left_btn = left;
                    if clicked {
                        return Event::Confirm;
                    }
                    if right {
                        return Event::Back;
                    }
                    self.acc_dy += st.relative_movement_y;
                    if self.acc_dy > 40 {
                        self.acc_dy = 0;
                        return Event::Down;
                    } else if self.acc_dy < -40 {
                        self.acc_dy = 0;
                        return Event::Up;
                    }
                }
            }
        }

        Event::None
    }
}

fn map_key(key: Key) -> Event {
    match key {
        Key::Special(ScanCode::UP)
        | Key::Special(ScanCode::VOLUME_UP)
        | Key::Special(ScanCode::PAGE_UP) => Event::Up,
        Key::Special(ScanCode::DOWN)
        | Key::Special(ScanCode::VOLUME_DOWN)
        | Key::Special(ScanCode::PAGE_DOWN) => Event::Down,
        Key::Special(ScanCode::LEFT) => Event::Left,
        Key::Special(ScanCode::RIGHT) => Event::Right,
        Key::Special(ScanCode::ESCAPE) => Event::Back,
        Key::Special(ScanCode::FUNCTION_2) => Event::Rescue,
        Key::Printable(ch) => {
            let c = char::from(ch);
            match c {
                'w' | 'W' | 'k' | 'K' => Event::Up,
                's' | 'S' | 'j' | 'J' => Event::Down,
                'a' | 'A' | 'h' | 'H' => Event::Left,
                'd' | 'D' => Event::Right,
                '\r' | '\n' | ' ' => Event::Confirm,
                '\x08' | 'b' | 'B' | 'q' | 'Q' => Event::Back,
                'l' | 'L' => Event::ToggleLang,
                'r' | 'R' => Event::Rescue,
                _ => Event::None,
            }
        }
        _ => Event::None,
    }
}
