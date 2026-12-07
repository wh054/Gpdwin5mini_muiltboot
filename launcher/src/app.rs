//! PocketBoot 主循环：读配置、加载手柄驱动、处理一次性启动、渲染菜单与倒计时。

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;
use uefi::{Status, boot};

use crate::config::{self, Action, Config, Lang};
use crate::gfx::{Canvas, Display};
use crate::input::{Event, InputState};
use crate::text::TextRenderer;
use crate::ui::{self, MenuItem, MenuKind, UiState};
use crate::{bootload, plog, state, volumes};

const CONFIG_PATH: &str = "\\EFI\\pocketboot\\config.ini";
const LOG_PATH: &str = "\\EFI\\pocketboot\\pocketboot.log";

pub fn run() -> Status {
    let self_vol = volumes::self_volume_handle();

    // 1. 读取配置（找不到时回退到内置默认配置）
    let (cfg, parse_err) = load_config(self_vol);

    // 2. 加载额外 DXE 驱动（例如 UsbXbox360Dxe.efi 让 XInput 手柄变键盘/鼠标）
    bootload::load_drivers(&cfg.drivers);

    // 3. 检查一次性启动请求（由 Windows/Linux companion 工具写入）
    let mut initial_err = parse_err;
    if let Some(target_id) = state::get(state::ONESHOT) {
        state::delete(state::ONESHOT);
        plog!("oneshot boot requested: {}", target_id);
        if let Some(entry) = cfg.entries.iter().find(|e| e.id.eq_ignore_ascii_case(&target_id)) {
            if entry.action.is_os() {
                let _ = state::set(state::LAST, &entry.id);
            }
            match bootload::launch(entry) {
                Ok(()) => return Status::SUCCESS,
                Err(e) => {
                    initial_err = Some(e);
                }
            }
        } else {
            initial_err = Some(format!("OneShot 指定的条目不存在: {}", target_id));
        }
    }

    // 4. 计算默认选中项
    let default_idx = resolve_default_index(&cfg);

    // 5. timeout == 0 且无错误时直接启动（若此时没有按下任何键）
    let mut input = InputState::init();
    let held_key = input.poll();
    if cfg.timeout == 0 && initial_err.is_none() && held_key == Event::None {
        if let Some(entry) = cfg.entries.get(default_idx) {
            if entry.action.is_os() {
                let _ = state::set(state::LAST, &entry.id);
            }
            if let Err(e) = bootload::launch(entry) {
                initial_err = Some(e);
            } else if matches!(entry.action, Action::Exit) {
                return Status::SUCCESS;
            }
        }
    }

    // 6. 检查各 OS 条目文件是否存在
    let availability: Vec<bool> = cfg
        .entries
        .iter()
        .map(|e| match &e.action {
            Action::Chain { path, .. } => volumes::resolve_volume(&e.volume, path).is_some(),
            Action::Linux { kernel, .. } => volumes::resolve_volume(&e.volume, kernel).is_some(),
            _ => true,
        })
        .collect();
    let items = MenuItem::build_list(&cfg, &availability);

    // 7. 初始化显示与字体（封装为 Option，以便在启动子系统前先彻底释放 17MB 字体与帧缓冲内存，避免 Windows winload 报 0xc0000017）
    let mut render_ctx = RenderCtx::init(&cfg, self_vol);
    if render_ctx.is_none() {
        plog!("GOP init failed");
        flush_log(self_vol, &cfg);
        return Status::DEVICE_ERROR;
    }

    let selected = items
        .iter()
        .position(|m| matches!(m.kind, MenuKind::ConfigEntry(i) if i == default_idx))
        .unwrap_or(0);

    let mut ui = UiState {
        lang: cfg.language,
        selected,
        cursor_pos: selected as f32,
        countdown: if cfg.timeout > 0 && initial_err.is_none() && held_key == Event::None {
            Some(cfg.timeout)
        } else {
            None
        },
        error: initial_err,
        in_advanced: false,
        advanced_items: Vec::new(),
        advanced_selected: 0,
        adv_cursor_pos: 0.0,
    };

    // 8. 标定 CPU TSC 时钟（用于精确 60fps 帧定时，避免“渲染耗时 + 固定 stall”拖成 30fps）
    let clock = FrameClock::calibrate();

    // 9. 事件主循环（动画期间精准 60fps 局部脏矩形刷新，静止时 20ms 低功耗轮询）
    let mut dirty_full = true;
    let mut dirty_cursor = false;
    let mut first_frame = true;
    let mut elapsed_us = 0u64;
    let mut gamepad_ready = !bootload::has_loaded_drivers() || bootload::has_xinput_usb_device();
    let mut usb_retry_us = 0u64;
    let mut usb_retry_count = 0u32;

    loop {
        let frame_start = clock.now();

        if dirty_full || dirty_cursor {
            if render_ctx.is_none() {
                render_ctx = RenderCtx::init(&cfg, self_vol);
                dirty_full = true;
            }
            if let Some(ref mut ctx) = render_ctx {
                if dirty_full {
                    ui::render(&mut ctx.canvas, &mut ctx.text, &cfg, &items, &ui);
                    if first_frame {
                        ctx.fade_in(&clock, 12);
                        first_frame = false;
                    } else {
                        ctx.canvas.present(&mut ctx.disp);
                    }
                } else if dirty_cursor {
                    let (rx, ry, rw, rh) =
                        ui::render_cursor_dirty(&mut ctx.canvas, &mut ctx.text, &items, &ui);
                    ctx.canvas.present_rect(&mut ctx.disp, rx, ry, rw, rh);
                }
            }
            dirty_full = false;
            dirty_cursor = false;
        }

        // 推进选中条缓动插值动画（纯滑动帧只触发左侧列表局部脏矩形重绘）
        let animating = step_cursor_animation(&mut ui);
        if animating {
            dirty_cursor = true;
        }

        // 精确按目标帧周期补足剩余睡眠时间：动画帧 16.667ms (60fps)，静止帧 20ms
        let target_us: u64 = if animating { 16_667 } else { 20_000 };
        let frame_us = clock.pace_frame(frame_start, target_us);

        // 若启动时尚未枚举到 XInput 手柄（如 Windows 热重启后内置 USB Hub 需 1~3 秒恢复），
        // 在主循环中非阻塞重探 USB 并刷新输入句柄，找到后立即停止重试。
        if !gamepad_ready && usb_retry_count < 12 {
            usb_retry_us += frame_us;
            if usb_retry_us >= 500_000 {
                usb_retry_us = 0;
                usb_retry_count += 1;
                let found = if usb_retry_count == 3 || usb_retry_count == 6 {
                    bootload::reprobe_usb_controllers()
                } else {
                    bootload::connect_usb_devices()
                };
                input.refresh_handles();
                if found {
                    plog!("gamepad became ready after {} retries", usb_retry_count);
                    gamepad_ready = true;
                }
            }
        }

        let ev = input.poll();

        if ev != Event::None {
            ui.countdown = None;
            elapsed_us = 0;

            if ui.in_advanced {
                match ev {
                    Event::Up => {
                        if !ui.advanced_items.is_empty() {
                            ui.advanced_selected = if ui.advanced_selected == 0 {
                                ui.advanced_items.len() - 1
                            } else {
                                ui.advanced_selected - 1
                            };
                            dirty_cursor = true;
                        }
                    }
                    Event::Down => {
                        if !ui.advanced_items.is_empty() {
                            ui.advanced_selected = (ui.advanced_selected + 1) % ui.advanced_items.len();
                            dirty_cursor = true;
                        }
                    }
                    Event::Back => {
                        ui.in_advanced = false;
                        dirty_full = true;
                    }
                    Event::Confirm => {
                        if let Some((vol, _, path)) = ui.advanced_items.get(ui.advanced_selected).cloned() {
                            flush_log(self_vol, &cfg);
                            if let Some(ref mut ctx) = render_ctx {
                                ctx.fade_out(&clock, 12);
                            }
                            render_ctx = None;
                            if let Err(e) = bootload::chainload_on(vol, &path, "") {
                                ui.error = Some(e);
                                ui.in_advanced = false;
                            }
                            first_frame = true;
                            dirty_full = true;
                        }
                    }
                    _ => {}
                }
                continue;
            }

            ui.error = None;
            match ev {
                Event::Up => {
                    ui.selected = if ui.selected == 0 {
                        items.len() - 1
                    } else {
                        ui.selected - 1
                    };
                    dirty_full = true;
                }
                Event::Down => {
                    ui.selected = (ui.selected + 1) % items.len();
                    dirty_full = true;
                }
                Event::ToggleLang => {
                    ui.lang = match ui.lang {
                        Lang::Zh => Lang::En,
                        Lang::En => Lang::Zh,
                    };
                    dirty_full = true;
                }
                Event::Rescue => {
                    ui.advanced_items = volumes::scan_all_efi_binaries();
                    ui.advanced_selected = 0;
                    ui.adv_cursor_pos = 0.0;
                    ui.in_advanced = true;
                    dirty_full = true;
                }
                Event::Confirm => {
                    if let Some(res) = activate_selected(&cfg, &items, &mut ui, self_vol, &mut render_ctx, &clock) {
                        return res;
                    }
                    if render_ctx.is_none() {
                        first_frame = true;
                    }
                    dirty_full = true;
                }
                _ => {}
            }
        } else if let Some(sec) = ui.countdown {
            elapsed_us += frame_us;
            if elapsed_us >= 1_000_000 {
                elapsed_us -= 1_000_000;
                if sec <= 1 {
                    ui.countdown = None;
                    if let Some(res) = activate_selected(&cfg, &items, &mut ui, self_vol, &mut render_ctx, &clock) {
                        return res;
                    }
                    if render_ctx.is_none() {
                        first_frame = true;
                    }
                    dirty_full = true;
                } else {
                    ui.countdown = Some(sec - 1);
                    dirty_full = true;
                }
            }
        }
    }
}

