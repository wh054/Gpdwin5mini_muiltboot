<#
.SYNOPSIS
    注册开机计划任务：防止 Windows 更新覆盖 UEFI BootOrder，始终让 PocketBoot 排在第一位。
.NOTES
    需以管理员身份运行一次。
#>
#Requires -RunAsAdministrator

$ErrorActionPreference = "Stop"

$GuardScriptDir = "C:\PocketBootTools"
$GuardRunner = Join-Path $GuardScriptDir "ensure-pocketboot-first.ps1"
New-Item -ItemType Directory -Force $GuardScriptDir | Out-Null

$RunnerCode = @'
$ErrorActionPreference = "SilentlyContinue"
$out = bcdedit /enum firmware | Out-String
$blocks = $out -split "(\r?\n){2,}"
$pbGuid = $null
foreach ($b in $blocks) {
    if ($b -match "\\EFI\\pocketboot\\pocketboot\.efi") {
        if ($b -match "(\{[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\})") {
            $pbGuid = $Matches[1]
            break
        }
    }
}
if ($pbGuid) {
    bcdedit /set "{fwbootmgr}" displayorder $pbGuid /addfirst | Out-Null
}
'@

Set-Content -Encoding UTF8 -Path $GuardRunner -Value $RunnerCode

# 立即执行一次
& powershell.exe -NoProfile -ExecutionPolicy Bypass -File $GuardRunner

# 同时关闭休眠以彻底禁用快速启动，保护共享磁盘/NTFS
powercfg /h off | Out-Null

# 注册开机自启计划任务（SYSTEM 权限）
$TaskName = "PocketBoot-KeepBootOrderFirst"
$Action = New-ScheduledTaskAction -Execute "powershell.exe" -Argument "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$GuardRunner`""
$Trigger = New-ScheduledTaskTrigger -AtStartup
$Principal = New-ScheduledTaskPrincipal -UserId "NT AUTHORITY\SYSTEM" -LogonType ServiceAccount -RunLevel Highest
$Settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries

Register-ScheduledTask -TaskName $TaskName -Action $Action -Trigger $Trigger -Principal $Principal -Settings $Settings -Force | Out-Null
Write-Host "已注册计划任务 [$TaskName] 并关闭快速启动。" -ForegroundColor Green
