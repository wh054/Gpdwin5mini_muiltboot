# PocketBoot 完整使用、刷机与运维手册

本文档面向 **GPD 掌机（512 GB SSD + TF 卡扩容）**，完整记录 PocketBoot 启动器架构、分区布局、单步直刷流程、日常快捷键、跨系统一键重启、常驻 Rescue SSH 排障、TF 卡扩容以及常见故障排查。

---

## 1. 整体启动架构

```mermaid
flowchart LR
    FW["主板 UEFI 固件<br/>（不修改，BootOrder #1 = PocketBoot）"] --> PB["PocketBoot 启动器<br/>\EFI\pocketboot\pocketboot.efi"]
    PB -.启动时自动加载.-> DRV["UsbXbox360Dxe.efi<br/>手柄映射驱动"]
    PB -->|chain| WIN["Windows 11 24H2<br/>\EFI\Microsoft\Boot\bootmgfw.efi"]
    PB -->|chain| BAZ["SteamOS / Bazzite<br/>\EFI\fedora\shimx64.efi"]
    PB -->|linux EFI stub| AND["Android / Bliss OS 16.9.7<br/>\android\kernel + initrd.img<br/>→ p5 /blissos/system.efs"]
    PB -->|linux EFI stub| RES["常驻救援系统 Rescue SSH<br/>\rescue\vmlinuz + sysresccd.img<br/>→ p5 /sysresccd/x86_64/airootfs.sfs"]
```

---

## 2. 512 GB SSD 分区与关键文件布局

母盘原始尺寸为 `460 GiB`（确保兼容所有标称 500 GB / 512 GB 的 NVMe SSD），刷入真机时 `flash-to-ssd.sh` 会自动修复 GPT 尾表并将 `p7 (BAZZITE)` 扩容至 100% 占满真实 SSD。

| 分区 | 卷标 | 大小 | 文件系统 | 用途与关键内容 |
|---|---|---|---|---|
| `p1` | `ESP` | `1 GiB` | FAT32 | PocketBoot、手柄驱动、Windows/Bazzite 引导、Android & Rescue 内核/initrd（已用约 `277 MB`，剩余约 `744 MB`） |
| `p2` | — | `16 MiB` | MSR | Windows 保留分区 |
| `p3` | `Windows` | `128 GiB` | NTFS | Windows 11 24H2（GPD 官方原厂镜像，已设 UTC 时钟与关闭快速启动，含 `C:\PocketBootTools\`） |
| `p4` | `WinRE` | `1 GiB` | NTFS | Windows 恢复环境（`Winre.wim`） |
| `p5` | `ANDROID` | `48 GiB` | ext4 | Bliss OS 16.9.7（`/blissos/system.efs` + `/blissos/data/`）及 SystemRescue 13.03 根镜像（`/sysresccd/`、`/sysrescue.d/`、`/autorun/`） |
| `p6` | `BAZZITE_BOOT` | `2 GiB` | ext4 | Bazzite `/boot` |
| `p7` | `BAZZITE` | 剩余全部（512G 实机约 `296 GiB`） | btrfs | Bazzite 子卷：`root` (`/`)、`var` (`/var`)、`home` (`/var/home`) |

### ESP 分区 (`p1`) 目录结构

```text
\EFI\
├─ BOOT\BOOTX64.EFI                   # PocketBoot 副本（无 NVRAM 项时兜底启动）
├─ pocketboot\
│  ├─ pocketboot.efi                  # PocketBoot 主程序
│  ├─ config.ini                      # 菜单、超时、旋转、启动项配置
│  ├─ rescue-wifi.conf                # 救援系统开机自动连 Wi-Fi 配置
│  ├─ fonts\ui.ttf                    # 中文字体（缺失时自动回退内置 8x8 英文）
│  └─ drivers\UsbXbox360Dxe.efi       # XInput 手柄 UEFI 驱动
├─ Xbox360\config.ini                 # 手柄按键映射配置
├─ Microsoft\Boot\bootmgfw.efi        # Windows 11 引导
└─ fedora\shimx64.efi                 # Bazzite 引导（二级 GRUB 已自动隐藏）
\android\
├─ kernel                             # Bliss OS 16.9.7 EFI-Stub 内核
└─ initrd.img                         # Bliss OS 16.9.7 initrd
\rescue\
├─ vmlinuz                            # SystemRescue 13.03 EFI-Stub 内核
└─ sysresccd.img                      # SystemRescue 13.03 initrd
```

---

## 3. 真机单步直刷流程（免 Ventoy）

### 3.1 制盘（在 Windows 主机执行一次）
准备一张 `32 GB` 及以上的空 U 盘，以**管理员身份**运行 PowerShell：
```powershell
cd d:\CodeSpace\Gpdwin5mini
.\scripts\make-flash-usb.ps1 -DiskNumber <U盘编号>
```
脚本会将 U 盘划分为两个 GPT 分区并完成字节校验：
- **分区 1 (`2 GB FAT32`, `RESCUE1303`)**：原生 UEFI 启动的 SystemRescue 13.03；
- **分区 2 (`剩余 exFAT`, `PB_IMAGE`)**：`gpd512g-3os.img.zst`（`21.98 GB`）、`.sha256`、`flash-to-ssd.sh`、`04-setup-tf-card.sh`。

### 3.2 上 GPD 掌机刷入 SSD
1. 在电脑上**安全弹出** U 盘，插到已接通电源的 GPD 掌机上。
2. 开机按 `Del` / `F2` 进 BIOS，确认 **Secure Boot = Disabled** 并保存退出。
3. 开机连按 **`F7`** 选 U 盘启动 → 进入 SystemRescue 菜单直接回车默认项。
4. 在 `[root@sysrescue ~]#` 终端里先确认内置 512G NVMe 盘名（通常为 `/dev/nvme0n1`）：
   ```bash
   lsblk -o NAME,SIZE,MODEL
   ```
