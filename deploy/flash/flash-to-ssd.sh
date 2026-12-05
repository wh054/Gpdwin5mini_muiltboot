#!/usr/bin/env bash
# PocketBoot 路线 2 —— 真机单步全自动直刷脚本
# 用法（在 GPD 掌机任意 Linux Live 终端）：
#   sudo bash flash-to-ssd.sh /dev/nvme0n1 /path/to/gpd512g-3os.img.zst
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "请使用 sudo 运行：sudo bash $0 <目标SSD> <镜像路径.img.zst>"
  exit 1
fi

DISK="${1:-}"
IMG="${2:-}"

if [[ -z "${DISK}" || -z "${IMG}" ]]; then
  echo "用法：sudo bash $0 /dev/nvme0n1 /path/to/gpd512g-3os.img.zst"
  echo
  echo "当前系统磁盘列表："
  lsblk -o NAME,SIZE,TYPE,MODEL,FSTYPE,LABEL
  exit 1
fi

if [[ ! -b "${DISK}" ]]; then
  echo "[错误] 目标块设备不存在：${DISK}"
  exit 1
fi
if [[ ! -f "${IMG}" ]]; then
  echo "[错误] 镜像文件不存在：${IMG}"
  exit 1
fi

if [[ "${DISK}" =~ [0-9]$ ]]; then
  P="${DISK}p"
else
  P="${DISK}"
fi

# 检查磁盘容量 >= 460 GiB
DISK_BYTES="$(blockdev --getsize64 "${DISK}")"
MIN_BYTES=$((460 * 1024 * 1024 * 1024))
if [[ "${DISK_BYTES}" -lt "${MIN_BYTES}" ]]; then
  echo "[错误] 目标磁盘 ${DISK} 容量小于 460 GiB（当前 $((DISK_BYTES / 1024 / 1024 / 1024)) GiB），无法写入！"
  exit 1
fi

# 若同目录存在 .sha256，可选校验
if [[ -f "${IMG}.sha256" ]]; then
  read -rp "检测到校验文件 ${IMG}.sha256，是否先校验镜像完整性？[y/N]: " DO_CHK
  if [[ "${DO_CHK}" =~ ^[Yy]$ ]]; then
    (cd "$(dirname "${IMG}")" && sha256sum -c "$(basename "${IMG}.sha256")")
  fi
fi

echo "============================================================================"
echo "  PocketBoot 真机单步全自动直刷（Windows 11 + SteamOS/Bazzite + Android）"
echo "  目标 SSD：${DISK} ($((DISK_BYTES / 1024 / 1024 / 1024)) GiB)"
echo "  母盘镜像：${IMG}"
echo "============================================================================"
echo
lsblk -o NAME,SIZE,FSTYPE,LABEL,MODEL "${DISK}"
echo
echo "[严重警告] 此操作将完全覆盖 ${DISK} 上的全部现有数据！"
read -rp "确认刷入请输入大写 YES: " CONFIRM
[[ "${CONFIRM}" == "YES" ]] || { echo "已取消。"; exit 1; }

# 卸载目标盘所有已挂载分区
for part in "${P}"*; do
  [[ -b "${part}" ]] && umount "${part}" 2>/dev/null || true
done

echo "[1/4] 正在清理旧盘块并流式全量写入 ${DISK}（避免 conv=sparse 残留旧盘脏数据触发 Windows 0xc0000221）..."
if command -v blkdiscard >/dev/null 2>&1; then
  blkdiscard -f "${DISK}" 2>/dev/null || true
fi
if zstdcat "${IMG}" | dd of="${DISK}" bs=16M iflag=fullblock status=progress oflag=direct; then
  :
else
  echo "  direct I/O 不支持，回退标准流式写入..."
  zstdcat "${IMG}" | dd of="${DISK}" bs=16M iflag=fullblock status=progress
fi
sync

echo "[2/4] 修复 GPT 尾表并把末尾 Bazzite 分区 (p7) 扩容到 100% 占满实机 SSD..."
if command -v sgdisk >/dev/null 2>&1; then
  sgdisk -e "${DISK}"
else
  sfdisk -d "${DISK}" | sed '/^last-lba:/d' | sfdisk --force --no-reread "${DISK}"
fi
partprobe "${DISK}" 2>/dev/null || udevadm settle || true
sleep 2
echo ", +" | sfdisk -N 7 --force --no-reread "${DISK}"
partprobe "${DISK}" 2>/dev/null || udevadm settle || true
sleep 2

echo "[3/4] 扩展 Bazzite btrfs 文件系统..."
MNT_B="/tmp/pb_resize_btrfs"
mkdir -p "${MNT_B}"
mount "${P}7" "${MNT_B}"
btrfs filesystem resize max "${MNT_B}"
sync
umount "${MNT_B}"

echo "[4/4] 使用 efibootmgr 注册 PocketBoot 为 UEFI 开机第一启动项..."
while read -r boot_num; do
  [[ -n "${boot_num}" ]] && efibootmgr -b "${boot_num}" -B >/dev/null || true
done < <(efibootmgr | awk '/PocketBoot/ { sub(/^Boot/, "", $1); sub(/\*$/, "", $1); print $1 }')

efibootmgr -c -d "${DISK}" -p 1 -L "PocketBoot" -l '\EFI\pocketboot\pocketboot.efi'

echo
echo "============================================================================"
echo "  全部完成！拔掉 U 盘重启即可直接进入 PocketBoot 掌机三系统菜单："
echo "    - Windows 11 (128 GiB，进桌面后运行 C:\\PocketBootTools\\install-bootorder-guard.ps1)"
echo "    - SteamOS / Bazzite（已自动扩容至占满剩余全部 SSD）"
echo "    - Android / Bliss OS 16.9.7 (48 GiB)"
echo "  如需配置 TF 卡扩容，进 Bazzite 后运行 04-setup-tf-card.sh 即可。"
echo "============================================================================"
