<div align="center">

<img src="assets/app.png" width="88" alt="">

# Viper Companion

**A tiny tray app for the Razer Viper Ultimate and its Mouse Dock.**<br>
See your battery, know when it's charging, and change the lighting. No Synapse needed.

[**Download**](../../releases/latest) · Windows 11 and 10 · Free and open source

<img src="docs/home-dark.png" width="430" alt="Viper Companion in dark mode">&nbsp;&nbsp;<img src="docs/home-light.png" width="430" alt="Viper Companion in light mode">

</div>

## What it does

- 🔋 **Battery in your tray.** The battery level always sits next to the clock.
- ⚡ **Charging status.** It shows when the mouse is charging on the dock or by cable, and tells you when it's full.
- 🔔 **Low battery alerts** so you know to put it on the dock before it dies.
- 🎨 **Lighting for the mouse and the dock.** Turn it on or off, pick a colour or spectrum cycling, and set the brightness.
- 💾 **Saved on the device.** Your lighting and sleep settings are stored on the mouse and dock, so they stay even if you close the app or use another PC.
- 🪶 **Uses almost nothing.** About 2.7 MB of memory and practically no CPU. ([Measured below](#resource-usage).)
- 🪟 **Looks native.** A Windows 11 flyout with acrylic, light and dark mode, and your Windows accent colour.

## Install

1. Download **ViperCompanion.exe** from the [latest release](../../releases/latest).
2. Put it somewhere permanent, for example `Documents\Apps`, and double-click it.
3. Look for the battery number in your tray, next to the clock. If you don't see it, click the **^** arrow and drag it onto the taskbar.

> **"Windows protected your PC"?** The app isn't code-signed, so Windows SmartScreen warns about it the first time. Click **More info**, then **Run anyway**. You can also [build it yourself](#build-it-yourself).

There's no installer and nothing to uninstall. To remove it, turn off **Start with Windows**, quit the app, and delete the file.

## How to use it

| To… | Do this |
| --- | --- |
| Open the panel | Click the tray icon |
| Change a colour | Click a colour dot, or click or drag on the rainbow bar |
| Change brightness | Drag the slider, or scroll over it |
| Turn lighting off | Flip the switch next to *Mouse lighting* or *Dock lighting* |
| Open settings | Click ⚙ in the panel, or right-click the tray icon |
| Close the panel | Click anywhere else, or press Esc |

<div align="center">
<img src="docs/settings-dark.png" width="430" alt="Settings in dark mode">&nbsp;&nbsp;<img src="docs/settings-light.png" width="430" alt="Settings in light mode">
</div>

### Settings

- **Start with Windows**: launch the app when you sign in.
- **Notifications**: alerts when you dock the mouse, when it's full and when it's low.
- **Low battery alert**: the level for the warning (10–30%). You get a second warning at half that level.
- **Auto sleep**: how long the mouse waits before it sleeps. This is saved on the mouse itself.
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

Measured on Windows 11 with the mouse and dock connected:

| | Viper Companion |
| --- | --- |
| CPU while idle | ~1.6 ms per minute (0.003% of one core) |
| Memory (private) | ~2.7 MB |
| Memory (working set) | ~0.2 MB |
| Threads while idle | 2 |
| App size | ~290 KB, one file |
| Leaks | none: handles, GDI and USER objects stay flat across 60 opens of the panel |

To check these numbers on your own PC, run `cargo run --release --example footprint -- 60 20` while the app is running.

## Questions

**It says "Not connected".**
Plug in the dock or the USB receiver, or connect the mouse by cable. The app picks it up automatically within a second.

**It says "Asleep".**
The mouse sleeps to save battery, and a sleeping mouse can't report its level. The app shows the last reading and when it was taken. Move the mouse to wake it.

**My lighting changes don't stick, or get changed back.**
Razer Synapse is probably running. It controls the same lighting and can override it. The app shows a warning when it detects Synapse. Quit Synapse, or remove it from startup.

**Does it work with other Razer mice?**
It's made for and tested on the **Viper Ultimate** (wireless, wired and on the Mouse Dock). Other models aren't supported yet.

**Does it collect data or go online?**
No. The app makes no network connections. The *GitHub* button just opens this page in your browser.

**Where are my settings stored?**
Lighting and auto sleep are stored on the devices. App preferences are in `%APPDATA%\ViperCompanion\settings.ini`.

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
| `src/worker.rs` | Background thread: reads the battery, applies lighting and sends alerts |
| `src/flyout.rs` | Draws the panel and handles clicks and animations |
| `src/main.rs` | Tray icon, windows, settings and Windows integration |
| `src/icon.rs`, `src/gfx.rs`, `src/theme.rs` | Tray icon, drawing helpers and Windows 11 colours |
| `examples/footprint.rs` | Measures the running app's CPU and memory use |
| `examples/probe.rs` | Read-only device check, for troubleshooting |

To regenerate the screenshots in `docs/`, run `viper-companion.exe --screenshots docs`.

## License

[MIT](LICENSE). Not affiliated with or endorsed by Razer Inc. "Razer" and "Viper" are trademarks of Razer Inc.
