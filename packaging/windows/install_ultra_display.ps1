<#
.SYNOPSIS
Installs Ultra Display into %LOCALAPPDATA%\UltraDisplay with Desktop/Start Menu shortcuts
and optional Windows Firewall & Virtual Display Driver setup.
#>
[CmdletBinding()]
param(
    [switch]$InstallVdd,
    [switch]$Quiet
)

$ErrorActionPreference = "Stop"

$installDir = Join-Path $env:LOCALAPPDATA "UltraDisplay"
New-Item -ItemType Directory -Force -Path $installDir | Out-Null

$exeSrc = Join-Path $PSScriptRoot "ultra-desktop.exe"
if (-not (Test-Path $exeSrc)) {
    throw "Cannot find ultra-desktop.exe next to this installer script."
}

Copy-Item -Path $exeSrc -Destination (Join-Path $installDir "ultra-desktop.exe") -Force
if (Test-Path (Join-Path $PSScriptRoot "vdd")) {
    Copy-Item -Path (Join-Path $PSScriptRoot "vdd") -Destination (Join-Path $installDir "vdd") -Recurse -Force
}
if (Test-Path (Join-Path $PSScriptRoot "TESTING_GUIDE.md")) {
    Copy-Item -Path (Join-Path $PSScriptRoot "TESTING_GUIDE.md") -Destination (Join-Path $installDir "TESTING_GUIDE.md") -Force
}
Copy-Item -Path (Join-Path $PSScriptRoot "uninstall_ultra_display.ps1") -Destination (Join-Path $installDir "uninstall_ultra_display.ps1") -Force

$shell = New-Object -ComObject WScript.Shell
$desktopLink = Join-Path ([Environment]::GetFolderPath("Desktop")) "Ultra Display.lnk"
$startMenuDir = Join-Path ([Environment]::GetFolderPath("Programs")) "Ultra Display"
New-Item -ItemType Directory -Force -Path $startMenuDir | Out-Null
$startLink = Join-Path $startMenuDir "Ultra Display.lnk"

foreach ($lnkPath in @($desktopLink, $startLink)) {
    $sc = $shell.CreateShortcut($lnkPath)
    $sc.TargetPath = Join-Path $installDir "ultra-desktop.exe"
    $sc.WorkingDirectory = $installDir
    $sc.Description = "Ultra Display PC Host"
    $sc.Save()
}

Write-Host "Installed Ultra Display to: $installDir" -ForegroundColor Green

$isAdmin = ([Security.Principal.WindowsPrincipal] [Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if ($isAdmin) {
    netsh advfirewall firewall delete rule name="Ultra Display UDP" 2>$null | Out-Null
    netsh advfirewall firewall delete rule name="Ultra Display ADB TCP" 2>$null | Out-Null
    netsh advfirewall firewall add rule name="Ultra Display UDP" dir=in action=allow protocol=UDP localport=48789-48795 | Out-Null
    netsh advfirewall firewall add rule name="Ultra Display ADB TCP" dir=in action=allow protocol=TCP localport=48790-48795 | Out-Null
    Write-Host "Configured Windows Firewall rules for ports 48789-48795." -ForegroundColor Green
} else {
    Write-Host "Tip: When Windows asks for Firewall access on first launch, allow Private Networks so Wi-Fi/Hotspot connects." -ForegroundColor Cyan
}

if (-not $InstallVdd -and -not $Quiet) {
    $ans = Read-Host "Optional: Install Virtual Display Driver for Extend Mode without an HDMI dummy plug? (y/N)"
    if ($ans -match '^[yY]') { $InstallVdd = $true }
}

if ($InstallVdd) {
    $vddScript = Join-Path $installDir "vdd\install_vdd.ps1"
    if (Test-Path $vddScript) {
        $vddArgs = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", $vddScript)
        if ($Quiet) { $vddArgs += "-Quiet" }
        & powershell.exe @vddArgs
    }
}

if (-not $Quiet) {
    Write-Host ""
    Write-Host "Ultra Display installation complete! You can launch it from your Desktop shortcut." -ForegroundColor Green
    Read-Host "Press Enter to exit"
}
