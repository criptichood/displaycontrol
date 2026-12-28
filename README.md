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
2. **Automatic Disconnect Fallback:** A dedicated watcher thread and `CGDisplayRegisterReconfigurationCallback` monitor display changes, read live state through a fresh `displayctl __snapshot` helper process (300 ms poll), skip system/display sleep transitions, and immediately re-enable the built-in display through a fresh `displayctl __rescue` process when no real display remains active.
3. **Pre-Action Confirmation:** Turning off a display from the GUI asks for confirmation first. The OS-level change is only applied after you confirm.
4. **Restore on Quit:** When enabled (default), quitting the app restores any disconnected display so you are never left without the background watcher.
5. **Re-Entrancy Protection:** Serialized CoreGraphics transactions and an RAII guard prevent overlapping or self-triggered reconfiguration callbacks.

---

## Internal Display Disabling & Recovery (Important for Intel Macs)

### How DisplayControl turns the built-in display off

DisplayControl uses macOS's private CoreGraphics/SkyLight call `CGSConfigureDisplayEnabled` inside a standard `CGBeginDisplayConfiguration` / `CGCompleteDisplayConfiguration` transaction (the same mechanism used by BetterDisplay, Lunar, OpenDisplay, ScreenOff, and similar tools). There is no public macOS API for a true software disconnect of a display.

In DisplayControl:

- Turning a display **off** is committed with `kCGConfigureForAppOnly`, so the disabled state automatically reverts if DisplayControl crashes or quits.
- Turning a display **back on** and emergency recovery use `kCGConfigureForSession`.
- Every configuration transaction is serialized with a process mutex and a cross-process `flock` (`display.lock`), and each display toggle is a single transaction.

### Why Intel Macs are different (the problem we hit)

On **Intel Macs**, macOS's soft disconnect does **not** fully put the built-in panel to sleep. This has a severe consequence:

1. The built-in display is software-disabled; only the external display is active.
2. The external display is physically unplugged.
3. WindowServer is left with **zero displays**. On Intel macOS 15 this can make WindowServer abort inside `CGXRestoreDisplayConfiguration` with `abort_for_bad_display_update`, which terminates the graphical session and sends you back to the login screen.
4. The built-in display's `CGDirectDisplayID` can become invalid at the same moment. `CGSConfigureDisplayEnabled` then fails with `kCGErrorIllegalArgument` (1001), so the built-in panel cannot be re-enabled.
5. Result: a **black screen** with no display. Sometimes closing and reopening the lid restores the UI, but this is **not guaranteed**. You may need a full manual reset / force restart.

BetterDisplay documents the same Intel limitation and only enables its automatic built-in-disconnect rule on Apple Silicon. Apple Silicon does not have this problem because it can put a soft-disconnected display into real standby.

### How DisplayControl avoids it: a hidden virtual display anchor

On Intel Macs, before DisplayControl disables the built-in display it creates a tiny hidden virtual display using CoreGraphics' private `CGVirtualDisplay` API:

- Name: **DisplayControl Hidden**
- Vendor ID: `0x4443` (`"DC"`)
- Product/model ID: `0x0001`
- Serial: `0x0001`

The hidden display is created **while the built-in is still on**, given the external display's current mode, and mirrored onto the external display. When the built-in is disabled, the hidden virtual display remains as an active WindowServer surface.

If the external display is unplugged:

- WindowServer still has the hidden anchor display, so it never falls into the zero-display state that aborts WindowServer.
- DisplayControl filters the anchor out of its own topology, so it does not appear in the UI and does not count as an external display.
- The watcher sees that no real display remains active and runs `displayctl __rescue --builtin-id <id>` in a **fresh process** to re-enable the built-in using its remembered raw display ID.
- The rescue uses one `CGSConfigureDisplayEnabled` call per transaction, verifies success by display enumeration (not by unreliable return codes), and falls back to `CGRestorePermanentDisplayConfiguration()` if needed.
- Once the built-in is confirmed active, DisplayControl restores its saved brightness and releases the hidden anchor.

The same anchor is released on normal re-enable and on app exit. Anchor creation/release and rescue results are written to the Activity Log (source `Anchor` / `Watcher`).

