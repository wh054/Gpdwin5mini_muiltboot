<#
.SYNOPSIS
    路线 2 —— 阶段 2（无需管理员权限）：
    把阶段 1 生成的 gpd512g-3os.vhdx 转为 qcow2，并启动 QEMU (Bazzite Live ISO + Bliss OS ISO + 母盘 + 轻量载荷盘) 写入 Android + Bazzite。
#>
param(
    [string]$BazziteIso,
    [string]$BlissIso,
    [int]$MemoryMB = 4096,
    [int]$Cpus = 4,
    [switch]$UseTcg,
    [switch]$ConvertOnly
)

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
$MasterDir = Join-Path $Root "build\master"
$VhdxPath = Join-Path $MasterDir "gpd512g-3os.vhdx"
$QcowPath = Join-Path $MasterDir "gpd512g-3os.qcow2"
if (-not $BazziteIso) {
    $BazziteIso = Join-Path $Root "deploy\downloads\bazzite-deck-stable-live-amd64.iso"
}
if (-not $BlissIso) {
    $BlissIso = Join-Path $Root "deploy\downloads\Bliss-v16.9.7-x86_64-OFFICIAL-gapps-20241011.iso"
}

if (-not (Test-Path $VhdxPath) -and -not (Test-Path $QcowPath)) {
    throw "未找到 $VhdxPath，请先以管理员身份运行 .\scripts\master-stage1-windows.ps1"
}
if (-not (Test-Path $BazziteIso)) {
    throw "未找到 Bazzite Live ISO：$BazziteIso，请先运行 .\scripts\download-bazzite.ps1"
}
if (-not (Test-Path $BlissIso)) {
    throw "未找到 Bliss OS ISO：$BlissIso"
}

$QemuDir = "$env:LOCALAPPDATA\Programs\qemu"
$QemuExe = Join-Path $QemuDir "qemu-system-x86_64.exe"
$QemuImg = Join-Path $QemuDir "qemu-img.exe"
$OvmfCode = Join-Path $QemuDir "share\edk2-x86_64-code.fd"
$OvmfVarsTemplate = Join-Path $QemuDir "share\edk2-i386-vars.fd"
$OvmfVars = Join-Path $MasterDir "OVMF_VARS_master.fd"

if (-not (Test-Path $QemuExe)) { throw "未找到 $QemuExe" }
if (-not (Test-Path $OvmfVars)) { Copy-Item $OvmfVarsTemplate $OvmfVars }

# 1. VHDX -> qcow2（仅当 qcow2 不存在或 VHDX 更新时转换）
if (-not (Test-Path $QcowPath) -or ((Test-Path $VhdxPath) -and ((Get-Item $VhdxPath).LastWriteTime -gt (Get-Item $QcowPath).LastWriteTime))) {
    Write-Host "[1/3] 将 VHDX 转换为 qcow2 ($QcowPath)..." -ForegroundColor Cyan
    & $QemuImg convert -p -f vhdx -O qcow2 $VhdxPath $QcowPath
    if ($LASTEXITCODE -ne 0) { throw "qemu-img convert 失败" }
} else {
    Write-Host "[1/3] 复用已有 $QcowPath" -ForegroundColor Green
}

# 2. 准备轻量 vm-payload（只放脚本 + PocketBoot ESP ~18MB，远小于 QEMU vvfat 504MB 上限；Bliss OS 直接以第二张光驱挂载）
Write-Host "[2/3] 准备轻量载荷目录 build\master\vm-payload ..." -ForegroundColor Cyan
$VmPayload = Join-Path $MasterDir "vm-payload"
if (Test-Path $VmPayload) { Remove-Item -Recurse -Force $VmPayload }
New-Item -ItemType Directory -Force "$VmPayload\esp" | Out-Null
Copy-Item -Force (Join-Path $Root "deploy\image-builder\install-in-vm.sh") (Join-Path $VmPayload "install-in-vm.sh")
Copy-Item -Recurse -Force (Join-Path $Root "deploy\payload\esp\*") (Join-Path $VmPayload "esp\")

if ($ConvertOnly) {
    Write-Host "已完成 VHDX -> qcow2 转换与载荷准备。" -ForegroundColor Green
    exit 0
}

# 3. 启动 QEMU (Bazzite Live 光驱 1 + Bliss OS 光驱 2 + 母盘 virtio + 载荷盘)
Write-Host "[3/3] 启动 QEMU 进入 Bazzite Live 环境..." -ForegroundColor Cyan
Write-Host "      进入 Bazzite 桌面后打开终端，运行一条命令即可全自动完成并关机：" -ForegroundColor Yellow
Write-Host "        sudo bash /run/media/*/*/install-in-vm.sh" -ForegroundColor Green
Write-Host "      （若载荷盘未自动挂载，执行：sudo mkdir -p /mnt/p && sudo mount /dev/sda1 /mnt/p && sudo bash /mnt/p/install-in-vm.sh）" -ForegroundColor DarkGray

$BaseArgs = @(
    "-machine", "q35",
    "-m", "${MemoryMB}M",
    "-smp", "$Cpus",
    "-drive", "if=pflash,format=raw,readonly=on,file=$OvmfCode",
    "-drive", "if=pflash,format=raw,file=$OvmfVars",
    "-drive", "file=$BazziteIso,media=cdrom,readonly=on,index=0",
    "-drive", "file=$BlissIso,media=cdrom,readonly=on,index=1",
    "-boot", "d",
    "-drive", "file=$QcowPath,format=qcow2,if=virtio,discard=unmap",
    "-drive", "file=fat:rw:$VmPayload,format=raw,if=ide,index=2",
    "-netdev", "user,id=net0",
    "-device", "virtio-net-pci,netdev=net0"
)

if (-not $UseTcg) {
    Write-Host "  尝试使用 WHPX 硬件加速启动（若宿主机未开启 Windows 虚拟机监控程序平台将自动回退 TCG）..." -ForegroundColor DarkGray
    & $QemuExe @("-accel", "whpx,kernel-irqchip=off", "-cpu", "host") @BaseArgs
    if ($LASTEXITCODE -ne 0) {
        Write-Host "  WHPX 不可用，自动回退到软件模拟 (TCG, -cpu max)..." -ForegroundColor Yellow
        & $QemuExe @("-accel", "tcg", "-cpu", "max") @BaseArgs
    }
} else {
    & $QemuExe @("-accel", "tcg", "-cpu", "max") @BaseArgs
}
