@echo off
chcp 65001 >nul
setlocal

echo ============================================================================
echo  YZ Sammie roto 2 - Uninstaller / 卸载程序
echo ============================================================================
echo.

powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\uninstall.ps1" %*
set "EXIT_CODE=%ERRORLEVEL%"

echo.
if "%EXIT_CODE%"=="0" (
    echo [OK] Done / 卸载流程完成。
) else (
    echo [ERROR] Uninstaller exited with code %EXIT_CODE% / 卸载未完成（退出码 %EXIT_CODE%）。
)
echo.
pause
exit /b %EXIT_CODE%
