#!/usr/bin/env bash
# 路线 2 —— 虚拟机内全自动脚本：在 460 GiB 母盘的剩余空间里写入 Android (Bliss OS) + SteamOS (Bazzite)
# 用法（在 QEMU 内的 Bazzite Live 终端执行）：
#   sudo bash /run/media/*/*/install-in-vm.sh
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "请使用 sudo 运行：sudo bash $0"
  exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ESP_PB="${SCRIPT_DIR}/esp/EFI/pocketboot"
ESP_XBOX="${SCRIPT_DIR}/esp/EFI/Xbox360"

# 1. 自动寻找 Bliss OS ISO（第二张光驱 /dev/sr*）或已解压目录中的 system.efs / kernel / initrd.img
BLISS_MNT="/tmp/pb_bliss_iso"
BLISS_DIR=""
mkdir -p "${BLISS_MNT}"

cleanup() {
  sync || true
  umount -R "${MNT_BAZ:-/tmp/pb_bazzite}" 2>/dev/null || true
  umount "${MNT_AND:-/tmp/pb_and}" 2>/dev/null || true
  umount "${BLISS_MNT}" 2>/dev/null || true
}
trap cleanup EXIT

if [[ -f "${SCRIPT_DIR}/android/partition/blissos/system.efs" ]]; then
  BLISS_DIR="${SCRIPT_DIR}/android"
else
  for sr in /dev/sr0 /dev/sr1 /dev/sr2; do
    [[ -b "${sr}" ]] || continue
    if mount -o ro "${sr}" "${BLISS_MNT}" 2>/dev/null; then
      if [[ -f "${BLISS_MNT}/system.efs" && -f "${BLISS_MNT}/kernel" ]]; then
        BLISS_DIR="${BLISS_MNT}"
        echo "[信息] 已从光驱 ${sr} 挂载 Bliss OS 16.9.7 ISO"
        break
      fi
      umount "${BLISS_MNT}" 2>/dev/null || true
    fi
  done
fi

if [[ -z "${BLISS_DIR}" ]]; then
  echo "[错误] 未找到 Bliss OS 的 system.efs，请确认 QEMU 已挂载 Bliss OS ISO。"
  exit 1
fi

# 2. 自动查找含 4 个分区（ESP/MSR/Windows/WinRE）的 460 GiB 母盘
DISK=""
for cand in /dev/vda /dev/sda /dev/nvme0n1; do
  if [[ -b "${cand}" ]]; then
    pcount="$(lsblk -nr -o TYPE "${cand}" | grep -c '^part$' || true)"
    if [[ "${pcount}" -ge 4 ]]; then
      DISK="${cand}"
      break
    fi
  fi
done

if [[ -z "${DISK}" ]]; then
  echo "[错误] 未自动检测到包含 Windows 4 个分区的母盘，当前磁盘列表："
  lsblk -o NAME,SIZE,FSTYPE,LABEL
  exit 1
fi

if [[ "${DISK}" =~ [0-9]$ ]]; then
  P="${DISK}p"
else
  P="${DISK}"
fi

echo "============================================================================"
echo "  PocketBoot 母盘制作 —— 阶段 2：全自动写入 Android + Bazzite (SteamOS)"
echo "  目标虚拟盘：${DISK}（已有 p1..p4 = ESP/MSR/Windows/WinRE）"
echo "============================================================================"

# 3. 创建 p5 (48G ANDROID) + p6 (2G BAZZITE_BOOT) + p7 (剩余全部 BAZZITE)（使用内置 sfdisk，不依赖 sgdisk）
echo "[1/6] 创建分区 p5 (48G ext4 ANDROID)、p6 (2G ext4 /boot)、p7 (剩余 btrfs /)..."
for n in 7 6 5; do
  sfdisk --delete "${DISK}" "${n}" 2>/dev/null || true
done
sfdisk --append "${DISK}" <<'EOF'
size=48G, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, name="ANDROID"
size=2G,  type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, name="BAZZITE_BOOT"
type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, name="BAZZITE"
EOF
partprobe "${DISK}" 2>/dev/null || udevadm settle || true
sleep 2

