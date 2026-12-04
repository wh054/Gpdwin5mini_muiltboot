# PocketBoot —— GPD 掌机多系统 UEFI 启动器与全自动部署方案

**不修改主板 UEFI 固件**：将自研 Rust UEFI 启动器 `pocketboot.efi` 放到 ESP 分区并设为 `BootOrder` 第一项。开机后直接进入掌机友好的中文图形菜单，支持手柄直接操控，无缝切换 **Windows 11**、**SteamOS（Bazzite）**、**Android（Bliss OS 16.9.7）** 与 **常驻离线救援系统（SystemRescue 13.03，自动开启 SSH + Wi-Fi 联网）**，并提供 512 GB SSD 整盘单步直刷镜像流水线与 TF 卡三系统扩容方案。

---

## 文档导航

- **完整使用、配置、刷机与排障手册**：[docs/MANUAL.md](docs/MANUAL.md)
- **实机测试记录与当前已知问题（GPD WIN Mini 2025）**：[docs/KNOWN_ISSUES.md](docs/KNOWN_ISSUES.md)
- **路线 2（推荐）：整盘单步直刷镜像制作与刷机指南**：[deploy/ROUTE2_IMAGE_GUIDE.md](deploy/ROUTE2_IMAGE_GUIDE.md)
- **路线 1（备选）：分步脚本部署指南**：[deploy/DEPLOY_GUIDE.md](deploy/DEPLOY_GUIDE.md)

---

## 核心特性

- **零固件侵入**：纯 ESP 分区 EFI 应用（约 `191 KB`），支持 UEFI NVRAM 记忆上次系统（`PocketBootLast`）与系统内一键直达重启（`PocketBootOneShot`）。
- **掌机原生体验**：深蓝金边双栏界面，支持 `0°/90°/180°/270°` 软件旋转渲染；内置集成 `SkorionOS/UsbXbox360Dxe`（v1.3.0）手柄驱动，十字键/左摇杆切换、`A` 确认、`B` 返回、`Y` 切语言、`Select` 进入全盘 EFI 扫描。
- **四系统统一引导**：
  - **Windows 11 24H2**（GPD 官方镜像，128 GiB）：链式加载 `\EFI\Microsoft\Boot\bootmgfw.efi`
  - **SteamOS / Bazzite**（`bazzite-deck:stable`，自动扩容占满剩余 SSD）：链式加载 `\EFI\fedora\shimx64.efi`（已隐藏二级 GRUB）
  - **Android / Bliss OS 16.9.7**（48 GiB ext4）：EFI Stub 直接加载 `\android\kernel` + `\android\initrd.img`
  - **常驻救援系统 Rescue SSH**（SystemRescue 13.03）：EFI Stub 直接加载 `\rescue\vmlinuz` + `\rescue\sysresccd.img`，开机自动启动 SSH（`root` / `pocketboot`），支持 Wi-Fi 自动连接与 `nmtui` 联网排障
- **TF 卡三系统扩容**：配套 `04-setup-tf-card.sh`，支持 `exFAT (SHARE_TF)` + `ext4 (STEAM_TF)` 双分区（三系统互通 + Proton 游戏库 100% 兼容）或整卡 `exFAT`。
- **免 Ventoy 单步直刷 U 盘**：`make-flash-usb.ps1` 一键把 32 GB 及以上 U 盘做成双分区原生 UEFI 刷机盘，插上掌机两条命令完成整盘恢复。

---

## 项目目录结构

