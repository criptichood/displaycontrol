# DisplayControl

**Safe, open-source macOS display switching and fallback protection.**

DisplayControl is a native macOS desktop app and companion CLI (`displayctl`) built with **Rust**, **Tauri v2**, **React 19**, and **TypeScript**. It lets you turn built-in or external displays **completely off or on at the OS level** (`CoreGraphics` / `WindowServer`) while keeping your MacBook lid open.

---

## Why DisplayControl?

When using an external monitor with a MacBook, macOS typically forces a compromise:

- **Lid open (dual displays):** Driving both the built-in Retina panel and an external display increases `WindowServer` compositing load, memory bandwidth, and heat.
- **Lid closed (clamshell mode):** Reduces Wi-Fi signal through the aluminum lid, traps heat, hides Touch ID, and can introduce wake delays.

DisplayControl keeps your lid **open** while cleanly disconnecting the built-in display at the OS level, routing everything to your external monitor with automatic safety recovery if that monitor is unplugged.

---

## Key Features

- **OS-Level Display Disconnect:** Turns displays off and back on through CoreGraphics (`CGSConfigureDisplayEnabled`) instead of simply dimming brightness to zero.
- **Spatial Arrangement View:** Visual layout calculated from `CGDisplayBounds` with `Extend` / `Mirror` modes, one-click Primary selection, and a detailed display inspector.
- **Switching Profiles & Policy Rules:** Reusable presets (*Desk Single*, *Dual Studio*, *Portable Built-in*, *Mirror Presentation*) with optional **Open-Lid Clamshell Mode** automation.
- **Resolution & Brightness Panel:** Unified target-display dropdown with HiDPI scaling readout, refresh rate info, and interactive tone preview controls.
- **Menu Bar Tray & Companion CLI (`displayctl`):** Control displays from the desktop window, the macOS menu bar, or scripts in your terminal.
- **Persistent Preferences & Audit Log:** Atomic JSON persistence (`temp + fsync + rename`) for `settings.json` and `state.json`, plus a capped ring-buffer activity log (`events.jsonl`).

---

## Safety by Design

Turning off displays via low-level CoreGraphics APIs requires strict guardrails. DisplayControl enforces multiple independent safety layers:

1. **Never-Blind Guard:** Hard-blocks disabling the sole remaining active display across the UI, Menu Bar tray, CLI, and Rust policy engine. The last active display stays visibly locked on.
2. **Automatic Disconnect Fallback:** A dedicated `CFRunLoop` thread watches `CGDisplayRegisterReconfigurationCallback` with trailing-edge debouncing (`350 ms` default) and re-enables the built-in display if zero external displays remain active.
3. **15-Second Auto-Revert Confirmation:** Turning off a display from the GUI starts a configurable countdown dialog. If unconfirmed, the display automatically turns back on.
4. **Restore on Quit:** When enabled (default), quitting the app restores any disconnected display so you are never left without the background watcher.
5. **Re-Entrancy Protection:** An RAII guard suppresses self-triggered reconfiguration callbacks to prevent feedback loops.

---

## Compatibility & Testing Status

- **Target OS:** macOS 13 (Ventura) or newer.
- **Verified Hardware:** Tested on an **Intel-based MacBook (`x86_64`)** running macOS.
- **Apple Silicon (`arm64`):** Supported by the architecture and Rust build pipeline; community testing and feedback on Apple Silicon Macs are welcome.

---

## Companion CLI (`displayctl`)

`displayctl` is bundled inside `DisplayControl.app/Contents/MacOS/displayctl` and can also be built standalone:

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

---

## Project Structure

```text
displaycontrol/
├── Cargo.toml                 # Root Rust workspace (excludes apps/desktop/src-tauri)
├── Makefile                   # Unified test, dev, CLI, and DMG targets
├── LICENSE                    # MIT License
├── crates/
│   ├── core/                  # Models, pure safety policy, profiles, atomic persistence, event log
│   ├── display/               # DisplayBackend trait, macOS CoreGraphics + watcher, synthetic mock
│   └── cli/                   # Companion `displayctl` binary
├── apps/
│   └── desktop/               # Tauri v2 + React 19 + TypeScript desktop app
│       ├── src/               # Modular views, components, API bridge, and unit tests
│       └── src-tauri/         # Tauri commands, Menu Bar tray, watcher integration
└── scripts/
    ├── sign-macos-app.sh      # Code signing and verification helper
    └── package-macos.sh       # Builds .app, bundles displayctl, creates distributable .dmg
```

---

## Building from Source

### Prerequisites
- macOS 13+
- [Rust](https://rustup.rs/) (stable)
- [Node.js](https://nodejs.org/) 22+ and `npm`
- Xcode Command Line Tools (`xcode-select --install`)

### Common Commands

```bash
# Run the full verification gate (Rust tests, UI unit tests, TS build, Tauri check)
make test

# Launch the native desktop app in development mode
make dev

# Build only the release `displayctl` CLI
make build-cli

# Build the signed macOS .app bundle and distributable .dmg installer
make build-dmg
```

Built installers are written to `dist/DisplayControl-<version>-<arch>.dmg`.

---

## Testing Without Physical External Displays

The `crates/display` crate includes a deterministic `SyntheticDisplayBackend` so `cargo test --workspace` exercises the Never-Blind guard, external-unplug fallback, and Open-Lid Clamshell reconnect logic on any machine or CI runner without modifying real monitors.

---

## Contributing

Issues, bug reports (especially from Apple Silicon or multi-monitor dock setups), and pull requests are welcome. Before opening a PR, please run:

```bash
make test
```

---

## License

Licensed under the [MIT License](LICENSE).
