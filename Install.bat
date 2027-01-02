@echo off
chcp 65001 >nul
setlocal

echo ============================================================================
echo  YZ Sammie roto 2 - One-Click Installer / 一键安装程序
echo ============================================================================
echo.

powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\install.ps1" -SetupWorker -Managed %*
set "EXIT_CODE=%ERRORLEVEL%"

echo.
if "%EXIT_CODE%"=="0" (
    echo [OK] Done / 执行完成。
) else (
    echo [ERROR] Installer exited with code %EXIT_CODE% / 安装未完成（退出码 %EXIT_CODE%）。
)
echo.
pause
exit /b %EXIT_CODE%
