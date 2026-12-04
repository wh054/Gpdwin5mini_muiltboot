# 实机测试记录与当前已知问题（GPD WIN Mini 2025 / `G1617-02-L`）

- **测试设备**：GPD WIN Mini 2025（主板 `G1617-02-L`，AMD 8840U，Intel AX210 Wi-Fi，内置手柄 `045e:028e` Xbox 360 Controller）
- **测试存储**：WD Blue SN580 1TB（`931.5 GiB`）+ 128 GB exFAT TF 卡
- **固件状态**：Secure Boot 关闭，UEFI 原生横屏

---

## 一、已验证通过项

- **单步直刷与自动扩容**：使用免 Ventoy 双分区 U 盘通过 `flash-to-ssd.sh` 稀疏直刷 `gpd512g-3os.img.zst`（SHA256 校验通过），耗时 `3 分 54 秒`，GPT 修复与 `p7 (BAZZITE)` 自动扩容至 `751.5 GiB` 正常，`PocketBoot` 置顶为 `BootOrder` 第一项。
- **PocketBoot 启动器界面**：原生横屏正常渲染中文菜单与星轨界面；手柄方向切换与实体键盘 `Enter` 确认可用。
- **常驻救援系统（Rescue SSH）**：离线启动 `SystemRescue 13.03` 正常，Intel AX210 Wi-Fi 联网正常，OpenSSH 自动启动且远程 SSH 维护已实测可用。
- **Android（Bliss OS 16.9.7）**：PocketBoot 通过 EFI Stub 加载 `\android\kernel` + `\android\initrd.img` 并挂载 `p5 /blissos/system.efs`，可正常进入安卓系统界面。

---

## 二、当前待解决的问题

### 1. Windows 11 启动蓝屏：`winload.efi` 错误 `0xc0000017`
- **现象**：从 PocketBoot 选择 Windows 11 后进入蓝色 Recovery 界面，提示 `File: \Windows\system32\winload.efi`，`Error code: 0xc0000017`。
- **已尝试但未解决**：
  - 核查 `\EFI\Microsoft\Boot\BCD` 未发现 `badmemorylist`（`1700000a`）项；
  - PocketBoot 已改为非独占 `GetProtocol` 打开 GOP，并在启动前释放 17.7 MB 字体缓存、画布内存并断开/卸载 `UsbXbox360Dxe.efi`，问题依旧。
- **下一步排查方向**：
  1. 开机按 `F7` 直接从主板启动菜单选 `Windows Boot Manager`，确认是否脱离 PocketBoot 后仍报 `0xc0000017`；
  2. 蓝屏界面按 `F1` 进入 WinRE 命令行（或进 WinPE），在真机上原生重建 BCD（`bcdboot C:\Windows /s S: /f UEFI`）并检查 `bcdedit /enum all`；
  3. 检查真机内存映射与离线 VHDX 生成的 BCD 分区定位差异。

### 2. Bazzite 卡在 SDDM 登录页，无法进入系统
- **现象**：进入 Bazzite 图形登录页（`Session: Steam Big Picture Plus`），提示 `Select your user and enter password`，界面中无可选用户。
- **已尝试但未解决**：
  - 通过救援系统 chroot 创建了用户 `bazzite`（UID `1000`，密码 `bazzite`，加入 `wheel` 组），并将 `/etc/sddm.conf.d/zz-bazzite-autologin.conf` 改为 `User=bazzite`，重启后现象依旧。
- **下一步排查方向**：
  1. 在救援系统挂载 Bazzite 查看 `/var/log` 与 `journalctl`（特别是 `sddm` 日志），确认 SDDM 忽略用户的原因（常见原因：OSTree 下 `SELinux` 上下文未 `restorecon` 导致 `/etc/sddm.conf.d/` 或 `/var/home/bazzite` 被拦截，或 `accountsservice` / `MIN_UID` / `bazzite` 首次启动向导配置缺失）；
  2. 尝试对 `/etc/passwd`、`/etc/shadow`、`/etc/sddm.conf.d` 和 `/var/home/bazzite` 修复 SELinux 标签（或首次启动临时内核参数 `enforcing=0` 验证）。

### 3. PocketBoot 菜单中手柄 `A` 键无法确认
- **现象**：在 PocketBoot 界面手柄可以上下切换条目，但按 `A` 键无法触发确认；实体键盘按 `Enter` 可以正常启动。
- **已尝试但未解决**：
  - 真机日志 `/EFI/Xbox360/driver_20261204.log` 确认驱动已匹配 `VID:0x045E PID:0x028E` 并加载 `config.ini`；
  - `input.rs` 已改为轮询全部 `SimpleTextInput` 与 `SimplePointer` 句柄，问题依旧。
- **下一步排查方向**：
  1. 开启 `config.ini` 中 `log = true` 并在 `input.rs` 记录手柄按下 `A` 键时实际收到的 `(ScanCode, Char16)` 原始键值；
  2. 排查 `UsbXbox360Dxe` 的 `ButtonA=KeyEnter` 是否在 `config.ini` 解析或 HID→UEFI 转换中存在差异（可尝试改用十六进制 `0x28` 或 `KeySpace` 测试）。

### 4. Android（Bliss OS 16.9.7）内手柄无响应
- **现象**：能正常进入 Bliss OS 桌面，但内置手柄（`045e:028e`）在安卓内无反应。
- **下一步排查方向**：
  1. 确认 GPD 机身侧面拨动开关处于手柄模式（XInput）而非鼠标模式；
  2. 在 Bliss OS 终端检查 `lsmod | grep xpad`、`getevent -pl` 及 `/system/usr/keylayout/Vendor_045e_Product_028e.kl` 是否加载。
