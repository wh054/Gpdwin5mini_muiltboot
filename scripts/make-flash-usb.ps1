<#
.SYNOPSIS
    免 Ventoy 一键制作 GPD 掌机单步直刷 U 盘（适配 32GB 及以上 USB 盘）。
    划分 2 个 GPT 分区：
      - 分区 1 (2GB FAT32, 卷标 RESCUE1303)：原生 UEFI 启动 SystemRescue 13.03（含 EFI\boot\bootx64.efi）
      - 分区 2 (剩余 exFAT, 卷标 PB_IMAGE) ：存放 gpd512g-3os.img.zst (21.98GB) + SHA256 + 刷机/TF卡脚本
.NOTES
    需以管理员身份运行 PowerShell：
      .\scripts\make-flash-usb.ps1 -DiskNumber 2
#>
#Requires -RunAsAdministrator
param(
    [int]$DiskNumber = -1
)

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
$RescueIso = Join-Path $Root "deploy\downloads\systemrescue-13.03-amd64.iso"
$ImgZst = Join-Path $Root "build\master\gpd512g-3os.img.zst"
$ImgSha = "$ImgZst.sha256"
$FlashSh = Join-Path $Root "deploy\flash\flash-to-ssd.sh"
$TfSh = Join-Path $Root "deploy\linux\04-setup-tf-card.sh"

foreach ($f in @($RescueIso, $ImgZst, $ImgSha, $FlashSh, $TfSh)) {
    if (-not (Test-Path -LiteralPath $f)) { throw "缺少必需文件：$f" }
}

$SevenZip = @(
    "C:\Program Files\7-Zip\7z.exe",
    (Get-Command 7z -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -ErrorAction SilentlyContinue)
) | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
if (-not $SevenZip) { throw "未找到 7-Zip (7z.exe)" }

# 1. 严格定位并校验目标 USB 物理磁盘
if ($DiskNumber -lt 0) {
    $usbDisks = @(Get-Disk -ErrorAction Stop | Where-Object { $_.BusType -eq "USB" -and $_.Size -gt 0 })
    if ($usbDisks.Count -eq 1) {
        $DiskNumber = $usbDisks[0].Number
    } else {
        Write-Host "当前系统 USB 磁盘列表：" -ForegroundColor Yellow
        Get-Disk | Where-Object { $_.BusType -eq "USB" } | Format-Table Number, FriendlyName, PartitionStyle, @{N='SizeGB';E={[math]::Round($_.Size/1GB,2)}} -AutoSize
        throw "请显式传入 -DiskNumber <编号> 指定目标 U 盘。"
    }
}

$disk = Get-Disk -Number $DiskNumber -ErrorAction Stop
$sizeGB = [math]::Round($disk.Size / 1GB, 2)
$imgBytes = (Get-Item -LiteralPath $ImgZst).Length
$needGB = [math]::Ceiling(($imgBytes / 1GB) + 3.0)

if ($disk.BusType -ne "USB") {
    throw "安全拦截：Disk $($disk.Number) ($($disk.FriendlyName)) 的总线类型是 $($disk.BusType) 而非 USB，拒绝操作！"
}
if ($disk.IsSystem -or $disk.IsBoot) {
    throw "安全拦截：Disk $($disk.Number) 是系统/启动盘，拒绝操作！"
}
if ($disk.IsReadOnly) {
    throw "Disk $($disk.Number) 为只读状态，无法写入。"
}
if ($disk.OperationalStatus -ne "Online") {
    throw "Disk $($disk.Number) 当前状态为 $($disk.OperationalStatus)，不是 Online。"
}
if ($sizeGB -lt $needGB) {
    throw "U 盘容量不足（当前 $sizeGB GB，至少需要 $needGB GB）。"
}

