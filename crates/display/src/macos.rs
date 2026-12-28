//! Native macOS CoreGraphics + SkyLight (`CGSConfigureDisplayEnabled`) backend.

use crate::{DisplayBackend, DisplayError};
use displaycontrol_core::{
    default_data_dir, evaluate_fallback_edge, validate_set_enabled, ArrangeMode, DisplayBounds,
    DisplayInfo, DisplayTopology, FallbackAction, PolicyError, Settings,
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
    fn CGDisplayIsBuiltin(display: CGDirectDisplayID) -> bool;
    fn CGDisplayIsMain(display: CGDirectDisplayID) -> bool;
    fn CGDisplayIsActive(display: CGDirectDisplayID) -> bool;
    fn CGDisplayIsOnline(display: CGDirectDisplayID) -> bool;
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

static REMEMBERED_BUILTIN_ID: AtomicU32 = AtomicU32::new(0);

pub fn remember_builtin_display_id(cg_id: u32) {
    if cg_id != 0 && REMEMBERED_BUILTIN_ID.load(Ordering::SeqCst) != cg_id {
        REMEMBERED_BUILTIN_ID.store(cg_id, Ordering::SeqCst);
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

fn is_virtual_display_id(id: CGDirectDisplayID) -> bool {
    unsafe {
        let vendor = CGDisplayVendorNumber(id);
        let model = CGDisplayModelNumber(id);
        vendor == DisplayInfo::VIRTUAL_VENDOR_UNKN
            || model == DisplayInfo::VIRTUAL_MODEL_VIRT
            || vendor == VIRTUAL_VENDOR_UNKN
            || model == VIRTUAL_MODEL_VIRT
    }
}

fn builtin_display_id_from_all_slots() -> Option<CGDirectDisplayID> {
    for id in all_display_ids() {
        if is_virtual_display_id(id) {
            continue;
        }
        let is_builtin = unsafe { CGDisplayIsBuiltin(id) };
        if !is_builtin {
            continue;
        }
        let (vendor, model) = unsafe { (CGDisplayVendorNumber(id), CGDisplayModelNumber(id)) };
        // Ignore empty builtin-looking hardware slots; the real slot is either
        // the remembered ID or carries real vendor/model metadata.
        if vendor == 0 && model == 0 && remembered_builtin_id() != Some(id) {
            continue;
        }
        remember_builtin_display_id(id);
        return Some(id);
    }
    None
}

fn real_active_display_exists() -> bool {
    for id in all_display_ids() {
        if is_virtual_display_id(id) {
            continue;
        }
        unsafe {
            if !CGDisplayIsOnline(id) || !CGDisplayIsActive(id) || CGDisplayIsAsleep(id) {
                continue;
            }
            let rect = CGDisplayBounds(id);
            if rect.size.width > 1.0 && rect.size.height > 1.0 {
                return true;
            }
        }
    }
    false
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
    backend: &MacosDisplayBackend,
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

    let has_placeholder = backend.has_virtual_placeholder();
    if has_placeholder {
        state.placeholder_since.get_or_insert(now);
    } else {
        state.placeholder_since = None;
    }
    let placeholder_elapsed = state
        .placeholder_since
        .map(|t| now.duration_since(t))
        .unwrap_or_default();

    let Ok(topo) = backend.topology() else {
        return;
    };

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
        match backend.rescue_builtin_display() {
            Ok(id) => {
                let updated = backend.topology().unwrap_or_else(|_| topo.clone());
                if updated.active_count() == 0 {
                    let msg = format!(
                        "ERROR: Emergency restore reported success for #{id}, but no real display is visible"
                    );
                    if state.last_rescue_error.as_deref() != Some(msg.as_str()) {
                        state.last_rescue_error = Some(msg.clone());
                        if !stopped.load(Ordering::SeqCst) {
                            on_change(topo.clone(), Some(msg));
                        }
                    }
                    return;
                }
                state.last_sig = topology_signature(&updated);
                state.last_ext_count = updated.active_external_count();
                state.last_active_ids = active_display_ids(&updated);
                state.pending_clamshell_edge = false;
                state.wake_eval_pending = false;
                state.stable_since = now;
                state.last_rescue_error = None;
                update_sleep_guard(&updated, &mut state.sleep_guard);
                let note = format!(
                    "Emergency restore: re-enabled built-in display #{id} (no active display remained)"
                );
                if !stopped.load(Ordering::SeqCst) {
                    on_change(updated, Some(note));
                }
                return;
            }
            Err(err) => {
                let msg = format!("ERROR: Built-in emergency restore failed: {err}");
                if state.last_rescue_error.as_deref() != Some(msg.as_str()) {
                    state.last_rescue_error = Some(msg.clone());
                    if !stopped.load(Ordering::SeqCst) {
                        on_change(topo.clone(), Some(msg));
                    }
                }
                return;
            }
        }
    }
    state.last_rescue_error = None;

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
            // Genuine 0 -> >=1 external mount edge.
            state.pending_clamshell_edge = true;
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
                if backend
                    .configure_atomic(Some((builtin_cg_id, false)), None)
                    .is_ok()
                {
                    state.last_auto_action = Some(now);
                    state.pending_clamshell_edge = false;
                    state.wake_eval_pending = false;
                    let updated = backend.topology().unwrap_or_else(|_| topo.clone());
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
            let updated = backend.topology().unwrap_or(topo);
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
            let initial = backend.topology().ok();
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

    /// Runs one CoreGraphics configuration transaction. Caller must hold the
    /// process/cross-process config lock and a `ReconfigGuard`.
    fn run_config_transaction_locked(
        &self,
        toggles: &[(CGDirectDisplayID, bool)],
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

        // Enable displays before moving the origin/disabling others so a display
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

    /// Watcher-only helper: validates against a freshly read topology and applies
    /// enable/disable + optional primary in a single serialized transaction.
    fn configure_atomic(
        &self,
        toggle: Option<(CGDirectDisplayID, bool)>,
        primary_id: Option<CGDirectDisplayID>,
    ) -> Result<(), DisplayError> {
        if toggle.is_none() && primary_id.is_none() {
            return Ok(());
        }
        let _lock = config_lock::acquire();
        let _guard = ReconfigGuard::enter();
        let fresh = self.topology()?;
        if let Some((did, enabled)) = toggle {
            validate_set_enabled(&fresh, did, enabled)?;
        }
        if let Some(pid) = primary_id {
            let allowed = fresh.displays.iter().any(|d| {
                if d.cg_id != pid || !d.is_connected {
                    return false;
                }
                match toggle {
                    Some((tid, enabled)) if tid == pid => enabled,
                    _ => d.is_active,
                }
            });
            if !allowed {
                return Err(PolicyError::CannotPromoteInactiveDisplay.into());
            }
        }
        let toggles: Vec<(u32, bool)> = toggle.into_iter().collect();
        self.run_config_transaction_locked(&toggles, primary_id)
    }

    fn apply_brightness(&self, cg_id: u32, brightness: u8) -> Result<(), DisplayError> {
        let _lock = config_lock::acquire();
        let topo = self.topology()?;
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
        let topo = self.topology()?;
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

    /// Emergency rescue for the stranded "built-in off + external unplugged"
    /// state. Uses an enable-only transaction on the remembered/current
    /// built-in ID (no origin/primary changes), and verifies real display state
    /// because CGCompleteDisplayConfiguration can report an error while the
    /// display still comes back.
    fn rescue_builtin_display(&self) -> Result<u32, DisplayError> {
        let _lock = config_lock::acquire();
        let _guard = ReconfigGuard::enter();

        // Prefer the remembered live built-in ID first; fall back to a
        // non-virtual built-in slot from CGSGetDisplayList. Never send a
        // transaction to a virtual placeholder slot.
        let mut candidates: Vec<u32> = Vec::new();
        if let Some(id) = remembered_builtin_id() {
            if !is_virtual_display_id(id) {
                candidates.push(id);
            }
        }
        if let Some(id) = builtin_display_id_from_all_slots() {
            if !candidates.contains(&id) {
                candidates.push(id);
            }
        }
        if candidates.is_empty() {
            return Err(DisplayError::Backend(
                "no valid built-in display ID is known for emergency restore".to_string(),
            ));
        }

        let mut last_err = DisplayError::Backend(
            "built-in display did not become active after restore attempt".to_string(),
        );
        for attempt in 0..3u64 {
            let id = candidates[(attempt as usize) % candidates.len()];
            remember_builtin_display_id(id);
            let mut config: CGDisplayConfigRef = ptr::null_mut();
            let begin_err = unsafe { CGBeginDisplayConfiguration(&mut config) };
            if begin_err != 0 {
                last_err = DisplayError::CoreGraphics(begin_err, "CGBeginDisplayConfiguration");
            } else {
                let toggle_err = unsafe { CGSConfigureDisplayEnabled(config, id, true) };
                if toggle_err != 0 {
                    unsafe { CGCancelDisplayConfiguration(config) };
                    last_err = DisplayError::CoreGraphics(toggle_err, "CGSConfigureDisplayEnabled");
                } else {
                    let complete_err = unsafe {
                        CGCompleteDisplayConfiguration(config, K_CG_CONFIGURE_FOR_SESSION)
                    };
                    let deadline = Instant::now() + Duration::from_millis(220);
                    loop {
                        if real_active_display_exists() {
                            return Ok(id);
                        }
                        if Instant::now() >= deadline {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    last_err = if complete_err != 0 {
                        DisplayError::CoreGraphics(complete_err, "CGCompleteDisplayConfiguration")
                    } else {
                        DisplayError::Backend(
                            "built-in display did not become active".to_string(),
                        )
                    };
                }
            }
            std::thread::sleep(Duration::from_millis(20 * (attempt + 1)));
        }
        Err(last_err)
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
        let ids = all_display_ids();
        let mut displays = Vec::with_capacity(ids.len());
        for id in ids {
            unsafe {
                let is_builtin = CGDisplayIsBuiltin(id);
                let online = CGDisplayIsOnline(id);
                let vendor_id = CGDisplayVendorNumber(id);
                let model_id = CGDisplayModelNumber(id);
                // Ignore macOS temporary virtual/placeholder displays ("unkn"/"virt")
                // and empty non-builtin slots reported by CGSGetDisplayList.
                let is_virtual = vendor_id == DisplayInfo::VIRTUAL_VENDOR_UNKN
                    || model_id == DisplayInfo::VIRTUAL_MODEL_VIRT
                    || vendor_id == VIRTUAL_VENDOR_UNKN
                    || model_id == VIRTUAL_MODEL_VIRT;
                if is_virtual {
                    continue;
                }
                // CGSGetDisplayList includes every hardware slot, including
                // empty/unplugged non-builtin slots with 1x1 bounds and an
                // all-FF UUID. Only the built-in slot is kept while offline
                // (software-disabled) so it can be restored.
                if !is_builtin && (!online || vendor_id == 0 || model_id == 0) {
                    continue;
                }
                if is_builtin
                    && vendor_id == 0
                    && model_id == 0
                    && !online
                    && remembered_builtin_id() != Some(id)
                {
                    continue;
                }
                if is_builtin {
                    remember_builtin_display_id(id);
                }
                let is_primary = CGDisplayIsMain(id);
                let is_asleep = CGDisplayIsAsleep(id);
                let is_active = online && CGDisplayIsActive(id) && !is_asleep;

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
        let _lock = config_lock::acquire();
        let _guard = ReconfigGuard::enter();
        let topo = self.topology()?;
        validate_set_enabled(&topo, cg_id, enabled)?;
        if let Some(target) = topo.displays.iter().find(|d| d.cg_id == cg_id) {
            if target.is_active == enabled {
                return Ok(());
            }
        }
        self.run_config_transaction_locked(&[(cg_id, enabled)], None)
    }

    fn apply_display_changes(
        &self,
        changes: &[(u32, bool)],
        primary_id: Option<u32>,
    ) -> Result<(), DisplayError> {
        if changes.is_empty() && primary_id.is_none() {
            return Ok(());
        }
        let _lock = config_lock::acquire();
        let _guard = ReconfigGuard::enter();
        let fresh = self.topology()?;

        let mut simulated = fresh.clone();
        for &(cg_id, enabled) in changes {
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
        self.run_config_transaction_locked(changes, primary_id)
    }

    fn set_primary(&self, cg_id: u32) -> Result<(), DisplayError> {
        let _lock = config_lock::acquire();
        let _guard = ReconfigGuard::enter();
        let topo = self.topology()?;
        let target = topo
            .displays
            .iter()
            .find(|d| d.cg_id == cg_id && d.is_connected && d.is_active)
            .ok_or(PolicyError::CannotPromoteInactiveDisplay)?;
        if target.is_primary {
            return Ok(());
        }
        self.run_config_transaction_locked(&[], Some(cg_id))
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
        let _lock = config_lock::acquire();
        let _guard = ReconfigGuard::enter();
        let topo = self.topology()?;
        let toggles: Vec<(u32, bool)> = topo
            .displays
            .iter()
            .filter(|d| d.is_connected && !d.is_active && !d.is_asleep)
            .map(|d| (d.cg_id, true))
            .collect();
        if !toggles.is_empty() {
            self.run_config_transaction_locked(&toggles, None)?;
        }
        unsafe { CGDisplayRestoreColorSyncSettings() };
        tone_overrides()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        Ok(())
    }

    fn reset_tone_overrides(&self) -> Result<(), DisplayError> {
        let _lock = config_lock::acquire();
        let _guard = ReconfigGuard::enter();
        unsafe { CGDisplayRestoreColorSyncSettings() };
        tone_overrides()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        Ok(())
    }
}
