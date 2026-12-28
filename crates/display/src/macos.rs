//! Native macOS CoreGraphics + SkyLight (`CGSConfigureDisplayEnabled`) backend.

use crate::{DisplayBackend, DisplayError};
use displaycontrol_core::{
    evaluate_fallback_edge, validate_set_enabled, ArrangeMode, DisplayBounds, DisplayInfo,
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
type CFRunLoopTimerRef = *mut c_void;
type CFRunLoopTimerCallBack = extern "C" fn(timer: CFRunLoopTimerRef, info: *mut c_void);
type IOPMAssertionID = u32;
type IOReturn = i32;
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
    fn CGDisplayIsAsleep(display: CGDirectDisplayID) -> bool;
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
    fn CFRetain(cf: *const c_void) -> *const c_void;
    fn CFRelease(cf: *const c_void);
    fn CFRunLoopGetCurrent() -> CFRunLoopRef;
    fn CFRunLoopRun();
    fn CFRunLoopStop(rl: CFRunLoopRef);
    fn CFRunLoopTimerCreate(
        allocator: *const c_void,
        fire_date: f64,
        interval: f64,
        flags: usize,
        order: isize,
        callout: CFRunLoopTimerCallBack,
        context: *const c_void,
    ) -> CFRunLoopTimerRef;
    fn CFRunLoopAddTimer(rl: CFRunLoopRef, timer: CFRunLoopTimerRef, mode: CFStringRef);
    fn CFAbsoluteTimeGetCurrent() -> f64;
    static kCFRunLoopCommonModes: CFStringRef;
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const i8,
        encoding: u32,
    ) -> CFStringRef;
}

extern "C" fn keepalive_timer_cb(_timer: CFRunLoopTimerRef, _info: *mut c_void) {}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOPMAssertionCreateWithName(
        assertion_type: CFStringRef,
        assertion_level: u32,
        assertion_name: CFStringRef,
        assertion_id: *mut IOPMAssertionID,
    ) -> IOReturn;
    fn IOPMAssertionRelease(assertion_id: IOPMAssertionID) -> IOReturn;
}

const K_IOPM_ASSERTION_LEVEL_ON: u32 = 255;

/// Holds a macOS `PreventUserIdleDisplaySleep` power assertion while the built-in
/// display is intentionally disabled, preventing `displaysleep` from stalling the
/// external monitor while the keyboard stays awake.
struct DisplaySleepGuard {
    assertion_id: Option<IOPMAssertionID>,
}

impl DisplaySleepGuard {
    fn new() -> Self {
        Self { assertion_id: None }
    }

    fn set_active(&mut self, active: bool) {
        if active && self.assertion_id.is_none() {
            let ty = std::ffi::CString::new("PreventUserIdleDisplaySleep").ok();
            let name = std::ffi::CString::new("DisplayControl External-Only Session").ok();
            if let (Some(ty), Some(name)) = (ty, name) {
                unsafe {
                    let cf_ty = CFStringCreateWithCString(ptr::null(), ty.as_ptr(), K_CF_STRING_ENCODING_UTF8);
                    let cf_name = CFStringCreateWithCString(ptr::null(), name.as_ptr(), K_CF_STRING_ENCODING_UTF8);
                    if !cf_ty.is_null() && !cf_name.is_null() {
                        let mut id: IOPMAssertionID = 0;
                        if IOPMAssertionCreateWithName(cf_ty, K_IOPM_ASSERTION_LEVEL_ON, cf_name, &mut id) == 0 {
                            self.assertion_id = Some(id);
                        }
                    }
                    if !cf_ty.is_null() {
                        CFRelease(cf_ty);
                    }
                    if !cf_name.is_null() {
                        CFRelease(cf_name);
                    }
                }
            }
        } else if !active {
            self.release();
        }
    }

    fn release(&mut self) {
        if let Some(id) = self.assertion_id.take() {
            unsafe {
                let _ = IOPMAssertionRelease(id);
            }
        }
    }
}

