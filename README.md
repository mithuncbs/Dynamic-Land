<div align="center">

<img src="package/content/Assets/logo.png" width="96" alt="Dynamic Land logo">

# Dynamic Land

**A Windows 11 Dynamic Island, desktop widgets, and a customizable glass taskbar — built with Rust.**

![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
![Rust](https://img.shields.io/badge/Built%20with-Rust-orange)
![License](https://img.shields.io/badge/License-MIT-blue)

</div>

Dynamic Land brings a customizable, always-available island to the top of your Windows desktop. It puts music, notifications, search, quick controls, notes, reminders, and useful tools in one compact interface. You can also enable its optional taskbar replacement and desktop widgets.

## Features

### Dynamic Island

- **Music:** media controls, playback progress, volume, optional synced lyrics, and an animated sound-reactive wave behind the music card.
- **Notifications:** view Windows notifications inside the island and open the related app.
- **Search:** quickly find and launch apps, settings, and files. The default shortcut is `Alt + Space`.
- **Quick Controls:** access supported system controls such as volume, brightness, Wi-Fi, Bluetooth, and Night Light.
- **Calendar and reminders:** view the calendar and create natural-language reminders.
- **Notes and clipboard:** keep notes and browse, search, pin, or reuse clipboard history.
- **File shelf:** temporarily collect files and drag or copy them to another location.
- **Widgets and tools:** access weather, drive information, a timer, screenshots, and file conversion tools.
- **More panels:** AI shortcuts, wallpapers, task manager, screen-time tracking, and a to-do list.

### Customizable taskbar / dock

Enable the optional dock from Settings to replace the Windows taskbar with a customizable bar. It supports pinned and running apps, window previews, tray icons, notification badges, a clock, battery information, and configurable placement and visibility.

Additional taskbar controls include:

- Windows Search and Task View buttons.
- A quick-settings button, with appearance that follows the selected Dynamic Land theme.
- Configurable battery-click behavior: Windows Quick Settings or Dynamic Land controls.
- Clicking the dock clock/date opens Dynamic Land's notification panel.
- App reordering, drag-and-drop file opening, and taskbar recovery if Dynamic Land exits unexpectedly.

### Desktop widgets

Place a clock, date, and memory-usage widget directly on the desktop. Widgets can be enabled individually and customized with:

- Overall widget size and opacity.
- Optional glass-card background or transparent text-only appearance.
- Independent positions, drag-to-move, position locking, and click-through mode.

### Appearance and accessibility

- Multiple visual themes, including glass-style appearances.
- Adjustable opacity and accent colors.
- Multiple monitor support for the island and dock.
- Options to hide or minimize the island over fullscreen or maximized content.
- Interface translations included in the project.

## Screenshots

The screenshots below are included in [`docs/pictures`](docs/pictures/).

| Music | Search | Quick Controls |
|---|---|---|
| ![Music panel](docs/pictures/music.png) | ![Search panel](docs/pictures/search.png) | ![Quick Controls](docs/pictures/controls.png) |

| Desktop widgets | Dock | Notifications |
|---|---|---|
| ![Desktop widgets](docs/pictures/desktop.png) | ![Dock](docs/pictures/dock.png) | ![Notifications](docs/pictures/notifications.png) |

## Requirements

- Windows 11, 64-bit.
- For building: Rust (stable) and the Visual Studio C++ Build Tools / Windows SDK.
- The optional `identity` build feature requires the Windows SDK and is used for the packaged identity needed by Windows notification integration. See [`BUILD.md`](BUILD.md).

## Download and run

Download the Windows executable or installer attached to the project's GitHub Release. If a portable archive is provided, extract it and run `DynamicLand.exe`.

> Release assets and installation steps depend on the release package. Check the release description for the exact files and any first-run requirements.

## Build from source

Open PowerShell in the repository directory:

```powershell
cargo test --locked
cargo build --release --locked
```

The executable is created at:

```text
target\release\DynamicLand.exe
```

To build with package identity support for Windows notifications:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/make-package.ps1
cargo build --release --locked --features identity
```

See [`BUILD.md`](BUILD.md) for the full Windows packaging and identity setup instructions.

## Configuration and data

Dynamic Land's options are available from its Settings window and tray/taskbar context menus. The application stores its configuration and feature data locally on the PC. The exact data location depends on the installation type; use the app's data/about settings where available to open its data folder.

## Keyboard shortcuts

| Shortcut | Action |
|---|---|
| `Alt + Space` | Open Search (default; configurable) |
| `Ctrl + Print Screen` | Open the screenshot capture tool (default; configurable) |
| `Space` in File Explorer | Preview the selected file when file preview is enabled |
| `Win + 1` … `Win + 9` | Activate dock apps when the Dynamic Land dock is enabled |

## Troubleshooting

- **Windows notifications are unavailable:** build and install the identity-enabled package as described in [`BUILD.md`](BUILD.md), then grant notification access when prompted.
- **The dock does not appear:** check that the dock is enabled in Settings and that its monitor/visibility options are configured as expected.
- **The music card does not show a player:** the player must expose its session through Windows media controls.
- **Windows taskbar needs to be restored:** use the dock or tray context menu to restore it. Dynamic Land also includes recovery behavior if the app exits unexpectedly.

For bugs, include your Windows version, steps to reproduce, and relevant logs or screenshots when opening an issue.

## Project structure

- `src/` — application, UI, rendering, system integration, and feature modules.
- `res/` — application resources.
- `package/` and `scripts/` — Windows package and setup scripts.
- `docs/` — project documentation and screenshots.

## Contributing

Contributions and bug reports are welcome. Please keep pull requests focused, describe the behavior being changed, and test on Windows 11 where possible. Review [`CONTRIBUTING.md`](CONTRIBUTING.md) before submitting a pull request.

## License

This project is licensed under the [MIT License](LICENSE). Third-party logos and marks remain the property of their respective owners; see the relevant notices and license files in the repository.
