<#
.SYNOPSIS
Packages Windows x64, Windows ARM64, and Android signed APK release artifacts into dist\.
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
Add-Type -AssemblyName System.IO.Compression.FileSystem

$repoRoot = Split-Path -Parent (Split-Path -Parent $PSCommandPath)
$winRoot = Join-Path $repoRoot "windows"
$androidRoot = Join-Path $repoRoot "android"
$distDir = Join-Path $repoRoot "dist"

if (-not $SkipBuild) {
    Write-Host "Building Windows x64 release binary..."
    & cargo build --manifest-path (Join-Path $winRoot "Cargo.toml") --release --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw "Windows x64 release build failed" }

    Write-Host "Building Windows ARM64 release binary..."
    & cargo build --manifest-path (Join-Path $winRoot "Cargo.toml") --release --target aarch64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw "Windows ARM64 release build failed" }

    Write-Host "Building Android signed release APK..."
    Push-Location $androidRoot
    try {
        & .\gradlew.bat assembleRelease --no-daemon --offline
        if ($LASTEXITCODE -ne 0) { throw "Android release build failed" }
    } finally {
        Pop-Location
    }
}

New-Item -ItemType Directory -Force -Path $distDir | Out-Null

function Stage-WindowsPackage($archName, $rustTarget, $zipName) {
    $exePath = Join-Path $winRoot "target\$rustTarget\release\ultra-desktop.exe"
    if (-not (Test-Path $exePath)) {
        throw "Missing built binary: $exePath"
    }

    $stageDir = Join-Path ([System.IO.Path]::GetTempPath()) "UltraDisplay-stage-$archName"
    if (Test-Path $stageDir) { Remove-Item $stageDir -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

    Copy-Item $exePath -Destination (Join-Path $stageDir "ultra-desktop.exe") -Force
    Copy-Item (Join-Path $repoRoot "packaging\windows\Install-UltraDisplay.bat") -Destination $stageDir -Force
    Copy-Item (Join-Path $repoRoot "packaging\windows\install_ultra_display.ps1") -Destination $stageDir -Force
    Copy-Item (Join-Path $repoRoot "packaging\windows\uninstall_ultra_display.ps1") -Destination $stageDir -Force

    $guidePath = Join-Path $repoRoot "docs\TESTING_GUIDE.md"
    if (Test-Path $guidePath) {
        Copy-Item $guidePath -Destination (Join-Path $stageDir "TESTING_GUIDE.md") -Force
    }

    Copy-Item (Join-Path $repoRoot "packaging\vdd") -Destination (Join-Path $stageDir "vdd") -Recurse -Force

    $zipPath = Join-Path $distDir $zipName
    if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
    [System.IO.Compression.ZipFile]::CreateFromDirectory(
        $stageDir,
        $zipPath,
        [System.IO.Compression.CompressionLevel]::Optimal,
        $false
    )
    Write-Host "Packaged $zipPath" -ForegroundColor Green
}

Stage-WindowsPackage -archName "x64" -rustTarget "x86_64-pc-windows-msvc" -zipName "UltraDisplay-Windows-x64.zip"
Stage-WindowsPackage -archName "arm64" -rustTarget "aarch64-pc-windows-msvc" -zipName "UltraDisplay-Windows-ARM64.zip"

$apkSrc = Join-Path $androidRoot "app\build\outputs\apk\release\app-release.apk"
if (-not (Test-Path $apkSrc)) {
    throw "Missing Android release APK: $apkSrc"
}
$apkDest = Join-Path $distDir "UltraDisplay-Android-v0.1.0.apk"
Copy-Item $apkSrc -Destination $apkDest -Force
Write-Host "Packaged $apkDest" -ForegroundColor Green

$iscc = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
if (-not $iscc -and (Test-Path "C:\Program Files (x86)\Inno Setup 6\ISCC.exe")) {
    $iscc = Get-Item "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
}
if ($iscc) {
    $isccPath = if ($iscc.Source) { $iscc.Source } else { $iscc.FullName }
    $issFile = Join-Path $repoRoot "packaging\windows\UltraDisplay.iss"
    & $isccPath "/DArch=x64" $issFile
    & $isccPath "/DArch=arm64" $issFile
}

Write-Host ""
Write-Host "All ready-to-test packages are in: $distDir" -ForegroundColor Cyan
