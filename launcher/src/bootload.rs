//! 引导后端：加载 DXE 驱动（如 UsbXbox360Dxe）、链式加载 EFI、EFI Stub 启动 Linux/Android、固件设置/重启/关机。

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;
use core::time::Duration;
use uefi::boot::{self, LoadImageSource, OpenProtocolAttributes, OpenProtocolParams, SearchType};
use uefi::proto::BootPolicy;
use uefi::proto::console::gop::{BltOp, BltPixel, GraphicsOutput, PixelFormat};
use uefi::proto::loaded_image::LoadedImage;
use uefi::proto::usb::io::UsbIo;
use uefi::runtime::{self, ResetType, VariableAttributes, VariableVendor};
use uefi::{CString16, Guid, Handle, Status, cstr16, guid, system};

use crate::config::{Action, Entry};
use crate::plog;
use crate::volumes;

const EFI_OS_INDICATIONS_BOOT_TO_FW_UI: u64 = 1;
/// EFI_USB2_HC_PROTOCOL_GUID (UEFI Spec 17.1)
const EFI_USB2_HC_PROTOCOL_GUID: Guid = guid!("3e745226-9818-45b6-a2ac-d7cd0e8ba2bc");
/// EFI_ACPI_20_TABLE_GUID / EFI_ACPI_TABLE_GUID (UEFI Spec 4.6)
const ACPI2_GUID: Guid = guid!("8868e871-e4f1-11d3-bc22-0080c73c8881");
const ACPI_GUID: Guid = guid!("eb9d2d30-2d88-11d3-9a16-0090273fc14d");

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
        connect_usb_devices();
        // Windows 热重启后，内置 USB Hub (05e3:0606) 可能在 POST 阶段枚举失败并掉线，
        // 导致此时看不到 XInput 手柄 (045e:028e)。若未检测到手柄，主动重置/重连 USB 主控触发重新枚举。
        if !has_xinput_usb_device() {
            plog!("driver: no XInput device found on initial scan, reprobing USB host controllers");
            reprobe_usb_controllers();
        }
    }
}

/// 是否已动态加载了至少一个 UEFI 驱动（如 UsbXbox360Dxe.efi）。
pub fn has_loaded_drivers() -> bool {
    LOADED_DRIVERS
        .0
        .try_borrow()
        .map(|v| !v.is_empty())
        .unwrap_or(false)
}

/// 检查当前已枚举的 USB 设备中是否存在 XInput / Xbox 360 手柄。
pub fn has_xinput_usb_device() -> bool {
    let Ok(usb_handles) = boot::find_handles::<UsbIo>() else {
        return false;
    };
    for h in usb_handles {
        let res = unsafe {
            boot::open_protocol::<UsbIo>(
                OpenProtocolParams {
                    handle: h,
                    agent: boot::image_handle(),
                    controller: None,
                },
                OpenProtocolAttributes::GetProtocol,
            )
        };
        let Ok(mut usb) = res else {
            continue;
        };
        if let Ok(desc) = usb.device_descriptor() {
            let vid = desc.id_vendor;
            let pid = desc.id_product;
            if vid == 0x045E && matches!(pid, 0x028E | 0x028F | 0x02A1 | 0x02D1 | 0x02DD | 0x02E3 | 0x02EA) {
                return true;
            }
        }
        if let Ok(iface) = usb.interface_descriptor() {
            // 标准 XInput 接口类: Vendor Specific (0xFF) / SubClass 0x5D
            if iface.interface_class == 0xFF && iface.interface_subclass == 0x5D {
                return true;
            }
        }
    }
    false
}

/// 尝试将已加载的驱动连接到所有当前存在的 UsbIo 句柄。
pub fn connect_usb_devices() -> bool {
    if let Ok(usb_handles) = boot::find_handles::<UsbIo>() {
        for h in usb_handles {
            let _ = boot::connect_controller(h, &[], None, true);
        }
    }
    has_xinput_usb_device()
}

