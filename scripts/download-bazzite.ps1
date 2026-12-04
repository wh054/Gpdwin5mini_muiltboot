param(
    [string]$Proxy = "http://127.0.0.1:7890",
    [string]$OutDir
)

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
if (-not $OutDir) {
    $OutDir = Join-Path $Root "deploy\downloads"
}
New-Item -ItemType Directory -Force $OutDir | Out-Null

$Url = "https://download.bazzite.gg/bazzite-deck-stable-live-amd64.iso"
$OutFile = Join-Path $OutDir "bazzite-deck-stable-live-amd64.iso"

Write-Host "准备下载 Bazzite 掌机版 Live ISO (约 8.6 GiB，支持断点续传)..." -ForegroundColor Cyan
Write-Host "目标路径: $OutFile"

$CurlArgs = @("-fL", "-C", "-", "--progress-bar", "-o", $OutFile, $Url)
if ($Proxy) {
    Write-Host "使用代理: $Proxy"
    $CurlArgs = @("-x", $Proxy) + $CurlArgs
}

& curl.exe @CurlArgs
if ($LASTEXITCODE -ne 0) {
    throw "curl 下载失败 (exit=$LASTEXITCODE)"
}

$SizeGB = [math]::Round((Get-Item $OutFile).Length / 1GB, 2)
Write-Host "下载完成: $OutFile ($SizeGB GB)" -ForegroundColor Green
Write-Host "提示：请把此 ISO 复制到 Ventoy U 盘根目录，供阶段 2 启动安装 Bazzite。"
