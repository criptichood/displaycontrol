//! Native macOS CoreGraphics + SkyLight (`CGSConfigureDisplayEnabled`) backend.

use crate::{DisplayBackend, DisplayError};
use displaycontrol_core::{
    evaluate_fallback, validate_set_enabled, ArrangeMode, DisplayBounds, DisplayInfo,
    DisplayTopology, FallbackAction, Settings,
};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type CGDirectDisplayID = u32;
type CGError = i32;
type CGDisplayConfigRef = *mut c_void;
type CGDisplayModeRef = *const c_void;
type CFUUIDRef = *const c_void;
type CFStringRef = *const c_void;
type CFRunLoopRef = *mut c_void;
type CGDisplayChangeSummaryFlags = u32;
type CGDisplayReconfigurationCallBack = extern "C" fn(
    display: CGDirectDisplayID,
    flags: CGDisplayChangeSummaryFlags,
    user_info: *mut c_void,
);

const K_CG_CONFIGURE_FOR_SESSION: u32 = 1;
const K_CG_DISPLAY_BEGIN_CONFIGURATION_FLAG: u32 = 1 << 0;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGGetOnlineDisplayList(
        max_displays: u32,
        online_displays: *mut CGDirectDisplayID,
        display_count: *mut u32,
    ) -> CGError;
    fn CGDisplayIsBuiltin(display: CGDirectDisplayID) -> bool;
    fn CGDisplayIsMain(display: CGDirectDisplayID) -> bool;
    fn CGDisplayIsActive(display: CGDirectDisplayID) -> bool;
    fn CGDisplayBounds(display: CGDirectDisplayID) -> CGRect;
    fn CGDisplayVendorNumber(display: CGDirectDisplayID) -> u32;
    fn CGDisplayModelNumber(display: CGDirectDisplayID) -> u32;
    fn CGDisplaySerialNumber(display: CGDirectDisplayID) -> u32;
    fn CGDisplayCopyDisplayMode(display: CGDirectDisplayID) -> CGDisplayModeRef;
    fn CGDisplayModeGetPixelWidth(mode: CGDisplayModeRef) -> usize;
    fn CGDisplayModeGetPixelHeight(mode: CGDisplayModeRef) -> usize;
    fn CGDisplayModeGetWidth(mode: CGDisplayModeRef) -> usize;
    fn CGDisplayModeGetRefreshRate(mode: CGDisplayModeRef) -> f64;
    fn CGDisplayModeRelease(mode: CGDisplayModeRef);
    fn CGBeginDisplayConfiguration(config: *mut CGDisplayConfigRef) -> CGError;
    fn CGCompleteDisplayConfiguration(config: CGDisplayConfigRef, option: u32) -> CGError;
    fn CGCancelDisplayConfiguration(config: CGDisplayConfigRef) -> CGError;
    fn CGConfigureDisplayOrigin(
        config: CGDisplayConfigRef,
        display: CGDirectDisplayID,
        x: i32,
        y: i32,
    ) -> CGError;
    fn CGSConfigureDisplayEnabled(
        config: CGDisplayConfigRef,
        display: CGDirectDisplayID,
        enabled: bool,
    ) -> CGError;
    fn CGDisplayRestoreColorSyncSettings();
    fn CGDisplayRegisterReconfigurationCallback(
        callback: CGDisplayReconfigurationCallBack,
        user_info: *mut c_void,
    ) -> CGError;
    fn CGDisplayRemoveReconfigurationCallback(
        callback: CGDisplayReconfigurationCallBack,
        user_info: *mut c_void,
    ) -> CGError;
}

#[link(name = "ColorSync", kind = "framework")]
extern "C" {
    fn CGDisplayCreateUUIDFromDisplayID(display: CGDirectDisplayID) -> CFUUIDRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFUUIDCreateString(alloc: *const c_void, uuid: CFUUIDRef) -> CFStringRef;
    fn CFStringGetCString(
        the_string: CFStringRef,
        buffer: *mut i8,
        buffer_size: isize,
        encoding: u32,
    ) -> bool;
    fn CFRelease(cf: *const c_void);
    fn CFRunLoopGetCurrent() -> CFRunLoopRef;
    fn CFRunLoopRun();
    fn CFRunLoopStop(rl: CFRunLoopRef);
}

