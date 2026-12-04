#!/usr/bin/env bash
# PocketBoot 方案 B —— 阶段 2A：在剩余空间划出 48GB Android 分区并写入 Bliss OS 16.9.7
# 运行环境：Bazzite Live USB（或任意 Linux Live 终端），在安装 Bazzite 之前执行。
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "请使用 sudo 运行本脚本：sudo bash $0"
  exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEPLOY_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
AND_PART_SRC="${DEPLOY_ROOT}/payload/android/partition/blissos"
AND_ESP_SRC="${DEPLOY_ROOT}/payload/android/esp/android"
ESP_PB_SRC="${DEPLOY_ROOT}/payload/esp/EFI/pocketboot"
ESP_XBOX_SRC="${DEPLOY_ROOT}/payload/esp/EFI/Xbox360"

if [[ ! -f "${AND_PART_SRC}/system.efs" ]]; then
  echo "[错误] 未找到 ${AND_PART_SRC}/system.efs，请先确认部署包完整。"
  exit 1
fi

echo "============================================================================"
echo "  PocketBoot 阶段 2A：创建 48GB Android (Bliss OS) 分区并写入系统文件"
echo "  执行完成后，剩余 ~298 GiB 仍保持未分配，供紧接着安装的 Bazzite 使用。"
echo "============================================================================"
echo
lsblk -o NAME,SIZE,TYPE,FSTYPE,LABEL,MODEL
echo
read -rp "请输入内置 SSD 设备路径（例如 /dev/nvme0n1）: " DISK
if [[ ! -b "${DISK}" ]]; then
  echo "[错误] 设备不存在：${DISK}"
  exit 1
fi

# 自动判断分区前缀（nvme0n1 -> nvme0n1p，sda -> sda）
if [[ "${DISK}" =~ [0-9]$ ]]; then
  PART_PREFIX="${DISK}p"
else
  PART_PREFIX="${DISK}"
fi

ESP_PART="${PART_PREFIX}1"
if [[ ! -b "${ESP_PART}" ]]; then
  echo "[错误] 未检测到分区 1 (${ESP_PART})，请确认阶段 1（Windows）已完成。"
  exit 1
fi

echo
echo "当前 ${DISK} 分区表："
lsblk -o NAME,SIZE,FSTYPE,LABEL,PARTLABEL "${DISK}"
echo
read -rp "Android 分区大小（默认 48G，直接回车确认）: " AND_SIZE
AND_SIZE="${AND_SIZE:-48G}"

if [[ -b "${PART_PREFIX}5" ]]; then
  echo "[提示] 检测到分区 5 (${PART_PREFIX}5) 已存在。"
  read -rp "是否直接格式化并覆盖 ${PART_PREFIX}5 为 ANDROID (ext4)？输入 YES 继续: " OVERWRITE
  [[ "${OVERWRITE}" == "YES" ]] || { echo "已取消。"; exit 1; }
  AND_PART="${PART_PREFIX}5"
else
  echo "即将使用 sfdisk 在 ${DISK} 未分配空间头部创建分区 5（大小 ${AND_SIZE}，Linux 文件系统）。"
  read -rp "确认创建并格式化为 ext4 (卷标 ANDROID)？输入 YES 继续: " CONFIRM
  [[ "${CONFIRM}" == "YES" ]] || { echo "已取消。"; exit 1; }
  printf 'size=%s, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, name="ANDROID"\n' "${AND_SIZE}" | sfdisk --append "${DISK}"
  partprobe "${DISK}" 2>/dev/null || udevadm settle || true
  sleep 2
  AND_PART="${PART_PREFIX}5"
fi

echo "[1/3] 格式化 ${AND_PART} 为 ext4 (ANDROID)..."
mkfs.ext4 -F -L ANDROID "${AND_PART}"

MNT_AND="/tmp/pb_mnt_android"
MNT_ESP="/tmp/pb_mnt_esp"
mkdir -p "${MNT_AND}" "${MNT_ESP}"
cleanup() {
  sync || true
  umount "${MNT_AND}" 2>/dev/null || true
  umount "${MNT_ESP}" 2>/dev/null || true
}
trap cleanup EXIT

echo "[2/3] 写入 Bliss OS system.efs 与 data 目录到 ${AND_PART}..."
mount "${AND_PART}" "${MNT_AND}"
mkdir -p "${MNT_AND}/blissos/data"
cp -v "${AND_PART_SRC}"/* "${MNT_AND}/blissos/"

echo "[3/3] 同步 Android 内核与 PocketBoot 到 ESP (${ESP_PART})..."
mount "${ESP_PART}" "${MNT_ESP}"
mkdir -p "${MNT_ESP}/android" "${MNT_ESP}/EFI/pocketboot" "${MNT_ESP}/EFI/Xbox360"
cp -rfv "${AND_ESP_SRC}"/* "${MNT_ESP}/android/"
if [[ -d "${ESP_PB_SRC}" ]]; then
  cp -rfv "${ESP_PB_SRC}"/* "${MNT_ESP}/EFI/pocketboot/"
fi
if [[ -d "${ESP_XBOX_SRC}" ]]; then
  cp -rfv "${ESP_XBOX_SRC}"/* "${MNT_ESP}/EFI/Xbox360/"
fi

echo
echo "============================================================================"
echo "  阶段 2A 完成！Bliss OS 已就绪。"
echo "  接下来请直接点击桌面的 Bazzite 安装程序，分区时选择「自定义 / Blivet-GUI」："
echo "    1. 选中已有 ${ESP_PART} (1GB FAT32) -> 挂载点 /boot/efi（千万不要勾选格式化！）"
echo "    2. 在剩余 ~298 GiB 未分配空间新建 2 GB ext4 -> 挂载点 /boot"
echo "    3. 剩余全部空间建 btrfs，并在其下建子卷：/、/var、/var/home"
echo "  Bazzite 装完并重启进入桌面后，再运行 03-finalize-pocketboot.sh 即可全部收尾。"
echo "============================================================================"