/// 断开并重新连接所有 USB2 主控制器，强制固件 UsbBusDxe 重新复位并枚举根集线器端口
/// （修复从 Windows 热重启后内置 USB Hub 05e3:0606 处于脏状态导致手柄未枚举的问题）。
pub fn reprobe_usb_controllers() -> bool {
    if let Ok(hc_handles) = boot::locate_handle_buffer(SearchType::ByProtocol(&EFI_USB2_HC_PROTOCOL_GUID)) {
        for &hc in hc_handles.iter() {
            let _ = boot::disconnect_controller(hc, None, None);
        }
        boot::stall(Duration::from_millis(150));
        for &hc in hc_handles.iter() {
            let _ = boot::connect_controller(hc, &[], None, true);
        }
    }
    connect_usb_devices()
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

/// 把 GOP 帧缓冲清成纯黑（兜底用于 OneShot / timeout=0 等未经过菜单淡出的启动路径）。
fn clear_gop_screen_black() {
    let Ok(handle) = boot::get_handle_for_protocol::<GraphicsOutput>() else {
        return;
    };
    let Ok(mut gop) = (unsafe {
        boot::open_protocol::<GraphicsOutput>(
            OpenProtocolParams {
                handle,
                agent: boot::image_handle(),
                controller: None,
            },
            OpenProtocolAttributes::GetProtocol,
        )
    }) else {
        return;
    };
    let info = gop.current_mode_info();
    let (pw, ph) = info.resolution();
    match info.pixel_format() {
        PixelFormat::Bgr | PixelFormat::Rgb => {
            let stride = info.stride();
            let mut fb = gop.frame_buffer();
            let fb_ptr = fb.as_mut_ptr() as *mut u32;
            let fb_u32_len = fb.size() / 4;
            for py in 0..ph {
                let row_off = py * stride;
                if row_off + pw > fb_u32_len {
                    break;
                }
                unsafe {
                    core::ptr::write_bytes(fb_ptr.add(row_off), 0, pw);
                }
            }
        }
        PixelFormat::Bitmask | PixelFormat::BltOnly => {
            let _ = gop.blt(BltOp::VideoFill {
                color: BltPixel::new(0, 0, 0),
                dest: (0, 0),
                dims: (pw, ph),
            });
        }
    }
}

/// 重新计算 ACPI 表头的 8-bit 校验和（使整张表所有字节相加 mod 256 == 0）。
unsafe fn fix_acpi_checksum(table: *mut u8, len: usize) {
    if len < 36 {
        return;
    }
    *table.add(9) = 0;
    let mut sum: u8 = 0;
    for i in 0..len {
        sum = sum.wrapping_add(*table.add(i));
    }
    *table.add(9) = 0u8.wrapping_sub(sum);
}

/// 从 XSDT（64 位表指针）或 RSDT（32 位表指针）中移除 BGRT 条目并修正 Length 与校验和。
unsafe fn strip_bgrt_from_sdt(sdt_addr: usize, expected_sig: &[u8; 4], entry_size: usize) -> bool {
    if sdt_addr == 0 {
        return false;
    }
    let sdt = sdt_addr as *mut u8;
    let sig = core::slice::from_raw_parts(sdt, 4);
    if sig != expected_sig {
        return false;
    }
    let len = u32::from_le_bytes(core::ptr::read_unaligned(sdt.add(4) as *const [u8; 4])) as usize;
    if len < 36 + entry_size || (len - 36) % entry_size != 0 {
        return false;
    }
    let count = (len - 36) / entry_size;
    let entries_base = sdt.add(36);
    let mut removed = false;
    let mut new_count = 0usize;

    for i in 0..count {
        let ptr_slot = entries_base.add(i * entry_size);
        let child_addr = if entry_size == 8 {
            u64::from_le_bytes(core::ptr::read_unaligned(ptr_slot as *const [u8; 8])) as usize
        } else {
            u32::from_le_bytes(core::ptr::read_unaligned(ptr_slot as *const [u8; 4])) as usize
        };
        let is_bgrt = if child_addr != 0 {
            let child_sig = core::slice::from_raw_parts(child_addr as *const u8, 4);
            child_sig == b"BGRT"
        } else {
            false
        };
        if is_bgrt {
            removed = true;
            continue;
        }
        if new_count != i {
            core::ptr::copy(ptr_slot, entries_base.add(new_count * entry_size), entry_size);
        }
        new_count += 1;
    }

    if removed {
        let new_len = 36 + new_count * entry_size;
        // 清零尾部空位并更新 Length 与 Checksum
        core::ptr::write_bytes(entries_base.add(new_count * entry_size), 0, (count - new_count) * entry_size);
        core::ptr::write_unaligned(sdt.add(4) as *mut [u8; 4], (new_len as u32).to_le_bytes());
        fix_acpi_checksum(sdt, new_len);
    }
    removed
}

/// 从 ACPI XSDT/RSDT 中隐藏厂商 BGRT 表，让 Windows 11 自动绘制原生蓝色四格 Logo + 转圈动画。
fn hide_acpi_bgrt() {
    let rsdp_addr = system::with_config_table(|entries| {
        entries
            .iter()
            .find(|e| e.guid == ACPI2_GUID)
            .or_else(|| entries.iter().find(|e| e.guid == ACPI_GUID))
            .map(|e| e.address as usize)
    });
    let Some(rsdp_addr) = rsdp_addr else {
        return;
    };
    if rsdp_addr == 0 {
        return;
    }
    unsafe {
        let rsdp = rsdp_addr as *const u8;
        let sig = core::slice::from_raw_parts(rsdp, 8);
        if sig != b"RSD PTR " {
            return;
        }
        let rev = *rsdp.add(15);
        let rsdt_addr = u32::from_le_bytes(core::ptr::read_unaligned(rsdp.add(16) as *const [u8; 4])) as usize;
        let mut stripped = strip_bgrt_from_sdt(rsdt_addr, b"RSDT", 4);
        if rev >= 2 {
            let xsdt_addr = u64::from_le_bytes(core::ptr::read_unaligned(rsdp.add(24) as *const [u8; 8])) as usize;
            if strip_bgrt_from_sdt(xsdt_addr, b"XSDT", 8) {
                stripped = true;
            }
        }
        if stripped {
            plog!("acpi: stripped BGRT from XSDT/RSDT for native Windows boot logo");
        }
    }
}

/// 加载并运行任意卷上的 EFI 二进制文件（含可选命令行参数）。
pub fn chainload_on(vol_handle: Handle, path: &str, args: &str) -> Result<(), String> {
    unload_drivers();
    // 启动 Windows bootmgfw.efi 时：确保黑屏并隐藏 ACPI BGRT，触发原生 Win11 蓝色四格 Logo + 转圈动画
    if path.to_ascii_lowercase().contains("bootmgfw.efi") {
        clear_gop_screen_black();
        hide_acpi_bgrt();
    }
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
