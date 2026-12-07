//! kShimC 风格的掌机图形启动菜单、右侧星轨徽章面板、错误提示与高级启动（EFI 扫描）视图。

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use uefi::Handle;

use crate::config::{Action, Config, Entry, Lang};
use crate::gfx::{Canvas, Color};
use crate::text::TextRenderer;

// 配色方案（深海军蓝 + 暖金色强调）
const BG: Color = Color::rgb(14, 27, 51);
const PANEL_BG: Color = Color::rgb(18, 34, 62);
const ROW_SEL_BG: Color = Color::rgb(34, 59, 102);
const GOLD: Color = Color::rgb(216, 178, 110);
const GOLD_DIM: Color = Color::rgb(138, 114, 72);
const BORDER_SUBTLE: Color = Color::rgb(46, 72, 115);
const TEXT_PRIMARY: Color = Color::rgb(240, 244, 250);
const TEXT_MUTED: Color = Color::rgb(143, 163, 191);
const TEXT_DIM: Color = Color::rgb(90, 108, 136);
const ERR_BG: Color = Color::rgb(82, 26, 36);
const ERR_BORDER: Color = Color::rgb(235, 98, 110);

#[derive(Clone, Debug)]
pub enum MenuKind {
    ConfigEntry(usize),
    AdvancedBoot,
    ToggleLang,
}

#[derive(Clone, Debug)]
pub struct MenuItem {
    pub kind: MenuKind,
    pub icon: String,
    pub title_zh: String,
    pub title_en: String,
    pub desc_zh: String,
    pub desc_en: String,
    pub present: bool,
    pub is_os: bool,
}

impl MenuItem {
    pub fn build_list(cfg: &Config, availability: &[bool]) -> Vec<Self> {
        let mut os_items = Vec::new();
        let mut sys_items = Vec::new();

        for (idx, e) in cfg.entries.iter().enumerate() {
            let present = availability.get(idx).copied().unwrap_or(true);
            let item = MenuItem {
                kind: MenuKind::ConfigEntry(idx),
                icon: e.icon.clone(),
                title_zh: e.title.clone(),
                title_en: fallback_en_title(e),
                desc_zh: if e.description.is_empty() {
                    default_desc(&e.action, true)
                } else {
                    e.description.clone()
                },
                desc_en: default_desc(&e.action, false),
                present,
                is_os: e.action.is_os(),
            };
            if e.action.is_os() {
                os_items.push(item);
            } else {
                sys_items.push(item);
            }
        }

        let mut all = os_items;
        all.push(MenuItem {
            kind: MenuKind::AdvancedBoot,
            icon: String::from("*"),
            title_zh: String::from("高级启动模式"),
            title_en: String::from("Advanced Boot"),
            desc_zh: String::from("扫描所有 FAT 分区上的 EFI 文件并直接引导"),
            desc_en: String::from("Scan and chainload any .efi binary on all FAT volumes"),
            present: true,
            is_os: false,
        });
        all.push(MenuItem {
            kind: MenuKind::ToggleLang,
            icon: String::from("@"),
            title_zh: String::from("语言 / Language"),
            title_en: String::from("Language / 语言"),
            desc_zh: String::from("在简体中文与 English 之间切换界面语言"),
            desc_en: String::from("Switch display language between Chinese and English"),
            present: true,
            is_os: false,
        });
        all.extend(sys_items);
        all
    }
}

fn fallback_en_title(e: &Entry) -> String {
    match &e.action {
        Action::Firmware => String::from("UEFI / BIOS Setup"),
        Action::Reboot => String::from("Reboot"),
        Action::Shutdown => String::from("Shutdown"),
        Action::Exit => String::from("Exit to Firmware"),
        _ => e.title.clone(),
    }
}

fn default_desc(a: &Action, zh: bool) -> String {
    match (a, zh) {
        (Action::Chain { path, .. }, true) => format!("链式加载 EFI 引导程序：{}", path),
        (Action::Chain { path, .. }, false) => format!("Chainload EFI binary: {}", path),
        (Action::Linux { kernel, .. }, true) => format!("EFI Stub 直接加载内核：{}", kernel),
        (Action::Linux { kernel, .. }, false) => format!("Boot Linux/Android kernel: {}", kernel),
        (Action::Firmware, true) => String::from("重启并进入主板 UEFI 设置界面"),
        (Action::Firmware, false) => String::from("Reboot directly into UEFI firmware setup"),
        (Action::Reboot, true) => String::from("重新启动设备"),
        (Action::Reboot, false) => String::from("Restart the device"),
        (Action::Shutdown, true) => String::from("关闭设备电源"),
        (Action::Shutdown, false) => String::from("Power off the device"),
        (Action::Exit, true) => String::from("退出启动器并交还固件控制权"),
        (Action::Exit, false) => String::from("Exit launcher back to UEFI boot manager"),
    }
}

