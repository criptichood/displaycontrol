# Platform Support & Parity

## Summary

DisplayControl has a native, real display backend only on **macOS**. Linux and Windows builds compile and run the desktop UI and CLI against an in-memory `SyntheticDisplayBackend` with two mock displays.

## Feature parity

| Area | macOS | Linux / Windows |
| --- | --- | --- |
| Real display control | Yes (`crates/display/src/macos.rs`) | **No** — `default_backend()` returns `SyntheticDisplayBackend` (two fake displays) |
| Desktop UI | Full | Runs as a demo against the synthetic backend; no real display changes |
| CLI (`displayctl`) | Real | Operates on the synthetic backend; each invocation starts with the same two mock displays |
| Watcher / emergency rescue / hidden anchor | Yes | Not compiled (`macos.rs` is `#[cfg(target_os = "macos")]`) |
| Launch at login | LaunchAgent | Toggle is saved but has no effect |
| Single-instance lock | Yes | Not implemented |
| Crash / diagnostic reports panel | Reads macOS DiagnosticReports | Returns an empty list |
| Tauri bundle targets | `app`, `dmg` | `tauri.conf.json` uses `"all"`; Tauri builds the native bundle on that OS |

## Verified compilation

The non-GUI workspace crates (`displaycontrol-core`, `displaycontrol-display`, `displayctl`) were checked for both targets:

```bash
cargo check -p displaycontrol-core -p displaycontrol-display -p displayctl --target x86_64-unknown-linux-gnu
cargo check -p displaycontrol-core -p displaycontrol-display -p displayctl --target x86_64-pc-windows-gnu
```

Both completed successfully.

The Tauri desktop shell keeps macOS-only code behind `#[cfg(target_os = "macos")]`:

- `launch_agent` module and LaunchAgent setup
- watcher handle and macOS topology watcher
- `RunEvent::Reopen`
- fresh-process topology reads
- single-instance lock

Cross-checking the Tauri shell from macOS requires the target platform’s libraries (WebKitGTK/GTK on Linux, WebView2/Windows SDK on Windows), and Tauri does not cross-compile installers. Build desktop installers on the target OS.

## Platform notes

- `default_data_dir()` uses `~/Library/Application Support/DisplayControl` on macOS, `~/.config/displaycontrol` on Linux, and falls back to `USERPROFILE` on Windows when `HOME` is unset.
- Helper discovery uses `displayctl.exe` on Windows.
- `apps/desktop/src-tauri/icons/icon.ico` is included for Windows bundling.
- Linux desktop builds require the usual Tauri dependencies (WebKitGTK/GTK, AppIndicator, librsvg, patchelf).
- Windows desktop builds require WebView2 and the MSVC build tools.

## Known parity gaps

- No native display backends for Linux (X11 RandR / Wayland output management / DRM KMS) or Windows (DisplayConfig API).
- The UI still contains macOS-specific labels such as the `⌘⌥⇧R` tray shortcut and a static machine label in the sidebar.
