@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0install_vdd.ps1" %*
exit /b %errorlevel%