5. 执行两条命令全自动刷盘（约 5~10 分钟）：
   ```bash
   mkdir -p /mnt/usb && mount LABEL=PB_IMAGE /mnt/usb
   bash /mnt/usb/flash-to-ssd.sh /dev/nvme0n1 /mnt/usb/gpd512g-3os.img.zst
   ```
6. 建议对校验提示输入 `y`，核对目标盘后输入大写 **`YES`**。等待脚本自动完成**稀疏写盘 → 修复 GPT → Bazzite 自动扩容占满 SSD → `efibootmgr` 置顶 PocketBoot**。
7. 执行 `reboot` 并拔掉 U 盘，重启即直接进入 **PocketBoot**。

### 3.3 首次进入 Windows 后的收尾
过完 Windows 首次开机设置后，以管理员身份运行 PowerShell 执行：
```powershell
C:\PocketBootTools\install-bootorder-guard.ps1
C:\PocketBootTools\hide-linux-partitions.ps1
```
- `install-bootorder-guard.ps1`：注册开机计划任务，防止 Windows 大版本更新把启动项改回 Windows Boot Manager，同时彻底关闭休眠/快速启动；
- `hide-linux-partitions.ps1`：移除 Windows 误分配给 `ext4`/`btrfs` 分区的盘符，避免弹窗提示“需要格式化”。

---

## 4. 日常操作与快捷键

### 4.1 PocketBoot 菜单操作

| 功能 | 键盘 | GPD 手柄（UsbXbox360Dxe） | 其他 |
|---|---|---|---|
| 上下切换条目 | `↑` / `↓` / `W` / `S` / `K` / `J` | 十字键上下 / 左摇杆上下 / `LB` / `RB` | 音量键 / 指针上下移动 |
| 确认启动 | `Enter` / `Space` | `A` / `Start` / `RT` | 鼠标左键 |
| 返回上级 | `Esc` / `Backspace` / `B` | `B` / `LT` | 鼠标右键 |
| 切换中英文 | `L` | `Y` | 选中「语言 / Language」回车 |
| 高级启动（全盘扫描 `.efi`） | `F2` / `R` | `Select (Back)` | 选中「高级启动模式」回车 |

> 按下任意键都会立刻取消倒计时。每次正常启动某个操作系统，PocketBoot 会自动记录到 UEFI 变量 `PocketBootLast`，下次开机默认高亮该系统。

### 4.2 跨系统一键直达重启（跳过菜单）
通过写入自定义厂商 GUID `{8c1e0a6d-3b5f-4d2e-9a47-5f0b6c2d9e11}` 的 UEFI 变量 `PocketBootOneShot`，下次开机 PocketBoot 会读取并立即删除该变量，直接启动目标系统：

