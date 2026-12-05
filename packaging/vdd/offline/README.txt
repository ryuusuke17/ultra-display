Ultra Display — Offline Virtual Display Driver Folder
=======================================================

This folder holds optional offline files for the free, open-source
Virtual Display Driver (VirtualDrivers/Virtual-Display-Driver) used
for Windows Extend Mode when you do not use an HDMI/DisplayPort dummy plug.

- x64 PCs: place extracted x64 signed driver files (.inf, .sys, .cat, .cer,
  and/or Virtual.Driver.Control.exe) inside:
    packaging\vdd\offline\x64\
- ARM64 PCs: place extracted ARM64 signed driver files inside:
    packaging\vdd\offline\arm64\

To automatically download and stage the latest signed releases for offline
bundling before building your installer package, run on an online Windows PC:
  powershell -ExecutionPolicy Bypass -File packaging\vdd\stage_offline_vdd.ps1

Mirror Mode and HDMI/DisplayPort dummy plugs work out of the box with zero
extra drivers installed.