echo "[2/6] 格式化 p5 / p6 / p7..."
mkfs.ext4 -F -L ANDROID "${P}5"
mkfs.ext4 -F -L BAZZITE_BOOT "${P}6"
mkfs.btrfs -f -L BAZZITE "${P}7"

MNT_AND="/tmp/pb_and"
MNT_BAZ="/tmp/pb_bazzite"
mkdir -p "${MNT_AND}" "${MNT_BAZ}"

# 4. 写入 Bliss OS 到 p5
echo "[3/6] 写入 Bliss OS 16.9.7 到 ${P}5 (/blissos/)..."
mount "${P}5" "${MNT_AND}"
mkdir -p "${MNT_AND}/blissos/data"
if [[ -f "${BLISS_DIR}/system.efs" ]]; then
  cp -v "${BLISS_DIR}/system.efs" "${MNT_AND}/blissos/"
else
  cp -v "${BLISS_DIR}/partition/blissos/system.efs" "${MNT_AND}/blissos/"
fi
fstrim -v "${MNT_AND}" 2>/dev/null || true
umount "${MNT_AND}"

# 5. 建立 Bazzite Btrfs 子卷并挂载目标根文件系统
echo "[4/6] 创建 Bazzite btrfs 子卷 (root / var / home) 并挂载..."
mount "${P}7" "${MNT_BAZ}"
btrfs subvolume create "${MNT_BAZ}/root"
btrfs subvolume create "${MNT_BAZ}/var"
btrfs subvolume create "${MNT_BAZ}/home"
umount "${MNT_BAZ}"

mount -o subvol=root,compress=zstd:1 "${P}7" "${MNT_BAZ}"
mkdir -p "${MNT_BAZ}/var" "${MNT_BAZ}/boot"
mount -o subvol=var,compress=zstd:1 "${P}7" "${MNT_BAZ}/var"
mkdir -p "${MNT_BAZ}/var/home"
mount -o subvol=home,compress=zstd:1 "${P}7" "${MNT_BAZ}/var/home"
mount "${P}6" "${MNT_BAZ}/boot"
mkdir -p "${MNT_BAZ}/boot/efi"
mount "${P}1" "${MNT_BAZ}/boot/efi"

# 同步 PocketBoot、手柄驱动与 Android 内核到 ESP（FAT32 不支持保留属主，用 cp -r）
mkdir -p "${MNT_BAZ}/boot/efi/android" "${MNT_BAZ}/boot/efi/EFI/pocketboot" "${MNT_BAZ}/boot/efi/EFI/Xbox360"
if [[ -f "${BLISS_DIR}/kernel" ]]; then
  cp -fv "${BLISS_DIR}/kernel" "${BLISS_DIR}/initrd.img" "${MNT_BAZ}/boot/efi/android/"
else
  cp -rfv "${BLISS_DIR}/esp/android/"* "${MNT_BAZ}/boot/efi/android/"
fi
[[ -d "${ESP_PB}" ]] && cp -rf "${ESP_PB}/"* "${MNT_BAZ}/boot/efi/EFI/pocketboot/"
[[ -d "${ESP_XBOX}" ]] && cp -rf "${ESP_XBOX}/"* "${MNT_BAZ}/boot/efi/EFI/Xbox360/"

# 6. 无交互部署 Bazzite 到 /tmp/pb_bazzite
echo "[5/6] 通过 bootc 无交互部署 Bazzite (bazzite-deck:stable) 到目标分区..."
LOCAL_REF=""
if command -v podman >/dev/null 2>&1; then
  LOCAL_REF="$(podman images --format '{{.Repository}}:{{.Tag}}' 2>/dev/null | grep -i bazzite | head -n 1 || true)"
fi

