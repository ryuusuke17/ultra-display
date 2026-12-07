<#
.SYNOPSIS
Installs the optional Virtual Display Driver from offline-bundled files for Extend Mode.
Self-elevates to Administrator when needed.

.PARAMETER UseWinget
Install VirtualDrivers.Virtual-Display-Driver with winget instead of the offline package.

.NOTES
Exit codes:
  0  Installed (or nothing to do)
  1  Installation failed (see C:\VirtualDisplayDriver\install.log)
  3  Not attempted: Windows on ARM64 with Secure Boot only loads Microsoft-signed display
     drivers, and this driver is not Microsoft-signed (pnputil would fail with 0x800B0109).
  4  Installed, but Windows needs a restart before the virtual display can start.
#>
[CmdletBinding()]
param(
    [switch]$Quiet,
    [switch]$UseWinget
)

$ErrorActionPreference = "Stop"
$ExitBlockedByPolicy = 3
$ExitRebootRequired = 4

# A 32-bit PowerShell on 64-bit Windows (e.g. launched by a 32-bit installer) cannot install
# drivers: pnputil is redirected and UpdateDriverForPlugAndPlayDevices fails with ERROR_IN_WOW64.
# Re-run this script in the native 64-bit PowerShell.
if ([Environment]::Is64BitOperatingSystem -and -not [Environment]::Is64BitProcess) {
    $native = Join-Path $env:WINDIR "Sysnative\WindowsPowerShell\v1.0\powershell.exe"
    if (Test-Path $native) {
        $relaunch = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", $PSCommandPath)
        if ($Quiet) { $relaunch += "-Quiet" }
        if ($UseWinget) { $relaunch += "-UseWinget" }
        & $native @relaunch
        exit $LASTEXITCODE
    }
}

function Test-SecureBootOn {
    try {
        $v = Get-ItemPropertyValue -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\SecureBoot\State' -Name 'UEFISecureBootEnabled' -ErrorAction Stop
        return ($v -eq 1)
    } catch {
        return $false
    }
}

function Test-NativeArm64 {
    # PROCESSOR_ARCHITEW6432 is set when an x64 PowerShell runs emulated on ARM64.
    return ($env:PROCESSOR_ARCHITECTURE -eq "ARM64" -or $env:PROCESSOR_ARCHITEW6432 -eq "ARM64")
}

# Fail fast, before elevation or any system change, where Windows will certainly refuse the driver.
if ((Test-NativeArm64) -and (Test-SecureBootOn)) {
    Write-Host "This PC runs Windows on ARM64 with Secure Boot enabled." -ForegroundColor Yellow
    Write-Host "Windows only loads Microsoft-signed (WHQL / attested) display drivers here. The bundled"
    Write-Host "Virtual Display Driver is signed by SignPath Foundation, so Windows rejects it (0x800B0109)."
    Write-Host ""
    Write-Host "Extend Mode on this PC works with a physical second monitor or an HDMI / USB-C dummy plug."
    Write-Host "Without one, Ultra Display falls back to Mirror Mode. Nothing was changed on this PC."
    if (-not $Quiet) { Read-Host "Press Enter to close" | Out-Null }
    exit $ExitBlockedByPolicy
}

