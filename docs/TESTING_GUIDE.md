# How to Test Ultra Display on Your Laptop and Tablet/Phone

This guide walks you through trying **Ultra Display** on your Windows PC and Android tablet or phone in simple, everyday steps.

---

## What You Need
1. Your **Windows 10 or Windows 11 laptop/PC**.
2. Your **Android tablet or phone** (Android 8.0 or newer).
3. Either the **same Wi-Fi network** (or your phone/tablet hotspot), OR a **USB data cable**.

Ready-to-use files are built in the `dist\` folder:
- **For normal Intel/AMD Windows laptops (64-bit):** `dist\UltraDisplay-Windows-x64.zip`
- **For Snapdragon / ARM64 Windows laptops:** `dist\UltraDisplay-Windows-ARM64.zip`
- **For your Android tablet or phone:** `dist\UltraDisplay-Android-v0.1.0.apk`

---

## Step 1 — Set Up Ultra Display on Your Windows Laptop

### Option A: Quick Try (No Installing Needed)
1. Unzip `UltraDisplay-Windows-x64.zip` (or the `ARM64` zip if your laptop uses a Snapdragon chip).
2. Double-click **`ultra-desktop.exe`**.
3. If Windows asks **"Windows protected your PC"** or **"Allow access through Windows Defender Firewall"**, allow access on **Private networks** so your tablet can see your laptop over Wi-Fi.

### Option B: Install Shortcuts on Desktop & Start Menu
1. Unzip the Windows package into any folder.
2. Double-click **`Install-UltraDisplay.bat`**.
3. When it asks whether to install the optional **Virtual Display Driver**, you can press **N** for now if you just want to test **Mirror Mode** first (or press **Y** if you staged the offline driver and want **Extend Mode** right away).

---

## Step 2 — Install the App on Your Android Tablet or Phone
1. Copy **`UltraDisplay-Android-v0.1.0.apk`** onto your tablet/phone (via USB cable, Google Drive, Quick Share, etc.) and tap it to install.
   *(Tip: If Android asks to allow installing from your file manager/browser, turn that permission on once.)*
2. Or, if you have a USB cable plugged in with USB Debugging enabled on your tablet, you can install from your PC terminal:
   ```powershell
   adb install -r "dist\UltraDisplay-Android-v0.1.0.apk"
   ```

---

## Step 3 — Connect Over Wi-Fi (No PIN Needed!)
1. Make sure your laptop and tablet/phone are on the **same Wi-Fi network** (or connect your laptop to your tablet's Wi-Fi Hotspot for an even cleaner direct signal).
2. Open **Ultra Display** on your Windows laptop. Near the top you will see your laptop's name, active port, and local IP address(es) (with a **Copy IP** button).
3. Open **Ultra Display** on your tablet or phone:
   - Your Windows laptop appears automatically under **Nearby PCs**. Tap **Connect**.
   - Just tap **Connect** on your PC card — **no PIN required**!
4. Your laptop screen should appear right away on your tablet!
   - Move your finger/pen: you will see your mouse cursor, plus small stats in the top-left corner showing speed (`fps`), mode, and delay (`RTT` and `Dec`).

*(If your Wi-Fi network blocks automatic discovery, tap **Enter PC address** and type the address shown on the PC app's **Home > Ways to connect** — or switch your laptop's Wi-Fi profile from Public to Private.)*

---

## Step 4 — Try a USB Cable for the Fastest, Zero-Wi-Fi Connection
You have **two easy USB options** — pick whichever feels easier on your tablet/phone:

### Option 1: USB Tethering (Easiest — No Developer Settings Needed)
1. Plug your tablet/phone into your laptop with a **USB data cable** (avoid charge-only cables).
2. In the Android app, tap **Tethering** (or open Android *Settings -> Network & internet -> Hotspot & tethering -> USB tethering* and turn it **ON**).
3. On your Windows laptop window, a new **[USB Tether]** address appears automatically within 2–3 seconds.
4. On your tablet, tap the PC (it will show **USB Tether**) and tap **Connect** — no PIN needed.

### Option 2: USB Debugging Cable Mode (Fastest — Auto-Connects Automatically!)
1. Turn on **USB Debugging** in Android Developer Options and plug in the USB cable.
2. Open **Ultra Display** on your laptop and on your tablet.
3. Your tablet finds the PC over the **USB cable** (marked **Auto**) and connects right away. *(To change settings while plugged in, tap the **UD** button -> **Exit**, or press Back.)*

---

## Step 5 — Try Drawing Pen, Touch & Trackpad Controls
- **With a Stylus/Pen (like S-Pen or USI pen):**
  - Open Paint, Krita, Clip Studio Paint, Photoshop, or OneNote on Windows.
  - Hover the pen slightly above the screen: you should see the cursor ring appear immediately with no lag.
  - Press lightly vs. firmly to test **pressure**, tilt the pen for **shading/tilt**, and press the pen side button (choose **Side button / Eraser / Right-click / Undo** under **Settings > Pen & touch**).
  - Rest your palm on the tablet while drawing — **Smart Palm Rejection** ignores accidental palm touches while your pen is near or touching the screen.
- **With Your Fingers:**
  - Tap the small **"UD"** floating pill at the edge of your tablet/phone screen to open quick buttons:
    - **Direct Touch** (tap/drag just like a Windows touchscreen) / **Trackpad** (slide finger like a laptop touchpad — great on smaller phones!) / **Zoom** (pinch to zoom up to 4× into small Windows buttons!).
    - **1x** button resets zoom.
    - **Undo / Redo** sends Ctrl+Z / Ctrl+Y.
    - **HUD / Cursor / Key / Exit** toggles the stats bar, hardware mouse cursor, refreshes the picture, or closes the screen view.

---

## Step 6 — Try Extend Mode (Use Tablet as a True Extra Second Monitor)
To put *different* windows on your tablet instead of mirroring your laptop screen, Windows needs a second monitor signal. You have two choices:
1. **HDMI or USB-C Dummy Plug (Recommended — Works on ALL Laptops, Including Snapdragon ARM64!):**
   - Plug a tiny \$5–\$10 HDMI or USB-C dummy plug into your laptop — zero drivers needed and works with Windows Secure Boot at up to 120 Hz.
   - On the tablet open **Settings** (gear) -> **Display** -> **Second screen** (or pick **Second screen** on the PC app's **Display** page), choose where your tablet sits (**Right**, **Left**, **Above**, or **Below**), and connect!
2. **Free Virtual Display Driver (Software — Standard Intel/AMD x64 Windows PCs):**
   - In Ultra Display open **Display**, choose **Second screen**, click **Install** under *Virtual display* and approve the Administrator prompt (or run `vdd\install_vdd.bat`). If it says **Restart your PC to finish**, restart before connecting.
   - **Check that it works on this PC (x64 self-test):** open PowerShell in the install folder (or a build folder such as `windows\target\x86_64-pc-windows-msvc\release`; the repo root has no exe) and run `.\ultra-desktop.exe --selftest-extend` (default 2560x1600@120; pass e.g. `1920x1200@60` for another size). It adds the virtual monitor, captures and encodes 3 s from it, restores your layout, and prints PASS/FAIL. Run it again with `--duplicate`: it first switches Windows to Duplicate (like Win+P) to check that Ultra Display never resizes your main screen. The report is saved to `%LOCALAPPDATA%\UltraDisplay\selftest.log`. The same test is also on the **Diagnostics** page.
   - *Snapdragon / ARM64 Windows 11 note:* Windows 11 on Snapdragon enforces Microsoft-only WHQL signatures for display drivers when Secure Boot is enabled, which blocks community-signed virtual display drivers. Use a \$5 HDMI/USB-C dummy plug on Snapdragon laptops for driver-free Extend Mode (or enable Windows Test Signing only if you specifically want the community driver).

---

## Quick Troubleshooting
- **Wi-Fi checks (USB cable unplugged):**
  1. The PC appears under **Nearby PCs** within about 5 s.
  2. Connect and stream; the stats show the link as Wi-Fi.
  3. Exit, then connect again **without restarting the PC app**. It must still work.
  4. Walk away from the router: the picture may drop quality but should repair itself in well under a second, not stay broken.
  5. Turn Wi-Fi off on the tablet mid-stream: within about 4 s it shows "Lost the connection" with **Try again**, and the PC's Home page returns to waiting.
- **Finger touch after the pen:** write with the pen, lift it away, and tap with a finger about a second later. The tap must reach the PC (Smart palm rejection only ignores fingers while the pen is near the screen). "Pen only (no fingers)" in Settings > Pen & touch turns fingers off on purpose.
- **Resolution:** on the tablet, Settings > Picture quality > Resolution (sizes are shown for your screen). On the PC, Quality > Advanced > Resolution caps the longest side. The smaller of the two is used; the PC's Home page shows the live size while connected.
- **Floating button:** drag it to either side (it snaps to the edge and fades after 3 s). Tap it for the menu: touch mode, undo/redo, keys, refresh picture, stats, pointer, disconnect. Dragging the button never moves the PC pointer.
- **Nothing shows up under "Nearby PCs":** Check that both devices are on the same Wi-Fi (not a Guest network with AP isolation) and allow `ultra-desktop.exe` in Windows Defender Firewall. You can always tap **Enter PC address** and type the address shown on the PC app's **Home > Ways to connect**.
- **Stylus/touch doesn't click inside Task Manager or an Admin app:** Windows blocks normal apps from clicking inside Administrator windows for safety. Right-click `ultra-desktop.exe` -> **Run as administrator** if you need to control Admin apps from your tablet.
- **Screen looks blocky after packet loss on weak Wi-Fi:** Tap the **UD** button in the corner -> **Refresh** to get a fresh picture, or move closer / switch to 5 GHz Wi-Fi / USB cable.
