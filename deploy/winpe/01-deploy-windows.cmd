@echo off
setlocal enabledelayedexpansion
chcp 65001 >nul

title PocketBoot Scheme B - Stage 1: Windows 11 离线部署 (512GB 三系统布局)

echo ============================================================================
echo   PocketBoot 方案 B —— 阶段 1：Windows 11 无交互释放 (适配 512GB SSD)
echo   布局：1GB ESP + 16MB MSR + 128GB Windows + 1GB WinRE + 剩余空间留空
echo   剩余约 345 GiB 留给阶段 2 的 Android (48GB) 与 Bazzite/SteamOS (~296GB)
echo ============================================================================
echo.

set "SCRIPT_DIR=%~dp0"
for %%I in ("%SCRIPT_DIR%..") do set "DEPLOY_ROOT=%%~fI"

REM 1. 自动查找 GPD Install.wim
set "WIM_DIR="
if exist "%DEPLOY_ROOT%\payload\windows\Install.wim" (
    set "WIM_DIR=%DEPLOY_ROOT%\payload\windows"
) else (
    for %%D in (C D E F G H I J K L M N O P Q R S T U V W X Y Z) do (
        if exist "%%D:\Images\Install.wim" set "WIM_DIR=%%D:\Images"
        if exist "%%D:\PocketBootDeploy\payload\windows\Install.wim" set "WIM_DIR=%%D:\PocketBootDeploy\payload\windows"
    )
)

if "%WIM_DIR%"=="" (
    echo [错误] 未找到 Install.wim！
    echo 请先用 scripts\prepare-deploy-kit.ps1 打包部署盘，或在 WinPE 中挂载 GPD ISO。
    pause
    exit /b 1
)
echo [信息] 找到 Windows 镜像目录：%WIM_DIR%

REM 2. 列出本机磁盘并确认目标磁盘编号
echo.
echo 当前检测到的物理磁盘列表：
echo list disk | diskpart
echo.
set "TARGET_DISK="
set /p "TARGET_DISK=请输入要安装到的【内置 SSD 磁盘编号】(例如 0，务必看清容量勿选成 U 盘): "
if "%TARGET_DISK%"=="" (
    echo [取消] 未输入磁盘编号。
    exit /b 1
)

set "WIN_SIZE_MB=131072"
set /p "WIN_SIZE_IN=Windows C 盘大小 (MB，默认 131072 即 128GB，直接回车使用默认): "
if not "%WIN_SIZE_IN%"=="" set "WIN_SIZE_MB=%WIN_SIZE_IN%"

echo.
echo [警告] 即将清空磁盘 %TARGET_DISK% 并写入以下 GPT 分区：
echo   - 分区 1: ESP (1024 MB, FAT32, 盘符 S:)
echo   - 分区 2: MSR (16 MB)
echo   - 分区 3: Windows (%WIN_SIZE_MB% MB, NTFS, 盘符 W:)
echo   - 分区 4: WinRE (1024 MB, NTFS, 盘符 R:)
echo   - 其余全部保持未分配（供 Android + Bazzite 使用）
echo.
set "CONFIRM="
set /p "CONFIRM=确认继续请输入大写 YES: "
if not "%CONFIRM%"=="YES" (
    echo [取消] 未确认操作，磁盘未被修改。
    exit /b 1
)

REM 3. 生成并执行 diskpart 脚本
set "DP_FILE=%TEMP%\pb_part.txt"
(
    echo select disk %TARGET_DISK%
    echo clean
    echo convert gpt
    echo create partition efi size=1024
    echo format quick fs=fat32 label="ESP"
    echo assign letter=S
    echo create partition msr size=16
    echo create partition primary size=%WIN_SIZE_MB%
    echo format quick fs=ntfs label="Windows"
    echo assign letter=W
    echo create partition primary size=1024
    echo format quick fs=ntfs label="WinRE"
    echo set id="de94bba4-06d1-4d40-a16a-bfd50179d6ac"
    echo gpt attributes=0x8000000000000001
    echo assign letter=R
    echo list partition
) > "%DP_FILE%"

echo.
echo [1/6] 正在分区与格式化磁盘 %TARGET_DISK% ...
diskpart /s "%DP_FILE%"
if errorlevel 1 (
    echo [错误] diskpart 执行失败！
    pause
    exit /b 1
)

REM 4. DISM 释放 GPD 原厂 Install.wim
echo.
echo [2/6] 正在通过 DISM 释放 Windows 11 镜像到 W:\ （约需 2~5 分钟）...
dism /Apply-Image /ImageFile:"%WIM_DIR%\Install.wim" /Index:1 /ApplyDir:W:\
if errorlevel 1 (
    echo [错误] DISM 释放 Install.wim 失败！
    pause
    exit /b 1
)

