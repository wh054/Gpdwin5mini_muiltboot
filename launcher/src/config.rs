//! 配置文件解析（INI 风格，UTF-8）。
//!
//! ```ini
//! [global]
//! timeout = 8
//! [entry.windows]
//! title = Windows
//! type = chain
//! path = \EFI\Microsoft\Boot\bootmgfw.efi
//! ```

use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// 内置默认配置：找不到 config.ini 时使用。
pub const DEFAULT_CONFIG: &str = include_str!("../../config/config.ini");

#[derive(Clone, Debug, PartialEq)]
pub enum VolumeSel {
    /// PocketBoot 自己所在的分区（通常是 ESP）
    SelfVol,
    /// 先找自己的分区，再按顺序找所有分区，第一个存在该文件的分区
    Auto,
    /// 按卷标匹配（不区分大小写）
    Label(String),
}

#[derive(Clone, Debug)]
pub enum Action {
    /// 链式加载另一个 EFI 程序
    Chain { path: String, args: String },
    /// 以 EFI stub 方式启动 Linux / Android 内核
    Linux {
        kernel: String,
        initrd: Vec<String>,
        options: String,
    },
    /// 重启进入固件设置
    Firmware,
    Reboot,
    Shutdown,
    /// 退出 PocketBoot，交还给固件（继续尝试下一个启动项）
    Exit,
}

impl Action {
    pub fn is_os(&self) -> bool {
        matches!(self, Action::Chain { .. } | Action::Linux { .. })
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub description: String,
    pub icon: String,
    pub volume: VolumeSel,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lang {
    Zh,
    En,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Resolution {
    Keep,
    Max,
    Fixed(usize, usize),
}

#[derive(Clone, Debug)]
pub struct Config {
    pub title: String,
    /// 秒；<0 表示不倒计时，0 表示直接启动默认项
    pub timeout: i32,
    /// `@last` 或条目 id
    pub default: String,
    pub language: Lang,
    pub rotation: u32,
    pub resolution: Resolution,
    pub font: String,
    pub drivers: String,
    pub log: bool,
    pub entries: Vec<Entry>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            title: "PocketBoot".to_string(),
            timeout: 8,
            default: "@last".to_string(),
            language: Lang::Zh,
            rotation: 0,
            resolution: Resolution::Keep,
            font: "\\EFI\\pocketboot\\fonts\\ui.ttf".to_string(),
            drivers: "\\EFI\\pocketboot\\drivers".to_string(),
            log: false,
            entries: Vec::new(),
        }
    }
}

/// 统一路径格式：`/` → `\`，保证以 `\` 开头。
pub fn norm_path(p: &str) -> String {
    let mut s: String = p.trim().chars().map(|c| if c == '/' { '\\' } else { c }).collect();
    if !s.starts_with('\\') {
        s.insert(0, '\\');
    }
    s
}

fn unquote(v: &str) -> &str {
    let v = v.trim();
    if v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\''))) {
        &v[1..v.len() - 1]
    } else {
        v
    }
}

#[derive(Default)]
struct RawEntry {
    id: String,
    kv: Vec<(String, String)>,
}

impl RawEntry {
    fn get(&self, k: &str) -> Option<&str> {
        self.kv.iter().rev().find(|(kk, _)| kk == k).map(|(_, v)| v.as_str())
    }
    fn get_all(&self, k: &str) -> Vec<String> {
        self.kv.iter().filter(|(kk, _)| kk == k).map(|(_, v)| v.clone()).collect()
    }
}

