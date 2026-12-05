# 实机测试记录与问题解决归档（GPD WIN Mini 2025 / `G1617-02-L`）

- **测试设备**：GPD WIN Mini 2025（主板 `G1617-02-L`，AMD 8840U，Intel AX210 Wi-Fi，内置手柄 `045e:028e` Xbox 360 Controller）
- **测试存储**：WD Blue SN580 1TB（`931.5 GiB`）+ 128 GB exFAT TF 卡
- **固件状态**：Secure Boot 关闭，UEFI 原生横屏

---

## 一、四系统实机全部验证通过项

- **PocketBoot 启动器**：原生横屏正常渲染中文菜单与星轨界面；手柄方向切换与 **`A` 键确认**、实体键盘均可用。
- **Windows 11 24H2（`128 GiB` NTFS）**：正常启动与使用；提供双击脚本 [fix-pocketboot-order.bat](../deploy/windows/fix-pocketboot-order.bat)（中英文系统通用）一键将 PocketBoot 置顶、关闭快速启动、开启 UTC 时钟并注册防抢启动项计划任务。
- **SteamOS / Bazzite（`150 GiB` Btrfs）**：开机自动登录 `bazzite` 进入 **Steam Gaming Mode**（`Steam Big Picture Plus`），桌面模式与游戏模式切换正常；开机自动挂载 `SHARE` 共享盘至 `/var/mnt/SHARE`（`~/SHARE`）。
- **Android / Bliss OS 16.9.7（`48 GiB` ext4）**：
  - 正常启动与使用，已验证原生 `x86_64` 应用（Firefox / Clash Meta 等）安装运行正常；
  - Wi-Fi 自动连接且无「网络连接受限」；
  - 固定端口无线 ADB（`5555`）开机自动监听；
  - TF 卡专用目录隔离挂载至 `/data/TF_Android`（读写满速，TF 卡根目录与 `SHARE` 对安卓完全不可见）。
- **常驻救援系统（Rescue SSH / SystemRescue 13.03）**：离线启动正常，开机通过 `/run/archiso/bootmnt/autorun/autorun` 读取 ESP `\EFI\pocketboot\rescue-wifi.conf` 自动连接 Wi-Fi 并开启 OpenSSH。
- **1 TB SSD 实机最终分区布局**：
  - `p1` ESP（`1 GiB` FAT32）/ `p2` MSR（`16 MiB`）/ `p3` Windows（`128 GiB` NTFS）/ `p4` WinRE（`1 GiB` NTFS）
  - `p5` ANDROID（`48 GiB` ext4）/ `p6` BAZZITE_BOOT（`2 GiB` ext4）/ `p7` BAZZITE（`150 GiB` Btrfs）/ `p8` SHARE（`601.5 GiB` exFAT，三系统互通共享盘）

---

## 二、已定位并彻底解决的关键问题

### 1. Windows 11 启动蓝屏 `0xc0000017` / `0xc0000221` — **已解决**
- **根因**：旧版 `deploy/flash/flash-to-ssd.sh` 使用 `zstdcat | dd bs=16M conv=sparse` 且刷盘前未执行 `blkdiscard`。在已有旧数据的物理 NVMe SSD 上，`conv=sparse` 跳过全 `0` 块导致旧盘残留脏数据混入新系统文件（实测 `\Windows\System32\ntoskrnl.exe` PE 校验和失败，触发 `0xc0000221`）。
- **修复**：
  1. 修复 [flash-to-ssd.sh](../deploy/flash/flash-to-ssd.sh)：写入前先执行 `blkdiscard -f`，移除危险的 `conv=sparse`，加上 `iflag=fullblock` 确保逐字节写干净；
  2. 真机在 Rescue SSH 下对 `nvme0n1p3` 执行 `blkdiscard -f` + `mkfs.ntfs` 后通过 `wimapply` 原地重新释放 GPD 原厂 `Install.wim`，`bootmgfw.efi` / `winload.efi` / `ntoskrnl.exe` PE 校验和全部通过；
  3. 修复 [install-bootorder-guard.ps1](../deploy/windows/install-bootorder-guard.ps1) 在中文 Windows 下 `bcdedit /enum firmware` 输出中文关键字导致正则不匹配的 Bug，并新增纯 ASCII 双击脚本 [fix-pocketboot-order.bat](../deploy/windows/fix-pocketboot-order.bat)。

