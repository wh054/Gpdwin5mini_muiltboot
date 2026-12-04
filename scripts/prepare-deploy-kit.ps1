<#
.SYNOPSIS
    一键组装 PocketBoot 方案 B 部署目录（可选自动提取 GPD 官方 ISO 中的 Install.wim/Winre.wim 并同步到指定 U 盘）。
.EXAMPLE
    # 仅打包到工作区 deploy\payload\esp\（不含 15GB Install.wim，速度最快）
    .\scripts\prepare-deploy-kit.ps1
.EXAMPLE
    # 直接把整套部署包（含从 GPD ISO 提取的 Install.wim + Bliss OS + PocketBoot + 脚本）写入 U 盘 E:\PocketBootDeploy
    .\scripts\prepare-deploy-kit.ps1 -TargetDir "E:\PocketBootDeploy" -ExtractGpdWindows
#>
param(
    [string]$GpdIso = "D:\Downloads\GPD_P4_MiniPro_D1_Windows11_26100_3476_20250314_User.iso",
    [string]$TargetDir,
    [switch]$ExtractGpdWindows
)

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
$DeployDir = Join-Path $Root "deploy"

Write-Host "[1/4] 重新编译 PocketBoot 并打包 ESP（含中文字体与 UsbXbox360Dxe 手柄驱动）..." -ForegroundColor Cyan
& (Join-Path $PSScriptRoot "build.ps1") -IncludeFont

Write-Host "[2/4] 同步 PocketBoot ESP 文件到 deploy\payload\esp ..." -ForegroundColor Cyan
$PayloadEsp = Join-Path $DeployDir "payload\esp"
New-Item -ItemType Directory -Force "$PayloadEsp\EFI\pocketboot", "$PayloadEsp\EFI\Xbox360" | Out-Null
Copy-Item -Recurse -Force "$Root\build\esp\EFI\pocketboot\*" "$PayloadEsp\EFI\pocketboot\"
if (Test-Path "$Root\build\esp\EFI\Xbox360") {
    Copy-Item -Recurse -Force "$Root\build\esp\EFI\Xbox360\*" "$PayloadEsp\EFI\Xbox360\"
}

# 检查 Bliss OS 提取产物
$AndSys = Join-Path $DeployDir "payload\android\partition\blissos\system.efs"
$AndKrn = Join-Path $DeployDir "payload\android\esp\android\kernel"
if ((Test-Path $AndSys) -and (Test-Path $AndKrn)) {
    Write-Host "  Bliss OS 16.9.7 已就绪 (kernel + initrd.img + system.efs)" -ForegroundColor Green
} else {
    Write-Host "  [警告] 未检测到已解压的 Bliss OS 文件，请先确认 deploy\payload\android\" -ForegroundColor Yellow
}

$WinDest = if ($TargetDir) { Join-Path $TargetDir "payload\windows" } else { Join-Path $DeployDir "payload\windows" }
if ($ExtractGpdWindows) {
    if (-not (Test-Path $GpdIso)) {
        throw "未找到 GPD ISO: $GpdIso"
    }
    $SevenZip = @("C:\Program Files\7-Zip\7z.exe", (Get-Command 7z -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -ErrorAction SilentlyContinue)) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
    if (-not $SevenZip) {
        throw "需要 7-Zip 来从 GPD ISO 提取 Install.wim"
    }
    Write-Host "[3/4] 正在从 GPD ISO 提取 Install.wim / Winre.wim / OEM 脚本到 $WinDest （约 15.3 GB）..." -ForegroundColor Cyan
    New-Item -ItemType Directory -Force $WinDest | Out-Null
    & $SevenZip e -y "-o$WinDest" $GpdIso `
        "Images\Install.wim" `
        "Images\Winre.wim" `
        "Images\ReleaseAfter.cmd" `
        "Images\GPD_OEM.CMD" `
        "Images\unattend.xml" `
        "Images\unattend1.xml" `
        "Images\SteamSetup.exe" `
        "Images\HDMI_IN_Setup.msi"
    if ($LASTEXITCODE -ne 0) {
        throw "7z 提取 GPD ISO 失败 (exit=$LASTEXITCODE)"
    }
} else {
    Write-Host "[3/4] 跳过提取 15GB Install.wim（如要自动提取请加 -ExtractGpdWindows；或在 WinPE 下直接挂载原 ISO 即可）。" -ForegroundColor Yellow
}

if ($TargetDir) {
    Write-Host "[4/4] 正在复制完整部署目录到 $TargetDir ..." -ForegroundColor Cyan
    New-Item -ItemType Directory -Force $TargetDir | Out-Null
    foreach ($sub in @("winpe", "windows", "linux", "payload\esp", "payload\android")) {
        $src = Join-Path $DeployDir $sub
        if (Test-Path $src) {
            $dst = Join-Path $TargetDir $sub
            New-Item -ItemType Directory -Force $dst | Out-Null
            Copy-Item -Recurse -Force "$src\*" $dst
        }
    }
    Copy-Item -Force (Join-Path $DeployDir "DEPLOY_GUIDE.md") (Join-Path $TargetDir "DEPLOY_GUIDE.md")
    Write-Host "完成！部署包已写入: $TargetDir" -ForegroundColor Green
} else {
    Write-Host "[4/4] 本地 deploy\payload 已刷新完成。" -ForegroundColor Green
    Write-Host "      插入 Ventoy U 盘（假设盘符为 E:）后，运行以下命令即可一次性铺好 U 盘："
    Write-Host "      .\scripts\prepare-deploy-kit.ps1 -TargetDir 'E:\PocketBootDeploy' -ExtractGpdWindows" -ForegroundColor Cyan
}
