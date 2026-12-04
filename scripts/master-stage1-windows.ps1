<#
.SYNOPSIS
    路线 2 —— 阶段 1（主机端，需管理员权限）：
    在本机创建一个 460 GiB 稀疏动态 VHDX，自动写入 ESP + MSR + 128GB GPD Windows 11 + WinRE + PocketBoot + 手柄驱动 + Android 内核。
.NOTES
    请右键「以管理员身份运行 PowerShell」，然后执行：
      .\scripts\master-stage1-windows.ps1
#>
#Requires -RunAsAdministrator
param(
    [string]$GpdIso = "D:\Downloads\GPD_P4_MiniPro_D1_Windows11_26100_3476_20250314_User.iso",
    [int]$MasterDiskSizeMB = 471040,   # 460 GiB，确保兼容所有 500GB / 512GB 实机 SSD
    [int]$WindowsSizeMB = 131072       # 128 GiB
)

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
$MasterDir = Join-Path $Root "build\master"
$VhdxPath = Join-Path $MasterDir "gpd512g-3os.vhdx"
New-Item -ItemType Directory -Force $MasterDir | Out-Null

if (-not (Test-Path $GpdIso)) {
    throw "未找到 GPD 官方 Windows ISO：$GpdIso"
}

Write-Host "[1/7] 刷新 PocketBoot、中文字体、UsbXbox360Dxe 手柄驱动与配置..." -ForegroundColor Cyan
& (Join-Path $PSScriptRoot "prepare-deploy-kit.ps1")

# 挑选 3 个当前主机未占用的空闲盘符，避免和本机 C/D/E 冲突
$UsedLetters = (Get-Volume | Where-Object DriveLetter | Select-Object -ExpandProperty DriveLetter) + @('A','B')
$FreeLetters = ([char[]]([int][char]'Z'..[int][char]'G') | Where-Object { $_ -notin $UsedLetters })
if ($FreeLetters.Count -lt 3) {
    throw "主机可用空闲盘符不足 3 个。"
}
$L_ESP = [string]$FreeLetters[0]
$L_WIN = [string]$FreeLetters[1]
$L_RE  = [string]$FreeLetters[2]
Write-Host "  分配临时盘符：ESP=${L_ESP}:  Windows=${L_WIN}:  WinRE=${L_RE}:" -ForegroundColor DarkGray

if (Test-Path $VhdxPath) {
    Write-Host "  清理旧的 $VhdxPath ..." -ForegroundColor Yellow
    $detachTmp = Join-Path $env:TEMP "pb_detach_old.txt"
    @"
select vdisk file="$VhdxPath"
detach vdisk
"@ | Set-Content -Encoding ASCII $detachTmp
    diskpart /s $detachTmp | Out-Null
    Remove-Item -Force $VhdxPath -ErrorAction SilentlyContinue
}

$IsoMounted = $false
$VhdxAttached = $false
$RegLoaded = $false