```text
Gpdwin5mini/
├─ launcher/                      # Rust UEFI 启动器源码 (x86_64-unknown-uefi)
│  └─ src/
│     ├─ main.rs                  # 入口与看门狗关闭
│     ├─ app.rs                   # 主流程：配置、驱动、OneShot、菜单与倒计时
│     ├─ config.rs                # INI 配置解析器
│     ├─ state.rs                 # UEFI 变量读写 (PocketBootLast / PocketBootOneShot)
│     ├─ volumes.rs               # 卷发现、DevicePath 构造、全盘 EFI 扫描
│     ├─ bootload.rs              # DXE 驱动加载、Chainload、Linux EFI Stub、进 BIOS
│     ├─ gfx.rs                   # 双缓冲软渲染画布与 GOP 旋转输出
│     ├─ text.rs                  # TTF 中文字体渲染 (ab_glyph) + 8x8 回退字体
│     ├─ input.rs                 # 键盘 / 音量键 / 手柄映射 / 指针统一输入
│     └─ ui.rs                    # 双栏掌机菜单与高级 EFI 扫描页
├─ config/
│  ├─ config.ini                  # PocketBoot 菜单与启动项配置
│  └─ rescue-wifi.conf            # 救援系统开机自动连接 Wi-Fi 配置模板
├─ assets/drivers/
│  ├─ UsbXbox360Dxe.efi           # XInput 手柄转键盘/鼠标 UEFI DXE 驱动 (v1.3.0)
│  └─ xbox360-config.ini          # PocketBoot 定制手柄键位映射
├─ deploy/
│  ├─ flash/flash-to-ssd.sh       # 真机单步稀疏直刷 + 自动扩容 Bazzite + 置顶 PocketBoot
│  ├─ image-builder/install-in-vm.sh  # 母盘制作阶段 2（虚拟机内全自动写 Android + Bazzite）
│  ├─ windows/                    # Windows 配套工具 (防抢启动项 / reboot-to / 隐藏 Linux 分区)
│  ├─ linux/                      # 分步脚本与 TF 卡扩容脚本 (04-setup-tf-card.sh)
│  └─ winpe/01-deploy-windows.cmd # 路线 1 WinPE 释放脚本
├─ scripts/
│  ├─ build.ps1                   # 编译 pocketboot.efi 并打包 build\esp\
│  ├─ run-qemu.ps1                # 快速预览 PocketBoot 启动菜单
│  ├─ master-stage1-windows.ps1   # 路线 2 阶段 1：写入 VHDX (Windows + PocketBoot)
│  ├─ master-stage2-linux.ps1     # 路线 2 阶段 2：VHDX->qcow2 并启动 Bazzite Live VM
│  ├─ run-stage2-headless.py      # 路线 2 阶段 2 无头串口全自动执行器
│  ├─ master-stage3-pack.ps1      # 路线 2 阶段 3：导出稀疏镜像并压缩 gpd512g-3os.img.zst
│  ├─ test-master-vm.ps1          # 虚拟 NVMe 无损快照交互式实测四系统
│  ├─ verify-all-4-systems.py     # 四系统 + Rescue SSH 全自动回归测试脚本
│  └─ make-flash-usb.ps1          # 免 Ventoy 一键制作 32GB+ 原生 UEFI 直刷 U 盘
└─ docs/
   └─ MANUAL.md                   # 完整使用、刷机、配置与排障手册
```

---

## 常用命令速查

```powershell
# 1. 仅编译 PocketBoot 并打包 ESP（含中文字体与手柄驱动）
.\scripts\build.ps1 -IncludeFont

# 2. 在 QEMU 里快速预览 PocketBoot 界面
.\scripts\run-qemu.ps1 -IncludeFont

# 3. 在虚拟 NVMe 快照中交互式实测完整母盘四系统（不污染母盘）
.\scripts\test-master-vm.ps1

# 4. 运行自动化回归测试（截屏验证 4 个系统 + 实测 SSH 握手）
python .\scripts\verify-all-4-systems.py all

# 5. 免 Ventoy 一键制作直刷 U 盘（需管理员 PowerShell，替换实际 USB 磁盘编号）
.\scripts\make-flash-usb.ps1 -DiskNumber 2
```

详细操作步骤与排障方法请直接查阅 [docs/MANUAL.md](docs/MANUAL.md)。
