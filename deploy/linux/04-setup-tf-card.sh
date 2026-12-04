#!/usr/bin/env bash
# PocketBoot 配套工具 —— TF 卡扩容初始化与 Bazzite 自动挂载配置
# 支持两种模式：
#   模式 A（推荐）：exFAT (SHARE_TF, 三系统互通) + ext4 (STEAM_TF, Bazzite Proton 专用游戏库)
#   模式 B：整卡 exFAT (SHARE_TF, Windows/Android/Bazzite 全互通)
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "请使用 sudo 运行本脚本：sudo bash $0"
  exit 1
fi

echo "============================================================================"
echo "  GPD 掌机 TF 卡三系统扩容配置向导"
echo "============================================================================"
echo
lsblk -o NAME,SIZE,TYPE,RM,FSTYPE,LABEL,MODEL
echo
read -rp "请输入 TF 卡设备路径（通常是 /dev/mmcblk0 或 /dev/sda，切勿选成内置 SSD！）: " CARD
if [[ ! -b "${CARD}" ]]; then
  echo "[错误] 设备不存在：${CARD}"
  exit 1
fi

if [[ "${CARD}" =~ [0-9]$ ]]; then
  PREFIX="${CARD}p"
else
  PREFIX="${CARD}"
fi

echo
echo "请选择 TF 卡分区模式："
echo "  1) 模式 A（推荐）：双分区 —— exFAT (SHARE_TF，三系统共享) + ext4 (STEAM_TF，SteamOS/Proton 游戏库)"
echo "  2) 模式 B：单分区 —— 整卡 exFAT (SHARE_TF，Windows/Android/Linux 通用)"
read -rp "请输入 1 或 2 [默认 1]: " MODE
MODE="${MODE:-1}"

SHARE_PCT="50"
if [[ "${MODE}" == "1" ]]; then
  read -rp "SHARE_TF (exFAT) 占比百分比（10~90，默认 50，其余给 STEAM_TF）: " IN_PCT
  SHARE_PCT="${IN_PCT:-50}"
fi

echo
echo "[警告] 即将清空并重新格式化 ${CARD}！"
read -rp "确认清空 ${CARD} 请输入大写 YES: " CONFIRM
[[ "${CONFIRM}" == "YES" ]] || { echo "已取消。"; exit 1; }

# 卸载已有挂载
for p in "${PREFIX}"*; do
  [[ -b "${p}" ]] && umount "${p}" 2>/dev/null || true
done

wipefs -a "${CARD}"
parted -s "${CARD}" mklabel gpt

TARGET_USER="${SUDO_USER:-bazzite}"
TARGET_UID="$(id -u "${TARGET_USER}" 2>/dev/null || echo 1000)"
TARGET_GID="$(id -g "${TARGET_USER}" 2>/dev/null || echo 1000)"

# 清理旧的同标签 fstab 项
sed -i '/# PocketBoot-TF/d' /etc/fstab

if [[ "${MODE}" == "1" ]]; then
  parted -s -a optimal "${CARD}" mkpart SHARE_TF fat32 1MiB "${SHARE_PCT}%"
  parted -s -a optimal "${CARD}" mkpart STEAM_TF ext4 "${SHARE_PCT}%" 100%
  partprobe "${CARD}" || true
  sleep 2

  mkfs.exfat -L SHARE_TF "${PREFIX}1"
  mkfs.ext4 -F -L STEAM_TF "${PREFIX}2"

  mkdir -p /var/mnt/share_tf /var/mnt/steam_tf
  mount "${PREFIX}2" /var/mnt/steam_tf
  mkdir -p /var/mnt/steam_tf/SteamLibrary
  chown -R "${TARGET_UID}:${TARGET_GID}" /var/mnt/steam_tf
  umount /var/mnt/steam_tf

  UUID1="$(blkid -s UUID -o value "${PREFIX}1")"
  UUID2="$(blkid -s UUID -o value "${PREFIX}2")"

  echo "UUID=${UUID1} /var/mnt/share_tf exfat defaults,nofail,x-systemd.automount,uid=${TARGET_UID},gid=${TARGET_GID},umask=0002 0 0 # PocketBoot-TF" >> /etc/fstab
  echo "UUID=${UUID2} /var/mnt/steam_tf ext4 defaults,noatime,nofail,x-systemd.automount 0 0 # PocketBoot-TF" >> /etc/fstab

  systemctl daemon-reload
  mount -a || true

  echo
  echo "完成！（模式 A：双分区）"
  echo "  - /var/mnt/share_tf (exFAT): Windows / Android / Bazzite 共享文件、模拟器 ROM、Windows 游戏"
  echo "  - /var/mnt/steam_tf (ext4) : 在 Steam 设置 -> 存储空间 中添加 /var/mnt/steam_tf/SteamLibrary 即可（Proton 100% 兼容）"
  echo "  提示：回到 Windows 后运行一次 C:\\PocketBootTools\\hide-linux-partitions.ps1，可防止 Windows 提示格式化 STEAM_TF。"
else
  parted -s -a optimal "${CARD}" mkpart SHARE_TF fat32 1MiB 100%
  partprobe "${CARD}" || true
  sleep 2

  mkfs.exfat -L SHARE_TF "${PREFIX}1"
  mkdir -p /var/mnt/share_tf
  UUID1="$(blkid -s UUID -o value "${PREFIX}1")"
  echo "UUID=${UUID1} /var/mnt/share_tf exfat defaults,nofail,x-systemd.automount,uid=${TARGET_UID},gid=${TARGET_GID},umask=0002 0 0 # PocketBoot-TF" >> /etc/fstab

  systemctl daemon-reload
  mount -a || true

  echo
  echo "完成！（模式 B：整卡 exFAT）"
  echo "  - 挂载点 /var/mnt/share_tf，Windows / Android / Bazzite 均可直接插拔读写。"
fi