/// 基于 x86_64 TSC 的微秒级帧时钟，用于扣除渲染与显存拷贝耗时后精确稳住 60fps。
struct FrameClock {
    ticks_per_us: u64,
}

impl FrameClock {
    fn calibrate() -> Self {
        let t0 = Self::rdtsc();
        boot::stall(Duration::from_millis(10));
        let t1 = Self::rdtsc();
        let diff = t1.saturating_sub(t0);
        // 10ms = 10_000us；保底 1000 ticks/us (1GHz) 防止极端虚拟机异常除零
        let ticks_per_us = (diff / 10_000).max(100);
        Self { ticks_per_us }
    }

    #[inline(always)]
    fn rdtsc() -> u64 {
        #[cfg(target_arch = "x86_64")]
        unsafe {
            core::arch::x86_64::_rdtsc()
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            0
        }
    }

    #[inline(always)]
    fn now(&self) -> u64 {
        Self::rdtsc()
    }

    /// 扣除本帧已消耗时间，仅补睡剩余微秒，返回本帧实际总耗时（us）。
    fn pace_frame(&self, start_tsc: u64, target_us: u64) -> u64 {
        let spent_us = Self::rdtsc().saturating_sub(start_tsc) / self.ticks_per_us;
        if spent_us < target_us {
            let rem = target_us - spent_us;
            boot::stall(Duration::from_micros(rem));
            target_us
        } else {
            spent_us
        }
    }
}