pub struct UiState {
    pub lang: Lang,
    pub selected: usize,
    /// 平滑缓动中的选中行浮点索引，用于 60fps 滑动高亮框动画
    pub cursor_pos: f32,
    pub countdown: Option<i32>,
    pub error: Option<String>,
    pub in_advanced: bool,
    pub advanced_items: Vec<(Handle, String, String)>,
    pub advanced_selected: usize,
    /// 高级启动菜单中平滑缓动的高亮框浮点索引
    pub adv_cursor_pos: f32,
}

impl UiState {
    fn is_zh(&self, text: &TextRenderer) -> bool {
        self.lang == Lang::Zh && text.has_ttf()
    }
}

pub fn render(canvas: &mut Canvas, text: &mut TextRenderer, cfg: &Config, items: &[MenuItem], st: &UiState) {
    canvas.clear(BG);

    let w = canvas.w as i32;
    let h = canvas.h as i32;
    let pad_x = (w / 14).max(36);
    let top_y = (h / 12).max(28);
    let zh = st.is_zh(text);

    // 1. 顶栏标题与语言标签
    draw_feather_badge(canvas, pad_x, top_y, GOLD);
    let header_title = if zh {
        format!("{} 启动器", cfg.title)
    } else {
        format!("{} Launcher", cfg.title)
    };
    let title_scale = ((h as f32) * 0.036).clamp(18.0, 32.0);
    text.draw_text(canvas, pad_x + 36, top_y - 2, &header_title, title_scale, TEXT_PRIMARY);
    canvas.hline(pad_x + 36, top_y + title_scale as i32 + 8, 170, GOLD_DIM);

    let lang_badge = if zh { "简体中文" } else { "English" };
    let small_px = ((h as f32) * 0.021).clamp(12.0, 18.0);
    let lw = text.measure_width(lang_badge, small_px);
    text.draw_text(canvas, w - pad_x - lw, top_y + 4, lang_badge, small_px, TEXT_MUTED);

    if st.in_advanced {
        render_advanced(canvas, text, st, w, h, pad_x, top_y + 62, zh);
        return;
    }

    // 2. 左侧列表区域
    let (list_x, list_y, list_w, avail_h) = main_list_bounds(w, h, pad_x, top_y);
    let item_px = ((h as f32) * 0.025).clamp(14.0, 21.0);
    render_main_list(canvas, text, items, st, list_x, list_y, list_w, avail_h, h, zh);

    // 3. 右侧预览与详情面板
    let right_x = list_x + list_w + (w / 18).max(32);
    let right_w = w - pad_x - right_x;
    let center_x = right_x + right_w / 2;
    let orbit_cy = list_y + (avail_h as f32 * 0.30) as i32;

    draw_orbit_emblem(canvas, center_x, orbit_cy, (right_w as f32 * 0.34).min(170.0));

    if let Some(sel) = items.get(st.selected) {
        let detail_y = orbit_cy + (avail_h as f32 * 0.22).max(95.0) as i32;
        let sel_title = if zh { &sel.title_zh } else { &sel.title_en };
        let sel_desc = if zh { &sel.desc_zh } else { &sel.desc_en };

        let det_title_px = ((h as f32) * 0.032).clamp(16.0, 26.0);
        text.draw_text(canvas, right_x, detail_y, sel_title, det_title_px, GOLD);

        text.draw_wrapped(
            canvas,
            right_x,
            detail_y + 38,
            right_w,
            sel_desc,
            small_px,
            (small_px as i32) + 8,
            TEXT_MUTED,
        );

        if sel.is_os && !sel.present {
            let miss = if zh {
                "提示：未在磁盘上检测到引导文件（仍可尝试启动）"
            } else {
                "Note: target boot file not detected on disk"
            };
            text.draw_text(canvas, right_x, detail_y + 92, miss, small_px * 0.9, GOLD_DIM);
        }

        // 倒计时提示
        if let Some(sec) = st.countdown {
            let cd_text = if zh {
                format!("{} 秒后启动 {}", sec, sel_title)
            } else {
                format!("Booting {} in {}s", sel_title, sec)
            };
            text.draw_text(
                canvas,
                right_x,
                h - 118,
                &cd_text,
                small_px,
                TEXT_DIM,
            );
        }

        // 右下角「启动」按钮
        let btn_w = 156;
        let btn_h = 44;
        let btn_x = w - pad_x - btn_w;
        let btn_y = h - 98;
        canvas.fill_rounded_rect(btn_x, btn_y, btn_w, btn_h, 10, ROW_SEL_BG);
        canvas.stroke_rounded_rect(btn_x, btn_y, btn_w, btn_h, 10, 2, GOLD);
        let btn_lbl = if zh { "启动" } else { "Boot" };
        let bw = text.measure_width(btn_lbl, item_px);
        text.draw_text(
            canvas,
            btn_x + (btn_w - bw) / 2,
            btn_y + (btn_h - item_px as i32) / 2 - 2,
            btn_lbl,
            item_px,
            TEXT_PRIMARY,
        );
    }

    // 4. 错误浮层（如果有）
    if let Some(ref err) = st.error {
        let ex = pad_x;
        let ew = w - pad_x * 2;
        let eh = 48;
        let ey = h - 102;
        canvas.fill_rounded_rect(ex, ey, ew, eh, 8, ERR_BG);
        canvas.stroke_rounded_rect(ex, ey, ew, eh, 8, 1, ERR_BORDER);
        let msg = if zh {
            format!("启动失败：{}", err)
        } else {
            format!("Boot error: {}", err)
        };
        text.draw_text(canvas, ex + 16, ey + 14, &msg, small_px, TEXT_PRIMARY);
    }

    // 5. 底部按键提示
    canvas.hline(pad_x, h - 42, w - pad_x * 2, BORDER_SUBTLE);
    let hints = if zh {
        "↑/↓ / 手柄方向键 切换  ·  Enter / A / 空格 确认  ·  F2 高级启动  ·  L 切换语言"
    } else {
        "Up/Down / D-Pad: Select  |  Enter/Space: Boot  |  F2: Scan EFI  |  L: Language"
    };
    text.draw_text(canvas, pad_x, h - 30, hints, small_px * 0.88, TEXT_DIM);
}

