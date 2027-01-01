# Intel Display Recovery & WindowServer Safety

This document explains why DisplayControl uses a hidden virtual display anchor on Intel Macs and what developers need to know before changing display on/off behavior.

## How DisplayControl turns the built-in display off

DisplayControl uses macOS’s private CoreGraphics/SkyLight call `CGSConfigureDisplayEnabled` inside a standard `CGBeginDisplayConfiguration` / `CGCompleteDisplayConfiguration` transaction. There is no public macOS API for a true software disconnect of a display.

DisplayControl’s rules:

- Turning a display **off** is committed with `kCGConfigureForAppOnly`, so the disabled state automatically reverts if DisplayControl crashes or quits.
- Turning a display **back on** and emergency recovery use `kCGConfigureForSession`.
- Every configuration transaction is serialized with a process mutex and a cross-process `flock` (`display.lock`).
- Each rescue toggle is sent as a single transaction with one `CGSConfigureDisplayEnabled` call.

## The Intel-specific failure mode

On **Intel Macs**, macOS’s soft disconnect does not fully put the built-in panel to sleep. If the external display is unplugged while the built-in display is software-disabled:

1. Only the external display was active, and it is now gone.
2. `WindowServer` is left with **zero displays**.
3. On Intel macOS 15, `WindowServer` can abort inside `CGXRestoreDisplayConfiguration` with `abort_for_bad_display_update`, terminating the graphical session and returning the user to the login screen.
4. The built-in display’s `CGDirectDisplayID` can become invalid at the same moment. `CGSConfigureDisplayEnabled` then returns `kCGErrorIllegalArgument` (1001), and the panel cannot be re-enabled.
5. The Mac is left with a **black screen**. Closing and reopening the lid may restore the UI, but it is **not guaranteed**; a full manual reset / force restart may be required.

BetterDisplay documents the same Intel limitation and restricts its automatic built-in-disconnect rule to Apple Silicon, where soft-disconnected displays can enter real standby.

## The fix: a hidden virtual display anchor

Before disabling the built-in display on Intel Macs, DisplayControl creates a tiny hidden virtual display using CoreGraphics’s private `CGVirtualDisplay` API:

| Property | Value |
| --- | --- |
| Name | `DisplayControl Hidden` |
| Vendor ID | `0x4443` (`"DC"`) |
| Product / model ID | `0x0001` |
| Serial | `0x0001` |

The anchor is created **while the built-in display is still on**, configured to the external display’s current mode, and mirrored onto the external display. It stays active as a `WindowServer` surface while the built-in display is disabled.

If the external display is unplugged:

1. `WindowServer` still has the hidden anchor, so it never reaches the zero-display state that causes the abort.
2. `topology()` filters the anchor out, so it never appears in the UI, counts as an external display, or affects the Never-Blind guard.
3. The watcher reads fresh state through `displayctl __snapshot` and detects that no real display remains active.
4. It runs `displayctl __rescue --builtin-id <id>` in a fresh process to re-enable the built-in display using its remembered raw display ID.
5. The rescue verifies success through display enumeration (not return codes) and falls back to `CGRestorePermanentDisplayConfiguration()`.
6. Once the built-in display is confirmed active, DisplayControl restores its saved brightness (with retries and a persisted fallback file so a crash/wake race can never leave the panel active but at zero brightness) and releases the hidden anchor.

The anchor is also released on a normal re-enable and on app exit. Anchor creation/release and rescue outcomes are recorded in the Activity Log under sources `Anchor` and `Watcher`.

## Waking from sleep / black-screen recovery

If the external display stays dark after wake while the built-in display is software-disabled, press the profile-cycle shortcut (`Option+P` by default, configurable in Settings). Because the app keeps running in the background, the shortcut cycles to a profile that re-enables the built-in display (and can re-enable the external display on the next press). The same recovery path is available from the tray menu (**Switch Profile**) and the Profiles view.

## Developer guidance for Intel Macs

> **Do not completely cut off the built-in display on an Intel Mac without keeping a hidden virtual display (or equivalent always-present surface) alive while it is off.**
>
> If the external display is unplugged while the built-in display is software-disabled, macOS can lose every display and abort `WindowServer`. The screen can go completely dark, the built-in display may fail to re-enable with error `1001`, and closing/reopening the lid may not recover it. A full manual reset may be required.

## References

- [Moniturn PR #10](https://github.com/zolferfigueiredo/moniturn/pull/10) — implemented and verified a hidden `CGVirtualDisplay` mirror anchor on an Intel MacBookPro12,1 running macOS 15.8.4.
- [zy0816/ScreenOff](https://github.com/zy0816/ScreenOff) — documented `CGSGetDisplayList`, cached display IDs, `unkn`/`virt` placeholders, and enumeration-based verification.
- [sean-from-japan/KeepLidOpen](https://github.com/sean-from-japan/KeepLidOpen) — documented cached-ID enable and stale long-lived process behavior.
- [RonaldPark89/InternalDisplayOff](https://github.com/RonaldPark89/InternalDisplayOff) — documented built-in restore retries and pending re-disable across unplug/replug.
- [aquitaine/OpenDisplay](https://github.com/aquitaine/OpenDisplay) — documented raw display-ID probing and stranded-display recovery.
- [BetterDisplay Guide](https://betterdisplay.pro/guide/tutorials/external-monitors-with-open-macbook) — documented Intel soft-disconnection limitations.
