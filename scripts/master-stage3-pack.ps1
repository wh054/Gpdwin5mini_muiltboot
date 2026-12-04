<#
.SYNOPSIS
    路线 2 —— 阶段 3（主机端打包）：
    将完成三系统预装的 gpd512g-3os.qcow2 转为稀疏 RAW 并压缩为单文件 gpd512g-3os.img.zst + SHA256。
#>
param(
    [int]$ZstdLevel = 6,
    [switch]$KeepRaw
)

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
$MasterDir = Join-Path $Root "build\master"
$QcowPath = Join-Path $MasterDir "gpd512g-3os.qcow2"
$RawPath = Join-Path $MasterDir "gpd512g-3os.img"
$ZstPath = Join-Path $MasterDir "gpd512g-3os.img.zst"
$ShaPath = "$ZstPath.sha256"

if (-not (Test-Path $QcowPath)) {
    throw "未找到 $QcowPath，请先完成阶段 1 与阶段 2。"
}

$QemuImg = "$env:LOCALAPPDATA\Programs\qemu\qemu-img.exe"
$ZstdExe = @("C:\msys64\ucrt64\bin\zstd.exe", (Get-Command zstd -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -ErrorAction SilentlyContinue)) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1

if (-not (Test-Path $QemuImg)) { throw "未找到 $QemuImg" }
if (-not $ZstdExe) { throw "未找到 zstd.exe" }

try {
    Write-Host "[1/3] 导出稀疏 RAW 镜像 ($RawPath，NTFS 稀疏文件仅占有效数据大小)..." -ForegroundColor Cyan
    if (Test-Path $RawPath) { Remove-Item -Force $RawPath }
    & $QemuImg convert -p -S 4k -f qcow2 -O raw $QcowPath $RawPath
    if ($LASTEXITCODE -ne 0) { throw "qemu-img convert 失败" }

    Write-Host "[2/3] 使用 zstd (-T0 -$ZstdLevel) 压缩为单文件 $ZstPath ..." -ForegroundColor Cyan
    & $ZstdExe -T0 "-$ZstdLevel" --force -o $ZstPath $RawPath
    if ($LASTEXITCODE -ne 0) { throw "zstd 压缩失败" }

    Write-Host "[3/3] 计算 SHA256 校验值..." -ForegroundColor Cyan
    $hash = (Get-FileHash -Algorithm SHA256 $ZstPath).Hash.ToLower()
    "$hash  gpd512g-3os.img.zst" | Set-Content -Encoding ASCII $ShaPath
} finally {
    if (-not $KeepRaw -and (Test-Path $RawPath)) {
        Remove-Item -Force $RawPath -ErrorAction SilentlyContinue
    }
}

$SizeGB = [math]::Round((Get-Item $ZstPath).Length / 1GB, 2)
Write-Host ""
Write-Host "============================================================================" -ForegroundColor Green
Write-Host "  整盘单步直刷镜像打包完成！" -ForegroundColor Green
Write-Host "  镜像文件：$ZstPath ($SizeGB GB)"
Write-Host "  校验文件：$ShaPath"
Write-Host "  把 gpd512g-3os.img.zst + deploy\flash\flash-to-ssd.sh 复制到 U 盘，"
Write-Host "  在 GPD 掌机任意 Linux Live 里执行 1 条命令即可全自动三系统就绪："
Write-Host "    sudo bash flash-to-ssd.sh /dev/nvme0n1 gpd512g-3os.img.zst" -ForegroundColor Cyan
Write-Host "============================================================================" -ForegroundColor Green
