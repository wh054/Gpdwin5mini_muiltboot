# PocketBoot 方案 B 完整部署指南（512 GB SSD + TF 卡扩容）

本方案**不修改主板 UEFI 固件**，把 **Windows 11 24H2（GPD 原厂镜像）**、**SteamOS（Bazzite 掌机版）**、**Android（Bliss OS 16.9.7）** 与 **PocketBoot 图形启动器** 完整部署到 512 GB SSD，并提供 TF 卡三系统扩容方案。

---

## 一、512 GB SSD 分区规划（可用约 476 GiB）

| 分区号 | 卷标 | 大小 | 文件系统 | 用途 |
|---|---|---|---|---|
| `p1` | `ESP` | `1 GB` | FAT32 | PocketBoot、手柄驱动、Windows 引导、Bazzite 引导、Android `kernel` + `initrd.img` |
| `p2` | `MSR` | `16 MB` | — | Windows 保留分区 |
| `p3` | `Windows` | `128 GB` | NTFS | Windows 11 24H2（系统与常用软件，大型游戏可放 TF 卡） |
| `p4` | `WinRE` | `1 GB` | NTFS | Windows 恢复环境（`Winre.wim`） |
| `p5` | `ANDROID` | `48 GB` | ext4 | Bliss OS 16.9.7（`/blissos/system.efs` + `/blissos/data/`） |
| `p6` | `BAZZITE_BOOT` | `2 GB` | ext4 | Bazzite `/boot` |
| `p7` | `BAZZITE` | 剩余全部（约 `296 GiB`） | btrfs | Bazzite `/`、`/var`、`/var/home` 子卷 |

## 二、TF 卡扩容方案（两种模式可选）

部署完成后，在 Bazzite 里运行 `sudo bash 04-setup-tf-card.sh` 即可一键初始化 TF 卡：

- **模式 A（推荐）：双分区 `exFAT (SHARE_TF)` + `ext4 (STEAM_TF)`**
  - `SHARE_TF`（默认 50%，exFAT）：Windows 游戏/资料 + Android 媒体/模拟器 ROM + Bazzite 共享文件，三系统原生读写。
  - `STEAM_TF`（默认 50%，ext4）：Bazzite/SteamOS 专属 Steam 游戏库，原生支持 Linux 权限与符号链接，Proton 100% 不报错。
  - 回到 Windows 后执行一次 `C:\PocketBootTools\hide-linux-partitions.ps1`，避免 Windows 弹出“需要格式化”。
- **模式 B：整卡 `exFAT (SHARE_TF)`**
  - 三系统直接通用读写，最适合以 Windows 游戏、影音、模拟器 ROM 为主的用法。

---

## 三、准备一张 Ventoy 维护 U 盘（建议 64 GB 以上）

1. 用 Ventoy 初始化 U 盘（分区格式选 **exFAT**）。
2. 在 U 盘根目录放入以下引导 ISO：
   - **任意通用 WinPE ISO**（如微 PE / FirPE，用于进入命令行运行阶段 1 脚本——**不要直接从 GPD 原厂 ISO 启动一键恢复**，它会清空全盘！）
   - **Bazzite Live ISO**：`bazzite-deck-stable-live-amd64.iso`（可用 `.\scripts\download-bazzite.ps1` 通过本地代理下载）