impl Drop for DisplaySleepGuard {
    fn drop(&mut self) {
        self.release();
    }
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

/// Compact snapshot used to detect real topology changes reliably across
/// USB/DisplayPort unplugs, lid close/open, and manual System Settings updates.
fn topology_signature(topo: &DisplayTopology) -> Vec<(u32, bool, bool)> {
    let mut sig: Vec<(u32, bool, bool)> = topo
        .displays
        .iter()
        .map(|d| (d.cg_id, d.is_active, d.is_primary))
        .collect();
    sig.sort_by_key(|(id, _, _)| *id);
    sig
}

fn process_topology_event(
    settings: &Arc<Mutex<Settings>>,
    sleep_guard: &mut DisplaySleepGuard,
    on_change: &Arc<dyn Fn(DisplayTopology, Option<String>) + Send + Sync>,
    last_sig: &mut Vec<(u32, bool, bool)>,
    last_ext_count: &mut usize,
    pending_clamshell_edge: &mut bool,
    last_auto_action: &mut Option<std::time::Instant>,
    stable_ticks: &mut u8,
) {
    if SELF_RECONFIGURING.load(Ordering::SeqCst) {
        return;
    }

    let backend = MacosDisplayBackend::new();

    // CRITICAL: If macOS WindowServer currently has ANY temporary virtual
    // placeholder display ("unkn"/"virt") online, macOS is mid-handoff.
    // Wait without touching WindowServer so we never collide or cause a crash!
    if backend.has_virtual_placeholder() {
        *stable_ticks = 0;
        return;
    }

    let Ok(topo) = backend.topology() else {
        return;
    };

    let current_ext = topo.active_external_count();
    if *last_ext_count == 0 && current_ext > 0 {
        // Genuine 0 -> >=1 external monitor mount edge detected!
        *pending_clamshell_edge = true;
    } else if current_ext == 0 {
        *pending_clamshell_edge = false;
    }
    *last_ext_count = current_ext;

    let current_sig = topology_signature(&topo);
    let changed = current_sig != *last_sig;
    if changed {
        *last_sig = current_sig;
        *stable_ticks = 0;
        // Emit UI update immediately without touching WindowServer.
        on_change(topo.clone(), None);
        if topo.active_count() > 0 {
            return;
        }
    } else {
        *stable_ticks = stable_ticks.saturating_add(1);
    }

    let cfg = settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();

    let cooldown_active = last_auto_action
        .map(|t| t.elapsed() < Duration::from_secs(6))
        .unwrap_or(false);

    let mut recovery_note: Option<String> = None;
    match evaluate_fallback_edge(&topo, &cfg, false, *pending_clamshell_edge) {
        FallbackAction::RestoreBuiltin { cg_id, reason } => {
            if !cooldown_active {
                let _guard = ReconfigGuard::enter();
                if backend.configure_atomic(Some((cg_id, true)), Some(cg_id)).is_ok() {
                    *last_auto_action = Some(std::time::Instant::now());
                    *pending_clamshell_edge = false;
                    sleep_guard.set_active(false);
                    recovery_note = Some(format!("Auto-restored built-in display ({reason})"));
                }
            }
        }
        FallbackAction::ApplyOpenLidClamshell {
            builtin_cg_id,
            external_cg_id,
        } => {
            // Only act on a genuine 0 -> >=1 connect edge, AFTER macOS has
            // completely finished mounting the real external monitor (2 stable ticks = ~3s).
            if *stable_ticks >= 2 && !cooldown_active {
                let _guard = ReconfigGuard::enter();
                if backend
                    .configure_atomic(Some((builtin_cg_id, false)), Some(external_cg_id))
                    .is_ok()
                {
                    *last_auto_action = Some(std::time::Instant::now());
                    *pending_clamshell_edge = false;
                    sleep_guard.set_active(true);
                    recovery_note =
                        Some("Open-Lid Clamshell applied after external mount settled".to_string());
                }
            }
        }
        FallbackAction::None => {
            // Clear pending edge once settled if user has open_lid_clamshell OFF.
            if *stable_ticks >= 2 && !cfg.open_lid_clamshell {
                *pending_clamshell_edge = false;
            }
            let builtin_off = topo.builtin().map(|b| !b.is_active).unwrap_or(false);
            let ext_active = topo.active_external_count() > 0;
            sleep_guard.set_active(builtin_off && ext_active);
        }
    }

    if let Some(note) = recovery_note {
        let updated = backend.topology().unwrap_or(topo);
        *last_sig = topology_signature(&updated);
        *last_ext_count = updated.active_external_count();
        *stable_ticks = 0;
        on_change(updated, Some(note));
    }
}

/// Handle for stopping the background macOS display watchdog cleanly.
pub struct DisplayWatcherHandle {
    run_loop: Mutex<Option<usize>>,
    stop_tx: std::sync::mpsc::Sender<()>,
    stopped: Arc<AtomicBool>,
}

impl DisplayWatcherHandle {
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let _ = self.stop_tx.send(());
        if let Some(rl) = self
            .run_loop
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            if rl != 0 {
                unsafe {
                    CFRunLoopStop(rl as CFRunLoopRef);
                    CFRelease(rl as *const c_void);
                }
            }
        }
    }
}

