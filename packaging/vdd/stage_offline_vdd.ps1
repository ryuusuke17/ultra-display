<#
.SYNOPSIS
Downloads the latest official signed VirtualDrivers/Virtual-Display-Driver
release packages for x64 and ARM64 so Ultra Display installers bundle them offline.
#>
[CmdletBinding()]
param(
    [string]$OutDir = ""
)

$ErrorActionPreference = "Stop"
if (-not $OutDir) { $OutDir = Join-Path $PSScriptRoot "offline" }
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$apiUrl = "https://api.github.com/repos/VirtualDrivers/Virtual-Display-Driver/releases/latest"
Write-Host "Fetching latest Virtual Display Driver release metadata from GitHub..."
$release = Invoke-RestMethod -Uri $apiUrl -Headers @{ "User-Agent" = "UltraDisplay-Packager" }

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$x64Dir = Join-Path $OutDir "x64"
$arm64Dir = Join-Path $OutDir "arm64"
New-Item -ItemType Directory -Force -Path $x64Dir, $arm64Dir | Out-Null

$assets = $release.assets | Where-Object { $_.name -match '\.(zip|exe|msi)$' }
if (-not $assets) {
    throw "No downloadable archive or installer assets found in latest VDD release."
}

$x64Asset = $assets | Where-Object { $_.name -match 'x64' -and $_.name -match 'driver|vdd|zip' } | Select-Object -First 1
if (-not $x64Asset) { $x64Asset = $assets | Where-Object { $_.name -notmatch 'arm64' } | Select-Object -First 1 }
$arm64Asset = $assets | Where-Object { $_.name -match 'arm64' } | Select-Object -First 1

function Stage-Asset($asset, $destDir, $label) {
    if (-not $asset) {
        Write-Warning "No matching $label asset found; skipping."
        return
    }
    $localFile = Join-Path $OutDir $asset.name
    Write-Host "Downloading $label ($($asset.name))..."
    Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $localFile -Headers @{ "User-Agent" = "UltraDisplay-Packager" }
    if ($asset.name -match '\.zip$') {
        Expand-Archive -Path $localFile -DestinationPath $destDir -Force
        Remove-Item -Path $localFile -Force
    } else {
        Copy-Item -Path $localFile -Destination (Join-Path $destDir $asset.name) -Force
        Remove-Item -Path $localFile -Force
    }
    Write-Host "Staged $label offline driver in $destDir"
}

Stage-Asset -asset $x64Asset -destDir $x64Dir -label "x64"
Stage-Asset -asset $arm64Asset -destDir $arm64Dir -label "ARM64"
Write-Host "Done! Re-run packaging\build_release.ps1 to include these offline driver files."