REM 5. 复制 GPD 原厂释放后文件并设置简体中文（复刻 GPD ReleaseAfter.cmd）
echo.
echo [3/6] 正在应用 GPD 原厂 OEM 配置与区域设置 (zh-CN)...
if not exist "W:\Recovery\OEM\Backup" mkdir "W:\Recovery\OEM\Backup"
if not exist "W:\Windows\Panther" mkdir "W:\Windows\Panther"
if exist "%WIM_DIR%\unattend1.xml" copy /y "%WIM_DIR%\unattend1.xml" "W:\Recovery\OEM\Backup\unattend.xml" >nul
if exist "%WIM_DIR%\unattend1.xml" copy /y "%WIM_DIR%\unattend1.xml" "W:\Windows\Panther\unattend-bak.xml" >nul
if exist "%WIM_DIR%\GPD_OEM.CMD" copy /y "%WIM_DIR%\GPD_OEM.CMD" "W:\Recovery\OEM\Backup\" >nul
if exist "%WIM_DIR%\HDMI_IN_Setup.msi" copy /y "%WIM_DIR%\HDMI_IN_Setup.msi" "W:\Recovery\OEM\Backup\" >nul
if exist "%WIM_DIR%\SteamSetup.exe" copy /y "%WIM_DIR%\SteamSetup.exe" "W:\Users\Public\Desktop\" >nul
if exist "W:\AMD" rd /s /q "W:\AMD"
if exist "W:\PrefLogs" rd /s /q "W:\PrefLogs"
dism /image:W:\ /Set-AllIntl:zh-CN

REM 6. 配置 WinRE 与 Windows UEFI 引导
echo.
echo [4/6] 正在配置 WinRE 与 UEFI 引导 (bcdboot)...
if exist "%WIM_DIR%\Winre.wim" (
    if not exist "R:\Recovery\WindowsRE" mkdir "R:\Recovery\WindowsRE"
    copy /y "%WIM_DIR%\Winre.wim" "R:\Recovery\WindowsRE\Winre.wim" >nul
    W:\Windows\System32\Reagentc.exe /setreimage /path R:\Recovery\WindowsRE /target W:\Windows
)
bcdboot W:\Windows /s S: /f UEFI
if errorlevel 1 (
    echo [错误] bcdboot 写入引导失败！
    pause
    exit /b 1
)

REM 7. 离线修改注册表：硬件时钟使用 UTC + 关闭快速启动（避免三系统时间差 8 小时与 NTFS 锁死）
echo.
echo [5/6] 正在离线写入多系统兼容注册表 (UTC 时钟 + 关闭快速启动)...
reg load HKLM\OFFSYS W:\Windows\System32\config\SYSTEM
if not errorlevel 1 (
    reg add "HKLM\OFFSYS\ControlSet001\Control\TimeZoneInformation" /v RealTimeIsUniversal /t REG_DWORD /d 1 /f >nul
    reg add "HKLM\OFFSYS\ControlSet001\Control\Session Manager\Power" /v HiberbootEnabled /t REG_DWORD /d 0 /f >nul
    reg unload HKLM\OFFSYS
)

REM 8. 预置 PocketBoot、手柄驱动、Android 内核到 ESP，并拷贝 Windows 辅助脚本到 C:\PocketBootTools
echo.
echo [6/6] 正在部署 PocketBoot 到 ESP 并拷贝配套脚本到 W:\PocketBootTools ...
if exist "%DEPLOY_ROOT%\payload\esp\EFI\pocketboot" (
    xcopy /e /i /y "%DEPLOY_ROOT%\payload\esp\EFI\pocketboot" "S:\EFI\pocketboot" >nul
)
if exist "%DEPLOY_ROOT%\payload\esp\EFI\Xbox360" (
    xcopy /e /i /y "%DEPLOY_ROOT%\payload\esp\EFI\Xbox360" "S:\EFI\Xbox360" >nul
)
if exist "%DEPLOY_ROOT%\payload\android\esp\android" (
    xcopy /e /i /y "%DEPLOY_ROOT%\payload\android\esp\android" "S:\android" >nul
)
if exist "%DEPLOY_ROOT%\windows" (
    xcopy /e /i /y "%DEPLOY_ROOT%\windows" "W:\PocketBootTools" >nul
)

echo.
echo ============================================================================
echo   阶段 1 完成！
echo   下一步：
echo     1. 重启进入一次 Windows 完成首次开机 OOBE（可跳过联网）。
echo     2. 进桌面后，用管理员 PowerShell 运行 C:\PocketBootTools\install-bootorder-guard.ps1
echo     3. 再用 Bazzite Live U 盘启动，进入阶段 2（安装 Android + Bazzite + 置顶 PocketBoot）。
echo ============================================================================
pause
exit /b 0
