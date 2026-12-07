# Ultra Display

Use an Android tablet or phone as a second screen for a Windows PC, with up to 120 Hz, pen pressure and tilt, multi-touch, and a trackpad mode.

<p align="center"><img src="assets/brand/ud-icon-1024.png" width="128" alt="Ultra Display icon"></p>

## Features

- **Mirror or Second screen**: show the PC's screen, or extend the desktop onto the tablet.
- **Fast and smooth**: hardware video encoding on the PC and decoding on the tablet, up to 120 Hz.
- **Pen**: pressure, tilt, hover, eraser and the side button work as a Windows pen, with palm rejection.
- **Touch**: 10-finger touch, a Trackpad mode (slide to move the pointer, tap to click, two fingers to scroll), and a Zoom mode that zooms on the tablet only.
- **Keyboard**: type on the PC with the tablet's own keyboard, in any language, emoji included.
- **Shortcuts**: undo, redo, copy, paste, show desktop, switch app, Task Manager and more, one tap away.
- **Your choice of controls**: a small floating button that opens a menu, or a toolbar on the side of the screen with every button showing.
- **Connect your way**: Wi-Fi, mobile hotspot, USB tethering, or a USB cable with USB debugging (connects by itself). No PIN needed.
- **Light and dark themes** on both apps.

## Download

Get the latest files from the [Releases](../../releases) page:

| File | For |
|---|---|
| `UltraDisplay-Windows-x64.zip` | Windows 10/11 PCs with Intel or AMD chips |
| `UltraDisplay-Windows-ARM64.zip` | Windows 11 PCs with Snapdragon chips |
| `UltraDisplay-Android-v0.1.0.apk` | Android 8.0 and newer |

Install the PC app and the Android app from the same release. Their versions must match. For example, typing from the tablet needs both apps from the same release.

## Getting started

### 1. Set up the PC

1. Unzip the Windows file for your PC.
2. Double-click `ultra-desktop.exe` to try it, or `Install-UltraDisplay.bat` to install it with Desktop and Start menu shortcuts.
3. If Windows Firewall asks, allow access on **Private networks** so the tablet can find the PC.

### 2. Set up the tablet

Copy the APK to the tablet and tap it to install, or install it from the PC over USB:

```powershell
adb install -r UltraDisplay-Android-v0.1.0.apk
```

### 3. Connect

- **Wi-Fi**: put both on the same Wi-Fi, open both apps, and tap your PC under **Nearby PCs**. If it doesn't show up, tap **Enter PC address** and type the address shown in the PC app.
- **USB cable**: turn on USB debugging on the tablet, plug it in, and open both apps. It connects by itself.
- **USB tethering**: plug in the cable, turn on USB tethering on the tablet, then tap the PC.

### Using it

- **Controls**: tap the floating button to open the menu, or switch to the side toolbar in **Settings > On screen > Controls**.
- **Touch mode**: the first button cycles between Touch, Trackpad and Zoom. The PC pointer shows on the tablet in Trackpad mode.
- **Keyboard**: tap **Keyboard** and type. Tap where you want to type on the PC first.
- **Disconnect**: use the menu, the toolbar, or the PC app.

More detail and troubleshooting: [docs/TESTING_GUIDE.md](docs/TESTING_GUIDE.md).

## Second screen (Extend) notes

Extend needs a virtual display driver or a spare display output:

- **Intel / AMD PCs**: the installer can add the free virtual display driver (`vdd/install_vdd.bat`).
- **Snapdragon PCs with Secure Boot**: Windows blocks that driver. Plug in an HDMI or USB-C "dummy display" plug, or a real monitor, and Extend uses that instead. Mirror always works.

## Known limits

- Windows apps running as administrator, such as Task Manager, ignore touch and pen from Ultra Display unless the PC app also runs as administrator.
- Extend through the virtual display driver is not yet tested on a real Intel/AMD PC.

## Building from source

Needs Rust (MSVC toolchain, `x86_64-pc-windows-msvc` and/or `aarch64-pc-windows-msvc`) and the Android SDK with JDK 17.

```powershell
# PC app (ARM64; use x86_64-pc-windows-msvc for Intel/AMD)
cargo build --manifest-path "windows/Cargo.toml" --release --target aarch64-pc-windows-msvc

# Tests
cargo test --manifest-path "windows/Cargo.toml" --workspace
Push-Location android; .\gradlew.bat testDebugUnitTest assembleRelease; Pop-Location

# Every package (x64 + ARM64 zips and the APK) into dist/
.\packaging\build_release.ps1
```

Close the PC app before rebuilding it, or the build fails with "Access is denied".

Release signing reads `android/keystore/release.properties` (not in the repository). Without it the APK is signed with the debug key.

## Project layout

| Folder | What's in it |
|---|---|
| `windows/` | PC app (Rust): screen capture, video encoding, networking, pen/touch/keyboard input, display setup, and the window and tray |
| `android/` | Android app (Kotlin, Jetpack Compose) |
| `packaging/` | Release build script, Windows installer scripts, virtual display driver files |
| `docs/` | [Wire protocol](docs/protocol.md) and [testing guide](docs/TESTING_GUIDE.md) |
| `assets/brand/` | Icon source files |

## License

[MIT](LICENSE). The virtual display driver files in `packaging/vdd/` come from [VirtualDrivers/Virtual-Display-Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) and keep their own license.