pub fn parse(src: &str) -> Result<Config, String> {
    let mut cfg = Config::default();
    let mut raws: Vec<RawEntry> = Vec::new();
    let mut section = String::new();

    for (ln, line) in src.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') {
                return Err(alloc::format!("第 {} 行：节名缺少 ]", ln + 1));
            }
            section = line[1..line.len() - 1].trim().to_ascii_lowercase();
            if let Some(id) = section.strip_prefix("entry.").or_else(|| section.strip_prefix("entry:")) {
                raws.push(RawEntry { id: id.trim().to_string(), kv: Vec::new() });
            }
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(alloc::format!("第 {} 行：缺少 =", ln + 1));
        };
        let k = k.trim().to_ascii_lowercase();
        let v = unquote(v).to_string();

        if section == "global" {
            match k.as_str() {
                "title" => cfg.title = v,
                "timeout" => cfg.timeout = v.trim().parse().unwrap_or(8),
                "default" => cfg.default = v,
                "language" => {
                    cfg.language = if v.eq_ignore_ascii_case("en") { Lang::En } else { Lang::Zh }
                }
                "rotation" => {
                    let r: u32 = v.trim().parse().unwrap_or(0);
                    cfg.rotation = match r {
                        90 | 180 | 270 => r,
                        _ => 0,
                    };
                }
                "resolution" => {
                    cfg.resolution = if v.eq_ignore_ascii_case("max") {
                        Resolution::Max
                    } else if let Some((w, h)) = v.split_once(['x', 'X']) {
                        match (w.trim().parse(), h.trim().parse()) {
                            (Ok(w), Ok(h)) => Resolution::Fixed(w, h),
                            _ => Resolution::Keep,
                        }
                    } else {
                        Resolution::Keep
                    }
                }
                "font" => cfg.font = norm_path(&v),
                "drivers" => cfg.drivers = norm_path(&v),
                "log" => cfg.log = matches!(v.trim(), "1" | "true" | "yes" | "on"),
                _ => {}
            }
        } else if let Some(r) = raws.last_mut() {
            if section.starts_with("entry") {
                r.kv.push((k, v));
            }
        }
    }

    for r in raws {
        let ty = r.get("type").unwrap_or("chain").to_ascii_lowercase();
        let action = match ty.as_str() {
            "chain" | "efi" => Action::Chain {
                path: norm_path(r.get("path").ok_or_else(|| alloc::format!("[entry.{}] 缺少 path", r.id))?),
                args: r.get("args").unwrap_or("").to_string(),
            },
            "linux" | "android" => Action::Linux {
                kernel: norm_path(r.get("kernel").ok_or_else(|| alloc::format!("[entry.{}] 缺少 kernel", r.id))?),
                initrd: r.get_all("initrd").iter().map(|s| norm_path(s)).collect(),
                options: r.get("options").unwrap_or("").to_string(),
            },
            "firmware" | "bios" => Action::Firmware,
            "reboot" => Action::Reboot,
            "shutdown" | "poweroff" => Action::Shutdown,
            "exit" => Action::Exit,
            other => return Err(alloc::format!("[entry.{}] 未知 type = {}", r.id, other)),
        };
        if matches!(r.get("hidden"), Some("1") | Some("true")) {
            continue;
        }
        let volume = match r.get("volume").map(str::trim) {
            None | Some("") | Some("auto") => {
                if matches!(action, Action::Linux { .. }) {
                    VolumeSel::SelfVol
                } else {
                    VolumeSel::Auto
                }
            }
            Some("self") => VolumeSel::SelfVol,
            Some(l) => VolumeSel::Label(l.strip_prefix("label:").unwrap_or(l).to_string()),
        };
        let title = r.get("title").unwrap_or(&r.id).to_string();
        let icon = match r.get("icon") {
            Some(i) if !i.is_empty() => i.to_string(),
            _ => title.chars().next().map(|c| c.to_string()).unwrap_or_default(),
        };
        cfg.entries.push(Entry {
            id: r.id.clone(),
            description: r.get("description").unwrap_or("").to_string(),
            title,
            icon,
            volume,
            action,
        });
    }

    if cfg.entries.is_empty() {
        return Err("配置里没有任何 [entry.xxx]".to_string());
    }
    Ok(cfg)
}
