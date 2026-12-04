# 路线 2：整盘成品镜像单步直刷指南（`gpd512g-3os.img.zst`）

本路线把 **PocketBoot + Windows 11（GPD 原厂）+ Android（Bliss OS 16.9.7）+ SteamOS（Bazzite）** 先在当前 Windows 电脑上预装成一个 `460 GiB` 的稀疏母盘并压缩为单个文件 `gpd512g-3os.img.zst`（约 `16~20 GB`）。

**上 GPD 真机时只需 1 步**：任意 Linux Live 启动，运行 **1 条命令**，5~10 分钟全部就绪，自动把末尾的 Bazzite 分区扩容占满实机 SSD 并把 PocketBoot 置顶。

---

## 一、在当前 Windows 电脑上制作整盘镜像（3 条命令）

### 阶段 1：写入 Windows 11 + PocketBoot + 手柄驱动（需管理员 PowerShell，约 3 分钟）
右键「以管理员身份运行 PowerShell」，进入 `d:\CodeSpace\Gpdwin5mini`：
```powershell
.\scripts\master-stage1-windows.ps1
```
它会自动创建 `build\master\gpd512g-3os.vhdx`（460 GiB 动态稀疏盘，仅占实际写入大小），自动挂载你的 `GPD_P4_MiniPro_D1_Windows11_26100_3476_20250314_User.iso` 释放 `Install.wim`、`Winre.wim`、写 `bcdboot`、离线开启 UTC 时钟、关闭快速启动并植入 PocketBoot 与 Android 内核。

### 阶段 2：在 QEMU 内全自动写入 Android + Bazzite（无需管理员）
```powershell
.\scripts\master-stage2-linux.ps1
```
QEMU 会自动启动 Bazzite Live 桌面并挂载母盘与载荷盘。进桌面后打开终端执行一条命令：
```bash
sudo bash /run/media/*/*/install-in-vm.sh
```
脚本会自动建好 `p5 (48G ANDROID)`、`p6 (2G /boot)`、`p7 (Bazzite btrfs)`，复制 Bliss OS，通过 `bootc install to-filesystem` 无交互写入 Bazzite、隐藏二级 GRUB、执行 `fstrim` 后自动关机。

### 阶段 3：压缩为单文件整盘镜像 `gpd512g-3os.img.zst`
```powershell
.\scripts\master-stage3-pack.ps1
```
完成后会输出：
- `build\master\gpd512g-3os.img.zst`
- `build\master\gpd512g-3os.img.zst.sha256`

---

## 二、上 GPD 掌机单步直刷（真机只需 1 条命令）

1. 把 `gpd512g-3os.img.zst`、`gpd512g-3os.img.zst.sha256`、`deploy\flash\flash-to-ssd.sh` 和 `deploy\linux\04-setup-tf-card.sh` 复制到 Ventoy U 盘（exFAT）。
2. 用 U 盘启动任意 Linux Live（如 Bazzite Live / SystemRescue / Ubuntu Live）。
3. 打开终端，执行一条命令：
   ```bash
   sudo bash /path/to/flash-to-ssd.sh /dev/nvme0n1 /path/to/gpd512g-3os.img.zst
   ```
4. 输入 `YES` 确认，等待 5~10 分钟自动完成：
   - 稀疏流式写入整盘；
   - 自动修复 GPT 尾表，并把 Bazzite 分区扩容到 100% 占满实机 512 GB SSD；
   - 自动通过 `efibootmgr` 把 PocketBoot 设为开机第一项。
5. 拔 U 盘重启，直接进入 PocketBoot 选系统！
   - 首次进 Windows 后，用管理员 PowerShell 运行一次 `C:\PocketBootTools\install-bootorder-guard.ps1`（防 Windows 更新抢启动项）。
   - 插上 TF 卡后，在 Bazzite 里运行 `sudo bash 04-setup-tf-card.sh` 即可配置三系统 TF 卡扩容。