Write-Host "============================================================================" -ForegroundColor Cyan
Write-Host "  免 Ventoy 制作 PocketBoot 单步直刷 U 盘" -ForegroundColor Cyan
Write-Host "  目标设备：Disk $($disk.Number) | $($disk.FriendlyName) | BusType=$($disk.BusType) | ${sizeGB} GB | 当前分区表=$($disk.PartitionStyle)"
$curParts = @(Get-Partition -DiskNumber $disk.Number -ErrorAction SilentlyContinue)
if ($curParts.Count -gt 0) {
    Write-Host "  现有分区："
    $curParts | ForEach-Object { Write-Host ("    Partition {0}: {1}: ({2} GB)" -f $_.PartitionNumber, $_.DriveLetter, [math]::Round($_.Size/1GB,2)) }
} else {
    Write-Host "  现有分区：（空，无分区）"
}
Write-Host "  将写入方案："
Write-Host "    - 分区 1 (2 GB FAT32, RESCUE1303)：原生 UEFI 启动 SystemRescue 13.03"
Write-Host "    - 分区 2 (剩余 exFAT, PB_IMAGE)  ：gpd512g-3os.img.zst ($([math]::Round($imgBytes/1GB,2)) GB) + 校验与脚本"
Write-Host "============================================================================" -ForegroundColor Cyan

$confirm = Read-Host "确认清空 Disk $($disk.Number) ($($disk.FriendlyName)) 并写入？请输入精确大写 YES"
if ($confirm -cne "YES") {
    Write-Host "已取消（必须输入精确大写 YES）。" -ForegroundColor Yellow
    exit 1
}

# 2. 按当前真实状态机处理清空与 GPT 初始化（所有 CIM 命令显式 -ErrorAction Stop）
Write-Host "[1/4] 正在准备 Disk $($disk.Number) 的 GPT 分区表..." -ForegroundColor Cyan
$disk = Get-Disk -Number $DiskNumber -ErrorAction Stop
$existingParts = @(Get-Partition -DiskNumber $DiskNumber -ErrorAction SilentlyContinue)

if ($disk.PartitionStyle -ne "RAW") {
    if ($existingParts.Count -gt 0 -or $disk.PartitionStyle -ne "GPT") {
        Clear-Disk -Number $DiskNumber -RemoveData -RemoveOEM -Confirm:$false -ErrorAction Stop
        Update-HostStorageCache -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 1
        $disk = Get-Disk -Number $DiskNumber -ErrorAction Stop
    }
}
if ($disk.PartitionStyle -eq "RAW") {
    Initialize-Disk -Number $DiskNumber -PartitionStyle GPT -Confirm:$false -ErrorAction Stop | Out-Null
    Update-HostStorageCache -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 1
}

# 确认此时磁盘为 GPT 且无任何分区
$disk = Get-Disk -Number $DiskNumber -ErrorAction Stop
if ($disk.PartitionStyle -ne "GPT") {
    throw "初始化失败：Disk $DiskNumber 分区表仍为 $($disk.PartitionStyle)。"
}

# 3. 创建两个分区并由 Windows 自动分配保证不冲突的空闲盘符（彻底避开 X:/Z: 等映射盘冲突）
Write-Host "[2/4] 正在创建并格式化分区 1 (FAT32 RESCUE1303) 与分区 2 (exFAT PB_IMAGE)..." -ForegroundColor Cyan
$p1 = New-Partition -DiskNumber $DiskNumber -Size 2GB -AssignDriveLetter -ErrorAction Stop
if (-not $p1 -or -not $p1.DriveLetter) {
    Start-Sleep -Seconds 1
    $p1 = Get-Partition -DiskNumber $DiskNumber -PartitionNumber $p1.PartitionNumber -ErrorAction Stop
}
if (-not $p1.DriveLetter) { throw "分区 1 未成功分配盘符。" }
$L_BOOT = [string]$p1.DriveLetter
Format-Volume -Partition $p1 -FileSystem FAT32 -NewFileSystemLabel "RESCUE1303" -Confirm:$false -ErrorAction Stop | Out-Null

$p2 = New-Partition -DiskNumber $DiskNumber -UseMaximumSize -AssignDriveLetter -ErrorAction Stop
if (-not $p2 -or -not $p2.DriveLetter) {
    Start-Sleep -Seconds 1
    $p2 = Get-Partition -DiskNumber $DiskNumber -PartitionNumber $p2.PartitionNumber -ErrorAction Stop
}
if (-not $p2.DriveLetter) { throw "分区 2 未成功分配盘符。" }
$L_DATA = [string]$p2.DriveLetter
Format-Volume -Partition $p2 -FileSystem exFAT -NewFileSystemLabel "PB_IMAGE" -Confirm:$false -ErrorAction Stop | Out-Null