struct RenderCtx {
    disp: Display,
    canvas: Canvas,
    text: TextRenderer,
}

impl RenderCtx {
    fn init(cfg: &Config, self_vol: Option<uefi::Handle>) -> Option<Self> {
        let disp = Display::init(cfg.resolution, cfg.rotation)?;
        let (lw, lh) = disp.logical_size();
        let canvas = Canvas::new(lw, lh);
        let font_bytes = self_vol.and_then(|v| volumes::read_file_on(v, &cfg.font));
        let text = TextRenderer::new(font_bytes);
        Some(Self { disp, canvas, text })
    }

    /// 精确 60fps 平滑淡入（ease-out 曲线），消除切入菜单时的突兀硬切。
    fn fade_in(&mut self, clock: &FrameClock, steps: u32) {
        let n = steps.max(1);
        for i in 1..=n {
            let t0 = clock.now();
            let t = (i as f32) / (n as f32);
            let eased = 1.0 - (1.0 - t) * (1.0 - t);
            let b = (eased * 255.0) as u8;
            self.canvas.present_with_brightness(&mut self.disp, b);
            if i < n {
                clock.pace_frame(t0, 16_667);
            }
        }
    }

    /// 精确 60fps 平滑淡出至纯黑（ease-in-out 曲线），彻底清空 GOP 显存，避免子系统画面残留。
    fn fade_out(&mut self, clock: &FrameClock, steps: u32) {
        let n = steps.max(1);
        for i in 1..=n {
            let t0 = clock.now();
            let t = (i as f32) / (n as f32);
            let eased = 1.0 - t * t;
            let b = if i == n { 0 } else { (eased * 255.0) as u8 };
            self.canvas.present_with_brightness(&mut self.disp, b);
            if i < n {
                clock.pace_frame(t0, 16_667);
            }
        }
    }
}

