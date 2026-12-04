<#
.SYNOPSIS
    在 QEMU 虚拟机里无损实测整盘母盘（PocketBoot + Windows 11 + SteamOS/Bazzite + Android）。
    使用临时快照 overlay，不会修改或污染干净的 gpd512g-3os.qcow2；
    使用虚拟 NVMe 控制器模拟真机 SSD，确保 Windows 11 / Bazzite / Bliss OS 都能原生识别磁盘。
.EXAMPLE
    .\scripts\test-master-vm.ps1
    .\scripts\test-master-vm.ps1 -ResetSnapshot
#>
param(
    [int]$MemoryMB = 6144,
    [int]$Cpus = 4,
    [switch]$ResetSnapshot,
    [switch]$UseTcg
)

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
$MasterDir = Join-Path $Root "build\master"
$BaseQcow = Join-Path $MasterDir "gpd512g-3os.qcow2"
$OverlayQcow = Join-Path $MasterDir "test-overlay.qcow2"
$QemuDir = "$env:LOCALAPPDATA\Programs\qemu"
$QemuExe = Join-Path $QemuDir "qemu-system-x86_64.exe"
$QemuImg = Join-Path $QemuDir "qemu-img.exe"
$OvmfCode = Join-Path $QemuDir "share\edk2-x86_64-code.fd"
$OvmfVarsTemplate = Join-Path $QemuDir "share\edk2-i386-vars.fd"
$OvmfVars = Join-Path $MasterDir "OVMF_VARS_vmtest.fd"

if (-not (Test-Path $BaseQcow)) {
    throw "未找到母盘 $BaseQcow"
}

if ($ResetSnapshot -or -not (Test-Path $OverlayQcow)) {
    Write-Host "[1/2] 创建无损测试快照 ($OverlayQcow -> backing: gpd512g-3os.qcow2)..." -ForegroundColor Cyan
    if (Test-Path $OverlayQcow) { Remove-Item -Force $OverlayQcow }
    & $QemuImg create -f qcow2 -F qcow2 -b $BaseQcow $OverlayQcow | Out-Null
    Copy-Item -Force $OvmfVarsTemplate $OvmfVars
} else {
    Write-Host "[1/2] 复用已有测试快照 ($OverlayQcow；加 -ResetSnapshot 可恢复到全新母盘状态)" -ForegroundColor Green
    if (-not (Test-Path $OvmfVars)) { Copy-Item -Force $OvmfVarsTemplate $OvmfVars }
}

Write-Host "[2/2] 启动虚拟 NVMe 测试机（模拟真机 GPD SSD，支持依次测试三系统）..." -ForegroundColor Cyan
Write-Host "      - 菜单里可直接选 Windows 11 / SteamOS (Bazzite) / Android (Bliss OS) 实测开机" -ForegroundColor Yellow
Write-Host "      - 所有测试写入只进 test-overlay.qcow2，不会污染母盘和 gpd512g-3os.img.zst" -ForegroundColor DarkGray

$BaseArgs = @(
    "-machine", "q35",
    "-m", "${MemoryMB}M",
    "-smp", "$Cpus",
    "-vga", "virtio",
    "-usb", "-device", "usb-tablet",
    "-drive", "if=pflash,format=raw,readonly=on,file=$OvmfCode",
    "-drive", "if=pflash,format=raw,file=$OvmfVars",
    "-drive", "id=nvme0,file=$OverlayQcow,format=qcow2,if=none",
    "-device", "nvme,drive=nvme0,serial=GPDWIN5MINI",
    "-netdev", "user,id=net0",
    "-device", "virtio-net-pci,netdev=net0"
)

if (-not $UseTcg) {
    & $QemuExe @("-accel", "whpx,kernel-irqchip=off", "-cpu", "host") @BaseArgs
    if ($LASTEXITCODE -ne 0) {
        Write-Host "WHPX 不可用，回退 TCG..." -ForegroundColor Yellow
        & $QemuExe @("-accel", "tcg", "-cpu", "max") @BaseArgs
    }
} else {
    & $QemuExe @("-accel", "tcg", "-cpu", "max") @BaseArgs
}
