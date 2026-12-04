import os
import shutil
import socket
import struct
import subprocess
import sys
import time
import zlib

root = r"d:\CodeSpace\Gpdwin5mini"
master = os.path.join(root, "build", "master")
qemu = os.path.expandvars(r"%LOCALAPPDATA%\Programs\qemu\qemu-system-x86_64.exe")
qemu_img = os.path.expandvars(r"%LOCALAPPDATA%\Programs\qemu\qemu-img.exe")
ovmf_code = os.path.expandvars(r"%LOCALAPPDATA%\Programs\qemu\share\edk2-x86_64-code.fd")
ovmf_vars_src = os.path.expandvars(r"%LOCALAPPDATA%\Programs\qemu\share\edk2-i386-vars.fd")
base_qcow = os.path.join(master, "gpd512g-3os.qcow2")

def ppm_to_png(ppm, png):
    with open(ppm, "rb") as f:
        f.readline()
        line = f.readline()
        while line.startswith(b"#"):
            line = f.readline()
        w, h = map(int, line.split())
        f.readline()
        rgb = f.read(w * h * 3)
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xffffffff)
    raw = b"".join(b"\x00" + rgb[y * w * 3 : (y + 1) * w * 3] for y in range(h))
    out = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 6))
        + chunk(b"IEND", b"")
    )
    with open(png, "wb") as f:
        f.write(out)
    os.remove(ppm)
    return w, h

def run_boot_test(name, downs, wait_after_ret, png_name, check_ssh_port=None):
    print(f"\n=== TEST: {name} ===", flush=True)
    ovl = os.path.join(master, f"verify_{name}.qcow2")
    vars_f = os.path.join(master, f"OVMF_VARS_{name}.fd")
    ppm = os.path.join(master, f"{name}.ppm")
    png = os.path.join(master, png_name)
    for p in (ovl, vars_f, ppm):
        if os.path.exists(p):
            os.remove(p)
    subprocess.run([qemu_img, "create", "-f", "qcow2", "-F", "qcow2", "-b", base_qcow, ovl], check=True, stdout=subprocess.DEVNULL)
    shutil.copyfile(ovmf_vars_src, vars_f)

    mon_port = 44500 + downs
    net_arg = f"user,id=net0,hostfwd=tcp:127.0.0.1:{check_ssh_port}-:22" if check_ssh_port else "user,id=net0"
    cmd = [
        qemu, "-accel", "whpx,kernel-irqchip=off", "-cpu", "host", "-machine", "q35",
        "-m", "4096M", "-smp", "4", "-vga", "virtio", "-display", "none",
        "-monitor", f"tcp:127.0.0.1:{mon_port},server,nowait",
        "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf_code}",
        "-drive", f"if=pflash,format=raw,file={vars_f}",
        "-drive", f"id=nvme0,file={ovl},format=qcow2,if=none",
        "-device", "nvme,drive=nvme0,serial=GPDWIN5MINI",
        "-netdev", net_arg,
        "-device", "virtio-net-pci,netdev=net0",
    ]
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    ssh_banner = None
    try:
        time.sleep(5.5)
        s = socket.create_connection(("127.0.0.1", mon_port), timeout=5)
        s.settimeout(1.0)
        try: s.recv(4096)
        except Exception: pass

        if name == "menu":
            s.sendall(f"screendump {ppm}\r\n".replace("\\", "/").encode())
            time.sleep(1.0)
        else:
            for _ in range(downs):
                s.sendall(b"sendkey down\r\n")
                time.sleep(0.35)
            s.sendall(b"sendkey ret\r\n")
            if check_ssh_port:
                t0 = time.time()
                while time.time() - t0 < wait_after_ret:
                    try:
                        ss = socket.create_connection(("127.0.0.1", check_ssh_port), timeout=2.0)
                        ss.settimeout(3.0)
                        b = ss.recv(128)
                        ss.close()
                        if b.startswith(b"SSH-"):
                            ssh_banner = b.decode(errors="replace").strip()
                            print(f"  [SSH OK] Received banner after {time.time()-t0:.1f}s: {ssh_banner}", flush=True)
                            time.sleep(2.0)
                            break
                    except Exception:
                        pass
                    time.sleep(2.0)
            else:
                time.sleep(wait_after_ret)

            s.sendall(f"screendump {ppm}\r\n".replace("\\", "/").encode())
            time.sleep(1.2)

        s.sendall(b"quit\r\n")
        time.sleep(0.5)
        s.close()
        try: proc.wait(timeout=5)
        except subprocess.TimeoutExpired: proc.kill(); proc.wait()
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
        for p in (ovl, vars_f):
            if os.path.exists(p):
                try: os.remove(p)
                except Exception: pass

    if os.path.exists(ppm):
        w, h = ppm_to_png(ppm, png)
        print(f"  [SCREEN] {w}x{h} -> {png}", flush=True)
    else:
        print("  [ERR] screendump missing!", flush=True)
    return ssh_banner

mode = sys.argv[1] if len(sys.argv) > 1 else "all"
if mode in ("all", "menu"):
    run_boot_test("menu", 0, 0, "test_01_menu.png")
if mode in ("all", "rescue"):
    b = run_boot_test("rescue", 3, 75, "test_02_rescue.png", check_ssh_port=22222)
    if not b:
        print("  [WARN] SSH banner not received within timeout!", flush=True)
if mode in ("all", "bazzite"):
    run_boot_test("bazzite", 1, 50, "test_03_bazzite.png")
if mode in ("all", "windows"):
    run_boot_test("windows", 0, 45, "test_04_windows.png")
if mode in ("all", "android"):
    run_boot_test("android", 2, 40, "test_05_android.png")
print("\nALL REQUESTED TESTS FINISHED.", flush=True)
