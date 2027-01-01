//! Native macOS CoreGraphics + SkyLight (`CGSConfigureDisplayEnabled`) backend.

use crate::{DisplayBackend, DisplayError};
use displaycontrol_core::{
    default_data_dir, evaluate_fallback_edge, validate_set_enabled, ArrangeMode, DisplayBounds,
    DisplayInfo, DisplayTopology, EventCategory, EventEntry, EventLog, FallbackAction,
    PolicyError, Settings,
};
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CString};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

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

const K_CG_CONFIGURE_FOR_APP_ONLY: u32 = 0;
const K_CG_CONFIGURE_FOR_SESSION: u32 = 1;
const K_CG_DISPLAY_BEGIN_CONFIGURATION_FLAG: u32 = 1 << 0;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

// Watcher timing. Settings can raise these below, never lower them.
const POLL_INTERVAL_MS: u64 = 300;
const MIN_DISCONNECT_SETTLE_MS: u64 = 750;
const MIN_WAKE_SETTLE_MS: u64 = 1200;
const MIN_MOUNT_SETTLE_MS: u64 = 4000;
const PLACEHOLDER_TIMEOUT_MS: u64 = 5000;
const AUTO_ACTION_COOLDOWN_SECS: u64 = 6;
const WAKE_SYSTEM_GAP_MS: u64 = POLL_INTERVAL_MS * 5;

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
    fn CGDisplayIsBuiltin(display: CGDirectDisplayID) -> u32;
    fn CGDisplayIsMain(display: CGDirectDisplayID) -> u32;
    fn CGDisplayIsActive(display: CGDirectDisplayID) -> u32;
    fn CGDisplayIsOnline(display: CGDirectDisplayID) -> u32;
    fn CGDisplayIsAsleep(display: CGDirectDisplayID) -> u32;
    fn CGDisplayBounds(display: CGDirectDisplayID) -> CGRect;
    fn CGDisplayVendorNumber(display: CGDirectDisplayID) -> u32;
    fn CGDisplayModelNumber(display: CGDirectDisplayID) -> u32;
    fn CGDisplaySerialNumber(display: CGDirectDisplayID) -> u32;
    fn CGDisplayCopyDisplayMode(display: CGDirectDisplayID) -> CGDisplayModeRef;
    fn CGDisplayModeGetPixelWidth(mode: CGDisplayModeRef) -> usize;
    fn CGDisplayModeGetPixelHeight(mode: CGDisplayModeRef) -> usize;
    fn CGDisplayModeGetWidth(mode: CGDisplayModeRef) -> usize;
    fn CGDisplayModeGetHeight(mode: CGDisplayModeRef) -> usize;
    fn CGDisplayModeGetRefreshRate(mode: CGDisplayModeRef) -> f64;
    fn CGDisplayModeRelease(mode: CGDisplayModeRef);
    fn CGDisplayCopyAllDisplayModes(
        display: CGDirectDisplayID,
        options: *const c_void,
    ) -> *const c_void;
    fn CGDisplayMirrorsDisplay(display: CGDirectDisplayID) -> CGDirectDisplayID;
    fn CGBeginDisplayConfiguration(config: *mut CGDisplayConfigRef) -> CGError;
    fn CGCompleteDisplayConfiguration(config: CGDisplayConfigRef, option: u32) -> CGError;
    fn CGCancelDisplayConfiguration(config: CGDisplayConfigRef) -> CGError;
    fn CGConfigureDisplayOrigin(
        config: CGDisplayConfigRef,
        display: CGDirectDisplayID,
        x: i32,
        y: i32,
    ) -> CGError;
    fn CGConfigureDisplayMirrorOfDisplay(
        config: CGDisplayConfigRef,
        display: CGDirectDisplayID,
        master: CGDirectDisplayID,
    ) -> CGError;
    fn CGConfigureDisplayWithDisplayMode(
        config: CGDisplayConfigRef,
        display: CGDirectDisplayID,
        mode: CGDisplayModeRef,
        options: *const c_void,
    ) -> CGError;
    fn CGSConfigureDisplayEnabled(
        config: CGDisplayConfigRef,
        display: CGDirectDisplayID,
        enabled: bool,
    ) -> CGError;
    fn CGDisplayRestoreColorSyncSettings();
    fn CGRestorePermanentDisplayConfiguration();
    fn CGSetDisplayTransferByTable(
        display: CGDirectDisplayID,
        table_size: u32,
        red_table: *const f32,
        green_table: *const f32,
        blue_table: *const f32,
    ) -> CGError;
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
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, idx: isize) -> *const c_void;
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

const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;

extern "C" {
    fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
}

fn raise_watcher_priority() {
    unsafe {
        let _ = pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
    }
}

#[link(name = "System")]
extern "C" {
    fn dlopen(filename: *const c_char, flag: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// `dispatch_get_main_queue()` is an inline returning `&_dispatch_main_q`,
/// which is not exported as a callable symbol.
fn main_dispatch_queue() -> *mut c_void {
    static QUEUE: OnceLock<usize> = OnceLock::new();
    *QUEUE.get_or_init(|| unsafe {
        let sym = dlsym(
            (-2isize) as *mut c_void,
            b"_dispatch_main_q\0".as_ptr() as *const c_char,
        );
        sym as usize
    }) as *mut c_void
}

struct DisplayServicesApi {
    can_change_brightness: unsafe extern "C" fn(CGDirectDisplayID) -> bool,
    get_brightness: unsafe extern "C" fn(CGDirectDisplayID, *mut f32) -> i32,
    set_brightness: unsafe extern "C" fn(CGDirectDisplayID, f32) -> i32,
}

/// Loads the private DisplayServices brightness API dynamically so the app still
/// builds and runs if a future macOS removes or changes those symbols.
fn display_services() -> Option<&'static DisplayServicesApi> {
    static API: OnceLock<Option<DisplayServicesApi>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let path = CString::new(
            "/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices",
        )
        .ok()?;
        let handle = dlopen(path.as_ptr(), 1);
        if handle.is_null() {
            return None;
        }
        let load = |name: &[u8]| dlsym(handle, name.as_ptr() as *const c_char);
        let can = load(b"DisplayServicesCanChangeBrightness\0");
        let get = load(b"DisplayServicesGetBrightness\0");
        let set = load(b"DisplayServicesSetBrightness\0");
        if can.is_null() || get.is_null() || set.is_null() {
            return None;
        }
        Some(DisplayServicesApi {
            can_change_brightness: std::mem::transmute(can),
            get_brightness: std::mem::transmute(get),
            set_brightness: std::mem::transmute(set),
        })
    })
    .as_ref()
}

fn brightness_state(cg_id: CGDirectDisplayID) -> (bool, u8) {
    let Some(api) = display_services() else {
        return (false, 80);
    };
    let supported = unsafe { (api.can_change_brightness)(cg_id) };
    if !supported {
        return (false, 80);
    }
    let mut raw = 0.0f32;
    let rc = unsafe { (api.get_brightness)(cg_id, &mut raw) };
    let level = if rc == 0 {
        (raw * 100.0).round().clamp(0.0, 100.0) as u8
    } else {
        80
    };
    (true, level)
}

fn tone_overrides() -> &'static Mutex<HashMap<u32, (u16, u8)>> {
    static OVERRIDES: OnceLock<Mutex<HashMap<u32, (u16, u8)>>> = OnceLock::new();
    OVERRIDES.get_or_init(|| Mutex::new(HashMap::new()))
}

const VIRTUAL_VENDOR_UNKN: u32 = 0x756E_6B6E;
const VIRTUAL_MODEL_VIRT: u32 = 0x7669_7274;

type CGSGetDisplayListFn =
    unsafe extern "C" fn(max_displays: u32, displays: *mut u32, count: *mut u32) -> CGError;

/// SkyLight's private list includes software-disabled display slots that
/// `CGGetOnlineDisplayList` omits, which is required to re-enable a disabled
/// built-in panel. Falls back to the public list if the symbol is unavailable.
fn cgs_get_display_list_fn() -> Option<CGSGetDisplayListFn> {
    static FN: OnceLock<Option<CGSGetDisplayListFn>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        for path in [
            "/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight",
            "/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics",
        ] {
            let Ok(c_path) = CString::new(path) else {
                continue;
            };
            let handle = dlopen(c_path.as_ptr(), 1);
            if handle.is_null() {
                continue;
            }
            let sym = dlsym(handle, b"CGSGetDisplayList\0".as_ptr() as *const c_char);
            if !sym.is_null() {
                return Some(std::mem::transmute(sym));
            }
        }
        None
    })
}

fn all_display_ids() -> Vec<CGDirectDisplayID> {
    let mut ids = [0u32; 64];
    let mut count = 0u32;
    if let Some(get_list) = cgs_get_display_list_fn() {
        let err = unsafe { get_list(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
        if err == 0 {
            return ids[..count as usize].to_vec();
        }
    }
    let err = unsafe {
        CGGetOnlineDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count)
    };
    if err == 0 {
        ids[..count as usize].to_vec()
    } else {
        Vec::new()
    }
}

type CGSBeginDisplayConfigFn = unsafe extern "C" fn(*mut CGDisplayConfigRef) -> CGError;
type CGSConfigureDisplayEnabledFn =
    unsafe extern "C" fn(CGDisplayConfigRef, CGDirectDisplayID, bool) -> CGError;
type CGSCompleteDisplayConfigFn = unsafe extern "C" fn(CGDisplayConfigRef, u32) -> CGError;
type CGSCancelDisplayConfigFn = unsafe extern "C" fn(CGDisplayConfigRef) -> CGError;
type CGSDetectDisplaysFn = unsafe extern "C" fn() -> CGError;

struct SkyLightApi {
    begin: CGSBeginDisplayConfigFn,
    configure_enabled: CGSConfigureDisplayEnabledFn,
    complete: CGSCompleteDisplayConfigFn,
    cancel: Option<CGSCancelDisplayConfigFn>,
    detect: Option<CGSDetectDisplaysFn>,
}

fn sky_light_api() -> Option<&'static SkyLightApi> {
    static API: OnceLock<Option<SkyLightApi>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        for path in [
            "/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight",
            "/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics",
        ] {
            let Ok(c_path) = CString::new(path) else {
                continue;
            };
            let handle = dlopen(c_path.as_ptr(), 1);
            if handle.is_null() {
                continue;
            }
            let sym = |name: &[u8]| dlsym(handle, name.as_ptr() as *const c_char);
            let begin = sym(b"CGSBeginDisplayConfiguration\0");
            let configure = sym(b"CGSConfigureDisplayEnabled\0");
            let complete = sym(b"CGSCompleteDisplayConfiguration\0");
            if begin.is_null() || configure.is_null() || complete.is_null() {
                continue;
            }
            let cancel_ptr = {
                let cgs = sym(b"CGSCancelDisplayConfiguration\0");
                if cgs.is_null() {
                    sym(b"SLSCancelDisplayConfiguration\0")
                } else {
                    cgs
                }
            };
            let detect_ptr = {
                let sls = sym(b"SLSDetectDisplays\0");
                if sls.is_null() {
                    sym(b"CGSDetectDisplays\0")
                } else {
                    sls
                }
            };
            return Some(SkyLightApi {
                begin: std::mem::transmute(begin),
                configure_enabled: std::mem::transmute(configure),
                complete: std::mem::transmute(complete),
                cancel: if cancel_ptr.is_null() {
                    None
                } else {
                    Some(std::mem::transmute(cancel_ptr))
                },
                detect: if detect_ptr.is_null() {
                    None
                } else {
                    Some(std::mem::transmute(detect_ptr))
                },
            });
        }
        None
    })
    .as_ref()
}

fn fresh_topology() -> DisplayTopology {
    crate::fresh_snapshot().topology
}

