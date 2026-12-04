param(
    [switch]$IncludeFont,
    [string]$OvmfCode
)

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
& (Join-Path $PSScriptRoot "build.ps1") -IncludeFont:$IncludeFont

$EspDir = Join-Path $Root "build\esp"

# 1. 查找 qemu-system-x86_64
$QemuCandidates = @(
    (Get-Command "qemu-system-x86_64" -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -ErrorAction SilentlyContinue),
    "$env:LOCALAPPDATA\Programs\qemu\qemu-system-x86_64.exe",
    "C:\Program Files\qemu\qemu-system-x86_64.exe",
    "C:\msys64\ucrt64\bin\qemu-system-x86_64.exe",
    "C:\msys64\mingw64\bin\qemu-system-x86_64.exe"
) | Where-Object { $_ -and (Test-Path $_) }

$QemuExe = $QemuCandidates | Select-Object -First 1
if (-not $QemuExe) {
    Write-Host ""
    Write-Host "未检测到 qemu-system-x86_64。" -ForegroundColor Yellow
    Write-Host "可用以下任一命令安装 QEMU（自带 OVMF 固件）："
    Write-Host "  winget install SoftwareFreedomConservancy.QEMU" -ForegroundColor Cyan
    Write-Host "或（MSYS2）："
    Write-Host "  C:\msys64\usr\bin\bash.exe -lc 'pacman -S --noconfirm mingw-w64-ucrt-x86_64-qemu'" -ForegroundColor Cyan
    exit 1
}

# 2. 查找 OVMF / EDK2 x64 固件
$QemuDir = Split-Path -Parent $QemuExe
$OvmfCandidates = @(
    $OvmfCode,
    (Join-Path $QemuDir "share\edk2-x86_64-code.fd"),
    (Join-Path $QemuDir "..\share\qemu\edk2-x86_64-code.fd"),
    "$env:LOCALAPPDATA\Programs\qemu\share\edk2-x86_64-code.fd",
    "C:\Program Files\qemu\share\edk2-x86_64-code.fd",
    "C:\msys64\ucrt64\share\qemu\edk2-x86_64-code.fd",
    (Join-Path $Root "build\OVMF_CODE.fd")
) | Where-Object { $_ -and (Test-Path $_) }

$OvmfPath = $OvmfCandidates | Select-Object -First 1
if (-not $OvmfPath) {
    throw "找到 QEMU ($QemuExe)，但未找到 edk2-x86_64-code.fd / OVMF_CODE.fd，请用 -OvmfCode 指定路径。"
}

# 准备一份可写的 NVRAM 变量文件，便于测试 PocketBootLast 记忆功能
$VarsPath = Join-Path $Root "build\OVMF_VARS.fd"
if (-not (Test-Path $VarsPath)) {
    $VarsTemplate = @(
        (Join-Path (Split-Path $OvmfPath) "edk2-i386-vars.fd"),
        (Join-Path (Split-Path $OvmfPath) "OVMF_VARS.fd")
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if ($VarsTemplate) {
        Copy-Item $VarsTemplate $VarsPath
    }
}

Write-Host "启动 QEMU ($QemuExe)..." -ForegroundColor Cyan
$ArgsList = @(
    "-machine", "q35",
    "-m", "512M",
    "-net", "none",
    "-drive", "if=pflash,format=raw,readonly=on,file=$OvmfPath"
)
if (Test-Path $VarsPath) {
    $ArgsList += @("-drive", "if=pflash,format=raw,file=$VarsPath")
}
$ArgsList += @(
    "-drive", "format=raw,file=fat:rw:$EspDir"
)

& $QemuExe @ArgsList