impl Drop for DisplayWatcherHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Starts a calm, WindowServer-safe display watcher:
/// - Never hammers `CGSConfigureDisplayEnabled` during hot-plug or lid transitions.
/// - Waits for topology stability (2 ticks) before applying `Open-Lid Clamshell`.
/// - Uses a SINGLE atomic `CGBeginDisplayConfiguration` transaction + 5s cooldown.
/// - Holds `PreventUserIdleDisplaySleep` only while built-in is intentionally off.
pub fn start_topology_watcher(
    settings: Arc<Mutex<Settings>>,
    on_change: Arc<dyn Fn(DisplayTopology, Option<String>) + Send + Sync>,
) -> DisplayWatcherHandle {
    let (rl_tx, rl_rx) = std::sync::mpsc::channel::<usize>();
    let (ev_tx, ev_rx) = std::sync::mpsc::channel::<()>();
    let stop_tx = ev_tx.clone();
    let pending = Arc::new(AtomicBool::new(false));
    let pending_worker = Arc::clone(&pending);
    let stopped = Arc::new(AtomicBool::new(false));
    let stopped_worker = Arc::clone(&stopped);

    let _ = std::thread::Builder::new()
        .name("displaycontrol-watchdog".to_string())
        .spawn(move || {
            let mut sleep_guard = DisplaySleepGuard::new();
            let initial = MacosDisplayBackend::new().topology().ok();
            let mut last_sig: Vec<(u32, bool, bool)> = initial
                .as_ref()
                .map(topology_signature)
                .unwrap_or_default();
            let mut last_ext_count: usize = initial
                .as_ref()
                .map(DisplayTopology::active_external_count)
                .unwrap_or(0);
            let mut pending_clamshell_edge = false;
            let mut last_auto_action: Option<std::time::Instant> = None;
            let mut stable_ticks: u8 = 0;

            loop {
                let signaled = ev_rx.recv_timeout(Duration::from_millis(1500)).is_ok();
                if stopped_worker.load(Ordering::SeqCst) {
                    sleep_guard.release();
                    break;
                }
                if signaled {
                    pending_worker.store(false, Ordering::SeqCst);
                }
                process_topology_event(
                    &settings,
                    &mut sleep_guard,
                    &on_change,
                    &mut last_sig,
                    &mut last_ext_count,
                    &mut pending_clamshell_edge,
                    &mut last_auto_action,
                    &mut stable_ticks,
                );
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
                if !rl.is_null() {
                    CFRetain(rl as *const c_void);
                }
                let _ = rl_tx.send(rl as usize);
                // Attach a real repeating CFRunLoopTimer so CFRunLoopRun() NEVER
                // exits immediately on a background thread and CoreGraphics callbacks stay alive.
                let timer = CFRunLoopTimerCreate(
                    ptr::null(),
                    CFAbsoluteTimeGetCurrent() + 60.0,
                    60.0,
                    0,
                    0,
                    keepalive_timer_cb,
                    ptr::null(),
                );
                if !timer.is_null() {
                    CFRunLoopAddTimer(rl, timer, kCFRunLoopCommonModes);
                }
                if CGDisplayRegisterReconfigurationCallback(reconfig_callback, ctx_ptr) == 0 {
                    CFRunLoopRun();
                    let _ = CGDisplayRemoveReconfigurationCallback(reconfig_callback, ctx_ptr);
                }
                if !timer.is_null() {
                    CFRelease(timer as *const c_void);
                }
                drop(Box::from_raw(ctx_ptr as *mut WatcherContext));
            }
        });

    let run_loop = rl_rx.recv().unwrap_or(0);
    DisplayWatcherHandle {
        run_loop: Mutex::new(if run_loop != 0 { Some(run_loop) } else { None }),
        stop_tx,
        stopped,
    }
}

