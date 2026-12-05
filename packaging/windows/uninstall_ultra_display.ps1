<#
.SYNOPSIS
Removes Ultra Display shortcuts, program files, and firewall rules.
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "SilentlyContinue"
$installDir = Join-Path $env:LOCALAPPDATA "UltraDisplay"
$desktopLink = Join-Path ([Environment]::GetFolderPath("Desktop")) "Ultra Display.lnk"
$startMenuDir = Join-Path ([Environment]::GetFolderPath("Programs")) "Ultra Display"

if (Test-Path $desktopLink) { Remove-Item $desktopLink -Force }
if (Test-Path $startMenuDir) { Remove-Item $startMenuDir -Recurse -Force }
if (Test-Path $installDir) { Remove-Item $installDir -Recurse -Force }

$isAdmin = ([Security.Principal.WindowsPrincipal] [Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if ($isAdmin) {
    netsh advfirewall firewall delete rule name="Ultra Display UDP" 2>$null | Out-Null
    netsh advfirewall firewall delete rule name="Ultra Display ADB TCP" 2>$null | Out-Null
}

Write-Host "Ultra Display uninstalled cleanly."
