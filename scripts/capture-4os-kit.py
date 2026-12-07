#!/usr/bin/env python3
"""
从当前在线的 SystemRescue (SSH) 无损流式抓取 GPD 掌机 4 系统（含 PocketBoot）刷机包。
只抓取内置 NVMe 的 p1~p7（共 330 GiB 中的有效数据），完全排除 TF 卡与 p8 SHARE 用户数据。
"""
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HOST = sys.argv[1] if len(sys.argv) > 1 else "192.168.110.20"
OUT_DIR = Path(sys.argv[2]) if len(sys.argv) > 2 else Path(r"E:\My_WorkSpace\Gpdwin5mini_muiltboot\build\flash-kit-4os")
ROOT_DIR = Path(__file__).resolve().parent.parent
ZSTD_LEVEL = 5  # 速度与压缩比的最佳平衡（8840U 16线程极快）

# (输出文件名, 远端命令)
TASKS = [
    (
        "p1-esp.vfat.pcl.zst",
        f"partclone.vfat -c -s /dev/nvme0n1p1 -q 2>/dev/null | zstd -T0 -{ZSTD_LEVEL} -c",
    ),
    (
        "p2-msr.raw.zst",
        f"dd if=/dev/nvme0n1p2 bs=4M status=none | zstd -T0 -{ZSTD_LEVEL} -c",
    ),
    (
        "p4-winre.ntfs.pcl.zst",
        f"partclone.ntfs -c -s /dev/nvme0n1p4 -q 2>/dev/null | zstd -T0 -{ZSTD_LEVEL} -c",
    ),
    (
        "p6-bazzite-boot.ext4.pcl.zst",
        f"partclone.ext4 -c -s /dev/nvme0n1p6 -q 2>/dev/null | zstd -T0 -{ZSTD_LEVEL} -c",
    ),
    (
        "p5-android.ext4.pcl.zst",
        f"partclone.ext4 -c -s /dev/nvme0n1p5 -F -q 2>/dev/null | zstd -T0 -{ZSTD_LEVEL} -c",
    ),
    (
        "p7-bazzite.btrfs.pcl.zst",
        f"partclone.btrfs -c -s /dev/nvme0n1p7 -q 2>/dev/null | zstd -T0 -{ZSTD_LEVEL} -c",
    ),
    (
        "p3-windows.ntfs.pcl.zst",
        f"partclone.ntfs -c -s /dev/nvme0n1p3 -q 2>/dev/null | zstd -T0 -{ZSTD_LEVEL} -c",
    ),
]


def make_ssh_env():
    askpass = Path(tempfile.gettempdir()) / "pb_capture_askpass.cmd"
    askpass.write_text("@echo pocketboot\r\n", encoding="ascii")
    env = os.environ.copy()
    env["SSH_ASKPASS"] = str(askpass)
    env["SSH_ASKPASS_REQUIRE"] = "force"
    env["DISPLAY"] = "dummy"
    return env, askpass


def ssh_cmd(remote_cmd: str):
    return [
        "ssh",
        "-o", "StrictHostKeyChecking=no",
        "-o", "UserKnownHostsFile=NUL",
        "-o", "ServerAliveInterval=15",
        "-o", "ServerAliveCountMax=6",
        "-o", "Compression=no",
        f"root@{HOST}",
        remote_cmd,
    ]


def capture_gpt(env):
    out_file = OUT_DIR / "gpt-p1-p7.sfdisk"
    print(f"[GPT] 导出 p1~p7 分区表 -> {out_file}", flush=True)
    # 过滤掉 p8，仅保留 p1~p7，确保刷入时在末尾动态新建 p8 SHARE
    p = subprocess.run(
        ssh_cmd("sfdisk -d /dev/nvme0n1 | grep -v '/dev/nvme0n1p8'"),
        env=env,
        capture_output=True,
        check=True,
    )
    text = p.stdout.decode("utf-8").replace("\r\n", "\n")
    out_file.write_bytes(text.encode("utf-8"))
    print(f"      完成 ({len(text)} bytes)", flush=True)


def capture_one(name: str, remote_cmd: str, env):
    dst = OUT_DIR / name
    tmp = OUT_DIR / (name + ".part")
    if dst.exists() and dst.stat().st_size > 1024:
        print(f"[跳过] {name} 已存在 ({dst.stat().st_size / (1024*1024):.1f} MiB)", flush=True)
        return

    print(f"[抓取] {name} ...", flush=True)
    t0 = time.time()
    total = 0
    last_log = t0
    h = hashlib.sha256()

    proc = subprocess.Popen(
        ssh_cmd(f"set -o pipefail; {remote_cmd}"),
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    assert proc.stdout is not None
    with tmp.open("wb") as f:
        while True:
            chunk = proc.stdout.read(1024 * 1024)
            if not chunk:
                break
            f.write(chunk)
            h.update(chunk)
            total += len(chunk)
            now = time.time()
            if now - last_log >= 10.0:
                mb = total / (1024 * 1024)
                spd = mb / max(now - t0, 0.001)
                print(f"       {name}: {mb:.1f} MiB ({spd:.1f} MiB/s)", flush=True)
                last_log = now

    stderr_out = proc.stderr.read().decode("utf-8", errors="replace") if proc.stderr else ""
    rc = proc.wait()
    if rc != 0 or total < 1024:
        tmp.unlink(missing_ok=True)
        raise RuntimeError(f"{name} 抓取失败 (rc={rc}, bytes={total}): {stderr_out.strip()}")

    tmp.replace(dst)
    dt = max(time.time() - t0, 0.001)
    mb = total / (1024 * 1024)
    print(f"      完成: {name} -> {mb:.1f} MiB, 耗时 {dt:.1f}s ({mb/dt:.1f} MiB/s), sha256={h.hexdigest()[:16]}...", flush=True)


def write_sha256sums():
    lines = []
    files = ["gpt-p1-p7.sfdisk"] + [t[0] for t in TASKS]
    print("[校验] 生成 SHA256SUMS ...", flush=True)
    for name in files:
        p = OUT_DIR / name
        h = hashlib.sha256()
        with p.open("rb") as f:
            while True:
                b = f.read(4 * 1024 * 1024)
                if not b:
                    break
                h.update(b)
        lines.append(f"{h.hexdigest()}  {name}\n")
    (OUT_DIR / "SHA256SUMS").write_bytes("".join(lines).encode("utf-8"))
    print("      已生成 SHA256SUMS", flush=True)


def main():
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    # 拷贝一键刷机脚本（强制 LF 行尾，避免 Linux 下 \r 报错）
    src_flash = ROOT_DIR / "deploy" / "flash" / "flash-4os-to-ssd.sh"
    dst_flash = OUT_DIR / "flash-4os-to-ssd.sh"
    dst_flash.write_bytes(src_flash.read_bytes().replace(b"\r\n", b"\n"))

    env, askpass = make_ssh_env()
    try:
        capture_gpt(env)
        for name, cmd in TASKS:
            capture_one(name, cmd, env)
        write_sha256sums()
    finally:
        askpass.unlink(missing_ok=True)

    total_bytes = sum(p.stat().st_size for p in OUT_DIR.iterdir() if p.is_file())
    print(f"\n=== 全部完成！刷机包目录: {OUT_DIR} (总大小 {total_bytes / (1024**3):.2f} GiB) ===", flush=True)


if __name__ == "__main__":
    main()
