<#
.SYNOPSIS
    移除 Linux/Android (ext4/btrfs) 分区在 Windows 下被误分配的盘符，避免弹出“需要格式化”提示。
.NOTES
    需以管理员身份运行。适用于内置 SSD 上的 ANDROID/BAZZITE 分区以及 TF 卡上的 STEAM_TF (ext4) 分区。
#>
#Requires -RunAsAdministrator

$ErrorActionPreference = "Stop"

# 查找已分配盘符但文件系统无法被 Windows 识别（RAW / 空）的分区
$RawParts = Get-Partition | Where-Object { $_.DriveLetter } | ForEach-Object {
    $vol = Get-Volume -Partition $_ -ErrorAction SilentlyContinue
    if (-not $vol -or [string]::IsNullOrWhiteSpace($vol.FileSystem) -or $vol.FileSystem -eq "RAW") {
        $_
    }
}

if (-not $RawParts) {
    Write-Host "未发现被分配盘符的 Linux/Android (RAW) 分区，无需处理。" -ForegroundColor Green
    exit 0
}

foreach ($p in $RawParts) {
    $dl = $p.DriveLetter
    $gb = [math]::Round($p.Size / 1GB, 1)
    Write-Host "移除 Disk $($p.DiskNumber) Partition $($p.PartitionNumber) (${gb} GB, RAW) 的盘符 ${dl}: ..." -ForegroundColor Yellow
    Remove-PartitionAccessPath -DiskNumber $p.DiskNumber -PartitionNumber $p.PartitionNumber -AccessPath "${dl}:\"
}
Write-Host "完成！以后 Windows 不会再提示格式化这些 Linux/Android 分区。" -ForegroundColor Green