### 2. Bazzite 卡在 SDDM 登录页无可选用户 & Steam Gaming Mode 闪退 — **已解决**
- **根因**：
  1. `/ostree/deploy/default/deploy/` 下存在多个 OSTree 部署目录，早期修复改到了旧部署而非当前激活部署，且在无 SELinux 的救援系统中编辑 `/etc/passwd` 等文件丢失了 `security.selinux` 扩展属性；
  2. 同样受旧版 `conv=sparse` 写盘污染，Btrfs 报出上万次全 `0` 块（`expected csum 0x8941f998`）校验错误，`ostree fsck --all` 查出 22 个损坏对象（含 `/usr/lib64/libpython3.15.so.1.0`），导致 `gamescope-session-plus` 启动即崩并回退桌面。
- **修复**：
  1. 在真正激活的 OSTree 部署中创建 `bazzite`（UID `1000`，`wheel` 组），配置 `zz-bazzite-autologin.conf` 并使用 Bazzite 自带 `setfiles` 恢复 `/etc/passwd`、`/etc/shadow`、`/etc/group`、`/var/home/bazzite` 及 `/etc/fstab` 的 SELinux 上下文；
  2. 删除 22 个损坏对象及对应的 9 个容器层缓存 ref，通过 `rpm-ostree rebase` 在线拉取干净层完成自愈（`REPAIRED_22_OBJECTS_ERRORS=0`），重启后直接正常进入 Steam Gaming Mode。

### 3. SystemRescue 13 救援系统开机未自动连 Wi-Fi — **已解决**
- **根因**：SystemRescue 13 默认仅执行无后缀脚本 `autorun`（未配置 `ar_suffixes` 时跳过 `autorun0`），且 `sysrescue-autorun.service` 为 `Type=oneshot`，后台 `&` 子进程会在脚本退出时被 systemd 回收。
- **修复**：将救援分区脚本重命名为 `autorun`，并改为同步创建 NetworkManager `autoconnect` 连接配置 + `nmcli dev wifi rescan` 重试。

### 4. Android（Bliss OS 16.9.7）Wi-Fi 自动重连、固定端口 ADB、HEVC 视频解码崩溃与 TF 卡隔离挂载 — **已解决**
- **HEVC（H.265）视频播放中断 / `c2.android.hevc.decoder` 崩溃**：
  - **根因**：Bliss OS 16.9.7 `/system/etc/init.sh` 识别的内核参数名是 **`FFMPEG_CODEC2_PREFER=1`**，而旧版 `config/config.ini` 写成了 `FFMPEG_PREFER_C2=1`，导致 `debug.ffmpeg-codec2.rank` 被设为 `4294967295`（禁用 FFmpeg Codec2），ExoPlayer 被迫回退到 Google 软解 `c2.android.hevc.decoder` 并直接崩溃（`Error 0xffffffe0 / DEAD_OBJECT`）。
  - **修复**：已将 [config.ini](../config/config.ini) 中 Android 启动参数更正为 `FFMPEG_CODEC=1 FFMPEG_CODEC2_PREFER=1`，重启后系统优先使用 `c2.ffmpeg.hevc.decoder`，H.265/HEVC 视频播放恢复正常。
- **Wi-Fi「网络连接受限」与不自动重连**：通过 `settings put global` 将 `captive_portal_http/https/fallback_url` 改为国内可达的 `connect.rom.miui.com/generate_204`，消除误判并恢复开机自动重连。
- **固定端口无线 ADB**：设置 `persist.adb.tcp.port=5555`（配合 `adb_enabled=1`），开机后自动监听 `5555` 端口，无需每次手动开无线调试。
- **TF 卡专用子目录彻底隔离挂载（方案 B）**：
  - 不修改 `system.efs`，通过向原版 `\android\initrd.img.bak` 追加单文件覆盖层（`cat initrd.img.bak overlay.cpio.gz > initrd.img`），在 `mount_data` 之后将 TF 卡内的 `AndroidData/` 单独 `mount --bind` 至 **`/data/TF_Android`**（`fmask=0000,dmask=0000`），并立即 `umount` + `rmdir` 临时挂载点；
  - 避开 Android 11+ `/sdcard`（`/dev/fuse`）跨文件系统挂载报 `EXDEV (Cross-device link)` 的限制，`/data/TF_Android` 满速读写且 TF 卡根目录（`CodeSpace/`、`Game/`）与 `SHARE` 对安卓完全不可见。

### 5. GPD WIN Mini 内置手柄全系统偶尔无响应（备忘）
- **现象**：连续多次热重启后，内置手柄 MCU（USB `05e3:0606` Hub 下 `045e:028e` / `045e:0009`）可能出现 USB 仍能枚举但按键扫描假死（连硬件鼠标模式也无反应）。
- **处理**：彻底关机并拔掉电源线静置 15~20 秒冷启动，或在关机状态下用卡针按机身侧面 Reset 复位孔约 5 秒给 EC/手柄 MCU 断电复位即可恢复。
