//! UEFI 卷发现、文件读写、设备路径拼接和全盘 EFI 扫描。

use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use uefi::boot::{self, OpenProtocolAttributes, OpenProtocolParams};
use uefi::fs::{FileSystem, PathBuf};
use uefi::proto::device_path::build::{self, DevicePathBuilder};
use uefi::proto::device_path::{DevicePath, DeviceType};
use uefi::proto::loaded_image::LoadedImage;
use uefi::proto::media::file::{File, FileAttribute, FileSystemVolumeLabel};
use uefi::proto::media::fs::SimpleFileSystem;
use uefi::{CString16, Handle};

use crate::config::VolumeSel;

/// 获取 PocketBoot 自身所在的磁盘卷句柄。
pub fn self_volume_handle() -> Option<Handle> {
    let li = boot::open_protocol_exclusive::<LoadedImage>(boot::image_handle()).ok()?;
    li.device()
}

fn to_path_buf(path: &str) -> Option<PathBuf> {
    let cstr = CString16::try_from(path).ok()?;
    Some(PathBuf::from(cstr))
}

fn open_fs(handle: Handle) -> Option<FileSystem> {
    let sfs = boot::open_protocol_exclusive::<SimpleFileSystem>(handle).ok()?;
    Some(FileSystem::new(sfs))
}

/// 检查某卷上是否存在指定路径。
pub fn file_exists_on(handle: Handle, path: &str) -> bool {
    let Some(pb) = to_path_buf(path) else {
        return false;
    };
    let Some(mut fs) = open_fs(handle) else {
        return false;
    };
    fs.try_exists(&pb).unwrap_or(false)
}

/// 从指定卷读取整个文件。
pub fn read_file_on(handle: Handle, path: &str) -> Option<Vec<u8>> {
    let pb = to_path_buf(path)?;
    let mut fs = open_fs(handle)?;
    fs.read(&pb).ok()
}

/// 将数据写入指定卷上的文件。
pub fn write_file_on(handle: Handle, path: &str, data: &[u8]) -> bool {
    let Some(pb) = to_path_buf(path) else {
        return false;
    };
    let Some(mut fs) = open_fs(handle) else {
        return false;
    };
    fs.write(&pb, data).is_ok()
}

/// 读取卷标（FAT32 卷标）。
pub fn volume_label(handle: Handle) -> Option<String> {
    let mut sfs = boot::open_protocol_exclusive::<SimpleFileSystem>(handle).ok()?;
    let mut root = sfs.open_volume().ok()?;
    let info = root.get_boxed_info::<FileSystemVolumeLabel>().ok()?;
    let s = info.volume_label().to_string();
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(String::from(trimmed))
    }
}

/// 按配置里的 `VolumeSel` 和目标文件路径解析出目标卷句柄。
pub fn resolve_volume(sel: &VolumeSel, path: &str) -> Option<Handle> {
    match sel {
        VolumeSel::SelfVol => {
            let h = self_volume_handle()?;
            if file_exists_on(h, path) {
                Some(h)
            } else {
                None
            }
        }
        VolumeSel::Auto => {
            if let Some(self_h) = self_volume_handle() {
                if file_exists_on(self_h, path) {
                    return Some(self_h);
                }
            }
            let handles = boot::find_handles::<SimpleFileSystem>().ok()?;
            for h in handles {
                if file_exists_on(h, path) {
                    return Some(h);
                }
            }
            None
        }
        VolumeSel::Label(target) => {
            let handles = boot::find_handles::<SimpleFileSystem>().ok()?;
            for h in handles {
                if let Some(lbl) = volume_label(h) {
                    if lbl.eq_ignore_ascii_case(target) && file_exists_on(h, path) {
                        return Some(h);
                    }
                }
            }
            None
        }
    }
}

/// 为指定卷 + 文件路径构造完整的 `DevicePath`（拷贝卷节点并追加 `FilePath` 节点）。
/// 不依赖可选的 `DevicePathUtilities` 协议，在极简固件上也稳定可用。
pub fn build_file_device_path(vol_handle: Handle, path: &str) -> Option<Box<DevicePath>> {
    let path_cstr = CString16::try_from(path).ok()?;
    // DevicePath 协议通常被固件或其他组件持有，用 GetProtocol 方式打开。
    let vol_dp = unsafe {
        boot::open_protocol::<DevicePath>(
            OpenProtocolParams {
                handle: vol_handle,
                agent: boot::image_handle(),
                controller: None,
            },
            OpenProtocolAttributes::GetProtocol,
        )
    }
    .ok()?;

    let mut raw = Vec::new();
    let mut builder = DevicePathBuilder::with_vec(&mut raw);
    for node in vol_dp.node_iter() {
        if node.device_type() == DeviceType::END {
            break;
        }
        builder = builder.push(&node).ok()?;
    }
    builder = builder
        .push(&build::media::FilePath {
            path_name: &path_cstr,
        })
        .ok()?;
    let dp = builder.finalize().ok()?;
    Some(dp.to_boxed())
}

/// 列出指定卷某目录下所有的 `.efi` 文件完整路径（不递归）。
pub fn list_efi_files(vol_handle: Handle, dir: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(pb) = to_path_buf(dir) else {
        return out;
    };
    let Some(mut fs) = open_fs(vol_handle) else {
        return out;
    };
    let Ok(iter) = fs.read_dir(&pb) else {
        return out;
    };
    let base = dir.trim_end_matches('\\');
    for entry in iter.flatten() {
        if entry.attribute().contains(FileAttribute::DIRECTORY) {
            continue;
        }
        let name = entry.file_name().to_string();
        if name.eq_ignore_ascii_case(".") || name.eq_ignore_ascii_case("..") {
            continue;
        }
        if name.to_ascii_lowercase().ends_with(".efi") {
            let full = if base.is_empty() {
                format!("\\{}", name)
            } else {
                format!("{}\\{}", base, name)
            };
            out.push(full);
        }
    }
    out.sort();
    out
}

/// 扫描所有 FAT 卷 `\EFI` 下的可执行 `.efi` 文件，供“高级启动 / 救援模式”使用。
pub fn scan_all_efi_binaries() -> Vec<(Handle, String, String)> {
    let mut results = Vec::new();
    let Ok(handles) = boot::find_handles::<SimpleFileSystem>() else {
        return results;
    };
    for h in handles {
        let vol_name = volume_label(h).unwrap_or_else(|| {
            if Some(h) == self_volume_handle() {
                String::from("ESP/Self")
            } else {
                String::from("FAT")
            }
        });
        let Some(mut fs) = open_fs(h) else {
            continue;
        };
        let Some(efi_pb) = to_path_buf("\\EFI") else {
            continue;
        };
        let Ok(top_iter) = fs.read_dir(&efi_pb) else {
            continue;
        };
        let mut subdirs = Vec::new();
        for entry in top_iter.flatten() {
            let name = entry.file_name().to_string();
            if name == "." || name == ".." {
                continue;
            }
            if entry.attribute().contains(FileAttribute::DIRECTORY) {
                subdirs.push(format!("\\EFI\\{}", name));
            } else if name.to_ascii_lowercase().ends_with(".efi") {
                results.push((h, vol_name.clone(), format!("\\EFI\\{}", name)));
            }
        }
        drop(fs);
        for sub in subdirs {
            for file_path in list_efi_files(h, &sub) {
                results.push((h, vol_name.clone(), file_path));
            }
        }
    }
    results
}