#[derive(Default)]
pub struct MacosDisplayBackend;

impl MacosDisplayBackend {
    pub fn new() -> Self {
        Self
    }

    /// Returns `true` if macOS WindowServer currently has any temporary `"unkn"`/`"virt"`
    /// virtual placeholder display online (indicating macOS is mid-handoff/mounting).
    pub fn has_virtual_placeholder(&self) -> bool {
        let mut ids = [0u32; 32];
        let mut count = 0u32;
        let err = unsafe { CGGetOnlineDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
        if err != 0 {
            return false;
        }
        for &id in &ids[..count as usize] {
            let vendor = unsafe { CGDisplayVendorNumber(id) };
            let model = unsafe { CGDisplayModelNumber(id) };
            if vendor == 0
                || vendor == DisplayInfo::VIRTUAL_VENDOR_UNKN
                || model == DisplayInfo::VIRTUAL_MODEL_VIRT
            {
                return true;
            }
        }
        false
    }

    /// Commits origin (primary) and enable/disable in ONE single CoreGraphics
    /// transaction so WindowServer never tears down and rebuilds twice in a row.
    fn configure_atomic(
        &self,
        toggle: Option<(CGDirectDisplayID, bool)>,
        primary_id: Option<CGDirectDisplayID>,
    ) -> Result<(), DisplayError> {
        let mut config: CGDisplayConfigRef = ptr::null_mut();
        let begin_err = unsafe { CGBeginDisplayConfiguration(&mut config) };
        if begin_err != 0 {
            return Err(DisplayError::CoreGraphics(
                begin_err,
                "CGBeginDisplayConfiguration",
            ));
        }

        if let Some(pid) = primary_id {
            let origin_err = unsafe { CGConfigureDisplayOrigin(config, pid, 0, 0) };
            if origin_err != 0 {
                unsafe { CGCancelDisplayConfiguration(config) };
                return Err(DisplayError::CoreGraphics(
                    origin_err,
                    "CGConfigureDisplayOrigin",
                ));
            }
        }

        if let Some((did, enabled)) = toggle {
            let toggle_err = unsafe { CGSConfigureDisplayEnabled(config, did, enabled) };
            if toggle_err != 0 {
                unsafe { CGCancelDisplayConfiguration(config) };
                return Err(DisplayError::CoreGraphics(
                    toggle_err,
                    "CGSConfigureDisplayEnabled",
                ));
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
        Ok(())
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
                let vendor_id = CGDisplayVendorNumber(id);
                let model_id = CGDisplayModelNumber(id);
                // Ignore macOS temporary virtual/placeholder displays ("unkn"/"virt").
                if vendor_id == 0
                    || vendor_id == DisplayInfo::VIRTUAL_VENDOR_UNKN
                    || model_id == DisplayInfo::VIRTUAL_MODEL_VIRT
                {
                    continue;
                }
                let is_builtin = CGDisplayIsBuiltin(id);
                let is_primary = CGDisplayIsMain(id);
                let is_active = CGDisplayIsActive(id) && !CGDisplayIsAsleep(id);
                let rect = CGDisplayBounds(id);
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