/// Runs exactly one display enable/disable (or origin) change in its own
/// CoreGraphics transaction. Callers must NOT hold `config_lock`.
fn configure_single_display_change(
    id: CGDirectDisplayID,
    enabled: Option<bool>,
    origin: Option<(i32, i32)>,
    scope: u32,
) -> Result<(), DisplayError> {
    let _lock = config_lock::acquire();
    let _guard = ReconfigGuard::enter();
    if let Some(api) = sky_light_api() {
        let mut config: CGDisplayConfigRef = ptr::null_mut();
        let begin_err = unsafe { (api.begin)(&mut config) };
        if begin_err != 0 {
            return Err(DisplayError::CoreGraphics(
                begin_err,
                "CGSBeginDisplayConfiguration",
            ));
        }
        let mut result: Result<(), DisplayError> = Ok(());
        if let Some(enabled) = enabled {
            let rc = unsafe { (api.configure_enabled)(config, id, enabled) };
            if rc != 0 {
                result = Err(DisplayError::CoreGraphics(
                    rc,
                    "CGSConfigureDisplayEnabled",
                ));
            }
        }
        if result.is_ok() {
            if let Some((x, y)) = origin {
                let rc = unsafe { CGConfigureDisplayOrigin(config, id, x, y) };
                if rc != 0 {
                    result = Err(DisplayError::CoreGraphics(rc, "CGConfigureDisplayOrigin"));
                }
            }
        }
        if let Err(err) = result {
            if let Some(cancel) = api.cancel {
                unsafe { cancel(config) };
            } else {
                unsafe { CGCancelDisplayConfiguration(config) };
            }
            return Err(err);
        }
        let complete_err = unsafe { (api.complete)(config, scope) };
        if complete_err != 0 {
            return Err(DisplayError::CoreGraphics(
                complete_err,
                "CGSCompleteDisplayConfiguration",
            ));
        }
        return Ok(());
    }

    let mut config: CGDisplayConfigRef = ptr::null_mut();
    let begin_err = unsafe { CGBeginDisplayConfiguration(&mut config) };
    if begin_err != 0 {
        return Err(DisplayError::CoreGraphics(
            begin_err,
            "CGBeginDisplayConfiguration",
        ));
    }
    if let Some(enabled) = enabled {
        let rc = unsafe { CGSConfigureDisplayEnabled(config, id, enabled) };
        if rc != 0 {
            unsafe { CGCancelDisplayConfiguration(config) };
            return Err(DisplayError::CoreGraphics(
                rc,
                "CGSConfigureDisplayEnabled",
            ));
        }
    }
    if let Some((x, y)) = origin {
        let rc = unsafe { CGConfigureDisplayOrigin(config, id, x, y) };
        if rc != 0 {
            unsafe { CGCancelDisplayConfiguration(config) };
            return Err(DisplayError::CoreGraphics(rc, "CGConfigureDisplayOrigin"));
        }
    }
    let complete_err = unsafe { CGCompleteDisplayConfiguration(config, scope) };
    if complete_err != 0 {
        return Err(DisplayError::CoreGraphics(
            complete_err,
            "CGCompleteDisplayConfiguration",
        ));
    }
    Ok(())
}

fn force_disable_display_id(id: CGDirectDisplayID) -> bool {
    let topo = fresh_topology();
    if let Some(target) = topo.displays.iter().find(|d| d.cg_id == id) {
        if !target.is_active {
            return true;
        }
    }
    if let Err(err) = prepare_builtin_disable(&topo, id) {
        append_safety_event("ERROR", format!("Could not prepare built-in disable: {err}"));
        return false;
    }
    configure_single_display_change(id, Some(false), None, K_CG_CONFIGURE_FOR_APP_ONLY).is_ok()
}

fn detect_displays() -> bool {
    let _lock = config_lock::acquire();
    let Some(api) = sky_light_api() else {
        return false;
    };
    let Some(detect) = api.detect else {
        return false;
    };
    unsafe { detect() == 0 }
}

fn restore_permanent_configuration() {
    let _lock = config_lock::acquire();
    let _guard = ReconfigGuard::enter();
    unsafe { CGRestorePermanentDisplayConfiguration() };
}

// ---------------------------------------------------------------------------
// Hidden virtual-display anchor (Intel soft-disconnect safety)
//
// On Intel Macs, unplugging the external display while the built-in panel is
// software-disabled leaves WindowServer with zero screens; it then aborts in
// CGXRestoreDisplayConfiguration (logged out) and the built-in ID becomes
// invalid before it can be re-enabled. Keeping a tiny hidden CGVirtualDisplay
// alive while the built-in is off gives WindowServer a screen to fall back on
// so the built-in slot/ID remains recoverable.
// ---------------------------------------------------------------------------

const ANCHOR_VENDOR_ID: u32 = 0x4443; // "DC"
const ANCHOR_MODEL_ID: u32 = 0x0001;
const ANCHOR_SERIAL_NUM: u32 = 0x0001;

struct VirtualAnchor {
    display_obj: *mut c_void,
    display_id: u32,
}

unsafe impl Send for VirtualAnchor {}

impl Drop for VirtualAnchor {
    fn drop(&mut self) {
        if !self.display_obj.is_null() {
            unsafe { objc_release(self.display_obj) };
            self.display_obj = ptr::null_mut();
        }
    }
}

static VIRTUAL_ANCHOR: Mutex<Option<VirtualAnchor>> = Mutex::new(None);
static ANCHOR_CREATE_LOCK: Mutex<()> = Mutex::new(());
static SAVED_BUILTIN_BRIGHTNESS: Mutex<Option<(u32, f32)>> = Mutex::new(None);
/// Known anchor display ID, also seeded into fresh snapshot helper processes via
/// `displayctl __snapshot --anchor-id <id>`.
static EXTERNAL_ANCHOR_ID: AtomicU32 = AtomicU32::new(0);

pub fn hint_anchor_display_id(id: u32) {
    EXTERNAL_ANCHOR_ID.store(id, Ordering::SeqCst);
}

pub fn current_anchor_display_id() -> Option<u32> {
    let id = EXTERNAL_ANCHOR_ID.load(Ordering::SeqCst);
    if id != 0 {
        Some(id)
    } else {
        None
    }
}

fn is_anchor_identity(vendor_id: u32, model_id: u32) -> bool {
    vendor_id == ANCHOR_VENDOR_ID && model_id == ANCHOR_MODEL_ID
}

fn anchor_present() -> bool {
    VIRTUAL_ANCHOR
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some()
}

fn append_safety_event(status: &str, message: impl Into<String>) {
    let log = EventLog::new(default_data_dir().join("events.jsonl"), 200);
    let _ = log.append(&EventEntry::now(
        EventCategory::Safety,
        "Anchor",
        message,
        status,
    ));
}

pub fn release_virtual_anchor() {
    let taken = VIRTUAL_ANCHOR
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some(anchor) = taken {
        append_safety_event(
            "RELEASED",
            format!("Released hidden anchor display #{}", anchor.display_id),
        );
        EXTERNAL_ANCHOR_ID.store(0, Ordering::SeqCst);
        drop(anchor);
    }
}

const BRIGHTNESS_SAVE_FILE: &str = "builtin_brightness.save";
const FALLBACK_BUILTIN_BRIGHTNESS: f32 = 0.8;
const MIN_RESTORABLE_BRIGHTNESS: f32 = 0.02;

fn brightness_save_path() -> std::path::PathBuf {
    default_data_dir().join(BRIGHTNESS_SAVE_FILE)
}

fn persist_saved_brightness(id: u32, level: f32) {
    let path = brightness_save_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("save.tmp");
    let payload = format!("{id} {level:.4}\n");
    if std::fs::write(&tmp, payload).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

fn load_persisted_brightness() -> Option<(u32, f32)> {
    let text = std::fs::read_to_string(brightness_save_path()).ok()?;
    let mut parts = text.split_whitespace();
    let id = parts.next()?.parse::<u32>().ok()?;
    let level = parts.next()?.parse::<f32>().ok()?;
    if level.is_finite() && level >= MIN_RESTORABLE_BRIGHTNESS && level <= 1.0 {
        Some((id, level))
    } else {
        None
    }
}

fn clear_persisted_brightness() {
    let _ = std::fs::remove_file(brightness_save_path());
}

fn pending_saved_brightness() -> Option<(u32, f32)> {
    let mut guard = SAVED_BUILTIN_BRIGHTNESS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        *guard = load_persisted_brightness();
    }
    *guard
}

pub fn has_pending_builtin_brightness() -> bool {
    pending_saved_brightness().is_some()
}

fn save_and_dim_builtin(builtin_id: u32) {
    let Some(api) = display_services() else {
        return;
    };
    if !unsafe { (api.can_change_brightness)(builtin_id) } {
        return;
    }

    let mut current = 0.0f32;
    let have_current = unsafe { (api.get_brightness)(builtin_id, &mut current) } == 0
        && current.is_finite()
        && current >= MIN_RESTORABLE_BRIGHTNESS;

    let level = {
        let mut guard = SAVED_BUILTIN_BRIGHTNESS
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let previous = guard
            .map(|(_, level)| level)
            .or_else(|| load_persisted_brightness().map(|(_, level)| level));
        // Never overwrite a usable saved level with an already-dimmed 0.0
        // reading; that would make the black-screen state permanent.
        let candidate = if have_current {
            current
        } else {
            previous.unwrap_or(FALLBACK_BUILTIN_BRIGHTNESS)
        }
        .clamp(MIN_RESTORABLE_BRIGHTNESS, 1.0);
        *guard = Some((builtin_id, candidate));
        candidate
    };
    persist_saved_brightness(builtin_id, level);
    let _ = unsafe { (api.set_brightness)(builtin_id, 0.0) };
}

