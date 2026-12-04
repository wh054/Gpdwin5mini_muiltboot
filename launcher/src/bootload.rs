//! 引导后端：加载 DXE 驱动（如 UsbXbox360Dxe）、链式加载 EFI、EFI Stub 启动 Linux/Android、固件设置/重启/关机。

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;
use uefi::boot::{self, LoadImageSource};
use uefi::proto::BootPolicy;
use uefi::proto::loaded_image::LoadedImage;
use uefi::proto::usb::io::UsbIo;
use uefi::runtime::{self, ResetType, VariableAttributes, VariableVendor};
use uefi::{CString16, Handle, Status, cstr16};

use crate::config::{Action, Entry};
use crate::plog;
use crate::volumes;

const EFI_OS_INDICATIONS_BOOT_TO_FW_UI: u64 = 1;

struct DriverStore(RefCell<Vec<Handle>>);
unsafe impl Sync for DriverStore {}
static LOADED_DRIVERS: DriverStore = DriverStore(RefCell::new(Vec::new()));

/// 从自身卷的 `dir` 目录加载所有 `.efi` 驱动（例如 `UsbXbox360Dxe.efi`），并重新连接 USB 控制器。
pub fn load_drivers(dir: &str) {
    let Some(self_vol) = volumes::self_volume_handle() else {
        return;
    };
    let files = volumes::list_efi_files(self_vol, dir);
    if files.is_empty() {
        return;
    }
    let mut loaded_any = false;
    for path in files {
        let Some(dp) = volumes::build_file_device_path(self_vol, &path) else {
            plog!("driver: failed to build device path for {}", path);
            continue;
        };
        let res = boot::load_image(
            boot::image_handle(),
            LoadImageSource::FromDevicePath {
                device_path: &dp,
                boot_policy: BootPolicy::ExactMatch,
            },
        );
        match res {
            Ok(img) => match boot::start_image(img) {
                Ok(()) => {
                    plog!("driver loaded: {}", path);
                    if let Ok(mut v) = LOADED_DRIVERS.0.try_borrow_mut() {
                        v.push(img);
                    }
                    loaded_any = true;
                }
                Err(e) => {
                    plog!("driver start failed ({}): {:?}", path, e);
                    let _ = boot::unload_image(img);
                }
            },
            Err(e) => {
                plog!("driver load failed ({}): {:?}", path, e);
            }
        }
    }

    if loaded_any {
        // 让新加载的 USB 手柄驱动绑定到已有 USB 接口句柄上，并暴露键盘/鼠标协议。
        if let Ok(usb_handles) = boot::find_handles::<UsbIo>() {
            for h in usb_handles {
                let _ = boot::connect_controller(h, &[], None, true);
            }
        }
    }
}

/// 在把控制权移交给子系统引导程序前，断开并卸载我们动态加载的驱动（停止 4ms USB 异步传输，避免干扰 winload.efi）。
pub fn unload_drivers() {
    let drivers: Vec<Handle> = match LOADED_DRIVERS.0.try_borrow_mut() {
        Ok(mut v) => core::mem::take(&mut *v),
        Err(_) => return,
    };
    if drivers.is_empty() {
        return;
    }
    if let Ok(usb_handles) = boot::find_handles::<UsbIo>() {
        for drv in &drivers {
            for &usb in &usb_handles {
                let _ = boot::disconnect_controller(usb, Some(*drv), None);
            }
        }
    }
    for drv in drivers {
        let _ = boot::unload_image(drv);
    }
}