fn main_list_bounds(w: i32, h: i32, pad_x: i32, top_y: i32) -> (i32, i32, i32, i32) {
    let list_x = pad_x;
    let list_y = top_y + 68;
    let list_w = ((w - pad_x * 2) as f32 * 0.44) as i32;
    let avail_h = h - list_y - 72;
    (list_x, list_y, list_w, avail_h)
}

fn render_main_list(
    canvas: &mut Canvas,
    text: &mut TextRenderer,
    items: &[MenuItem],
    st: &UiState,
    list_x: i32,
    list_y: i32,
    list_w: i32,
    avail_h: i32,
    h: i32,
    zh: bool,
) {
    let row_h = (avail_h / (items.len().max(1) as i32)).clamp(38, 54);
    let item_px = ((h as f32) * 0.025).clamp(14.0, 21.0);

    // 最多显示可见行数，超出时做滚动窗口
    let max_visible = (avail_h / row_h).max(1) as usize;
    let scroll_start = if st.selected >= max_visible {
        st.selected + 1 - max_visible
    } else {
        0
    };

    // 先绘制平滑滑动的选中高亮框（根据 cursor_pos 浮点位置缓动）
    if !items.is_empty() {
        let rel = (st.cursor_pos - (scroll_start as f32))
            .clamp(0.0, (max_visible.saturating_sub(1)) as f32);
        let sel_ry = list_y + libm::roundf(rel * (row_h as f32)) as i32;
        canvas.fill_rounded_rect(list_x, sel_ry + 2, list_w, row_h - 6, 10, ROW_SEL_BG);
        canvas.stroke_rounded_rect(list_x, sel_ry + 2, list_w, row_h - 6, 10, 2, GOLD);
    }

    for (vis_i, idx) in (scroll_start..(scroll_start + max_visible).min(items.len())).enumerate() {
        let item = &items[idx];
        let ry = list_y + (vis_i as i32) * row_h;
        let selected = libm::fabsf((idx as f32) - st.cursor_pos) < 0.5;

        // 左侧小图标徽章
        let badge_c = if !item.present {
            TEXT_DIM
        } else if selected {
            GOLD
        } else {
            TEXT_MUTED
        };
        let cy = ry + (row_h - 6) / 2 + 2;
        canvas.stroke_circle(list_x + 22, cy, 10, badge_c);
        let icon_ch = item.icon.chars().next().unwrap_or('>').to_string();
        text.draw_text(canvas, list_x + 17, cy - 8, &icon_ch, 14.0, badge_c);

        // 条目名称
        let label = if zh { &item.title_zh } else { &item.title_en };
        let label_c = if !item.present {
            TEXT_DIM
        } else if selected {
            TEXT_PRIMARY
        } else {
            TEXT_MUTED
        };
        text.draw_text(
            canvas,
            list_x + 44,
            cy - (item_px as i32 / 2) - 2,
            label,
            item_px,
            label_c,
        );

        // 对子菜单项画右侧小箭头 `>`
        if matches!(item.kind, MenuKind::AdvancedBoot | MenuKind::ToggleLang) {
            text.draw_text(canvas, list_x + list_w - 24, cy - 8, ">", 15.0, TEXT_DIM);
        }
    }
}

