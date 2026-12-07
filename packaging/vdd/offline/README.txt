Ultra Display - Offline Virtual Display Driver Folder
=====================================================

This folder holds the free, open-source Virtual Display Driver
(VirtualDrivers/Virtual-Display-Driver, "MttVDD") that Ultra Display uses for
Extend Mode when no physical second monitor or HDMI/USB-C dummy plug is attached.

  offline\x64\     MttVDD.inf, MttVDD.dll, MttVDD.cat, vdd_settings.xml
  offline\arm64\   the same files built for ARM64

MttVDD is a user-mode (UMDF) IddCx driver: there is no .sys and no certificate
file to add. install_vdd.ps1 picks the folder for this PC, stages the package
with pnputil and creates the Root\MttVDD device.

To refresh these files with the latest signed release, run on an online PC:
  powershell -ExecutionPolicy Bypass -File packaging\vdd\stage_offline_vdd.ps1

Windows on ARM64 with Secure Boot only loads Microsoft-signed display drivers,
so there Extend Mode needs a physical second monitor or a dummy plug.
Mirror Mode always works without any driver.