/// 推进选中高亮框的平滑缓动插值（按 60fps 调优系数 0.25）；若仍在运动中返回 true。
fn step_cursor_animation(ui: &mut UiState) -> bool {
    if ui.in_advanced {
        let target = ui.advanced_selected as f32;
        let diff = target - ui.adv_cursor_pos;
        if libm::fabsf(diff) > 0.006 {
            ui.adv_cursor_pos += diff * 0.25;
            true
        } else if ui.adv_cursor_pos != target {
            ui.adv_cursor_pos = target;
            true
        } else {
            false
        }
    } else {
        let target = ui.selected as f32;
        let diff = target - ui.cursor_pos;
        if libm::fabsf(diff) > 0.006 {
            ui.cursor_pos += diff * 0.25;
            true
        } else if ui.cursor_pos != target {
            ui.cursor_pos = target;
            true
        } else {
            false
        }
    }
}

fn activate_selected(
    cfg: &Config,
    items: &[MenuItem],
    ui: &mut UiState,
    self_vol: Option<uefi::Handle>,
    render_ctx: &mut Option<RenderCtx>,
    clock: &FrameClock,
) -> Option<Status> {
    let item = items.get(ui.selected)?;
    match item.kind {
        MenuKind::ConfigEntry(idx) => {
            let entry = cfg.entries.get(idx)?;
            if matches!(entry.action, Action::Exit) {
                if let Some(ref mut ctx) = render_ctx {
                    ctx.fade_out(clock, 12);
                }
                flush_log(self_vol, cfg);
                return Some(Status::SUCCESS);
            }
            if entry.action.is_os() {
                let _ = state::set(state::LAST, &entry.id);
            }
            flush_log(self_vol, cfg);
            // 先平滑淡出至纯黑（清空 GOP 显存），再彻底释放字体缓存、画布与 GOP 句柄
            if let Some(ref mut ctx) = render_ctx {
                ctx.fade_out(clock, 12);
            }
            *render_ctx = None;
            if let Err(e) = bootload::launch(entry) {
                ui.error = Some(e);
            }
            None
        }
        MenuKind::AdvancedBoot => {
            ui.advanced_items = volumes::scan_all_efi_binaries();
            ui.advanced_selected = 0;
            ui.adv_cursor_pos = 0.0;
            ui.in_advanced = true;
            None
        }
        MenuKind::ToggleLang => {
            ui.lang = match ui.lang {
                Lang::Zh => Lang::En,
                Lang::En => Lang::Zh,
            };
            None
        }
    }
}

fn load_config(self_vol: Option<uefi::Handle>) -> (Config, Option<String>) {
    if let Some(vol) = self_vol {
        if let Some(bytes) = volumes::read_file_on(vol, CONFIG_PATH) {
            if let Ok(text) = core::str::from_utf8(&bytes) {
                match config::parse(text) {
                    Ok(c) => return (c, None),
                    Err(e) => {
                        plog!("config.ini parse error: {}", e);
                        let fallback = config::parse(config::DEFAULT_CONFIG).unwrap_or_default();
                        return (fallback, Some(format!("config.ini 解析错误（已用默认配置）：{}", e)));
                    }
                }
            }
        }
    }
    (config::parse(config::DEFAULT_CONFIG).unwrap_or_default(), None)
}

fn resolve_default_index(cfg: &Config) -> usize {
    let target = if cfg.default.eq_ignore_ascii_case("@last") {
        state::get(state::LAST)
    } else {
        Some(cfg.default.clone())
    };
    if let Some(id) = target {
        if let Some(pos) = cfg.entries.iter().position(|e| e.id.eq_ignore_ascii_case(&id)) {
            return pos;
        }
    }
    0
}

fn flush_log(self_vol: Option<uefi::Handle>, cfg: &Config) {
    if !cfg.log {
        return;
    }
    if let Some(vol) = self_vol {
        let content = crate::logbuf::dump();
        let _ = volumes::write_file_on(vol, LOG_PATH, content.as_bytes());
    }
}
