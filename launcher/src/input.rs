//! 统一输入层：读取 UEFI 标准键盘（包含 UsbXbox360Dxe 映射后的手柄按键与音量键），
//! 并支持可选的鼠标/指针输入。

use uefi::boot::{self, ScopedProtocol};
use uefi::proto::console::pointer::Pointer;
use uefi::proto::console::text::{Key, ScanCode};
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
    pointer: Option<ScopedProtocol<Pointer>>,
    prev_left_btn: bool,
    acc_dy: i32,
}

impl InputState {
    pub fn init() -> Self {
        let pointer = boot::get_handle_for_protocol::<Pointer>()
            .ok()
            .and_then(|h| boot::open_protocol_exclusive::<Pointer>(h).ok());
        Self {
            pointer,
            prev_left_btn: false,
            acc_dy: 0,
        }
    }

    pub fn poll(&mut self) -> Event {
        let key_ev = system::with_stdin(|stdin| match stdin.read_key() {
            Ok(Some(k)) => Some(k),
            _ => None,
        });

        if let Some(key) = key_ev {
            return match key {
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
            };
        }

        if let Some(ref mut ptr) = self.pointer {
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

        Event::None
    }
}