if command -v bootc >/dev/null 2>&1; then
  if [[ -n "${LOCAL_REF}" ]]; then
    echo "  使用 Live ISO 本地镜像：${LOCAL_REF}"
    bootc install to-filesystem --skip-fetch-check --source-imgref "containers-storage:${LOCAL_REF}" "${MNT_BAZ}"
  else
    # 若宿主机 7890 代理开放局域网，自动通过 10.0.2.2:7890 加速
    if timeout 2 bash -c 'cat < /dev/null > /dev/tcp/10.0.2.2/7890' 2>/dev/null; then
      export http_proxy="http://10.0.2.2:7890"
      export https_proxy="http://10.0.2.2:7890"
      echo "  检测到宿主机代理 10.0.2.2:7890，已启用加速"
    fi
    echo "  使用官方镜像：ghcr.io/ublue-os/bazzite-deck:stable"
    bootc install to-filesystem --source-imgref "docker://ghcr.io/ublue-os/bazzite-deck:stable" "${MNT_BAZ}"
  fi
else
  echo "[错误] 当前 Live 环境未包含 bootc 命令。"
  exit 1
fi

# 7. bootc 完成后会把根和 /boot 重挂为只读，先重挂 rw 再写入 fstab、隐藏二级 GRUB、安装 pocketboot-reboot-to
echo "[6/6] 写入 fstab、隐藏二级 GRUB 菜单、安装 pocketboot-reboot-to 并执行 fstrim..."
mount -o remount,rw "${MNT_BAZ}" 2>/dev/null || true
mount -o remount,rw "${MNT_BAZ}/var" 2>/dev/null || true
mount -o remount,rw "${MNT_BAZ}/boot" 2>/dev/null || true
mount -o remount,rw "${MNT_BAZ}/boot/efi" 2>/dev/null || true
UUID_ESP="$(blkid -s UUID -o value "${P}1")"
UUID_BOOT="$(blkid -s UUID -o value "${P}6")"
UUID_ROOT="$(blkid -s UUID -o value "${P}7")"

DEPLOY_ETC="$(find "${MNT_BAZ}/ostree/deploy" -maxdepth 4 -type d -name etc 2>/dev/null | head -n 1 || true)"
if [[ -n "${DEPLOY_ETC}" ]]; then
  cat <<EOF > "${DEPLOY_ETC}/fstab"
UUID=${UUID_ROOT} /         btrfs subvol=root,compress=zstd:1 0 0
UUID=${UUID_ROOT} /var      btrfs subvol=var,compress=zstd:1  0 0
UUID=${UUID_ROOT} /var/home btrfs subvol=home,compress=zstd:1 0 0
UUID=${UUID_BOOT} /boot     ext4  defaults                    1 2
UUID=${UUID_ESP}  /boot/efi vfat  umask=0077,shortname=winnt  0 2
EOF
fi

if [[ -f "${MNT_BAZ}/boot/grub2/grubenv" ]] && command -v grub2-editenv >/dev/null 2>&1; then
  grub2-editenv "${MNT_BAZ}/boot/grub2/grubenv" set menu_auto_hide=1 || true
fi

install -d "${MNT_BAZ}/var/usrlocal/bin"
cat <<'EOF' > "${MNT_BAZ}/var/usrlocal/bin/pocketboot-reboot-to"
#!/usr/bin/env bash
set -euo pipefail
TARGET="${1:-}"
if [[ -z "${TARGET}" ]]; then
  echo "用法: sudo pocketboot-reboot-to <windows|steamos|android|firmware>"
  exit 1
fi
VAR_PATH="/sys/firmware/efi/efivars/PocketBootOneShot-8c1e0a6d-3b5f-4d2e-9a47-5f0b6c2d9e11"
[[ -f "${VAR_PATH}" ]] && chattr -i "${VAR_PATH}" 2>/dev/null || true
printf '\x07\x00\x00\x00%s' "${TARGET}" > "${VAR_PATH}"
systemctl reboot
EOF
chmod +x "${MNT_BAZ}/var/usrlocal/bin/pocketboot-reboot-to"

fstrim -v "${MNT_BAZ}" 2>/dev/null || true
fstrim -v "${MNT_BAZ}/boot" 2>/dev/null || true
fstrim -v "${MNT_BAZ}/boot/efi" 2>/dev/null || true

echo
echo "============================================================================"
echo "  阶段 2 全部完成！3 秒后自动关机，回到主机运行 master-stage3-pack.ps1 打包压缩。"
echo "============================================================================"
sync
sleep 3
poweroff
