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
        countdown: if cfg.timeout > 0 && initial_err.is_none() && held_key == Event::None {
            Some(cfg.timeout)
        } else {
            None
        },
        error: initial_err,
        in_advanced: false,
        advanced_items: Vec::new(),
        advanced_selected: 0,
    };

    // 8. 事件主循环（20ms 轮询一次，约 50Hz）
    let mut dirty = true;
    let mut ticks_in_sec = 0u32;

    loop {
        if dirty {
            if render_ctx.is_none() {
                render_ctx = RenderCtx::init(&cfg, self_vol);
            }
            if let Some(ref mut ctx) = render_ctx {
                ui::render(&mut ctx.canvas, &mut ctx.text, &cfg, &items, &ui);
                ctx.canvas.present(&mut ctx.disp);
            }
            dirty = false;
        }

        boot::stall(Duration::from_millis(20));
        let ev = input.poll();

        if ev != Event::None {
            ui.countdown = None;
            ticks_in_sec = 0;

            if ui.in_advanced {
                match ev {
                    Event::Up => {
                        if !ui.advanced_items.is_empty() {
                            ui.advanced_selected = if ui.advanced_selected == 0 {
                                ui.advanced_items.len() - 1
                            } else {
                                ui.advanced_selected - 1
                            };
                            dirty = true;
                        }
                    }
                    Event::Down => {
                        if !ui.advanced_items.is_empty() {
                            ui.advanced_selected = (ui.advanced_selected + 1) % ui.advanced_items.len();
                            dirty = true;
                        }
                    }
                    Event::Back => {
                        ui.in_advanced = false;
                        dirty = true;
                    }
                    Event::Confirm => {
                        if let Some((vol, _, path)) = ui.advanced_items.get(ui.advanced_selected).cloned() {
                            flush_log(self_vol, &cfg);
                            render_ctx = None;
                            if let Err(e) = bootload::chainload_on(vol, &path, "") {
                                ui.error = Some(e);
                                ui.in_advanced = false;
                            }
                            dirty = true;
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
                    dirty = true;
                }
                Event::Down => {
                    ui.selected = (ui.selected + 1) % items.len();
                    dirty = true;
                }
                Event::ToggleLang => {
                    ui.lang = match ui.lang {
                        Lang::Zh => Lang::En,
                        Lang::En => Lang::Zh,
                    };
                    dirty = true;
                }
                Event::Rescue => {
                    ui.advanced_items = volumes::scan_all_efi_binaries();
                    ui.advanced_selected = 0;
                    ui.in_advanced = true;
                    dirty = true;
                }
                Event::Confirm => {
                    if let Some(res) = activate_selected(&cfg, &items, &mut ui, self_vol, &mut render_ctx) {
                        return res;
                    }
                    dirty = true;
                }
                _ => {}
            }
        } else if let Some(sec) = ui.countdown {
            ticks_in_sec += 1;
            if ticks_in_sec >= 50 {
                ticks_in_sec = 0;
                if sec <= 1 {
                    ui.countdown = None;
                    if let Some(res) = activate_selected(&cfg, &items, &mut ui, self_vol, &mut render_ctx) {
                        return res;
                    }
                    dirty = true;
                } else {
                    ui.countdown = Some(sec - 1);
                    dirty = true;
                }
            }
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
}

fn activate_selected(
    cfg: &Config,
    items: &[MenuItem],
    ui: &mut UiState,
    self_vol: Option<uefi::Handle>,
    render_ctx: &mut Option<RenderCtx>,
) -> Option<Status> {
    let item = items.get(ui.selected)?;
    match item.kind {
        MenuKind::ConfigEntry(idx) => {
            let entry = cfg.entries.get(idx)?;
            if matches!(entry.action, Action::Exit) {
                flush_log(self_vol, cfg);
                return Some(Status::SUCCESS);
            }
            if entry.action.is_os() {
                let _ = state::set(state::LAST, &entry.id);
            }
            flush_log(self_vol, cfg);
            // 启动子系统前彻底释放字体缓存、软渲染画布与 GOP 协议句柄，清出大块连续 UEFI 内存
            *render_ctx = None;
            if let Err(e) = bootload::launch(entry) {
                ui.error = Some(e);
            }
            None
        }
        MenuKind::AdvancedBoot => {
            ui.advanced_items = volumes::scan_all_efi_binaries();
            ui.advanced_selected = 0;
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