function Test-IsAdmin {
    $id = [Security.Principal.WindowsIdentity]::GetCurrent()
    $p = New-Object Security.Principal.WindowsPrincipal($id)
    return $p.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

if (-not (Test-IsAdmin)) {
    $argList = "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    if ($Quiet) { $argList += " -Quiet" }
    if ($UseWinget) { $argList += " -UseWinget" }
    $proc = Start-Process -FilePath "powershell.exe" -ArgumentList $argList -Verb RunAs -PassThru -Wait
    exit $proc.ExitCode
}

$archFolder = if (Test-NativeArm64) { "arm64" } else { "x64" }
$rebootRequired = $false
$offlineRoot = Join-Path $PSScriptRoot "offline"
$archRoot = Join-Path $offlineRoot $archFolder

$searchRoots = @($archRoot, $offlineRoot, $PSScriptRoot) | Where-Object { Test-Path $_ }
$infFile = $null
$installerExe = $null

foreach ($dir in $searchRoots) {
    if (-not $infFile) {
        $infFile = Get-ChildItem -Path $dir -Recurse -Filter "*.inf" -ErrorAction SilentlyContinue | Select-Object -First 1
    }
    if (-not $installerExe) {
        $installerExe = Get-ChildItem -Path $dir -Recurse -Include "Virtual.Driver.Control*.exe", "*VDD*Setup*.exe", "*.msi" -ErrorAction SilentlyContinue | Select-Object -First 1
    }
}

$vddSettingsDir = "C:\VirtualDisplayDriver"
$vddSettingsPath = Join-Path $vddSettingsDir "vdd_settings.xml"
New-Item -ItemType Directory -Force -Path $vddSettingsDir | Out-Null
try { Start-Transcript -Path (Join-Path $vddSettingsDir "install.log") -Force | Out-Null } catch {}
try {

if ($UseWinget) {
    $winget = Get-Command winget.exe -ErrorAction SilentlyContinue
    if (-not $winget) {
        throw "winget is not available on this PC; run without -UseWinget to use the offline package."
    }
    Write-Host "Installing VirtualDrivers.Virtual-Display-Driver with winget..."
    & $winget.Source install --id VirtualDrivers.Virtual-Display-Driver -e --accept-package-agreements --accept-source-agreements | Out-Host
    if ($LASTEXITCODE -ne 0) {
        throw "winget install failed with exit code $LASTEXITCODE."
    }
    Write-Host "Virtual Display Driver setup complete." -ForegroundColor Green
    try { Stop-Transcript | Out-Null } catch {}
    exit 0
}

# Ensure vdd_settings.xml has full IddCx 1.11 defaults + 2560x1600 & 1920x1200 @ 120Hz BEFORE the driver starts
$bundledSettings = Join-Path $archRoot "vdd_settings.xml"
$needBaseCopy = -not (Test-Path $vddSettingsPath)
if (-not $needBaseCopy) {
    $existingXml = Get-Content -Path $vddSettingsPath -Raw -ErrorAction SilentlyContinue
    if ($existingXml -notmatch '<iddcx>') {
        $needBaseCopy = $true
    }
}
if ($needBaseCopy -and (Test-Path $bundledSettings)) {
    Copy-Item -Path $bundledSettings -Destination $vddSettingsPath -Force
}
if (Test-Path $vddSettingsPath) {
    $xmlText = Get-Content -Path $vddSettingsPath -Raw
    if ($xmlText -notmatch '<width>2560</width>\s*<height>1600</height>') {
        $extraRes = @"
        <resolution>
            <width>2560</width>
            <height>1600</height>
            <refresh_rate>120</refresh_rate>
        </resolution>
        <resolution>
            <width>1920</width>
            <height>1200</height>
            <refresh_rate>120</refresh_rate>
        </resolution>
"@
        $xmlText = $xmlText -replace '</resolutions>', "$extraRes`r`n    </resolutions>"
        $xmlText | Set-Content -Path $vddSettingsPath -Encoding UTF8
    }
} else {
    @"
<?xml version="1.0" encoding="utf-8"?>
<vdd_settings>
  <monitors>
    <count>1</count>
  </monitors>
  <gpu>
    <friendlyname>default</friendlyname>
  </gpu>
  <global>
    <g_refresh_rate>60</g_refresh_rate>
    <g_refresh_rate>90</g_refresh_rate>
    <g_refresh_rate>120</g_refresh_rate>
  </global>
  <resolutions>
    <resolution>
      <width>1920</width>
      <height>1080</height>
      <refresh_rate>120</refresh_rate>
    </resolution>
    <resolution>
      <width>1920</width>
      <height>1200</height>
      <refresh_rate>120</refresh_rate>
    </resolution>
    <resolution>
      <width>2560</width>
      <height>1600</height>
      <refresh_rate>120</refresh_rate>
    </resolution>
  </resolutions>
</vdd_settings>
"@ | Set-Content -Path $vddSettingsPath -Encoding UTF8
}

$vddInstallerType = @"
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class VddDevInstaller {
    [StructLayout(LayoutKind.Sequential)]
    public struct SP_DEVINFO_DATA {
        public uint cbSize;
        public Guid ClassGuid;
        public uint DevInst;
        public IntPtr Reserved;
    }

    const uint SPDRP_HARDWAREID = 0x00000001;
    const uint DIF_REGISTERDEVICE = 0x00000019;
    const uint DICD_GENERATE_ID = 0x00000001;
    const uint INSTALLFLAG_FORCE = 0x00000001;

    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern IntPtr SetupDiCreateDeviceInfoList(ref Guid ClassGuid, IntPtr hwndParent);

    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool SetupDiCreateDeviceInfo(
        IntPtr DeviceInfoSet, string DeviceName, ref Guid ClassGuid,
        string DeviceDescription, IntPtr hwndParent, uint CreationFlags,
        ref SP_DEVINFO_DATA DeviceInfoData);

    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool SetupDiSetDeviceRegistryProperty(
        IntPtr DeviceInfoSet, ref SP_DEVINFO_DATA DeviceInfoData,
        uint Property, byte[] PropertyBuffer, uint PropertyBufferSize);

    [DllImport("setupapi.dll", SetLastError = true)]
    static extern bool SetupDiCallClassInstaller(
        uint InstallFunction, IntPtr DeviceInfoSet, ref SP_DEVINFO_DATA DeviceInfoData);

    [DllImport("setupapi.dll", SetLastError = true)]
    static extern bool SetupDiDestroyDeviceInfoList(IntPtr DeviceInfoSet);

    [DllImport("newdev.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool UpdateDriverForPlugAndPlayDevices(
        IntPtr hwndParent, string HardwareId, string FullInfPath,
        uint InstallFlags, out bool bRebootRequired);

    public static bool RebootRequired;

    // Binds the given INF to existing Root\MttVDD nodes (e.g. after an upgrade).
    public static int Update(string infPath, string hardwareId) {
        bool reboot = false;
        if (!UpdateDriverForPlugAndPlayDevices(IntPtr.Zero, hardwareId, infPath, INSTALLFLAG_FORCE, out reboot)) {
            return Marshal.GetLastWin32Error();
        }
        if (reboot) RebootRequired = true;
        return 0;
    }

    public static int Install(string infPath, string hardwareId) {
        Guid displayClass = new Guid("4d36e968-e325-11ce-bfc1-08002be10318");
        IntPtr infoSet = SetupDiCreateDeviceInfoList(ref displayClass, IntPtr.Zero);
        if (infoSet == new IntPtr(-1)) return Marshal.GetLastWin32Error();
        try {
            SP_DEVINFO_DATA devData = new SP_DEVINFO_DATA();
            devData.cbSize = (uint)Marshal.SizeOf(typeof(SP_DEVINFO_DATA));
            if (!SetupDiCreateDeviceInfo(infoSet, "Display", ref displayClass,
                "Virtual Display Driver", IntPtr.Zero, DICD_GENERATE_ID, ref devData)) {
                return Marshal.GetLastWin32Error();
            }
            byte[] hwBytes = Encoding.Unicode.GetBytes(hardwareId + "\0\0");
            if (!SetupDiSetDeviceRegistryProperty(infoSet, ref devData, SPDRP_HARDWAREID, hwBytes, (uint)hwBytes.Length)) {
                return Marshal.GetLastWin32Error();
            }
            if (!SetupDiCallClassInstaller(DIF_REGISTERDEVICE, infoSet, ref devData)) {
                return Marshal.GetLastWin32Error();
            }
            bool reboot = false;
            if (!UpdateDriverForPlugAndPlayDevices(IntPtr.Zero, hardwareId, infPath, INSTALLFLAG_FORCE, out reboot)) {
                return Marshal.GetLastWin32Error();
            }
            if (reboot) RebootRequired = true;
            return 0;
        } finally {
            SetupDiDestroyDeviceInfoList(infoSet);
        }
    }
}
"@

$installed = $false
if ($infFile) {
    Write-Host "Installing Virtual Display Driver INF: $($infFile.FullName)"
    $nefconw = Get-ChildItem -Path $infFile.DirectoryName -Filter "nefconw.exe" -ErrorAction SilentlyContinue | Select-Object -First 1

    # Clean up any unbound/null Virtual Display Driver node from an earlier failed attempt
    $staleNodes = Get-PnpDevice -Class Display -ErrorAction SilentlyContinue | Where-Object {
        $_.InstanceId -like 'ROOT\DISPLAY\*' -and ($_.FriendlyName -like '*Virtual Display*' -or ($_.HardwareID -and ($_.HardwareID -match 'MttVDD')))
    }
    foreach ($node in $staleNodes) {
        $infProp = Get-PnpDeviceProperty -InstanceId $node.InstanceId -KeyName 'DEVPKEY_Device_DriverInfPath' -ErrorAction SilentlyContinue
        if (-not $infProp -or [string]::IsNullOrWhiteSpace([string]$infProp.Data)) {
            Write-Host "Removing unbound leftover device node $($node.InstanceId)..."
            & pnputil.exe /remove-device $node.InstanceId | Out-Host
        }
    }

    & pnputil.exe /add-driver $infFile.FullName | Out-Host
    $pnpRc = $LASTEXITCODE
    if ($pnpRc -eq 3010) { $rebootRequired = $true }
    if ($pnpRc -ne 0 -and $pnpRc -ne 259 -and $pnpRc -ne 3010) {
        if ($pnpRc -eq -2146762487) {
            # 0x800B0109 CERT_E_UNTRUSTEDROOT: code integrity requires a Microsoft signature here.
            Write-Host ""
            Write-Host "Windows rejected the driver signature (0x800B0109). This PC only accepts Microsoft-signed display drivers." -ForegroundColor Yellow
            Write-Host "Use a physical second monitor or an HDMI / USB-C dummy plug for Extend Mode, or Mirror Mode."
        }
        throw "pnputil /add-driver failed with exit code $pnpRc."
    }

    $existing = Get-PnpDevice -Class Display -ErrorAction SilentlyContinue | Where-Object {
        $_.InstanceId -like 'ROOT\DISPLAY\*' -and ($_.FriendlyName -like '*Virtual Display*' -or ($_.HardwareID -and ($_.HardwareID -match 'MttVDD')))
    }
    if (-not $existing) {
        if ($nefconw) {
            & $nefconw.FullName --create-device-node --hardware-id Root\MttVDD --class-guid 4d36e968-e325-11ce-bfc1-08002be10318 | Out-Null
            & $nefconw.FullName --install-driver --inf-path $infFile.FullName | Out-Null
        } else {
            Write-Host "Creating Root\MttVDD virtual display device node..."
            Add-Type -TypeDefinition $vddInstallerType
            $rc = [VddDevInstaller]::Install($infFile.FullName, "Root\MttVDD")
            if ($rc -ne 0) {
                throw "Failed to install Root\MttVDD device node (Win32 error $rc)"
            }
            if ([VddDevInstaller]::RebootRequired) { $rebootRequired = $true }
        }
    } else {
        Write-Host "Virtual Display Driver device node already exists; updating its driver and enabling it..."
        if (-not ('VddDevInstaller' -as [type])) { Add-Type -TypeDefinition $vddInstallerType }
        # Bind the staged (possibly newer) package to the existing node; enabling alone keeps the old driver.
        $rc = [VddDevInstaller]::Update($infFile.FullName, "Root\MttVDD")
        if ($rc -ne 0) {
            Write-Host "Updating the existing device's driver returned Win32 error $rc; keeping the installed one." -ForegroundColor Yellow
        }
        if ([VddDevInstaller]::RebootRequired) { $rebootRequired = $true }
        foreach ($dev in $existing) {
            Enable-PnpDevice -InstanceId $dev.InstanceId -Confirm:$false -ErrorAction SilentlyContinue | Out-Null
        }
    }
    $installed = $true
} elseif ($installerExe) {
    Write-Host "Launching offline Virtual Display Driver installer: $($installerExe.FullName)"
    if ($installerExe.Extension -eq ".msi") {
        Start-Process -FilePath "msiexec.exe" -ArgumentList "/i `"$($installerExe.FullName)`" /qn /norestart" -Wait
    } else {
        Start-Process -FilePath $installerExe.FullName -Wait
    }
    $installed = $true
}

if (-not $installed) {
    Write-Host ""
    Write-Host "No offline Virtual Display Driver package is staged in '$archRoot' yet." -ForegroundColor Yellow
    Write-Host "Options to enable Extend Mode (a second virtual monitor):"
    Write-Host "  1. Run 'packaging\vdd\stage_offline_vdd.ps1' on an online PC to bundle the free signed driver."
    Write-Host "  2. Or plug a low-cost HDMI / DisplayPort dummy plug into your laptop (no driver needed)."
    Write-Host "  3. Mirror Mode works right away without any virtual driver."
} else {
    Write-Host "Virtual Display Driver setup complete." -ForegroundColor Green
    if ($rebootRequired) {
        Write-Host "Restart Windows to finish: the virtual display starts after the restart." -ForegroundColor Yellow
    }
}
} catch {
    Write-Host "ERROR: $_" -ForegroundColor Red
    try { Stop-Transcript | Out-Null } catch {}
    if (-not $Quiet) {
        Write-Host ""
        Read-Host "Press Enter to close"
    }
    exit 1
}
try { Stop-Transcript | Out-Null } catch {}

if (-not $Quiet) {
    Write-Host ""
    Read-Host "Press Enter to close"
}

if ($rebootRequired) { exit $ExitRebootRequired }
exit 0