try {
    Write-Host "[2/7] 创建 460 GiB 动态稀疏 VHDX 并写入前 4 个 GPT 分区..." -ForegroundColor Cyan
    $dpCreate = Join-Path $env:TEMP "pb_master_create.txt"
    @"
create vdisk file="$VhdxPath" maximum=$MasterDiskSizeMB type=expandable
select vdisk file="$VhdxPath"
attach vdisk
convert gpt
select partition 1
delete partition override
create partition efi size=1024
format quick fs=fat32 label="ESP"
assign letter=$L_ESP
create partition msr size=16
create partition primary size=$WindowsSizeMB
format quick fs=ntfs label="Windows"
assign letter=$L_WIN
create partition primary size=1024
format quick fs=ntfs label="WinRE"
set id="de94bba4-06d1-4d40-a16a-bfd50179d6ac"
gpt attributes=0x8000000000000001
assign letter=$L_RE
list partition
"@ | Set-Content -Encoding ASCII $dpCreate

    diskpart /s $dpCreate
    if ($LASTEXITCODE -ne 0) { throw "diskpart 创建/分区 VHDX 失败" }
    $VhdxAttached = $true

    Write-Host "[3/7] 挂载 GPD 官方 ISO ($GpdIso)..." -ForegroundColor Cyan
    $isoObj = Mount-DiskImage -ImagePath $GpdIso -PassThru
    $IsoMounted = $true
    $isoDrive = ($isoObj | Get-Volume).DriveLetter
    if (-not $isoDrive) { throw "无法获取已挂载 ISO 的盘符" }
    $WimDir = "${isoDrive}:\Images"
    if (-not (Test-Path "$WimDir\Install.wim")) {
        throw "ISO 中未找到 $WimDir\Install.wim"
    }

    Write-Host "[4/7] 以 SYSTEM 权限（同 WinPE，避免错误 1299）释放 GPD Windows 11 24H2 到 ${L_WIN}:\ （约 2~4 分钟）..." -ForegroundColor Cyan
    $DismCmd = Join-Path $MasterDir "run-dism-apply.cmd"
    $DismLog = Join-Path $MasterDir "dism-apply.log"
    $DismRc  = Join-Path $MasterDir "dism-apply.rc"
    Remove-Item -Force $DismLog, $DismRc -ErrorAction SilentlyContinue
    @"
@echo off
dism.exe /Apply-Image /ImageFile:"$WimDir\Install.wim" /Index:1 /ApplyDir:${L_WIN}:\ > "$DismLog" 2>&1
echo %ERRORLEVEL% > "$DismRc"
"@ | Set-Content -Encoding ASCII $DismCmd

    $TaskName = "PocketBoot-DismApply-Temp"
    $tAct = New-ScheduledTaskAction -Execute "cmd.exe" -Argument "/c `"$DismCmd`""
    $tPri = New-ScheduledTaskPrincipal -UserId "NT AUTHORITY\SYSTEM" -LogonType ServiceAccount -RunLevel Highest
    $tSet = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
    Register-ScheduledTask -TaskName $TaskName -Action $tAct -Principal $tPri -Settings $tSet -Force | Out-Null
    try {
        Start-ScheduledTask -TaskName $TaskName
        $lastPct = ""
        while (-not (Test-Path $DismRc)) {
            Start-Sleep -Seconds 2
            if (Test-Path $DismLog) {
                $txt = Get-Content -Raw -ErrorAction SilentlyContinue $DismLog
                if ($txt -match '(\d+\.\d+%)[^%]*$') {
                    if ($Matches[1] -ne $lastPct) {
                        $lastPct = $Matches[1]
                        Write-Host "  DISM 进度: $lastPct"
                    }
                }
            }
        }
    } finally {
        Unregister-ScheduledTask -TaskName $TaskName -Confirm:$false -ErrorAction SilentlyContinue
    }
    $rc = [int]((Get-Content $DismRc).Trim())
    if ($rc -ne 0) {
        Write-Host (Get-Content -Raw $DismLog) -ForegroundColor Red
        throw "DISM Apply-Image (SYSTEM) 失败，退出码: $rc"
    }
    Write-Host "  DISM 释放成功！" -ForegroundColor Green

    Write-Host "[5/7] 应用 GPD OEM 配置、简体中文区域、WinRE 与 UEFI 引导..." -ForegroundColor Cyan
    New-Item -ItemType Directory -Force "${L_WIN}:\Recovery\OEM\Backup", "${L_WIN}:\Windows\Panther", "${L_WIN}:\Users\Public\Desktop" | Out-Null
    if (Test-Path "$WimDir\unattend1.xml") {
        Copy-Item -Force "$WimDir\unattend1.xml" "${L_WIN}:\Recovery\OEM\Backup\unattend.xml"
        Copy-Item -Force "$WimDir\unattend1.xml" "${L_WIN}:\Windows\Panther\unattend-bak.xml"
    }
    foreach ($f in @("GPD_OEM.CMD", "HDMI_IN_Setup.msi")) {
        if (Test-Path "$WimDir\$f") { Copy-Item -Force "$WimDir\$f" "${L_WIN}:\Recovery\OEM\Backup\" }
    }
    if (Test-Path "$WimDir\SteamSetup.exe") {
        Copy-Item -Force "$WimDir\SteamSetup.exe" "${L_WIN}:\Users\Public\Desktop\"
    }
    foreach ($junk in @("${L_WIN}:\AMD", "${L_WIN}:\PrefLogs", "${L_WIN}:\.cache")) {
        if (Test-Path $junk) { Remove-Item -Recurse -Force $junk -ErrorAction SilentlyContinue }
    }
    & dism.exe "/image:${L_WIN}:\" /Set-AllIntl:zh-CN | Out-Null

    if (Test-Path "$WimDir\Winre.wim") {
        New-Item -ItemType Directory -Force "${L_RE}:\Recovery\WindowsRE" | Out-Null
        Copy-Item -Force "$WimDir\Winre.wim" "${L_RE}:\Recovery\WindowsRE\Winre.wim"
        & "${L_WIN}:\Windows\System32\Reagentc.exe" /setreimage /path "${L_RE}:\Recovery\WindowsRE" /target "${L_WIN}:\Windows" | Out-Null
    }

    & bcdboot.exe "${L_WIN}:\Windows" /s "${L_ESP}:" /f UEFI
    if ($LASTEXITCODE -ne 0) { throw "bcdboot 失败" }

    Write-Host "[6/7] 离线写入 UTC 时钟、关闭快速启动，并植入 PocketBoot + 手柄驱动 + Android 内核..." -ForegroundColor Cyan
    & reg.exe load HKLM\PB_OFFSYS "${L_WIN}:\Windows\System32\config\SYSTEM" | Out-Null
    $RegLoaded = $true
    & reg.exe add "HKLM\PB_OFFSYS\ControlSet001\Control\TimeZoneInformation" /v RealTimeIsUniversal /t REG_DWORD /d 1 /f | Out-Null
    & reg.exe add "HKLM\PB_OFFSYS\ControlSet001\Control\Session Manager\Power" /v HiberbootEnabled /t REG_DWORD /d 0 /f | Out-Null
    & reg.exe unload HKLM\PB_OFFSYS | Out-Null
    $RegLoaded = $false

    New-Item -ItemType Directory -Force "${L_ESP}:\EFI\pocketboot", "${L_ESP}:\EFI\Xbox360", "${L_ESP}:\android", "${L_WIN}:\PocketBootTools" | Out-Null
    Copy-Item -Recurse -Force "$Root\deploy\payload\esp\EFI\pocketboot\*" "${L_ESP}:\EFI\pocketboot\"
    if (Test-Path "$Root\deploy\payload\esp\EFI\Xbox360") {
        Copy-Item -Recurse -Force "$Root\deploy\payload\esp\EFI\Xbox360\*" "${L_ESP}:\EFI\Xbox360\"
    }
    if (Test-Path "$Root\deploy\payload\android\esp\android") {
        Copy-Item -Recurse -Force "$Root\deploy\payload\android\esp\android\*" "${L_ESP}:\android\"
    }
    Copy-Item -Recurse -Force "$Root\deploy\windows\*" "${L_WIN}:\PocketBootTools\"

    Write-Host "[7/7] 卸载 ISO 并分离 VHDX..." -ForegroundColor Cyan
} finally {
    if ($RegLoaded) {
        & reg.exe unload HKLM\PB_OFFSYS 2>$null | Out-Null
    }
    if ($VhdxAttached) {
        $dpDetach = Join-Path $env:TEMP "pb_master_detach.txt"
        @"
select vdisk file="$VhdxPath"
detach vdisk
"@ | Set-Content -Encoding ASCII $dpDetach
        diskpart /s $dpDetach | Out-Null
    }
    if ($IsoMounted) {
        Dismount-DiskImage -ImagePath $GpdIso -ErrorAction SilentlyContinue | Out-Null
    }
}

$SizeGB = [math]::Round((Get-Item $VhdxPath).Length / 1GB, 2)
Write-Host ""
Write-Host "阶段 1 完成！已生成: $VhdxPath (实际占用 $SizeGB GB)" -ForegroundColor Green
Write-Host "下一步（无需管理员权限）：运行 .\scripts\master-stage2-linux.ps1 在 QEMU 里写入 Android + Bazzite。" -ForegroundColor Cyan
