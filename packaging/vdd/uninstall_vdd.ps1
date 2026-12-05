<#
.SYNOPSIS
Uninstalls the optional Virtual Display Driver and removes its settings folder.
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "SilentlyContinue"

function Test-IsAdmin {
    $id = [Security.Principal.WindowsIdentity]::GetCurrent()
    $p = New-Object Security.Principal.WindowsPrincipal($id)
    return $p.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

if (-not (Test-IsAdmin)) {
    $proc = Start-Process -FilePath "powershell.exe" -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`"" -Verb RunAs -PassThru -Wait
    exit $proc.ExitCode
}

$vddDevices = Get-PnpDevice -Class Display -ErrorAction SilentlyContinue | Where-Object {
    $_.FriendlyName -like '*Virtual Display*' -or ($_.HardwareID -and ($_.HardwareID -match 'MttVDD'))
}
foreach ($dev in $vddDevices) {
    Write-Host "Removing virtual display device $($dev.InstanceId)..."
    pnputil.exe /remove-device $dev.InstanceId | Out-Host
}

$drivers = pnputil.exe /enum-drivers | Out-String
if ($drivers -match '(?si)(oem\d+\.inf)(?:(?!Published Name).)*?(?:mttvdd|virtualdisplaydriver)') {
    $inf = $Matches[1]
    Write-Host "Removing driver package $inf..."
    pnputil.exe /delete-driver $inf /uninstall /force
}

if (Test-Path "C:\VirtualDisplayDriver") {
    Remove-Item -Path "C:\VirtualDisplayDriver" -Recurse -Force
}

Write-Host "Virtual Display Driver cleanup finished."
