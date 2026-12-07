#!/usr/bin/env bash
# PocketBoot 4 系统（Windows 11 + Bazzite SteamOS + Android Bliss OS + 常驻 Rescue SSH）
# 精简分分区单步直刷脚本（不含 TF 卡数据，兼容 >= 360 GiB / 512GB / 1TB / 2TB / 4TB SSD）
#
# 用法（在 GPD 掌机 SystemRescue 或任意 Linux Live 终端）：
#   sudo bash flash-4os-to-ssd.sh /dev/nvme0n1
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "请使用 sudo / root 运行：sudo bash $0 /dev/nvme0n1"
  exit 1
fi

DISK="${1:-}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [[ -z "${DISK}" ]]; then
  echo "用法：sudo bash $0 /dev/nvme0n1"
  echo
  echo "当前磁盘列表："
  lsblk -o NAME,SIZE,TYPE,MODEL,FSTYPE,LABEL
  exit 1
fi

if [[ ! -b "${DISK}" ]]; then
  echo "[错误] 目标块设备不存在：${DISK}"
  exit 1
fi

for cmd in sfdisk partclone.restore zstdcat mkfs.exfat efibootmgr; do
  if ! command -v "${cmd}" >/dev/null 2>&1; then
    echo "[错误] 缺少必需工具：${cmd}（建议使用 SystemRescue 13+ Live 启动盘）"
    exit 1
  fi
done

if [[ "${DISK}" =~ [0-9]$ ]]; then
  P="${DISK}p"
else
  P="${DISK}"
fi

# 检查所需刷机包文件
REQUIRED_FILES=(
  "gpt-p1-p7.sfdisk"
  "p1-esp.vfat.pcl.zst"
  "p2-msr.raw.zst"
  "p3-windows.ntfs.pcl.zst"
  "p4-winre.ntfs.pcl.zst"
  "p5-android.ext4.pcl.zst"
  "p6-bazzite-boot.ext4.pcl.zst"
  "p7-bazzite.btrfs.pcl.zst"
)
for f in "${REQUIRED_FILES[@]}"; do
  if [[ ! -f "${SCRIPT_DIR}/${f}" ]]; then
    echo "[错误] 缺少刷机包文件：${SCRIPT_DIR}/${f}"
    exit 1
  fi
done

# 检查磁盘容量 >= 350 GiB（p1~p7 共占 330 GiB，留出空间给 p8 SHARE）
DISK_BYTES="$(blockdev --getsize64 "${DISK}")"
DISK_GIB=$((DISK_BYTES / 1024 / 1024 / 1024))
if [[ "${DISK_GIB}" -lt 350 ]]; then
  echo "[错误] 目标磁盘 ${DISK} 容量仅 ${DISK_GIB} GiB，至少需要 350 GiB（推荐 512GB / 1TB / 2TB）！"
  exit 1
fi

if [[ -f "${SCRIPT_DIR}/SHA256SUMS" ]]; then
  read -rp "检测到 SHA256SUMS，是否先校验刷机包完整性？[y/N]: " DO_CHK
  if [[ "${DO_CHK}" =~ ^[Yy]$ ]]; then
    (cd "${SCRIPT_DIR}" && sha256sum -c SHA256SUMS)
  fi
fi

echo "============================================================================"
echo "  PocketBoot 四系统真机单步刷机（Windows 11 + Bazzite + Android + Rescue）"
echo "  目标 SSD：${DISK} (${DISK_GIB} GiB)"
echo "  刷机包目录：${SCRIPT_DIR}"
echo "  说明：p1~p7 固定 330 GiB，剩余全部空间自动创建为 p8 SHARE (exFAT)"
echo "============================================================================"
echo
lsblk -o NAME,SIZE,FSTYPE,LABEL,MODEL "${DISK}"
echo
echo "[严重警告] 此操作将完全清空并覆盖 ${DISK} 上的全部数据！"
read -rp "确认刷入请输入大写 YES: " CONFIRM
[[ "${CONFIRM}" == "YES" ]] || { echo "已取消。"; exit 1; }

# 卸载目标盘所有已挂载分区
for part in "${P}"*; do
  [[ -b "${part}" ]] && umount -f "${part}" 2>/dev/null || true