- **在 Windows 中（管理员 PowerShell）**：
  ```powershell
  C:\PocketBootTools\reboot-to.ps1 -Target steamos   # 直达 Bazzite
  C:\PocketBootTools\reboot-to.ps1 -Target android   # 直达 Bliss OS
  C:\PocketBootTools\reboot-to.ps1 -Target firmware  # 直达 BIOS
  ```
- **在 Bazzite / 救援系统中（终端）**：
  ```bash
  sudo pocketboot-reboot-to windows   # 直达 Windows 11
  sudo pocketboot-reboot-to android   # 直达 Bliss OS
  sudo pocketboot-reboot-to steamos   # 直达 Bazzite
  ```

---

## 5. 配置文件说明（无需重新编译）

### 5.1 `\EFI\pocketboot\config.ini`
直接编辑 ESP 分区中的 `config.ini` 即可即时生效：
- `timeout = 8`：倒计时秒数（`-1` 禁用倒计时，`0` 无按键时直接启动默认项）；
- `default = @last`：默认项（`@last` 记忆上次，或填具体条目 ID 如 `windows`、`steamos`、`android`、`rescue`）；
- `rotation = 0`：屏幕顺时针旋转角度，支持 `0` / `90` / `180` / `270`（**若真机 UEFI 阶段为竖屏，改为 `90` 或 `270`**）；
- `resolution = keep`：显示分辨率，支持 `keep` / `max` / `1920x1080` 等；
- `log = false`：设为 `true` 时会在 ESP 写入 `\EFI\pocketboot\pocketboot.log` 用于排障。

### 5.2 `\EFI\Xbox360\config.ini`（手柄适配）
- 默认已将十字键与左摇杆映射为方向键、`A` 映射为 `Enter`。
- 若新款掌机手柄的 USB VID/PID 不在驱动内置的 40+ 设备列表中，可在 Windows 设备管理器查看手柄硬件 ID，取消文件末尾 `[CustomDevices]` 中的注释并填入即可：
  ```ini
  [CustomDevices]
  Device1=0x045E:0x028E:GPD Built-in Gamepad
  ```

### 5.3 `\EFI\pocketboot\rescue-wifi.conf`（救援系统 Wi-Fi 预配）
在 Windows 或 Linux 下挂载 ESP，编辑 `\EFI\pocketboot\rescue-wifi.conf`：
```ini
WIFI_SSID="你的WiFi名称"
WIFI_PASS="你的WiFi密码"
SSH_ROOT_PASS="pocketboot"
```
填好后，以后从菜单进入 **救援系统 (Rescue SSH)** 会自动连上该 Wi-Fi 并以指定密码开启 SSH。

---

## 6. 常驻救援系统（Rescue SSH）远程排障指南

当任意系统无法启动、需要微调配置或排查真机硬件问题时，无需插 U 盘：
1. 在 PocketBoot 菜单选择 **救援系统 (Rescue SSH)**。
2. 约 20~30 秒进入 `SystemRescue 13.03` root 终端，SSH 服务已自动开启且防火墙已放行：
   - 账号：`root`
   - 默认密码：`pocketboot`（可在 `rescue-wifi.conf` 中修改）
3. 如果尚未预配 Wi-Fi，在掌机终端执行以下任一命令联网：
   ```bash
   nmtui                                # 方向键图形界面选 Wi-Fi
   # 或命令行一键连：
   connect-wifi "WiFi名称" "WiFi密码"
   ```
4. 查看局域网 IP：
   ```bash
   ip -4 -br addr
   ```
5. 在电脑上直接 SSH 连入掌机进行维护：
   ```bash
   ssh root@<掌机IP>
   ```
   常用维护命令：
   - 挂载 ESP 改配置：`mkdir -p /mnt/esp && mount LABEL=ESP /mnt/esp`
   - 检查/修复 UEFI 启动项：`efibootmgr -v`
   - 切回其他系统：`pocketboot-reboot-to windows`

---

## 7. TF 卡三系统扩容方案

