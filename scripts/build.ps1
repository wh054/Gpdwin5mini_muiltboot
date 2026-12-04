param(
    [switch]$IncludeFont
)

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
$LauncherDir = Join-Path $Root "launcher"
$TargetEfi = Join-Path $LauncherDir "target\x86_64-unknown-uefi\release\pocketboot.efi"
$EspDir = Join-Path $Root "build\esp"

Write-Host "[1/3] 编译 PocketBoot (x86_64-unknown-uefi)..." -ForegroundColor Cyan
Push-Location $LauncherDir
try {
    $prevPref = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    cargo build --release --target x86_64-unknown-uefi
    $buildExit = $LASTEXITCODE
    $ErrorActionPreference = $prevPref
    if ($buildExit -ne 0) {
        throw "cargo build 失败 (exit=$buildExit)"
    }
} finally {
    Pop-Location
}

if (-not (Test-Path $TargetEfi)) {
    throw "未找到输出文件: $TargetEfi"
}

Write-Host "[2/3] 打包 ESP 目录结构到 build\esp ..." -ForegroundColor Cyan
$BootDir = Join-Path $EspDir "EFI\BOOT"
$PbDir = Join-Path $EspDir "EFI\pocketboot"
$FontDir = Join-Path $PbDir "fonts"
$DrvDir = Join-Path $PbDir "drivers"
$XboxDir = Join-Path $EspDir "EFI\Xbox360"

New-Item -ItemType Directory -Force $BootDir, $PbDir, $FontDir, $DrvDir, $XboxDir | Out-Null

Copy-Item -Force $TargetEfi (Join-Path $PbDir "pocketboot.efi")
Copy-Item -Force $TargetEfi (Join-Path $BootDir "BOOTX64.EFI")
Copy-Item -Force (Join-Path $Root "config\config.ini") (Join-Path $PbDir "config.ini")
if (Test-Path (Join-Path $Root "config\rescue-wifi.conf")) {
    Copy-Item -Force (Join-Path $Root "config\rescue-wifi.conf") (Join-Path $PbDir "rescue-wifi.conf")
}

# 自动打包 assets\drivers 下的 UEFI DXE 驱动（如 UsbXbox360Dxe.efi）与手柄配置
$AssetsDrvDir = Join-Path $Root "assets\drivers"
if (Test-Path $AssetsDrvDir) {
    Get-ChildItem -Path $AssetsDrvDir -Filter "*.efi" | ForEach-Object {
        Copy-Item -Force $_.FullName (Join-Path $DrvDir $_.Name)
        Write-Host "  已打包 UEFI 驱动: $($_.Name)"
    }
    $XboxCfg = Join-Path $AssetsDrvDir "xbox360-config.ini"
    if (Test-Path $XboxCfg) {
        Copy-Item -Force $XboxCfg (Join-Path $XboxDir "config.ini")
        Write-Host "  已写入手柄映射配置: \EFI\Xbox360\config.ini"
    }
}

$DrvReadme = @"
把额外的 UEFI DXE 驱动（*.efi）放在本目录，PocketBoot 启动时会自动加载并连接 USB 控制器。
已默认集成 SkorionOS/UsbXbox360Dxe.efi，配置文件位于 \EFI\Xbox360\config.ini。
"@
Set-Content -Encoding UTF8 -Path (Join-Path $DrvDir "README.txt") -Value $DrvReadme

# 优先使用工作区 assets\ui.ttf；若指定 -IncludeFont 则回退拷贝系统 NotoSansSC-VF.ttf
$LocalFont = Join-Path $Root "assets\ui.ttf"
$WinNoto = "C:\Windows\Fonts\NotoSansSC-VF.ttf"
if (Test-Path $LocalFont) {
    Copy-Item -Force $LocalFont (Join-Path $FontDir "ui.ttf")
    Write-Host "  已拷贝字体: $LocalFont"
} elseif ($IncludeFont -and (Test-Path $WinNoto)) {
    Copy-Item -Force $WinNoto (Join-Path $FontDir "ui.ttf")
    Write-Host "  已拷贝系统字体: $WinNoto (中文菜单可用)"
} else {
    Write-Host "  未放入 ui.ttf（将自动使用内置 8x8 英文回退字体；如需中文菜单请加 -IncludeFont 或放入 assets\ui.ttf）" -ForegroundColor Yellow
}

$SizeKB = [math]::Round((Get-Item $TargetEfi).Length / 1KB, 1)
Write-Host "[3/3] 完成: $TargetEfi ($SizeKB KB)" -ForegroundColor Green
Write-Host "      ESP 镜像目录: $EspDir" -ForegroundColor Green