### Developer guidance for Intel Macs

> **Do not completely cut off the built-in display on an Intel Mac without keeping a hidden virtual display (or an equivalent always-present surface) alive while it is off.**
>
> If the external display is unplugged while the built-in display is software-disabled, macOS can lose every display and abort WindowServer. The screen can go completely dark, the built-in may fail to re-enable with error `1001`, and closing/reopening the lid may not recover it — a full manual reset may be required. Budget for this before implementing display on/off support on Intel hardware.

DisplayControl's hidden-anchor approach is based on publicly documented behavior and findings from the open-source community, especially:

- Moniturn PR #10 ("unplugging with the built-in screen off no longer ends the session"), which implemented and verified a hidden `CGVirtualDisplay` mirror anchor on an Intel MacBookPro12,1 running macOS 15.8.4.
- The zy0816/ScreenOff, sean-from-japan/KeepLidOpen, RonaldPark89/InternalDisplayOff, and aquitaine/OpenDisplay projects for their documented findings on `CGSGetDisplayList`, cached display IDs, placeholders, and recovery verification.
- BetterDisplay's documentation on Intel soft-disconnection limitations.

---

## Compatibility & Testing Status

- **Target OS:** macOS 13 (Ventura) or newer.
- **Verified Hardware:** Tested on an **Intel-based MacBook (`x86_64`)** running macOS.
- **Apple Silicon (`arm64`):** Supported by the architecture and Rust build pipeline; community testing and feedback on Apple Silicon Macs are welcome.

### Platform Support & Parity (macOS / Linux / Windows)

| Area | macOS | Linux / Windows |
| --- | --- | --- |
| Real display control | Yes (`crates/display/src/macos.rs`) | **No**: `default_backend()` falls back to `SyntheticDisplayBackend` (two fake displays, in-memory) |
| Desktop UI | Full | Compiles/runs as a demo against the synthetic backend; no real display changes |
| CLI (`displayctl`) | Real | Runs against the synthetic backend; each invocation starts with the same two mock displays |
| Watcher / emergency rescue / hidden anchor | Yes | macOS-only (`crates/display/src/macos.rs` is `#[cfg(target_os = "macos")]`) |
| Launch at login | LaunchAgent | Toggle is saved but does nothing (macOS-only `launch_agent` module) |
| Single-instance lock | Yes | Not implemented (macOS-only `app.lock`) |
| Crash/diagnostic reports panel | Reads macOS DiagnosticReports | Returns an empty list |
| Tauri bundle targets | `app`, `dmg` | `tauri.conf.json` uses `"all"`; Tauri builds the native bundle on that OS |

**What was verified for cross-platform compilation**

The non-GUI crates (`displaycontrol-core`, `displaycontrol-display`, `displayctl`) compile cleanly for Linux and Windows:
```bash
cargo check -p displaycontrol-core -p displaycontrol-display -p displayctl --target x86_64-unknown-linux-gnu
cargo check -p displaycontrol-core -p displaycontrol-display -p displayctl --target x86_64-pc-windows-gnu
```
The Tauri desktop shell (`apps/desktop/src-tauri`) keeps macOS-specific code behind `#[cfg(target_os = "macos")]` (LaunchAgent, watcher handle, `RunEvent::Reopen`, fresh-process topology reads, instance lock). Cross-checking the Tauri shell from macOS requires the target platform’s system libraries (WebKitGTK/GTK on Linux, WebView2/Windows SDK on Windows), and Tauri does not support cross-compiling installers; build the desktop installers on the target OS.

**Cross-platform fixes included**
- `default_data_dir()` falls back to `USERPROFILE` on Windows when `HOME` is not set.
- Helper discovery uses `displayctl.exe` on Windows.
- `apps/desktop/src-tauri/icons/icon.ico` was added and the Tauri bundle targets are set to `"all"` for native per-OS bundle generation.

**Remaining parity gaps**
- Real display backends for Linux (X11 RandR / Wayland output management / DRM KMS) and Windows (DisplayConfig API) are not implemented yet.
- The UI still contains macOS-specific labels (e.g. the tray header shortcut `⌘⌥⇧R` and a static machine label in the sidebar).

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
