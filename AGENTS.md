# AGENTS.md

macOS desktop app + CLI for OS-level display switching, with safety guardrails. Rust workspace (`crates/core`, `crates/display`, `crates/cli`) plus a Tauri v2 + React 19 + TypeScript app in `apps/desktop`.

## Verification gate

```bash
make test                  # cargo test --workspace + npm test && npm run build + tauri cargo check
make test-rust             # root workspace tests only
make test-ui               # cd apps/desktop: node --experimental-strip-types --test src/lib/format.test.ts && npm run build
make check-tauri           # cd apps/desktop/src-tauri: cargo check
```

Run focused tests normally:
- Rust: `cargo test -p displaycontrol-core policy` (or `-p displaycontrol-display`, `-p displayctl`).
- Frontend: `cd apps/desktop && npm test`; `npm run typecheck` for `tsc --noEmit` alone.

There is no CI or lint script; the Makefile gate is the source of truth.

## Build/run

- `make dev` → `cd apps/desktop && npm run tauri dev` (Vite on strict port `1420`).
- **Never build the desktop app with plain `cargo build --release`.** Tauri must be built with the `custom-protocol` feature (the Tauri CLI / `make build-dmg` does this automatically; manual release builds need `cargo build --release --features custom-protocol`). Without it Tauri compiles in dev mode and loads `http://localhost:1420` instead of embedded `dist/`, which can display an unrelated local Vite app.
- `make build-cli` → `cargo build --release -p displayctl` (note: package name is `displayctl`, not the directory name `cli`). Binary at `target/release/displayctl`.
- `make build-dmg` → `scripts/package-macos.sh`: builds release CLI, builds Tauri `.app`, copies `displayctl` into `Contents/MacOS/`, signs it, builds custom DMG into `dist/DisplayControl-<version>-<arch>.dmg`. Ad-hoc signing (`-`) unless `SIGN_IDENTITY` is set. macOS-only.
- `make status` → `cargo run -p displayctl -- list`.

## Structural gotchas

- **Two separate Cargo projects.** Root `Cargo.toml` excludes `apps/desktop/src-tauri`, which has its own `Cargo.toml` and `Cargo.lock` and its own `target/` dir. Root `cargo test --workspace` does NOT compile or test the Tauri app; always also run `make check-tauri`.
- **Root tests never touch real displays.** `crates/display` selects `MacosDisplayBackend` on macOS and `SyntheticDisplayBackend` elsewhere via `default_backend()`; all tests use pure policy or the synthetic backend. Running the app or `displayctl` on macOS does mutate real displays.
- **Private macOS APIs.** `crates/display/src/macos.rs` calls private CoreGraphics/SkyLight symbols (`CGSConfigureDisplayEnabled`) via `extern "C"`, compiles only under `#[cfg(target_os = "macos")]`, and owns the `CFRunLoop` watcher thread. Keep unsafe/FFI changes there and re-run on macOS.
- **Tauri commands are mirrored in the frontend.** Adding/changing a command requires updating `invoke_handler!` in `apps/desktop/src-tauri/src/lib.rs` and the wrapper in `apps/desktop/src/lib/api.ts`. `api.ts` checks `__TAURI_INTERNALS__` and returns hard-coded fixtures outside Tauri so plain `vite`/browser preview works.
- **Backend→UI events:** `display-topology-changed` (full topology payload) and `display-auto-recovered` (note string), emitted from the watcher callback in `lib.rs` and subscribed via `listenTopologyChanged` / `listenAutoRecovered`.
- **State lives outside the repo** at `~/Library/Application Support/DisplayControl/`: `settings.json`, `state.json`, `events.jsonl` (capped ring buffer), and transient `builtin_brightness.save` while the built-in panel is dimmed for a disable. Use atomic write helpers (`write_json_atomic`, `read_json_or_default`) in `crates/core/src/settings.rs`; corrupt/missing JSON silently resets to defaults. Never discard or overwrite the saved brightness with `0.0`; restore retries and persists across crashes so the panel cannot stay physically black while CoreGraphics reports it active.

## Safety invariants (do not bypass)