static SELF_RECONFIGURING: AtomicBool = AtomicBool::new(false);

/// Panic-safe RAII guard ensuring `SELF_RECONFIGURING` is always reset.
struct ReconfigGuard;

impl ReconfigGuard {
    fn enter() -> Self {
        SELF_RECONFIGURING.store(true, Ordering::SeqCst);
        Self
    }
}

impl Drop for ReconfigGuard {
    fn drop(&mut self) {
        SELF_RECONFIGURING.store(false, Ordering::SeqCst);
    }
}

struct WatcherContext {
    pending: Arc<AtomicBool>,
    tx: std::sync::mpsc::Sender<()>,
}

extern "C" fn reconfig_callback(
    _display: CGDirectDisplayID,
    flags: CGDisplayChangeSummaryFlags,
    user_info: *mut c_void,
) {
    // Ignore begin-configuration-only bursts and self-triggered changes.
    if (flags & K_CG_DISPLAY_BEGIN_CONFIGURATION_FLAG) != 0 {
        return;
    }
    if SELF_RECONFIGURING.load(Ordering::SeqCst) || user_info.is_null() {
        return;
    }

    let ctx = unsafe { &*(user_info as *const WatcherContext) };
    // Schedule a trailing-edge evaluation so rapid [disable, unplug] bursts
    // never drop the final state.
    if !ctx.pending.swap(true, Ordering::SeqCst) {
        let _ = ctx.tx.send(());
    }
}

fn process_topology_event(
    settings: &Arc<Mutex<Settings>>,
    on_change: &Arc<dyn Fn(DisplayTopology, Option<String>) + Send + Sync>,
) {
    let backend = MacosDisplayBackend::new();
    let Ok(topo) = backend.topology() else {
        return;
    };
    let cfg = settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();

    let mut recovery_note: Option<String> = None;
    match evaluate_fallback(&topo, &cfg, false) {
        FallbackAction::RestoreBuiltin { cg_id, reason } => {
            let _guard = ReconfigGuard::enter();
            let _ = backend.set_display_enabled(cg_id, true);
            let _ = backend.set_primary(cg_id);
            recovery_note = Some(format!("Auto-restored built-in display ({reason})"));
        }
        FallbackAction::ApplyOpenLidClamshell {
            builtin_cg_id,
            external_cg_id,
        } => {
            let _guard = ReconfigGuard::enter();
            let _ = backend.set_primary(external_cg_id);
            let _ = backend.set_display_enabled(builtin_cg_id, false);
            recovery_note = Some("Open-Lid Clamshell auto-disabled built-in display".to_string());
        }
        FallbackAction::None => {}
    }

    let updated = backend.topology().unwrap_or(topo);
    on_change(updated, recovery_note);
}

/// Handle for stopping the background macOS `CFRunLoop` display watcher cleanly.
pub struct DisplayWatcherHandle {
    run_loop: usize,
}

impl DisplayWatcherHandle {
    pub fn stop(&self) {
        if self.run_loop != 0 {
            unsafe {
                CFRunLoopStop(self.run_loop as CFRunLoopRef);
            }
        }
    }
}

/// Starts a dedicated `CFRunLoop` thread + trailing-edge debounce worker monitoring
/// `CGDisplayRegisterReconfigurationCallback`.
pub fn start_topology_watcher(
    settings: Arc<Mutex<Settings>>,
    on_change: Arc<dyn Fn(DisplayTopology, Option<String>) + Send + Sync>,
) -> DisplayWatcherHandle {
    let (rl_tx, rl_rx) = std::sync::mpsc::channel::<usize>();
    let (ev_tx, ev_rx) = std::sync::mpsc::channel::<()>();
    let pending = Arc::new(AtomicBool::new(false));
    let pending_worker = Arc::clone(&pending);

    let _ = std::thread::Builder::new()
        .name("displaycontrol-debounce".to_string())
        .spawn(move || {
            while ev_rx.recv().is_ok() {
                let debounce_ms = settings
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .debounce_ms;
                std::thread::sleep(Duration::from_millis(debounce_ms));
                pending_worker.store(false, Ordering::SeqCst);
                process_topology_event(&settings, &on_change);
            }
        });

    let _ = std::thread::Builder::new()
        .name("displaycontrol-watcher".to_string())
        .spawn(move || {
            let ctx = Box::new(WatcherContext {
                pending,
                tx: ev_tx,
            });
            let ctx_ptr = Box::into_raw(ctx) as *mut c_void;
            unsafe {
                let rl = CFRunLoopGetCurrent();
                let _ = rl_tx.send(rl as usize);
                if CGDisplayRegisterReconfigurationCallback(reconfig_callback, ctx_ptr) == 0 {
                    CFRunLoopRun();
                    let _ = CGDisplayRemoveReconfigurationCallback(reconfig_callback, ctx_ptr);
                }
                drop(Box::from_raw(ctx_ptr as *mut WatcherContext));
            }
        });

    let run_loop = rl_rx.recv().unwrap_or(0);
    DisplayWatcherHandle { run_loop }
}