/// Restores the built-in panel brightness saved before a software disable.
/// Keeps the saved value on failure so a later retry (or next launch after a
/// crash) can still bring the panel back.
fn restore_saved_builtin_brightness() {
    let Some((id, level)) = pending_saved_brightness() else {
        return;
    };
    let Some(api) = display_services() else {
        return;
    };

    for _ in 0..8 {
        if unsafe { (api.can_change_brightness)(id) } {
            let set_rc = unsafe { (api.set_brightness)(id, level) };
            if set_rc == 0 {
                let mut actual = -1.0f32;
                let get_rc = unsafe { (api.get_brightness)(id, &mut actual) };
                if get_rc != 0 || (actual.is_finite() && (actual - level).abs() <= 0.08) {
                    let mut guard = SAVED_BUILTIN_BRIGHTNESS
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    *guard = None;
                    clear_persisted_brightness();
                    return;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

unsafe fn objc_alloc_init(class_name: &[u8]) -> Option<*mut c_void> {
    let cls = objc_getClass(class_name.as_ptr() as *const c_char);
    if cls.is_null() {
        return None;
    }
    let msg_send: unsafe extern "C" fn() = objc_msgSend;
    let send0: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
        std::mem::transmute(msg_send);
    let alloc_sel = sel_registerName(b"alloc\0".as_ptr() as *const c_char);
    let init_sel = sel_registerName(b"init\0".as_ptr() as *const c_char);
    let obj = send0(cls, alloc_sel);
    if obj.is_null() {
        return None;
    }
    let obj = send0(obj, init_sel);
    if obj.is_null() {
        None
    } else {
        Some(obj)
    }
}

unsafe fn objc_send_ptr(obj: *mut c_void, selector: &[u8], arg: *mut c_void) {
    let msg_send: unsafe extern "C" fn() = objc_msgSend;
    let f: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) = std::mem::transmute(msg_send);
    f(
        obj,
        sel_registerName(selector.as_ptr() as *const c_char),
        arg,
    );
}

unsafe fn objc_send_u32(obj: *mut c_void, selector: &[u8], arg: u32) {
    let msg_send: unsafe extern "C" fn() = objc_msgSend;
    let f: unsafe extern "C" fn(*mut c_void, *mut c_void, u32) = std::mem::transmute(msg_send);
    f(
        obj,
        sel_registerName(selector.as_ptr() as *const c_char),
        arg,
    );
}

unsafe fn objc_send_size(obj: *mut c_void, selector: &[u8], arg: CGSize) {
    let msg_send: unsafe extern "C" fn() = objc_msgSend;
    let f: unsafe extern "C" fn(*mut c_void, *mut c_void, CGSize) = std::mem::transmute(msg_send);
    f(
        obj,
        sel_registerName(selector.as_ptr() as *const c_char),
        arg,
    );
}

unsafe fn objc_send_ptr_bool(obj: *mut c_void, selector: &[u8], arg: *mut c_void) -> i8 {
    let msg_send: unsafe extern "C" fn() = objc_msgSend;
    let f: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i8 =
        std::mem::transmute(msg_send);
    f(
        obj,
        sel_registerName(selector.as_ptr() as *const c_char),
        arg,
    )
}

unsafe fn objc_send_u32_u32_f64(
    obj: *mut c_void,
    selector: &[u8],
    width: u32,
    height: u32,
    refresh: f64,
) -> *mut c_void {
    let msg_send: unsafe extern "C" fn() = objc_msgSend;
    let f: unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        u32,
        u32,
        f64,
    ) -> *mut c_void = std::mem::transmute(msg_send);
    f(
        obj,
        sel_registerName(selector.as_ptr() as *const c_char),
        width,
        height,
        refresh,
    )
}

unsafe fn objc_get_u32(obj: *mut c_void, selector: &[u8]) -> u32 {
    let msg_send: unsafe extern "C" fn() = objc_msgSend;
    let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> u32 = std::mem::transmute(msg_send);
    f(obj, sel_registerName(selector.as_ptr() as *const c_char))
}

fn create_virtual_anchor(master: &DisplayInfo) -> Result<VirtualAnchor, String> {
    unsafe {
        let pool = objc_autoreleasePoolPush();
        let result = create_virtual_anchor_inner(master);
        objc_autoreleasePoolPop(pool);
        result
    }
}

unsafe fn create_virtual_anchor_inner(master: &DisplayInfo) -> Result<VirtualAnchor, String> {
    let mut width = master.bounds.width.max(1.0) as u32;
    let mut height = master.bounds.height.max(1.0) as u32;
    let mut pixel_w = master.native_width.max(width);
    let mut pixel_h = master.native_height.max(height);
    let mut refresh = 60.0f64;

    let mode_ref = CGDisplayCopyDisplayMode(master.cg_id);
    if !mode_ref.is_null() {
        let w = CGDisplayModeGetWidth(mode_ref) as u32;
        let h = CGDisplayModeGetHeight(mode_ref) as u32;
        let pw = CGDisplayModeGetPixelWidth(mode_ref) as u32;
        let ph = CGDisplayModeGetPixelHeight(mode_ref) as u32;
        let hz = CGDisplayModeGetRefreshRate(mode_ref);
        CGDisplayModeRelease(mode_ref);
        if w > 0 && h > 0 {
            width = w;
            height = h;
        }
        if pw > 0 && ph > 0 {
            pixel_w = pw;
            pixel_h = ph;
        }
        if hz > 0.0 {
            refresh = hz;
        }
    }

    let hi_dpi = pixel_w > width || master.hidpi;
    let max_w = if hi_dpi { width * 2 } else { width };
    let max_h = if hi_dpi { height * 2 } else { height };

    let descriptor = objc_alloc_init(b"CGVirtualDisplayDescriptor\0")
        .ok_or_else(|| "CGVirtualDisplayDescriptor unavailable".to_string())?;

    let ns_string_cls = objc_getClass(b"NSString\0".as_ptr() as *const c_char);
    let msg_send: unsafe extern "C" fn() = objc_msgSend;
    let make_string: unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        *const c_char,
    ) -> *mut c_void = std::mem::transmute(msg_send);
    let name = if ns_string_cls.is_null() {
        ptr::null_mut()
    } else {
        make_string(
            ns_string_cls,
            sel_registerName(b"stringWithUTF8String:\0".as_ptr() as *const c_char),
            b"DisplayControl Hidden\0".as_ptr() as *const c_char,
        )
    };

    objc_send_ptr(descriptor, b"setQueue:\0", main_dispatch_queue());
    if !name.is_null() {
        objc_send_ptr(descriptor, b"setName:\0", name);
    }
    objc_send_u32(descriptor, b"setMaxPixelsWide:\0", max_w);
    objc_send_u32(descriptor, b"setMaxPixelsHigh:\0", max_h);
    objc_send_size(
        descriptor,
        b"setSizeInMillimeters:\0",
        CGSize {
            width: 600.0,
            height: 340.0,
        },
    );
    objc_send_u32(descriptor, b"setVendorID:\0", ANCHOR_VENDOR_ID);
    objc_send_u32(descriptor, b"setProductID:\0", ANCHOR_MODEL_ID);
    objc_send_u32(descriptor, b"setSerialNum:\0", ANCHOR_SERIAL_NUM);

    let display_cls = objc_getClass(b"CGVirtualDisplay\0".as_ptr() as *const c_char);
    if display_cls.is_null() {
        objc_release(descriptor);
        return Err("CGVirtualDisplay class unavailable".to_string());
    }
    let send0: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
        std::mem::transmute(msg_send);
    let alloc_sel = sel_registerName(b"alloc\0".as_ptr() as *const c_char);
    let alloc_obj = send0(display_cls, alloc_sel);
    let init_desc: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
        std::mem::transmute(msg_send);
    let display_obj = if alloc_obj.is_null() {
        ptr::null_mut()
    } else {
        init_desc(
            alloc_obj,
            sel_registerName(b"initWithDescriptor:\0".as_ptr() as *const c_char),
            descriptor,
        )
    };
    objc_release(descriptor);
    if display_obj.is_null() {
        return Err("CGVirtualDisplay initWithDescriptor failed".to_string());
    }

    let mode_cls = objc_getClass(b"CGVirtualDisplayMode\0".as_ptr() as *const c_char);
    if mode_cls.is_null() {
        objc_release(display_obj);
        return Err("CGVirtualDisplayMode class unavailable".to_string());
    }
    let alloc_mode = send0(mode_cls, alloc_sel);
    let mode_obj = if alloc_mode.is_null() {
        ptr::null_mut()
    } else {
        objc_send_u32_u32_f64(
            alloc_mode,
            b"initWithWidth:height:refreshRate:\0",
            width,
            height,
            refresh,
        )
    };
    if mode_obj.is_null() {
        objc_release(display_obj);
        return Err("CGVirtualDisplayMode init failed".to_string());
    }

    let settings_obj = match objc_alloc_init(b"CGVirtualDisplaySettings\0") {
        Some(s) => s,
        None => {
            objc_release(mode_obj);
            objc_release(display_obj);
            return Err("CGVirtualDisplaySettings unavailable".to_string());
        }
    };
    objc_send_u32(settings_obj, b"setHiDPI:\0", if hi_dpi { 1 } else { 0 });

    let nsarray_cls = objc_getClass(b"NSArray\0".as_ptr() as *const c_char);
    let make_array: unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        *mut c_void,
    ) -> *mut c_void = std::mem::transmute(msg_send);
    let modes_array = if nsarray_cls.is_null() {
        ptr::null_mut()
    } else {
        make_array(
            nsarray_cls,
            sel_registerName(b"arrayWithObject:\0".as_ptr() as *const c_char),
            mode_obj,
        )
    };
    objc_release(mode_obj);
    if !modes_array.is_null() {
        objc_send_ptr(settings_obj, b"setModes:\0", modes_array);
    }
    let applied = objc_send_ptr_bool(display_obj, b"applySettings:\0", settings_obj);
    objc_release(settings_obj);
    if applied == 0 {
        objc_release(display_obj);
        return Err("CGVirtualDisplay applySettings returned NO".to_string());
    }

    let anchor_id = objc_get_u32(display_obj, b"displayID\0");
    if anchor_id == 0 {
        objc_release(display_obj);
        return Err("CGVirtualDisplay returned displayID 0".to_string());
    }

    let online_deadline = Instant::now() + Duration::from_millis(2500);
    loop {
        if all_display_ids().contains(&anchor_id) {
            break;
        }
        if Instant::now() >= online_deadline {
            objc_release(display_obj);
            return Err(format!(
                "hidden anchor display #{anchor_id} did not appear in the display list"
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    let modes = CGDisplayCopyAllDisplayModes(anchor_id, ptr::null());
    let mut matching_mode: CGDisplayModeRef = ptr::null();
    if !modes.is_null() {
        let count = CFArrayGetCount(modes);
        for i in 0..count {
            let mode = CFArrayGetValueAtIndex(modes, i) as CGDisplayModeRef;
            if !mode.is_null()
                && CGDisplayModeGetWidth(mode) as u32 == width
                && CGDisplayModeGetHeight(mode) as u32 == height
                && CGDisplayModeGetPixelWidth(mode) as u32 == pixel_w
                && CGDisplayModeGetPixelHeight(mode) as u32 == pixel_h
            {
                matching_mode = mode;
                break;
            }
        }
    }

    let configure_result = configure_anchor_display(anchor_id, master.cg_id, matching_mode, width);
    if !modes.is_null() {
        CFRelease(modes);
    }
    if let Err(err) = configure_result {
        objc_release(display_obj);
        return Err(err);
    }

    Ok(VirtualAnchor {
        display_obj,
        display_id: anchor_id,
    })
}

fn configure_anchor_display(
    anchor_id: u32,
    master_id: u32,
    mode: CGDisplayModeRef,
    width: u32,
) -> Result<(), String> {
    if !mode.is_null() {
        let _lock = config_lock::acquire();
        let _guard = ReconfigGuard::enter();
        let mut config: CGDisplayConfigRef = ptr::null_mut();
        let err = unsafe { CGBeginDisplayConfiguration(&mut config) };
        if err != 0 {
            return Err(format!("CGBeginDisplayConfiguration failed ({err})"));
        }
        let mode_err =
            unsafe { CGConfigureDisplayWithDisplayMode(config, anchor_id, mode, ptr::null()) };
        if mode_err != 0 {
            unsafe { CGCancelDisplayConfiguration(config) };
            return Err(format!("CGConfigureDisplayWithDisplayMode failed ({mode_err})"));
        }
        let _ = unsafe { CGCompleteDisplayConfiguration(config, K_CG_CONFIGURE_FOR_APP_ONLY) };
    }

    let deadline = Instant::now() + Duration::from_millis(2000);
    loop {
        let bounds = unsafe { CGDisplayBounds(anchor_id) };
        if bounds.size.width.round() as u32 == width && bounds.size.width > 1.0 {
            break;
        }
        if Instant::now() >= deadline {
            return Err("hidden anchor display did not adopt the external mode".to_string());
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    if unsafe { CGDisplayMirrorsDisplay(anchor_id) } != master_id {
        let _lock = config_lock::acquire();
        let _guard = ReconfigGuard::enter();
        let mut config: CGDisplayConfigRef = ptr::null_mut();
        let err = unsafe { CGBeginDisplayConfiguration(&mut config) };
        if err != 0 {
            return Err(format!("CGBeginDisplayConfiguration failed ({err})"));
        }
        let mirror_err =
            unsafe { CGConfigureDisplayMirrorOfDisplay(config, anchor_id, master_id) };
        if mirror_err != 0 {
            unsafe { CGCancelDisplayConfiguration(config) };
            return Err(format!("CGConfigureDisplayMirrorOfDisplay failed ({mirror_err})"));
        }
        let complete_err =
            unsafe { CGCompleteDisplayConfiguration(config, K_CG_CONFIGURE_FOR_APP_ONLY) };
        if complete_err != 0 {
            return Err(format!("CGCompleteDisplayConfiguration failed ({complete_err})"));
        }
    }
    Ok(())
}

fn ensure_virtual_anchor(master: &DisplayInfo) -> Result<(), String> {
    if !cfg!(target_arch = "x86_64") {
        return Ok(());
    }
    let _create_lock = ANCHOR_CREATE_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if anchor_present() {
        return Ok(());
    }
    let anchor = create_virtual_anchor(master)?;
    EXTERNAL_ANCHOR_ID.store(anchor.display_id, Ordering::SeqCst);
    append_safety_event(
        "CREATED",
        format!(
            "Created hidden anchor display #{} mirrored to external #{}",
            anchor.display_id, master.cg_id
        ),
    );
    *VIRTUAL_ANCHOR.lock().unwrap_or_else(|e| e.into_inner()) = Some(anchor);
    Ok(())
}

fn prepare_builtin_disable(topo: &DisplayTopology, builtin_id: u32) -> Result<(), DisplayError> {
    let target = topo
        .displays
        .iter()
        .find(|d| d.cg_id == builtin_id && d.is_builtin);
    let Some(target) = target else {
        return Ok(());
    };
    let already_inactive = !target.is_active;
    remember_builtin_display_id(builtin_id);
    if cfg!(target_arch = "x86_64") {
        let master = topo.displays.iter().find(|d| {
            !d.is_builtin && d.is_connected && d.is_active && !d.is_asleep
        });
        match master {
            Some(master) => {
                if let Err(err) = ensure_virtual_anchor(master) {
                    append_safety_event(
                        "ERROR",
                        format!("Could not create hidden anchor display: {err}"),
                    );
                    return Err(DisplayError::Backend(format!(
                        "Could not create hidden display anchor on this Intel Mac: {err}"
                    )));
                }
            }
            None => {
                return Err(DisplayError::Backend(
                    "An active external display is required before turning off the built-in display on an Intel Mac"
                        .to_string(),
                ));
            }
        }
    }
    if !already_inactive {
        save_and_dim_builtin(builtin_id);
    }
    Ok(())
}

fn cleanup_failed_builtin_disable() {
    restore_saved_builtin_brightness();
    // Only release the anchor if the built-in is actually active again; if it
    // is disabled, the anchor must stay to protect WindowServer.
    let topo = fresh_topology();
    let builtin_active = topo
        .displays
        .iter()
        .any(|d| d.is_builtin && d.is_active && !d.is_asleep);
    if builtin_active {
        release_virtual_anchor();
    }
}

fn finish_builtin_enable() {
    let topo = fresh_topology();
    let builtin_active = topo
        .displays
        .iter()
        .any(|d| d.is_builtin && d.is_active && !d.is_asleep);
    if builtin_active {
        restore_saved_builtin_brightness();
        release_virtual_anchor();
    }
}

fn builtin_visibly_active() -> Option<CGDirectDisplayID> {
    for id in all_display_ids() {
        if is_virtual_display_id(id) {
            continue;
        }
        if cg_is_builtin(id) && cg_is_online(id) && cg_is_active(id) && !cg_is_asleep(id) {
            let rect = unsafe { CGDisplayBounds(id) };
            if rect.size.width > 1.0 && rect.size.height > 1.0 {
                remember_builtin_display_id(id);
                return Some(id);
            }
        }
    }
    None
}

fn wait_for_builtin_active(timeout: Duration) -> Option<CGDirectDisplayID> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(id) = builtin_visibly_active() {
            return Some(id);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
}

/// Translates every active display so `primary_id` lands at (0,0) while the
/// relative arrangement is preserved. macOS has no "set main display" API; just
/// moving the target would leave both displays overlapping at the origin.
fn compute_primary_origins(
    topo: &DisplayTopology,
    primary_id: u32,
    final_active: &[(u32, bool)],
) -> Vec<(u32, i32, i32)> {
    let active_after = |id: u32, was_active: bool| -> bool {
        final_active
            .iter()
            .find(|(d, _)| *d == id)
            .map(|(_, enabled)| *enabled)
            .unwrap_or(was_active)
    };
    let Some(target) = topo.displays.iter().find(|d| {
        d.cg_id == primary_id && d.is_connected && active_after(primary_id, d.is_active)
    }) else {
        return Vec::new();
    };
    // If the target was just enabled its bounds are not meaningful yet; let
    // macOS place it naturally instead of shifting other displays by garbage.
    if !target.is_active {
        return Vec::new();
    }
    let target_x = target.bounds.x.round() as i32;
    let target_y = target.bounds.y.round() as i32;
    let mut origins = Vec::new();
    for d in &topo.displays {
        if !d.is_connected || !active_after(d.cg_id, d.is_active) {
            continue;
        }
        let cur_x = d.bounds.x.round() as i32;
        let cur_y = d.bounds.y.round() as i32;
        let next_x = cur_x - target_x;
        let next_y = cur_y - target_y;
        if next_x != cur_x || next_y != cur_y {
            origins.push((d.cg_id, next_x, next_y));
        }
    }
    if (target_x != 0 || target_y != 0)
        && !origins.iter().any(|(id, _, _)| *id == primary_id)
    {
        origins.push((primary_id, 0, 0));
    }
    origins
}

fn collect_builtin_candidates() -> Vec<u32> {
    let mut candidates: Vec<u32> = Vec::new();
    // Prefer IDs currently visible in the full SkyLight list (they are valid
    // right now), then the remembered ID (which can be the only handle left
    // after an unplug, or stale across a reboot).
    for id in all_display_ids() {
        if EXTERNAL_ANCHOR_ID.load(Ordering::SeqCst) == id {
            continue;
        }
        let vendor = unsafe { CGDisplayVendorNumber(id) };
        let model = unsafe { CGDisplayModelNumber(id) };
        if vendor == u32::MAX || is_anchor_identity(vendor, model) {
            continue;
        }
        // Do not use is_virtual_display_id here: a disabled built-in slot can
        // report vendor 0, and it is exactly what we need to find.
        if cg_is_builtin(id) && !candidates.contains(&id) {
            candidates.push(id);
        }
    }
    if let Some(id) = remembered_builtin_id() {
        if !candidates.contains(&id) {
            candidates.push(id);
        }
    }
    // Only when nothing is known does it make sense to probe the small IDs some
    // Macs use; on others (e.g. 69734662) display IDs are opaque large values.
    if candidates.is_empty() {
        for id in 1..256u32 {
            if unsafe { CGDisplayIsBuiltin(id) } == 1
                && unsafe { CGDisplayVendorNumber(id) } != u32::MAX
            {
                candidates.push(id);
            }
        }
    }
    candidates
}

/// Fresh-process built-in rescue (research-backed approach):
/// - uses the remembered raw display ID first, then any built-in slot
/// - ONE `CGSConfigureDisplayEnabled` call per transaction, session scope
/// - verifies via display enumeration, not return codes
/// - falls back to macOS's permanent configuration restore
/// - never writes permanent display config from this path
pub fn rescue_builtin_fresh(remembered_id: Option<u32>) -> crate::RescueResult {
    if let Some(id) = remembered_id {
        if id != 0 {
            remember_builtin_display_id(id);
        }
    }
    if let Some(id) = builtin_visibly_active() {
        return crate::RescueResult {
            ok: true,
            display_id: id,
            stage: "already active".to_string(),
            error: None,
        };
    }

    let candidates = collect_builtin_candidates();
    if candidates.is_empty() {
        return crate::RescueResult {
            ok: false,
            display_id: 0,
            stage: "no candidates".to_string(),
            error: Some("no built-in display ID is known for emergency restore".to_string()),
        };
    }

    let mut tried: Vec<u32> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for id in candidates.iter().copied().take(4) {
        tried.push(id);
        remember_builtin_display_id(id);
        match configure_single_display_change(id, Some(true), None, K_CG_CONFIGURE_FOR_SESSION) {
            Ok(()) => {
                if let Some(active) = wait_for_builtin_active(Duration::from_millis(700)) {
                    return crate::RescueResult {
                        ok: true,
                        display_id: active,
                        stage: format!("immediate enable #{id}"),
                        error: None,
                    };
                }
                errors.push(format!("#{id}: completed but did not become active"));
            }
            Err(err) => {
                errors.push(format!("#{id}: {err}"));
                // CGSCompleteDisplayConfiguration can return 1001 while the change
                // actually lands, so still wait and check real state.
                if let Some(active) = wait_for_builtin_active(Duration::from_millis(400)) {
                    return crate::RescueResult {
                        ok: true,
                        display_id: active,
                        stage: format!("immediate enable #{id} (reported error, state verified)"),
                        error: None,
                    };
                }
            }
        }
    }

    restore_permanent_configuration();
    if let Some(active) = wait_for_builtin_active(Duration::from_millis(1200)) {
        return crate::RescueResult {
            ok: true,
            display_id: active,
            stage: "permanent configuration restore".to_string(),
            error: None,
        };
    }

    let builtin_listed = all_display_ids().iter().any(|&id| !is_virtual_display_id(id) && cg_is_builtin(id));
    if builtin_listed && detect_displays() {
        for id in candidates.iter().copied().take(2) {
            let _ = configure_single_display_change(
                id,
                Some(true),
                None,
                K_CG_CONFIGURE_FOR_SESSION,
            );
            if let Some(active) = wait_for_builtin_active(Duration::from_millis(1000)) {
                return crate::RescueResult {
                    ok: true,
                    display_id: active,
                    stage: format!("display re-probe #{id}"),
                    error: None,
                };
            }
        }
    }

    crate::RescueResult {
        ok: false,
        display_id: *tried.first().unwrap_or(&0),
        stage: "failed".to_string(),
        error: Some(format!(
            "built-in display did not return (tried IDs {:?}: {})",
            tried,
            errors.join("; ")
        )),
    }
}

static REMEMBERED_BUILTIN_ID: AtomicU32 = AtomicU32::new(0);

pub fn remember_builtin_display_id(cg_id: u32) {
    if cg_id != 0 && REMEMBERED_BUILTIN_ID.load(Ordering::SeqCst) != cg_id {
        REMEMBERED_BUILTIN_ID.store(cg_id, Ordering::SeqCst);
        remember_display_id(cg_id);
    }
}

fn remembered_builtin_id() -> Option<u32> {
    let id = REMEMBERED_BUILTIN_ID.load(Ordering::SeqCst);
    if id != 0 {
        Some(id)
    } else {
        None
    }
}

fn builtin_cache() -> &'static Mutex<Option<DisplayInfo>> {
    static CACHE: OnceLock<Mutex<Option<DisplayInfo>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn cg_is_builtin(id: CGDirectDisplayID) -> bool {
    unsafe { CGDisplayIsBuiltin(id) == 1 }
}
fn cg_is_main(id: CGDirectDisplayID) -> bool {
    unsafe { CGDisplayIsMain(id) == 1 }
}
fn cg_is_active(id: CGDirectDisplayID) -> bool {
    unsafe { CGDisplayIsActive(id) == 1 }
}
fn cg_is_online(id: CGDirectDisplayID) -> bool {
    unsafe { CGDisplayIsOnline(id) == 1 }
}
fn cg_is_asleep(id: CGDirectDisplayID) -> bool {
    unsafe { CGDisplayIsAsleep(id) == 1 }
}

fn is_virtual_display_id(id: CGDirectDisplayID) -> bool {
    if EXTERNAL_ANCHOR_ID.load(Ordering::SeqCst) == id {
        return true;
    }
    unsafe {
        let vendor = CGDisplayVendorNumber(id);
        let model = CGDisplayModelNumber(id);
        vendor == 0
            || vendor == 0xFFFF_FFFF
            || vendor == DisplayInfo::VIRTUAL_VENDOR_UNKN
            || vendor == VIRTUAL_VENDOR_UNKN
            || model == DisplayInfo::VIRTUAL_MODEL_VIRT
            || model == VIRTUAL_MODEL_VIRT
            || is_anchor_identity(vendor, model)
    }
}

fn known_display_ids() -> &'static Mutex<Vec<u32>> {
    static IDS: OnceLock<Mutex<Vec<u32>>> = OnceLock::new();
    IDS.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn remember_display_id(cg_id: u32) {
    if cg_id == 0 {
        return;
    }
    let mut ids = known_display_ids()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !ids.contains(&cg_id) {
        ids.push(cg_id);
    }
}

#[link(name = "objc")]
extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_retain(obj: *mut c_void) -> *mut c_void;
    fn objc_release(obj: *mut c_void);
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn objc_msgSend();
}

#[link(name = "Foundation", kind = "framework")]
extern "C" {}

/// Holds an `NSProcessInfo` activity token so macOS App Nap cannot throttle or
/// coalesce the watcher while the app is hidden in the menu bar. It deliberately
/// allows normal idle sleep; only the external-only guard prevents sleep.
struct AppNapGuard {
    process_info: *mut c_void,
    activity: *mut c_void,
}

// The raw Objective-C pointers are only used by the watcher thread that owns it.
unsafe impl Send for AppNapGuard {}

impl AppNapGuard {
    fn new(reason: &str) -> Self {
        unsafe {
            let pool = objc_autoreleasePoolPush();
            let guard = Self::create_inner(reason);
            objc_autoreleasePoolPop(pool);
            guard
        }
    }

    unsafe fn create_inner(reason: &str) -> Self {
        let process_info_cls =
            objc_getClass(b"NSProcessInfo\0".as_ptr() as *const c_char);
        let sel_process_info =
            sel_registerName(b"processInfo\0".as_ptr() as *const c_char);
        let msg_send: unsafe extern "C" fn() = objc_msgSend;
        let get_process_info: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(msg_send);

        let process_info = if process_info_cls.is_null() {
            ptr::null_mut()
        } else {
            get_process_info(process_info_cls, sel_process_info)
        };
        if process_info.is_null() {
            return Self {
                process_info: ptr::null_mut(),
                activity: ptr::null_mut(),
            };
        }

        let reason_c = CString::new(reason)
            .unwrap_or_else(|_| CString::new("DisplayControl watcher").unwrap());
        let ns_string_cls = objc_getClass(b"NSString\0".as_ptr() as *const c_char);
        let sel_string =
            sel_registerName(b"stringWithUTF8String:\0".as_ptr() as *const c_char);
        let make_string: unsafe extern "C" fn(
            *mut c_void,
            *mut c_void,
            *const c_char,
        ) -> *mut c_void = std::mem::transmute(msg_send);
        let ns_reason = if ns_string_cls.is_null() {
            ptr::null_mut()
        } else {
            make_string(ns_string_cls, sel_string, reason_c.as_ptr())
        };
        if ns_reason.is_null() {
            return Self {
                process_info: ptr::null_mut(),
                activity: ptr::null_mut(),
            };
        }

        // NSActivityUserInitiatedAllowingIdleSystemSleep | NSActivityLatencyCritical
        let options: u64 = (0x00FF_FFFFu64 & !(1u64 << 20)) | 0xFF_0000_0000u64;
        let sel_begin = sel_registerName(
            b"beginActivityWithOptions:reason:\0".as_ptr() as *const c_char,
        );
        let begin_activity: unsafe extern "C" fn(
            *mut c_void,
            *mut c_void,
            u64,
            *mut c_void,
        ) -> *mut c_void = std::mem::transmute(msg_send);
        let activity = begin_activity(process_info, sel_begin, options, ns_reason);
        if activity.is_null() {
            Self {
                process_info: ptr::null_mut(),
                activity: ptr::null_mut(),
            }
        } else {
            Self {
                process_info,
                activity: objc_retain(activity),
            }
        }
    }
}

impl Drop for AppNapGuard {
    fn drop(&mut self) {
        if !self.process_info.is_null() && !self.activity.is_null() {
            unsafe {
                let sel_end =
                    sel_registerName(b"endActivity:\0".as_ptr() as *const c_char);
                let msg_send: unsafe extern "C" fn() = objc_msgSend;
                let end_activity: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
                    std::mem::transmute(msg_send);
                end_activity(self.process_info, sel_end, self.activity);
                objc_release(self.activity);
            }
        }
    }
}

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

/// Holds macOS power assertions while the built-in display is intentionally
/// disabled. Preventing both idle display sleep and idle system sleep keeps the
/// external-only session alive and avoids waking into a blank display.
struct DisplaySleepGuard {
    display_id: Option<IOPMAssertionID>,
    system_id: Option<IOPMAssertionID>,
}

impl DisplaySleepGuard {
    fn new() -> Self {
        Self {
            display_id: None,
            system_id: None,
        }
    }

    fn create_assertion(kind: &str) -> Option<IOPMAssertionID> {
        let ty = CString::new(kind).ok()?;
        let name = CString::new("DisplayControl External-Only Session").ok()?;
        unsafe {
            let cf_ty =
                CFStringCreateWithCString(ptr::null(), ty.as_ptr(), K_CF_STRING_ENCODING_UTF8);
            let cf_name =
                CFStringCreateWithCString(ptr::null(), name.as_ptr(), K_CF_STRING_ENCODING_UTF8);
            let mut id: IOPMAssertionID = 0;
            let created = !cf_ty.is_null()
                && !cf_name.is_null()
                && IOPMAssertionCreateWithName(
                    cf_ty,
                    K_IOPM_ASSERTION_LEVEL_ON,
                    cf_name,
                    &mut id,
                ) == 0;
            if !cf_ty.is_null() {
                CFRelease(cf_ty);
            }
            if !cf_name.is_null() {
                CFRelease(cf_name);
            }
            if created {
                Some(id)
            } else {
                None
            }
        }
    }

    fn set_active(&mut self, active: bool) {
        if active {
            if self.display_id.is_none() {
                self.display_id = Self::create_assertion("PreventUserIdleDisplaySleep");
            }
            if self.system_id.is_none() {
                self.system_id = Self::create_assertion("PreventUserIdleSystemSleep");
            }
        } else {
            self.release();
        }
    }

    fn release(&mut self) {
        if let Some(id) = self.display_id.take() {
            unsafe {
                let _ = IOPMAssertionRelease(id);
            }
        }
        if let Some(id) = self.system_id.take() {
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

fn update_sleep_guard(topo: &DisplayTopology, guard: &mut DisplaySleepGuard) {
    let builtin_off = topo
        .builtin()
        .map(|b| b.is_connected && !b.is_active)
        .unwrap_or(false);
    guard.set_active(builtin_off);
}

mod config_lock {
    use super::default_data_dir;
    use std::fs::{self, File, OpenOptions};
    use std::os::unix::io::AsRawFd;
    use std::sync::{Mutex, MutexGuard};

    static PROCESS_LOCK: Mutex<()> = Mutex::new(());
    const LOCK_EX: i32 = 2;
    const LOCK_UN: i32 = 8;

    extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }

    pub struct DisplayConfigLock {
        _file: Option<File>,
        _guard: MutexGuard<'static, ()>,
    }

    impl Drop for DisplayConfigLock {
        fn drop(&mut self) {
            if let Some(file) = &self._file {
                unsafe {
                    let _ = flock(file.as_raw_fd(), LOCK_UN);
                }
            }
        }
    }

    pub fn acquire() -> DisplayConfigLock {
        let guard = PROCESS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut file = None;
        let dir = default_data_dir();
        let _ = fs::create_dir_all(&dir);
        if let Ok(opened) = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(dir.join("display.lock"))
        {
            unsafe {
                let _ = flock(opened.as_raw_fd(), LOCK_EX);
            }
            file = Some(opened);
        }
        DisplayConfigLock {
            _file: file,
            _guard: guard,
        }
    }
}

static LAST_USER_DISPLAY_ACTION: Mutex<Option<Instant>> = Mutex::new(None);

fn note_user_display_action() {
    *LAST_USER_DISPLAY_ACTION
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
}

fn user_action_recently(now: Instant, window: Duration) -> bool {
    LAST_USER_DISPLAY_ACTION
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .map(|at| now.saturating_duration_since(at) < window)
        .unwrap_or(false)
}

static SELF_RECONFIGURING: AtomicUsize = AtomicUsize::new(0);

/// Panic-safe RAII guard that marks an in-flight self-initiated configuration.
/// Delayed callbacks are NOT suppressed so an unplug right after a toggle is
/// always noticed immediately.
struct ReconfigGuard;

impl ReconfigGuard {
    fn enter() -> Self {
        SELF_RECONFIGURING.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for ReconfigGuard {
    fn drop(&mut self) {
        SELF_RECONFIGURING.fetch_sub(1, Ordering::SeqCst);
    }
}

fn self_config_quiet() -> bool {
    SELF_RECONFIGURING.load(Ordering::SeqCst) > 0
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
    if self_config_quiet() || user_info.is_null() {
        return;
    }

    let ctx = unsafe { &*(user_info as *const WatcherContext) };
    if !ctx.pending.swap(true, Ordering::SeqCst) {
        let _ = ctx.tx.send(());
    }
}

/// Compact snapshot used to detect real topology changes reliably across
/// USB/DisplayPort unplugs, lid close/open, and manual System Settings updates.
fn topology_signature(topo: &DisplayTopology) -> Vec<(u32, bool, bool, bool)> {
    let mut sig: Vec<(u32, bool, bool, bool)> = topo
        .displays
        .iter()
        .map(|d| (d.cg_id, d.is_active, d.is_asleep, d.is_primary))
        .collect();
    sig.sort_by_key(|(id, _, _, _)| *id);
    sig
}

fn active_display_ids(topo: &DisplayTopology) -> Vec<u32> {
    topo.displays
        .iter()
        .filter(|d| d.is_connected && d.is_active && !d.is_asleep)
        .map(|d| d.cg_id)
        .collect()
}

struct WatcherState {
    last_sig: Vec<(u32, bool, bool, bool)>,
    last_ext_count: usize,
    pending_clamshell_edge: bool,
    last_auto_action: Option<Instant>,
    stable_since: Instant,
    last_active_ids: Vec<u32>,
    sleep_seen: bool,
    wake_until: Option<Instant>,
    wake_eval_pending: bool,
    placeholder_since: Option<Instant>,
    last_rescue_error: Option<String>,
    next_rescue_at: Option<Instant>,
    rescue_failures: u8,
    sleep_guard: DisplaySleepGuard,
}

impl WatcherState {
    fn begin_wake(&mut self, wake_settle: Duration, now: Instant) {
        self.wake_until = Some(now + wake_settle);
        self.wake_eval_pending = true;
        self.stable_since = now;
        self.sleep_seen = false;
    }
}

fn process_topology_event(
    _backend: &MacosDisplayBackend,
    settings: &Arc<Mutex<Settings>>,
    on_change: &Arc<dyn Fn(DisplayTopology, Option<String>) + Send + Sync>,
    state: &mut WatcherState,
    stopped: &Arc<AtomicBool>,
    signaled: bool,
    resumed_from_system_sleep: bool,
    now: Instant,
) {
    if stopped.load(Ordering::SeqCst) || self_config_quiet() {
        return;
    }
    let cfg = settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let wake_settle = Duration::from_millis(cfg.wake_settle_ms.max(MIN_WAKE_SETTLE_MS));
    let mount_settle = Duration::from_millis(
        cfg.wake_settle_ms
            .max(cfg.debounce_ms)
            .max(MIN_MOUNT_SETTLE_MS),
    );
    let disconnect_settle =
        Duration::from_millis(cfg.debounce_ms.max(MIN_DISCONNECT_SETTLE_MS));

    if resumed_from_system_sleep && state.wake_until.is_none() {
        state.begin_wake(wake_settle, now);
    }
    let user_action_recent = user_action_recently(now, Duration::from_secs(10));
    if user_action_recent {
        // A profile/hotkey/UI change deliberately toggled displays; do not
        // mistake that for a physical external mount and auto-disable built-in.
        state.pending_clamshell_edge = false;
    }

    // Always read display state in a fresh short-lived process; a long-lived
    // process can have a stale WindowServer display list after a toggle/replug.
    let snapshot = crate::fresh_snapshot();
    let has_placeholder = snapshot.has_virtual_placeholder;
    let topo = snapshot.topology;
    if has_placeholder {
        state.placeholder_since.get_or_insert(now);
    } else {
        state.placeholder_since = None;
    }
    let placeholder_elapsed = state
        .placeholder_since
        .map(|t| now.duration_since(t))
        .unwrap_or_default();

    // If a previous run crashed or an enable raced the brightness service,
    // finish restoring the built-in panel while it is active.
    if topo
        .displays
        .iter()
        .any(|d| d.is_builtin && d.is_active && !d.is_asleep)
        && has_pending_builtin_brightness()
    {
        restore_saved_builtin_brightness();
    }

    // A display that was active and is now merely asleep means the system/display
    // is sleeping. Never treat that as an unplug or touch WindowServer mid-sleep.
    let previous_display_asleep = topo
        .displays
        .iter()
        .any(|d| d.is_asleep && state.last_active_ids.contains(&d.cg_id));
    if previous_display_asleep {
        if let Some(until) = state.wake_until {
            if now < until {
                return;
            }
            // The wake settle window elapsed but a previously active display is
            // still asleep: treat it as a failed wake and allow the safety restore
            // below to bring an active display back.
            state.wake_until = None;
            state.wake_eval_pending = true;
            state.sleep_seen = false;
            state.stable_since = now;
        } else if state.wake_eval_pending {
            // A previous failed-wake restore did not succeed yet; retry it.
            state.stable_since = now;
        } else {
            state.sleep_seen = true;
            state.wake_until = None;
            state.stable_since = now;
            return;
        }
    } else if state.sleep_seen {
        state.begin_wake(wake_settle, now);
    }
    if let Some(until) = state.wake_until {
        if now < until {
            return;
        }
        state.wake_until = None;
        state.stable_since = now;
    }

    // EMERGENCY RESCUE: no real display is active. This happens when the last
    // external display is unplugged while the built-in panel is software-off.
    // macOS hides/disables the slot quickly and inserts a virtual placeholder,
    // so recover immediately with the remembered built-in ID, using an
    // enable-only transaction (no origin/primary changes) and verify state.
    if topo.active_count() == 0 {
        if let Some(until) = state.next_rescue_at {
            if now < until {
                return;
            }
        }
        if stopped.load(Ordering::SeqCst) {
            return;
        }
        // Run the rescue in a fresh `displayctl __rescue` process so a stale
        // WindowServer connection in this long-lived app process can never
        // prevent the built-in panel from being re-enabled.
        let outcome = crate::fresh_rescue(remembered_builtin_id());
        if outcome.ok {
            let updated = crate::fresh_snapshot().topology;
            let builtin_visible = updated
                .displays
                .iter()
                .any(|d| d.is_builtin && d.is_active && !d.is_asleep);
            if builtin_visible {
                state.last_sig = topology_signature(&updated);
                state.last_ext_count = updated.active_external_count();
                state.last_active_ids = active_display_ids(&updated);
                state.pending_clamshell_edge = false;
                state.wake_eval_pending = false;
                state.stable_since = now;
                state.last_rescue_error = None;
                state.next_rescue_at = None;
                state.rescue_failures = 0;
                restore_saved_builtin_brightness();
                release_virtual_anchor();
                update_sleep_guard(&updated, &mut state.sleep_guard);
                let note = format!(
                    "Emergency restore: re-enabled built-in display #{} (no active display remained; {})",
                    outcome.display_id, outcome.stage
                );
                if !stopped.load(Ordering::SeqCst) {
                    on_change(updated, Some(note));
                }
                return;
            }
            let msg = format!(
                "ERROR: Emergency restore reported success for #{} but no built-in display is active",
                outcome.display_id
            );
            state.rescue_failures = state.rescue_failures.saturating_add(1);
            let secs = (10u64 * state.rescue_failures as u64).min(60);
            state.next_rescue_at = Some(now + Duration::from_secs(secs));
            if state.last_rescue_error.as_deref() != Some(msg.as_str()) {
                state.last_rescue_error = Some(msg.clone());
                if !stopped.load(Ordering::SeqCst) {
                    on_change(topo.clone(), Some(msg));
                }
            }
            return;
        }
        state.rescue_failures = state.rescue_failures.saturating_add(1);
        let secs = (10u64 * state.rescue_failures as u64).min(60);
        state.next_rescue_at = Some(now + Duration::from_secs(secs));
        let msg = format!(
            "ERROR: Built-in emergency restore failed: {}",
            outcome.error.unwrap_or_else(|| outcome.stage.clone())
        );
        if state.last_rescue_error.as_deref() != Some(msg.as_str()) {
            state.last_rescue_error = Some(msg.clone());
            if !stopped.load(Ordering::SeqCst) {
                on_change(topo.clone(), Some(msg));
            }
        }
        return;
    }
    state.last_rescue_error = None;
    state.next_rescue_at = None;
    state.rescue_failures = 0;

    let placeholder_blocking = has_placeholder
        && placeholder_elapsed < Duration::from_millis(PLACEHOLDER_TIMEOUT_MS);
    if placeholder_blocking {
        state.stable_since = now;
        return;
    }
    let current_sig = topology_signature(&topo);
    let changed = current_sig != state.last_sig;
    if changed || signaled {
        state.stable_since = now;
    }
    if changed {
        state.last_sig = current_sig;
        if !stopped.load(Ordering::SeqCst) {
            on_change(topo.clone(), None);
        }
    }

    if !has_placeholder {
        let current_ext = topo.active_external_count();
        if state.last_ext_count == 0 && current_ext > 0 {
            // Genuine 0 -> >=1 external mount edge (unless caused by a recent
            // deliberate display/profile change).
            if !user_action_recent {
                state.pending_clamshell_edge = true;
            }
        } else if current_ext == 0 {
            state.pending_clamshell_edge = false;
        }
        state.last_ext_count = current_ext;
    }

    let cooldown_active = state
        .last_auto_action
        .map(|t| now.duration_since(t) < Duration::from_secs(AUTO_ACTION_COOLDOWN_SECS))
        .unwrap_or(false);
    let stable_elapsed = now.duration_since(state.stable_since);
    let wake_eval = state.wake_eval_pending;
    let mut recovery_note: Option<String> = None;
    let mut action_taken = false;
    if stopped.load(Ordering::SeqCst) {
        return;
    }

    match evaluate_fallback_edge(&topo, &cfg, wake_eval, state.pending_clamshell_edge) {
        FallbackAction::RestoreBuiltin { cg_id: _, reason: _ } => {
            // Handled above by the immediate stranded-rescue path.
        }
        FallbackAction::ApplyOpenLidClamshell {
            builtin_cg_id,
            external_cg_id,
        } => {
            // Only after the external has been present, unchanged and free of
            // WindowServer reconfiguration activity for the full mount settle window.
            if !has_placeholder && !cooldown_active && stable_elapsed >= mount_settle {
                let _ = external_cg_id;
                if force_disable_display_id(builtin_cg_id) {
                    std::thread::sleep(Duration::from_millis(80));
                    state.last_auto_action = Some(now);
                    state.pending_clamshell_edge = false;
                    state.wake_eval_pending = false;
                    let updated = crate::fresh_snapshot().topology;
                    state.last_sig = topology_signature(&updated);
                    state.last_ext_count = updated.active_external_count();
                    state.last_active_ids = active_display_ids(&updated);
                    state.stable_since = now;
                    state.sleep_guard.set_active(true);
                    recovery_note =
                        Some("Open-Lid Clamshell applied after external mount settled".to_string());
                    action_taken = true;
                }
            }
        }
        FallbackAction::None => {
            let clear_after = if cfg.open_lid_clamshell {
                mount_settle
            } else {
                disconnect_settle
            };
            if !has_placeholder && stable_elapsed >= clear_after {
                state.pending_clamshell_edge = false;
            }
            if wake_eval && topo.active_count() > 0 {
                state.wake_eval_pending = false;
            }
        }
    }

    if !action_taken {
        update_sleep_guard(&topo, &mut state.sleep_guard);
        state.last_active_ids = active_display_ids(&topo);
    }

    if let Some(note) = recovery_note {
        if !stopped.load(Ordering::SeqCst) {
            let updated = crate::fresh_snapshot().topology;
            on_change(updated, Some(note));
        }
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

/// Starts a sleep-aware, WindowServer-safe display watcher:
/// - Never reconfigures displays while sleeping, waking, or during a mount.
/// - Treats display sleep as sleep, not as an external disconnect.
/// - Requires a full quiet/stable mount window before Open-Lid Clamshell.
/// - Serializes CoreGraphics transactions across threads and CLI processes.
/// - Prevents App Nap throttling and holds display/system sleep assertions while
///   the built-in display is intentionally disabled.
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
            raise_watcher_priority();
            let _app_nap_guard = AppNapGuard::new("DisplayControl display watcher");
            let backend = MacosDisplayBackend::new();
            let initial = Some(crate::fresh_snapshot().topology);
            let now = Instant::now();
            let sleep_guard = {
                let mut guard = DisplaySleepGuard::new();
                if let Some(topo) = &initial {
                    update_sleep_guard(topo, &mut guard);
                }
                guard
            };
            let mut state = WatcherState {
                last_sig: initial.as_ref().map(topology_signature).unwrap_or_default(),
                last_ext_count: initial
                    .as_ref()
                    .map(DisplayTopology::active_external_count)
                    .unwrap_or(0),
                pending_clamshell_edge: false,
                last_auto_action: None,
                stable_since: now,
                last_active_ids: initial
                    .as_ref()
                    .map(active_display_ids)
                    .unwrap_or_default(),
                sleep_seen: false,
                wake_until: None,
                wake_eval_pending: false,
                placeholder_since: None,
                last_rescue_error: None,
                next_rescue_at: None,
                rescue_failures: 0,
                sleep_guard,
            };
            let mut last_seen = SystemTime::now();

            loop {
                let signaled = ev_rx
                    .recv_timeout(Duration::from_millis(POLL_INTERVAL_MS))
                    .is_ok();
                if stopped_worker.load(Ordering::SeqCst) {
                    state.sleep_guard.release();
                    break;
                }
                if signaled {
                    pending_worker.store(false, Ordering::SeqCst);
                }
                let now_sys = SystemTime::now();
                let gap = now_sys.duration_since(last_seen).unwrap_or_default();
                last_seen = now_sys;
                let resumed_from_system_sleep =
                    gap > Duration::from_millis(WAKE_SYSTEM_GAP_MS);
                process_topology_event(
                    &backend,
                    &settings,
                    &on_change,
                    &mut state,
                    &stopped_worker,
                    signaled,
                    resumed_from_system_sleep,
                    Instant::now(),
                );
            }
        });

    let _ = std::thread::Builder::new()
        .name("displaycontrol-watcher".to_string())
        .spawn(move || {
            raise_watcher_priority();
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

    let run_loop = rl_rx.recv_timeout(Duration::from_secs(2)).unwrap_or(0);
    DisplayWatcherHandle {
        run_loop: Mutex::new(if run_loop != 0 { Some(run_loop) } else { None }),
        stop_tx,
        stopped,
    }
}

/// Non-blocking single-instance guard for the desktop app. The lock is released
/// automatically when the process exits, so crashes never leave it stale.
pub struct AppInstanceLock {
    _file: std::fs::File,
}

pub fn acquire_app_instance_lock() -> Option<AppInstanceLock> {
    use std::fs::OpenOptions;
    use std::os::unix::io::AsRawFd;
    extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    const LOCK_EX_NB: i32 = 2 | 4;

    let dir = default_data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(dir.join("app.lock"))
        .ok()?;
    let acquired = unsafe { flock(file.as_raw_fd(), LOCK_EX_NB) == 0 };
    if acquired {
        Some(AppInstanceLock { _file: file })
    } else {
        None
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
    pub fn detect_virtual_placeholder(&self) -> bool {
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

    /// Runs one CoreGraphics configuration transaction. Caller must hold the
    /// process/cross-process config lock and a `ReconfigGuard`.
    fn run_config_transaction_locked(
        &self,
        toggles: &[(CGDirectDisplayID, bool)],
        origins: &[(CGDirectDisplayID, i32, i32)],
        scope: u32,
    ) -> Result<(), DisplayError> {
        let mut config: CGDisplayConfigRef = ptr::null_mut();
        let begin_err = unsafe { CGBeginDisplayConfiguration(&mut config) };
        if begin_err != 0 {
            return Err(DisplayError::CoreGraphics(
                begin_err,
                "CGBeginDisplayConfiguration",
            ));
        }

        // Enable displays before moving origins/disabling others so a display
        // being promoted is active in the same transaction.
        for &(did, enabled) in toggles.iter().filter(|(_, enabled)| *enabled) {
            let toggle_err = unsafe { CGSConfigureDisplayEnabled(config, did, enabled) };
            if toggle_err != 0 {
                unsafe { CGCancelDisplayConfiguration(config) };
                return Err(DisplayError::CoreGraphics(
                    toggle_err,
                    "CGSConfigureDisplayEnabled",
                ));
            }
        }

        for &(did, x, y) in origins {
            let origin_err = unsafe { CGConfigureDisplayOrigin(config, did, x, y) };
            if origin_err != 0 {
                unsafe { CGCancelDisplayConfiguration(config) };
                return Err(DisplayError::CoreGraphics(
                    origin_err,
                    "CGConfigureDisplayOrigin",
                ));
            }
        }

        for &(did, enabled) in toggles.iter().filter(|(_, enabled)| !*enabled) {
            let toggle_err = unsafe { CGSConfigureDisplayEnabled(config, did, enabled) };
            if toggle_err != 0 {
                unsafe { CGCancelDisplayConfiguration(config) };
                return Err(DisplayError::CoreGraphics(
                    toggle_err,
                    "CGSConfigureDisplayEnabled",
                ));
            }
        }

        let complete_err = unsafe { CGCompleteDisplayConfiguration(config, scope) };
        if complete_err != 0 {
            return Err(DisplayError::CoreGraphics(
                complete_err,
                "CGCompleteDisplayConfiguration",
            ));
        }
        Ok(())
    }

    fn apply_brightness(&self, cg_id: u32, brightness: u8) -> Result<(), DisplayError> {
        let _lock = config_lock::acquire();
        let topo = fresh_topology();
        let target = topo
            .displays
            .iter()
            .find(|d| d.cg_id == cg_id && d.is_connected)
            .ok_or_else(|| PolicyError::DisplayNotFound(cg_id.to_string()))?;
        if !target.brightness_supported {
            return Err(DisplayError::Backend(
                "software brightness is not supported on this display".to_string(),
            ));
        }
        let api = display_services().ok_or_else(|| {
            DisplayError::Backend("DisplayServices brightness API is unavailable".to_string())
        })?;
        let value = brightness.min(100) as f32 / 100.0;
        let rc = unsafe { (api.set_brightness)(cg_id, value) };
        if rc != 0 {
            return Err(DisplayError::Backend(format!(
                "DisplayServicesSetBrightness failed (code {rc})"
            )));
        }
        Ok(())
    }

    fn apply_tone(&self, cg_id: u32, warmth_k: u16, contrast: u8) -> Result<(), DisplayError> {
        let warmth_k = warmth_k.clamp(3800, 6500);
        let contrast = contrast.clamp(80, 130);
        let _lock = config_lock::acquire();
        let _guard = ReconfigGuard::enter();
        let topo = fresh_topology();
        let target = topo
            .displays
            .iter()
            .find(|d| d.cg_id == cg_id && d.is_connected)
            .ok_or_else(|| PolicyError::DisplayNotFound(cg_id.to_string()))?;
        if !target.is_active {
            return Err(DisplayError::Backend(
                "display is not active; turn it on before applying tone controls".to_string(),
            ));
        }

        let warm = ((6500.0 - warmth_k as f32) / 2700.0).clamp(0.0, 1.0);
        let contrast_f = contrast as f32 / 100.0;
        let green_scale = 1.0 - warm * 0.06;
        let blue_scale = 1.0 - warm * 0.22;
        let mut red = [0.0f32; 256];
        let mut green = [0.0f32; 256];
        let mut blue = [0.0f32; 256];
        for (i, ((r, g), b)) in red
            .iter_mut()
            .zip(green.iter_mut())
            .zip(blue.iter_mut())
            .enumerate()
        {
            let x = i as f32 / 255.0;
            let y = ((x - 0.5) * contrast_f + 0.5).clamp(0.0, 1.0);
            *r = y;
            *g = (y * green_scale).clamp(0.0, 1.0);
            *b = (y * blue_scale).clamp(0.0, 1.0);
        }
        let err = unsafe {
            CGSetDisplayTransferByTable(cg_id, 256, red.as_ptr(), green.as_ptr(), blue.as_ptr())
        };
        if err != 0 {
            return Err(DisplayError::CoreGraphics(
                err,
                "CGSetDisplayTransferByTable",
            ));
        }
        tone_overrides()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(cg_id, (warmth_k, contrast));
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
    fn has_virtual_placeholder(&self) -> bool {
        self.detect_virtual_placeholder()
    }

    fn has_offline_external(&self) -> bool {
        for id in all_display_ids() {
            if is_virtual_display_id(id) {
                continue;
            }
            if !cg_is_builtin(id) && !cg_is_online(id) {
                return true;
            }
        }
        false
    }

    fn topology(&self) -> Result<DisplayTopology, DisplayError> {
        let ids = all_display_ids();
        let mut displays = Vec::with_capacity(ids.len());
        for id in ids {
            unsafe {
                let is_builtin = cg_is_builtin(id);
                let online = cg_is_online(id);
                let vendor_id = CGDisplayVendorNumber(id);
                let model_id = CGDisplayModelNumber(id);
                // Ignore macOS temporary virtual/placeholder displays ("unkn"/"virt")
                // and empty non-builtin slots reported by CGSGetDisplayList.
                let is_virtual = !is_builtin
                    && (vendor_id == 0
                        || vendor_id == 0xFFFF_FFFF
                        || model_id == DisplayInfo::VIRTUAL_MODEL_VIRT
                        || vendor_id == DisplayInfo::VIRTUAL_VENDOR_UNKN
                        || vendor_id == VIRTUAL_VENDOR_UNKN
                        || model_id == VIRTUAL_MODEL_VIRT);
                if is_virtual || is_anchor_identity(vendor_id, model_id) {
                    continue;
                }
                // CGSGetDisplayList includes every hardware slot, including
                // empty/unplugged non-builtin slots with 1x1 bounds and an
                // all-FF UUID. Only the built-in slot is kept while offline
                // (software-disabled) so it can be restored.
                if !is_builtin && (!online || vendor_id == 0 || model_id == 0) {
                    continue;
                }
                if is_builtin {
                    remember_builtin_display_id(id);
                    remember_display_id(id);
                } else if online {
                    remember_display_id(id);
                }
                let is_primary = cg_is_main(id);
                let is_asleep = cg_is_asleep(id);
                let is_active = online && cg_is_active(id) && !is_asleep;

                // A software-disabled built-in panel can lose its UUID/mode
                // metadata in the private list; reuse the last live snapshot.
                if is_builtin && !online {
                    let cached = builtin_cache()
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone();
                    if let Some(mut info) = cached {
                        info.cg_id = id;
                        info.is_builtin = true;
                        info.is_connected = true;
                        info.is_active = is_active;
                        info.is_asleep = is_asleep;
                        info.is_primary = is_primary;
                        if let Some((warmth_k, contrast)) = tone_overrides()
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(&id)
                            .copied()
                        {
                            info.warmth_k = warmth_k;
                            info.contrast = contrast;
                        }
                        displays.push(info);
                        continue;
                    }
                }

                let rect = CGDisplayBounds(id);
                let serial_number = CGDisplaySerialNumber(id);
                let persistent_uuid =
                    Self::read_persistent_uuid(id, vendor_id, model_id, serial_number);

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
                let (brightness_supported, brightness) = if online {
                    brightness_state(id)
                } else {
                    (false, 80)
                };
                let (warmth_k, contrast) = tone_overrides()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&id)
                    .copied()
                    .unwrap_or((6500, 100));

                let info = DisplayInfo {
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
                    is_asleep,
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
                    brightness,
                    brightness_supported,
                    warmth_k,
                    contrast,
                };
                if is_builtin && (is_active || online) {
                    *builtin_cache().lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(info.clone());
                }
                if !info.is_phantom() {
                    displays.push(info);
                }
            }
        }

        Ok(DisplayTopology {
            displays,
            arrange_mode: ArrangeMode::Extend,
            gpu_renderer: "CoreGraphics WindowServer".to_string(),
        })
    }

    fn set_display_enabled(&self, cg_id: u32, enabled: bool) -> Result<(), DisplayError> {
        self.set_display_enabled_scoped(cg_id, enabled, crate::ConfigScope::Session)
    }

    fn set_display_enabled_scoped(
        &self,
        cg_id: u32,
        enabled: bool,
        scope: crate::ConfigScope,
    ) -> Result<(), DisplayError> {
        let topo_before = fresh_topology();
        validate_set_enabled(&topo_before, cg_id, enabled)?;
        let is_builtin = topo_before
            .displays
            .iter()
            .any(|d| d.cg_id == cg_id && d.is_builtin);
        if topo_before
            .displays
            .iter()
            .find(|d| d.cg_id == cg_id)
            .map(|d| d.is_active == enabled)
            .unwrap_or(false)
        {
            return Ok(());
        }
        if !enabled && is_builtin {
            prepare_builtin_disable(&topo_before, cg_id)?;
        }

        let option = match scope {
            crate::ConfigScope::AppOnly => K_CG_CONFIGURE_FOR_APP_ONLY,
            crate::ConfigScope::Session => K_CG_CONFIGURE_FOR_SESSION,
        };
        let result = (|| -> Result<(), DisplayError> {
            let _lock = config_lock::acquire();
            let _guard = ReconfigGuard::enter();
            let topo = fresh_topology();
            validate_set_enabled(&topo, cg_id, enabled)?;
            if let Some(target) = topo.displays.iter().find(|d| d.cg_id == cg_id) {
                if target.is_active == enabled {
                    return Ok(());
                }
            } else {
                return Err(PolicyError::DisplayNotFound(cg_id.to_string()).into());
            }
            self.run_config_transaction_locked(&[(cg_id, enabled)], &[], option)
        })();

        if result.is_ok() {
            note_user_display_action();
            if enabled && is_builtin {
                finish_builtin_enable();
            }
        } else if result.is_err() && !enabled && is_builtin {
            cleanup_failed_builtin_disable();
        }
        result
    }

    fn apply_display_changes(
        &self,
        changes: &[(u32, bool)],
        primary_id: Option<u32>,
    ) -> Result<(), DisplayError> {
        if changes.is_empty() && primary_id.is_none() {
            return Ok(());
        }
        let mut topo_before = fresh_topology();

        // If this profile enables an external and disables the built-in at the
        // same time, bring the external up first so the hidden Intel anchor
        // has an active master to mirror.
        let disabling_builtin = changes.iter().find_map(|(cg_id, enabled)| {
            if !*enabled
                && topo_before
                    .displays
                    .iter()
                    .any(|d| d.cg_id == *cg_id && d.is_builtin)
            {
                Some(*cg_id)
            } else {
                None
            }
        });
        if let Some(builtin_id) = disabling_builtin {
            if topo_before.active_external_count() == 0 {
                if let Some(&(ext_id, _)) = changes.iter().find(|(cg_id, enabled)| {
                    *enabled
                        && topo_before
                            .displays
                            .iter()
                            .any(|d| d.cg_id == *cg_id && !d.is_builtin && d.is_connected)
                }) {
                    let _lock = config_lock::acquire();
                    let _guard = ReconfigGuard::enter();
                    self.run_config_transaction_locked(
                        &[(ext_id, true)],
                        &[],
                        K_CG_CONFIGURE_FOR_SESSION,
                    )?;
                    drop(_guard);
                    drop(_lock);
                    topo_before = fresh_topology();
                }
            }
            prepare_builtin_disable(&topo_before, builtin_id)?;
        }

        let enabling_builtin = changes.iter().any(|(cg_id, enabled)| {
            *enabled
                && topo_before
                    .displays
                    .iter()
                    .any(|d| d.cg_id == *cg_id && d.is_builtin)
        });

        let result = (|| -> Result<(), DisplayError> {
            let _lock = config_lock::acquire();
            let _guard = ReconfigGuard::enter();
            let fresh = fresh_topology();

            // Drop no-op toggles: calling CGSConfigureDisplayEnabled with the
            // current state can return 1001 and fail the whole transaction.
            let effective_changes: Vec<(u32, bool)> = changes
                .iter()
                .copied()
                .filter(|(cg_id, enabled)| {
                    fresh
                        .displays
                        .iter()
                        .find(|d| d.cg_id == *cg_id && d.is_connected)
                        .map(|d| d.is_active != *enabled)
                        .unwrap_or(true)
                })
                .collect();

            let mut simulated = fresh.clone();
            for &(cg_id, enabled) in &effective_changes {
                let target = simulated
                    .displays
                    .iter_mut()
                    .find(|d| d.cg_id == cg_id && d.is_connected)
                    .ok_or_else(|| PolicyError::DisplayNotFound(cg_id.to_string()))?;
                target.is_active = enabled;
                if !enabled {
                    target.is_primary = false;
                }
            }
            if simulated.active_count() == 0 {
                return Err(PolicyError::CannotDisableLastActiveDisplay.into());
            }
            if let Some(pid) = primary_id {
                let eligible = simulated
                    .displays
                    .iter()
                    .any(|d| d.cg_id == pid && d.is_connected && d.is_active);
                if !eligible {
                    return Err(PolicyError::CannotPromoteInactiveDisplay.into());
                }
            }
            let origins = primary_id
                .map(|pid| compute_primary_origins(&fresh, pid, &effective_changes))
                .unwrap_or_default();
            if effective_changes.is_empty() && origins.is_empty() {
                return Ok(());
            }
            let scope = if effective_changes.iter().any(|(_, enabled)| !*enabled) {
                K_CG_CONFIGURE_FOR_APP_ONLY
            } else {
                K_CG_CONFIGURE_FOR_SESSION
            };
            self.run_config_transaction_locked(&effective_changes, &origins, scope)
        })();

        if result.is_ok() {
            note_user_display_action();
            if enabling_builtin {
                finish_builtin_enable();
            }
        } else if result.is_err() && disabling_builtin.is_some() {
            cleanup_failed_builtin_disable();
        }
        result
    }

    fn set_primary(&self, cg_id: u32) -> Result<(), DisplayError> {
        let _lock = config_lock::acquire();
        let _guard = ReconfigGuard::enter();
        let topo = fresh_topology();
        let target = topo
            .displays
            .iter()
            .find(|d| d.cg_id == cg_id && d.is_connected && d.is_active)
            .ok_or(PolicyError::CannotPromoteInactiveDisplay)?;
        if target.is_primary {
            return Ok(());
        }
        let origins = compute_primary_origins(&topo, cg_id, &[]);
        if origins.is_empty() {
            return Ok(());
        }
        self.run_config_transaction_locked(&[], &origins, K_CG_CONFIGURE_FOR_SESSION)
    }

    fn set_arrange_mode(&self, _mode: ArrangeMode) -> Result<(), DisplayError> {
        Err(DisplayError::Backend(
            "Mirror/Extend configuration is queued for Phase 2".to_string(),
        ))
    }

    fn set_brightness(&self, cg_id: u32, brightness: u8) -> Result<(), DisplayError> {
        self.apply_brightness(cg_id, brightness)
    }

    fn set_tone(&self, cg_id: u32, warmth_k: u16, contrast: u8) -> Result<(), DisplayError> {
        self.apply_tone(cg_id, warmth_k, contrast)
    }

    fn restore_all(&self) -> Result<(), DisplayError> {
        let result = (|| -> Result<(), DisplayError> {
            let _lock = config_lock::acquire();
            let _guard = ReconfigGuard::enter();
            let topo = fresh_topology();
            let toggles: Vec<(u32, bool)> = topo
                .displays
                .iter()
                .filter(|d| d.is_connected && !d.is_active && !d.is_asleep)
                .map(|d| (d.cg_id, true))
                .collect();
            let mut first_error: Option<DisplayError> = None;
            for toggle in toggles {
                if let Err(err) =
                    self.run_config_transaction_locked(&[toggle], &[], K_CG_CONFIGURE_FOR_SESSION)
                {
                    if first_error.is_none() {
                        first_error = Some(err);
                    }
                }
            }
            if let Some(err) = first_error {
                return Err(err);
            }
            note_user_display_action();
            unsafe { CGDisplayRestoreColorSyncSettings() };
            tone_overrides()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            Ok(())
        })();
        finish_builtin_enable();
        result
    }

    fn reset_tone_overrides(&self) -> Result<(), DisplayError> {
        let _lock = config_lock::acquire();
        let _guard = ReconfigGuard::enter();
        unsafe { CGDisplayRestoreColorSyncSettings() };
        tone_overrides()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        drop(_guard);
        drop(_lock);
        restore_saved_builtin_brightness();
        release_virtual_anchor();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use displaycontrol_core::DisplayBounds;

    fn display(cg_id: u32, x: f64, is_builtin: bool) -> DisplayInfo {
        DisplayInfo {
            cg_id,
            persistent_uuid: format!("UUID-{cg_id}"),
            vendor_id: if is_builtin { 0x0610 } else { 0x10AC },
            model_id: 1,
            serial_number: 0,
            name: format!("Display {cg_id}"),
            connection: "Test".to_string(),
            is_builtin,
            is_connected: true,
            is_active: true,
            is_asleep: false,
            is_primary: x == 0.0,
            bounds: DisplayBounds::new(x, 0.0, 100.0, 100.0),
            native_width: 100,
            native_height: 100,
            refresh_hz: 60,
            hidpi: false,
            modes: Vec::new(),
            brightness: 80,
            brightness_supported: false,
            warmth_k: 6500,
            contrast: 100,
        }
    }

    #[test]
    fn virtual_anchor_classes_and_descriptor_ffi() {
        unsafe {
            let pool = objc_autoreleasePoolPush();
            let desc = objc_alloc_init(b"CGVirtualDisplayDescriptor\0")
                .expect("CGVirtualDisplayDescriptor class");
            objc_send_u32(desc, b"setMaxPixelsWide:\0", 2048);
            objc_send_u32(desc, b"setMaxPixelsHigh:\0", 1152);
            objc_send_size(
                desc,
                b"setSizeInMillimeters:\0",
                CGSize {
                    width: 600.0,
                    height: 340.0,
                },
            );
            objc_send_u32(desc, b"setVendorID:\0", ANCHOR_VENDOR_ID);
            objc_send_u32(desc, b"setProductID:\0", ANCHOR_MODEL_ID);
            objc_send_u32(desc, b"setSerialNum:\0", ANCHOR_SERIAL_NUM);
            objc_release(desc);

            let mode_cls = objc_getClass(b"CGVirtualDisplayMode\0".as_ptr() as *const c_char);
            assert!(!mode_cls.is_null());
            let msg_send: unsafe extern "C" fn() = objc_msgSend;
            let send0: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
                std::mem::transmute(msg_send);
            let alloc_mode = send0(
                mode_cls,
                sel_registerName(b"alloc\0".as_ptr() as *const c_char),
            );
            let mode = objc_send_u32_u32_f64(
                alloc_mode,
                b"initWithWidth:height:refreshRate:\0",
                2048,
                1152,
                60.0,
            );
            assert!(!mode.is_null());
            objc_release(mode);

            assert!(!objc_getClass(b"CGVirtualDisplay\0".as_ptr() as *const c_char).is_null());
            assert!(!objc_getClass(b"CGVirtualDisplaySettings\0".as_ptr() as *const c_char).is_null());
            assert!(!main_dispatch_queue().is_null());
            assert!(is_anchor_identity(ANCHOR_VENDOR_ID, ANCHOR_MODEL_ID));
            objc_autoreleasePoolPop(pool);
        }
    }

    #[test]
    fn primary_origins_translate_all_displays_to_origin() {
        let topo = DisplayTopology {
            displays: vec![display(1, 0.0, true), display(2, 1792.0, false)],
            arrange_mode: ArrangeMode::Extend,
            gpu_renderer: "test".to_string(),
        };
        let origins = compute_primary_origins(&topo, 2, &[]);
        assert!(origins.contains(&(2, 0, 0)));
        assert!(origins.contains(&(1, -1792, 0)));
    }

    #[test]
    fn primary_origins_skip_displays_being_disabled() {
        let topo = DisplayTopology {
            displays: vec![display(1, 0.0, true), display(2, 1792.0, false)],
            arrange_mode: ArrangeMode::Extend,
            gpu_renderer: "test".to_string(),
        };
        let origins = compute_primary_origins(&topo, 2, &[(1, false)]);
        assert!(origins.contains(&(2, 0, 0)));
        assert!(!origins.iter().any(|(id, _, _)| *id == 1));
    }
}

// ---------------------------------------------------------------------------
// Global hotkeys (Carbon RegisterEventHotKey)
//
// Registered on the application event target so they fire even when the app is
// hidden in the menu bar or another application is frontmost.
// ---------------------------------------------------------------------------

type EventTargetRef = *mut c_void;
type EventRef = *mut c_void;
type EventHandlerRef = *mut c_void;
type EventHandlerCallRef = *mut c_void;
type EventHotKeyRef = *mut c_void;
type EventHandlerProc = Option<
    unsafe extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> i32,
>;

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

const K_EVENT_CLASS_KEYBOARD: u32 = 1801812322; // 'keyb'
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
const K_EVENT_HOT_KEY_RELEASED: u32 = 6;
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = 757935405; // '----'
const TYPE_EVENT_HOT_KEY_ID: u32 = 1751869796; // 'hkid'
const HOTKEY_SIGNATURE: u32 = 0x4443_484B; // 'DCHK'
const HOTKEY_ID_CYCLE_PROFILE: u32 = 1;
const HOTKEY_ID_RESTORE_ALL: u32 = 2;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> EventTargetRef;
    fn InstallEventHandler(
        target: EventTargetRef,
        handler: EventHandlerProc,
        num_types: usize,
        types: *const EventTypeSpec,
        user_data: *mut c_void,
        out_ref: *mut EventHandlerRef,
    ) -> i32;
    fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        hotkey_id: EventHotKeyID,
        target: EventTargetRef,
        options: u32,
        out_ref: *mut EventHotKeyRef,
    ) -> i32;
    fn UnregisterEventHotKey(hotkey_ref: EventHotKeyRef) -> i32;
    fn GetEventParameter(
        event: EventRef,
        name: u32,
        desired_type: u32,
        actual_type: *mut u32,
        buffer_size: usize,
        actual_size: *mut usize,
        data: *mut c_void,
    ) -> i32;
    fn GetEventKind(event: EventRef) -> u32;
}

struct HotkeyRegistry {
    callback: Option<Arc<dyn Fn(crate::GlobalHotkeyAction) + Send + Sync>>,
    handler_ref: Option<usize>,
    hotkey_refs: Vec<usize>,
}

static HOTKEY_REGISTRY: Mutex<HotkeyRegistry> = Mutex::new(HotkeyRegistry {
    callback: None,
    handler_ref: None,
    hotkey_refs: Vec::new(),
});

fn hotkey_action_for_id(id: u32) -> Option<crate::GlobalHotkeyAction> {
    match id {
        HOTKEY_ID_CYCLE_PROFILE => Some(crate::GlobalHotkeyAction::CycleProfile),
        HOTKEY_ID_RESTORE_ALL => Some(crate::GlobalHotkeyAction::RestoreAll),
        _ => None,
    }
}

unsafe extern "C" fn global_hotkey_callback(
    _call: EventHandlerCallRef,
    event: EventRef,
    _user_data: *mut c_void,
) -> i32 {
    if GetEventKind(event) != K_EVENT_HOT_KEY_PRESSED {
        return 0;
    }
    let mut hotkey_id: EventHotKeyID = std::mem::zeroed();
    let rc = GetEventParameter(
        event,
        K_EVENT_PARAM_DIRECT_OBJECT,
        TYPE_EVENT_HOT_KEY_ID,
        ptr::null_mut(),
        std::mem::size_of::<EventHotKeyID>(),
        ptr::null_mut(),
        &mut hotkey_id as *mut EventHotKeyID as *mut c_void,
    );
    if rc != 0 {
        return 0;
    }
    let event_id = {
        let copy = hotkey_id;
        copy.id
    };
    if let Some(action) = hotkey_action_for_id(event_id) {
        let callback = HOTKEY_REGISTRY
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .callback
            .clone();
        if let Some(callback) = callback {
            callback(action);
        }
    }
    0
}

pub fn sync_global_hotkeys(
    entries: &[(crate::GlobalHotkeyAction, String)],
    callback: Arc<dyn Fn(crate::GlobalHotkeyAction) + Send + Sync>,
) -> Result<(), String> {
    // Parse everything first so a bad accelerator leaves current hotkeys untouched.
    let mut parsed = Vec::new();
    for (action, accelerator) in entries {
        if accelerator.trim().is_empty() {
            continue;
        }
        let parsed_hotkey = crate::hotkey::parse_hotkey(accelerator)?;
        let id = match action {
            crate::GlobalHotkeyAction::CycleProfile => HOTKEY_ID_CYCLE_PROFILE,
            crate::GlobalHotkeyAction::RestoreAll => HOTKEY_ID_RESTORE_ALL,
        };
        parsed.push((id, parsed_hotkey, accelerator.clone()));
    }

    let mut registry = HOTKEY_REGISTRY
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    unsafe {
        if registry.handler_ref.is_none() {
            let types = [
                EventTypeSpec {
                    event_class: K_EVENT_CLASS_KEYBOARD,
                    event_kind: K_EVENT_HOT_KEY_PRESSED,
                },
                EventTypeSpec {
                    event_class: K_EVENT_CLASS_KEYBOARD,
                    event_kind: K_EVENT_HOT_KEY_RELEASED,
                },
            ];
            let mut handler: EventHandlerRef = ptr::null_mut();
            let rc = InstallEventHandler(
                GetApplicationEventTarget(),
                Some(global_hotkey_callback),
                types.len(),
                types.as_ptr(),
                ptr::null_mut(),
                &mut handler,
            );
            if rc != 0 {
                return Err(format!("InstallEventHandler failed (OSStatus {rc})"));
            }
            registry.handler_ref = Some(handler as usize);
        }

        for raw in registry.hotkey_refs.drain(..) {
            let _ = UnregisterEventHotKey(raw as EventHotKeyRef);
        }
        registry.callback = Some(callback);

        let mut new_refs = Vec::new();
        for (id, parsed_hotkey, accelerator) in &parsed {
            let hotkey_id = EventHotKeyID {
                signature: HOTKEY_SIGNATURE,
                id: *id,
            };
            let mut hotkey_ref: EventHotKeyRef = ptr::null_mut();
            let rc = RegisterEventHotKey(
                parsed_hotkey.key_code,
                parsed_hotkey.modifiers,
                hotkey_id,
                GetApplicationEventTarget(),
                0,
                &mut hotkey_ref,
            );
            if rc != 0 {
                for raw in new_refs {
                    let _ = UnregisterEventHotKey(raw as EventHotKeyRef);
                }
                registry.callback = None;
                return Err(format!(
                    "Could not register global hotkey '{accelerator}' (OSStatus {rc})"
                ));
            }
            new_refs.push(hotkey_ref as usize);
        }
        registry.hotkey_refs = new_refs;
    }
    Ok(())
}