插入 TF 卡（建议 **A2 / U3 / V30** 高耐久卡）后，在 Bazzite（或救援系统）中运行 U 盘里的 `04-setup-tf-card.sh`：
```bash
sudo bash 04-setup-tf-card.sh
```
提供两种分区模式：
- **模式 A（推荐）：双分区 `exFAT (SHARE_TF)` + `ext4 (STEAM_TF)`**
  - `SHARE_TF`（默认 50%，exFAT）：挂载于 `/var/mnt/share_tf`，Windows / Android / Bazzite 三系统原生读写，适合放 Windows 游戏、模拟器 ROM、影音与共享资料；
  - `STEAM_TF`（默认 50%，ext4）：挂载于 `/var/mnt/steam_tf`，在 Steam「设置 → 存储空间」添加 `/var/mnt/steam_tf/SteamLibrary`，原生支持 Linux 权限与符号链接，Proton 100% 不报错；
  - 回到 Windows 后执行一次 `C:\PocketBootTools\hide-linux-partitions.ps1`，避免 Windows 给 `STEAM_TF` 弹出格式化提示。
- **模式 B：整卡 `exFAT (SHARE_TF)`**
  - 全部空间三系统共享读写，适合以 Windows 游戏、Android 存储和模拟器 ROM 为主的使用方式。

---

## 8. 开发、重建母盘与虚拟机测试

若后续修改了 PocketBoot 源码或想更新母盘内各系统版本：

1. **重新编译 PocketBoot**：
   ```powershell
   .\scripts\build.ps1 -IncludeFont
   ```
2. **重建 460 GiB 母盘并打包 `gpd512g-3os.img.zst`**：
   - 阶段 1（管理员 PowerShell）：`.\scripts\master-stage1-windows.ps1`
   - 阶段 2（普通 PowerShell，全自动无头串口）：`python .\scripts\run-stage2-headless.py`
   - 阶段 3（压缩打包与生成 SHA256）：`.\scripts\master-stage3-pack.ps1`
3. **本机虚拟 NVMe 无损全量测试**：
   - 交互式弹窗体验：`.\scripts\test-master-vm.ps1`（加 `-ResetSnapshot` 恢复纯净状态）
   - 自动化四系统 + SSH 回归测试：`python .\scripts\verify-all-4-systems.py all`

---

## 9. 常见问题排查

| 问题现象 | 原因与解决方法 |
|---|---|
| 开机直接进 Windows，看不到 PocketBoot | Windows 更新重写了 UEFI 启动顺序。在 Windows 管理员 PowerShell 运行 `C:\PocketBootTools\install-bootorder-guard.ps1`，或在救援系统运行 `efibootmgr -c -d /dev/nvme0n1 -p 1 -L PocketBoot -l '\EFI\pocketboot\pocketboot.efi'`。 |
| PocketBoot 界面是竖屏的 | GPD 屏幕面板在 UEFI GOP 阶段原生为竖屏。编辑 ESP 中的 `\EFI\pocketboot\config.ini`，将 `rotation = 0` 改为 `90` 或 `270`。 |
| 开机菜单手柄没反应 | 可先把 GPD 侧边开关拨到**鼠标/键盘模式**操作；同时进入 Windows 查看手柄硬件 ID，填进 `\EFI\Xbox360\config.ini` 的 `[CustomDevices]` 中。 |
| Windows 与 Bazzite 之间时间差 8 小时 | 已在离线镜像里预设 `RealTimeIsUniversal = 1`。若被重装覆盖，在 Windows 管理员命令行执行：`reg add HKLM\SYSTEM\CurrentControlSet\Control\TimeZoneInformation /v RealTimeIsUniversal /t REG_DWORD /d 1 /f`。 |
| Windows 提示某盘符“需要格式化” | **千万不要点格式化！**那是 `ANDROID`（ext4）或 `STEAM_TF`（ext4）分区。运行 `C:\PocketBootTools\hide-linux-partitions.ps1` 去掉盘符即可。 |
| 刷机前开启了 BitLocker | 更换引导链会改变 TPM 度量值，操作前务必备份恢复密钥或先暂停 BitLocker，进 Windows 后再重新启用。 |
| 释放本机临时构建空间 | 确认直刷 U 盘已验证无误后，可删除 `build\master\gpd512g-3os.vhdx` 和 `gpd512g-3os.qcow2` 释放约 `70 GB` 空间，仅保留 `gpd512g-3os.img.zst` 和 `.sha256` 归档。 |