done

echo "[1/5] 正在清理旧盘块并写入 GPT 分区表（p1~p7）..."
if command -v blkdiscard >/dev/null 2>&1; then
  blkdiscard -f "${DISK}" 2>/dev/null || true
fi
wipefs -a "${DISK}" >/dev/null 2>&1 || true

# 写入 p1~p7 分区表（移除固定 last-lba 以适配任意容量 SSD）
sed '/^last-lba:/d' "${SCRIPT_DIR}/gpt-p1-p7.sfdisk" | sfdisk --force "${DISK}"
partprobe "${DISK}" 2>/dev/null || udevadm settle || true
sleep 2

echo "[2/5] 正在流式恢复 7 个系统分区（仅写入有效数据块）..."
echo "  -> [p1] ESP (PocketBoot + 引导文件)..."
zstdcat "${SCRIPT_DIR}/p1-esp.vfat.pcl.zst" | partclone.restore --overwrite "${P}1" --quiet
echo "  -> [p2] Microsoft Reserved (MSR)..."
zstdcat "${SCRIPT_DIR}/p2-msr.raw.zst" | dd of="${P}2" bs=4M iflag=fullblock status=none
echo "  -> [p3] Windows 11 (128 GiB)..."
zstdcat "${SCRIPT_DIR}/p3-windows.ntfs.pcl.zst" | partclone.restore --overwrite "${P}3"
echo "  -> [p4] WinRE (1 GiB)..."
zstdcat "${SCRIPT_DIR}/p4-winre.ntfs.pcl.zst" | partclone.restore --overwrite "${P}4" --quiet
echo "  -> [p5] Android Bliss OS + 常驻救援 SystemRescue (48 GiB)..."
zstdcat "${SCRIPT_DIR}/p5-android.ext4.pcl.zst" | partclone.restore --overwrite "${P}5"
echo "  -> [p6] Bazzite /boot (2 GiB)..."
zstdcat "${SCRIPT_DIR}/p6-bazzite-boot.ext4.pcl.zst" | partclone.restore --overwrite "${P}6" --quiet
echo "  -> [p7] Bazzite SteamOS (150 GiB)..."
zstdcat "${SCRIPT_DIR}/p7-bazzite.btrfs.pcl.zst" | partclone.restore --overwrite "${P}7"
sync

echo "[3/5] 正在用 SSD 剩余全部空间创建 p8 SHARE (exFAT) 共享分区..."
# 在末尾追加 p8，类型 Microsoft basic data，名称 SHARE
echo 'start=692094976, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, name="SHARE"' | sfdisk --append --force "${DISK}"
partprobe "${DISK}" 2>/dev/null || udevadm settle || true
sleep 2
mkfs.exfat -L SHARE "${P}8"
sync

echo "[4/5] 正在修复 GPT 尾表..."
if command -v sgdisk >/dev/null 2>&1; then
  sgdisk -e "${DISK}" >/dev/null 2>&1 || true
fi

echo "[5/5] 正在注册 PocketBoot 为 UEFI 第一启动项..."
while read -r boot_num; do
  [[ -n "${boot_num}" ]] && efibootmgr -b "${boot_num}" -B >/dev/null || true
done < <(efibootmgr | awk '/PocketBoot/ { sub(/^Boot/, "", $1); sub(/\*$/, "", $1); print $1 }')
efibootmgr -c -d "${DISK}" -p 1 -L "PocketBoot" -l '\EFI\pocketboot\pocketboot.efi'

echo
echo "============================================================================"
echo "  四系统刷机全部完成！拔掉 U 盘重启即可进入 PocketBoot 60fps 菜单："
echo "    - Windows 11 (128 GiB，原生蓝色四格启动动画)"
echo "    - SteamOS / Bazzite (150 GiB，静默图形启动)"
echo "    - Android / Bliss OS 16.9.7 (48 GiB)"
echo "    - 常驻救援系统 Rescue SSH (SystemRescue 13.03)"
echo "    - p8 SHARE (exFAT，已自动占满 SSD 全部剩余空间)"
echo "============================================================================"