3. 在本机运行打包脚本（假设 U 盘盘符为 `E:`），把 PocketBoot、手柄驱动、Bliss OS、GPD `Install.wim` 及全部脚本铺进 `E:\PocketBootDeploy\`：
   ```powershell
   .\scripts\prepare-deploy-kit.ps1 -TargetDir "E:\PocketBootDeploy" -ExtractGpdWindows
   ```
   > 若 U 盘里直接放了整个 GPD 原厂 ISO 并在 PE 下挂载，也可以不加 `-ExtractGpdWindows`，脚本会自动扫描所有盘符下的 `\Images\Install.wim`。

---

## 四、上机部署三步走

> **动手前提醒**：请先备份原机重要数据及 BitLocker 恢复密钥；在 BIOS 里先**暂时关闭 Secure Boot**，等三个系统全部跑通后再按需配置 MOK。

### 阶段 1：WinPE 释放 Windows 11（约 5 分钟）
1. 插上 Ventoy U 盘，开机按 `F7`（或 GPD 启动菜单热键）从 U 盘启动进入 **WinPE**。
2. 打开命令行，运行：
   ```cmd
   E:\PocketBootDeploy\winpe\01-deploy-windows.cmd
   ```
3. 看清磁盘编号（例如内置 512G NVMe 通常是 `0`），输入编号与 `YES`。脚本会自动完成：
   - 建 `1GB ESP` + `16MB MSR` + `128GB Windows` + `1GB WinRE`（其余约 345 GiB 留空）；
   - DISM 释放 GPD 原厂 `Install.wim` 并应用 `zh-CN` 与 OEM 文件；
   - 写入 WinRE 与 UEFI 引导，离线开启 UTC 时钟、关闭快速启动；
   - 预置 PocketBoot、手柄驱动和 Android 内核到 ESP，并拷贝辅助脚本到 `C:\PocketBootTools\`。
4. 拔掉 U 盘重启一次进入 Windows 完成首次开机设置；进桌面后用管理员 PowerShell 运行：
   ```powershell
   C:\PocketBootTools\install-bootorder-guard.ps1
   ```

### 阶段 2A：Linux Live 写入 Android（Bliss OS 16.9.7）
1. 插上 Ventoy U 盘，选择启动 **Bazzite Live ISO** 进入 Live 桌面。
2. 打开终端，进入 U 盘的 `PocketBootDeploy/linux/` 目录，运行：
   ```bash
   sudo bash 02-install-android.sh
   ```
3. 确认内置 SSD（通常是 `/dev/nvme0n1`），脚本会自动在未分配空间头部建 `48G ext4 (ANDROID)` 分区、写入 `system.efs` 与 `data/` 目录，并同步最新内核和 PocketBoot 到 ESP。

### 阶段 2B：安装 Bazzite（SteamOS）并置顶 PocketBoot
1. 直接点击 Bazzite Live 桌面的 **Install Bazzite**，到达「安装目标位置」时选择 **自定义 / 高级自定义（Blivet-GUI）**：
   - 选中已有的 **1 GB FAT32（`nvme0n1p1`）** → 挂载点填 `/boot/efi`，**千万不要勾选格式化**；
   - 在剩余约 `298 GiB` 未分配空间新建 **2 GB `ext4`** → 挂载点 `/boot`；
   - 剩余全部空间建 **`btrfs`**，并在其下建子卷：`/`、`/var`、`/var/home`。
2. 装完重启进入 Bazzite 桌面，打开终端执行收尾脚本：
   ```bash
   sudo bash 03-finalize-pocketboot.sh
   ```
   脚本会自动隐藏 Bazzite 的二级 GRUB 菜单、把 **PocketBoot** 注册为 UEFI 第一启动项，并安装 `pocketboot-reboot-to` 一键切系统工具。
3. 插入 TF 卡后，如需配置三系统共享/Steam 库扩容：
   ```bash
   sudo bash 04-setup-tf-card.sh
   ```

---

## 五、日常快捷操作

- **开机菜单操作**：方向键 / 手柄十字键 / 左摇杆切换，`Enter` / 手柄 `A` 确认，`F2` / 手柄 `Select` 进入高级 EFI 扫描，`L` / 手柄 `Y` 切换中英文。
- **竖屏适配**：如果真机 UEFI 阶段画面旋转了 90°，编辑 ESP 中的 `\EFI\pocketboot\config.ini`，把 `rotation = 0` 改成 `90` 或 `270`。
- **系统内一键直达重启（跳过菜单）**：
  - Windows（管理员 PowerShell）：`C:\PocketBootTools\reboot-to.ps1 -Target steamos`（或 `android`）
  - Bazzite（终端）：`sudo pocketboot-reboot-to windows`（或 `android`）
