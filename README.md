<div align="center">

<img src="apps/desktop/src-tauri/icons/128x128.png" alt="DisplayControl icon" width="84" height="84" />

# DisplayControl

**Safe, open-source macOS display switching and fallback protection.**

[![Latest Release](https://img.shields.io/github/v/release/criptichood/displaycontrol?style=flat-square&color=00a8c6)](https://github.com/criptichood/displaycontrol/releases/latest)
[![Build Status](https://img.shields.io/github/actions/workflow/status/criptichood/displaycontrol/build.yml?style=flat-square&label=build)](https://github.com/criptichood/displaycontrol/actions)
[![CI](https://img.shields.io/github/actions/workflow/status/criptichood/displaycontrol/ci.yml?style=flat-square&label=ci)](https://github.com/criptichood/displaycontrol/actions)
[![Platform](https://img.shields.io/badge/platform-macOS%2013%2B-blue?style=flat-square)](https://github.com/criptichood/displaycontrol/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-green?style=flat-square)](LICENSE)

[**Download Latest Release**](https://github.com/criptichood/displaycontrol/releases/latest) | [Screenshots](#screenshots) | [Features](#features) | [Safety](#safety) | [Build from Source](#building-from-source) | [Releases](#releases)

</div>

---

DisplayControl is a native macOS desktop app and companion CLI (`displayctl`) built with Rust, Tauri v2, React 19, and TypeScript. It turns built-in or external displays off and on at the OS level through CoreGraphics while keeping the MacBook lid open, and restores the built-in display automatically when the last external display is disconnected.

---

## Screenshots

| Displays Dashboard | Display Profiles |
| :---: | :---: |
| [![DisplayControl Displays dashboard](docs/assets/screenshots/dashboard.png)](docs/assets/screenshots/dashboard.png) | [![DisplayControl Display Profiles](docs/assets/screenshots/display-profiles.png)](docs/assets/screenshots/display-profiles.png) |
| **Displays dashboard** - arrangement canvas, connected display controls, and safety inspector | **Profiles** - one-click layouts, profile cycling shortcut, and automation rules |

| Resolution and Brightness | Settings and Global Shortcuts |
| :---: | :---: |
| [![DisplayControl Resolution and Brightness](docs/assets/screenshots/resolution-brightness.png)](docs/assets/screenshots/resolution-brightness.png) | [![DisplayControl Settings](docs/assets/screenshots/settings.png)](docs/assets/screenshots/settings.png) |
| **Resolution and Brightness** - scaling, panel brightness, software tone, and live preview | **Settings** - startup behavior, global shortcuts, and CLI reference |

---

## Features

- **OS-level display disconnect:** turns displays off and on through CoreGraphics (`CGSConfigureDisplayEnabled`), not brightness dimming.
- **Display arrangement view:** Extend and Mirror modes, Primary selection, and a per-display inspector.
- **Profiles and automation:** *Desk Single*, *Dual Studio*, *Portable Built-in*, *Mirror Presentation*, and optional **Open-Lid Clamshell Mode**.
- **Brightness and tone panel:** per-display software-brightness support detection, with unsupported external monitors clearly disabled.
- **Global shortcuts:** `⌥P` (configurable) cycles profiles from anywhere while DisplayControl is running; `⌘⌥⇧R` restores all displays. Configure both under Settings > Global Shortcuts.
- **Menu bar tray and companion CLI:** control displays from the tray or the bundled `displayctl` binary.
- **Persistent state and activity log:** settings, display state, and events live under `~/Library/Application Support/DisplayControl/` with atomic writes.
- **In-app diagnostics:** clear the activity log and inspect recent DisplayControl or WindowServer crash reports.

## Safety

1. **Never-Blind Guard:** prevents disabling the last active display across the UI, tray, CLI, and Rust policy engine.
2. **Automatic fallback:** a watcher restores the built-in display when no real display remains active, including after external unplug and sleep/wake transitions.
3. **Pre-action confirmation:** turning off a display from the GUI asks for confirmation before applying the change.
4. **Restore on quit:** enabled by default; quitting restores disconnected displays.
5. **Serialized transactions:** CoreGraphics configuration changes are serialized across threads and processes, and self-triggered callbacks are suppressed.
6. **Intel safe anchor:** a hidden virtual display keeps `WindowServer` alive while the built-in panel is disabled on Intel Macs.

## Download

Get the latest installer from [**GitHub Releases**](https://github.com/criptichood/displaycontrol/releases/latest):

| Platform | Installer | Notes |
| --- | --- | --- |
| **macOS 13+** (Intel and Apple Silicon) | `DisplayControl-<version>-universal.dmg` | Universal app with bundled `displayctl` CLI |

The release build is ad-hoc signed and not notarized. On first launch, right-click **DisplayControl.app** and choose **Open** if macOS blocks it.

## Quick Start

1. Download `DisplayControl-<version>-universal.dmg` from [**Releases**](https://github.com/criptichood/displaycontrol/releases/latest).
2. Open the DMG and drag **DisplayControl.app** into **Applications**.
3. Launch **DisplayControl** and choose a display to toggle or apply a profile.
4. Press `Option+P` anywhere to cycle profiles, including when the window is hidden. Press `Command+Option+Shift+R` to restore all displays.
5. Run the bundled CLI at `/Applications/DisplayControl.app/Contents/MacOS/displayctl`, or install it on your `PATH`.

> **Intel Mac note:** DisplayControl keeps a hidden virtual display anchor active while the built-in display is off, so unplugging the external display cannot leave `WindowServer` with zero displays. Before developing or modifying display on/off behavior on Intel hardware, read the [Intel Display Recovery guide](docs/INTEL_DISPLAY_RECOVERY.md).

## Compatibility

- **macOS 13 (Ventura) or newer:** full support. Verified on an Intel MacBook (`x86_64`); Apple Silicon (`arm64`) is supported by the universal build and community testing is welcome.
- **Linux / Windows:** the UI and CLI compile and run against the in-memory `SyntheticDisplayBackend`; real display control is not implemented outside macOS. See [Platform Support](docs/PLATFORM_SUPPORT.md).

## Building from Source

### Prerequisites

- macOS 13 (Ventura) or newer
- [Rust](https://rustup.rs/) (stable)
- [Node.js](https://nodejs.org/) 22+ and `npm`
- Xcode Command Line Tools (`xcode-select --install`)

### Commands

```bash
# Full verification gate (Rust tests, UI tests, TS build, Tauri check)
make test

# Check that all manifests share the same version
make check-version

# Run the native desktop app in development mode
make dev

# Build only the release displayctl CLI
make build-cli

# Build the signed macOS .app bundle and .dmg installer for this Mac
make build-dmg

# Build a universal Intel + Apple Silicon DMG
make build-dmg-universal
```

Local installers are written to `dist/DisplayControl-<version>-<arch>.dmg`. A universal build requires both Rust targets:

```bash
rustup target add x86_64-apple-darwin aarch64-apple-darwin
```

## Companion CLI (`displayctl`)

`displayctl` is bundled at `DisplayControl.app/Contents/MacOS/displayctl` and can also be built standalone:

```bash
# List connected and app-disabled displays (table or JSON)
displayctl list
displayctl list --json

# Turn off a display safely (refuses if it is the last active screen)
displayctl off builtin
displayctl off external

# Turn on a specific display or restore all connected displays
displayctl on builtin
displayctl on all

# Toggle a display safely
displayctl toggle builtin

# Set the primary (main) display
displayctl primary external

# View active display count and pixel load
displayctl status

# List built-in switching profiles
displayctl profile list
```

## Testing Without Physical External Displays

The `crates/display` crate includes a deterministic `SyntheticDisplayBackend`, so `cargo test --workspace` exercises the Never-Blind guard, external-unplug fallback, and Open-Lid Clamshell reconnect logic without modifying real monitors.

## Releases

- Releases are built by GitHub Actions when a `v*` tag is pushed.
- The release workflow verifies that the tag matches the version in `Cargo.toml`, `apps/desktop/src-tauri/Cargo.toml`, `apps/desktop/package.json`, and `apps/desktop/src-tauri/tauri.conf.json`.
- It runs the test suite, builds a universal macOS app for Intel and Apple Silicon, bundles `displayctl`, signs the app, creates the DMG, and attaches it with `SHA256SUMS.txt` to the GitHub Release.
- The release version is shown in the app sidebar and Settings view, in the tray tooltip, and by `displayctl --version`.

To publish a release:

```bash
# 1. Update the version in all manifests (for example 0.2.0)
# 2. Verify consistency
make check-version
# 3. Commit, tag, and push
git add -A
git commit -m "chore(release): v0.2.0"
git tag v0.2.0
git push origin main
git push origin v0.2.0
```

## Documentation

- [Intel Display Recovery and WindowServer Safety](docs/INTEL_DISPLAY_RECOVERY.md)
- [Platform Support and Parity](docs/PLATFORM_SUPPORT.md)

## Contributing

Issues, bug reports (especially from Apple Silicon or multi-monitor dock setups), and pull requests are welcome. Before opening a PR, run:

```bash
make test
```

## License

Licensed under the [MIT License](LICENSE).

---

<div align="center">

Built by **criptichood**

</div>