#[derive(Default)]
pub struct MacosDisplayBackend;

impl MacosDisplayBackend {
    pub fn new() -> Self {
        Self
    }

    fn read_persistent_uuid(display_id: CGDirectDisplayID, vendor: u32, model: u32, serial: u32) -> String {
        unsafe {
            let uuid = CGDisplayCreateUUIDFromDisplayID(display_id);
            if !uuid.is_null() {
                let s = CFUUIDCreateString(ptr::null(), uuid);
                CFRelease(uuid);
                if !s.is_null() {
                    let mut buf = [0i8; 128];
                    let ok = CFStringGetCString(
                        s,
                        buf.as_mut_ptr(),
                        buf.len() as isize,
                        K_CF_STRING_ENCODING_UTF8,
                    );
                    CFRelease(s);
                    if ok {
                        let cstr = std::ffi::CStr::from_ptr(buf.as_ptr());
                        if let Ok(text) = cstr.to_str() {
                            return text.to_string();
                        }
                    }
                }
            }
        }
        format!("{vendor:04X}-{model:04X}-{serial:08X}")
    }
}

impl DisplayBackend for MacosDisplayBackend {
    fn topology(&self) -> Result<DisplayTopology, DisplayError> {
        let mut ids = [0u32; 32];
        let mut count = 0u32;
        let err = unsafe { CGGetOnlineDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
        if err != 0 {
            return Err(DisplayError::CoreGraphics(err, "CGGetOnlineDisplayList"));
        }

        let mut displays = Vec::with_capacity(count as usize);
        for &id in &ids[..count as usize] {
            unsafe {
                let is_builtin = CGDisplayIsBuiltin(id);
                let is_primary = CGDisplayIsMain(id);
                let is_active = CGDisplayIsActive(id);
                let rect = CGDisplayBounds(id);
                let vendor_id = CGDisplayVendorNumber(id);
                let model_id = CGDisplayModelNumber(id);
                let serial_number = CGDisplaySerialNumber(id);
                let persistent_uuid = Self::read_persistent_uuid(id, vendor_id, model_id, serial_number);

                let (mut native_w, mut native_h, mut logical_w, mut refresh_hz) = (
                    rect.size.width as u32,
                    rect.size.height as u32,
                    rect.size.width as u32,
                    60u32,
                );
                let mode = CGDisplayCopyDisplayMode(id);
                if !mode.is_null() {
                    native_w = CGDisplayModeGetPixelWidth(mode) as u32;
                    native_h = CGDisplayModeGetPixelHeight(mode) as u32;
                    logical_w = CGDisplayModeGetWidth(mode) as u32;
                    let hz = CGDisplayModeGetRefreshRate(mode);
                    if hz > 0.0 {
                        refresh_hz = hz.round() as u32;
                    }
                    CGDisplayModeRelease(mode);
                }

                let hidpi = logical_w > 0 && native_w >= logical_w.saturating_mul(2);
                let name = if is_builtin {
                    "Built-in Retina Display".to_string()
                } else {
                    format!("External Display #{id}")
                };

                displays.push(DisplayInfo {
                    cg_id: id,
                    persistent_uuid,
                    vendor_id,
                    model_id,
                    serial_number,
                    name,
                    connection: if is_builtin {
                        "Internal Panel".to_string()
                    } else {
                        "External".to_string()
                    },
                    is_builtin,
                    is_connected: true,
                    is_active,
                    is_primary,
                    bounds: DisplayBounds::new(
                        rect.origin.x,
                        rect.origin.y,
                        rect.size.width,
                        rect.size.height,
                    ),
                    native_width: native_w,
                    native_height: native_h,
                    refresh_hz,
                    hidpi,
                    modes: Vec::new(),
                    brightness: 80,
                    warmth_k: 6500,
                    contrast: 100,
                });
            }
        }

        Ok(DisplayTopology {
            displays,
            arrange_mode: ArrangeMode::Extend,
            gpu_renderer: "CoreGraphics WindowServer".to_string(),
        })
    }

    fn set_display_enabled(&self, cg_id: u32, enabled: bool) -> Result<(), DisplayError> {
        let topo = self.topology()?;
        validate_set_enabled(&topo, cg_id, enabled)?;
        let _guard = ReconfigGuard::enter();

        let mut config: CGDisplayConfigRef = ptr::null_mut();
        let begin_err = unsafe { CGBeginDisplayConfiguration(&mut config) };
        if begin_err != 0 {
            return Err(DisplayError::CoreGraphics(
                begin_err,
                "CGBeginDisplayConfiguration",
            ));
        }

        let toggle_err = unsafe { CGSConfigureDisplayEnabled(config, cg_id, enabled) };
        if toggle_err != 0 {
            unsafe { CGCancelDisplayConfiguration(config) };
            return Err(DisplayError::CoreGraphics(
                toggle_err,
                "CGSConfigureDisplayEnabled",
            ));
        }

        let complete_err =
            unsafe { CGCompleteDisplayConfiguration(config, K_CG_CONFIGURE_FOR_SESSION) };
        if complete_err != 0 {
            return Err(DisplayError::CoreGraphics(
                complete_err,
                "CGCompleteDisplayConfiguration",
            ));
        }

        Ok(())
    }

    fn set_primary(&self, cg_id: u32) -> Result<(), DisplayError> {
        let _guard = ReconfigGuard::enter();
        let mut config: CGDisplayConfigRef = ptr::null_mut();
        let begin_err = unsafe { CGBeginDisplayConfiguration(&mut config) };
        if begin_err != 0 {
            return Err(DisplayError::CoreGraphics(
                begin_err,
                "CGBeginDisplayConfiguration",
            ));
        }

        let origin_err = unsafe { CGConfigureDisplayOrigin(config, cg_id, 0, 0) };
        if origin_err != 0 {
            unsafe { CGCancelDisplayConfiguration(config) };
            return Err(DisplayError::CoreGraphics(
                origin_err,
                "CGConfigureDisplayOrigin",
            ));
        }

        let complete_err =
            unsafe { CGCompleteDisplayConfiguration(config, K_CG_CONFIGURE_FOR_SESSION) };
        if complete_err != 0 {
            return Err(DisplayError::CoreGraphics(
                complete_err,
                "CGCompleteDisplayConfiguration",
            ));
        }
        Ok(())
    }

    fn set_arrange_mode(&self, _mode: ArrangeMode) -> Result<(), DisplayError> {
        Err(DisplayError::Backend(
            "Mirror/Extend configuration is queued for Phase 2".to_string(),
        ))
    }

    fn restore_all(&self) -> Result<(), DisplayError> {
        let topo = self.topology()?;
        let _guard = ReconfigGuard::enter();
        let mut config: CGDisplayConfigRef = ptr::null_mut();
        let begin_err = unsafe { CGBeginDisplayConfiguration(&mut config) };
        if begin_err != 0 {
            return Err(DisplayError::CoreGraphics(
                begin_err,
                "CGBeginDisplayConfiguration",
            ));
        }

        for d in &topo.displays {
            if !d.is_active {
                let _ = unsafe { CGSConfigureDisplayEnabled(config, d.cg_id, true) };
            }
            if d.is_builtin {
                let _ = unsafe { CGConfigureDisplayOrigin(config, d.cg_id, 0, 0) };
            }
        }

        let complete_err =
            unsafe { CGCompleteDisplayConfiguration(config, K_CG_CONFIGURE_FOR_SESSION) };
        if complete_err != 0 {
            return Err(DisplayError::CoreGraphics(
                complete_err,
                "CGCompleteDisplayConfiguration",
            ));
        }
        unsafe { CGDisplayRestoreColorSyncSettings() };
        Ok(())
    }

    fn reset_tone_overrides(&self) -> Result<(), DisplayError> {
        unsafe { CGDisplayRestoreColorSyncSettings() };
        Ok(())
    }
}
