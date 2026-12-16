# Changelog

## 1.1.1 (2026-12-16)

- **Smarter time to full:** learns how fast your mouse charges at each level, including the slower last 20%, instead of drawing a straight line. It shows as soon as you dock the mouse once it has learned, adjusts when a charge runs faster or slower than usual, and keeps up as the battery ages. Until it has seen enough, it says *Learning how fast it charges* instead of guessing.

## 1.1.0 (2026-12-15)

- **Time left:** the battery card now says how long the battery will last, or when it will be full. The estimate learns from how you use the mouse.
- **Battery history:** click the battery card for a graph of the last 24 hours or 7 days.
- **Battery saver:** turn the mouse lighting off when the battery is low, or whenever it's not charging. It comes back by itself when it charges.
- **Performance tab:** edit your DPI stages (up to 5, from 100 to 20,000) and pick the polling rate (125, 500 or 1000 Hz). Saved on the mouse.
- **Breathing effect** for the mouse and the dock.
- **Match:** give the dock the same lighting as the mouse.
- **Keyboard and screen readers:** Tab, Shift+Tab, Enter, Space and the arrow keys work everywhere, with a focus ring. Narrator and other screen readers can read and use every control.
- Low battery alert and Auto sleep moved to the new Battery page. Firmware version moved to Settings.
- Right-click menu: new *Battery history* item.
- Releases now include a GitHub build attestation, so you can check the exe was built from this repository.

## 1.0.0 (2026-12-15)

First public release.

- Battery percentage in the tray, as a number or a battery icon.
- Shows when the mouse is charging on the dock or by cable. Notifies you when you dock it, when it's full and when it's low.
- Lighting for the mouse and the dock: on/off, 9 preset colours, spectrum cycling, any custom colour and brightness.
- Lighting and the auto-sleep timer are saved on the mouse and dock themselves.
- Windows 11 flyout with acrylic, light and dark mode, and your Windows accent colour (or Razer green).
- Settings: start with Windows, notifications, low-battery level, auto-sleep, accent colour, tray icon style.
- Warns you when Razer Synapse is running, because it can override the lighting.
- Built for near-zero resource use: no polling while the mouse is away or the screen is off, Windows Efficiency mode when idle, about 2.7 MB of memory.