/// 仅重绘滑动中的列表脏矩形区域并返回 (x, y, w, h)，避免全屏重绘与全屏显存拷贝，实现真 60fps 滑动。
pub fn render_cursor_dirty(
    canvas: &mut Canvas,
    text: &mut TextRenderer,
    items: &[MenuItem],
    st: &UiState,
) -> (i32, i32, i32, i32) {
    let w = canvas.w as i32;
    let h = canvas.h as i32;
    let pad_x = (w / 14).max(36);
    let top_y = (h / 12).max(28);
    let zh = st.is_zh(text);

    if st.in_advanced {
        let list_y = top_y + 62 + 38;
        let box_w = w - pad_x * 2;
        let box_h = h - list_y - 68;
        let small_px = ((h as f32) * 0.022).clamp(12.0, 18.0);
        // 清空列表框内部并重画
        canvas.fill_rect(pad_x + 2, list_y + 2, box_w - 4, box_h - 4, PANEL_BG);
        if !st.advanced_items.is_empty() {
            let row_h = 34;
            let max_vis = ((box_h - 16) / row_h).max(1) as usize;
            let start = if st.advanced_selected >= max_vis {
                st.advanced_selected + 1 - max_vis
            } else {
                0
            };
            let rel = (st.adv_cursor_pos - (start as f32))
                .clamp(0.0, (max_vis.saturating_sub(1)) as f32);
            let sel_ry = list_y + 10 + libm::roundf(rel * (row_h as f32)) as i32;
            canvas.fill_rounded_rect(pad_x + 10, sel_ry, box_w - 20, row_h - 4, 6, ROW_SEL_BG);
            canvas.stroke_rounded_rect(pad_x + 10, sel_ry, box_w - 20, row_h - 4, 6, 1, GOLD);
            for (vi, idx) in (start..(start + max_vis).min(st.advanced_items.len())).enumerate() {
                let (_, vol, path) = &st.advanced_items[idx];
                let ry = list_y + 10 + (vi as i32) * row_h;
                let sel = libm::fabsf((idx as f32) - st.adv_cursor_pos) < 0.5;
                let line = format!("[{}]  {}", vol, path);
                text.draw_text(
                    canvas,
                    pad_x + 22,
                    ry + 7,
                    &line,
                    small_px,
                    if sel { TEXT_PRIMARY } else { TEXT_MUTED },
                );
            }
        }
        return (pad_x + 2, list_y + 2, box_w - 4, box_h - 4);
    }

    let (list_x, list_y, list_w, avail_h) = main_list_bounds(w, h, pad_x, top_y);
    canvas.fill_rect(list_x, list_y, list_w, avail_h, BG);
    render_main_list(canvas, text, items, st, list_x, list_y, list_w, avail_h, h, zh);
    (list_x, list_y, list_w, avail_h)
}

