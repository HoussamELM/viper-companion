<div align="center">

<img src="assets/app.png" width="88" alt="">

# Viper Companion

**A tiny tray app for the Razer Viper Ultimate and its Mouse Dock.**<br>
See your battery and how long it will last, change the lighting, DPI and polling rate. No Synapse needed.

[**Download**](../../releases/latest) · Windows 11 and 10 · Free and open source

<img src="docs/home-dark.png" width="430" alt="Viper Companion in dark mode">&nbsp;&nbsp;<img src="docs/home-light.png" width="430" alt="Viper Companion in light mode">

</div>

## What it does

- 🔋 **Battery in your tray.** The battery level always sits next to the clock.
- ⏱️ **Time left.** It learns how you use the mouse and tells you how long the battery will last, or when it will be full.
- 📈 **Battery history.** A graph of the last 24 hours or 7 days.
- ⚡ **Charging status.** It shows when the mouse is charging on the dock or by cable, and tells you when it's full.
- 🔔 **Low battery alerts** so you know to put it on the dock before it dies.
- 🎨 **Lighting for the mouse and the dock.** Pick a colour or spectrum cycling, make it breathe, set the brightness, or make the dock match the mouse.
- 🌙 **Battery saver.** Turn the mouse lighting off automatically when the battery is low, or whenever it's not charging.
- 🎯 **DPI and polling rate.** Edit up to 5 DPI stages and choose 125, 500 or 1000 Hz.
- 💾 **Saved on the device.** Lighting, DPI, polling rate and sleep settings are stored on the mouse and dock, so they stay even if you close the app or use another PC.
- 🪶 **Uses almost nothing.** About 3 MB of memory and practically no CPU. ([Measured below](#resource-usage).)
- ⌨️ **Keyboard and screen reader friendly.** Works with Tab and the arrow keys, and with Narrator.
- 🪟 **Looks native.** A Windows 11 flyout with acrylic, light and dark mode, and your Windows accent colour.

## Install

1. Download **ViperCompanion.exe** from the [latest release](../../releases/latest).
2. Put it somewhere permanent, for example `Documents\Apps`, and double-click it.
3. Look for the battery number in your tray, next to the clock. If you don't see it, click the **^** arrow and drag it onto the taskbar.

> **"Windows protected your PC"?** The app isn't code-signed yet, so Windows SmartScreen warns about it the first time. Click **More info**, then **Run anyway**. You can also [build it yourself](#build-it-yourself). Every release lists its SHA-256 checksums and has a GitHub build attestation, so you can check the file came from this repository.

There's no installer and nothing to uninstall. To remove it, turn off **Start with Windows**, quit the app, and delete the file.

## How to use it

| To… | Do this |
| --- | --- |
| Open the panel | Click the tray icon |
| See battery history and time left | Click the battery card at the top |
| Change a colour | Click a colour dot, or click or drag on the rainbow bar |
| Make it pulse | Click **Breathe** |
| Give the dock the mouse's lighting | Click **Match** on the dock card |
| Change brightness | Drag the slider, or scroll over it |
| Turn lighting off | Flip the switch on the *Mouse* or *Dock* card |
| Change DPI or polling rate | Open the **Performance** tab |
| Open settings | Click ⚙ in the panel, or right-click the tray icon |
| Close the panel | Click anywhere else, or press Esc |

**With the keyboard:** Tab and Shift+Tab move between controls, Enter or Space presses buttons and switches, and the arrow keys move sliders and choose options. Esc goes back, then closes.

### Performance

<div align="center">
<img src="docs/performance-dark.png" width="430" alt="Performance tab in dark mode">&nbsp;&nbsp;<img src="docs/performance-light.png" width="430" alt="Performance tab in light mode">
</div>

- **DPI stages:** the button under the mouse switches between these. Click a stage to make it active, then drag the slider (or scroll over it) to change its DPI, from 100 to 20,000.
- **Polling rate:** how often the mouse reports its position. 1000 Hz is smoothest; 125 Hz uses a little less battery.

The mouse has to be awake to read or change these. If it's asleep, move it.

### Battery

<div align="center">
<img src="docs/battery-dark.png" width="430" alt="Battery page in dark mode">&nbsp;&nbsp;<img src="docs/battery-light.png" width="430" alt="Battery page in light mode">
</div>

- **Time left** appears after the app has seen the battery drop for a while (about 45 minutes of use the first time). Until then it shows *Estimating…*.
- **Time to full** appears once the app has watched the mouse charge through the levels still to go. Usually that's after the first full charge, and from then on it shows up the moment you dock the mouse. It knows the last 20% charges slower, adjusts if this charge is faster or slower than usual (cable instead of dock, for example), and keeps learning as the battery ages. Until then it says *Learning how fast it charges*.
- **The graph** shows the level over the last 24 hours or 7 days. Blue is on battery, green is charging, and gaps are times the PC was off or the mouse wasn't around.
- **Lights off:** *When low* turns the mouse lighting off at your low battery level. *On battery* keeps it off unless the mouse is charging. Your lighting comes back by itself when it charges.
- **Low battery alert:** the level for the warning (10–30%). You get a second warning at half that level.
- **Auto sleep:** how long the mouse waits before it sleeps. This is saved on the mouse itself.

### Settings

<div align="center">
<img src="docs/settings-dark.png" width="430" alt="Settings in dark mode">&nbsp;&nbsp;<img src="docs/settings-light.png" width="430" alt="Settings in light mode">
</div>

- **Start with Windows**: launch the app when you sign in.
- **Notifications**: alerts when you dock the mouse, when it's full and when it's low.
- **Accent colour**: your Windows accent colour, or Razer green.
- **Tray icon**: show the battery as a number or as a battery icon.

<div align="center"><img src="docs/tray-icons.png" width="560" alt="Tray icon states"></div>
<p align="center"><sub>Tray icon, as a number or a battery: normal · charging · low · asleep · not connected</sub></p>

## Resource usage

The app is built to be invisible: one small native exe, with no browser engine and no runtime.

- **Nothing runs while your screen is off or no device is plugged in.** The app waits for Windows to tell it something changed instead of checking.
- **Light polling otherwise:** the battery is read every 20 seconds (60 when the mouse sleeps). Each read takes about 15 ms.
- **Efficiency mode:** the app asks Windows to run it on low-power cores at low clock speeds (EcoQoS).
- **Drawing code is unloaded** when the panel is closed, and memory is given back to Windows.
- **Battery history is tiny:** a line is written only when the level changes, under 2 KB a day, and only the last 7 days are kept.

Measured on Windows 11 with the mouse and dock connected:

| | Viper Companion |
| --- | --- |
| CPU while idle | ~1.7 ms per minute (0.003% of one core) |
| Memory (private) | ~3 MB |
| Memory (working set) | ~0.2 MB |
| Threads while idle | 2 |
| App size | ~350 KB, one file |
| Leaks | none: handles, GDI and USER objects stay flat across repeated opens of the panel |

To check these numbers on your own PC, run `cargo run --release --example footprint -- 60 20` while the app is running.

## Questions

**It says "Not connected".**
Plug in the dock or the USB receiver, or connect the mouse by cable. The app picks it up automatically within a second.

**It says "Asleep".**
The mouse sleeps to save battery, and a sleeping mouse can't report its level. The app shows the last reading and when it was taken. Move the mouse to wake it.

**My lighting changes don't stick, or get changed back.**
Razer Synapse is probably running. It controls the same lighting and can override it. The app shows a warning when it detects Synapse. Quit Synapse, or remove it from startup.

**Does it collect data or go online?**
No. The app makes no network connections. The *GitHub* button just opens this page in your browser. Battery history stays on your PC.

**Where are my settings stored?**
Lighting, DPI, polling rate and auto sleep are stored on the devices. App preferences are in `%APPDATA%\ViperCompanion\settings.ini`, battery history in `%APPDATA%\ViperCompanion\battery.csv`, and the learned charging speed in `charge.csv` next to it.

## Build it yourself

The whole app is written in Rust and talks to Windows directly, with no frameworks.

1. Install [Rust](https://rustup.rs) with the MSVC toolchain (it will offer to install the Visual Studio Build Tools).
2. Run:

   ```powershell
   git clone https://github.com/HoussamELM/viper-companion
   cd viper-companion
   cargo build --release
   ```

3. Your app is at `target\release\viper-companion.exe`.

### How it works

| File | What it does |
| --- | --- |
| `src/hid.rs`, `src/protocol.rs`, `src/device.rs` | Talks to the mouse and dock over USB HID, using the Razer protocol |
| `src/worker.rs` | Background thread: reads the battery, applies lighting, DPI and battery saver, sends alerts |
| `src/history.rs` | Battery history, time left, and the learned charge curve for time to full |
| `src/flyout.rs` | Draws the panel and handles clicks, keys and animations |
| `src/a11y.rs` | Describes the panel's controls to screen readers |
| `src/main.rs` | Tray icon, windows, settings and Windows integration |
| `src/icon.rs`, `src/gfx.rs`, `src/theme.rs` | Tray icon, drawing helpers and Windows 11 colours |
| `examples/footprint.rs` | Measures the running app's CPU and memory use |
| `examples/probe.rs` | Read-only device check, for troubleshooting and adding mice |

To regenerate the screenshots in `docs/`, run `viper-companion.exe --screenshots docs`.

## Other Razer mice

The app is made for and tested on the **Viper Ultimate** (wireless, wired and on the Mouse Dock). Many other Razer mice use the same protocol, so adding one is usually a small change. You don't need to be a programmer: an AI coding assistant can do most of it if you give it the right information.

### 1. Find your mouse's IDs

1. Install [Rust](https://rustup.rs) and clone this repository (see [Build it yourself](#build-it-yourself)).
2. Plug in your mouse (and its dongle or dock, if it has one). Quit Razer Synapse.
3. Run the read-only probe. It doesn't change anything on the mouse:

   ```powershell
   cargo run --release --example probe > probe.txt
   ```

   If your mouse is wireless and goes to sleep, run `cargo run --release --example probe -- --wait > probe.txt` instead, and move the mouse when it asks you to.
4. Open `probe.txt`. Each Razer device shows up as `pid XXXX` (its product ID) with the answers it gave. Note the PIDs for your mouse in each mode (wired, wireless dongle, dock).
5. Look up your mouse in [OpenRazer's device list](https://github.com/openrazer/openrazer/blob/master/driver/razermouse_driver.h) to confirm the PIDs and find any notes about it.

> `probe.txt` can include your device's firmware version. Check it before you share it, and remove anything you don't want public.

### 2. Ask an AI assistant to add it

Open the repository folder in an AI coding assistant (for example [Claude Code](https://claude.com/claude-code)), attach `probe.txt`, and paste this prompt. Replace the parts in `<angle brackets>`.

```text
I want to add support for the <mouse name> to Viper Companion, the Rust tray
app in this repository. It currently supports only the Razer Viper Ultimate.

My mouse's USB product IDs are: wired <PID>, wireless <PID>, dock <PID or "none">.
The output of `cargo run --release --example probe` is attached as probe.txt.

Please:
1. Read src/device.rs, src/hid.rs, src/protocol.rs and src/worker.rs to see how
   the Viper Ultimate is detected and controlled.
2. Compare with OpenRazer's driver for my mouse
   (https://github.com/openrazer/openrazer, driver/razermouse_driver.c) to find
   its transaction ID, LED IDs, matrix effect commands, DPI range and polling
   rates. Use probe.txt to check which commands it answers.
3. Add my mouse without breaking the Viper Ultimate: a model table (name, PIDs,
   transaction ID, LEDs, max DPI, polling rates), and use the model's name in
   the UI instead of the hard-coded "Viper Ultimate".
4. Hide features my mouse doesn't have (for example the dock card, or lighting
   if it has no LEDs).
5. Build with `cargo build --release` and fix any errors. Don't change the
   drawing code or the design.
6. Tell me exactly what to test, one step at a time.
```

### 3. Test it and share it

1. Run `cargo build --release` and start `target\release\viper-companion.exe`.
2. Check the battery, charging, lighting, DPI and polling rate, one at a time.
3. If it all works, [open a pull request](../../pulls) so others can use it too. Please say which mouse and which modes (wired, wireless, dock) you tested.

If something doesn't work, [open an issue](../../issues) with your mouse model and `probe.txt`.

## License

[MIT](LICENSE). Not affiliated with or endorsed by Razer Inc. "Razer" and "Viper" are trademarks of Razer Inc.
