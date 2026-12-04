#!/usr/bin/env bash
# PocketBoot 方案 B —— 阶段 2B：收尾脚本
# 功能：隐藏 Bazzite 第二层 GRUB 菜单、确认 ESP 文件完整、注册 PocketBoot 为 UEFI 第一启动项、安装 reboot-to 工具。
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "请使用 sudo 运行本脚本：sudo bash $0"
  exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEPLOY_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

echo "============================================================================"
echo "  PocketBoot 阶段 2B：注册开机第一启动项 & 隐藏 Bazzite 二级菜单"
echo "============================================================================"
echo
lsblk -o NAME,SIZE,FSTYPE,LABEL,MOUNTPOINT
echo
read -rp "请输入内置 SSD 设备路径（例如 /dev/nvme0n1）: " DISK
if [[ ! -b "${DISK}" ]]; then
  echo "[错误] 设备不存在：${DISK}"
  exit 1
fi

if [[ "${DISK}" =~ [0-9]$ ]]; then
  ESP_PART="${DISK}p1"
else
  ESP_PART="${DISK}1"
fi

# 1. 挂载或复用 /boot/efi，补全 PocketBoot 文件（防止 Bazzite 安装时缺失）
MNT_ESP="/boot/efi"
DID_MOUNT=0
if ! mountpoint -q "${MNT_ESP}"; then
  MNT_ESP="/tmp/pb_mnt_esp_fin"
  mkdir -p "${MNT_ESP}"
  mount "${ESP_PART}" "${MNT_ESP}"
  DID_MOUNT=1
fi
cleanup() {
  if [[ "${DID_MOUNT}" -eq 1 ]]; then
    umount "${MNT_ESP}" 2>/dev/null || true
  fi
}
trap cleanup EXIT

if [[ -d "${DEPLOY_ROOT}/payload/esp/EFI/pocketboot" ]]; then
  mkdir -p "${MNT_ESP}/EFI/pocketboot"
  cp -rfv "${DEPLOY_ROOT}/payload/esp/EFI/pocketboot/"* "${MNT_ESP}/EFI/pocketboot/"
fi
if [[ -d "${DEPLOY_ROOT}/payload/esp/EFI/Xbox360" ]]; then
  mkdir -p "${MNT_ESP}/EFI/Xbox360"
  cp -rfv "${DEPLOY_ROOT}/payload/esp/EFI/Xbox360/"* "${MNT_ESP}/EFI/Xbox360/"
fi
if [[ -d "${DEPLOY_ROOT}/payload/android/esp/android" && ! -f "${MNT_ESP}/android/kernel" ]]; then
  mkdir -p "${MNT_ESP}/android"
  cp -rfv "${DEPLOY_ROOT}/payload/android/esp/android/"* "${MNT_ESP}/android/"
fi

if [[ ! -f "${MNT_ESP}/EFI/pocketboot/pocketboot.efi" ]]; then
  echo "[错误] ${MNT_ESP}/EFI/pocketboot/pocketboot.efi 不存在！"
  exit 1
fi

# 2. 隐藏 Bazzite 的 GRUB 菜单（避免进 PocketBoot 选完 SteamOS 后又弹一次 GRUB）
echo "[1/3] 配置 Bazzite 自动隐藏二级 GRUB 菜单..."
if command -v grub2-editenv >/dev/null 2>&1; then
  grub2-editenv - set menu_auto_hide=1 || true
fi

# 3. 清理旧的同名 PocketBoot 启动项，重新注册并置顶
echo "[2/3] 使用 efibootmgr 将 PocketBoot 注册为 UEFI 第一启动项..."
while read -r boot_num; do
  [[ -n "${boot_num}" ]] && efibootmgr -b "${boot_num}" -B >/dev/null || true
done < <(efibootmgr | awk '/PocketBoot/ { sub(/^Boot/, "", $1); sub(/\*$/, "", $1); print $1 }')

efibootmgr -c -d "${DISK}" -p 1 -L "PocketBoot" -l '\EFI\pocketboot\pocketboot.efi'

# 4. 安装 Linux 端“一键重启到 Windows / Android”命令（写 PocketBootOneShot UEFI 变量）
echo "[3/3] 安装 /usr/local/bin/pocketboot-reboot-to 命令..."
install -d /usr/local/bin
cat <<'EOF' > /usr/local/bin/pocketboot-reboot-to
#!/usr/bin/env bash
set -euo pipefail
TARGET="${1:-}"
if [[ -z "${TARGET}" ]]; then
  echo "用法: sudo pocketboot-reboot-to <windows|steamos|android|firmware>"
  exit 1
fi
VAR_PATH="/sys/firmware/efi/efivars/PocketBootOneShot-8c1e0a6d-3b5f-4d2e-9a47-5f0b6c2d9e11"
if [[ -f "${VAR_PATH}" ]]; then
  chattr -i "${VAR_PATH}" 2>/dev/null || true
fi
# 前 4 字节为 UEFI 属性：NV|BS|RT = 0x00000007 (小端)
printf '\x07\x00\x00\x00%s' "${TARGET}" > "${VAR_PATH}"
echo "已写入 PocketBootOneShot=${TARGET}，正在重启..."
systemctl reboot
EOF
chmod +x /usr/local/bin/pocketboot-reboot-to

echo
echo "当前 UEFI 启动顺序："
efibootmgr
echo
echo "全部完成！下次开机将直接进入 PocketBoot 掌机菜单。"
echo "在 Bazzite 里也可随时用 'sudo pocketboot-reboot-to windows' 或 'android' 一键切换系统。"