Write-Host "  分区就绪：启动区 = ${L_BOOT}: (RESCUE1303, 2 GB FAT32) | 镜像区 = ${L_DATA}: (PB_IMAGE, $([math]::Round($p2.Size/1GB,2)) GB exFAT)" -ForegroundColor Green

# 校验镜像区剩余空间足够容纳 22GB 镜像
$dataFree = (Get-Volume -DriveLetter $L_DATA -ErrorAction Stop).SizeRemaining
if ($dataFree -lt ($imgBytes + 64MB)) {
    throw "镜像区 ${L_DATA}: 可用空间不足（可用 $([math]::Round($dataFree/1GB,2)) GB，需要 $([math]::Round($imgBytes/1GB,2)) GB）。"
}

# 4. 解压 SystemRescue 13.03 到启动区（排除虚拟 [BOOT] 目录）
Write-Host "[3/4] 正在解压 SystemRescue 13.03 原生 UEFI 启动文件到 ${L_BOOT}:\ ..." -ForegroundColor Cyan
& $SevenZip x -y "-x![BOOT]" "-o${L_BOOT}:\" $RescueIso | Select-Object -Last 6
if ($LASTEXITCODE -ne 0) { throw "7z 解压 SystemRescue ISO 失败 (exit=$LASTEXITCODE)" }
if (-not (Test-Path -LiteralPath "${L_BOOT}:\EFI\boot\bootx64.efi")) {
    throw "校验失败：未在 ${L_BOOT}:\ 找到 EFI\boot\bootx64.efi！"
}

New-Item -ItemType Directory -Force "${L_BOOT}:\sysrescue.d" | Out-Null
@"
---
global:
    nofirewall: true
    rootpass: "pocketboot"
"@ | Set-Content -Encoding ASCII "${L_BOOT}:\sysrescue.d\200-pocketboot.yaml"

# 5. 复制 22 GB 整盘镜像与脚本到镜像区并核对字节大小
Write-Host "[4/4] 正在复制整盘镜像与脚本到 ${L_DATA}:\ （视 U 盘写入速度约需 3~10 分钟）..." -ForegroundColor Cyan
Copy-Item -Force -LiteralPath $FlashSh -Destination "${L_DATA}:\flash-to-ssd.sh"
Copy-Item -Force -LiteralPath $TfSh -Destination "${L_DATA}:\04-setup-tf-card.sh"
Copy-Item -Force -LiteralPath $ImgSha -Destination "${L_DATA}:\gpd512g-3os.img.zst.sha256"

& robocopy (Split-Path $ImgZst) "${L_DATA}:\" (Split-Path -Leaf $ImgZst) /J /ETA
if ($LASTEXITCODE -ge 8) { throw "robocopy 复制镜像失败 (exit=$LASTEXITCODE)" }

$dstImg = Get-Item -LiteralPath "${L_DATA}:\gpd512g-3os.img.zst" -ErrorAction Stop
if ($dstImg.Length -ne $imgBytes) {
    throw "写入完整性校验失败：目标文件大小 ($($dstImg.Length)) 与源文件 ($imgBytes) 不一致！"
}

Write-Host ""
Write-Host "============================================================================" -ForegroundColor Green
Write-Host "  免 Ventoy 直刷 U 盘制作并校验完成！" -ForegroundColor Green
Write-Host "  启动区：${L_BOOT}:\ (RESCUE1303, 含 EFI\boot\bootx64.efi)"
Write-Host "  镜像区：${L_DATA}:\ (PB_IMAGE, gpd512g-3os.img.zst = $($dstImg.Length) 字节校验通过)"
Write-Host "  上 GPD 掌机操作步骤："
Write-Host "    1. BIOS 关闭 Secure Boot，开机按 F7 选 U 盘启动 -> 直接进入 SystemRescue 13.03"
Write-Host "    2. 在终端运行这两行即可全自动刷入 512G SSD 并置顶 PocketBoot："
Write-Host "         mkdir -p /mnt/usb && mount LABEL=PB_IMAGE /mnt/usb" -ForegroundColor Cyan
Write-Host "         bash /mnt/usb/flash-to-ssd.sh /dev/nvme0n1 /mnt/usb/gpd512g-3os.img.zst" -ForegroundColor Cyan
Write-Host "============================================================================" -ForegroundColor Green
