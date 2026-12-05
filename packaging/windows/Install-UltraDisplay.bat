@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0install_ultra_display.ps1" %*
exit /b %errorlevel%