fn render_advanced(
    canvas: &mut Canvas,
    text: &mut TextRenderer,
    st: &UiState,
    w: i32,
    h: i32,
    pad_x: i32,
    top_y: i32,
    zh: bool,
) {
    let sub = if zh {
        "高级启动模式 —— 已扫描全部 FAT 分区上的 EFI 可执行程序"
    } else {
        "Advanced Boot —— Discovered EFI binaries across all FAT volumes"
    };
    let small_px = ((h as f32) * 0.022).clamp(12.0, 18.0);
    text.draw_text(canvas, pad_x, top_y, sub, small_px, GOLD);

    let list_y = top_y + 38;
    let box_w = w - pad_x * 2;
    let box_h = h - list_y - 68;
    canvas.fill_rounded_rect(pad_x, list_y, box_w, box_h, 10, PANEL_BG);
    canvas.stroke_rounded_rect(pad_x, list_y, box_w, box_h, 10, 1, BORDER_SUBTLE);

    if st.advanced_items.is_empty() {
        let empty = if zh { "未找到可启动的 .efi 文件" } else { "No .efi binaries found" };
        text.draw_text(canvas, pad_x + 24, list_y + 24, empty, small_px, TEXT_MUTED);
    } else {
        let row_h = 34;
        let max_vis = ((box_h - 16) / row_h).max(1) as usize;
        let start = if st.advanced_selected >= max_vis {
            st.advanced_selected + 1 - max_vis
        } else {
            0
        };
        let rel = (st.adv_cursor_pos - (start as f32))
            .clamp(0.0, (max_vis.saturating_sub(1)) as f32);
        let sel_ry = list_y + 10 + libm::roundf(rel * (row_h as f32)) as i32;
        canvas.fill_rounded_rect(pad_x + 10, sel_ry, box_w - 20, row_h - 4, 6, ROW_SEL_BG);
        canvas.stroke_rounded_rect(pad_x + 10, sel_ry, box_w - 20, row_h - 4, 6, 1, GOLD);

        for (vi, idx) in (start..(start + max_vis).min(st.advanced_items.len())).enumerate() {
            let (_, vol, path) = &st.advanced_items[idx];
            let ry = list_y + 10 + (vi as i32) * row_h;
            let sel = libm::fabsf((idx as f32) - st.adv_cursor_pos) < 0.5;
            let line = format!("[{}]  {}", vol, path);
            text.draw_text(
                canvas,
                pad_x + 22,
                ry + 7,
                &line,
                small_px,
                if sel { TEXT_PRIMARY } else { TEXT_MUTED },
            );
        }
    }

    let hints = if zh {
        "↑/↓ 选择  ·  Enter 启动所选 EFI  ·  Esc / B 返回主菜单"
    } else {
        "Up/Down: Select  |  Enter: Chainload EFI  |  Esc / B: Back"
    };
    text.draw_text(canvas, pad_x, h - 34, hints, small_px * 0.9, TEXT_DIM);
}

fn draw_feather_badge(canvas: &mut Canvas, x: i32, y: i32, c: Color) {
    // 简约羽翼/掌机徽标
    for i in 0i32..22 {
        let dx = 20 - i;
        let dy = i;
        let w = (10 - (i - 10).abs()).max(2);
        canvas.fill_rect(x + dx - w / 2, y + dy, w, 2, c);
    }
    canvas.vline(x + 10, y + 2, 22, TEXT_PRIMARY);
}

fn draw_orbit_emblem(canvas: &mut Canvas, cx: i32, cy: i32, rx: f32) {
    // 倾斜星环（呼应 kShimC 右侧视觉）
    canvas.draw_tilted_ellipse(cx as f32, cy as f32, rx, rx * 0.34, -0.14, TEXT_MUTED);
    canvas.draw_tilted_ellipse(cx as f32, cy as f32, rx * 0.86, rx * 0.28, -0.14, BORDER_SUBTLE);

    // 中央卡片/掌机轮廓
    let cw = 54;
    let ch = 72;
    let x0 = cx - cw / 2;
    let y0 = cy - ch / 2;
    canvas.fill_rounded_rect(x0, y0, cw, ch, 8, PANEL_BG);
    canvas.stroke_rounded_rect(x0, y0, cw, ch, 8, 2, TEXT_PRIMARY);
    canvas.stroke_rounded_rect(x0 + 6, y0 + 6, cw - 12, ch - 12, 4, 1, GOLD_DIM);
    draw_feather_badge(canvas, cx - 10, cy - 12, GOLD);

    // 四角星芒与轨道卫星装饰
    draw_sparkle(canvas, cx - (rx as i32) + 18, cy - 42, 6, GOLD);
    draw_sparkle(canvas, cx + (rx as i32) - 24, cy + 34, 5, GOLD);
    canvas.fill_circle(cx + (rx as i32) - 38, cy - 28, 6, PANEL_BG);
    canvas.stroke_circle(cx + (rx as i32) - 38, cy - 28, 7, TEXT_MUTED);
}

fn draw_sparkle(canvas: &mut Canvas, cx: i32, cy: i32, r: i32, c: Color) {
    canvas.hline(cx - r, cy, r * 2 + 1, c);
    canvas.vline(cx, cy - r, r * 2 + 1, c);
    canvas.put_pixel(cx - 1, cy - 1, c);
    canvas.put_pixel(cx + 1, cy - 1, c);
    canvas.put_pixel(cx - 1, cy + 1, c);
    canvas.put_pixel(cx + 1, cy + 1, c);
}