/// 加载并运行任意卷上的 EFI 二进制文件（含可选命令行参数）。
pub fn chainload_on(vol_handle: Handle, path: &str, args: &str) -> Result<(), String> {
    unload_drivers();
    let dp = volumes::build_file_device_path(vol_handle, path)
        .ok_or_else(|| format!("无法构造设备路径: {}", path))?;

    let img_handle = boot::load_image(
        boot::image_handle(),
        LoadImageSource::FromDevicePath {
            device_path: &dp,
            boot_policy: BootPolicy::BootSelection,
        },
    )
    .map_err(|e| format!("LoadImage 失败 ({}): {:?}", path, e.status()))?;

    // 必须让 args_c16 的生命周期覆盖整个 start_image 调用。
    let args_c16 = if args.trim().is_empty() {
        None
    } else {
        Some(CString16::try_from(args.trim()).map_err(|_| String::from("参数含非法字符"))?)
    };

    if let Some(ref c16) = args_c16 {
        if let Ok(mut li) = boot::open_protocol_exclusive::<LoadedImage>(img_handle) {
            unsafe {
                li.set_load_options(c16.as_ptr().cast::<u8>(), c16.num_bytes() as u32);
            }
        }
    }

    plog!("start_image: {} (args={})", path, args);
    let res = boot::start_image(img_handle);
    match res {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = boot::unload_image(img_handle);
            Err(format!("StartImage 返回错误 ({}): {:?}", path, e.status()))
        }
    }
}

/// 根据 Entry 执行对应启动动作。
pub fn launch(entry: &Entry) -> Result<(), String> {
    match &entry.action {
        Action::Chain { path, args } => {
            let vol = volumes::resolve_volume(&entry.volume, path)
                .ok_or_else(|| format!("找不到引导文件: {}", path))?;
            chainload_on(vol, path, args)
        }
        Action::Linux {
            kernel,
            initrd,
            options,
        } => {
            let vol = volumes::resolve_volume(&entry.volume, kernel)
                .ok_or_else(|| format!("找不到内核文件: {}", kernel))?;
            let mut cmdline = String::new();
            for rd in initrd {
                if !cmdline.is_empty() {
                    cmdline.push(' ');
                }
                cmdline.push_str("initrd=");
                cmdline.push_str(rd);
            }
            if !options.trim().is_empty() {
                if !cmdline.is_empty() {
                    cmdline.push(' ');
                }
                cmdline.push_str(options.trim());
            }
            chainload_on(vol, kernel, &cmdline)
        }
        Action::Firmware => reboot_to_firmware(),
        Action::Reboot => runtime::reset(ResetType::COLD, Status::SUCCESS, None),
        Action::Shutdown => runtime::reset(ResetType::SHUTDOWN, Status::SUCCESS, None),
        Action::Exit => Ok(()),
    }
}

fn reboot_to_firmware() -> Result<(), String> {
    let supported_name = cstr16!("OsIndicationsSupported");
    let ind_name = cstr16!("OsIndications");

    let supported = match runtime::get_variable_boxed(supported_name, &VariableVendor::GLOBAL_VARIABLE) {
        Ok((bytes, _)) if bytes.len() >= 8 => {
            u64::from_le_bytes(bytes[..8].try_into().unwrap_or([0; 8]))
        }
        _ => 0,
    };

    if (supported & EFI_OS_INDICATIONS_BOOT_TO_FW_UI) == 0 {
        return Err("当前固件未声明支持 BOOT_TO_FW_UI（请开机按 Del/F2 进 BIOS）".to_string());
    }

    let current = match runtime::get_variable_boxed(ind_name, &VariableVendor::GLOBAL_VARIABLE) {
        Ok((bytes, _)) if bytes.len() >= 8 => {
            u64::from_le_bytes(bytes[..8].try_into().unwrap_or([0; 8]))
        }
        _ => 0,
    };

    let next = (current | EFI_OS_INDICATIONS_BOOT_TO_FW_UI).to_le_bytes();
    let attrs = VariableAttributes::NON_VOLATILE
        | VariableAttributes::BOOTSERVICE_ACCESS
        | VariableAttributes::RUNTIME_ACCESS;
    runtime::set_variable(ind_name, &VariableVendor::GLOBAL_VARIABLE, attrs, &next)
        .map_err(|e| format!("写入 OsIndications 失败: {:?}", e.status()))?;

    runtime::reset(ResetType::COLD, Status::SUCCESS, None)
}
