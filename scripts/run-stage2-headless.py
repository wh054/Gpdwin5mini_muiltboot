import os
import re
import socket
import subprocess
import sys
import time

root = r"d:\CodeSpace\Gpdwin5mini"
master = os.path.join(root, "build", "master")
qemu = os.path.expandvars(r"%LOCALAPPDATA%\Programs\qemu\qemu-system-x86_64.exe")
ovmf_code = os.path.expandvars(r"%LOCALAPPDATA%\Programs\qemu\share\edk2-x86_64-code.fd")
ovmf_vars = os.path.join(master, "OVMF_VARS_master.fd")
bazzite_iso = os.path.join(root, "deploy", "downloads", "bazzite-deck-stable-live-amd64.iso")
bliss_iso = os.path.join(root, "deploy", "downloads", "Bliss-v16.9.7-x86_64-OFFICIAL-gapps-20241011.iso")
qcow = os.path.join(master, "gpd512g-3os.qcow2")
payload = os.path.join(master, "vm-payload")
vmlinuz = os.path.join(master, "bazzite-boot", "vmlinuz")
initrd = os.path.join(master, "bazzite-boot", "initrd.img")
log_path = os.path.join(master, "stage2-serial.log")

PORT = 44449
APPEND = "root=live:CDLABEL=Bazzite-Live enforcing=0 rd.live.image console=ttyS0,115200 systemd.unit=multi-user.target"

cmd = [
    qemu,
    "-accel", "whpx,kernel-irqchip=off",
    "-cpu", "host",
    "-machine", "q35",
    "-m", "4096M",
    "-smp", "4",
    "-display", "none",
    "-serial", f"tcp:127.0.0.1:{PORT},server,nowait",
    "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf_code}",
    "-drive", f"if=pflash,format=raw,file={ovmf_vars}",
    "-kernel", vmlinuz,
    "-initrd", initrd,
    "-append", APPEND,
    "-drive", f"file={bazzite_iso},media=cdrom,readonly=on,index=0",
    "-drive", f"file={bliss_iso},media=cdrom,readonly=on,index=1",
    "-drive", f"file={qcow},format=qcow2,if=virtio,discard=unmap",
    "-drive", f"file=fat:rw:{payload},format=raw,if=ide,index=2",
    "-netdev", "user,id=net0",
    "-device", "virtio-net-pci,netdev=net0",
]

print("Launching headless QEMU (WHPX + serial)...", flush=True)
proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)

def connect_serial():
    for _ in range(50):
        if proc.poll() is not None:
            raise RuntimeError(f"QEMU exited early rc={proc.returncode}: {proc.stderr.read().decode(errors='replace')}")
        try:
            s = socket.create_connection(("127.0.0.1", PORT), timeout=2.0)
            s.settimeout(1.0)
            return s
        except OSError:
            time.sleep(0.2)
    raise RuntimeError("Could not connect to QEMU serial port")

ansi_re = re.compile(rb"\x1b\[[0-9;?]*[a-zA-Z]")

try:
    sock = connect_serial()
    buf = b""
    logged_in = False
    sent_cmd = False
    start = time.time()

    with open(log_path, "wb") as lf:
        while True:
            if proc.poll() is not None:
                print(f"QEMU exited with code {proc.returncode}", flush=True)
                break
            try:
                data = sock.recv(4096)
                if not data:
                    break
                lf.write(data)
                lf.flush()
                clean = ansi_re.sub(b"", data)
                buf += clean
                if len(buf) > 16384:
                    buf = buf[-8192:]

                # Echo non-empty lines when running script (skip noisy \r progress floods)
                if sent_cmd:
                    text = clean.decode("utf-8", errors="replace")
                    if "Fetching layers" not in text:
                        sys.stdout.write(text)
                        sys.stdout.flush()

                if not logged_in and (b"login:" in buf):
                    print("[AUTO] Saw login prompt, logging in as liveuser...", flush=True)
                    time.sleep(0.5)
                    sock.sendall(b"liveuser\n")
                    logged_in = True
                    buf = b""
                elif logged_in and not sent_cmd and (b"Password:" in buf):
                    sock.sendall(b"\n")
                    buf = b""
                elif logged_in and not sent_cmd and (b"$ " in buf or b"~]$" in buf or b"~$" in buf):
                    print("[AUTO] Logged in! Running install-in-vm.sh...", flush=True)
                    time.sleep(0.5)
                    sock.sendall(b"sudo mkdir -p /mnt/p && sudo mount /dev/sda1 /mnt/p && sudo bash /mnt/p/install-in-vm.sh; echo __PB_DONE_RC=$?__\n")
                    sent_cmd = True
                    buf = b""
                elif sent_cmd:
                    m = re.search(rb"__PB_DONE_RC=(\d+)__", buf)
                    if m:
                        rc = int(m.group(1))
                        print(f"\n[AUTO] Script finished with RC={rc}", flush=True)
                        if rc != 0:
                            sock.sendall(b"sudo poweroff -f\n")
                            time.sleep(2)
                            proc.kill()
                            sys.exit(rc)
                        buf = b""
            except socket.timeout:
                if time.time() - start > 5400:
                    print("[AUTO] Timeout after 90 minutes!", flush=True)
                    proc.kill()
                    sys.exit(2)
                continue
    sock.close()
finally:
    if proc.poll() is None:
        proc.kill()
        proc.wait()