- **Never-Blind guard:** `validate_set_enabled` in `crates/core/src/policy.rs` rejects disabling the last active display. It is enforced in both display backends, the Tauri commands, and the CLI; UI locks the remaining display on. New display-off paths must go through this policy check.
- **Fallback/recovery:** external unplug/reconnect edge logic in `evaluate_fallback` / `evaluate_fallback_edge` (`crates/core/src/policy.rs`) drives auto-restore of the built-in panel and Open-Lid Clamshell. `DisplayInfo.is_asleep` distinguishes sleep from unplug; the watcher skips auto actions during sleep/wake and uses `settings.debounce_ms` / `wake_settle_ms` as minimum stability windows before acting. Reconfiguration callbacks are suppressed during self-triggered changes (`ReconfigGuard` in `macos.rs`).
- **Serialized display configuration / sleep safety:** all CoreGraphics config transactions go through `config_lock` (process mutex + cross-process `display.lock` flock) in `macos.rs`; `apply_display_changes` applies profile diffs in one transaction. Disable transactions use `kCGConfigureForAppOnly` so a crash/quit reverts them; enables/rescue use `kCGConfigureForSession`. While the built-in display is off, the watcher holds IOPM display+system sleep assertions and an App Nap activity token (`DisplaySleepGuard` / `AppNapGuard`). Tauri commands are `async` so CoreGraphics calls do not block the app main thread.
- **Fresh-process state & rescue:** the watcher reads state via `displayctl __snapshot` and restores a stranded built-in via `displayctl __rescue --builtin-id <id>` (both hidden CLI commands, JSON output). The rescue uses one `CGSConfigureDisplayEnabled` call per transaction, verifies by display enumeration (not return codes), and falls back to `CGRestorePermanentDisplayConfiguration()`.
- **Intel caveat / hidden anchor:** BetterDisplay and other tools document that macOS soft-disconnect on Intel Macs does not fully sleep the panel, and physically unplugging the external or closing the lid while the built-in is disconnected can leave the Mac without a usable display. To prevent WindowServer from ending up with zero displays (which aborts WindowServer/logs out and invalidates the built-in ID), `prepare_builtin_disable` creates a hidden `CGVirtualDisplay` anchor (vendor `0x4443`, model `0x0001`, name "DisplayControl Hidden") mirrored to the active external before disabling the built-in. The anchor is filtered out of `topology()` and is released when the built-in is re-enabled. This mirrors the Moniturn 0.3.3 fix for Intel Macs.
- **Restore on quit:** `settings.restore_on_quit` is honored on tray Quit and `RunEvent::Exit` in `lib.rs`; if you add new exit paths, call `restore_if_configured()`.
- Poisoned mutexes are recovered with `.unwrap_or_else(|e| e.into_inner())`: follow that pattern instead of `.expect()`.

## Frontend conventions

- Frontend tests run with Node's native test runner + `--experimental-strip-types` (Node 22.6+ type stripping, imports must use explicit `.ts` extensions). `tsconfig.json` excludes `src/**/*.test.ts` from `tsc`, and adding a test file requires adding its path to the `test` script in `apps/desktop/package.json`: the script names one file explicitly, it does not glob.
- `npm run build` is `tsc --noEmit && vite build` (strict TS, `noUnusedLocals`, `noUnusedParameters`).
- `App.tsx` holds view switching and shared state; views live in `src/views/`, shared UI in `src/components/`, styles split under `src/styles/` (no Tailwind/CSS framework).

## Cross-platform status

`crates/core`, `crates/display` and `crates/cli` compile on Linux and Windows (`cargo check --target x86_64-unknown-linux-gnu` / `x86_64-pc-windows-gnu`), but only macOS has a real display backend. Non-macOS builds use `SyntheticDisplayBackend` (two fake displays) and the Tauri shell's macOS-only code is cfg-gated. See README "Platform Support & Parity" before changing platform behavior.

## Release and versioning

- Keep the version identical in `Cargo.toml` (`[workspace.package]`), `apps/desktop/src-tauri/Cargo.toml`, `apps/desktop/package.json`, `apps/desktop/src-tauri/tauri.conf.json`, and both `Cargo.lock` files.
- `make check-version` (`scripts/check-version.py`) verifies all manifests and lock files, and CI compares them with the release tag.
- Pushing a `v*` tag runs `.github/workflows/build.yml`, which builds the universal macOS DMG (Intel + Apple Silicon), bundles `displayctl`, verifies the signatures and architectures, and publishes the GitHub Release with `SHA256SUMS.txt`.
- The app version comes from `package.json` via Vite (`__APP_VERSION__`) and from `CARGO_PKG_VERSION` in Rust. Do not hardcode a second product version in the UI.

## Local-only material

`IMPLEMENTATION_PLAN.md` and `prototypes/` are gitignored and not part of the shipped app. `prototypes/displaycontrol/` is a simulated vanilla HTML prototype; do not treat it as production code, and don't expect changes there to affect the real app.
