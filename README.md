# DisplayControl

**Safe, open-source macOS display switching and fallback protection.**

DisplayControl is a native macOS desktop app and companion CLI (`displayctl`) built with Rust, Tauri v2, React 19, and TypeScript. It turns built-in or external displays off and on at the OS level through CoreGraphics while keeping the MacBook lid open, and restores the built-in display automatically when the last external display is disconnected.

## Why DisplayControl?

Using an external monitor with a MacBook usually means choosing between two compromises:

- **Lid open (dual displays):** the built-in Retina panel stays active, adding `WindowServer` compositing load, memory bandwidth, and heat.
- **Lid closed (clamshell):** the lid blocks Wi-Fi, traps heat, hides Touch ID, and can add wake delays.

DisplayControl keeps the lid open, disconnects the built-in display cleanly, and protects against leaving you with no active screen.

## Features

- **OS-level display disconnect** through CoreGraphics (`CGSConfigureDisplayEnabled`), not brightness dimming.
- **Display arrangement view** with Extend/Mirror modes, Primary selection, and a display inspector.
- **Profiles and automation** including *Desk Single*, *Dual Studio*, *Portable Built-in*, *Mirror Presentation*, and optional **Open-Lid Clamshell Mode**.
- **Brightness and tone panel** with per-display software-brightness support detection (unsupported external monitors are disabled).
- **Menu bar tray and companion CLI** (`displayctl`).
- **Global shortcuts** — `⌥P` (configurable) cycles profiles from anywhere while DisplayControl is running; `⌘⌥⇧R` restores all displays. Useful for switching back to the built-in display after waking into a dark external-only session. Configure both under Settings → Global Shortcuts.
- **Persistent settings and activity log** (`settings.json`, `state.json`, `events.jsonl`) with atomic writes.
- **In-app diagnostics**: clear the activity log and inspect recent DisplayControl / WindowServer crash reports.

## Safety

1. **Never-Blind Guard** — prevents disabling the last active display across the UI, tray, CLI, and Rust policy engine.
2. **Automatic fallback** — a watcher restores the built-in display when no real display remains active, including after external unplug and sleep/wake transitions.
3. **Pre-action confirmation** — turning off a display from the GUI asks for confirmation before applying the change.
4. **Restore on quit** — enabled by default; quitting restores disconnected displays.
5. **Serialized transactions** — CoreGraphics configuration changes are serialized across threads and processes, and self-triggered callbacks are suppressed.

## Compatibility

- **macOS 13 (Ventura) or newer** — full support. Verified on an Intel MacBook (`x86_64`); Apple Silicon (`arm64`) is supported by the build pipeline, and community testing is welcome.
- **Linux / Windows** — the UI and CLI compile and run against the in-memory `SyntheticDisplayBackend`; real display control is not implemented outside macOS. See [Platform Support](docs/PLATFORM_SUPPORT.md).

> **Intel Mac note:** DisplayControl keeps a hidden virtual display anchor active while the built-in display is off, so unplugging the external display cannot leave `WindowServer` with zero displays. Before developing or modifying display on/off behavior on Intel hardware, read the [Intel Display Recovery guide](docs/INTEL_DISPLAY_RECOVERY.md).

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

# Run the native desktop app in development mode
make dev

# Build only the release displayctl CLI
make build-cli

# Build the signed macOS .app bundle and .dmg installer
make build-dmg
```

Installers are written to `dist/DisplayControl-<version>-<arch>.dmg`.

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

## Documentation

- [Intel Display Recovery & WindowServer Safety](docs/INTEL_DISPLAY_RECOVERY.md)
- [Platform Support & Parity](docs/PLATFORM_SUPPORT.md)

## Contributing

Issues, bug reports (especially from Apple Silicon or multi-monitor dock setups), and pull requests are welcome. Before opening a PR, run:

```bash
make test
```

## License

Licensed under the [MIT License](LICENSE).
